//! The nonconvex flow formulations of WaterModels.jl, NC and NCD, as
//! nonlinear programs with complementarity constraints on POUNCE.
//!
//! Both state the hydraulic laws directly, with junction heads as primal
//! variables, rather than as optimality conditions of the content model:
//!
//! * **NC** keeps one signed flow per link. A two-sided link (a pipe, an
//!   open valve) imposes `h_from − h_to = φ(q)` as an equality, with
//!   `φ(q) = r q|q|^(α−1) + m q|q|`.
//! * **NCD** splits each two-sided flow by direction, `q = q⁺ − q⁻` with
//!   `q⁺, q⁻ ≥ 0`, imposes `h_from − h_to = φ(q⁺) − φ(q⁻)`, and makes the
//!   directions exclusive by `q⁺ ⟂ q⁻`. WaterModels.jl writes the same
//!   exclusion with a direction binary; the complementarity pair is its
//!   continuous counterpart.
//!
//! In both, a link that carries flow one way only (a check valve or a
//! pump) and an emitter are complementarity pairs, which is what EPANET's
//! status logic computes:
//!
//! ```text
//! 0 ≤ q  ⟂  φ(q) − (h_from − h_to) ≥ 0
//! ```
//!
//! so either the link carries flow and its law holds, or it is idle and
//! the head difference is no more than the law allows at zero flow (a check
//! valve facing a reverse gradient, a pump facing more than its shutoff
//! head).
//!
//! Active control valves add a throttling loss and, except the PBV, a
//! closing slack, each in a pair (see `control_valve`): a PRV or PSV is
//! open, active at its set point, or closed; an FCV is active at its flow
//! setting or open in either direction (EPANET passes a reversed FCV as an
//! open valve); a PBV drops `max(setting, m q|q|)`.
//!
//! POUNCE's MPCC driver ([`solve_mpcc`]) chooses the lowering of the pairs
//! itself (Scholtes continuation, exact product, ℓ₁ penalty) and certifies
//! strong stationarity of the answer. With every control fixed the
//! hydraulic equations have one solution, so NC and NCD reach the content
//! model's point; their value is as the constraint sets of optimisation
//! problems whose decisions make the program nonconvex.
//!
//! Every row is a sum of linear terms and odd powers `c x|x|^(p−1)` of
//! single variables, so the Lagrangian Hessian is diagonal. For `p < 2` the
//! curvature is unbounded at `x = 0`; the Hessian evaluates it at
//! `|x| ≥` [`CURVATURE_FLOOR`] (per unit), an inexact Newton step only in
//! that band.

// Without the `pounce` feature the programs are still built, but `solve`
// returns an error instead of solving them, so the evaluation half of
// `WaterNlp` is unused.
#![cfg_attr(not(feature = "pounce"), allow(dead_code))]

use powerio_water::hydraulics::{
    FlowDirection, HydraulicNode, HydraulicSnapshot, LinkKind, LinkLaw,
};
use powerio_water::model::ValveKind;
use serde::{Deserialize, Serialize};
#[cfg(feature = "pounce")]
use {
    pounce_rs::pounce_algorithm::application::{
        default_backend_factory_with_sink, feral_config_from_options, IpoptApplication, Ma57Config,
    },
    pounce_rs::pounce_nlp::mpcc::ComplementarityPair,
    pounce_rs::pounce_restoration::mpcc_driver::solve_mpcc,
    pounce_rs::pounce_restoration::resto_alg_builder::RestoAlgorithmBuilder,
    pounce_rs::pounce_restoration::resto_inner_solver::{
        make_default_restoration_factory_provider, InnerBackendFactoryFactory,
    },
    pounce_rs::{
        AlgorithmMode, ApplicationReturnStatus, BoundsInfo, Index, IndexStyle, IpoptCq, IpoptData,
        IterStats, NlpInfo, Number, Solution, SparsityRequest, StartingPoint, TNLP,
    },
    std::cell::RefCell,
    std::rc::Rc,
};

use crate::content::{check_solvable, WaterFlowError};
use crate::control::{controlled, Monitor, SolveControl, WaterOutcome};
use crate::gga::CSMALL;
use crate::progress::{emit, Flow, Progress, ProgressSink};

/// POUNCE's complementarity pair (`pounce_nlp::mpcc::ComplementarityPair`),
/// for building the programs without POUNCE.
#[cfg(not(feature = "pounce"))]
#[derive(Clone, Copy, Debug)]
pub(crate) struct ComplementarityPair {
    pub row: usize,
    pub var: usize,
}

mod power;
mod reach;
mod schedule;
mod simulated;
use crate::residuals::{check_solution, HydraulicResiduals};
pub use power::EfficiencyModel;
use power::MAX_REFITS;
use power::{
    fit_errors, homologous_flows, power_laws, power_terms, pump_powers, settled, Centres, PowerLaw,
};
pub(crate) use schedule::pump_schedule;
pub use schedule::{
    optimize_pump_schedule, optimize_pump_schedule_controlled, optimize_pump_schedule_with,
    EnergyPrices, PeriodState, PumpScheduleProblem, PumpScheduleSolution, TankTrajectory,
};

/// Per-unit magnitude below which the Hessian evaluates curvature of a
/// power `p < 2` at the floor instead of at `x`.
pub(crate) const CURVATURE_FLOOR: f64 = 1e-6;

const INF: f64 = 2e19;

/// Which nonconvex formulation to build.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub enum NlpFormulation {
    /// One signed flow per link; head loss equalities.
    Nc,
    /// Direction-split flows `q⁺ ⟂ q⁻` on two-sided links.
    Ncd,
}

/// Solver options.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(default)]
pub struct WaterNlpOptions {
    /// POUNCE's `tol` and `constr_viol_tol`, on the per-unit rows.
    pub tolerance: f64,
    /// POUNCE's iteration limit per solve. Omitting it uses the solver
    /// default, allowing a stalled continuation to reach its fallback.
    pub max_iter: Option<u32>,
    /// POUNCE's `print_level`; `0` is silent.
    pub print_level: i32,
}

impl Default for WaterNlpOptions {
    fn default() -> Self {
        Self {
            tolerance: 1e-10,
            max_iter: None,
            print_level: 0,
        }
    }
}

/// A solution of NC or NCD.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct WaterNlpSolution {
    pub formulation: NlpFormulation,
    /// Flow on each snapshot link, m³/s, positive from `from` to `to`.
    pub flows: Vec<f64>,
    /// Head at each snapshot node, m.
    pub heads: Vec<f64>,
    /// Emitter outflow at each node, m³/s.
    pub emitter_flows: Vec<f64>,
    /// Interior point iterations over every solve the driver ran.
    pub iterations: usize,
    /// The MPCC stage that produced the answer, or `None` when the program
    /// had no complementarity pairs and was solved as a plain NLP.
    pub stage: Option<String>,
    /// Number of complementarity pairs in the program.
    pub pairs: usize,
    /// Largest complementarity product at the answer, per unit.
    pub max_abs_product: f64,
    /// The independent check of the head loss laws and mass balance.
    pub residuals: HydraulicResiduals,
}

/// `φ_p(x) = x|x|^(p−1)` and its first two derivatives, with the floors
/// of [`CURVATURE_FLOOR`] where a derivative is unbounded at zero.
fn odd_power(x: f64, p: f64) -> (f64, f64, f64) {
    if p == 1.0 {
        return (x, 1.0, 0.0);
    }
    let a = x.abs();
    let a1 = if p < 1.0 { a.max(CURVATURE_FLOOR) } else { a };
    let a2 = if p < 2.0 { a.max(CURVATURE_FLOOR) } else { a };
    (
        x * a.powf(p - 1.0),
        p * a1.powf(p - 1.0),
        p * (p - 1.0) * x.signum() * a2.powf(p - 2.0),
    )
}

/// `c · s^k · φ_p(x)`: an odd power of variable `var`, optionally scaled by
/// a power `k` of a positive variable `s` (a pump speed). `p = 1` without a
/// scale is a linear term.
#[derive(Clone, Copy, Debug)]
struct Term {
    var: usize,
    coef: f64,
    p: f64,
    scale: Option<(usize, f64)>,
}

impl Term {
    fn linear(var: usize, coef: f64) -> Self {
        Self::power(var, coef, 1.0)
    }

    fn power(var: usize, coef: f64, p: f64) -> Self {
        Self {
            var,
            coef,
            p,
            scale: None,
        }
    }

    fn negated(self) -> Self {
        Self {
            coef: -self.coef,
            ..self
        }
    }

    fn is_linear(self) -> bool {
        self.p == 1.0 && self.scale.is_none()
    }

    /// `s^k` and its first two derivatives (`1, 0, 0` without a scale).
    fn speed(self, x: &[f64]) -> (f64, f64, f64) {
        match self.scale {
            None => (1.0, 0.0, 0.0),
            Some((v, k)) => {
                let s = x[v];
                (
                    s.powf(k),
                    k * s.powf(k - 1.0),
                    k * (k - 1.0) * s.powf(k - 2.0),
                )
            }
        }
    }

    fn value(self, x: &[f64]) -> f64 {
        self.coef * self.speed(x).0 * odd_power(x[self.var], self.p).0
    }

    /// `(∂/∂x, ∂/∂s)`.
    fn gradient(self, x: &[f64]) -> (f64, f64) {
        let (f, df, _) = odd_power(x[self.var], self.p);
        let (g, dg, _) = self.speed(x);
        (self.coef * g * df, self.coef * dg * f)
    }

    /// `(∂²/∂x², ∂²/∂s², ∂²/∂x∂s)`.
    fn hessian(self, x: &[f64]) -> (f64, f64, f64) {
        let (f, df, ddf) = odd_power(x[self.var], self.p);
        let (g, dg, ddg) = self.speed(x);
        (
            self.coef * g * ddf,
            self.coef * ddg * f,
            self.coef * dg * df,
        )
    }
}

/// One constraint row `lo ≤ Σ terms ≤ hi`.
#[derive(Clone, Debug)]
struct Row {
    terms: Vec<Term>,
    lo: f64,
    hi: f64,
}

/// What a snapshot link became in the program.
#[derive(Clone, Copy, Debug)]
enum LinkVars {
    Closed,
    Signed(usize),
    Split { plus: usize, minus: usize },
}

/// Where a term's derivatives land: its Jacobian entries `(x, s)` and its
/// Hessian entries `(xx, ss, xs)`.
#[derive(Clone, Copy, Debug, Default)]
struct Slots {
    jac_x: usize,
    jac_s: Option<usize>,
    hess_xx: Option<usize>,
    hess_ss: Option<usize>,
    hess_xs: Option<usize>,
}

/// Lower-triangle Hessian entries, created on first use.
#[derive(Default)]
struct HessianPattern {
    entries: Vec<(usize, usize)>,
    index: std::collections::HashMap<(usize, usize), usize>,
}

impl HessianPattern {
    fn entry(&mut self, i: usize, j: usize) -> usize {
        let key = (i.max(j), i.min(j));
        *self.index.entry(key).or_insert_with(|| {
            self.entries.push(key);
            self.entries.len() - 1
        })
    }

    fn slots(&mut self, t: Term) -> (Option<usize>, Option<usize>, Option<usize>) {
        if t.is_linear() {
            return (None, None, None);
        }
        let xx = (t.p != 1.0).then(|| self.entry(t.var, t.var));
        match t.scale {
            None => (xx, None, None),
            Some((s, k)) => (
                xx,
                (k != 0.0 && k != 1.0).then(|| self.entry(s, s)),
                (k != 0.0).then(|| self.entry(t.var, s)),
            ),
        }
    }
}

/// The program as a TNLP: a sum of terms to minimise (empty for the
/// hydraulic state alone) subject to the rows.
#[derive(Clone)]
pub(crate) struct WaterNlp {
    x_l: Vec<f64>,
    x_u: Vec<f64>,
    x0: Vec<f64>,
    rows: Vec<Row>,
    objective: Vec<Term>,
    jac: Vec<(usize, usize)>,
    row_slots: Vec<Vec<Slots>>,
    objective_slots: Vec<Slots>,
    hessian: Vec<(usize, usize)>,
    solution: Option<Vec<f64>>,
    progress: Option<Monitor>,
    /// The sink asked to stop.
    stopped: bool,
}

impl WaterNlp {
    fn new(
        x_l: Vec<f64>,
        x_u: Vec<f64>,
        x0: Vec<f64>,
        rows: Vec<Row>,
        objective: Vec<Term>,
    ) -> Self {
        let mut jac: Vec<(usize, usize)> = Vec::new();
        let mut pattern = HessianPattern::default();
        let mut row_slots = Vec::with_capacity(rows.len());
        for (r, row) in rows.iter().enumerate() {
            let first = jac.len();
            let mut jac_entry = |v: usize| {
                (first..jac.len())
                    .find(|&e| jac[e].1 == v)
                    .unwrap_or_else(|| {
                        jac.push((r, v));
                        jac.len() - 1
                    })
            };
            let slots = row
                .terms
                .iter()
                .map(|&t| {
                    let jac_x = jac_entry(t.var);
                    let jac_s = t.scale.map(|(s, _)| jac_entry(s));
                    let (hess_xx, hess_ss, hess_xs) = pattern.slots(t);
                    Slots {
                        jac_x,
                        jac_s,
                        hess_xx,
                        hess_ss,
                        hess_xs,
                    }
                })
                .collect();
            row_slots.push(slots);
        }
        let objective_slots = objective
            .iter()
            .map(|&t| {
                let (hess_xx, hess_ss, hess_xs) = pattern.slots(t);
                Slots {
                    hess_xx,
                    hess_ss,
                    hess_xs,
                    ..Slots::default()
                }
            })
            .collect();
        Self {
            x_l,
            x_u,
            x0,
            rows,
            objective,
            jac,
            row_slots,
            objective_slots,
            hessian: pattern.entries,
            solution: None,
            progress: None,
            stopped: false,
        }
    }
}

/// Add `weight ×` a term's Hessian into `values`.
fn add_hessian(values: &mut [f64], t: Term, slots: Slots, x: &[f64], weight: f64) {
    if weight == 0.0 || t.is_linear() {
        return;
    }
    let (xx, ss, xs) = t.hessian(x);
    for (slot, v) in [
        (slots.hess_xx, xx),
        (slots.hess_ss, ss),
        (slots.hess_xs, xs),
    ] {
        if let Some(e) = slot {
            values[e] += weight * v;
        }
    }
}

#[cfg(feature = "pounce")]
#[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)] // sizes fit Index
fn index(i: usize) -> Index {
    i as Index
}

#[cfg(feature = "pounce")]
impl TNLP for WaterNlp {
    fn get_nlp_info(&mut self) -> Option<NlpInfo> {
        Some(NlpInfo {
            n: index(self.x_l.len()),
            m: index(self.rows.len()),
            nnz_jac_g: index(self.jac.len()),
            nnz_h_lag: index(self.hessian.len()),
            index_style: IndexStyle::C,
        })
    }

    fn get_bounds_info(&mut self, b: BoundsInfo<'_>) -> bool {
        b.x_l.copy_from_slice(&self.x_l);
        b.x_u.copy_from_slice(&self.x_u);
        for (i, row) in self.rows.iter().enumerate() {
            b.g_l[i] = row.lo;
            b.g_u[i] = row.hi;
        }
        true
    }

    fn get_starting_point(&mut self, sp: StartingPoint<'_>) -> bool {
        sp.x.copy_from_slice(&self.x0);
        true
    }

    fn eval_f(&mut self, x: &[Number], _new_x: bool) -> Option<Number> {
        Some(self.objective.iter().map(|t| t.value(x)).sum())
    }

    fn eval_grad_f(&mut self, x: &[Number], _new_x: bool, grad_f: &mut [Number]) -> bool {
        grad_f.fill(0.0);
        for t in &self.objective {
            let (dx, ds) = t.gradient(x);
            grad_f[t.var] += dx;
            if let Some((s, _)) = t.scale {
                grad_f[s] += ds;
            }
        }
        true
    }

    fn eval_g(&mut self, x: &[Number], _new_x: bool, g: &mut [Number]) -> bool {
        for (gi, row) in g.iter_mut().zip(&self.rows) {
            *gi = row.terms.iter().map(|t| t.value(x)).sum();
        }
        true
    }

    fn eval_jac_g(
        &mut self,
        x: Option<&[Number]>,
        _new_x: bool,
        mode: SparsityRequest<'_>,
    ) -> bool {
        match mode {
            SparsityRequest::Structure { irow, jcol } => {
                for (e, &(r, c)) in self.jac.iter().enumerate() {
                    irow[e] = index(r);
                    jcol[e] = index(c);
                }
            }
            SparsityRequest::Values { values } => {
                let Some(x) = x else { return false };
                values.fill(0.0);
                for (row, slots) in self.rows.iter().zip(&self.row_slots) {
                    for (t, sl) in row.terms.iter().zip(slots) {
                        let (dx, ds) = t.gradient(x);
                        values[sl.jac_x] += dx;
                        if let Some(e) = sl.jac_s {
                            values[e] += ds;
                        }
                    }
                }
            }
        }
        true
    }

    fn eval_h(
        &mut self,
        x: Option<&[Number]>,
        _new_x: bool,
        obj_factor: Number,
        lambda: Option<&[Number]>,
        _new_lambda: bool,
        mode: SparsityRequest<'_>,
    ) -> bool {
        match mode {
            SparsityRequest::Structure { irow, jcol } => {
                for (e, &(r, c)) in self.hessian.iter().enumerate() {
                    irow[e] = index(r);
                    jcol[e] = index(c);
                }
            }
            SparsityRequest::Values { values } => {
                let (Some(x), Some(lambda)) = (x, lambda) else {
                    return false;
                };
                values.fill(0.0);
                for (t, &sl) in self.objective.iter().zip(&self.objective_slots) {
                    add_hessian(values, *t, sl, x, obj_factor);
                }
                for ((row, slots), &l) in self.rows.iter().zip(&self.row_slots).zip(lambda) {
                    for (t, &sl) in row.terms.iter().zip(slots) {
                        add_hessian(values, *t, sl, x, l);
                    }
                }
            }
        }
        true
    }

    fn finalize_solution(&mut self, sol: Solution<'_>, _ip_data: &IpoptData, _ip_cq: &IpoptCq) {
        self.solution = Some(sol.x.to_vec());
    }

    fn wants_intermediate_callback(&self) -> bool {
        self.progress.is_some()
    }

    fn intermediate_callback(
        &mut self,
        stats: IterStats,
        _ip_data: &IpoptData,
        _ip_cq: &IpoptCq,
    ) -> bool {
        let report = Progress::Iteration {
            iteration: i64::from(stats.iter),
            objective: stats.obj_value,
            primal_infeasibility: stats.inf_pr,
            dual_infeasibility: stats.inf_du,
            barrier: stats.mu,
            restoration: stats.mode == AlgorithmMode::RestorationPhaseMode,
        };
        if emit(self.progress.as_ref(), &report) == Flow::Stop {
            self.stopped = true;
        }
        !self.stopped
    }
}

/// The program for one snapshot, with the maps back to snapshot elements.
struct Built {
    nlp: WaterNlp,
    speed_var: Vec<Option<usize>>,
    pairs: Vec<ComplementarityPair>,
    link_vars: Vec<LinkVars>,
    emitter_var: Vec<Option<usize>>,
    head_var: Vec<Option<usize>>,
    q_base: f64,
    h_base: f64,
}

/// Variables and their bounds and starts, as they are created.
#[derive(Default)]
struct Columns {
    x_l: Vec<f64>,
    x_u: Vec<f64>,
    x0: Vec<f64>,
}

impl Columns {
    fn add(&mut self, lo: f64, hi: f64, start: f64) -> usize {
        self.x_l.push(lo);
        self.x_u.push(hi);
        self.x0.push(start);
        self.x_l.len() - 1
    }
}

/// The head loss law of a link, per unit, as `constant + Σ terms(var)`.
fn loss_terms(law: &LinkLaw, var: usize, q_base: f64, h_base: f64) -> (f64, Vec<Term>) {
    match *law {
        LinkLaw::Resistance { r, alpha, m, .. } => {
            let mut terms = Vec::new();
            if r > 0.0 {
                terms.push(Term::power(var, r * q_base.powf(alpha) / h_base, alpha));
            }
            if m > 0.0 {
                terms.push(Term::power(var, m * q_base * q_base / h_base, 2.0));
            }
            if r <= 0.0 && m <= 0.0 {
                // A lossless link (an open valve without a minor loss): GGA's
                // linear loss CSMALL q.
                terms.push(Term::linear(var, CSMALL * q_base / h_base));
            }
            (0.0, terms)
        }
        LinkLaw::PumpCurve { a, b, c } => (
            -a / h_base,
            vec![Term::power(var, b * q_base.powf(c) / h_base, c)],
        ),
        _ => (0.0, Vec::new()),
    }
}

/// Per-unit bases shared by every period of a program.
#[derive(Clone, Copy, Debug)]
struct Bases {
    q_base: f64,
    h_base: f64,
    /// Starting junction head, per unit.
    h_start: f64,
}

impl Bases {
    /// Flow base: the largest total demand; head base: the largest fixed
    /// head; start: the highest fixed head.
    fn of<'a>(snapshots: impl IntoIterator<Item = &'a HydraulicSnapshot> + Clone) -> Self {
        let q_base = snapshots
            .clone()
            .into_iter()
            .map(|s| s.nodes.iter().map(|n| n.demand.abs()).sum::<f64>())
            .fold(1e-3, f64::max);
        let fixed = || {
            snapshots
                .clone()
                .into_iter()
                .flat_map(|s| s.nodes.iter().filter_map(|n| n.fixed_head))
        };
        let h_base = fixed().map(f64::abs).fold(1.0, f64::max);
        let h_start = fixed().fold(f64::NEG_INFINITY, f64::max) / h_base;
        Self {
            q_base,
            h_base,
            h_start,
        }
    }
}

/// An active control valve's variables beside its flow (see
/// [`control_valve`]).
struct ValveVars {
    link: usize,
    /// The throttling loss `e`.
    throttling: usize,
    /// The closing slack `c`, of the kinds that close.
    closing: Option<usize>,
}

/// What one period added to a program.
struct Period {
    link_vars: Vec<LinkVars>,
    emitter_var: Vec<Option<usize>>,
    head_var: Vec<Option<usize>>,
    speed_var: Vec<Option<usize>>,
    /// The active control valves' variables.
    valves: Vec<ValveVars>,
    /// Each running pump's power over `ρ g Q H`, per unit, as
    /// `(link, terms)`; empty without an energy problem.
    power: Vec<(usize, Vec<Term>)>,
    /// The power law of each running pump, by link; empty without an
    /// energy problem.
    laws: Vec<Option<PowerLaw>>,
}

/// The single-instant program.
fn build(
    snapshot: &HydraulicSnapshot,
    formulation: NlpFormulation,
    energy: Option<&PumpEnergyProblem>,
    centres: &[Option<f64>],
) -> Result<Built, WaterFlowError> {
    let bases = Bases::of([snapshot]);
    let mut cols = Columns::default();
    let mut rows = Vec::new();
    let mut pairs = Vec::new();
    let no_tanks = vec![None; snapshot.nodes.len()];
    let period = build_period(
        snapshot,
        formulation,
        energy,
        &no_tanks,
        Centres::near(centres),
        bases,
        &mut cols,
        &mut rows,
        &mut pairs,
    )?;
    Ok(Built {
        nlp: WaterNlp::new(
            cols.x_l,
            cols.x_u,
            cols.x0,
            rows,
            period.power.into_iter().flat_map(|(_, t)| t).collect(),
        ),
        speed_var: period.speed_var,
        pairs,
        link_vars: period.link_vars,
        emitter_var: period.emitter_var,
        head_var: period.head_var,
        q_base: bases.q_base,
        h_base: bases.h_base,
    })
}

/// Add one instant's variables and rows to a program. `tank_heads[i]`, when
/// set, is the variable holding node `i`'s head in place of its fixed head
/// (a tank whose level a multi-period program carries); `centres` are the
/// pump power refit centres (see `power`).
#[allow(clippy::too_many_lines, clippy::too_many_arguments)] // one block per element kind
fn build_period(
    snapshot: &HydraulicSnapshot,
    formulation: NlpFormulation,
    energy: Option<&PumpEnergyProblem>,
    tank_heads: &[Option<usize>],
    centres: Centres<'_>,
    bases: Bases,
    cols: &mut Columns,
    rows: &mut Vec<Row>,
    pairs: &mut Vec<ComplementarityPair>,
) -> Result<Period, WaterFlowError> {
    let nodes = &snapshot.nodes;
    let Bases {
        q_base,
        h_base,
        h_start,
    } = bases;
    // A pressure floor bounds every junction head from below.
    let floor = |n: &HydraulicNode| energy.and_then(|e| e.floor(n));
    // Idle check valves and pumps may leave an entire pressure zone
    // unanchored. Do not let an optimizer create unlimited head there.
    let upper = energy
        .and_then(|problem| {
            if nodes.iter().any(|n| n.demand < 0.0) {
                return None;
            }
            let mut ceiling = nodes
                .iter()
                .filter_map(|n| n.fixed_head)
                .chain(
                    snapshot
                        .tanks
                        .iter()
                        .filter(|t| tank_heads[t.node].is_some())
                        .map(|t| t.max_head),
                )
                .fold(f64::NEG_INFINITY, f64::max);
            for link in &snapshot.links {
                if let LinkLaw::PumpCurve { a, .. } = link.law {
                    let max_speed = problem
                        .speeds
                        .iter()
                        .find(|r| r.pump == link.id)
                        .map_or(1.0, |r| r.max);
                    ceiling += a * max_speed.powi(2);
                }
            }
            Some(ceiling / h_base)
        })
        .unwrap_or(INF);
    if let Some(problem) = energy {
        let tank_top = |i: usize| {
            tank_heads[i]?;
            snapshot
                .tanks
                .iter()
                .find(|t| t.node == i)
                .map(|t| t.max_head)
        };
        let max_speed = |id: &str| {
            problem
                .speeds
                .iter()
                .find(|r| r.pump == id)
                .map_or(1.0, |r| r.max)
        };
        if let Some(top) = reach::highest_heads(snapshot, max_speed, tank_top) {
            check_floors(nodes, &top, &floor)?;
        }
    }
    if nodes.iter().any(|n| {
        n.fixed_head.is_none() && floor(n).is_some_and(|p| (n.elevation + p) / h_base > upper)
    }) {
        return Err(WaterFlowError::Infeasible(
            "junction pressure exceeds the available head".into(),
        ));
    }
    let head_var: Vec<Option<usize>> = nodes
        .iter()
        .zip(tank_heads)
        .map(|(n, tank)| {
            if n.fixed_head.is_some() {
                return *tank;
            }
            let lo = floor(n).map_or(-INF, |p| (n.elevation + p) / h_base);
            Some(cols.add(lo, upper, h_start.max(lo).min(upper)))
        })
        .collect();
    let speed_var = speed_variables(snapshot, energy, cols)?;
    // Δĥ of a link: its variable terms and the fixed-head constant.
    let head_drop = |from: usize, to: usize| -> (Vec<Term>, f64) {
        let mut terms = Vec::new();
        let mut constant = 0.0;
        match (head_var[from], nodes[from].fixed_head) {
            (Some(v), _) => terms.push(Term::linear(v, 1.0)),
            (None, Some(h)) => constant += h / h_base,
            (None, None) => {}
        }
        match (head_var[to], nodes[to].fixed_head) {
            (Some(v), _) => terms.push(Term::linear(v, -1.0)),
            (None, Some(h)) => constant -= h / h_base,
            (None, None) => {}
        }
        (terms, constant)
    };
    // ĥ at a node: a variable term or a fixed-head constant.
    let head_at = |i: usize, sign: f64| -> (Vec<Term>, f64) {
        match (head_var[i], nodes[i].fixed_head) {
            (Some(v), _) => (vec![Term::linear(v, sign)], 0.0),
            (None, Some(h)) => (Vec::new(), sign * h / h_base),
            (None, None) => (Vec::new(), 0.0),
        }
    };

    // A start inside every one-sided cone: a law with zero slope at zero
    // flow leaves the Jacobian rank deficient at q = 0.
    let q_start = 0.1;
    let mut link_vars = Vec::with_capacity(snapshot.links.len());
    let mut valves = Vec::new();
    for (li, l) in snapshot.links.iter().enumerate() {
        let one_sided = match l.law {
            LinkLaw::Closed => {
                link_vars.push(LinkVars::Closed);
                continue;
            }
            LinkLaw::Resistance { direction, .. } => direction == FlowDirection::Forward,
            _ => true,
        };
        let (drop, drop_const) = head_drop(l.from, l.to);
        if let LinkLaw::Control { kind, setting, m } = l.law {
            let (q, throttling, closing) = control_valve(
                l,
                kind,
                setting,
                m,
                ControlContext {
                    drop: &drop,
                    drop_const,
                    head_at: &head_at,
                    nodes,
                    q_base,
                    h_base,
                    q_start,
                },
                cols,
                rows,
                pairs,
            )?;
            valves.push(ValveVars {
                link: li,
                throttling,
                closing,
            });
            link_vars.push(LinkVars::Signed(q));
            continue;
        }
        if one_sided {
            // 0 ≤ q ⟂ φ(q) − Δh ≥ 0.
            let q = cols.add(0.0, INF, q_start);
            // The energy model describes a pump, never a turbine. For an
            // open pump the affinity law gives q <= s (a/b)^(1/c) at
            // nonnegative head gain. An idle pump already satisfies it.
            if let (Some(_), LinkLaw::PumpCurve { a, b, c }) = (energy, &l.law) {
                let cap = (a / b).powf(1.0 / c) / q_base;
                let mut terms = vec![Term::linear(q, 1.0)];
                let hi = if let Some(v) = speed_var[li] {
                    terms.push(Term::linear(v, -cap));
                    0.0
                } else {
                    cap
                };
                rows.push(Row {
                    terms,
                    lo: -INF,
                    hi,
                });
            }
            let (loss_const, mut terms) = match (&l.law, speed_var[li]) {
                (&LinkLaw::PumpCurve { a, b, c }, Some(sv)) => (
                    0.0,
                    vec![
                        Term::power(sv, -a / h_base, 2.0),
                        Term {
                            var: q,
                            coef: b * q_base.powf(c) / h_base,
                            p: c,
                            scale: Some((sv, 2.0 - c)),
                        },
                    ],
                ),
                _ => loss_terms(&l.law, q, q_base, h_base),
            };
            terms.extend(drop.iter().map(|t| Term::linear(t.var, -t.coef)));
            pairs.push(ComplementarityPair {
                row: rows.len(),
                var: q,
            });
            rows.push(Row {
                terms,
                lo: drop_const - loss_const,
                hi: INF,
            });
            link_vars.push(LinkVars::Signed(q));
            continue;
        }
        match formulation {
            NlpFormulation::Nc => {
                // Δh − φ(q) = 0.
                let q = cols.add(-INF, INF, q_start);
                let (loss_const, loss) = loss_terms(&l.law, q, q_base, h_base);
                let mut terms = drop;
                terms.extend(loss.iter().map(|t| t.negated()));
                let rhs = loss_const - drop_const;
                rows.push(Row {
                    terms,
                    lo: rhs,
                    hi: rhs,
                });
                link_vars.push(LinkVars::Signed(q));
            }
            NlpFormulation::Ncd => {
                // Δh − φ(q⁺) + φ(q⁻) = 0, 0 ≤ q⁺ ⟂ q⁻ ≥ 0.
                let plus = cols.add(0.0, INF, q_start);
                let minus = cols.add(-INF, INF, 0.0);
                let (_, loss_plus) = loss_terms(&l.law, plus, q_base, h_base);
                let (_, loss_minus) = loss_terms(&l.law, minus, q_base, h_base);
                let mut terms = drop;
                terms.extend(loss_plus.iter().map(|t| t.negated()));
                terms.extend(loss_minus);
                rows.push(Row {
                    terms,
                    lo: -drop_const,
                    hi: -drop_const,
                });
                pairs.push(ComplementarityPair {
                    row: rows.len(),
                    var: plus,
                });
                rows.push(Row {
                    terms: vec![Term::linear(minus, 1.0)],
                    lo: 0.0,
                    hi: INF,
                });
                link_vars.push(LinkVars::Split { plus, minus });
            }
        }
    }

    // Emitters: 0 ≤ q_e ⟂ z + (q_e/k)^(1/γ) − h ≥ 0.
    let mut emitter_var = vec![None; nodes.len()];
    for (i, n) in nodes.iter().enumerate() {
        let (Some((k, gamma)), Some(h)) = (n.emitter, head_var[i]) else {
            continue;
        };
        if k <= 0.0 || gamma <= 0.0 {
            continue;
        }
        let e = cols.add(0.0, INF, q_start);
        emitter_var[i] = Some(e);
        let p = 1.0 / gamma;
        pairs.push(ComplementarityPair {
            row: rows.len(),
            var: e,
        });
        rows.push(Row {
            terms: vec![
                Term::power(e, k.powf(-p) * q_base.powf(p) / h_base, p),
                Term::linear(h, -1.0),
            ],
            lo: -n.elevation / h_base,
            hi: INF,
        });
    }

    // Mass balance: inflow − outflow − emitter outflow = demand.
    let mut balance: Vec<Vec<Term>> = vec![Vec::new(); nodes.len()];
    for (l, vars) in snapshot.links.iter().zip(&link_vars) {
        let signed: &[(usize, f64)] = match *vars {
            LinkVars::Closed => &[],
            LinkVars::Signed(q) => &[(q, 1.0)],
            LinkVars::Split { plus, minus } => &[(plus, 1.0), (minus, -1.0)],
        };
        for &(v, s) in signed {
            balance[l.from].push(Term::linear(v, -s));
            balance[l.to].push(Term::linear(v, s));
        }
    }
    for (i, n) in nodes.iter().enumerate() {
        if n.fixed_head.is_some() {
            continue;
        }
        let mut terms = std::mem::take(&mut balance[i]);
        if let Some(e) = emitter_var[i] {
            terms.push(Term::linear(e, -1.0));
        }
        let d = n.demand / q_base;
        rows.push(Row {
            terms,
            lo: d,
            hi: d,
        });
    }

    let (power, laws) = match energy {
        Some(e) => {
            let laws = power_laws(snapshot, &e.efficiency, centres)?;
            let power = power_terms(snapshot, &laws, &link_vars, &speed_var, q_base, h_base);
            (power, laws)
        }
        None => (Vec::new(), Vec::new()),
    };
    Ok(Period {
        link_vars,
        emitter_var,
        head_var,
        speed_var,
        valves,
        power,
        laws,
    })
}

/// Name the junctions whose pressure floor lies above the highest head the
/// sources and pumps can give them. A junction no open link reaches has no
/// head to compare.
fn check_floors(
    nodes: &[HydraulicNode],
    top: &[f64],
    floor: &dyn Fn(&HydraulicNode) -> Option<f64>,
) -> Result<(), WaterFlowError> {
    // Heads are compared to the tolerance of a level or pressure control.
    const TOLERANCE: f64 = 1.5e-4;
    let mut short: Vec<(f64, &str)> = nodes
        .iter()
        .zip(top)
        .filter(|(n, top)| n.fixed_head.is_none() && top.is_finite())
        .filter_map(|(n, top)| Some((n.elevation + floor(n)? - top, n.id.as_str())))
        .filter(|(by, _)| *by > TOLERANCE)
        .collect();
    short.sort_by(|a, b| b.0.total_cmp(&a.0));
    let Some((by, id)) = short.first() else {
        return Ok(());
    };
    Err(WaterFlowError::Infeasible(format!(
        "the pressure floor at {id} is {by:.2} m above the highest head its sources and pumps \
         can give it (junctions like this: {}). Lower the floor there",
        short.len()
    )))
}

/// What a control valve's rows need from the surrounding build.
struct ControlContext<'a> {
    drop: &'a [Term],
    drop_const: f64,
    head_at: &'a dyn Fn(usize, f64) -> (Vec<Term>, f64),
    nodes: &'a [powerio_water::hydraulics::HydraulicNode],
    q_base: f64,
    h_base: f64,
    q_start: f64,
}

/// The rows of an active control valve; returns its flow, throttling loss and
/// closing slack variables.
///
/// With throttling loss `e ≥ 0` beyond the open-valve loss `m q|q|` (or,
/// without a minor loss, `CSMALL q`, as GGA's open valve):
///
/// ```text
/// Δh = m q|q| + e − c
/// PRV: 0 ≤ q ⟂ c ≥ 0,  0 ≤ e ⟂ H_set − h_to + c ≥ 0     H_set = z_to + setting
/// PSV: 0 ≤ q ⟂ c ≥ 0,  0 ≤ e ⟂ h_from − H_set + c ≥ 0   H_set = z_from + setting
/// FCV: q free, c = 0,   0 ≤ e ⟂ Q_set − q ≥ 0
/// PBV: q free, c = 0,   0 ≤ e ⟂ Δh − setting ≥ 0
/// ```
///
/// The closing slack `c` is nonzero only when the valve carries no flow; it
/// lets the heads reverse across a closed valve and releases the set point
/// a closed valve no longer holds. A flowing valve is open (`e = 0`, the
/// set point inequality slack) or active (`e > 0`, the set point holds).
/// A PBV imposes EPANET's `Δh = max(setting, m q|q|)`.
#[allow(clippy::too_many_arguments)]
fn control_valve(
    l: &powerio_water::hydraulics::HydraulicLink,
    kind: ValveKind,
    setting: f64,
    m: f64,
    cx: ControlContext<'_>,
    cols: &mut Columns,
    rows: &mut Vec<Row>,
    pairs: &mut Vec<ComplementarityPair>,
) -> Result<(usize, usize, Option<usize>), WaterFlowError> {
    let ControlContext {
        drop,
        drop_const,
        head_at,
        nodes,
        q_base,
        h_base,
        q_start,
    } = cx;
    let closes = match kind {
        ValveKind::Prv | ValveKind::Psv => true,
        // EPANET never closes an FCV on its own: reversed, it is open.
        ValveKind::Fcv | ValveKind::Pbv => false,
        _ => {
            return Err(WaterFlowError::Solver(format!(
                "valve `{}` of type {} has no NC/NCD formulation",
                l.id,
                kind.keyword()
            )))
        }
    };
    let q = cols.add(if closes { 0.0 } else { -INF }, INF, q_start);
    let e = cols.add(0.0, INF, 0.0);
    // Δh − m q|q| − e + c = 0; without a minor loss, GGA's open-valve slope
    // CSMALL in place of m q|q|.
    let mut balance: Vec<Term> = drop.to_vec();
    if m > 0.0 {
        balance.push(Term::power(q, -m * q_base * q_base / h_base, 2.0));
    } else {
        balance.push(Term::linear(q, -CSMALL * q_base / h_base));
    }
    balance.push(Term::linear(e, -1.0));
    let c = closes.then(|| cols.add(-INF, INF, 0.0));
    if let Some(c) = c {
        balance.push(Term::linear(c, 1.0));
    }
    rows.push(Row {
        terms: balance,
        lo: -drop_const,
        hi: -drop_const,
    });
    if let Some(c) = c {
        pairs.push(ComplementarityPair {
            row: rows.len(),
            var: q,
        });
        rows.push(Row {
            terms: vec![Term::linear(c, 1.0)],
            lo: 0.0,
            hi: INF,
        });
    }
    // The set point side of the throttling pair: Σ terms + constant ≥ 0.
    let (mut terms, constant) = match kind {
        ValveKind::Prv => {
            let (t, k) = head_at(l.to, -1.0);
            (t, k + (nodes[l.to].elevation + setting) / h_base)
        }
        ValveKind::Psv => {
            let (t, k) = head_at(l.from, 1.0);
            (t, k - (nodes[l.from].elevation + setting) / h_base)
        }
        ValveKind::Fcv => (vec![Term::linear(q, -1.0)], setting / q_base),
        _ => (drop.to_vec(), drop_const - setting / h_base),
    };
    if let (Some(c), ValveKind::Prv | ValveKind::Psv) = (c, kind) {
        terms.push(Term::linear(c, 1.0));
    }
    pairs.push(ComplementarityPair {
        row: rows.len(),
        var: e,
    });
    rows.push(Row {
        terms,
        lo: -constant,
        hi: INF,
    });
    Ok((q, e, c))
}

/// Tolerances and barrier of a solve that starts near its answer, in place of
/// those [`WaterNlpOptions`] gives.
#[derive(Clone, Copy, Debug)]
#[cfg_attr(not(feature = "pounce"), allow(dead_code))]
pub(crate) struct SolveSettings {
    /// POUNCE's `tol`, unless the options ask for a looser one.
    optimality: f64,
    /// POUNCE's `constr_viol_tol`, likewise.
    violation: f64,
    /// POUNCE's `mu_init`.
    barrier: f64,
    /// Iterations at most, unless the options allow fewer.
    iterations: u32,
}

#[cfg(feature = "pounce")]
fn application(
    options: WaterNlpOptions,
    remaining: Option<std::time::Duration>,
    strategy: &str,
    settings: Option<SolveSettings>,
) -> Result<IpoptApplication, WaterFlowError> {
    let fail = |e: &dyn std::fmt::Debug| WaterFlowError::Solver(format!("POUNCE setup: {e:?}"));
    let mut app = IpoptApplication::new();
    {
        let o = app.options_mut();
        o.set_integer_value("print_level", options.print_level, true, false)
            .map_err(|e| fail(&e))?;
        let limit = match (options.max_iter, settings.map(|s| s.iterations)) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        if let Some(limit) = limit {
            let limit = i32::try_from(limit)
                .map_err(|_| WaterFlowError::Solver("iteration limit exceeds i32".into()))?;
            o.set_integer_value("max_iter", limit, true, false)
                .map_err(|e| fail(&e))?;
        }
        let at_least = |x: f64| options.tolerance.max(x);
        let (optimality, violation) = settings
            .map_or((options.tolerance, options.tolerance), |s| {
                (at_least(s.optimality), at_least(s.violation))
            });
        o.set_numeric_value("tol", optimality, true, false)
            .map_err(|e| fail(&e))?;
        o.set_numeric_value("constr_viol_tol", violation, true, false)
            .map_err(|e| fail(&e))?;
        if let Some(s) = settings {
            o.set_numeric_value("mu_init", s.barrier, true, false)
                .map_err(|e| fail(&e))?;
        }
        // The Scholtes continuation alone: POUNCE's default (`both`) also
        // runs the exact product and keeps the better, which costs a second
        // solve that, on these programs, reaches the same point. `solve`
        // falls back to the exact product when the continuation fails.
        o.set_string_value("complementarity_strategy", strategy, true, false)
            .map_err(|e| fail(&e))?;
        crate::tuning::apply(o).map_err(|e| fail(&e))?;
        if let Some(time) = remaining {
            o.set_numeric_value("max_wall_time", time.as_secs_f64().max(1e-9), true, false)
                .map_err(|e| fail(&e))?;
        }
    }
    app.initialize().map_err(|e| fail(&e))?;
    // Restoration wired as POUNCE's own driver tests do.
    let feral_cfg = feral_config_from_options(app.options());
    let sink = app.restoration_summary_sink();
    let bff_mint = move || -> InnerBackendFactoryFactory {
        let feral_cfg = feral_cfg.clone();
        let sink = std::sync::Arc::clone(&sink);
        Box::new(move || {
            default_backend_factory_with_sink(
                feral_cfg.clone(),
                Ma57Config::default(),
                std::sync::Arc::clone(&sink),
            )
        })
    };
    let provider = make_default_restoration_factory_provider(
        RestoAlgorithmBuilder::new(),
        app.algorithm_builder_from_options(),
        bff_mint,
    );
    app.set_restoration_factory_provider(provider);
    Ok(app)
}

/// Solve `snapshot` with the NC or NCD formulation.
pub fn solve_water_flow_nlp(
    snapshot: &HydraulicSnapshot,
    formulation: NlpFormulation,
    options: WaterNlpOptions,
) -> Result<WaterNlpSolution, WaterFlowError> {
    run(snapshot, formulation, None, &[], options, None).map(|(state, _)| state)
}

/// [`solve_water_flow_nlp`], reporting to `progress`, which may stop it.
pub fn solve_water_flow_nlp_with(
    snapshot: &HydraulicSnapshot,
    formulation: NlpFormulation,
    options: WaterNlpOptions,
    progress: &ProgressSink,
) -> Result<WaterNlpSolution, WaterFlowError> {
    run(
        snapshot,
        formulation,
        None,
        &[],
        options,
        Some(&Monitor::legacy(progress)),
    )
    .map(|(state, _)| state)
}

/// [`solve_water_flow_nlp`] with a stop flag, shared limits and a solve observer.
///
/// # Errors
/// As [`solve_water_flow_nlp`]. A stop is reported separately in [`WaterOutcome`].
pub fn solve_water_flow_nlp_controlled(
    snapshot: &HydraulicSnapshot,
    formulation: NlpFormulation,
    options: WaterNlpOptions,
    control: SolveControl,
) -> Result<WaterOutcome<WaterNlpSolution>, WaterFlowError> {
    controlled(control, None, "Water flow", false, |progress| {
        run(snapshot, formulation, None, &[], options, Some(progress)).map(|(state, _)| state)
    })
}

pub(crate) fn flow_with_monitor(
    snapshot: &HydraulicSnapshot,
    formulation: NlpFormulation,
    options: WaterNlpOptions,
    progress: &Monitor,
) -> Result<WaterNlpSolution, WaterFlowError> {
    run(snapshot, formulation, None, &[], options, Some(progress)).map(|(state, _)| state)
}

/// What a solve of a built program returned.
pub(crate) struct Solved {
    pub x: Vec<f64>,
    pub iterations: usize,
    pub stage: Option<String>,
    pub pairs: usize,
    pub max_abs_product: f64,
}

/// Solve a built program: a plain NLP without pairs, else POUNCE's MPCC
/// driver.
#[cfg(feature = "pounce")]
pub(crate) fn solve(
    mut nlp: WaterNlp,
    pairs: Vec<ComplementarityPair>,
    formulation: NlpFormulation,
    options: WaterNlpOptions,
    settings: Option<SolveSettings>,
    progress: Option<&Monitor>,
) -> Result<Solved, WaterFlowError> {
    if !options.tolerance.is_finite() || options.tolerance <= 0.0 || options.max_iter == Some(0) {
        return Err(WaterFlowError::Solver(
            "use a positive finite tolerance and a positive iteration limit".into(),
        ));
    }
    let n_pairs = pairs.len();
    nlp.progress = progress.cloned();
    let phase = if pairs.is_empty() { "NLP" } else { "MPCC" };
    if emit(
        progress,
        &Progress::Phase(format!(
            "POUNCE {phase}: {} variables, {} rows, {n_pairs} pairs",
            nlp.x_l.len(),
            nlp.rows.len()
        )),
    ) == Flow::Stop
    {
        return Err(WaterFlowError::Stopped);
    }
    if pairs.is_empty() {
        return attempt(nlp, pairs, options, settings, "continuation", progress);
    }
    // NCD (a pair on every two-sided link) keeps POUNCE's default, `both`:
    // its continuation fails often enough (van Zyl's schedule) that running
    // it alone and then the exact product costs more than `both` does.
    if formulation == NlpFormulation::Ncd || crate::tuning::overrides("complementarity_strategy") {
        return attempt(nlp, pairs, options, settings, "both", progress);
    }
    // NC: the continuation alone first, which saves the second solve where
    // it succeeds; when it fails (not when stopped), the exact product
    // alone, so the failed continuation is not run twice.
    let fallback = Some(nlp.clone());
    match attempt(
        nlp,
        pairs.clone(),
        options,
        settings,
        "continuation",
        progress,
    ) {
        Err(WaterFlowError::Stopped) => Err(WaterFlowError::Stopped),
        Err(first) => match fallback {
            Some(nlp) => {
                if emit(
                    progress,
                    &Progress::Phase(format!(
                        "the Scholtes continuation failed ({first}); trying the exact product"
                    )),
                ) == Flow::Stop
                {
                    return Err(WaterFlowError::Stopped);
                }
                attempt(nlp, pairs, options, settings, "exact", progress)
            }
            None => Err(first),
        },
        ok => ok,
    }
}

/// Without POUNCE (the `pounce` feature) nothing solves NC or NCD.
#[cfg(not(feature = "pounce"))]
pub(crate) fn solve(
    _nlp: WaterNlp,
    _pairs: Vec<ComplementarityPair>,
    formulation: NlpFormulation,
    _options: WaterNlpOptions,
    _settings: Option<SolveSettings>,
    _progress: Option<&Monitor>,
) -> Result<Solved, WaterFlowError> {
    Err(WaterFlowError::Solver(format!(
        "{formulation:?} needs POUNCE: build tellegen-water with its `pounce` feature"
    )))
}

/// One solve of a built program under complementarity `strategy`.
#[cfg(feature = "pounce")]
fn attempt(
    nlp: WaterNlp,
    pairs: Vec<ComplementarityPair>,
    options: WaterNlpOptions,
    settings: Option<SolveSettings>,
    strategy: &str,
    progress: Option<&Monitor>,
) -> Result<Solved, WaterFlowError> {
    let n_pairs = pairs.len();
    if progress.is_some_and(Monitor::stopped) {
        return Err(WaterFlowError::Stopped);
    }
    let mut app = application(
        options,
        progress.and_then(Monitor::remaining),
        strategy,
        settings,
    )?;
    let model = Rc::new(RefCell::new(nlp));
    let stopped = |status| {
        use crate::control::StopReason;
        if model.borrow().stopped || status == ApplicationReturnStatus::UserRequestedStop {
            return true;
        }
        progress.is_some_and(|monitor| {
            if monitor.stopped() {
                return true;
            }
            match status {
                ApplicationReturnStatus::MaximumWallTimeExceeded => {
                    monitor.limited(StopReason::TimeLimit)
                }
                ApplicationReturnStatus::MaximumIterationsExceeded
                    if options
                        .max_iter
                        .is_some_and(|n| settings.is_none_or(|s| n <= s.iterations)) =>
                {
                    monitor.limited(StopReason::IterationLimit)
                }
                _ => false,
            }
        })
    };
    let inner: Rc<RefCell<dyn TNLP>> = model.clone();

    let (iterations, stage, max_abs_product) = if pairs.is_empty() {
        let status = app.optimize_tnlp(inner);
        if stopped(status) {
            return Err(WaterFlowError::Stopped);
        }
        if !matches!(
            status,
            ApplicationReturnStatus::SolveSucceeded
                | ApplicationReturnStatus::SolvedToAcceptableLevel
        ) {
            if status == ApplicationReturnStatus::InfeasibleProblemDetected {
                return Err(WaterFlowError::Infeasible(
                    "POUNCE found the constraints locally infeasible".into(),
                ));
            }
            return Err(WaterFlowError::Solver(format!(
                "POUNCE ended with status {status:?}"
            )));
        }
        let iterations = usize::try_from(app.statistics().iteration_count).unwrap_or(0);
        (iterations, None, 0.0)
    } else {
        let mut report = |message: &str| {
            // A stage message cannot stop the driver; the next iteration
            // report can.
            let _ = emit(progress, &Progress::Phase(message.to_owned()));
        };
        let outcome = solve_mpcc(&mut app, inner, pairs, &mut report)
            .map_err(|e| WaterFlowError::Solver(format!("POUNCE refused the pairs: {e}")))?;
        if stopped(outcome.status) {
            return Err(WaterFlowError::Stopped);
        }
        let Some(stage) = outcome.accepted_by else {
            if outcome.status == ApplicationReturnStatus::InfeasibleProblemDetected {
                return Err(WaterFlowError::Infeasible(format!(
                    "POUNCE found the constraints locally infeasible ({:?})",
                    outcome.reported
                )));
            }
            return Err(WaterFlowError::Solver(format!(
                "no MPCC stage was accepted (status {:?}, {:?})",
                outcome.status, outcome.reported
            )));
        };
        (
            outcome.total_iterations,
            Some(stage.label().to_string()),
            outcome.max_abs_product,
        )
    };

    let x = model
        .borrow_mut()
        .solution
        .take()
        .ok_or_else(|| WaterFlowError::Solver("POUNCE returned no point".into()))?;
    Ok(Solved {
        x,
        iterations,
        stage,
        pairs: n_pairs,
        max_abs_product,
    })
}

/// Normalize idle pump flows before reporting either flow or power. An
/// efficiency curve through the origin can otherwise assign finite power
/// to a numerical zero. Use the one-sided link threshold from the
/// hydraulic residual check, and recompute mass balance on reported flows.
fn pump_flow(q: f64) -> f64 {
    if q.abs() <= crate::residuals::ZERO_FLOW {
        0.0
    } else {
        q
    }
}

/// Build and solve; returns the state and each link's relative speed
/// (`1` for every link that is not a variable-speed pump).
fn run(
    snapshot: &HydraulicSnapshot,
    formulation: NlpFormulation,
    energy: Option<&PumpEnergyProblem>,
    centres: &[Option<f64>],
    options: WaterNlpOptions,
    progress: Option<&Monitor>,
) -> Result<(WaterNlpSolution, Vec<f64>), WaterFlowError> {
    check_solvable(snapshot, true)?;
    crate::content::refuse_pump_tables(snapshot, "NC and NCD")?;
    let Built {
        mut nlp,
        speed_var,
        pairs,
        link_vars,
        emitter_var,
        head_var,
        q_base,
        h_base,
    } = build(snapshot, formulation, energy, centres)?;
    // NC only: NCD's split directions, started near the content model's
    // point, settle on other near-zero flows of the same tolerance (see
    // `seed`), and NCD serves optimisation, not simulation.
    if let Some(start) = (formulation == NlpFormulation::Nc)
        .then(|| content_start(snapshot))
        .flatten()
    {
        seed(
            &mut nlp, &start, &link_vars, &head_var, &speed_var, q_base, h_base,
        );
    }
    let Solved {
        x,
        iterations,
        stage,
        pairs: n_pairs,
        max_abs_product,
    } = solve(nlp, pairs, formulation, options, None, progress)?;
    let flows: Vec<f64> = link_vars
        .iter()
        .map(|v| match *v {
            LinkVars::Closed => 0.0,
            LinkVars::Signed(q) => x[q] * q_base,
            LinkVars::Split { plus, minus } => (x[plus] - x[minus]) * q_base,
        })
        .zip(&snapshot.links)
        .map(|(q, link)| {
            if link.kind == LinkKind::Pump {
                pump_flow(q)
            } else {
                q
            }
        })
        .collect();
    let emitter_flows: Vec<f64> = emitter_var
        .iter()
        .map(|v| v.map_or(0.0, |e| x[e] * q_base))
        .collect();
    let heads: Vec<f64> = snapshot
        .nodes
        .iter()
        .zip(&head_var)
        .map(|(n, v)| match (v, n.fixed_head) {
            (Some(v), _) => x[*v] * h_base,
            (None, Some(h)) => h,
            (None, None) => unreachable!("every node is fixed or a junction"),
        })
        .collect();
    let speeds: Vec<f64> = speed_var.iter().map(|v| v.map_or(1.0, |v| x[v])).collect();
    // Judge the state by the pump curves at the speeds the solve chose.
    let residuals = check_solution(
        &at_speeds(snapshot, &speeds),
        &flows,
        &heads,
        &emitter_flows,
    );
    let state = WaterNlpSolution {
        formulation,
        flows,
        heads,
        emitter_flows,
        iterations,
        stage,
        pairs: n_pairs,
        max_abs_product,
        residuals,
    };
    Ok((state, speeds))
}

/// A starting state from the convex content model, solved with every
/// active control valve open (forward only, at its open-valve loss): a
/// state that balances mass and nearly satisfies the head losses, where a
/// cold start has every flow at a tenth of the total demand. `None` when the
/// content model cannot solve it; the cold start stands then.
fn content_start(snapshot: &HydraulicSnapshot) -> Option<crate::WaterFlowSolution> {
    let mut relaxed = snapshot.clone();
    for l in &mut relaxed.links {
        if let LinkLaw::Control { m, .. } = l.law {
            l.law = LinkLaw::Resistance {
                r: 0.0,
                alpha: 2.0,
                m,
                direction: FlowDirection::Forward,
            };
        }
    }
    crate::solve_water_flow(&relaxed, crate::WaterFlowOptions::default()).ok()
}

/// Write `start`'s heads and flows into the program's starting point, inside
/// the variables' bounds. One-sided flows (and split directions) stay a
/// little above zero, inside their cones; every other variable keeps its
/// built start.
fn seed(
    nlp: &mut WaterNlp,
    start: &crate::WaterFlowSolution,
    link_vars: &[LinkVars],
    head_var: &[Option<usize>],
    speed_var: &[Option<usize>],
    q_base: f64,
    h_base: f64,
) {
    const INSIDE: f64 = 1e-4;
    let mut set = |v: usize, x: f64| {
        let (lo, hi) = (nlp.x_l[v], nlp.x_u[v]);
        if x.is_finite() {
            nlp.x0[v] = x.clamp(lo, hi);
        }
    };
    for (v, h) in head_var.iter().zip(&start.heads) {
        if let Some(v) = *v {
            set(v, h / h_base);
        }
    }
    for ((vars, q), speed) in link_vars.iter().zip(&start.flows).zip(speed_var) {
        let q = q / q_base;
        match *vars {
            LinkVars::Closed => {}
            // A variable-speed pump's flow moves with its speed: leave both.
            LinkVars::Signed(_) if speed.is_some() => {}
            LinkVars::Signed(v) => {
                let one_sided = nlp.x_l[v] >= 0.0;
                set(v, if one_sided { q.max(INSIDE) } else { q });
            }
            // Not seeded: NCD keeps its cold start (see `run`).
            LinkVars::Split { .. } => {}
        }
    }
}

/// Water's density, kg/m³ (EPANET's specific gravity 1).
pub const WATER_DENSITY: f64 = 1000.0;

/// Speed multipliers relative to the snapshot's pump speed. A speed
/// pattern replaces the stated speed before timed controls apply.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct PumpSpeedRange {
    pub pump: String,
    /// Positive: switching a pump off is a discrete decision, outside a
    /// continuous program.
    pub min: f64,
    pub max: f64,
}

/// Minimum pump power at one instant: the pump speeds listed in `speeds`
/// are decisions (for the pumps running at that instant; a closed pump
/// stays closed and reports speed zero), every other pump runs at the
/// snapshot's speed, and every junction keeps at least `min_pressure`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(default)]
pub struct PumpEnergyProblem {
    /// Pump efficiencies: one for every pump, or the network's `[ENERGY]`
    /// data (see [`EfficiencyModel`]).
    pub efficiency: EfficiencyModel,
    /// Pressure floor at every junction, m, unless overridden.
    pub min_pressure: f64,
    /// Keep `min_pressure` only at the junctions with an emitter or drawing
    /// demand at the instant solved: pump suctions, mains on high ground and other
    /// junctions without customers then have no floor but an override.
    pub floor_at_demand_only: bool,
    /// Per-junction floors replacing `min_pressure` (a zone behind a
    /// pressure reducing valve, a junction with no service connection).
    pub pressure_overrides: Vec<(String, f64)>,
    pub speeds: Vec<PumpSpeedRange>,
}

impl PumpEnergyProblem {
    /// The pressure floor of a junction, m, where it has one.
    pub(crate) fn floor(&self, node: &HydraulicNode) -> Option<f64> {
        self.pressure_overrides
            .iter()
            .find(|(id, _)| *id == node.id)
            .map(|(_, p)| *p)
            .or_else(|| {
                let draws = node.demand > 0.0 || node.emitter.is_some();
                (draws || !self.floor_at_demand_only).then_some(self.min_pressure)
            })
    }

    /// Apply identical domains to the nonlinear solve and its relaxation.
    pub(crate) fn validate(&self, snapshot: &HydraulicSnapshot) -> Result<(), WaterFlowError> {
        if !self.min_pressure.is_finite() {
            return Err(WaterFlowError::Solver("nonfinite pressure floor".into()));
        }
        if let EfficiencyModel::Constant(eta) = self.efficiency {
            if !(eta > 0.0 && eta <= 1.0) {
                return Err(WaterFlowError::Solver(
                    "pump efficiency must be in (0, 1]".into(),
                ));
            }
        }
        let mut ids = std::collections::HashSet::new();
        for (id, pressure) in &self.pressure_overrides {
            if !pressure.is_finite() || !ids.insert(id) {
                return Err(WaterFlowError::Solver(format!(
                    "invalid or duplicate pressure override for {id}"
                )));
            }
            if !snapshot
                .nodes
                .iter()
                .any(|n| n.id == *id && n.fixed_head.is_none())
            {
                return Err(WaterFlowError::Solver(format!(
                    "pressure override {id} must name a junction"
                )));
            }
        }
        ids.clear();
        for r in &self.speeds {
            let id = &r.pump;
            if !(ids.insert(id) && r.min > 0.0 && r.min <= r.max && r.max.is_finite()) {
                return Err(WaterFlowError::Solver(format!(
                    "invalid or duplicate speed range for {id}, expected 0 < min <= max"
                )));
            }
            if !snapshot.links.iter().any(|l| {
                l.id == *id
                    && l.kind == LinkKind::Pump
                    && matches!(l.law, LinkLaw::PumpCurve { .. } | LinkLaw::Closed)
            }) {
                return Err(WaterFlowError::Solver(format!(
                    "no pump with a variable head curve named {id}"
                )));
            }
        }
        Ok(())
    }
}

impl Default for PumpEnergyProblem {
    fn default() -> Self {
        Self {
            efficiency: EfficiencyModel::default(),
            min_pressure: 0.0,
            floor_at_demand_only: false,
            pressure_overrides: Vec::new(),
            speeds: Vec::new(),
        }
    }
}

/// A minimum-power operating point.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct PumpEnergySolution {
    /// The hydraulic state; its residuals use the chosen speeds.
    pub state: WaterNlpSolution,
    /// Relative speed of each variable-speed pump, in `speeds` order.
    pub speeds: Vec<(String, f64)>,
    /// Power of every pump, W: `ρ g q (h_to − h_from) / η`, with `η` from
    /// the efficiency curve at the pump's homologous flow where it has one.
    pub pump_power: Vec<(String, f64)>,
    /// Their sum, W.
    pub total_power: f64,
    /// For each pump with an efficiency curve, the largest error of the
    /// quadratic power fit the objective minimised, relative to its peak
    /// power (see [`EfficiencyModel`]).
    pub fit_errors: Vec<(String, f64)>,
    /// Refits of the curve-based power around the operating point after the
    /// first solve (zero without efficiency curves).
    pub refits: usize,
}

/// Minimise pump power over `problem`'s speeds with NC or NCD.
///
/// A pump at relative speed `s` follows the affinity laws, gain
/// `a s² − b s^(2−c) q^c`. Its power `ρ g q · gain / η` enters the objective
/// through that law, which equals the head form wherever the pump's
/// complementarity pair holds (an idle pump has zero flow and zero power
/// either way). The program is nonconvex; the answer is a certified
/// stationary point, not a proven global optimum.
pub fn optimize_pump_energy(
    snapshot: &HydraulicSnapshot,
    formulation: NlpFormulation,
    problem: &PumpEnergyProblem,
    options: WaterNlpOptions,
) -> Result<PumpEnergySolution, WaterFlowError> {
    pump_energy(snapshot, formulation, problem, options, None)
}

/// [`optimize_pump_energy`], reporting to `progress`, which may stop it
/// ([`WaterFlowError::Stopped`]).
pub fn optimize_pump_energy_with(
    snapshot: &HydraulicSnapshot,
    formulation: NlpFormulation,
    problem: &PumpEnergyProblem,
    options: WaterNlpOptions,
    progress: &ProgressSink,
) -> Result<PumpEnergySolution, WaterFlowError> {
    pump_energy(
        snapshot,
        formulation,
        problem,
        options,
        Some(&Monitor::legacy(progress)),
    )
}

/// [`optimize_pump_energy`] with a stop flag, shared limits and a solve observer.
///
/// # Errors
/// As [`optimize_pump_energy`]. A stop is reported separately in [`WaterOutcome`].
pub fn optimize_pump_energy_controlled(
    snapshot: &HydraulicSnapshot,
    formulation: NlpFormulation,
    problem: &PumpEnergyProblem,
    options: WaterNlpOptions,
    control: SolveControl,
) -> Result<WaterOutcome<PumpEnergySolution>, WaterFlowError> {
    controlled(control, None, "Pump energy", false, |progress| {
        pump_energy(snapshot, formulation, problem, options, Some(progress))
    })
}

pub(crate) fn pump_energy(
    snapshot: &HydraulicSnapshot,
    formulation: NlpFormulation,
    problem: &PumpEnergyProblem,
    options: WaterNlpOptions,
    progress: Option<&Monitor>,
) -> Result<PumpEnergySolution, WaterFlowError> {
    problem.validate(snapshot)?;
    let mut laws = power_laws(snapshot, &problem.efficiency, Centres::near(&[]))?;
    // Solve, then refit each efficiency curve's power around the operating
    // point until it settles (no refit without a curve).
    let mut centres: Vec<Option<f64>> = Vec::new();
    let mut refits = 0;
    let (state, link_speeds) = loop {
        let (state, link_speeds) = run(
            snapshot,
            formulation,
            Some(problem),
            &centres,
            options,
            progress,
        )?;
        let next = homologous_flows(&laws, &state.flows, &link_speeds);
        if next.iter().all(Option::is_none) || settled(&centres, &next) || refits == MAX_REFITS {
            break (state, link_speeds);
        }
        refits += 1;
        if emit(progress, &Progress::Refit { refit: refits }) == Flow::Stop {
            return Err(WaterFlowError::Stopped);
        }
        laws = power_laws(snapshot, &problem.efficiency, Centres::near(&next))?;
        centres = next;
    };
    let speeds = problem
        .speeds
        .iter()
        .map(|r| {
            let li = snapshot.links.iter().position(|l| l.id == r.pump);
            (
                r.pump.clone(),
                li.map_or(0.0, |li| reported_speed(snapshot, &link_speeds, li)),
            )
        })
        .collect();
    let pump_power = pump_powers(snapshot, &laws, &state.flows, &state.heads, &link_speeds)?;
    let total_power: f64 = pump_power.iter().map(|(_, p)| p).sum();
    if !total_power.is_finite() {
        return Err(WaterFlowError::Solver("nonfinite pump power".into()));
    }
    Ok(PumpEnergySolution {
        state,
        speeds,
        pump_power,
        total_power,
        fit_errors: fit_errors(snapshot, &laws),
        refits,
    })
}

/// One speed variable per listed pump, by snapshot link.
fn speed_variables(
    snapshot: &HydraulicSnapshot,
    energy: Option<&PumpEnergyProblem>,
    cols: &mut Columns,
) -> Result<Vec<Option<usize>>, WaterFlowError> {
    let mut speed_var = vec![None; snapshot.links.len()];
    for r in energy.map_or(&[][..], |e| &e.speeds[..]) {
        let li = snapshot
            .links
            .iter()
            .position(|l| l.id == r.pump)
            .ok_or_else(|| WaterFlowError::Solver(format!("no pump `{}`", r.pump)))?;
        if !(r.min > 0.0 && r.min <= r.max) {
            return Err(WaterFlowError::Solver(format!(
                "speed range of `{}` must satisfy 0 < min <= max",
                r.pump
            )));
        }
        let link = &snapshot.links[li];
        if link.kind != LinkKind::Pump {
            return Err(WaterFlowError::Solver(format!(
                "`{}` is not a pump",
                r.pump
            )));
        }
        match link.law {
            // Running: its speed is a decision.
            LinkLaw::PumpCurve { .. } => {
                speed_var[li] = Some(cols.add(r.min, r.max, 1.0f64.clamp(r.min, r.max)));
            }
            // Closed at this instant (its status, a timed control): no
            // decision; switching it on is a discrete choice.
            LinkLaw::Closed => {}
            _ => {
                return Err(WaterFlowError::Solver(format!(
                    "pump `{}` has no head curve to vary",
                    r.pump
                )));
            }
        }
    }
    Ok(speed_var)
}

/// A listed pump's relative speed for reporting: zero while it is closed.
pub(crate) fn reported_speed(snapshot: &HydraulicSnapshot, speeds: &[f64], li: usize) -> f64 {
    if matches!(snapshot.links[li].law, LinkLaw::Closed) {
        0.0
    } else {
        speeds[li]
    }
}

/// `snapshot` with each pump curve scaled to its relative speed.
fn at_speeds(snapshot: &HydraulicSnapshot, speeds: &[f64]) -> HydraulicSnapshot {
    let mut scaled = snapshot.clone();
    for (l, &s) in scaled.links.iter_mut().zip(speeds) {
        if let LinkLaw::PumpCurve { a, b, c } = &mut l.law {
            *a *= s * s;
            *b *= s.powf(2.0 - *c);
        }
    }
    scaled
}
