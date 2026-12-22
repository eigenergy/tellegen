//! AC power flow: the operational Newton-Raphson solve in polar coordinates with
//! standard slack / PV / PQ bus typing.
//!
//! The reference bus is the slack (`vm` and `va` fixed). A bus carrying an in-service
//! generator regulates its voltage magnitude — a PV bus (`vm` fixed at the setpoint,
//! the reactive injection free, the angle unknown). Every other bus is PQ (`vm` and
//! `va` both unknown, both injections fixed). The reduced Newton system stacks the
//! active power mismatch at every non-slack bus and the reactive power mismatch at every
//! PQ bus, over the angle unknowns (non-slack) and the magnitude unknowns (PQ):
//!   `x = [va(non-slack); vm(PQ)]`,  `r = [ΔP(non-slack); ΔQ(PQ)]`.
//! Each Newton step factorizes the reduced polar Jacobian with the faer sparse LU from
//! [`crate::solve`] and backtracks on the mismatch ∞-norm so a poor iterate cannot
//! overshoot; if a flat start does not converge it is retried from a few deterministic
//! perturbations until one converges. A caller may ask to start from the stored
//! case state first ([`AcStart::Case`]). Gated behind `sensitivity` with the faer
//! paths.
//!
//! The polar power injection at bus i is `S_i = V_i conj((Y V)_i)`, `V_i = vm_i
//! e^{j va_i}`: PowerIO's `PowerFlowJacobian::calc_bus_power_injection`. The
//! Jacobian is PowerIO's physical polar `PowerFlowJacobian` over the model's
//! admittance matrix, built once per solve and refreshed in place at every
//! iterate from the injection the mismatch already formed there, so each
//! Newton step forms one injection; the Newton system reads its reduced rows
//! and columns.

use powerio_matrix::{BusPowerInjection, PowerFlowJacobian, SparseMatrix, VoltageCoordinates};
use powerio_tx::{calc_dense_island_labels, BusId};

pub(crate) use crate::PowerFlowStart as AcStart;
use crate::{AcPfInitialization, AcPfOptions, AcPfQLimitSide, AcPfStartStrategy, SolveControl};

use crate::error::{coded, EngineError, ErrorCode, WithCode};
use crate::formulation::{AcPolar, Formulation};
use crate::model::AcNetwork;
use crate::solve::solve_sparse;

mod dispatch;

/// One counter for the entire solve, independent of the selected start or round.
struct NewtonProgress<'a> {
    control: &'a SolveControl,
    options: AcPfOptions,
    steps: usize,
}

/// Bus role in the power flow: the reference slack, a voltage-regulating generator bus
/// (PV), or a load bus (PQ).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BusKind {
    Slack,
    Pv,
    Pq,
}

/// The reduced unknown/equation layout of a polar AC power flow under slack/PV/PQ bus
/// typing. Columns are `[va(non-slack); vm(PQ)]`, rows `[ΔP(non-slack); ΔQ(PQ)]`.
/// Construct with [`AcPfLayout::new`].
#[non_exhaustive]
pub struct AcPfLayout {
    n: usize,
    /// Dense bus -> angle column (`None` at the slack).
    va_of: Vec<Option<usize>>,
    /// Dense bus -> magnitude column (`None` at slack and PV buses).
    vm_of: Vec<Option<usize>>,
    /// Dense bus -> active-mismatch row (`None` at the slack).
    p_of: Vec<Option<usize>>,
    /// Dense bus -> reactive-mismatch row (`None` at slack and PV buses).
    q_of: Vec<Option<usize>>,
    dim: usize,
}

/// The default bus typing for `net`: each island's reference is its slack, every bus
/// with an in-service generator is PV, the rest PQ. The starting point for the Q-limit
/// outer loop, which converts PV buses to PQ as their generators hit their reactive
/// limits.
pub(crate) fn default_kinds(net: &AcNetwork) -> Vec<BusKind> {
    let mut kind = vec![BusKind::Pq; net.n];
    for (bus, &is_pv) in net.pf_pv.iter().enumerate() {
        if is_pv {
            kind[bus] = BusKind::Pv;
        }
    }
    for &slack in &net.slacks {
        kind[slack] = BusKind::Slack;
    }
    kind
}

impl AcPfLayout {
    /// Build the layout for `net` under the default typing (slack / PV at generator buses /
    /// PQ elsewhere).
    #[cfg(test)]
    pub(crate) fn new(net: &AcNetwork) -> Self {
        Self::with_kinds(net, &default_kinds(net))
    }

    /// Build the layout for `net` under an explicit bus typing. The Q-limit outer loop in
    /// [`ac_pf_controlled`] rebuilds the layout each round as it converts PV buses to PQ; the AC
    /// sensitivity ([`crate::AcNewton`]) rebuilds it from the converged solution's typing so
    /// the differentiated system matches the active constraint set.
    pub(crate) fn with_kinds(net: &AcNetwork, kind: &[BusKind]) -> Self {
        let n = net.n;
        let mut va_of = vec![None; n];
        let mut vm_of = vec![None; n];
        let mut p_of = vec![None; n];
        let mut q_of = vec![None; n];
        // Columns: angles for every non-slack bus, then magnitudes for every PQ bus.
        let mut col = 0usize;
        for (b, &kb) in kind.iter().enumerate() {
            if kb != BusKind::Slack {
                va_of[b] = Some(col);
                col += 1;
            }
        }
        for (b, &kb) in kind.iter().enumerate() {
            if kb == BusKind::Pq {
                vm_of[b] = Some(col);
                col += 1;
            }
        }
        // Rows match the columns: ΔP for every non-slack bus, then ΔQ for every PQ bus.
        let mut row = 0usize;
        for (b, &kb) in kind.iter().enumerate() {
            if kb != BusKind::Slack {
                p_of[b] = Some(row);
                row += 1;
            }
        }
        for (b, &kb) in kind.iter().enumerate() {
            if kb == BusKind::Pq {
                q_of[b] = Some(row);
                row += 1;
            }
        }
        debug_assert_eq!(col, row, "AC PF system must be square");
        AcPfLayout {
            n,
            va_of,
            vm_of,
            p_of,
            q_of,
            dim: col,
        }
    }

    /// Dimension of the reduced Newton system.
    pub fn dim(&self) -> usize {
        self.dim
    }
    /// The role of `bus`, recovered from its column map: no angle column → slack; an
    /// angle but no magnitude column → PV; both → PQ.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn kind(&self, bus: usize) -> BusKind {
        match (self.va_of[bus].is_some(), self.vm_of[bus].is_some()) {
            (false, _) => BusKind::Slack,
            (true, false) => BusKind::Pv,
            (true, true) => BusKind::Pq,
        }
    }
    /// Angle column of `bus` (`None` at the slack).
    pub(crate) fn va_col(&self, bus: usize) -> Option<usize> {
        self.va_of[bus]
    }
    /// Magnitude column of `bus` (`None` at slack and PV buses).
    pub(crate) fn vm_col(&self, bus: usize) -> Option<usize> {
        self.vm_of[bus]
    }
    /// Active-mismatch row of `bus` (`None` at the slack).
    pub(crate) fn p_row(&self, bus: usize) -> Option<usize> {
        self.p_of[bus]
    }
    /// Reactive-mismatch row of `bus` (`None` at slack and PV buses).
    pub(crate) fn q_row(&self, bus: usize) -> Option<usize> {
        self.q_of[bus]
    }

    /// Power mismatch `r = spec − calc` at the iterate magnitudes `vm`: `spec` is the net
    /// scheduled injection `(pg − P_L(vm)) + j(qg − Q_L(vm))`, `calc` the polar injection.
    /// `pg`/`qg` are the scheduled per-bus generation (the published dispatch for an
    /// operational solve; the relaxation dispatch for the OPF warm-start polish; a
    /// limit-clamped value at a bus the Q-limit loop has switched PV→PQ). The demand
    /// `P_L`/`Q_L` is [`AcNetwork::demand_at`]: `pd`/`qd` plus each voltage-dependent load
    /// at its bus voltage. Only the active mismatch enters at PV buses (their reactive
    /// injection is free); the slack has neither.
    #[allow(clippy::too_many_arguments)]
    fn residual(
        &self,
        net: &AcNetwork,
        pg: &[f64],
        qg: &[f64],
        vm: &[f64],
        p_calc: &[f64],
        q_calc: &[f64],
    ) -> Vec<f64> {
        let (pd, qd) = net.demand_at(vm);
        let mut r = vec![0.0; self.dim];
        for b in 0..self.n {
            if let Some(pr) = self.p_of[b] {
                r[pr] = (pg[b] - pd[b]) - p_calc[b];
            }
            if let Some(qr) = self.q_of[b] {
                r[qr] = (qg[b] - qd[b]) - q_calc[b];
            }
        }
        r
    }
}

/// The voltage-dependent demand's contribution to the reduced Newton Jacobian, as
/// `(row, col, value)` triplets to add to [`reduced_jacobian`]'s. The mismatch is
/// `r = pg − P_L(vm) − P_calc` and Newton solves `J dx = r` with `J = ∂(P_calc + P_L)/∂x`,
/// so each term adds `+∂P_L/∂vm_b` (or `+∂Q_L/∂vm_b`) at its bus's own active (reactive)
/// row and magnitude column. The magnitude columns are absolute `vm`, not `Δvm/vm`. A bus
/// without a magnitude column (slack, PV) holds its voltage, so its loads contribute
/// nothing; a PV bus the Q-limit loop released to PQ gains the column and the entry.
pub(crate) fn load_jacobian(
    net: &AcNetwork,
    vm: &[f64],
    layout: &AcPfLayout,
) -> Vec<(usize, usize, f64)> {
    let mut t = Vec::new();
    for term in &net.load_terms {
        let Some(c) = layout.vm_of[term.bus] else {
            continue;
        };
        let row = if term.reactive {
            layout.q_of[term.bus]
        } else {
            layout.p_of[term.bus]
        };
        if let Some(r) = row {
            t.push((r, c, term.eval(vm[term.bus]).1));
        }
    }
    t
}

/// Polar bus power injections `S = V conj(Y V)` at state `(vm, va)` over the
/// Jacobian's admittance: PowerIO's `PowerFlowJacobian::calc_bus_power_injection`.
/// Pass the injection to [`ac_jacobian`] to refresh the Jacobian at the same
/// point.
pub(crate) fn ac_injections(
    jacobian: &PowerFlowJacobian,
    vm: &[f64],
    va: &[f64],
) -> Result<BusPowerInjection, String> {
    jacobian
        .calc_bus_power_injection(vm, va)
        .map_err(|e| e.to_string())
}

/// PowerIO's physical polar power flow Jacobian of `net` at `(vm, va)`, assembled
/// over the model's admittance matrix. Refresh it with [`ac_jacobian`].
pub(crate) fn power_flow_jacobian(
    net: &AcNetwork,
    vm: &[f64],
    va: &[f64],
) -> Result<PowerFlowJacobian, String> {
    let bus_ids = net.bus_ids.iter().map(|&id| BusId(id)).collect();
    PowerFlowJacobian::from_admittance(net.ybus(), bus_ids, VoltageCoordinates::Polar, vm, va)
        .map_err(|e| e.to_string())
}

/// The reduced polar power flow Jacobian `∂(P, Q)/∂(va, vm)` as `(row, col,
/// value)` triplets over `layout`, at the point `injection` was formed at:
/// PowerIO's physical Jacobian refreshed in place from that injection
/// (`update_from_injection`), then restricted by [`reduced_jacobian`].
pub(crate) fn ac_jacobian(
    jacobian: &mut PowerFlowJacobian,
    injection: &BusPowerInjection,
    layout: &AcPfLayout,
) -> Result<Vec<(usize, usize, f64)>, String> {
    jacobian
        .update_from_injection(injection)
        .map_err(|e| e.to_string())?;
    Ok(reduced_jacobian(jacobian.matrix(), layout))
}

/// Restrict PowerIO's `2n x 2n` polar Jacobian (rows `P` then `Q`, columns
/// `va` then `vm`, each in dense bus order) to the slack/PV/PQ reduced rows and
/// columns of `layout`. An entry is dropped where its row or column is absent:
/// the slack everywhere, the magnitude column and reactive row at PV buses.
pub(crate) fn reduced_jacobian(
    matrix: &SparseMatrix,
    layout: &AcPfLayout,
) -> Vec<(usize, usize, f64)> {
    let n = layout.n;
    let mut t = Vec::with_capacity(matrix.nnz());
    for (row, entries) in matrix.outer_iterator().enumerate() {
        let reduced_row = if row < n {
            layout.p_of[row]
        } else {
            layout.q_of[row - n]
        };
        let Some(reduced_row) = reduced_row else {
            continue;
        };
        for (col, &value) in entries.iter() {
            let reduced_col = if col < n {
                layout.va_of[col]
            } else {
                layout.vm_of[col - n]
            };
            if let Some(reduced_col) = reduced_col {
                t.push((reduced_row, reduced_col, value));
            }
        }
    }
    t
}

/// AC power flow solution in polar coordinates: the converged bus voltage
/// magnitudes and angles, the net real and reactive injection they carry (the
/// slack and PV reactive entries are the recovered values), and the Newton iteration
/// count and final mismatch.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct AcPfSolution {
    /// Bus voltage magnitudes (per unit). PV and slack buses hold their setpoints.
    pub vm: Vec<f64>,
    /// Bus voltage angles (radians); each slack bus holds its island's reference angle.
    pub va: Vec<f64>,
    /// Net real power injection per bus (per unit), `S_i = V_i conj((Y V)_i)`.
    /// At the slack bus this is the recovered slack power.
    pub p: Vec<f64>,
    /// Net reactive power injection per bus (per unit). At PV and slack buses this is
    /// the recovered reactive output.
    pub q: Vec<f64>,
    /// Total Newton steps, including earlier reactive limit rounds and failed starts.
    pub iterations: usize,
    /// Final infinity-norm power mismatch.
    pub residual: f64,
    /// Successful start, with the requested strategy and any fallback attempts.
    pub initialization: AcPfInitialization,
    /// Final bus typing after the Q-limit outer loop. A generator bus that hit its reactive
    /// limit is recorded as PQ (its voltage was released, its reactive output fixed at the
    /// limit). The AC sensitivity reads this so the differentiated system matches the active
    /// constraint set; without it a switched bus would be linearized as still regulating.
    pub(crate) kinds: Vec<BusKind>,
    /// Active side from the successful start only. Voltage and final Q alone
    /// cannot distinguish which side bound when the two limits coincide.
    converted: Vec<Option<AcPfQLimitSide>>,
}

/// A formulation that can drive a Newton AC power flow — the dispatch point the
/// generic [`ac_pf_controlled`] calls, the AC analogue of
/// [`DcPfFormulation`](super::DcPfFormulation). The two methods are the polar physics:
/// the bus injections and the Newton Jacobian. Not sealed.
pub trait AcPfFormulation: Formulation {
    /// Bus power injections at state `(vm, va)`, over `jacobian`'s admittance.
    fn injections(
        &self,
        jacobian: &PowerFlowJacobian,
        vm: &[f64],
        va: &[f64],
    ) -> Result<BusPowerInjection, String>;

    /// The reduced Newton Jacobian `∂(P, Q)/∂(va, vm)` as triplets over `layout`,
    /// refreshing `jacobian` at the point `injection` was formed at.
    fn jacobian(
        &self,
        jacobian: &mut PowerFlowJacobian,
        injection: &BusPowerInjection,
        layout: &AcPfLayout,
    ) -> Result<Vec<(usize, usize, f64)>, String>;
}

impl AcPfFormulation for AcPolar {
    fn injections(
        &self,
        jacobian: &PowerFlowJacobian,
        vm: &[f64],
        va: &[f64],
    ) -> Result<BusPowerInjection, String> {
        ac_injections(jacobian, vm, va)
    }
    fn jacobian(
        &self,
        jacobian: &mut PowerFlowJacobian,
        injection: &BusPowerInjection,
        layout: &AcPfLayout,
    ) -> Result<Vec<(usize, usize, f64)>, String> {
        ac_jacobian(jacobian, injection, layout)
    }
}

fn inf_norm(v: &[f64]) -> f64 {
    // `f64::max` returns the non-NaN operand, so a plain fold would let a NaN entry
    // norm to 0.0 and read as a converged point. Make NaN propagate so the caller's
    // convergence check fails and the iterate is rejected.
    let mut norm = 0.0_f64;
    for &x in v {
        if x.is_nan() {
            return f64::NAN;
        }
        norm = norm.max(x.abs());
    }
    norm
}

/// Apply `x ← x + α·dx` over the reduced columns, returning the trial `(vm, va)`.
fn take_step(
    vm: &[f64],
    va: &[f64],
    dx: &[f64],
    layout: &AcPfLayout,
    alpha: f64,
) -> (Vec<f64>, Vec<f64>) {
    let mut tvm = vm.to_vec();
    let mut tva = va.to_vec();
    for b in 0..layout.n {
        if let Some(c) = layout.va_of[b] {
            tva[b] += alpha * dx[c];
        }
        if let Some(c) = layout.vm_of[b] {
            tvm[b] += alpha * dx[c];
        }
    }
    (tvm, tva)
}

/// Run Newton-Raphson from a start at an explicit scheduled dispatch, backtracking on the
/// mismatch ∞-norm. Returns the best iterate reached as `(vm, va, residual)`.
/// `pg`/`qg` are the per-bus scheduled generation the
/// residual is measured against.
#[allow(clippy::too_many_arguments)]
fn newton<F: AcPfFormulation>(
    f: &F,
    net: &AcNetwork,
    jacobian: &mut PowerFlowJacobian,
    layout: &AcPfLayout,
    pg: &[f64],
    qg: &[f64],
    mut vm: Vec<f64>,
    mut va: Vec<f64>,
    progress: &mut NewtonProgress<'_>,
) -> Result<(Vec<f64>, Vec<f64>, f64), EngineError> {
    // `injection` / `r` / `residual` track the *current* iterate: measured once up
    // front and taken from the accepted trial each step, so the returned residual
    // always reflects the final stepped point (not the pre-step one), and the
    // injection the mismatch formed at a point is the one the Jacobian refreshes
    // from there.
    let Ok(mut injection) = f.injections(jacobian, &vm, &va) else {
        return Ok((vm, va, f64::NAN));
    };
    let mut r = layout.residual(net, pg, qg, &vm, &injection.p, &injection.q);
    let mut residual = inf_norm(&r);
    for _ in 0..progress.options.max_iterations {
        progress.control.check_cancelled()?;
        if !residual.is_finite() || residual < progress.options.tolerance {
            break;
        }
        let Ok(mut jac) = f.jacobian(jacobian, &injection, layout) else {
            break; // the Jacobian could not be refreshed: stop at the best iterate
        };
        jac.extend(load_jacobian(net, &vm, layout));
        let Ok(dx) = solve_sparse(layout.dim(), &jac, &r) else {
            break; // singular Jacobian: stop at the best iterate so far
        };
        // Count a computed direction once, including the last allowed step and
        // directions whose line search fails. Backtracking trials cost no extra steps.
        progress.steps += 1;
        // Backtracking line search: accept the largest step that reduces the mismatch
        // and keeps magnitudes positive.
        let mut alpha = 1.0;
        let mut accepted = false;
        for _ in 0..12 {
            progress.control.check_cancelled()?;
            let (tvm, tva) = take_step(&vm, &va, &dx, layout, alpha);
            // Reject a non-finite trial before it poisons the iterate: a near-singular
            // reduced Jacobian can hand back a NaN angle step while the magnitudes stay
            // finite and positive, so the angles need the same guard the magnitudes get.
            if tvm.iter().any(|&x| x.is_nan() || x <= 0.0) || tva.iter().any(|&x| x.is_nan()) {
                alpha *= 0.5;
                continue;
            }
            let Ok(trial) = f.injections(jacobian, &tvm, &tva) else {
                alpha *= 0.5;
                continue;
            };
            let tr = layout.residual(net, pg, qg, &tvm, &trial.p, &trial.q);
            let tres = inf_norm(&tr);
            if tres < residual {
                vm = tvm;
                va = tva;
                injection = trial;
                r = tr;
                residual = tres;
                accepted = true;
                break;
            }
            alpha *= 0.5;
        }
        if !accepted {
            break; // no descent direction reduced the mismatch: stop
        }
    }
    Ok((vm, va, residual))
}

/// Aggregate generator reactive limits to buses and flag which buses carry a generator.
/// Returns `(qmin_bus, qmax_bus, has_gen)`; a bus with no generator has a zero range and is
/// never a voltage-regulating bus.
/// The sums are PowerIO's bus totals, the kernel its nodal generator data reads.
fn aggregate_q(net: &AcNetwork) -> (Vec<f64>, Vec<f64>, Vec<bool>) {
    (
        powerio_matrix::calc_bus_totals(net.n, &net.gen_bus, &net.qmin),
        powerio_matrix::calc_bus_totals(net.n, &net.gen_bus, &net.qmax),
        powerio_matrix::calc_bus_hosts(net.n, &net.gen_bus),
    )
}

/// Last iterate and its bus typing, with the mismatch measured under that typing.
struct QlimSolve {
    vm: Vec<f64>,
    va: Vec<f64>,
    kinds: Vec<BusKind>,
    converted: Vec<Option<AcPfQLimitSide>>,
    residual: f64,
}

/// Solve the AC power flow at an explicit per-bus dispatch from a start, enforcing generator
/// reactive limits by MATPOWER-style PV→PQ switching. Each outer round runs Newton under the
/// current typing, then converts any PV bus whose recovered reactive generation exceeds its
/// aggregate `[qmin, qmax]` to PQ — fixing its reactive injection at the violated limit and
/// releasing its voltage — and converts a bus back to PV when its released voltage has moved
/// past the setpoint in the direction the limit would correct. A bus may back-switch at most
/// once, so a pair of generators cannot trade limit violations every round and chatter the
/// active set forever. The reference is left regulating (its reactive output absorbs the
/// slack). Return `None` when the round cap leaves a switch pending. Such an iterate
/// cannot be used even if the mismatch under its old typing was small.
#[allow(clippy::too_many_arguments)]
fn solve_qlim<F: AcPfFormulation>(
    f: &F,
    net: &AcNetwork,
    jacobian: &mut PowerFlowJacobian,
    pg_bus: &[f64],
    qg_bus: &[f64],
    qmin_bus: &[f64],
    qmax_bus: &[f64],
    has_gen: &[bool],
    vm_hold: &[f64],
    mut vm: Vec<f64>,
    mut va: Vec<f64>,
    progress: &mut NewtonProgress<'_>,
) -> Result<Option<QlimSolve>, EngineError> {
    // Voltage tolerance for switching back to PV, independent of the reactive power test.
    const V_BACK: f64 = 1e-6;
    let options = progress.options;

    let mut kinds = default_kinds(net);
    let mut qsched = qg_bus.to_vec();
    use AcPfQLimitSide::{Lower, Upper};
    let mut converted = vec![None; net.n];
    // Whether a bus has already spent its one allowed PQ→PV back-switch. Capping reverts at
    // one breaks the PV↔PQ chatter that would otherwise let two generators trade limit
    // violations every round and never settle: a re-violating bus then stays pinned at its
    // limit instead of toggling, so the active set converges within a bounded round count.
    let mut reverted = vec![false; net.n];
    // Generator buses regulate to the hold voltage.
    for b in 0..net.n {
        if kinds[b] != BusKind::Pq {
            vm[b] = vm_hold[b];
        }
    }

    for _ in 0..options.max_q_rounds {
        progress.control.check_cancelled()?;
        let layout = AcPfLayout::with_kinds(net, &kinds);
        let residual;
        (vm, va, residual) = newton(f, net, jacobian, &layout, pg_bus, &qsched, vm, va, progress)?;
        progress.control.check_cancelled()?;
        if !options.enforce_q_limits || !residual.is_finite() || residual >= options.tolerance {
            return Ok(Some(QlimSolve {
                vm,
                va,
                kinds,
                converted,
                residual,
            }));
        }

        // Recover each regulating bus's reactive generation and switch on a limit violation.
        // A voltage the injection cannot be formed at reads NaN, which switches
        // nothing.
        let q_calc = f
            .injections(jacobian, &vm, &va)
            .map_or_else(|_| vec![f64::NAN; net.n], |injection| injection.q);
        let (_, qd) = net.demand_at(&vm);
        let mut changed = false;
        for b in 0..net.n {
            if kinds[b] == BusKind::Slack || !has_gen[b] {
                continue;
            }
            if kinds[b] == BusKind::Pv {
                let qg = q_calc[b] + qd[b];
                if qg > qmax_bus[b] + options.q_limit_tolerance {
                    kinds[b] = BusKind::Pq;
                    qsched[b] = qmax_bus[b];
                    converted[b] = Some(Upper);
                    changed = true;
                } else if qg < qmin_bus[b] - options.q_limit_tolerance {
                    kinds[b] = BusKind::Pq;
                    qsched[b] = qmin_bus[b];
                    converted[b] = Some(Lower);
                    changed = true;
                }
            } else if converted[b].is_some() && !reverted[b] {
                // Back-switch (once per bus): a bus fixed at qmax whose released voltage rose
                // above the setpoint (or fixed at qmin and fell below) could hold the setpoint
                // within its limit, so restore it to PV. The one-shot cap prevents the bus from
                // toggling back to PQ and reverting again round after round.
                let revert = (converted[b] == Some(Upper) && vm[b] > vm_hold[b] + V_BACK)
                    || (converted[b] == Some(Lower) && vm[b] < vm_hold[b] - V_BACK);
                if revert {
                    kinds[b] = BusKind::Pv;
                    vm[b] = vm_hold[b];
                    qsched[b] = qg_bus[b];
                    converted[b] = None;
                    reverted[b] = true;
                    changed = true;
                }
            }
        }
        if !changed {
            return Ok(Some(QlimSolve {
                vm,
                va,
                kinds,
                converted,
                residual,
            }));
        }
        // Re-pin the magnitude at any bus regulating this round before the next Newton.
        for b in 0..net.n {
            if kinds[b] != BusKind::Pq {
                vm[b] = vm_hold[b];
            }
        }
    }

    Ok(None)
}

/// A deterministic value in `[-1, 1]` from `(a, b)` — a SplitMix64-style mix. Used to
/// perturb restarts reproducibly, with no RNG dependency (the solves stay deterministic).
fn mix(a: u64, b: u64) -> f64 {
    let mut x = a.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ b.wrapping_mul(0xD1B5_4A32_D192_ED03);
    x ^= x >> 33;
    x = x.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
    x ^= x >> 33;
    (x as f64 / u64::MAX as f64) * 2.0 - 1.0
}

/// Each bus's island reference, its island's first slack, and that slack's reference
/// angle, in dense order. A bus in an island without a slack reads none and a zero
/// reference; the preparation grounds every island, so none should occur.
fn island_references(net: &AcNetwork) -> Vec<(Option<usize>, f64)> {
    let island = calc_dense_island_labels(net.n, &net.branches.from_bus, &net.branches.to_bus);
    let count = island.iter().max().map_or(0, |&last| last + 1);
    let mut reference = vec![(None, 0.0); count];
    for (&slack, &va) in net.slacks.iter().zip(&net.va_slacks) {
        if reference[island[slack]].0.is_none() {
            reference[island[slack]] = (Some(slack), va);
        }
    }
    island.iter().map(|&label| reference[label]).collect()
}

/// Hold every slack at its own reference angle. A start measures the other angles
/// from each island's first slack; a further slack keeps the angle it states.
fn hold_slack_angles(net: &AcNetwork, va: &mut [f64]) {
    for (&slack, &angle) in net.slacks.iter().zip(&net.va_slacks) {
        va[slack] = angle;
    }
}

/// The stored case state as a Newton start: each bus's stored magnitude (the setpoint
/// where the stored value is not a positive finite number) and its stored angle
/// relative to its island slack's, shifted to that slack's reference angle.
fn case_start(net: &AcNetwork) -> (Vec<f64>, Vec<f64>) {
    let finite_or = |value: f64, fallback: f64| if value.is_finite() { value } else { fallback };
    let vm = (0..net.n)
        .map(|b| {
            let stored = net.vm_case[b];
            if stored.is_finite() && stored > 0.0 {
                stored
            } else {
                net.vm_set[b]
            }
        })
        .collect();
    let mut va: Vec<f64> = island_references(net)
        .into_iter()
        .enumerate()
        .map(|(b, (slack, reference))| {
            let slack_va = slack.map_or(0.0, |slack| finite_or(net.va_case[slack], 0.0));
            reference + finite_or(net.va_case[b] - slack_va, 0.0)
        })
        .collect();
    hold_slack_angles(net, &mut va);
    (vm, va)
}

/// The first voltage-dependent load term `vm` places below its ratio floor. Such a
/// point is a collapse, not an operating point: a term with exponent below one is
/// solved there on its tangent continuation rather than its law, and when every
/// term at a bus vanishes at zero voltage (exponent one or above, no constant
/// power), `vm = 0` solves the bus balance at any loading, so Newton can converge
/// to it past the load's maximum loadability.
fn collapsed<'a>(
    net: &'a AcNetwork,
    vm: &[f64],
) -> Option<&'a crate::model::load_voltage::LoadTerm> {
    net.load_terms.iter().find(|t| t.below_floor(vm[t.bus]))
}

/// Convenience entry for numerical tests.
#[cfg(test)]
pub(crate) fn ac_pf<F: AcPfFormulation>(f: &F, net: &AcNetwork) -> Result<AcPfSolution, String> {
    ac_pf_with_start(f, net, AcStart::Flat).map_err(String::from)
}

/// Use the default power flow settings for RMS initialization and numerical tests.
#[cfg(any(test, feature = "rms"))]
pub(crate) fn ac_pf_with_start<F: AcPfFormulation>(
    f: &F,
    net: &AcNetwork,
    start: AcStart,
) -> Result<AcPfSolution, EngineError> {
    ac_pf_with_options(f, net, start, AcPfOptions::default())
}

#[cfg(any(test, feature = "rms"))]
fn ac_pf_with_options<F: AcPfFormulation>(
    f: &F,
    net: &AcNetwork,
    start: AcStart,
    options: AcPfOptions,
) -> Result<AcPfSolution, EngineError> {
    ac_pf_controlled(f, net, start, options, &SolveControl::new())
}

/// Try the requested start, optional flat fallback and deterministic perturbations
/// in order. Each start runs its own Q-limit loop with the original bus typing.
/// The first converged point above the voltage-dependent loads' floors wins.
pub(crate) fn ac_pf_controlled<F: AcPfFormulation>(
    f: &F,
    net: &AcNetwork,
    start: AcStart,
    options: AcPfOptions,
    control: &SolveControl,
) -> Result<AcPfSolution, EngineError> {
    control.check_cancelled()?;
    options.validate().code(ErrorCode::OutOfRange)?;
    let mut progress = NewtonProgress {
        control,
        options,
        steps: 0,
    };
    let (qmin_bus, qmax_bus, has_gen) = aggregate_q(net);
    let flat_vm = &net.vm_set;
    let mut flat_va: Vec<f64> = island_references(net)
        .into_iter()
        .map(|(_, reference)| reference)
        .collect();
    hold_slack_angles(net, &mut flat_va);
    // Build the structure once and refresh it at each Newton iteration.
    let mut jacobian = power_flow_jacobian(net, flat_vm, &flat_va).code(ErrorCode::Internal)?;

    // Generate perturbations only if the previous starts fail. Memory use
    // stays independent of the requested restart count.
    let case = (start == AcStart::Case).then(|| (AcPfStartStrategy::Case, None, case_start(net)));
    let flat = (start == AcStart::Flat || options.fallback_to_flat).then(|| {
        (
            AcPfStartStrategy::Flat,
            None,
            (flat_vm.clone(), flat_va.clone()),
        )
    });
    let perturbations = (1..=options.restarts).map(|restart| {
        let mut vm = flat_vm.clone();
        let mut va = flat_va.clone();
        for b in 0..net.n {
            if !net.slacks.contains(&b) {
                va[b] += 0.10 * mix(b as u64, restart as u64);
                vm[b] *= 1.0 + 0.03 * mix(b as u64, restart as u64 + 1_000);
            }
        }
        (AcPfStartStrategy::Perturbed, Some(restart), (vm, va))
    });
    let mut attempts = 0;
    let mut best_mismatch = f64::INFINITY;
    let mut collapse = None;
    let mut pending = false;
    for (used, restart, (vm, va)) in case.into_iter().chain(flat).chain(perturbations) {
        control.check_cancelled()?;
        attempts += 1;
        let Some(QlimSolve {
            vm,
            va,
            kinds,
            converted,
            residual,
        }) = solve_qlim(
            f,
            net,
            &mut jacobian,
            &net.pg,
            &net.qg,
            &qmin_bus,
            &qmax_bus,
            &has_gen,
            flat_vm,
            vm,
            va,
            &mut progress,
        )?
        else {
            pending = true;
            continue;
        };
        if !residual.is_finite() || residual >= options.tolerance {
            best_mismatch = best_mismatch.min(residual);
            continue;
        }
        if let Some(term) = collapsed(net, &vm) {
            // A collapsed root can have a smaller residual than an operating
            // point. Keep the diagnostic but give later starts a chance.
            if residual < best_mismatch {
                best_mismatch = residual;
                collapse = Some((term, vm[term.bus]));
            }
            continue;
        }
        let injection = f.injections(&jacobian, &vm, &va);
        control.check_cancelled()?;
        let BusPowerInjection { p, q, .. } = injection.code(ErrorCode::Internal)?;
        return Ok(AcPfSolution {
            vm,
            va,
            p,
            q,
            iterations: progress.steps,
            residual,
            kinds,
            converted,
            initialization: AcPfInitialization {
                requested: start,
                used,
                attempts,
                restart,
            },
        });
    }

    control.check_cancelled()?;
    let reason = if let Some((term, voltage)) = collapse {
        format!(
            "AC power flow converged to a collapsed voltage of {voltage:.3e} pu at bus {}, below \
             the range of its voltage-dependent load (exponent {})",
            net.bus_ids[term.bus], term.exponent
        )
    } else if pending {
        format!("AC power flow did not converge because reactive limits did not settle within max_q_rounds={}", options.max_q_rounds)
    } else if !best_mismatch.is_finite() {
        "AC power flow did not converge because no start produced a finite mismatch".to_owned()
    } else {
        format!("AC power flow did not converge: best mismatch {best_mismatch:.3e}")
    };
    let starts = if attempts == 1 { "start" } else { "starts" };
    let steps = if progress.steps == 1 { "step" } else { "steps" };
    Err(coded(
        ErrorCode::NotConverged,
        format!(
            "{reason} over {attempts} {starts} ({} total Newton {steps})",
            progress.steps
        ),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{parse_case9_ac, CASE3QLIM};
    use crate::PowerFlowStart;
    use num_complex::Complex;

    fn approx(a: f64, b: f64, tol: f64, what: &str) {
        assert!((a - b).abs() < tol, "{what}: expected {b}, got {a}");
    }

    /// A minimal 2-bus AC case with a closed-form check: bus 1 is the slack at
    /// `V = 1∠0`, bus 2 a PQ load (30 MW, 10 MVAr) behind a single `0.01 + j0.1`
    /// line. One generator at the slack supplies whatever closes the balance.
    const CASE2: &str = "\
function mpc = case2ac
mpc.version = '2';
mpc.baseMVA = 100;
mpc.bus = [
 1 3 0  0  0 0 1 1 0 230 1 1.1 0.9;
 2 1 30 10 0 0 1 1 0 230 1 1.1 0.9;
];
mpc.gen = [
 1 0 0 300 -300 1 100 1 300 0 0 0 0 0 0 0 0 0 0 0 0;
];
mpc.branch = [
 1 2 0.01 0.1 0 250 250 250 0 0 1 -360 360;
];
mpc.gencost = [
 2 0 0 3 0 10 0;
];
";

    fn parse_case2() -> AcNetwork {
        let net = crate::model::parse_matpower(CASE2).expect("parse case2");
        AcNetwork::from_network(&net).expect("build AcNetwork")
    }

    #[test]
    fn newton_total_includes_a_capped_case_start_and_the_last_flat_step() {
        let mut net = parse_case2();
        let flat = ac_pf(&AcPolar, &net).unwrap();
        assert!(flat.iterations > 1);
        // This stored voltage takes more steps than the flat start. Both starts
        // use the entire allowance, and the flat one converges on its last step.
        net.vm_case[1] = 3.0;
        let options = AcPfOptions {
            max_iterations: flat.iterations,
            restarts: 0,
            ..Default::default()
        };
        let result = ac_pf_with_options(&AcPolar, &net, AcStart::Case, options).unwrap();
        assert_eq!(result.initialization.used, AcPfStartStrategy::Flat);
        assert_eq!(result.initialization.attempts, 2);
        assert_eq!(result.iterations, 2 * flat.iterations);
        assert_eq!(result.vm, flat.vm);
        let case_only = AcPfOptions {
            fallback_to_flat: false,
            ..options
        };
        let error = ac_pf_with_options(&AcPolar, &net, AcStart::Case, case_only).unwrap_err();
        assert_eq!(error.code, ErrorCode::NotConverged);
        assert!(error
            .message
            .contains(&format!("{} total Newton steps", flat.iterations)));
    }

    #[test]
    fn a_failed_case_start_reports_the_flat_fallback() {
        let mut net = parse_case2();
        // Finite but extreme stored voltages overflow the initial injection.
        // The flat fallback remains the ordinary, independently checked case.
        net.vm_case[1] = 1e200;
        let result = ac_pf_with_start(&AcPolar::new(), &net, AcStart::Case).unwrap();
        assert_eq!(
            result.initialization,
            AcPfInitialization {
                requested: PowerFlowStart::Case,
                used: AcPfStartStrategy::Flat,
                attempts: 2,
                restart: None,
            }
        );
        let flat = ac_pf(&AcPolar::new(), &net).unwrap();
        assert_eq!(result.vm, flat.vm);
        assert_eq!(result.va, flat.va);
    }

    #[test]
    fn ac_pf_cancellation_prevents_retries_and_supersedes_a_converged_iterate() {
        use std::sync::{
            atomic::{AtomicBool, Ordering},
            Arc,
        };

        struct Stop {
            flag: Arc<AtomicBool>,
            fail: bool,
            initialized: std::cell::Cell<bool>,
        }
        impl Formulation for Stop {}
        impl AcPfFormulation for Stop {
            fn injections(
                &self,
                jacobian: &PowerFlowJacobian,
                vm: &[f64],
                va: &[f64],
            ) -> Result<BusPowerInjection, String> {
                if self.fail || self.initialized.replace(true) {
                    assert!(
                        !self.flag.swap(true, Ordering::Relaxed),
                        "retried a cancelled start"
                    );
                    if self.fail {
                        return Err("failed initial injection".into());
                    }
                }
                ac_injections(jacobian, vm, va)
            }
            fn jacobian(
                &self,
                _: &mut PowerFlowJacobian,
                _: &BusPowerInjection,
                _: &AcPfLayout,
            ) -> Result<Vec<(usize, usize, f64)>, String> {
                unreachable!()
            }
        }

        // Stop on the first failure, or during the final injection of a
        // solve that accepts the initial voltage without taking a step.
        for (fail, restarts) in [(true, 0), (true, 10), (false, 10)] {
            let stop = Arc::new(AtomicBool::new(false));
            let control = SolveControl::new().with_stop(stop.clone());
            let error = ac_pf_controlled(
                &Stop {
                    flag: stop,
                    fail,
                    initialized: std::cell::Cell::new(false),
                },
                &parse_case2(),
                AcStart::Flat,
                AcPfOptions {
                    tolerance: 10.0,
                    enforce_q_limits: false,
                    restarts,
                    ..Default::default()
                },
                &control,
            )
            .unwrap_err();
            assert_eq!(error.code, ErrorCode::Cancelled);
        }
    }

    #[test]
    fn perturbed_success_reports_its_restart_and_attempt_count() {
        // Reject just the exactly flat initial state to exercise fallback
        // bookkeeping; the successful solve still uses the actual AC equations.
        struct RejectFlat;
        impl Formulation for RejectFlat {}
        impl AcPfFormulation for RejectFlat {
            fn injections(
                &self,
                jacobian: &PowerFlowJacobian,
                vm: &[f64],
                va: &[f64],
            ) -> Result<BusPowerInjection, String> {
                let mut injection = ac_injections(jacobian, vm, va)?;
                if va.iter().all(|&v| v == 0.0) {
                    injection.p.fill(f64::NAN);
                }
                Ok(injection)
            }
            fn jacobian(
                &self,
                jacobian: &mut PowerFlowJacobian,
                injection: &BusPowerInjection,
                layout: &AcPfLayout,
            ) -> Result<Vec<(usize, usize, f64)>, String> {
                ac_jacobian(jacobian, injection, layout)
            }
        }
        let net = parse_case2();
        let reference = ac_pf(&AcPolar::new(), &net).unwrap();
        let no_restarts = AcPfOptions {
            restarts: 0,
            ..Default::default()
        };
        let error = ac_pf_with_options(&RejectFlat, &net, AcStart::Flat, no_restarts).unwrap_err();
        assert_eq!(error.code, ErrorCode::NotConverged);
        let skip_flat = AcPfOptions {
            restarts: 1,
            fallback_to_flat: false,
            ..Default::default()
        };
        let perturbed = ac_pf_with_options(&RejectFlat, &net, AcStart::Case, skip_flat).unwrap();
        assert_eq!(perturbed.initialization.attempts, 2);
        assert_eq!(perturbed.initialization.restart, Some(1));
        for (start, requested, attempts) in [
            (AcStart::Flat, PowerFlowStart::Flat, 2),
            (AcStart::Case, PowerFlowStart::Case, 3),
        ] {
            let sol = ac_pf_with_start(&RejectFlat, &net, start).unwrap();
            assert_eq!(
                sol.initialization,
                AcPfInitialization {
                    requested,
                    used: AcPfStartStrategy::Perturbed,
                    attempts,
                    restart: Some(1),
                }
            );
            for (a, b) in sol.vm.iter().zip(&reference.vm) {
                approx(*a, *b, 1e-8, "perturbed voltage");
            }
        }
    }

    #[test]
    fn two_bus_matches_independent_gauss_seidel() {
        let net = parse_case2();
        let sol = ac_pf(&AcPolar::new(), &net).expect("ac power flow");
        assert!(sol.residual < 1e-8, "Newton residual {}", sol.residual);
        // Slack pinned at 1∠0.
        approx(sol.vm[net.slacks[0]], 1.0, 1e-9, "slack vm");
        approx(sol.va[net.slacks[0]], 0.0, 1e-12, "slack va");

        // Independent Gauss-Seidel for the single PQ bus (no shunt, no charging,
        // so Y22 = y and Y21 = -y). A different algorithm than Newton, so agreement
        // pins the operating point, not just self-consistency.
        let y = Complex::new(net.branches.g[0], net.branches.b[0]);
        let s2 = Complex::new(net.pg[1] - net.pd[1], net.qg[1] - net.qd[1]);
        let v1 = Complex::new(1.0, 0.0);
        let mut v2 = Complex::new(1.0, 0.0);
        for _ in 0..500 {
            let v2n = (s2.conj() / v2.conj() + y * v1) / y;
            if (v2n - v2).norm() < 1e-15 {
                v2 = v2n;
                break;
            }
            v2 = v2n;
        }
        let v2_newton = Complex::from_polar(sol.vm[1], sol.va[1]);
        approx(v2_newton.re, v2.re, 1e-8, "V2 real");
        approx(v2_newton.im, v2.im, 1e-8, "V2 imag");

        // The recovered injection at the load bus equals the specified load.
        approx(sol.p[1], net.pg[1] - net.pd[1], 1e-8, "P2");
        approx(sol.q[1], net.qg[1] - net.qd[1], 1e-8, "Q2");
    }

    #[cfg(feature = "conic")]
    #[test]
    fn conic_objective_is_a_lower_bound_on_ac() {
        use crate::model::{parse_case3_ac, parse_case9_ac};
        use crate::problem::socwr_opf;
        // Reference AC OPF objectives from the PowerModels (Julia) parity harness;
        // the SOCWR relaxation is a convex lower bound, tight on these cases.
        for (net, ac_ref, soc_ref) in [
            (parse_case3_ac(), 631.5334, 631.5334),
            (parse_case9_ac(), 5296.6862, 5296.6659),
        ] {
            let sol = socwr_opf(&net).expect("socwr solve");
            assert!(
                sol.objective <= ac_ref + 1e-3,
                "relaxation bound violated: SOCWR {} > AC {ac_ref}",
                sol.objective
            );
            assert!(
                (sol.objective - soc_ref).abs() < 0.5,
                "SOCWR objective {} != reference {soc_ref}",
                sol.objective
            );
        }
    }

    #[test]
    fn case9_converges_with_pv_pq_typing() {
        let net = parse_case9_ac();
        let sol = ac_pf(&AcPolar::new(), &net).expect("ac power flow case9");
        assert!(
            sol.residual < AcPfOptions::default().tolerance,
            "residual {}",
            sol.residual
        );
        // Newton converges quadratically here; bound the total iteration count so a
        // regression that quietly degrades convergence speed (a Jacobian-assembly or
        // line-search slowdown) trips the suite instead of shipping silently.
        assert!(
            sol.iterations <= 10,
            "case9 took {} Newton iters",
            sol.iterations
        );
        approx(sol.va[net.slacks[0]], 0.0, 1e-12, "slack angle pinned");

        let layout = AcPfLayout::new(&net);
        // case9's voltage-regulating generators hold the slack at vg = 1.04 and the two PV
        // buses at vg = 1.025. Asserting the literal setpoints — not just self-consistency
        // with vm_set — catches a regression to regulating at the flat bus.vm = 1.0.
        approx(
            sol.vm[net.slacks[0]],
            1.04,
            1e-9,
            "slack regulated to gen vg 1.04",
        );
        for i in 0..net.n {
            match layout.kind(i) {
                // PV buses hold the generator voltage setpoint.
                BusKind::Pv => approx(sol.vm[i], 1.025, 1e-9, "PV regulated to gen vg 1.025"),
                BusKind::Slack => {}
                // PQ buses meet both the active and reactive injection schedule.
                BusKind::Pq => {
                    approx(sol.p[i], net.pg[i] - net.pd[i], 1e-7, "P balance");
                    approx(sol.q[i], net.qg[i] - net.qd[i], 1e-7, "Q balance");
                }
            }
            // Active balance holds at every non-slack bus (PV included).
            if !net.slacks.contains(&i) {
                approx(sol.p[i], net.pg[i] - net.pd[i], 1e-7, "P balance");
            }
            // Voltages stay physical.
            assert!(
                sol.vm[i] > 0.5 && sol.vm[i] < 1.5 && sol.vm[i].is_finite(),
                "vm[{i}] = {} out of range",
                sol.vm[i]
            );
        }
        // At least one bus is PV (case9 has voltage-regulating generators).
        assert!(
            (0..net.n).any(|i| layout.kind(i) == BusKind::Pv),
            "case9 should have PV buses"
        );
    }

    fn parse_case3qlim() -> AcNetwork {
        let net = crate::model::parse_matpower(CASE3QLIM).expect("parse case3qlim");
        AcNetwork::from_network(&net).expect("build AcNetwork")
    }

    #[test]
    fn newton_total_includes_both_sides_of_a_pv_to_pq_switch() {
        // Count actual Jacobian refreshes by bus type independently of the solver.
        use std::cell::Cell;
        #[derive(Default)]
        struct Count {
            pv: Cell<usize>,
            pq: Cell<usize>,
        }
        impl Formulation for Count {}
        impl AcPfFormulation for Count {
            fn injections(
                &self,
                jacobian: &PowerFlowJacobian,
                vm: &[f64],
                va: &[f64],
            ) -> Result<BusPowerInjection, String> {
                ac_injections(jacobian, vm, va)
            }
            fn jacobian(
                &self,
                jacobian: &mut PowerFlowJacobian,
                injection: &BusPowerInjection,
                layout: &AcPfLayout,
            ) -> Result<Vec<(usize, usize, f64)>, String> {
                let count = match layout.kind(1) {
                    BusKind::Pv => &self.pv,
                    BusKind::Pq => &self.pq,
                    BusKind::Slack => unreachable!(),
                };
                count.set(count.get() + 1);
                ac_jacobian(jacobian, injection, layout)
            }
        }
        let net = parse_case3qlim();
        let count = Count::default();
        let result = ac_pf(&count, &net).unwrap();
        let (pv, pq) = (count.pv.get(), count.pq.get());
        assert!(pv > 0 && pq > 0);
        assert_eq!(result.iterations, pv + pq);
        let options = AcPfOptions {
            max_iterations: pv.max(pq),
            max_q_rounds: 2,
            restarts: 0,
            ..Default::default()
        };
        let capped = ac_pf_with_options(&AcPolar, &net, AcStart::Flat, options).unwrap();
        assert_eq!(capped.iterations, pv + pq);
        assert_eq!(capped.vm, result.vm);

        let one_round = AcPfOptions {
            max_q_rounds: 1,
            ..options
        };
        let error = ac_pf_with_options(&AcPolar, &net, AcStart::Flat, one_round).unwrap_err();
        assert_eq!(error.code, ErrorCode::NotConverged);
        assert!(error.message.contains("reactive limits"));
        let unlimited = AcPfOptions {
            enforce_q_limits: false,
            ..one_round
        };
        let held = ac_pf_with_options(&AcPolar, &net, AcStart::Flat, unlimited).unwrap();
        assert_eq!(held.iterations, pv);
        assert_eq!(held.kinds[1], BusKind::Pv);
        let violation = held.q[1] + net.qd[1] - net.qmax[1];
        assert!(violation > 1e-6);
        let tolerated = AcPfOptions {
            q_limit_tolerance: violation + 1e-7,
            ..one_round
        };
        let strict = AcPfOptions {
            q_limit_tolerance: violation - 1e-7,
            ..options
        };
        assert_eq!(
            ac_pf_with_options(&AcPolar, &net, AcStart::Flat, tolerated)
                .unwrap()
                .vm,
            held.vm
        );
        assert_eq!(
            ac_pf_with_options(&AcPolar, &net, AcStart::Flat, strict)
                .unwrap()
                .vm,
            result.vm
        );
    }

    /// A PV generator that cannot supply the reactive power needed to hold its voltage
    /// setpoint hits its limit and its bus is converted PV→PQ (MATPOWER `enforce_q_lims`):
    /// the reactive output pins at `qmax` and the voltage is released below the setpoint.
    /// Widening the limit removes the conversion and the bus holds its setpoint again.
    #[test]
    fn pv_bus_switches_to_pq_at_reactive_limit() {
        let net = parse_case3qlim();
        let b2 = net.bus_ids.iter().position(|&id| id == 2).expect("bus 2");
        let qmax2: f64 = (0..net.k)
            .filter(|&g| net.gen_bus[g] == b2)
            .map(|g| net.qmax[g])
            .sum();

        let sol = ac_pf(&AcPolar::new(), &net).expect("ac power flow");
        assert!(
            sol.residual < AcPfOptions::default().tolerance,
            "residual {}",
            sol.residual
        );
        // The generator's reactive limit binds, so the bus is now PQ.
        assert_eq!(
            sol.kinds[b2],
            BusKind::Pq,
            "tight-qmax PV bus should switch to PQ"
        );
        // Its reactive generation is pinned at the ceiling and its voltage fell below the
        // 1.05 setpoint it could no longer hold.
        let qg2 = sol.q[b2] + net.qd[b2];
        approx(qg2, qmax2, 1e-5, "bus 2 reactive output pinned at qmax");
        assert!(
            sol.vm[b2] < 1.05 - 1e-4,
            "released PV voltage should fall below the setpoint, got {}",
            sol.vm[b2]
        );
        // Active balance still holds everywhere off the slack.
        for i in 0..net.n {
            if !net.slacks.contains(&i) {
                approx(sol.p[i], net.pg[i] - net.pd[i], 1e-7, "active balance");
            }
        }

        // Widen the reactive ceiling: the generator can now hold the setpoint, no switch.
        let mut wide = net.clone();
        for g in 0..wide.k {
            if wide.gen_bus[g] == b2 {
                wide.qmax[g] = 5.0;
            }
        }
        let sol_wide = ac_pf(&AcPolar::new(), &wide).expect("ac power flow (wide)");
        assert_eq!(sol_wide.kinds[b2], BusKind::Pv, "wide-limit bus stays PV");
        approx(
            sol_wide.vm[b2],
            1.05,
            1e-6,
            "wide-limit PV holds its setpoint",
        );
    }

    /// The case3qlim network with a ZIP load at the PV bus 2 and an exponential load at
    /// PQ bus 3, built for the AC power flow.
    fn case3qlim_voltage_dependent() -> AcNetwork {
        use crate::model::load_voltage::{exponential, zip};
        let mut net = crate::model::parse_matpower(CASE3QLIM).expect("parse case3qlim");
        for load in net.loads_mut() {
            load.voltage_model = Some(match load.bus.0 {
                2 => zip([8.0, 6.0, 6.0], [4.0, 3.0, 3.0], None),
                _ => exponential(80.0, 60.0, 1.7, 3.0, None),
            });
        }
        AcNetwork::from_network_pf(&net).expect("build AcNetwork")
    }

    /// (ii) The Newton Jacobian, polar part plus the load derivatives, equals the central
    /// finite difference of the mismatch, `J = −∂r/∂x`, with ZIP and exponential loads
    /// (γ ∈ {0, 0.5, 1, 1.7, 2, 3}) at PQ buses and at a PV bus, under the default typing
    /// and with the PV bus released to PQ, away from any solution.
    #[test]
    fn jacobian_with_voltage_dependent_loads_matches_finite_differences() {
        use crate::model::load_voltage::{exponential, zip};
        let raw = {
            let mut raw = crate::model::parse_matpower(crate::model::CASE9).expect("case9");
            let models = [
                zip([30.0, 40.0, 55.0], [10.0, 12.0, 8.0], None),
                exponential(90.0, 30.0, 0.5, 1.7, Some(1.02)),
                exponential(100.0, 35.0, 3.0, 0.0, None),
            ];
            for (load, model) in raw.loads_mut().iter_mut().zip(models) {
                load.voltage_model = Some(model);
            }
            // A load at a PV bus (generator bus 2), γ = 1 and 2 in the exponential form.
            let mut extra = powerio::Load::new(powerio::BusId(2), 25.0, 10.0);
            extra.voltage_model = Some(exponential(25.0, 10.0, 1.0, 2.0, None));
            raw.loads_mut().push(extra);
            raw
        };
        let model = AcNetwork::from_network_pf(&raw).expect("model");
        let exponents: Vec<f64> = model.load_terms.iter().map(|t| t.exponent).collect();
        for g in [0.5, 1.0, 1.7, 2.0, 3.0] {
            assert!(exponents.contains(&g), "γ = {g} missing: {exponents:?}");
        }
        let net = model;
        let pv = net.bus_ids.iter().position(|&id| id == 2).expect("bus 2");
        assert!(net.load_terms.iter().any(|t| t.bus == pv));

        let mut kinds_released = default_kinds(&net);
        assert_eq!(kinds_released[pv], BusKind::Pv);
        kinds_released[pv] = BusKind::Pq;
        for kinds in [default_kinds(&net), kinds_released] {
            let layout = AcPfLayout::with_kinds(&net, &kinds);
            let vm: Vec<f64> = (0..net.n).map(|b| 1.0 + 0.06 * mix(b as u64, 7)).collect();
            let va: Vec<f64> = (0..net.n).map(|b| 0.2 * mix(b as u64, 11)).collect();
            let mut jacobian = power_flow_jacobian(&net, &vm, &va).expect("jacobian");
            let injection = ac_injections(&jacobian, &vm, &va).expect("injection");
            let mut jac = ac_jacobian(&mut jacobian, &injection, &layout).expect("refresh");
            let jacobian = jacobian;
            let residual = |vm: &[f64], va: &[f64]| {
                let injection = ac_injections(&jacobian, vm, va).expect("injection");
                layout.residual(&net, &net.pg, &net.qg, vm, &injection.p, &injection.q)
            };
            jac.extend(load_jacobian(&net, &vm, &layout));
            let dim = layout.dim();
            let mut dense = vec![vec![0.0; dim]; dim];
            for (r, c, v) in jac {
                dense[r][c] += v;
            }
            let h = 1e-6;
            for b in 0..net.n {
                for (col, magnitude) in [(layout.va_col(b), false), (layout.vm_col(b), true)] {
                    let Some(c) = col else { continue };
                    let step = |s: f64| {
                        let (mut vm, mut va) = (vm.clone(), va.clone());
                        if magnitude {
                            vm[b] += s;
                        } else {
                            va[b] += s;
                        }
                        residual(&vm, &va)
                    };
                    let (plus, minus) = (step(h), step(-h));
                    for r in 0..dim {
                        let fd = -(plus[r] - minus[r]) / (2.0 * h);
                        assert!(
                            (dense[r][c] - fd).abs() < 1e-7,
                            "J[{r}][{c}] = {}, finite difference {fd}",
                            dense[r][c]
                        );
                    }
                }
            }
        }
    }

    /// (v) A ZIP load at a PV bus whose generator hits its reactive limit: the bus
    /// switches to PQ, its released voltage carries the load's voltage derivative, and
    /// the reactive output pinned at `qmax` covers the load at the released voltage.
    #[test]
    fn pv_bus_with_zip_load_switches_to_pq_at_reactive_limit() {
        let net = case3qlim_voltage_dependent();
        let b2 = net.bus_ids.iter().position(|&id| id == 2).expect("bus 2");
        let b3 = net.bus_ids.iter().position(|&id| id == 3).expect("bus 3");
        let qmax2: f64 = (0..net.k)
            .filter(|&g| net.gen_bus[g] == b2)
            .map(|g| net.qmax[g])
            .sum();
        let sol = ac_pf(&AcPolar::new(), &net).expect("ac power flow");
        assert!(sol.residual < AcPfOptions::default().tolerance);
        assert_eq!(sol.kinds[b2], BusKind::Pq);
        let v2 = sol.vm[b2];
        assert!(v2 < 1.05 - 1e-4, "released voltage {v2}");
        // Loads at the solved voltages, written out independently of the model.
        let p2 = 0.08 + 0.06 * v2 + 0.06 * v2 * v2;
        let q2 = 0.04 + 0.03 * v2 + 0.03 * v2 * v2;
        let v3 = sol.vm[b3];
        let (p3, q3) = (0.8 * v3.powf(1.7), 0.6 * v3.powf(3.0));
        approx(sol.q[b2] + q2, qmax2, 1e-7, "bus 2 reactive output at qmax");
        approx(sol.p[b2], net.pg[b2] - p2, 1e-8, "bus 2 active balance");
        approx(sol.p[b3], -p3, 1e-8, "bus 3 active balance");
        approx(sol.q[b3], -q3, 1e-8, "bus 3 reactive balance");
        // The released bus's magnitude column carries the load derivative.
        let layout = AcPfLayout::with_kinds(&net, &sol.kinds);
        let terms = load_jacobian(&net, &sol.vm, &layout);
        let c = layout.vm_col(b2).expect("released magnitude column");
        assert!(terms
            .iter()
            .any(|&(r, col, _)| col == c && Some(r) == layout.q_row(b2)));
        assert!(terms
            .iter()
            .any(|&(r, col, _)| col == c && Some(r) == layout.p_row(b2)));
        // Under the default typing bus 2 holds its voltage: no load column there.
        let held = AcPfLayout::with_kinds(&net, &default_kinds(&net));
        assert!(load_jacobian(&net, &sol.vm, &held)
            .iter()
            .all(|&(r, _, _)| Some(r) != held.p_row(b2)));
    }

    /// Star buses synthesized for a three-winding transformer start from the
    /// transformer's stored star voltage, and every stored angle is taken
    /// relative to the reference bus.
    #[test]
    fn case_start_carries_stored_star_bus_voltages() {
        let mut net = crate::model::parse_matpower(crate::model::CASE3).expect("parse");
        net.buses_mut()[0].va = 5.0;
        net.buses_mut()[1].va = 2.0;
        let windings = [1, 2, 3].map(|bus| powerio::Winding::new(powerio::BusId(bus)));
        let impedance = powerio::Impedance::new(0.02, 0.2, net.base_mva());
        let mut transformer = powerio::Transformer3W::new(windings, [impedance; 3]);
        transformer.star_vm = 0.98;
        transformer.star_va = -1.5;
        net.transformers_3w_mut().push(transformer);
        let module = crate::ir::serialize_module(&powerio::PioModule::new(
            powerio::PioValue::BalancedNetwork(net.clone()),
        ))
        .unwrap();
        let request = r#"{"formulation":"acpf","start":"case"}"#;
        let output = crate::solve_module_output_json(&module, request).unwrap();
        let solved: crate::SolveOutput = serde_json::from_str(&output).unwrap();
        assert_eq!(
            solved.response.initialization.unwrap().used,
            AcPfStartStrategy::Case
        );
        let star = solved
            .response
            .injections
            .unwrap()
            .into_iter()
            .find(|v| v.bus == 4)
            .unwrap();
        assert!(star.p.abs() < 1e-6 && star.q.abs() < 1e-6);
        let study = crate::Study::new(&module, crate::Problem::AcPf).unwrap();
        let saved = study.save_solution_module().unwrap();
        let powerio::PioValue::AcPfSolution(solution) =
            crate::ir::deserialize_module(&saved).unwrap().into_value()
        else {
            panic!("expected AC power flow solution");
        };
        let terminal = &solution.three_winding_transformer_terminal_powers()[0];
        let branches = study.solution().flows.as_ref().unwrap();
        for (i, branch) in branches[net.branches().len()..].iter().enumerate() {
            approx(terminal.p_mw[i], branch.pf, 1e-8, "winding MW");
            approx(terminal.q_mvar[i], branch.qf.unwrap(), 1e-8, "winding MVAr");
        }

        let model = AcNetwork::from_network(&net).expect("model");

        let star = (0..model.n)
            .find(|&b| model.bus_source_rows[b].is_none())
            .expect("star bus");
        approx(model.vm_case[star], 0.98, 1e-12, "star magnitude");
        approx(
            model.va_case[star],
            (-1.5_f64).to_radians(),
            1e-12,
            "star angle",
        );

        let (vm, va) = case_start(&model);
        approx(vm[star], 0.98, 1e-12, "star start magnitude");
        // The legacy model's reference angle is zero, so stored angles are read
        // against the stored slack angle of 5 degrees.
        approx(va[model.slacks[0]], 0.0, 1e-12, "slack start angle");
        approx(va[star], (-6.5_f64).to_radians(), 1e-12, "star start angle");
        let bus2 = model.bus_ids.iter().position(|&id| id == 2).expect("bus 2");
        approx(
            va[bus2],
            (-3.0_f64).to_radians(),
            1e-12,
            "bus 2 start angle",
        );

        let sol = ac_pf_with_start(&AcPolar::new(), &model, AcStart::Case).expect("solve");
        let flat = ac_pf(&AcPolar::new(), &model).expect("flat solve");
        for b in 0..model.n {
            approx(sol.vm[b], flat.vm[b], 1e-8, "same vm");
            approx(sol.va[b], flat.va[b], 1e-8, "same va");
        }
    }
}
