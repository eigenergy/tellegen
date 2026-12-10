//! DC OPF: the B-theta linear program assembled into Clarabel standard form, its
//! dual readout, and the DC entry points. The variable and constraint layout here
//! is what the [`crate::sens`] KKT mirrors block-for-block.

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use clarabel::solver::SupportedConeT::{self, NonnegativeConeT, ZeroConeT};

use crate::formulation::Dc;
use crate::model::{csr_row, DcNetwork};
use crate::solve::{run, RawSolution, SolveIteration};

use super::{build_opf, OpfFormulation, OpfProgram, ProgramBuilder};

/// Primal and dual solution of the DC OPF, in per unit. `nu_bal` is the
/// marginal objective change for added demand; divide by `base_mva` to express
/// it per MW. `objective` includes
/// each generator's constant (no-load) cost term, so it is comparable to a
/// reference OPF objective that includes it — the constant does not enter the QP
/// (it cannot move the argmin), so it is added back on at readout, as the SOCWR
/// readout does.
#[derive(Clone)]
#[cfg_attr(not(feature = "sensitivity"), allow(dead_code))]
pub struct DcOpfSolution {
    pub(crate) optimal: bool,
    pub(crate) dual_objective: f64,
    pub va: Vec<f64>,
    pub pg: Vec<f64>,
    pub f: Vec<f64>,
    pub psh: Vec<f64>,
    pub nu_bal: Vec<f64>,
    pub lam_ub: Vec<f64>,
    pub lam_lb: Vec<f64>,
    pub rho_ub: Vec<f64>,
    pub rho_lb: Vec<f64>,
    pub mu_ub: Vec<f64>,
    pub mu_lb: Vec<f64>,
    pub gamma_ub: Vec<f64>,
    pub gamma_lb: Vec<f64>,
    pub objective: f64,
    pub iterations: Vec<SolveIteration>,
    /// Epigraph primal and segment duals aligned with generator columns. These
    /// private solver records let the implicit KKT mirror the exact piecewise
    /// linear objective.
    pub(crate) cost_epigraph: Vec<Option<f64>>,
    pub(crate) cost_segment_duals: Vec<Option<Vec<f64>>>,
    /// The solves that produced this solution, when a request's limit options
    /// asked for them.
    pub(crate) limit_rounds: Option<Vec<crate::api::LimitRound>>,
    /// Per unit value of each caller-supplied linear row, aligned with
    /// `DcNetwork::linear_rows`.
    pub(crate) linear_values: Vec<f64>,
    /// Signed dual of each caller-supplied linear row: the upper limit's dual
    /// minus the lower limit's (the equality dual for an equality row). It is
    /// `-d objective / d limit` in per unit, positive when the upper limit binds.
    pub(crate) linear_duals: Vec<f64>,
}

impl DcOpfSolution {
    /// Marginal objective change per added MW at each bus
    /// (`nu_bal / base_mva`), in dense bus index order.
    pub fn nodal_marginal_values(&self, base_mva: f64) -> Vec<f64> {
        self.nu_bal.iter().map(|v| v / base_mva).collect()
    }
}

/// Row and column offsets of the DC OPF program, derived from the network sizes.
/// Variables are `x = [va(n), pg(k), f(m), psh(s), t(k_pwl)]`, where `psh` holds a
/// shedding variable only for a bus whose shedding cap is positive (none unless
/// shedding is allowed) and `t` one cost epigraph variable for each piecewise
/// generator. Constraint rows are the equalities first (zero cone: power balance,
/// flow definition, one reference row per reference bus), then the inequalities
/// (nonnegative cone: line limits, generator limits, shedding bounds, phase limits,
/// piecewise cost segments), each block contiguous. An inactive limit, and the
/// bounds of a shedding variable pinned at zero, get no row at all: the readout
/// reports a zero multiplier for them, which is what the KKT system in
/// [`crate::sens`] expects of a limit that does not bind. Caller-supplied linear
/// rows follow the piecewise cost rows: their equalities in a second zero cone,
/// then their limits in a second nonnegative cone, so a request without them
/// keeps the base layout exactly. The assembly scatters by these offsets and the
/// readout uses the same layout.
struct OpfLayout {
    n: usize,
    k: usize,
    m: usize,
    n_ref: usize,
    n_eq: usize,
    n_ineq: usize,
    /// Upper-limit row of each branch's flow limit; its lower-limit row follows
    /// `n_line` rows later. `None` for an inactive limit.
    line_rows: Vec<Option<usize>>,
    n_line: usize,
    /// Upper-bound row of each generator's output limits; the lower bound
    /// follows `n_gen_rows` rows later.
    gen_rows: Vec<Option<usize>>,
    n_gen_rows: usize,
    /// Column and upper-bound row of each bus's shedding variable; the lower
    /// bound follows `n_shed` rows later. `None` where shedding is pinned at zero.
    shed_columns: Vec<Option<usize>>,
    shed_rows: Vec<Option<usize>>,
    n_shed: usize,
    /// Upper-limit row of each branch's angle-difference limit; the lower limit
    /// follows `n_phase` rows later.
    phase_rows: Vec<Option<usize>>,
    n_phase: usize,
    nvar: usize,
    cost_columns: Vec<Option<usize>>,
    cost_row_starts: Vec<Option<usize>>,
    linear_rows: Vec<LinearRowIndex>,
    n_linear_eq: usize,
    n_linear_ineq: usize,
}

/// Program rows of one caller-supplied linear constraint: one equality row, or
/// an upper and/or a lower inequality row.
#[derive(Clone, Copy, Default)]
struct LinearRowIndex {
    equality: Option<usize>,
    upper: Option<usize>,
    lower: Option<usize>,
}

/// Number the `true` entries of `mask` from `start`: each gets the next index,
/// each `false` entry `None`. Returns the numbering and the count numbered.
fn number_active(mask: impl Iterator<Item = bool>, start: usize) -> (Vec<Option<usize>>, usize) {
    let mut next = start;
    let numbered = mask
        .map(|active| {
            active.then(|| {
                next += 1;
                next - 1
            })
        })
        .collect();
    (numbered, next - start)
}

impl OpfLayout {
    fn dc(dc: &DcNetwork) -> Self {
        let (n, m, k) = (dc.n, dc.m, dc.k);
        let n_ref = dc.ref_buses.len();
        let n_eq = n + m + n_ref;
        let (line_rows, n_line) = number_active(dc.thermal_limit_active.iter().copied(), n_eq);
        let (gen_rows, n_gen_rows) = number_active(
            dc.generator_capability_active.iter().copied(),
            n_eq + 2 * n_line,
        );
        let sheddable = (0..n).map(|i| dc.shed_cap(i) > 0.0);
        let (shed_columns, n_shed) = number_active(sheddable.clone(), n + k + m);
        let (shed_rows, _) = number_active(sheddable, n_eq + 2 * n_line + 2 * n_gen_rows);
        let (phase_rows, n_phase) = number_active(
            dc.angle_bound_active.iter().copied(),
            n_eq + 2 * n_line + 2 * n_gen_rows + 2 * n_shed,
        );
        let mut next_column = n + k + m + n_shed;
        let mut next_cost_row = n_eq + 2 * (n_line + n_gen_rows + n_shed + n_phase);
        let mut cost_columns = Vec::with_capacity(k);
        let mut cost_row_starts = Vec::with_capacity(k);
        for cost in &dc.piecewise_costs {
            if let Some(cost) = cost {
                cost_columns.push(Some(next_column));
                cost_row_starts.push(Some(next_cost_row));
                next_column += 1;
                next_cost_row += cost.segment_count();
            } else {
                cost_columns.push(None);
                cost_row_starts.push(None);
            }
        }
        let n_ineq = next_cost_row - n_eq;
        let n_linear_eq = dc
            .linear_rows
            .iter()
            .filter(|row| row.is_equality())
            .count();
        let mut next_linear_eq = next_cost_row;
        let mut next_linear_ineq = next_cost_row + n_linear_eq;
        let take = |next: &mut usize| {
            let at = *next;
            *next += 1;
            Some(at)
        };
        let linear_rows = dc
            .linear_rows
            .iter()
            .map(|row| {
                if row.is_equality() {
                    LinearRowIndex {
                        equality: take(&mut next_linear_eq),
                        ..LinearRowIndex::default()
                    }
                } else {
                    LinearRowIndex {
                        equality: None,
                        upper: row.upper_mw.and_then(|_| take(&mut next_linear_ineq)),
                        lower: row.lower_mw.and_then(|_| take(&mut next_linear_ineq)),
                    }
                }
            })
            .collect();
        let n_linear_ineq = next_linear_ineq - next_cost_row - n_linear_eq;
        OpfLayout {
            n,
            k,
            m,
            n_ref,
            n_eq,
            n_ineq,
            line_rows,
            n_line,
            gen_rows,
            n_gen_rows,
            shed_columns,
            shed_rows,
            n_shed,
            phase_rows,
            n_phase,
            nvar: next_column,
            cost_columns,
            cost_row_starts,
            linear_rows,
            n_linear_eq,
            n_linear_ineq,
        }
    }
    fn nvar(&self) -> usize {
        self.nvar
    }
    fn ncon(&self) -> usize {
        self.n_eq + self.n_ineq + self.n_linear_eq + self.n_linear_ineq
    }
    /// The cone partition in row order. The caller-supplied blocks are left out
    /// when empty.
    fn cones(&self) -> Vec<SupportedConeT<f64>> {
        let mut cones = vec![ZeroConeT(self.n_eq), NonnegativeConeT(self.n_ineq)];
        if self.n_linear_eq > 0 {
            cones.push(ZeroConeT(self.n_linear_eq));
        }
        if self.n_linear_ineq > 0 {
            cones.push(NonnegativeConeT(self.n_linear_ineq));
        }
        cones
    }
    fn col_va(&self, i: usize) -> usize {
        i
    }
    fn col_pg(&self, j: usize) -> usize {
        self.n + j
    }
    fn col_f(&self, e: usize) -> usize {
        self.n + self.k + e
    }
    fn col_psh(&self, i: usize) -> Option<usize> {
        self.shed_columns[i]
    }
    fn r_pb(&self, i: usize) -> usize {
        i
    }
    fn r_fd(&self, e: usize) -> usize {
        self.n + e
    }
    fn r_ref(&self, reference: usize) -> usize {
        debug_assert!(reference < self.n_ref);
        self.n + self.m + reference
    }
    fn r_lineub(&self, e: usize) -> Option<usize> {
        self.line_rows[e]
    }
    fn r_linelb(&self, e: usize) -> Option<usize> {
        self.line_rows[e].map(|row| row + self.n_line)
    }
    fn r_genub(&self, j: usize) -> Option<usize> {
        self.gen_rows[j]
    }
    fn r_genlb(&self, j: usize) -> Option<usize> {
        self.gen_rows[j].map(|row| row + self.n_gen_rows)
    }
    fn r_shedub(&self, i: usize) -> Option<usize> {
        self.shed_rows[i]
    }
    fn r_shedlb(&self, i: usize) -> Option<usize> {
        self.shed_rows[i].map(|row| row + self.n_shed)
    }
    fn r_phaseub(&self, e: usize) -> Option<usize> {
        self.phase_rows[e]
    }
    fn r_phaselb(&self, e: usize) -> Option<usize> {
        self.phase_rows[e].map(|row| row + self.n_phase)
    }
    fn col_cost(&self, generator: usize) -> Option<usize> {
        self.cost_columns[generator]
    }
    fn r_cost_segment(&self, generator: usize, segment: usize) -> Option<usize> {
        self.cost_row_starts[generator].map(|start| start + segment)
    }
}

/// The size of the DC OPF program for `model`: `(variables, constraint rows)`.
pub(crate) fn dc_opf_size(model: &DcNetwork) -> (usize, usize) {
    let lay = OpfLayout::dc(model);
    (lay.nvar(), lay.ncon())
}

impl OpfFormulation for Dc {
    fn assemble_opf(&self, dc: &DcNetwork) -> OpfProgram {
        let lay = OpfLayout::dc(dc);
        let mut prog = ProgramBuilder::new(lay.nvar(), lay.ncon());
        let fixed_withdrawal = dc.current_fixed_withdrawal();

        // An MW-minimizing diagnostic has no generation-cost term.
        if !dc.service_only_objective {
            for j in 0..dc.k {
                prog.quad(lay.col_pg(j), 2.0 * dc.cq[j]);
                prog.lin(lay.col_pg(j), dc.cl[j]);
                if let Some(column) = lay.col_cost(j) {
                    prog.lin(column, 1.0);
                }
            }
        }
        for i in 0..dc.n {
            if let Some(column) = lay.col_psh(i) {
                prog.lin(column, dc.c_shed[i]);
            }
        }

        // Power balance: G_inc g + psh - L theta = fixed_withdrawal.
        for (i, &withdrawal) in fixed_withdrawal.iter().enumerate() {
            if let Some(column) = lay.col_psh(i) {
                prog.a(lay.r_pb(i), column, 1.0);
            }
            prog.rhs(lay.r_pb(i), withdrawal);
        }
        for j in 0..dc.k {
            prog.a(lay.r_pb(dc.gen_bus[j]), lay.col_pg(j), 1.0);
        }
        // Power balance: -L theta, PowerIO's DC bus susceptance matrix.
        for i in 0..dc.n {
            for (j, value) in csr_row(&dc.laplacian, i) {
                prog.a(lay.r_pb(i), lay.col_va(j), -value);
            }
        }
        // Per-branch rows: flow definition, line limits, and
        // phase-angle-difference limits.
        for e in 0..dc.m {
            // Flow definition: f - Bf theta = flow_offset, with PowerIO's
            // branch flow matrix `Bf = diag(-b) A'`.
            prog.a(lay.r_fd(e), lay.col_f(e), 1.0);
            for (bus, value) in csr_row(&dc.branch_flow_matrix, e) {
                prog.a(lay.r_fd(e), lay.col_va(bus), -value);
            }
            prog.rhs(lay.r_fd(e), dc.flow_offset[e]);
            // An inactive limit has no row (see `OpfLayout`).
            if let (Some(ub), Some(lb)) = (lay.r_lineub(e), lay.r_linelb(e)) {
                prog.a(ub, lay.col_f(e), 1.0);
                prog.rhs(ub, dc.fmax[e]);
                prog.a(lb, lay.col_f(e), -1.0);
                prog.rhs(lb, dc.fmax[e]);
            }
            // Phase angle difference limits: A' theta within [angmin, angmax],
            // read from PowerIO's incidence.
            if let (Some(ub), Some(lb)) = (lay.r_phaseub(e), lay.r_phaselb(e)) {
                for (bus, sign) in csr_row(&dc.branch_incidence, e) {
                    prog.a(ub, lay.col_va(bus), sign);
                    prog.a(lb, lay.col_va(bus), -sign);
                }
                prog.rhs(ub, dc.angmax[e]);
                prog.rhs(lb, -dc.angmin[e]);
            }
        }
        // Reference buses: theta[ref] = 0 in every island.
        for (reference, &bus) in dc.ref_buses.iter().enumerate() {
            prog.a(lay.r_ref(reference), lay.col_va(bus), 1.0);
        }
        // Generation limits: g <= gmax and -g <= -gmin
        for j in 0..dc.k {
            if let (Some(ub), Some(lb)) = (lay.r_genub(j), lay.r_genlb(j)) {
                prog.a(ub, lay.col_pg(j), 1.0);
                prog.rhs(ub, dc.gmax[j]);
                prog.a(lb, lay.col_pg(j), -1.0);
                prog.rhs(lb, -dc.gmin[j]);
            }
        }
        // Shedding bounds: 0 <= psh <= max(d, 0) when shedding is allowed. A bus
        // that cannot shed has no variable, so an unservable case reports
        // infeasible instead of shedding.
        for i in 0..dc.n {
            if let (Some(column), Some(ub), Some(lb)) =
                (lay.col_psh(i), lay.r_shedub(i), lay.r_shedlb(i))
            {
                prog.a(ub, column, 1.0);
                prog.rhs(ub, dc.shed_cap(i));
                prog.a(lb, column, -1.0);
                prog.rhs(lb, 0.0);
            }
        }

        // Convex piecewise linear generator costs. One epigraph variable per
        // such generator is bounded below by every declared segment line.
        for (generator, cost) in dc.piecewise_costs.iter().enumerate() {
            let Some(cost) = cost else {
                continue;
            };
            let column = lay.col_cost(generator).expect("piecewise cost column");
            for segment in 0..cost.segment_count() {
                let row = lay
                    .r_cost_segment(generator, segment)
                    .expect("piecewise cost row");
                prog.a(row, lay.col_pg(generator), cost.slopes[segment]);
                prog.a(row, column, -1.0);
                prog.rhs(row, -cost.intercepts[segment]);
            }
        }

        // Caller-supplied linear rows over the flow and dispatch columns. An upper
        // limit is `a'x <= upper`, a lower limit `-a'x <= -lower`, and an equality
        // `a'x = lower`, each limit in per unit.
        for (row, index) in dc.linear_rows.iter().zip(&lay.linear_rows) {
            let mut write = |r: usize, sign: f64, limit_mw: f64| {
                for &(e, coefficient) in &row.flow {
                    prog.a(r, lay.col_f(e), sign * coefficient);
                }
                for &(j, coefficient) in &row.generation {
                    prog.a(r, lay.col_pg(j), sign * coefficient);
                }
                prog.rhs(r, sign * limit_mw / dc.base_mva);
            };
            if let (Some(r), Some(limit)) = (index.equality, row.lower_mw) {
                write(r, 1.0, limit);
            }
            if let (Some(r), Some(limit)) = (index.upper, row.upper_mw) {
                write(r, 1.0, limit);
            }
            if let (Some(r), Some(limit)) = (index.lower, row.lower_mw) {
                write(r, -1.0, limit);
            }
        }

        prog.finish(lay.cones())
    }
}

/// Read the raw Clarabel primal/dual vectors back into a [`DcOpfSolution`].
///
/// Equality duals carry the Clarabel sign flip (`nu = -z`); the non-negative
/// inequality duals map straight across. The g-stationarity
/// `2 cq g + cl = G_inc' nu_bal` then makes `nu_bal` the (positive) marginal cost,
/// i.e. the LMP. A limit without a row reads a zero multiplier. A bus without a
/// shedding variable reads `psh = 0` and the lower-bound multiplier its
/// stationarity `c_shed - nu_bal + mu_ub - mu_lb = 0` would carry, the folded
/// value the KKT snap gives a pinned shedding variable. A caller-supplied row's
/// signed dual is `z` of its upper (or equality) row minus `z` of its lower row:
/// every row reads `A x + s = b`, so `-z` is the objective's derivative with
/// respect to that row's `b`.
fn read_dc_solution(dc: &DcNetwork, raw: &RawSolution) -> DcOpfSolution {
    let lay = OpfLayout::dc(dc);
    let pg: Vec<f64> = (0..dc.k).map(|j| raw.x[lay.col_pg(j)]).collect();
    let f: Vec<f64> = (0..dc.m).map(|e| raw.x[lay.col_f(e)]).collect();
    let (n, m, k) = (dc.n, dc.m, dc.k);
    let x = &raw.x;
    let z = &raw.z;
    let dual = |row: Option<usize>| row.map_or(0.0, |r| z[r]);
    let nu_bal: Vec<f64> = (0..n).map(|i| -z[lay.r_pb(i)]).collect();
    let declared_objective = match dc.objective {
        powerio_matrix::PreparedObjective::Feasibility => 0.0,
        powerio_matrix::PreparedObjective::NetworkGeneratorCost => {
            (0..k).map(|j| dc.generator_cost(j, x[lay.col_pg(j)])).sum()
        }
        _ => raw.objective,
    };
    let linear_values = dc
        .linear_rows
        .iter()
        .map(|row| row.evaluate(&f, &pg))
        .collect();
    let linear_duals = lay
        .linear_rows
        .iter()
        .map(|index| dual(index.equality) + dual(index.upper) - dual(index.lower))
        .collect();
    DcOpfSolution {
        optimal: raw.optimal,
        dual_objective: raw.dual_objective,
        va: (0..n).map(|i| x[lay.col_va(i)]).collect(),
        pg,
        f,
        psh: (0..n)
            .map(|i| lay.col_psh(i).map_or(0.0, |column| x[column]))
            .collect(),
        lam_ub: (0..m).map(|e| dual(lay.r_lineub(e))).collect(),
        lam_lb: (0..m).map(|e| dual(lay.r_linelb(e))).collect(),
        rho_ub: (0..k).map(|j| dual(lay.r_genub(j))).collect(),
        rho_lb: (0..k).map(|j| dual(lay.r_genlb(j))).collect(),
        mu_ub: (0..n).map(|i| dual(lay.r_shedub(i))).collect(),
        mu_lb: (0..n)
            .map(|i| match lay.r_shedlb(i) {
                Some(row) => z[row],
                None => dc.c_shed[i] - nu_bal[i],
            })
            .collect(),
        gamma_ub: (0..m).map(|e| dual(lay.r_phaseub(e))).collect(),
        gamma_lb: (0..m).map(|e| dual(lay.r_phaselb(e))).collect(),
        nu_bal,
        objective: declared_objective,
        iterations: raw.iterations.clone(),
        cost_epigraph: (0..k)
            .map(|generator| lay.col_cost(generator).map(|column| x[column]))
            .collect(),
        cost_segment_duals: (0..k)
            .map(|generator| {
                dc.piecewise_costs[generator].as_ref().map(|cost| {
                    (0..cost.segment_count())
                        .map(|segment| {
                            z[lay
                                .r_cost_segment(generator, segment)
                                .expect("piecewise cost row")]
                        })
                        .collect()
                })
            })
            .collect(),
        limit_rounds: None,
        linear_values,
        linear_duals,
    }
}

/// Solve the DC OPF for `model`: build the program over [`Dc`], solve it, and read
/// back the dispatch, flows, shedding, and the full dual set (including the nodal
/// price `nu_bal`). This uncancellable convenience entry exists for numerical
/// tests; product paths use [`dc_opf_cancellable`].
#[cfg(test)]
pub(crate) fn dc_opf(model: &DcNetwork) -> Result<DcOpfSolution, crate::EngineError> {
    dc_opf_cancellable(model, None)
}

/// As [`dc_opf`], but `cancel` (when present) is polled once per interior-point
/// iteration; flipping it true halts the solve at the next iteration and returns
/// `Err`. The server uses this to drop a solve that has timed out or whose client
/// disconnected, releasing the solver permit instead of running to convergence.
pub(crate) fn dc_opf_cancellable(
    model: &DcNetwork,
    cancel: Option<Arc<AtomicBool>>,
) -> Result<DcOpfSolution, crate::EngineError> {
    let prog = build_opf(&Dc::new(), model);
    let raw = run(&prog, cancel)?;
    Ok(read_dc_solution(model, &raw))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{parse_case3, DcNetwork, CASE3};

    fn piecewise_case3() -> DcNetwork {
        let text = CASE3
            .replace(" 2 0 0 3 0.11  5   0;", " 1 0 0 3 0 0 50 5 250 405;")
            .replace(" 2 0 0 3 0.085 1.2 0;", " 1 0 0 2 0 0 270 135;");
        let network = crate::model::parse_matpower(&text).expect("parse piecewise case3");
        DcNetwork::from_network(&network).expect("prepare piecewise case3")
    }

    #[test]
    fn uncongested_three_bus_economic_dispatch() {
        let dc = parse_case3();
        let sol = dc_opf(&dc).expect("solve");

        // DC power balance is lossless: sum(pg) + sum(psh) == sum(demand).
        let total_pg: f64 = sol.pg.iter().sum();
        let total_psh: f64 = sol.psh.iter().sum();
        let total_d: f64 = dc.prep.p_d.iter().sum();
        assert!(
            (total_pg + total_psh - total_d).abs() < 1e-6,
            "balance: pg {total_pg} + psh {total_psh} != d {total_d}"
        );
        // Ample capacity, so nothing is shed.
        for &p in &sol.psh {
            assert!(p.abs() < 1e-6, "unexpected shedding {p}");
        }

        // Uncongested: LMPs are positive, near-equal, and at the analytic
        // marginal value (~11.49).
        let lmp = sol.nodal_marginal_values(dc.base_mva);
        let lo = lmp.iter().cloned().fold(f64::INFINITY, f64::min);
        let hi = lmp.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
        assert!(lo > 0.0, "LMP must be positive, got {lo}");
        assert!(
            hi - lo < 0.05,
            "uncongested LMPs should be ~equal: {lo}..{hi}"
        );
        assert!((lo - 11.49).abs() < 0.5, "LMP {lo} not near analytic 11.49");

        // Flows obey the complete affine definition, PowerIO's
        // `calc_branch_flow` at the solved angles.
        let expected = dc.branch_flow(&sol.va);
        for (e, (flow, expected)) in sol.f.iter().zip(&expected).enumerate() {
            assert!((flow - expected).abs() < 1e-6, "flow def mismatch at {e}");
        }
    }

    #[test]
    fn marginal_cost_equals_nodal_price() {
        let dc = parse_case3();
        let sol = dc_opf(&dc).expect("solve");
        // Both generators are interior (between gmin and gmax), so generator
        // stationarity reduces to 2 cq g + cl == nu_bal at the gen bus. This is
        // the LMP sign and scale, independent of the analytic dispatch.
        for j in 0..dc.k {
            let mc = 2.0 * dc.cq[j] * sol.pg[j] + dc.cl[j];
            let nu = sol.nu_bal[dc.gen_bus[j]];
            assert!((mc - nu).abs() < 1e-3, "gen {j}: MC {mc} != nu_bal {nu}");
        }
        // Inequality duals are non-negative (standard KKT convention).
        let ineq = sol
            .lam_ub
            .iter()
            .chain(&sol.lam_lb)
            .chain(&sol.rho_ub)
            .chain(&sol.rho_lb)
            .chain(&sol.mu_ub)
            .chain(&sol.mu_lb)
            .chain(&sol.gamma_ub)
            .chain(&sol.gamma_lb);
        for v in ineq {
            assert!(*v > -1e-6, "inequality dual is negative: {v}");
        }
    }

    #[test]
    fn convex_piecewise_cost_uses_the_declared_epigraph() {
        let dc = piecewise_case3();
        let sol = dc_opf(&dc).expect("solve piecewise case3");

        // Generator 0 costs $0.10/MW through 50 MW and $2/MW after it;
        // generator 1 costs $0.50/MW. The exact optimum is therefore the
        // declared kink followed by 40 MW from generator 1.
        assert!((sol.pg[0] - 0.5).abs() < 1e-6, "pg0 = {}", sol.pg[0]);
        assert!((sol.pg[1] - 0.4).abs() < 1e-6, "pg1 = {}", sol.pg[1]);
        assert!(
            (sol.objective - 25.0).abs() < 1e-5,
            "objective = {}",
            sol.objective
        );

        for generator in 0..dc.k {
            let epigraph = sol.cost_epigraph[generator].expect("epigraph primal");
            let declared = dc.generator_cost(generator, sol.pg[generator]);
            assert!(
                (epigraph - declared).abs() < 1e-6,
                "generator {generator}: epigraph {epigraph}, declared {declared}"
            );
            let dual_sum: f64 = sol.cost_segment_duals[generator]
                .as_ref()
                .expect("segment duals")
                .iter()
                .sum();
            assert!(
                (dual_sum - 1.0).abs() < 1e-6,
                "generator {generator}: segment dual sum {dual_sum}"
            );
        }
    }

    #[test]
    fn inactive_limits_and_pinned_shedding_take_no_rows() {
        let mut dc = parse_case3();
        let (n, m, k) = (dc.n, dc.m, dc.k);
        // Every limit active and shedding pinned: no shedding columns or rows.
        let (variables, rows) = dc_opf_size(&dc);
        assert_eq!(variables, n + k + m);
        assert_eq!(rows, (n + m + 1) + 2 * m + 2 * k + 2 * m);
        // Inactive limits drop their row pairs; allowed shedding adds a column
        // and a row pair at the one bus with load.
        dc.thermal_limit_active[0] = false;
        dc.angle_bound_active.fill(false);
        dc.allow_shed = true;
        let (variables, rows) = dc_opf_size(&dc);
        assert_eq!(variables, n + k + m + 1);
        assert_eq!(rows, (n + m + 1) + 2 * (m - 1) + 2 * k + 2);
        let sol = dc_opf(&dc).expect("solve");
        assert_eq!(sol.lam_ub[0], 0.0);
        assert_eq!(sol.gamma_lb, vec![0.0; m]);
        assert_eq!(sol.psh[0], 0.0);
    }

    #[test]
    fn load_shedding_when_capacity_is_short() {
        // Generation capacity (0.8 pu) below the 0.9 pu load forces the optimum to
        // shed: both generators pin at gmax and the 0.1 pu deficit is shed at the
        // load bus, the regime the served cases never reach.
        let mut dc = parse_case3();
        dc.gmax = vec![0.4, 0.4];
        dc.allow_shed = true;
        let sol = dc_opf(&dc).expect("solve");

        let total_pg: f64 = sol.pg.iter().sum();
        let total_psh: f64 = sol.psh.iter().sum();
        let total_d: f64 = dc.prep.p_d.iter().sum();
        assert!(
            (total_pg + total_psh - total_d).abs() < 1e-6,
            "balance with shedding: pg {total_pg} + psh {total_psh} != d {total_d}"
        );
        assert!(
            (total_pg - 0.8).abs() < 1e-4,
            "generation should saturate at capacity, got {total_pg}"
        );
        assert!(
            (total_psh - 0.1).abs() < 1e-4,
            "should shed the 0.1 pu deficit, got {total_psh}"
        );
        // The shedding lands at the load bus (dense index 1).
        assert!(sol.psh[1] > 1e-3, "expected shedding at the load bus");
    }

    #[test]
    fn solves_a_real_case() {
        // ACTIVSg200 solve smoke test: confirms Clarabel handles a full network
        // and the power-balance identity holds. Skips if the data is absent.
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../data/ACTIVSg200/case_ACTIVSg200.m"
        );
        let Ok(text) = std::fs::read_to_string(path) else {
            eprintln!("skipping solves_a_real_case: {path} not found");
            return;
        };
        let net = crate::model::parse_matpower(&text).expect("parse ACTIVSg200");
        let dc = DcNetwork::from_network(&net).expect("build DcNetwork");
        let sol = dc_opf(&dc).expect("solve ACTIVSg200");

        // Power balance identity: sum(pg) + sum(psh) == sum(demand).
        let total_pg: f64 = sol.pg.iter().sum();
        let total_psh: f64 = sol.psh.iter().sum();
        let total_d: f64 = dc.prep.p_d.iter().sum();
        assert!(
            (total_pg + total_psh - total_d).abs() < 1e-5,
            "balance off: pg {total_pg} + psh {total_psh} vs d {total_d}"
        );
        // Every LMP is finite.
        let lmp = sol.nodal_marginal_values(dc.base_mva);
        assert_eq!(lmp.len(), dc.n);
        for v in &lmp {
            assert!(v.is_finite(), "non-finite LMP {v}");
        }
    }

    #[test]
    fn objective_matches_reference_including_constant_cost() {
        // Regression for the dropped-c0 bug: the DC OPF objective must include each
        // generator's constant (no-load) cost term, not just cq g^2 + cl g. Reference
        // value from PowerModels.jl + IPOPT on the same file (`run_dc` on
        // `case_ACTIVSg500.m`), which includes the constant term: $70,784.49. Before
        // the fix, tellegen reported $54,397.5 here — a case-dependent 1.3x
        // understatement from silently discarding c0. Skips if the data is absent.
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../data/ACTIVSg500/case_ACTIVSg500.m"
        );
        let Ok(text) = std::fs::read_to_string(path) else {
            eprintln!(
                "skipping objective_matches_reference_including_constant_cost: {path} not found"
            );
            return;
        };
        let net = crate::model::parse_matpower(&text).expect("parse ACTIVSg500");
        let dc = DcNetwork::from_network(&net).expect("build DcNetwork");
        let sol = dc_opf(&dc).expect("solve ACTIVSg500");

        let reference = 70_784.49;
        let rel = (sol.objective - reference).abs() / reference;
        assert!(
            rel < 1e-3,
            "objective {} vs PowerModels.jl/IPOPT reference {reference} (rel err {rel})",
            sol.objective
        );
    }

    #[test]
    fn cats_objective_matches_reference_after_the_jumper_fix() {
        // Regression for the near-zero-impedance-jumper bug (see
        // `model::dc::tests::near_zero_impedance_jumper_is_a_tie_not_an_open_circuit`).
        // Before the fix, 11 of CaliforniaTestSystem.m's 10,823 branches — bus-splitting
        // jumpers with real but tiny impedance (z^2 as low as ~1.5e-12) — fell below the
        // old `MIN_Z_SQUARED = 1e-10` guard and were dropped to `b = 0`, an open circuit.
        // That wrongly disconnected the two buses they tie, and tellegen's DC OPF
        // objective came out $1,131.38/h (1.50e-3 relative) above the PowerModels.jl +
        // IPOPT reference: $753,291.87 vs $752,160.49 — 100-1000x the relative gap seen
        // on the other three demo cases (ACTIVSg200/500, Texas7k), none of which have any
        // branch below that threshold. After the fix, the gap closes to the same
        // solver-tolerance band as the other cases (~2e-6 relative here).
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../data/CATS/CaliforniaTestSystem.m"
        );
        let Ok(text) = std::fs::read_to_string(path) else {
            eprintln!(
                "skipping cats_objective_matches_reference_after_the_jumper_fix: {path} not found"
            );
            return;
        };
        let net = crate::model::parse_matpower(&text).expect("parse CATS");
        let dc = DcNetwork::from_network(&net).expect("build DcNetwork");
        let sol = dc_opf(&dc).expect("solve CATS DC OPF");

        let reference = 752_160.49;
        let rel = (sol.objective - reference).abs() / reference;
        assert!(
            rel < 1e-4,
            "objective {} vs PowerModels.jl/IPOPT reference {reference} (rel err {rel})",
            sol.objective
        );
    }
}
