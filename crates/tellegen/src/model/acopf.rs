//! Exact polar AC OPF expressions compiled from PowerIO's canonical preparation.
//!
//! This module deliberately stops at the private nonlinear-program boundary.
//! Solver status mapping and portable solution emission belong to the next
//! layer, while all electrical semantics and stable source/index maps live here.

mod angles;
mod hybrid;
#[cfg(feature = "ots")]
mod switching;
pub(crate) use hybrid::solve_joint_ac_dc;
#[cfg(feature = "ots")]
pub(crate) use switching::solve_ots_dispatch;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use crate::control::{Accuracy, SolveControl, SolveEvent, SolverSettings, StopReason};
use crate::nlp::{configure_restoration, CancellableNlTnlp, SolverLog};
use pounce_nl::nl_reader::{BinOp, Expr, NlProblem, NlProblemParts, NlTnlp, UnaryOp};
use pounce_rs::restoration::{run_second_opinion_ladder, SecondOpinionOutcome};
use pounce_rs::{ApplicationReturnStatus, IpoptApplication, TNLP};
use powerio::LoadVoltageModel;
use powerio_matrix::{
    build_ac_opf_preparation, AcOpfAssemblyOptions, AcOpfPreparation, PreparedObjective, Units,
};
use powerio_prob::AcOpfInstance;
use sha2::{Digest, Sha256};

use super::{
    reject_unsupported_active_elements, validate_canonical_identity, HvdcLines, PiecewiseCost,
};

const INF: f64 = 1.0e19;
const FORMULATION_TAG: &[u8] = b"tellegen/acopf/polar-v2";
const PRIMAL_TOLERANCE: f64 = 1.0e-6;
/// Iterations allowed in total across the base solve, POUNCE's own re-solves
/// and every recovery attempt. `max_iter` below limits each of them alone, so
/// without this a failing case could run it up to five times over.
const TOTAL_ITERATION_BUDGET: usize = 2000;
/// POUNCE's `max_iter` below: the most one solve may run.
const PER_SOLVE_MAX_ITER: u32 = 1000;
// Gradient-based scaling with a cut-off of 10 brings the objective (costs of
// thousands per per-unit MW) and the admittance-sized constraint gradients to
// a common size. On PGLib cases it cuts iterations severalfold against no
// scaling, and the cut-off matters: the solver default of 100 leaves
// case1888_rte at a worse local solution.
//
// `tol` is tested on the scaled problem, where the objective is divided by a
// few hundred. The two absolute tolerances below hold the unscaled
// complementarity and dual infeasibility to what the unscaled solve reached,
// so objectives and multipliers keep their accuracy for a few more iterations.
const POUNCE_OPTIONS: &str = "linear_solver feral
hessian_approximation exact
nlp_scaling_method gradient-based
nlp_scaling_max_gradient 10
linear_system_scaling none
tol 1e-8
constr_viol_tol 1e-8
compl_inf_tol 1e-8
dual_inf_tol 1e-6
acceptable_tol 1e-7
max_iter 1000
print_level 0
";

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct AcOpfResidualCheck {
    pub(crate) active_balance: f64,
    pub(crate) reactive_balance: f64,
    pub(crate) variable_bounds: f64,
    pub(crate) reference_angles: f64,
    pub(crate) angle_limits: f64,
    pub(crate) thermal_limits: f64,
    pub(crate) piecewise_epigraph: f64,
    pub(crate) objective: f64,
}

impl AcOpfResidualCheck {
    pub(crate) fn max_violation(self) -> f64 {
        self.active_balance
            .max(self.reactive_balance)
            .max(self.variable_bounds)
            .max(self.reference_angles)
            .max(self.angle_limits)
            .max(self.thermal_limits)
            .max(self.piecewise_epigraph)
            .max(self.objective)
    }
}

/// A converged POUNCE point after an independent calculation from PowerIO's
/// prepared arrays.
#[derive(Clone, Debug)]
pub(crate) struct AcOpfSolved {
    pub(crate) preparation: AcOpfPreparation,
    pub(crate) va: Vec<f64>,
    pub(crate) vm: Vec<f64>,
    pub(crate) pg: Vec<f64>,
    pub(crate) qg: Vec<f64>,
    pub(crate) p_injection: Vec<f64>,
    pub(crate) q_injection: Vec<f64>,
    pub(crate) p_from: Vec<f64>,
    pub(crate) q_from: Vec<f64>,
    pub(crate) p_to: Vec<f64>,
    pub(crate) q_to: Vec<f64>,
    pub(crate) objective: f64,
    pub(crate) service_shed_pu: Vec<f64>,
    pub(crate) generation_cost: Option<f64>,
    pub(crate) residuals: AcOpfResidualCheck,
    pub(crate) iterations: i32,
    pub(crate) recovery: AcOpfRecovery,

    pub(crate) solver_status: ApplicationReturnStatus,
    /// Why the solve stopped before converging, for a point kept from a
    /// stopped solve; `None` for a converged, validated point.
    pub(crate) stopped: Option<StopReason>,
    /// The limits a soft-limit solve violated, and what the violations cost
    /// in the objective; empty and `None` without soft limits.
    pub(crate) violations: Vec<Violation>,
    pub(crate) violation_cost: Option<f64>,
    pub(crate) solver_constraint_violation: f64,
    pub(crate) solver_kkt_error: f64,
    pub(crate) fingerprint: String,
    /// The compiled program with the solver's point and multipliers, for
    /// prices and sensitivities. `None` when the solver returned no
    /// multipliers, and for the joint AC/DC solve, whose augmented program
    /// has no validated price convention.
    pub(crate) dual: Option<AcOpfDualPoint>,
    /// The solver log the settings asked for (`print_level` above zero).
    pub(crate) log: Option<String>,
}

impl AcOpfSolved {
    pub(crate) fn physically_feasible(&self) -> bool {
        self.residuals.max_violation() <= PRIMAL_TOLERANCE && self.violations.is_empty()
    }
}

/// The compiled program, the accepted point and POUNCE's multipliers at it.
///
/// The multipliers follow the Lagrangian `f + lambda' g - z_lower' (x - x_l)
/// + z_upper' (x - x_u)` with `z >= 0`: a balance row's `lambda` is minus the
/// marginal cost of demand at its bus, an inequality row at its lower bound
/// has `lambda <= 0`, and one at its upper bound has `lambda >= 0`.
#[derive(Clone, Debug)]
// Without the `sensitivity` feature only the balance multipliers are read.
#[cfg_attr(not(feature = "sensitivity"), allow(dead_code))]
pub(crate) struct AcOpfDualPoint {
    pub(crate) problem: NlProblem,
    pub(crate) columns: AcOpfColumns,
    pub(crate) rows: AcOpfRows,
    pub(crate) x: Vec<f64>,
    pub(crate) lambda: Vec<f64>,
    pub(crate) z_lower: Vec<f64>,
    pub(crate) z_upper: Vec<f64>,
}

impl AcOpfSolved {
    /// Marginal cost of active and reactive demand per bus, in objective
    /// units per per-unit power: minus the balance multipliers.
    pub(crate) fn nodal_prices(&self) -> Option<(Vec<f64>, Vec<f64>)> {
        let dual = self.dual.as_ref()?;
        let price = |rows: &[usize]| rows.iter().map(|&row| -dual.lambda[row]).collect();
        Some((price(&dual.rows.p_balance), price(&dual.rows.q_balance)))
    }
}

/// Recovery diagnostics keep the original verdict and total work visible even
/// when POUNCE promotes a later solve. Restoration counts describe the selected
/// solve, as do its KKT and constraint residuals.
#[derive(Clone, Debug, Default)]
pub(crate) struct AcOpfRecovery {
    pub(crate) base_status: String,
    pub(crate) total_iterations: usize,
    pub(crate) restoration_calls: usize,
    pub(crate) base_restoration_calls: usize,
    pub(crate) attempts: Vec<String>,
    pub(crate) promoted_by: Option<String>,
}

/// The recorded assembly policy for the canonical model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct AcOpfAssemblyPolicy {
    pub(super) units: Units,
    pub(super) skip_zero_impedance: bool,
    pub(super) synthesize_unrated_limits: bool,
    pub(super) correct_angle_difference_bounds: bool,
}

impl AcOpfAssemblyPolicy {
    const CANONICAL: Self = Self {
        units: Units::PerUnit,
        skip_zero_impedance: false,
        synthesize_unrated_limits: false,
        correct_angle_difference_bounds: true,
    };

    fn options(self) -> AcOpfAssemblyOptions {
        AcOpfAssemblyOptions::default()
            .with_units(self.units)
            .with_skip_zero_impedance(self.skip_zero_impedance)
            .with_synthesize_unrated_limits(self.synthesize_unrated_limits)
            .with_correct_angle_difference_bounds(self.correct_angle_difference_bounds)
    }
}

/// Stable variable columns. Every vector is indexed in PowerIO preparation order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AcOpfColumns {
    pub(crate) va: Vec<usize>,
    pub(crate) vm: Vec<usize>,
    pub(crate) pg: Vec<usize>,
    pub(crate) qg: Vec<usize>,
    /// One entry per generator; `None` for a quadratic/no-cost generator.
    pub(crate) piecewise_epigraph: Vec<Option<usize>>,
}

/// Stable constraint rows. Optional branch rows preserve branch-column alignment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AcOpfRows {
    pub(crate) p_balance: Vec<usize>,
    pub(crate) q_balance: Vec<usize>,
    pub(crate) reference_angle: Vec<usize>,
    pub(crate) angle_difference: Vec<Option<usize>>,
    pub(crate) thermal_from: Vec<Option<usize>>,
    pub(crate) thermal_to: Vec<Option<usize>>,
    /// Segment rows for each generator's exact convex piecewise epigraph.
    pub(crate) piecewise_segments: Vec<Vec<usize>>,
}

/// The private exact model plus everything later solve/emission code needs to
/// map POUNCE vectors back to PowerIO identities.
#[derive(Clone, Debug)]
#[cfg_attr(not(test), allow(dead_code))]
pub(super) struct CanonicalAcOpfModel {
    pub(super) preparation: AcOpfPreparation,
    pub(super) policy: AcOpfAssemblyPolicy,
    pub(super) columns: AcOpfColumns,
    pub(super) rows: AcOpfRows,
    pub(super) fingerprint: String,
    problem: NlProblem,
    /// The slack columns of softened limits, when any were softened.
    soft: Option<SoftColumns>,
    /// What the program minimizes.
    goal: AcOpfGoal,
    service: Option<(crate::load_service::LoadServicePolicy, Vec<ServiceColumn>)>,
    pv_regulators: Vec<PvRegulator>,
}

#[derive(Clone, Debug)]
struct PvRegulator {
    bus: usize,
    setpoint: f64,
    qmin: f64,
    qmax: f64,
}

#[derive(Clone, Debug)]
struct ServiceColumn {
    bus: usize,
    column: usize,
    load: crate::load_service::Load,
}

impl CanonicalAcOpfModel {
    pub(super) fn tnlp(&self) -> Result<NlTnlp, String> {
        NlTnlp::try_new(self.problem.clone())
    }

    #[cfg(test)]
    pub(super) fn problem(&self) -> &NlProblem {
        &self.problem
    }
}

#[derive(Default)]
struct RowsBuilder {
    expressions: Vec<Expr>,
    lower: Vec<f64>,
    upper: Vec<f64>,
    names: Vec<String>,
}

impl RowsBuilder {
    fn push(&mut self, name: String, expression: Expr, lower: f64, upper: f64) -> usize {
        let row = self.expressions.len();
        self.expressions.push(expression);
        self.lower.push(lower);
        self.upper.push(upper);
        self.names.push(name);
        row
    }
}

#[derive(Clone)]
struct BranchFlow {
    p_from: Expr,
    q_from: Expr,
    p_to: Expr,
    q_to: Expr,
}

fn constant(value: f64) -> Expr {
    Expr::Const(value)
}

fn variable(index: usize) -> Expr {
    Expr::Var(index)
}

fn binary(op: BinOp, lhs: Expr, rhs: Expr) -> Expr {
    Expr::Binary(op, Box::new(lhs), Box::new(rhs))
}

fn add(lhs: Expr, rhs: Expr) -> Expr {
    binary(BinOp::Add, lhs, rhs)
}

fn subtract(lhs: Expr, rhs: Expr) -> Expr {
    binary(BinOp::Sub, lhs, rhs)
}

fn multiply(lhs: Expr, rhs: Expr) -> Expr {
    binary(BinOp::Mul, lhs, rhs)
}

fn scaled(scale: f64, value: Expr) -> Expr {
    multiply(constant(scale), value)
}

fn square(value: Expr) -> Expr {
    binary(BinOp::Pow, value, constant(2.0))
}

fn unary(op: UnaryOp, value: Expr) -> Expr {
    Expr::Unary(op, Box::new(value))
}

fn sum(terms: Vec<Expr>) -> Expr {
    match terms.len() {
        0 => constant(0.0),
        1 => terms.into_iter().next().expect("one term"),
        _ => Expr::Sum(terms),
    }
}

fn cse(value: Expr) -> Expr {
    Expr::Cse(Arc::new(value))
}

fn finite_or(value: f64, fallback: f64) -> f64 {
    if value.is_finite() {
        value
    } else {
        fallback
    }
}

fn clamp_start(value: f64, lower: f64, upper: f64) -> f64 {
    finite_or(value, 0.0).clamp(lower, upper)
}

fn element_name(kind: &str, row: usize, uid: Option<&str>) -> String {
    uid.map_or_else(
        || format!("{kind}[{row}]"),
        |uid| format!("{kind} \"{uid}\""),
    )
}

pub(crate) fn validate_supported(instance: &AcOpfInstance) -> Result<(), String> {
    let network = instance.network();
    network.validate().map_err(|error| error.to_string())?;
    validate_canonical_identity(network)?;
    if network.is_normalized() {
        super::reject_unfiltered_normalized_elements(network)?;
    }

    if let Some((row, storage)) = network
        .storage()
        .iter()
        .enumerate()
        .find(|(_, storage)| storage.in_service)
    {
        return Err(format!(
            "{} is in service; canonical AC OPF does not model storage behavior",
            element_name("storage", row, storage.uid.as_deref())
        ));
    }
    if let Some((row, load)) = network.loads().iter().enumerate().find(|(_, load)| {
        load.in_service
            && !matches!(
                load.voltage_model.as_ref(),
                None | Some(LoadVoltageModel::ConstantPower)
            )
    }) {
        return Err(format!(
            "{} declares voltage-dependent demand; canonical AC OPF supports constant-power loads only",
            element_name("load", row, load.uid.as_deref())
        ));
    }
    if let Some((row, generator)) = network
        .generators()
        .iter()
        .enumerate()
        .find(|(_, generator)| super::regulates_remote(generator))
    {
        return Err(format!(
            "{} regulates a remote bus; canonical AC OPF supports local voltage control only",
            element_name("generator", row, generator.uid.as_deref())
        ));
    }

    super::reject_active_svcs(network)?;
    reject_unsupported_active_elements(network, HvdcLines::Reject)
}

fn validate_bounds(name: &str, lower: f64, upper: f64) -> Result<(), String> {
    if !lower.is_finite() || !upper.is_finite() || lower > upper {
        return Err(format!(
            "{name} has invalid bounds [{lower}, {upper}]; expected finite lower <= upper"
        ));
    }
    Ok(())
}

fn branch_flow(
    prep: &AcOpfPreparation,
    columns: &AcOpfColumns,
    vm_squared: &[Expr],
    branch: usize,
) -> BranchFlow {
    let f = prep.branches.from_bus[branch];
    let t = prep.branches.to_bus[branch];
    // PowerIO's pi-model block `Y = G + jB` of the branch. With
    // `wr + j wi = V_f conj(V_t)`, the terminal flows are
    //   pf =  Gff vf^2 + Gft wr + Bft wi    qf = -Bff vf^2 - Bft wr + Gft wi
    //   pt =  Gtt vt^2 + Gtf wr - Btf wi    qt = -Btt vt^2 - Btf wr - Gtf wi
    let [yff, yft, ytf, ytt] = prep.branches.calc_branch_admittance(branch);

    let vf = variable(columns.vm[f]);
    let vt = variable(columns.vm[t]);
    let vf_squared = vm_squared[f].clone();
    let vt_squared = vm_squared[t].clone();
    let angle = cse(subtract(variable(columns.va[f]), variable(columns.va[t])));
    let voltage_product = cse(multiply(vf, vt));
    let wr = cse(multiply(
        voltage_product.clone(),
        unary(UnaryOp::Cos, angle.clone()),
    ));
    let wi = cse(multiply(voltage_product, unary(UnaryOp::Sin, angle)));

    let p_from = cse(sum(vec![
        scaled(yff.re, vf_squared.clone()),
        scaled(yft.re, wr.clone()),
        scaled(yft.im, wi.clone()),
    ]));
    let q_from = cse(sum(vec![
        scaled(-yff.im, vf_squared),
        scaled(-yft.im, wr.clone()),
        scaled(yft.re, wi.clone()),
    ]));
    let p_to = cse(sum(vec![
        scaled(ytt.re, vt_squared.clone()),
        scaled(ytf.re, wr.clone()),
        scaled(-ytf.im, wi.clone()),
    ]));
    let q_to = cse(sum(vec![
        scaled(-ytt.im, vt_squared),
        scaled(-ytf.im, wr),
        scaled(-ytf.re, wi),
    ]));

    BranchFlow {
        p_from,
        q_from,
        p_to,
        q_to,
    }
}

/// Compile the exact canonical polar model. The formulation uses these row signs:
/// nodal injection minus withdrawal equals zero; thermal rows are nonnegative
/// remaining squared MVA margin; piecewise rows are nonnegative epigraph margin.
/// Where a solve starts.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) enum StartPoint {
    /// The case's stored voltages and dispatch (the instance's initial point).
    #[default]
    Case,
    /// Every voltage at 1 pu and angle zero, every generator at the middle
    /// of its range.
    Flat,
    /// Given values; anything not given keeps the case's value.
    Values(StartValues),
}

/// Starting values by source identity: bus id for `vm` (pu) and `va`
/// (radians), generator id (source row plus one) for `pg` (MW) and `qg`
/// (MVAr).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct StartValues {
    pub(crate) from_solution: bool,
    pub(crate) vm: std::collections::HashMap<usize, f64>,
    pub(crate) va: std::collections::HashMap<usize, f64>,
    pub(crate) pg: std::collections::HashMap<usize, f64>,
    pub(crate) qg: std::collections::HashMap<usize, f64>,
}

/// Write `start` into the model's initial point, inside the variable bounds.
fn apply_start(model: &mut CanonicalAcOpfModel, start: &StartPoint) {
    let prep = &model.preparation;
    let columns = &model.columns;
    let problem = &mut model.problem;
    let mut set = |column: usize, value: f64| {
        if value.is_finite() {
            problem.x0[column] = clamp_start(value, problem.x_l[column], problem.x_u[column]);
        }
    };
    let middle = |lower: f64, upper: f64| match (lower.is_finite(), upper.is_finite()) {
        (true, true) => 0.5 * (lower + upper),
        _ => 0.0,
    };
    match start {
        StartPoint::Case => return,
        StartPoint::Flat => {
            for bus in 0..prep.n_buses {
                set(columns.va[bus], 0.0);
                set(columns.vm[bus], 1.0);
            }
            for generator in 0..prep.n_generators() {
                let (p, q) = (columns.pg[generator], columns.qg[generator]);
                let (pl, pu, ql, qu) = (
                    problem.x_l[p],
                    problem.x_u[p],
                    problem.x_l[q],
                    problem.x_u[q],
                );
                set(p, middle(pl, pu));
                set(q, middle(ql, qu));
            }
        }
        StartPoint::Values(values) => {
            let base = prep.base_mva;
            for bus in 0..prep.n_buses {
                let id = prep.bus_ids[bus].0;
                if let Some(&vm) = values.vm.get(&id) {
                    set(columns.vm[bus], vm);
                }
                if let Some(&va) = values.va.get(&id) {
                    set(columns.va[bus], va);
                }
            }
            for generator in 0..prep.n_generators() {
                let Some(row) = prep.generators.source_rows[generator] else {
                    continue;
                };
                if let Some(&pg) = values.pg.get(&(row + 1)) {
                    set(columns.pg[generator], pg / base);
                }
                if let Some(&qg) = values.qg.get(&(row + 1)) {
                    set(columns.qg[generator], qg / base);
                }
            }
        }
    }
    // A piecewise cost's epigraph starts on its curve at the new dispatch.
    for generator in 0..prep.n_generators() {
        if let (Some(epigraph), Some(cost)) = (
            columns.piecewise_epigraph[generator],
            &prep.generators.piecewise_linear[generator],
        ) {
            problem.x0[epigraph] = piecewise_value(cost, problem.x0[columns.pg[generator]]);
        }
    }
}

/// What an AC OPF minimizes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum AcOpfGoal {
    /// The objective the instance declares: generation cost, or nothing for
    /// a case without cost data.
    #[default]
    Declared,
    /// Total active generation less the fixed demand: the network's losses,
    /// series and shunt, in MW.
    Losses,
    /// Nothing: any point that meets every limit.
    Feasibility,
}

/// Turns a preparation into the thermal limits a program may keep, in
/// branch order; a limit is kept where it is active and selected.
pub(crate) type ThermalSelection = Box<dyn Fn(&AcOpfPreparation) -> Result<Vec<bool>, String>>;

/// The program a solve compiles: its objective and which limits it keeps.
pub(crate) struct ProgramOptions {
    pub(crate) goal: AcOpfGoal,
    /// Keep the branch angle difference limits.
    pub(crate) angle_limits: bool,
    /// Keep only these thermal limits; `None` keeps every active one.
    pub(crate) thermal: Option<ThermalSelection>,
}

impl Default for ProgramOptions {
    fn default() -> Self {
        Self {
            goal: AcOpfGoal::Declared,
            angle_limits: true,
            thermal: None,
        }
    }
}

impl ProgramOptions {
    /// Drop the limits the options leave out, and the declared cost when the
    /// program minimizes something else.
    fn apply(&self, prep: &mut AcOpfPreparation) -> Result<(), String> {
        if !self.angle_limits {
            prep.branches.angle_bound_active.fill(false);
        }
        if let Some(select) = &self.thermal {
            let keep = select(prep)?;
            if keep.len() != prep.n_branches() {
                return Err("thermal limit selection does not match the branches".into());
            }
            for (active, keep) in prep.branches.thermal_limit_active.iter_mut().zip(keep) {
                *active &= keep;
            }
        }
        if self.goal != AcOpfGoal::Declared {
            // No cost columns or terms; losses are added as their own terms.
            prep.objective = PreparedObjective::Feasibility;
        }
        Ok(())
    }
}

/// Which limits a solve may violate at a cost, and the cost per per-unit of
/// violation (MVA over a rating, pu outside a voltage band, radians outside
/// an angle difference band) in the objective's units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SoftLimitPolicy {
    pub(crate) penalty: f64,
    pub(crate) thermal: bool,
    pub(crate) voltage: bool,
    pub(crate) angle: bool,
}

/// The slack columns of softened limits, by branch or bus in preparation
/// order.
#[derive(Clone, Debug, Default)]
pub(crate) struct SoftColumns {
    penalty: f64,
    thermal: Vec<Option<usize>>,
    vm_low: Vec<Option<usize>>,
    vm_high: Vec<Option<usize>>,
    angle_low: Vec<Option<usize>>,
    angle_high: Vec<Option<usize>>,
}

impl SoftColumns {
    fn columns(&self) -> impl Iterator<Item = usize> + '_ {
        [
            &self.thermal,
            &self.vm_low,
            &self.vm_high,
            &self.angle_low,
            &self.angle_high,
        ]
        .into_iter()
        .flatten()
        .flatten()
        .copied()
    }

    /// The penalty the objective carries at `x`.
    fn cost(&self, x: &[f64]) -> f64 {
        self.penalty * self.columns().map(|column| x[column]).sum::<f64>()
    }
}

/// One limit a soft-limit solve violated, in preparation order and per unit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Violation {
    pub(crate) kind: ViolationKind,
    /// The branch (thermal, angle) or bus (voltage), in preparation order.
    pub(crate) index: usize,
    pub(crate) limit: f64,
    pub(crate) value: f64,
    pub(crate) amount: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ViolationKind {
    Thermal,
    VoltageMin,
    VoltageMax,
    AngleMin,
    AngleMax,
}

/// Compile `instance` with the limits `policy` names made soft: each gets a
/// nonnegative slack that widens it, priced at `policy.penalty` per unit.
fn compile_soft_ac_opf_model(
    instance: &AcOpfInstance,
    program: &ProgramOptions,
    policy: SoftLimitPolicy,
) -> Result<CanonicalAcOpfModel, String> {
    let mut soft = SoftColumns::default();
    let soften = |prep: &AcOpfPreparation,
                  columns: &AcOpfColumns,
                  rows: &AcOpfRows,
                  parts: &mut NlProblemParts,
                  flows: &[BranchFlow]| {
        soft.penalty = policy.penalty;
        let slack = |parts: &mut NlProblemParts, name: String| {
            let column = parts.x0.len();
            parts.x_l.push(0.0);
            parts.x_u.push(INF);
            parts.x0.push(0.0);
            parts.var_names.push(name);
            column
        };
        let m = prep.n_branches();
        let n = prep.n_buses;
        soft.thermal = vec![None; m];
        soft.angle_low = vec![None; m];
        soft.angle_high = vec![None; m];
        soft.vm_low = vec![None; n];
        soft.vm_high = vec![None; n];
        let angle_caps = policy.angle.then(|| angles::slack_caps(prep, rows, None));
        for branch in 0..m {
            let identity = &prep.branches.identities[branch];
            if policy.thermal {
                if let (Some(from), Some(to)) = (rows.thermal_from[branch], rows.thermal_to[branch])
                {
                    // (s_max + σ)² − |S|² ≥ 0, written as the hard row plus
                    // 2 s_max σ + σ².
                    let sigma = slack(parts, format!("thermal_slack[{identity}]"));
                    let limit = prep.branches.s_max[branch];
                    for row in [from, to] {
                        let widened = add(
                            parts.constraints[row].clone(),
                            add(
                                scaled(2.0 * limit, variable(sigma)),
                                square(variable(sigma)),
                            ),
                        );
                        parts.constraints[row] = if limit == 0.0 {
                            // Keep the margin in power units away from zero.
                            // The positive denominator preserves its sign.
                            let denom =
                                unary(UnaryOp::Sqrt, add(square(variable(sigma)), constant(1e-8)));
                            binary(BinOp::Div, widened, denom)
                        } else {
                            widened
                        };
                    }
                    if limit == 0.0 {
                        // The squared margin has no gradient at zero.
                        // Support the same cone by its component bounds.
                        let f = &flows[branch];
                        for (i, component) in [&f.p_from, &f.q_from, &f.p_to, &f.q_to]
                            .into_iter()
                            .enumerate()
                        {
                            for sign in [-1., 1.] {
                                parts
                                    .constraints
                                    .push(add(variable(sigma), scaled(sign, component.clone())));
                                parts.g_l.push(0.0);
                                parts.g_u.push(INF);
                                parts
                                    .con_names
                                    .push(format!("soft_zero[{identity},{i},{sign}]"));
                            }
                        }
                    }
                    soft.thermal[branch] = Some(sigma);
                }
            }
            if let Some(caps) = &angle_caps {
                if let Some(row) = rows.angle_difference[branch] {
                    let low = slack(parts, format!("angle_low_slack[{identity}]"));
                    let high = slack(parts, format!("angle_high_slack[{identity}]"));
                    parts.x_u[low] = caps[branch];
                    parts.x_u[high] = caps[branch];
                    let widened = add(
                        parts.constraints[row].clone(),
                        subtract(variable(low), variable(high)),
                    );
                    parts.constraints[row] = widened;
                    soft.angle_low[branch] = Some(low);
                    soft.angle_high[branch] = Some(high);
                }
            }
        }
        if policy.voltage {
            for bus in 0..n {
                if !prep.buses.voltage_bound_active[bus] {
                    continue;
                }
                let vm = columns.vm[bus];
                let id = prep.bus_ids[bus].0;
                parts.x_l[vm] = 0.0;
                parts.x_u[vm] = INF;
                let low = slack(parts, format!("vm_low_slack[{id}]"));
                let high = slack(parts, format!("vm_high_slack[{id}]"));
                parts.constraints.push(add(variable(vm), variable(low)));
                parts.g_l.push(prep.buses.vm_min[bus]);
                parts.g_u.push(INF);
                parts.con_names.push(format!("vm_min[{id}]"));
                parts
                    .constraints
                    .push(subtract(variable(vm), variable(high)));
                parts.g_l.push(-INF);
                parts.g_u.push(prep.buses.vm_max[bus]);
                parts.con_names.push(format!("vm_max[{id}]"));
                soft.vm_low[bus] = Some(low);
                soft.vm_high[bus] = Some(high);
            }
        }
        let slacks: Vec<Expr> = soft.columns().map(variable).collect();
        if !slacks.is_empty() {
            parts.objective = add(
                std::mem::replace(&mut parts.objective, constant(0.0)),
                scaled(policy.penalty, sum(slacks)),
            );
        }
        Ok(())
    };
    let mut model = compile_ac_model(instance, program, soften, None, None, Some(policy))?;
    model.soft = Some(soft);
    // A softened program is another program than the hard one.
    model.fingerprint = format!(
        "{}+soft(penalty={},thermal={},voltage={},angle={})",
        model.fingerprint, policy.penalty, policy.thermal, policy.voltage, policy.angle
    );
    Ok(model)
}

/// Give each soft limit the slack required by the initial voltages. A
/// power-flow start can already violate a rating. Starting the squared
/// thermal constraint with zero slack can drive an otherwise good start
/// onto a different, very expensive periodic branch of the angle equations.
fn seed_soft_limits(model: &mut CanonicalAcOpfModel, control: &SolveControl) {
    let Some(soft) = &model.soft else { return };
    let values = |columns: &[usize]| {
        columns
            .iter()
            .map(|&i| model.problem.x0[i])
            .collect::<Vec<_>>()
    };
    let vm = values(&model.columns.vm);
    let mut va = values(&model.columns.va);
    angles::unwrap_angle_start(model, soft, &mut va);
    angles::refine_start(model, &mut va, control);
    let Some(soft) = &model.soft else { return };
    for (&i, &a) in model.columns.va.iter().zip(&va) {
        model.problem.x0[i] = a;
    }
    let flows = model.preparation.branches.calc_branch_flows(&vm, &va);
    let ends = [
        (&flows.pf[..], &flows.qf[..]),
        (&flows.pt[..], &flows.qt[..]),
    ];
    for v in soft_violations(model, soft, &vm, &va, ends) {
        let column = match v.kind {
            ViolationKind::Thermal => soft.thermal[v.index],
            ViolationKind::VoltageMin => soft.vm_low[v.index],
            ViolationKind::VoltageMax => soft.vm_high[v.index],
            ViolationKind::AngleMin => soft.angle_low[v.index],
            ViolationKind::AngleMax => soft.angle_high[v.index],
        };
        if let Some(i) = column {
            model.problem.x0[i] = v.amount.min(model.problem.x_u[i]);
        }
    }
}

/// The limits a soft-limit point violates, in per unit and radians.
fn soft_violations(
    model: &CanonicalAcOpfModel,
    soft: &SoftColumns,
    vm: &[f64],
    va: &[f64],
    ends: [(&[f64], &[f64]); 2],
) -> Vec<Violation> {
    let prep = &model.preparation;
    let mut out = Vec::new();
    let mut push = |kind, index, limit, value, amount: f64| {
        if amount > 0.0 {
            out.push(Violation {
                kind,
                index,
                limit,
                value,
                amount,
            });
        }
    };
    for branch in 0..prep.n_branches() {
        if soft.thermal[branch].is_some() {
            let limit = prep.branches.s_max[branch];
            let [from, to] = ends.map(|(p, q)| p[branch].hypot(q[branch]));
            let value = from.max(to);
            push(ViolationKind::Thermal, branch, limit, value, value - limit);
        }
        if soft.angle_low[branch].is_some() {
            let angle = va[prep.branches.from_bus[branch]] - va[prep.branches.to_bus[branch]];
            let (low, high) = (
                prep.branches.angle_min[branch],
                prep.branches.angle_max[branch],
            );
            push(ViolationKind::AngleMin, branch, low, angle, low - angle);
            push(ViolationKind::AngleMax, branch, high, angle, angle - high);
        }
    }
    for (bus, &v) in vm.iter().enumerate() {
        if soft.vm_low[bus].is_some() {
            let (low, high) = (prep.buses.vm_min[bus], prep.buses.vm_max[bus]);
            push(ViolationKind::VoltageMin, bus, low, v, low - v);
            push(ViolationKind::VoltageMax, bus, high, v, v - high);
        }
    }
    out
}

pub(super) fn compile_ac_opf_model(
    instance: &AcOpfInstance,
) -> Result<CanonicalAcOpfModel, String> {
    compile_ac_opf_program(instance, &ProgramOptions::default(), |_, _, _, _| Ok(()))
}

/// [`compile_ac_opf_program`] for the default program.
fn compile_ac_opf_model_with(
    instance: &AcOpfInstance,
    augment: impl FnOnce(
        &AcOpfPreparation,
        &AcOpfColumns,
        &AcOpfRows,
        &mut NlProblemParts,
    ) -> Result<(), String>,
) -> Result<CanonicalAcOpfModel, String> {
    compile_ac_opf_program(instance, &ProgramOptions::default(), augment)
}

/// Compile `program` over `instance`; `augment` adds rows and columns
/// before the problem is built.
fn compile_ac_opf_program(
    instance: &AcOpfInstance,
    program: &ProgramOptions,
    augment: impl FnOnce(
        &AcOpfPreparation,
        &AcOpfColumns,
        &AcOpfRows,
        &mut NlProblemParts,
    ) -> Result<(), String>,
) -> Result<CanonicalAcOpfModel, String> {
    compile_ac_model(
        instance,
        program,
        |p, c, r, parts, _| augment(p, c, r, parts),
        None,
        None,
        None,
    )
}

fn compile_ac_model(
    instance: &AcOpfInstance,
    program: &ProgramOptions,
    augment: impl FnOnce(
        &AcOpfPreparation,
        &AcOpfColumns,
        &AcOpfRows,
        &mut NlProblemParts,
        &[BranchFlow],
    ) -> Result<(), String>,
    service: Option<(
        crate::load_service::LoadServicePolicy,
        &BTreeMap<usize, crate::load_service::Load>,
    )>,
    pf_setpoints: Option<&BTreeMap<usize, f64>>,
    soft: Option<SoftLimitPolicy>,
) -> Result<CanonicalAcOpfModel, String> {
    validate_supported(instance)?;
    let policy = AcOpfAssemblyPolicy::CANONICAL;
    let mut prep = build_ac_opf_preparation(instance, &policy.options())
        .map_err(|error| format!("{}: {error}", error.code().code))?;
    if pf_setpoints.is_some() {
        // The AC power flow clears terminal charging on near-ideal jumpers.
        prep.branches
            .clear_jumper_charging(super::ac::JUMPER_IMPEDANCE_SQUARED);
    }
    program.apply(&mut prep)?;
    let n = prep.n_buses;
    let k = prep.n_generators();
    let m = prep.n_branches();
    let va = (0..n).collect::<Vec<_>>();
    let vm = (n..2 * n).collect::<Vec<_>>();
    let pg = (2 * n..2 * n + k).collect::<Vec<_>>();
    let qg = (2 * n + k..2 * n + 2 * k).collect::<Vec<_>>();
    let mut next_column = 2 * n + 2 * k;
    let piecewise_epigraph = prep
        .generators
        .piecewise_linear
        .iter()
        .map(|cost| {
            (prep.objective == PreparedObjective::NetworkGeneratorCost && cost.is_some()).then(
                || {
                    let column = next_column;
                    next_column += 1;
                    column
                },
            )
        })
        .collect::<Vec<_>>();
    let columns = AcOpfColumns {
        va,
        vm,
        pg,
        qg,
        piecewise_epigraph,
    };

    let mut x_l = vec![-INF; next_column];
    let mut x_u = vec![INF; next_column];
    let mut x0 = vec![0.0; next_column];
    let mut var_names = vec![String::new(); next_column];
    let vm_start = if instance.initial_point().is_some() {
        prep.buses.initial_vm.clone()
    } else {
        prep.calc_vm_setpoints()
    };
    for bus in 0..n {
        var_names[columns.va[bus]] = format!("va[{}]", prep.bus_ids[bus].0);
        x0[columns.va[bus]] = finite_or(prep.buses.initial_va[bus], 0.0);

        let vm_column = columns.vm[bus];
        var_names[vm_column] = format!("vm[{}]", prep.bus_ids[bus].0);
        x_l[vm_column] = 0.0;
        if prep.buses.voltage_bound_active[bus] {
            x_l[vm_column] = prep.buses.vm_min[bus];
            x_u[vm_column] = prep.buses.vm_max[bus];
            validate_bounds(&var_names[vm_column], x_l[vm_column], x_u[vm_column])?;
        }
        x0[vm_column] = clamp_start(vm_start[bus], x_l[vm_column], x_u[vm_column]);
    }
    for generator in 0..k {
        let identity = &prep.generators.identities[generator];
        let p_column = columns.pg[generator];
        let q_column = columns.qg[generator];
        var_names[p_column] = format!("pg[{identity}]");
        var_names[q_column] = format!("qg[{identity}]");
        if prep.generators.capability_active[generator] {
            x_l[p_column] = prep.generators.pmin[generator];
            x_u[p_column] = prep.generators.pmax[generator];
            x_l[q_column] = prep.generators.qmin[generator];
            x_u[q_column] = prep.generators.qmax[generator];
            validate_bounds(&var_names[p_column], x_l[p_column], x_u[p_column])?;
            validate_bounds(&var_names[q_column], x_l[q_column], x_u[q_column])?;
        }
        x0[p_column] = clamp_start(prep.generators.pg[generator], x_l[p_column], x_u[p_column]);
        x0[q_column] = clamp_start(prep.generators.qg[generator], x_l[q_column], x_u[q_column]);
    }

    let mut objective_terms = Vec::new();
    let mut objective_constant = 0.0;
    let mut piecewise_costs = vec![None; k];
    if prep.objective == PreparedObjective::NetworkGeneratorCost {
        for generator in 0..k {
            if let Some(cost) = prep.generators.piecewise_linear[generator].clone() {
                let cost = PiecewiseCost::from_prepared(cost);
                let epigraph = columns.piecewise_epigraph[generator].expect("piecewise column");
                var_names[epigraph] =
                    format!("cost_epigraph[{}]", prep.generators.identities[generator]);
                x0[epigraph] = cost.evaluate(x0[columns.pg[generator]]);
                objective_terms.push(variable(epigraph));
                piecewise_costs[generator] = Some(cost);
            } else {
                let p = variable(columns.pg[generator]);
                objective_terms.push(sum(vec![
                    scaled(0.5 * prep.generators.q[generator], square(p.clone())),
                    scaled(prep.generators.c[generator], p),
                ]));
                objective_constant += prep.generators.c0[generator];
            }
        }
    }
    if program.goal == AcOpfGoal::Losses {
        // Generation less the fixed demand, in MW.
        let base = prep.base_mva;
        objective_terms
            .extend((0..k).map(|generator| scaled(base, variable(columns.pg[generator]))));
        objective_constant -= base * prep.buses.p_d.iter().sum::<f64>();
    }

    let vm_squared: Vec<_> = columns
        .vm
        .iter()
        .map(|&column| cse(square(variable(column))))
        .collect();
    let mut p_terms = (0..n)
        .map(|bus| {
            vec![
                constant(-prep.buses.p_d[bus]),
                scaled(-prep.buses.g_s[bus], vm_squared[bus].clone()),
            ]
        })
        .collect::<Vec<_>>();
    let mut q_terms = (0..n)
        .map(|bus| {
            vec![
                constant(-prep.buses.q_d[bus]),
                scaled(prep.buses.b_s[bus], vm_squared[bus].clone()),
            ]
        })
        .collect::<Vec<_>>();
    for generator in 0..k {
        let bus = prep.generators.bus_of_gen[generator];
        p_terms[bus].push(variable(columns.pg[generator]));
        q_terms[bus].push(variable(columns.qg[generator]));
    }
    let flows = (0..m)
        .map(|branch| branch_flow(&prep, &columns, &vm_squared, branch))
        .collect::<Vec<_>>();
    for (branch, flow) in flows.iter().enumerate() {
        let f = prep.branches.from_bus[branch];
        let t = prep.branches.to_bus[branch];
        p_terms[f].push(scaled(-1.0, flow.p_from.clone()));
        q_terms[f].push(scaled(-1.0, flow.q_from.clone()));
        p_terms[t].push(scaled(-1.0, flow.p_to.clone()));
        q_terms[t].push(scaled(-1.0, flow.q_to.clone()));
    }

    let mut rows_builder = RowsBuilder::default();
    let p_balance = (0..n)
        .map(|bus| {
            rows_builder.push(
                format!("p_balance[{}]", prep.bus_ids[bus].0),
                sum(std::mem::take(&mut p_terms[bus])),
                0.0,
                0.0,
            )
        })
        .collect::<Vec<_>>();
    let q_balance = (0..n)
        .map(|bus| {
            rows_builder.push(
                format!("q_balance[{}]", prep.bus_ids[bus].0),
                sum(std::mem::take(&mut q_terms[bus])),
                0.0,
                0.0,
            )
        })
        .collect::<Vec<_>>();
    let reference_angle = prep
        .reference_buses
        .iter()
        .map(|&bus| {
            rows_builder.push(
                format!("reference_angle[{}]", prep.bus_ids[bus].0),
                variable(columns.va[bus]),
                0.0,
                0.0,
            )
        })
        .collect::<Vec<_>>();
    for branch in 0..m {
        let identity = &prep.branches.identities[branch];
        // Reject malformed source limits before accepting repaired angles.
        if let powerio_matrix::AnalysisBranchSource::Branch { row } =
            prep.branches.analysis_sources[branch]
        {
            let source = &instance.network().branches()[row];
            if prep.branches.angle_bound_active[branch] {
                validate_bounds(
                    &format!("angle_difference[{identity}]"),
                    source.angmin,
                    source.angmax,
                )?;
            }
            // A stated infinity is the source's way to say no bound, and the
            // preparation above has already refused a negative or NaN rating.
            let stated_unlimited = crate::ratings::unlimited(source.rate_a);
            if instance.constraints().thermal_limits.selects(identity) && !stated_unlimited {
                validate_bounds(&format!("thermal_limit[{identity}]"), 0.0, source.rate_a)?;
            }
        }
        if prep.branches.angle_bound_active[branch] {
            validate_bounds(
                &format!("angle_difference[{identity}]"),
                prep.branches.angle_min[branch],
                prep.branches.angle_max[branch],
            )?;
        }
        if prep.branches.thermal_limit_active[branch] {
            validate_bounds(
                &format!("thermal_limit[{identity}]"),
                0.0,
                prep.branches.s_max[branch],
            )?;
            if !prep.branches.s_max[branch].powi(2).is_finite() {
                return Err(format!("thermal_limit[{identity}] overflows when squared"));
            }
        }
    }
    let angle_difference = (0..m)
        .map(|branch| {
            prep.branches.angle_bound_active[branch].then(|| {
                let f = prep.branches.from_bus[branch];
                let t = prep.branches.to_bus[branch];
                rows_builder.push(
                    format!("angle_difference[{}]", prep.branches.identities[branch]),
                    subtract(variable(columns.va[f]), variable(columns.va[t])),
                    prep.branches.angle_min[branch],
                    prep.branches.angle_max[branch],
                )
            })
        })
        .collect::<Vec<_>>();
    let mut thermal_from = vec![None; m];
    let mut thermal_to = vec![None; m];
    let mut zero_drops = std::collections::HashSet::new();
    for branch in 0..m {
        if !prep.branches.thermal_limit_active[branch] {
            continue;
        }
        if prep.branches.s_max[branch] == 0.0 && !soft.is_some_and(|p| p.thermal) {
            // The squared MVA margin has no gradient at zero.
            let br = &prep.branches;
            let name = &br.identities[branch];
            let flow = &flows[branch];
            if [
                br.g_fr[branch],
                br.b_fr[branch],
                br.g_to[branch],
                br.b_to[branch],
            ]
            .into_iter()
            .any(|v| v != 0.0)
            {
                // Terminal charging means the ends can carry different currents.
                for (end, p, q) in [
                    ("from", &flow.p_from, &flow.q_from),
                    ("to", &flow.p_to, &flow.q_to),
                ] {
                    rows_builder.push(format!("zero_p_{end}[{name}]"), p.clone(), 0.0, 0.0);
                    rows_builder.push(format!("zero_q_{end}[{name}]"), q.clone(), 0.0, 0.0);
                }
            } else {
                // Without charging, zero power at both ends is equivalent
                // to zero series current, even if both voltages can vanish.
                // Parallel lines can impose the same complex voltage drop.
                let (f, t) = (br.from_bus[branch], br.to_bus[branch]);
                let (tap, shift) = (br.tap[branch], br.shift[branch]);
                if !zero_drops.insert((f, t, tap.to_bits(), shift.to_bits())) {
                    continue;
                }
                let angle = cse(subtract(
                    subtract(variable(columns.va[f]), variable(columns.va[t])),
                    constant(shift),
                ));
                let v = scaled(1.0 / tap, variable(columns.vm[f]));
                let re = subtract(
                    multiply(v.clone(), unary(UnaryOp::Cos, angle.clone())),
                    variable(columns.vm[t]),
                );
                let im = multiply(v, unary(UnaryOp::Sin, angle));
                rows_builder.push(format!("zero_drop_re[{name}]"), re, 0.0, 0.0);
                rows_builder.push(format!("zero_drop_im[{name}]"), im, 0.0, 0.0);
            }
        } else {
            let limit_squared = prep.branches.s_max[branch].powi(2);
            thermal_from[branch] = Some(rows_builder.push(
                format!("thermal_from[{}]", prep.branches.identities[branch]),
                subtract(
                    constant(limit_squared),
                    add(
                        square(flows[branch].p_from.clone()),
                        square(flows[branch].q_from.clone()),
                    ),
                ),
                0.0,
                INF,
            ));
            thermal_to[branch] = Some(rows_builder.push(
                format!("thermal_to[{}]", prep.branches.identities[branch]),
                subtract(
                    constant(limit_squared),
                    add(
                        square(flows[branch].p_to.clone()),
                        square(flows[branch].q_to.clone()),
                    ),
                ),
                0.0,
                INF,
            ));
        }
    }
    let mut piecewise_segments = vec![Vec::new(); k];
    for generator in 0..k {
        if let Some(cost) = &piecewise_costs[generator] {
            let epigraph = columns.piecewise_epigraph[generator].expect("piecewise column");
            for segment in 0..cost.segment_count() {
                let row = rows_builder.push(
                    format!(
                        "piecewise_cost[{}][{segment}]",
                        prep.generators.identities[generator]
                    ),
                    subtract(
                        variable(epigraph),
                        add(
                            scaled(cost.slopes[segment], variable(columns.pg[generator])),
                            constant(cost.intercepts[segment]),
                        ),
                    ),
                    0.0,
                    INF,
                );
                piecewise_segments[generator].push(row);
            }
        }
    }
    let mut pv_regulators = Vec::new();
    if let Some(setpoints) = pf_setpoints.filter(|points| !points.is_empty()) {
        let mut generators = vec![Vec::new(); n];
        for (g, &bus) in prep.generators.bus_of_gen.iter().enumerate() {
            generators[bus].push(g);
        }
        for (bus, id) in prep.bus_ids.iter().enumerate() {
            let Some(&setpoint) = setpoints.get(&id.0) else {
                continue;
            };
            let units = &generators[bus];
            let qmin: f64 = units.iter().map(|&g| prep.generators.qmin[g]).sum();
            let qmax: f64 = units.iter().map(|&g| prep.generators.qmax[g]).sum();
            // With fixed aggregate Q, the generator bounds already impose PQ operation.
            if qmin == qmax {
                continue;
            }
            let q = cse(sum(units
                .iter()
                .map(|&g| variable(columns.qg[g]))
                .collect()));
            let voltage_error = subtract(variable(columns.vm[bus]), constant(setpoint));
            // clamp(V - Vset, Q - Qmax, Q - Qmin) = 0 holds the setpoint
            // in the interior and releases V below it at Qmax or above it at Qmin.
            let projected = Expr::MinList(vec![
                Expr::MaxList(vec![voltage_error, subtract(q.clone(), constant(qmax))]),
                subtract(q, constant(qmin)),
            ]);
            rows_builder.push(format!("pv_regulation[{}]", id.0), projected, 0.0, 0.0);
            pv_regulators.push(PvRegulator {
                bus,
                setpoint,
                qmin,
                qmax,
            });
        }
    }
    let rows = AcOpfRows {
        p_balance,
        q_balance,
        reference_angle,
        angle_difference,
        thermal_from,
        thermal_to,
        piecewise_segments,
    };

    let mut parts = NlProblemParts {
        minimize: true,
        objective: sum(objective_terms),
        obj_constant: objective_constant,
        constraints: rows_builder.expressions,
        x_l,
        x_u,
        x0,
        g_l: rows_builder.lower,
        g_u: rows_builder.upper,
        var_names,
        con_names: rows_builder.names,
    };
    augment(&prep, &columns, &rows, &mut parts, &flows)?;
    let service = service.map(|(policy, loads)| {
        if policy.minimum() {
            parts.objective = constant(0.0);
            parts.obj_constant = 0.0;
        }
        let mut extra = Vec::new();
        for (bus, id) in prep.bus_ids.iter().enumerate() {
            let Some(load) = loads.get(&id.0).filter(|l| l.p > 0.0) else {
                continue;
            };
            let column = parts.x_l.len();
            parts.var_names.push(format!("unserved_fraction[{}]", id.0));
            parts.x0.push(0.0);
            parts.x_l.push(0.0);
            parts.x_u.push(1.0);
            for (row, power) in [(rows.p_balance[bus], load.p), (rows.q_balance[bus], load.q)] {
                let original = std::mem::replace(&mut parts.constraints[row], constant(0.0));
                parts.constraints[row] = add(original, scaled(power, variable(column)));
            }
            parts.objective = add(
                std::mem::replace(&mut parts.objective, constant(0.0)),
                scaled(
                    policy.coefficient() * load.p * prep.base_mva,
                    variable(column),
                ),
            );
            extra.push(ServiceColumn {
                bus,
                column,
                load: *load,
            });
        }
        (policy, extra)
    });
    let problem = NlProblem::from_expressions(parts)?;
    let mut hasher = Sha256::new();
    hasher.update(FORMULATION_TAG);
    if let Some(setpoints) = pf_setpoints {
        hasher.update(b"acpf");
        hasher.update(serde_json::to_vec(setpoints).map_err(|e| e.to_string())?);
    }
    if let Some((policy, columns)) = &service {
        hasher.update(serde_json::to_vec(policy).map_err(|e| e.to_string())?);
        for col in columns {
            hasher.update(col.bus.to_le_bytes());
            hasher.update(col.load.p.to_le_bytes());
            hasher.update(col.load.q.to_le_bytes());
        }
    }
    hasher.update(
        serde_json::to_vec(&prep)
            .map_err(|error| format!("could not fingerprint AC OPF preparation: {error}"))?,
    );
    let mut fingerprint = hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<Vec<_>>()
        .join("");
    // The preparation records a dropped cost; the losses terms are this
    // compiler's own.
    if program.goal == AcOpfGoal::Losses {
        fingerprint.push_str("+losses");
    }

    Ok(CanonicalAcOpfModel {
        preparation: prep,
        policy,
        columns,
        rows,
        fingerprint,
        problem,
        service,
        pv_regulators,
        soft: None,
        goal: program.goal,
    })
}

fn piecewise_value(cost: &powerio_matrix::PiecewiseLinearCost, power: f64) -> f64 {
    PiecewiseCost::from_prepared(cost.clone()).evaluate(power)
}

fn positive_violation(value: f64, lower: f64, upper: f64) -> f64 {
    (lower - value).max(0.0).max((value - upper).max(0.0))
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
fn validate_primal(
    model: &CanonicalAcOpfModel,
    x: &[f64],
    solver_objective: f64,
    iterations: i32,
    solver_status: ApplicationReturnStatus,
    solver_constraint_violation: f64,
    solver_kkt_error: f64,
    recovery: AcOpfRecovery,
) -> Result<AcOpfSolved, String> {
    validate_primal_with(
        model,
        x,
        solver_objective,
        iterations,
        solver_status,
        solver_constraint_violation,
        solver_kkt_error,
        recovery,
        PRIMAL_TOLERANCE,
        None,
    )
}

/// [`validate_primal`] at `tolerance`. A point kept from a solve that
/// `stopped` is calculated the same way but not refused for its residuals:
/// they describe how far it is from a solution.
#[allow(clippy::too_many_arguments)]
fn validate_primal_with(
    model: &CanonicalAcOpfModel,
    x: &[f64],
    solver_objective: f64,
    iterations: i32,
    solver_status: ApplicationReturnStatus,
    solver_constraint_violation: f64,
    solver_kkt_error: f64,
    recovery: AcOpfRecovery,
    tolerance: f64,
    stopped: Option<StopReason>,
) -> Result<AcOpfSolved, String> {
    let prep = &model.preparation;
    if x.len() != model.problem.n || x.iter().any(|value| !value.is_finite()) {
        return Err("POUNCE returned a missing, non-finite, or wrong-length primal point".into());
    }
    let va = model
        .columns
        .va
        .iter()
        .map(|&column| x[column])
        .collect::<Vec<_>>();
    let vm = model
        .columns
        .vm
        .iter()
        .map(|&column| x[column])
        .collect::<Vec<_>>();
    let pg = model
        .columns
        .pg
        .iter()
        .map(|&column| x[column])
        .collect::<Vec<_>>();
    let qg = model
        .columns
        .qg
        .iter()
        .map(|&column| x[column])
        .collect::<Vec<_>>();

    // PowerIO's terminal flows over the same branch columns, for the thermal
    // limits and the published flows.
    let powerio_matrix::AcBranchFlows {
        pf: p_from,
        qf: q_from,
        pt: p_to,
        qt: q_to,
        ..
    } = prep.branches.calc_branch_flows(&vm, &va);

    // The nodal balance from PowerIO's injection `S = V conj(Y V)`: the full
    // bus admittance (branches and shunts) against generation less demand,
    // and the branch admittance alone for the power each bus sends into its
    // branches, which is the injection the solution publishes.
    let n = prep.n_buses;
    let injection = |admittance: &powerio_matrix::matrix::YbusParts| {
        powerio_matrix::calc_bus_power_injection(admittance, &vm, &va)
            .map_err(|error| error.to_string())
    };
    let (p_network, q_network) = injection(&prep.calc_admittance_matrix())?;
    let zero = vec![0.0; n];
    let (p_injection, q_injection) =
        injection(&prep.branches.calc_admittance_matrix(n, &zero, &zero))?;
    let bus_of_gen = &prep.generators.bus_of_gen;
    let p_generated = powerio_matrix::calc_bus_totals(n, bus_of_gen, &pg);
    let q_generated = powerio_matrix::calc_bus_totals(n, bus_of_gen, &qg);
    for control in &model.pv_regulators {
        let q = q_generated[control.bus];
        let v = vm[control.bus];
        let regulated_q = (q + control.setpoint - v).clamp(control.qmin, control.qmax);
        if (q - regulated_q).abs() > PRIMAL_TOLERANCE {
            return Err(format!(
                "AC power flow voltage control failed the independent check at bus {}",
                prep.bus_ids[control.bus].0
            ));
        }
    }
    let mut service_shed_pu = vec![0.0; n];
    let mut shed_q = vec![0.0; n];
    if let Some((_, columns)) = &model.service {
        for col in columns {
            service_shed_pu[col.bus] = x[col.column] * col.load.p;
            shed_q[col.bus] = x[col.column] * col.load.q;
        }
    }
    let p_balance: Vec<f64> = (0..n)
        .map(|bus| p_generated[bus] + service_shed_pu[bus] - prep.buses.p_d[bus] - p_network[bus])
        .collect();
    let q_balance: Vec<f64> = (0..n)
        .map(|bus| q_generated[bus] + shed_q[bus] - prep.buses.q_d[bus] - q_network[bus])
        .collect();

    let variable_bounds = x
        .iter()
        .zip(&model.problem.x_l)
        .zip(&model.problem.x_u)
        .map(|((&value, &lower), &upper)| positive_violation(value, lower, upper))
        .fold(0.0, f64::max);
    let reference_angles = prep
        .reference_buses
        .iter()
        .map(|&bus| va[bus].abs())
        .fold(0.0, f64::max);
    // A negative slack from bound relaxation cannot tighten a physical
    // limit. The raw solution is still checked against its variable bounds
    // above and independently costed below.
    let slack = |columns: Option<&Vec<Option<usize>>>, index: usize| {
        columns
            .and_then(|c| c[index])
            .map_or(0.0, |column| x[column].max(0.0))
    };
    let soft = model.soft.as_ref();
    let angle_limits = (0..prep.n_branches())
        .filter(|&branch| prep.branches.angle_bound_active[branch])
        .map(|branch| {
            let angle = va[prep.branches.from_bus[branch]] - va[prep.branches.to_bus[branch]];
            positive_violation(
                angle,
                prep.branches.angle_min[branch] - slack(soft.map(|s| &s.angle_low), branch),
                prep.branches.angle_max[branch] + slack(soft.map(|s| &s.angle_high), branch),
            )
        })
        .fold(0.0, f64::max);
    let soft_voltage = (0..n)
        .filter(|&bus| soft.is_some_and(|s| s.vm_low[bus].is_some()))
        .map(|bus| {
            positive_violation(
                vm[bus],
                prep.buses.vm_min[bus] - slack(soft.map(|s| &s.vm_low), bus),
                prep.buses.vm_max[bus] + slack(soft.map(|s| &s.vm_high), bus),
            )
        })
        .fold(0.0, f64::max);
    let variable_bounds = variable_bounds.max(soft_voltage);
    let thermal_limits = (0..prep.n_branches())
        .filter(|&branch| prep.branches.thermal_limit_active[branch])
        .map(|branch| {
            (p_from[branch]
                .hypot(q_from[branch])
                .max(p_to[branch].hypot(q_to[branch]))
                - prep.branches.s_max[branch]
                - slack(soft.map(|s| &s.thermal), branch))
            .max(0.0)
        })
        .fold(0.0, f64::max);

    let mut independent_objective = 0.0;
    let mut piecewise_epigraph: f64 = 0.0;
    if prep.objective == PreparedObjective::NetworkGeneratorCost {
        for generator in 0..prep.n_generators() {
            if let Some(cost) = &prep.generators.piecewise_linear[generator] {
                let value = piecewise_value(cost, pg[generator]);
                independent_objective += value;
                let epigraph = x[model.columns.piecewise_epigraph[generator]
                    .expect("piecewise objective has an epigraph column")];
                piecewise_epigraph = piecewise_epigraph.max((value - epigraph).max(0.0));
            } else {
                independent_objective += 0.5 * prep.generators.q[generator] * pg[generator].powi(2)
                    + prep.generators.c[generator] * pg[generator]
                    + prep.generators.c0[generator];
            }
        }
    }
    if model.goal == AcOpfGoal::Losses {
        independent_objective =
            prep.base_mva * (pg.iter().sum::<f64>() - prep.buses.p_d.iter().sum::<f64>());
    }
    let generation_cost = (prep.objective == PreparedObjective::NetworkGeneratorCost)
        .then_some(independent_objective);
    if let Some((policy, _)) = &model.service {
        if policy.minimum() {
            independent_objective = 0.0;
        }
        independent_objective +=
            policy.coefficient() * prep.base_mva * service_shed_pu.iter().sum::<f64>();
    }
    // The program's objective carries the price of soft-limit violations.
    let violation_cost = soft.map(|soft| soft.cost(x));
    // A stopped solve's objective comes from POUNCE's callback, in its
    // scaled form; the point's own objective is the independent one.
    let solver_objective = if stopped.is_some() {
        independent_objective + violation_cost.unwrap_or(0.0)
    } else {
        solver_objective
    };
    let all_derived_finite = va
        .iter()
        .chain(&vm)
        .chain(&pg)
        .chain(&qg)
        .chain(&p_injection)
        .chain(&q_injection)
        .chain(&p_from)
        .chain(&q_from)
        .chain(&p_to)
        .chain(&q_to)
        .all(|value| value.is_finite());
    if !all_derived_finite || !solver_objective.is_finite() || !independent_objective.is_finite() {
        return Err(
            "POUNCE AC OPF point produced a non-finite independently calculated output".into(),
        );
    }
    let objective_scale = independent_objective.abs().max(1.0);
    let mut residuals = AcOpfResidualCheck {
        active_balance: p_balance
            .iter()
            .map(|value| value.abs())
            .fold(0.0, f64::max),
        reactive_balance: q_balance
            .iter()
            .map(|value| value.abs())
            .fold(0.0, f64::max),
        variable_bounds,
        reference_angles,
        angle_limits,
        thermal_limits,
        piecewise_epigraph,
        objective: (solver_objective - independent_objective - violation_cost.unwrap_or(0.0)).abs()
            / objective_scale,
    };
    if stopped.is_none() && residuals.max_violation() > tolerance {
        return Err(format!(
            "POUNCE returned {solver_status:?}, but independent AC validation failed (max violation {:.3e}; residuals {residuals:?})",
            residuals.max_violation()
        ));
    }

    let mut violations: Vec<Violation> = soft.map_or_else(Vec::new, |soft| {
        soft_violations(model, soft, &vm, &va, [(&p_from, &q_from), (&p_to, &q_to)])
    });
    // The relaxed constraints determine whether the program solved. Report
    // physical residuals to callers, including stops with nonzero slack.
    for violation in &violations {
        // At the end of the search period the derivative is ambiguous.
        // Do not accept prices from a solution held there by our guard.
        if stopped.is_none()
            && matches!(
                violation.kind,
                ViolationKind::AngleMin | ViolationKind::AngleMax
            )
        {
            let i = violation.index;
            let cap = soft
                .and_then(|s| s.angle_low[i])
                .map_or(INF, |k| model.problem.x_u[k]);
            if cap < INF && violation.amount + PRIMAL_TOLERANCE >= cap {
                return Err(format!(
                    "POUNCE AC OPF stopped with an ambiguous angle difference on branch {} ({:.6} rad)",
                    prep.branches.identities[i], violation.value
                ));
            }
        }
        let residual = match violation.kind {
            ViolationKind::Thermal => &mut residuals.thermal_limits,
            ViolationKind::VoltageMin | ViolationKind::VoltageMax => &mut residuals.variable_bounds,
            ViolationKind::AngleMin | ViolationKind::AngleMax => &mut residuals.angle_limits,
        };
        *residual = residual.max(violation.amount);
    }
    if stopped.is_none() && !violations.is_empty() {
        let gain = angles::cheaper_turn(model, &va);
        if gain > PRIMAL_TOLERANCE {
            return Err(format!(
                "POUNCE AC OPF stopped with an avoidable angle penalty ({gain:.6} rad of excess)"
            ));
        }
    }
    violations.retain(|v| v.amount > PRIMAL_TOLERANCE);

    // The optimizer can relax a slack bound, and an
    // interrupted iterate can carry unused slack. Bill only the physical
    // amounts above the fixed reporting threshold, in the same units as
    // the program. The raw slack cost above checks the solver objective.
    let violation_cost = soft
        .map(|columns| columns.penalty * violations.iter().fold(0.0, |cost, v| cost + v.amount));
    if violation_cost.is_some_and(|cost| !cost.is_finite()) {
        return Err("soft limit cost is outside the representable range".into());
    }
    Ok(AcOpfSolved {
        preparation: prep.clone(),
        va,
        vm,
        pg,
        qg,
        p_injection,
        q_injection,
        p_from,
        q_from,
        p_to,
        q_to,
        objective: independent_objective,
        service_shed_pu,
        generation_cost,
        residuals,
        iterations,
        recovery,
        solver_status,
        stopped,
        violations,
        violation_cost,
        solver_constraint_violation,
        solver_kkt_error,
        fingerprint: model.fingerprint.clone(),
        dual: None,
        log: None,
    })
}

/// Run recovery on the same cancellable TNLP and retain the selected point.
/// Cancellation wins even if the upstream ladder retains a base failure after
/// a cancelled retry. Keeping this boundary shared lets small exact-expression
/// regressions exercise the production driver without requiring a large case.
fn optimize_with_recovery(
    application: &mut IpoptApplication,
    target: Rc<RefCell<dyn TNLP>>,
    cancel: &Option<Arc<AtomicBool>>,
    recovery: bool,
    report: &mut dyn FnMut(&str),
) -> Result<(SecondOpinionOutcome, usize), String> {
    application.defer_end_verdict();
    let status = application.optimize_tnlp(Rc::clone(&target));
    let statistics = application.statistics();
    let base_restoration_calls = usize::try_from(statistics.restoration_calls).unwrap_or(0);
    // Do not start rescue attempts after cancellation. The same decorated
    // TNLP is used in every retry, so its callbacks remain cancellable.
    let outcome = if !recovery
        || cancel
            .as_ref()
            .is_some_and(|flag| flag.load(Ordering::Relaxed))
    {
        // The ladder releases the deferred verdict; without it, release
        // it here.
        if application.release_end_verdict() {
            application.print_end_verdict(status);
        }
        SecondOpinionOutcome::unchanged(status, statistics)
    } else {
        run_second_opinion_ladder(application, target, status, statistics, report)
    };
    let statistics = &outcome.statistics;
    let total_iterations = outcome.total_iteration_count();
    // A cancelled retry can leave the base verdict in the ladder outcome, so
    // consult the flag independently of that verdict; but a solve that
    // converged before the flag was set keeps its answer.
    let converged = matches!(
        outcome.status,
        ApplicationReturnStatus::SolveSucceeded | ApplicationReturnStatus::SolvedToAcceptableLevel
    );
    if !converged
        && cancel
            .as_ref()
            .is_some_and(|flag| flag.load(Ordering::Relaxed))
    {
        return Err(format!(
            "AC OPF solve cancelled after {} total iterations (constraint violation {:.3e}, KKT error {:.3e})",
            total_iterations,
            statistics.final_unscaled_constr_viol,
            statistics.final_unscaled_kkt_error,
        ));
    }
    Ok((outcome, base_restoration_calls))
}

/// How one solve runs: the caller's control, the POUNCE options, the total
/// iteration budget, and the independent validation's tolerance.
pub(super) struct Run<'a> {
    control: SolveControl,
    options: std::borrow::Cow<'a, str>,
    budget: usize,
    tolerance: f64,
    /// Keep the compiled program and multipliers on the accepted point.
    keep_dual: bool,
    /// Return the last point of a stopped solve (marked `stopped`) instead
    /// of an error.
    keep_stopped: bool,
    /// Turns a point into a checkpoint event, for a control that asks for
    /// checkpoints.
    checkpoint: Option<CheckpointEvent>,
    /// Re-solve along other trajectories when the base solve fails.
    recovery: bool,
    /// The solver log the settings asked for.
    log: Option<SolverLog>,
}

/// Turns a point of a running solve, checked like a stopped one, into a
/// checkpoint event.
pub(crate) type CheckpointEvent = Box<dyn Fn(&AcOpfSolved) -> Option<SolveEvent> + Send>;

impl Run<'static> {
    /// The defaults, with `control`.
    pub(super) fn new(control: impl Into<SolveControl>) -> Self {
        Self {
            control: control.into(),
            options: std::borrow::Cow::Borrowed(POUNCE_OPTIONS),
            budget: TOTAL_ITERATION_BUDGET,
            tolerance: PRIMAL_TOLERANCE,
            keep_dual: false,
            keep_stopped: false,
            checkpoint: None,
            recovery: true,
            log: None,
        }
    }

    /// The defaults amended by a caller's `settings`; a time limit joins the
    /// control's deadline.
    pub(super) fn with_settings(
        control: SolveControl,
        settings: &SolverSettings,
    ) -> Result<Self, String> {
        settings.validate()?;
        let mut run = Self::new(
            match settings
                .time_limit_s
                .and_then(|limit| std::time::Duration::try_from_secs_f64(limit).ok())
            {
                Some(limit) => control.with_time_limit(limit),
                // Validated positive and finite; too large to represent is
                // no limit.
                None => control,
            },
        );
        let mut options = POUNCE_OPTIONS.to_owned();
        let mut set = |name: &str, value: String| {
            options = options
                .lines()
                .filter(|line| line.split_whitespace().next() != Some(name))
                .map(|line| format!("{line}\n"))
                .collect::<String>()
                + &format!("{name} {value}\n");
        };
        let accuracy = settings.accuracy.unwrap_or_default();
        run.tolerance = accuracy.mismatch_pu();
        if accuracy == Accuracy::Tight {
            // Two orders tighter than Standard throughout, so the solver
            // stops where the independent check will accept.
            set("tol", "1e-10".into());
            set("constr_viol_tol", "1e-10".into());
            set("compl_inf_tol", "1e-10".into());
            set("dual_inf_tol", "1e-8".into());
            set("acceptable_tol", "1e-9".into());
        }
        if let Some(limit) = settings.max_iterations {
            // The limit covers the base solve and every recovery attempt.
            // Each solve alone keeps the default per-solve limit (or less),
            // so recovery attempts still follow a base solve that runs out.
            run.budget = limit as usize;
            set("max_iter", limit.min(PER_SOLVE_MAX_ITER).to_string());
        }
        if let Some(tol) = settings.tolerance {
            set("tol", format!("{tol:e}"));
        }
        if let Some(tol) = settings.constraint_tolerance {
            set("constr_viol_tol", format!("{tol:e}"));
        }
        if let Some(tol) = settings.acceptable_tolerance {
            set("acceptable_tol", format!("{tol:e}"));
        }
        if let Some(threads) = settings.threads {
            // The restoration phase and every recovery attempt rebuild their
            // linear solvers from the options, so they keep the count too.
            set("feral_num_threads", threads.to_string());
        }
        run.recovery = settings.recovery.unwrap_or(true);
        if !run.recovery {
            // POUNCE can start a new solve inside optimize_tnlp before
            // Tellegen can inspect the base verdict or skip its ladder.
            set("mu_strategy_fallback", "no".into());
            set("dual_divergence_retry", "no".into());
            set("solve_quality_audit", "no".into());
        }
        if let Some(level) = settings.print_level.filter(|&level| level > 0) {
            run.log = Some(SolverLog::new(level));
        }
        // Raw options last, so a request sees what it set.
        for (name, value) in &settings.pounce_options {
            set(name, value.spelled());
        }
        // POUNCE checks each option's type and range when it reads them.
        IpoptApplication::new()
            .initialize_with_options_str(&options)
            .map_err(|error| format!("solver.pounce_options: {error}"))?;
        run.options = std::borrow::Cow::Owned(options);
        Ok(run)
    }
}

impl Run<'_> {
    fn keeping_dual(mut self) -> Self {
        self.keep_dual = true;
        self
    }

    fn keeping_stopped(mut self) -> Self {
        self.keep_stopped = true;
        self
    }
}

/// Compile and solve one canonical instance with exact POUNCE derivatives.
/// The optional atomic flag is polled before model construction and once per
/// POUNCE iteration. A local infeasibility report is returned as a diagnostic
/// error, never promoted to PowerIO's proof-strength `Termination::Infeasible`.
pub(crate) fn solve_ac_opf_cancellable(
    instance: &AcOpfInstance,
    cancel: Option<Arc<AtomicBool>>,
) -> Result<AcOpfSolved, String> {
    solve_ac_opf_with_options(instance, cancel, POUNCE_OPTIONS)
}

pub(crate) fn solve_ac_load_service(
    instance: &AcOpfInstance,
    policy: crate::load_service::LoadServicePolicy,
    loads: &BTreeMap<usize, crate::load_service::Load>,
    pf_setpoints: Option<&BTreeMap<usize, f64>>,
) -> Result<AcOpfSolved, String> {
    let model = compile_ac_model(
        instance,
        &ProgramOptions::default(),
        |_, _, _, _, _| Ok(()),
        Some((policy, loads)),
        pf_setpoints,
        None,
    )?;
    solve_compiled(model, None, POUNCE_OPTIONS, |_, _| Ok(()))
}

/// A stop before the first usable iterate is distinguishable from a
/// numerical failure. Legacy entry points keep returning their usual error.
#[derive(Debug)]
pub(crate) enum AcOpfFailure {
    NoPoint(StopReason, usize),
    InvalidStart(String),
    Failed(String),
}

impl From<String> for AcOpfFailure {
    fn from(message: String) -> Self {
        Self::Failed(message)
    }
}

impl From<AcOpfFailure> for String {
    fn from(failure: AcOpfFailure) -> Self {
        match failure {
            AcOpfFailure::NoPoint(reason, steps) => stopped_message(reason, steps),
            AcOpfFailure::InvalidStart(message) | AcOpfFailure::Failed(message) => message,
        }
    }
}

/// As [`solve_ac_opf_cancellable`], under a caller's `control` and
/// `settings`. A solve stopped by the control, its deadline, or its
/// iteration limit returns its last point, marked `stopped` and with its
/// residuals, instead of an error.
#[allow(clippy::too_many_arguments)]
pub(crate) fn solve_ac_opf_controlled(
    instance: &AcOpfInstance,
    control: SolveControl,
    settings: &SolverSettings,
    program: &ProgramOptions,
    start: &StartPoint,
    soft: Option<SoftLimitPolicy>,
    checkpoint: Option<CheckpointEvent>,
    keep_stopped: bool,
) -> Result<AcOpfSolved, AcOpfFailure> {
    if let Some(reason) = control.should_stop() {
        return Err(AcOpfFailure::NoPoint(reason, 0));
    }
    let mut run = Run::with_settings(control, settings)?.keeping_dual();
    if keep_stopped {
        // Tracking the point costs a gradient and a Jacobian evaluation per
        // iteration: only for a caller that receives stopped points.
        run = run.keeping_stopped();
    }
    run.checkpoint = checkpoint;
    let mut model = match soft {
        Some(policy) => compile_soft_ac_opf_model(instance, program, policy)?,
        None => compile_ac_opf_program(instance, program, |_, _, _, _| Ok(()))?,
    };
    if let StartPoint::Values(values) = start {
        if values.from_solution {
            let prep = &model.preparation;
            let ids: std::collections::HashSet<_> = prep.bus_ids.iter().map(|id| id.0).collect();
            for (name, entries) in [("vm", &values.vm), ("va", &values.va)] {
                if let Some(id) = entries.keys().filter(|id| !ids.contains(*id)).min() {
                    return Err(AcOpfFailure::InvalidStart(format!(
                        "opf_start contains an unknown {name} bus {id}"
                    )));
                }
            }
            let rows: std::collections::HashSet<_> = prep
                .generators
                .source_rows
                .iter()
                .flatten()
                .map(|i| i + 1)
                .collect();
            if let Some(id) = values.pg.keys().filter(|id| !rows.contains(*id)).min() {
                return Err(AcOpfFailure::InvalidStart(format!(
                    "opf_start contains an unknown generator {id}"
                )));
            }
        }
    }
    apply_start(&mut model, start);
    seed_soft_limits(&mut model, &run.control);
    solve_compiled_with(model, run, |_, _| Ok(()))
}

/// Whether `settings` would configure a solve: every value in range and
/// every raw option one POUNCE reads.
pub(crate) fn check_solver_settings(settings: &SolverSettings) -> Result<(), String> {
    Run::with_settings(SolveControl::new(), settings).map(|_| ())
}

fn solve_ac_opf_with_options(
    instance: &AcOpfInstance,
    cancel: Option<Arc<AtomicBool>>,
    options: &str,
) -> Result<AcOpfSolved, String> {
    if cancel
        .as_ref()
        .is_some_and(|flag| flag.load(Ordering::Relaxed))
    {
        return Err("AC OPF solve cancelled".into());
    }
    let model = compile_ac_opf_model(instance)?;
    let mut run = Run::new(cancel).keeping_dual();
    run.options = std::borrow::Cow::Owned(options.to_owned());
    solve_compiled_with(model, run, |_, _| Ok(())).map_err(String::from)
}

fn solve_compiled(
    model: CanonicalAcOpfModel,
    cancel: Option<Arc<AtomicBool>>,
    options: &str,
    qualify: impl FnMut(&mut CanonicalAcOpfModel, &[f64]) -> Result<(), String>,
) -> Result<AcOpfSolved, String> {
    let mut run = Run::new(cancel);
    run.options = std::borrow::Cow::Owned(options.to_owned());
    solve_compiled_with(model, run, qualify).map_err(String::from)
}

/// The message of a solve stopped before converging.
fn stopped_message(reason: StopReason, iterations: usize) -> String {
    match reason {
        StopReason::Requested => {
            format!("AC OPF solve cancelled after {iterations} total iterations")
        }
        _ => format!(
            "AC OPF solve {} after {iterations} total iterations",
            reason.describe()
        ),
    }
}

/// Solve a compiled model under `run`. With `run.keep_dual` the accepted
/// point carries the compiled program and the solver's multipliers.
fn solve_compiled_with(
    mut model: CanonicalAcOpfModel,
    run: Run<'_>,
    mut qualify: impl FnMut(&mut CanonicalAcOpfModel, &[f64]) -> Result<(), String>,
) -> Result<AcOpfSolved, AcOpfFailure> {
    let Run {
        mut control,
        options,
        budget,
        tolerance,
        keep_dual,
        keep_stopped,
        checkpoint,
        recovery,
        log,
    } = run;
    if let Some(reason) = control.should_stop() {
        return Err(AcOpfFailure::NoPoint(reason, 0));
    }
    if let (Some(convert), Some(_)) = (checkpoint, control.checkpoint_interval()) {
        let snapshot = model.clone();
        control.set_checkpointer(Box::new(move |x, iterations| {
            validate_primal_with(
                &snapshot,
                x,
                f64::NAN,
                i32::try_from(iterations).unwrap_or(i32::MAX),
                ApplicationReturnStatus::UserRequestedStop,
                f64::NAN,
                f64::NAN,
                AcOpfRecovery {
                    total_iterations: iterations,
                    ..AcOpfRecovery::default()
                },
                tolerance,
                Some(StopReason::Requested),
            )
            .ok()
            .and_then(|point| convert(&point))
        }));
    }
    let cancel = control.stop_flag();
    // Pass the remaining wall budget into POUNCE so that expensive inner
    // work can also honor it between progress callbacks.
    let options = match control.remaining() {
        Some(time) if time.is_zero() => {
            return Err(AcOpfFailure::NoPoint(StopReason::TimeLimit, 0))
        }
        Some(time) => std::borrow::Cow::Owned(format!(
            "{options}\nmax_wall_time {:e}\n",
            time.as_secs_f64()
        )),
        None => options,
    };
    let mut decorated =
        CancellableNlTnlp::new(model.tnlp()?, control).with_iteration_budget(budget);
    if keep_stopped {
        decorated = decorated.with_point_tracking();
    }
    if let Some(log) = &log {
        decorated = decorated.with_log(log.clone());
    }
    let tnlp = Rc::new(RefCell::new(decorated));
    let mut application = IpoptApplication::new();
    application
        .initialize_with_options_str(&options)
        .map_err(|error| format!("could not configure POUNCE AC OPF: {error}"))?;
    application
        .initialize()
        .map_err(|error| format!("could not initialize POUNCE AC OPF: {error}"))?;
    configure_restoration(&mut application);
    let stopped_early = |tnlp: &Rc<RefCell<CancellableNlTnlp>>| tnlp.borrow().stop_reason();
    let ladder = optimize_with_recovery(
        &mut application,
        Rc::clone(&tnlp) as Rc<RefCell<dyn TNLP>>,
        &cancel,
        recovery,
        &mut |line| {
            if let Some(log) = &log {
                log.line(line);
            }
        },
    );
    // The verdict line closes the log, whatever the outcome.
    let with_log = |mut point: AcOpfSolved, verdict: String| {
        if let Some(log) = &log {
            log.line(&verdict);
            point.log = log.text();
        }
        point
    };
    let (outcome, base_restoration_calls) = match ladder {
        Ok(found) => found,
        Err(_) if keep_stopped => {
            // Stopped through the flag (or the deadline or budget first):
            // keep the point the solve reached, with the reason recorded.
            let reason = tnlp.borrow().stop_reason().unwrap_or(StopReason::Requested);
            return stopped_point(&model, &tnlp, reason, tolerance)
                .map(|point| {
                    with_log(
                        point,
                        stopped_message(reason, tnlp.borrow().total_iterations()),
                    )
                })
                .ok_or_else(|| AcOpfFailure::NoPoint(reason, tnlp.borrow().total_iterations()));
        }
        Err(message) => return Err(message.into()),
    };
    let status = outcome.status;
    let statistics = &outcome.statistics;
    // Report what we charged against the shared iteration budget. POUNCE
    // can reuse an iteration number on return from restoration.
    let total_iterations = tnlp.borrow().total_iterations();
    let converged = matches!(
        status,
        ApplicationReturnStatus::SolveSucceeded | ApplicationReturnStatus::SolvedToAcceptableLevel
    );
    // A stop by the control or the budget ends the run, whatever verdict the
    // ladder kept from an earlier attempt.
    let stop = stopped_early(&tnlp).or_else(|| {
        (status == ApplicationReturnStatus::MaximumWallTimeExceeded)
            .then_some(StopReason::TimeLimit)
    });
    if let (false, Some(reason)) = (converged, stop) {
        if keep_stopped {
            if let Some(point) = stopped_point(&model, &tnlp, reason, tolerance) {
                let verdict = stopped_message(reason, total_iterations);
                return Ok(with_log(point, verdict));
            }
            return Err(AcOpfFailure::NoPoint(reason, total_iterations));
        }
        if reason != StopReason::IterationLimit {
            return Err(format!(
                "{} (constraint violation {:.3e}, KKT error {:.3e})",
                stopped_message(reason, total_iterations),
                statistics.final_unscaled_constr_viol,
                statistics.final_unscaled_kkt_error,
            )
            .into());
        }
    }
    if !converged {
        let qualification = if tnlp.borrow().budget_exhausted() {
            format!(
                "; the budget of {budget} iterations across the base solve and its recovery attempts ran out"
            )
        } else if status == ApplicationReturnStatus::InfeasibleProblemDetected {
            "; this local NLP report is not a proof that the canonical problem is infeasible"
                .to_owned()
        } else {
            String::new()
        };
        return Err(format!(
            "POUNCE AC OPF stopped with {status:?} after {} total iterations (base {:?}, recovery attempts {:?}, constraint violation {:.3e}, KKT error {:.3e}){qualification}",
            total_iterations,
            outcome.base_status,
            outcome.tried,
            statistics.final_unscaled_constr_viol,
            statistics.final_unscaled_kkt_error,
        ).into());
    }
    let solved = tnlp.borrow();
    let x = solved
        .inner
        .final_x()
        .ok_or_else(|| "POUNCE reported AC OPF convergence without a primal point".to_string())?;
    let recovery = AcOpfRecovery {
        base_restoration_calls,
        base_status: outcome.base_status.upstream_name().to_owned(),
        total_iterations,
        restoration_calls: usize::try_from(statistics.restoration_calls).unwrap_or(0),
        attempts: outcome
            .tried
            .iter()
            .map(|label| (*label).to_owned())
            .collect(),
        promoted_by: outcome.promoted_by.map(str::to_owned),
    };
    qualify(&mut model, x)?;
    let mut accepted = validate_primal_with(
        &model,
        x,
        solved.inner.final_obj(),
        statistics.iteration_count,
        status,
        statistics.final_unscaled_constr_viol,
        statistics.final_unscaled_kkt_error,
        recovery,
        tolerance,
        None,
    )?;
    // A feasible iterate can meet relaxed stopping criteria far from
    // stationarity. Price and sensitivity calculations both use this dual.
    // Compare the unscaled KKT norm against the standard dual tolerance.
    let kkt = statistics.final_unscaled_kkt_error;
    let multipliers = solved
        .inner
        .final_lambda()
        .zip(solved.inner.final_bound_multipliers())
        .filter(|(lambda, (z_lower, z_upper))| {
            keep_dual
                && (0.0..=1e-6).contains(&kkt)
                && lambda.len() == model.problem.m
                && z_lower.len() == x.len()
                && z_upper.len() == x.len()
                && lambda
                    .iter()
                    .chain(*z_lower)
                    .chain(*z_upper)
                    .all(|value| value.is_finite())
        })
        .map(|(lambda, (z_lower, z_upper))| (lambda.to_vec(), z_lower.to_vec(), z_upper.to_vec()));
    let x = x.to_vec();
    drop(solved);
    if let Some(log) = &log {
        log.line(&format!(
            "{} after {total_iterations} total iterations (constraint violation {:.3e}, KKT error {:.3e}, largest independent residual {:.3e} per unit)",
            status.upstream_name(),
            statistics.final_unscaled_constr_viol,
            statistics.final_unscaled_kkt_error,
            accepted.residuals.max_violation(),
        ));
        accepted.log = log.text();
    }
    accepted.dual = multipliers.map(|(lambda, z_lower, z_upper)| AcOpfDualPoint {
        problem: model.problem,
        columns: model.columns,
        rows: model.rows,
        x,
        lambda,
        z_lower,
        z_upper,
    });

    Ok(accepted)
}

/// The last point a stopped solve reached, calculated and checked like an
/// accepted one but kept whatever its residuals, with no multipliers.
/// `None` when the solver left no usable point.
fn stopped_point(
    model: &CanonicalAcOpfModel,
    tnlp: &Rc<RefCell<CancellableNlTnlp>>,
    reason: StopReason,
    tolerance: f64,
) -> Option<AcOpfSolved> {
    let solved = tnlp.borrow();
    // POUNCE reports no final point for a solve stopped from its callback;
    // the tracked iterate is where it was.
    let x = solved.last_point()?;
    let iterations = solved.total_iterations();
    validate_primal_with(
        model,
        x,
        f64::NAN,
        i32::try_from(iterations).unwrap_or(i32::MAX),
        ApplicationReturnStatus::UserRequestedStop,
        f64::NAN,
        f64::NAN,
        AcOpfRecovery {
            total_iterations: iterations,
            ..AcOpfRecovery::default()
        },
        tolerance,
        Some(reason),
    )
    .ok()
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use pounce_rs::{IpoptCq, IpoptData, IterStats, SparsityRequest, TNLP};
    use powerio::{BranchCharging, BusId, LoadVoltageModel, Storage};
    use powerio_prob::{ActiveConstraints, ConstraintSelection, Objective};

    use super::*;
    use crate::model::{parse_matpower, CASE3};

    fn run_recovery_fixture(
        target: Rc<RefCell<dyn TNLP>>,
        cancel: &Option<Arc<AtomicBool>>,
        options: &str,
        report: &mut dyn FnMut(&str),
    ) -> Result<SecondOpinionOutcome, String> {
        let mut application = IpoptApplication::new();
        application.initialize_with_options_str(options).unwrap();
        application.initialize().unwrap();
        configure_restoration(&mut application);
        optimize_with_recovery(&mut application, target, cancel, true, report)
            .map(|(outcome, _)| outcome)
    }

    // At x=0 the equality Jacobian vanishes. A displaced recovery start must
    // find x=+/-1; this exercises a real failed base solve and accepted retry.
    fn recovery_fixture(
        cancel: Option<Arc<AtomicBool>>,
        feasible: bool,
    ) -> Rc<RefCell<CancellableNlTnlp>> {
        let problem = NlProblem::from_expressions(NlProblemParts {
            minimize: true,
            objective: Expr::Binary(
                BinOp::Pow,
                Box::new(Expr::Var(0)),
                Box::new(Expr::Const(2.0)),
            ),
            obj_constant: 0.0,
            constraints: vec![Expr::Binary(
                BinOp::Pow,
                Box::new(Expr::Var(0)),
                Box::new(Expr::Const(2.0)),
            )],
            x_l: vec![-2.0],
            x_u: vec![2.0],
            x0: vec![0.0],
            g_l: vec![if feasible { 1.0 } else { -1.0 }],
            g_u: vec![if feasible { 1.0 } else { -1.0 }],
            var_names: vec!["x".into()],
            con_names: vec!["square".into()],
        })
        .unwrap();
        Rc::new(RefCell::new(CancellableNlTnlp::new(
            NlTnlp::try_new(problem).unwrap(),
            cancel,
        )))
    }

    #[test]
    fn recovery_promotes_a_real_solve_and_counts_all_attempts() {
        let tnlp = recovery_fixture(None, true);
        let mut application = IpoptApplication::new();
        application
            .initialize_with_options_str(POUNCE_OPTIONS)
            .unwrap();
        application.initialize().unwrap();
        configure_restoration(&mut application);
        let (outcome, base_calls) = optimize_with_recovery(
            &mut application,
            Rc::clone(&tnlp) as Rc<RefCell<dyn TNLP>>,
            &None,
            true,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(
            outcome.statistics.restoration_calls, 0,
            "promoted solve should not hide the base restoration entry"
        );
        assert!(
            base_calls > 0,
            "fixture must exercise base restoration before promotion"
        );
        assert_eq!(
            outcome.status,
            ApplicationReturnStatus::SolveSucceeded,
            "{outcome:?}"
        );
        assert!(
            outcome.ran() && outcome.promoted_by.is_some(),
            "{outcome:?}"
        );
        assert_ne!(outcome.base_status, outcome.status);
        assert!(outcome.total_iteration_count() > outcome.statistics.iteration_count as usize);
        assert_eq!(outcome.tried.len(), outcome.rung_iteration_counts.len());
        let solved = tnlp.borrow();
        let x = solved.inner.final_x().unwrap()[0];
        assert!((x * x - 1.0).abs() < 1e-6, "accepted x={x}");
        assert!((solved.inner.final_obj() - 1.0).abs() < 1e-6);
        assert!((outcome.statistics.final_objective - solved.inner.final_obj()).abs() < 1e-10);
        assert!(outcome.statistics.final_unscaled_constr_viol < 1e-6);
    }

    #[test]
    fn failed_recovery_preserves_the_base_verdict_and_point() {
        let tnlp = recovery_fixture(None, false);
        let outcome = run_recovery_fixture(
            Rc::clone(&tnlp) as Rc<RefCell<dyn TNLP>>,
            &None,
            POUNCE_OPTIONS,
            &mut |_| {},
        )
        .unwrap();
        assert!(outcome.ran(), "{outcome:?}");
        assert!(outcome.promoted_by.is_none());
        assert_eq!(outcome.status, outcome.base_status);
        assert!(!matches!(
            outcome.status,
            ApplicationReturnStatus::SolveSucceeded
                | ApplicationReturnStatus::SolvedToAcceptableLevel
        ));
        // The rejected displaced starts must not replace the original point.
        assert!(tnlp.borrow().inner.final_x().unwrap()[0].abs() < 1e-8);
    }

    #[test]
    fn one_iteration_budget_covers_the_base_solve_and_every_recovery_attempt() {
        let run = |budget: Option<usize>| {
            let tnlp = recovery_fixture(None, false);
            if let Some(budget) = budget {
                let inner = NlTnlp::try_new(tnlp.borrow().inner.problem().clone()).unwrap();
                *tnlp.borrow_mut() =
                    CancellableNlTnlp::new(inner, None).with_iteration_budget(budget);
            }
            let outcome = run_recovery_fixture(
                Rc::clone(&tnlp) as Rc<RefCell<dyn TNLP>>,
                &None,
                POUNCE_OPTIONS,
                &mut |_| {},
            )
            .unwrap();
            (tnlp, outcome)
        };
        // Unlimited, the failing fixture runs its base solve and then every
        // recovery attempt to the end.
        let (unlimited, full) = run(None);
        assert!(!unlimited.borrow().budget_exhausted());
        assert!(full.tried.len() > 1, "{full:?}");
        assert!(full.rung_iteration_counts.iter().all(|&count| count > 0));

        // A budget that ends inside the first attempt stops that attempt and
        // refuses the later ones before they evaluate anything.
        let budget = full.base_iteration_count + 1;
        let (limited, outcome) = run(Some(budget));
        assert!(limited.borrow().budget_exhausted());
        assert!(limited.borrow_mut().get_nlp_info().is_none());
        assert!(outcome.promoted_by.is_none());
        assert_eq!(outcome.status, outcome.base_status);
        assert!(
            outcome.total_iteration_count() <= budget + 1
                && outcome.total_iteration_count() < full.total_iteration_count(),
            "limited {outcome:?} against unlimited {full:?}"
        );
    }

    #[test]
    fn cancellation_before_retry_initialization_cannot_return_a_base_verdict() {
        let cancel = Arc::new(AtomicBool::new(false));
        let tnlp = recovery_fixture(Some(Arc::clone(&cancel)), true);
        let error = run_recovery_fixture(
            Rc::clone(&tnlp) as Rc<RefCell<dyn TNLP>>,
            &Some(Arc::clone(&cancel)),
            POUNCE_OPTIONS,
            &mut |_| {
                cancel.store(true, Ordering::Relaxed);
            },
        )
        .unwrap_err();
        assert!(error.contains("cancelled"), "{error}");
        assert!(tnlp.borrow_mut().get_nlp_info().is_none());
    }

    #[test]
    fn cancellation_from_inside_a_retry_stops_the_recovery_driver() {
        use std::sync::atomic::AtomicUsize;
        let cancel = Arc::new(AtomicBool::new(false));
        let retry_started = Arc::new(AtomicBool::new(false));
        let callbacks = Arc::new(AtomicUsize::new(0));
        let tnlp = recovery_fixture(Some(Arc::clone(&cancel)), true);
        let armed = Arc::clone(&retry_started);
        let seen = Arc::clone(&callbacks);
        let flag = Arc::clone(&cancel);
        tnlp.borrow_mut().on_intermediate = Some(Box::new(move |_| {
            if armed.load(Ordering::Relaxed) {
                seen.fetch_add(1, Ordering::Relaxed);
                flag.store(true, Ordering::Relaxed);
            }
        }));
        let error = run_recovery_fixture(
            Rc::clone(&tnlp) as Rc<RefCell<dyn TNLP>>,
            &Some(Arc::clone(&cancel)),
            POUNCE_OPTIONS,
            &mut |_| {
                retry_started.store(true, Ordering::Relaxed);
            },
        )
        .unwrap_err();
        assert!(error.contains("cancelled"), "{error}");
        assert_eq!(
            callbacks.load(Ordering::Relaxed),
            1,
            "one retry entered its iteration callback; later retries must not initialize"
        );
        assert!(tnlp.borrow_mut().get_nlp_info().is_none());
        assert!(
            tnlp.borrow().inner.final_x().unwrap()[0].abs() < 1e-8,
            "cancelled retry must not replace the base point"
        );
    }

    fn case3_model() -> CanonicalAcOpfModel {
        let network = parse_matpower(CASE3).expect("parse case3");
        let instance = AcOpfInstance::from_network(network).expect("case3 AC OPF instance");
        compile_ac_opf_model(&instance).expect("compile case3 AC OPF")
    }

    fn solved_primal(model: &CanonicalAcOpfModel, solved: &AcOpfSolved) -> Vec<f64> {
        let mut x = model.problem().x0.clone();
        for (columns, values) in [
            (&model.columns.va, &solved.va),
            (&model.columns.vm, &solved.vm),
            (&model.columns.pg, &solved.pg),
            (&model.columns.qg, &solved.qg),
        ] {
            for (&column, &value) in columns.iter().zip(values) {
                x[column] = value;
            }
        }
        for (generator, column) in model.columns.piecewise_epigraph.iter().enumerate() {
            if let Some(column) = column {
                let cost = model.preparation.generators.piecewise_linear[generator]
                    .as_ref()
                    .expect("piecewise epigraph has a prepared cost");
                x[*column] = piecewise_value(cost, solved.pg[generator]);
            }
        }
        x
    }

    fn assert_primal_rejected(label: &str, model: &CanonicalAcOpfModel, x: &[f64], objective: f64) {
        let error = validate_primal(
            model,
            x,
            objective,
            1,
            ApplicationReturnStatus::SolveSucceeded,
            0.0,
            0.0,
            AcOpfRecovery::default(),
        )
        .expect_err(label);
        assert!(
            error.contains("independent AC validation failed"),
            "{label}: {error}"
        );
    }

    const CASE3_FULL_PI: &str = "\
function mpc = case3fullpi
mpc.version = '2';
mpc.baseMVA = 100;
mpc.bus = [
 1 3  0  0  1.5  3.0 1 1.02  2 230 1 1.1 0.9;
 2 1 70 25  0.0 -2.0 1 0.98 -3 230 1 1.1 0.9;
 3 2 15  5  0.5  0.0 1 1.01  1 230 1 1.1 0.9;
];
mpc.gen = [
 1 55  8 100 -80 1.02 100 1 150  5 0 0 0 0 0 0 0 0 0 0 0;
 1 20 -3  60 -40 1.01 100 1  80  0 0 0 0 0 0 0 0 0 0 0;
 3 25  4  70 -50 1.01 100 1  90  0 0 0 0 0 0 0 0 0 0 0;
 2 99 99 100 -90 1.00 100 0 120 10 0 0 0 0 0 0 0 0 0 0 0;
];
mpc.branch = [
 1 2 0.02 0.08 0.04  90 90 90 1.05  11 1 -35 30;
 2 3 0.01 0.06 0.03  75 75 75 0.97  -7 1 -25 40;
 3 1 0.03 0.09 0.02  65 65 65 0     0 1 -20 20;
 1 3 0.02 0.10 0.01 100 100 100 0   0 0 -30 30;
];
mpc.gencost = [
 2 0 0 3 0.10 2.0 10;
 2 0 0 3 0.12 1.5  5;
 2 0 0 3 0.08 2.5  2;
 2 0 0 3 0.50 9.0 99;
];
";

    const CASE4_TWO_ISLANDS: &str = "\
function mpc = case4twoislands
mpc.version = '2';
mpc.baseMVA = 100;
mpc.bus = [
 1 3  0  0 0 0 1 1 0 230 1 1.1 0.9;
 2 1 40 12 0 0 1 1 0 230 1 1.1 0.9;
 3 3  0  0 0 0 1 1 0 230 1 1.1 0.9;
 4 1 35 10 0 0 1 1 0 230 1 1.1 0.9;
];
mpc.gen = [
 1 40 12 100 -100 1 100 1 100 0 0 0 0 0 0 0 0 0 0 0 0;
 3 35 10 100 -100 1 100 1 100 0 0 0 0 0 0 0 0 0 0 0 0;
];
mpc.branch = [
 1 2 0.02 0.10 0.02 100 100 100 0 0 1 -30 30;
 3 4 0.03 0.12 0.03 100 100 100 0 0 1 -30 30;
];
mpc.gencost = [
 2 0 0 3 0.02 2.0 3;
 2 0 0 3 0.03 1.5 4;
];
";

    fn full_pi_model() -> CanonicalAcOpfModel {
        let network = parse_matpower(CASE3_FULL_PI).expect("parse full pi case");
        let instance = AcOpfInstance::from_network(network).expect("full pi AC OPF instance");
        compile_ac_opf_model(&instance).expect("compile full pi AC OPF")
    }

    fn evaluate_constraints(model: &CanonicalAcOpfModel, x: &[f64]) -> Vec<f64> {
        let mut tnlp = model.tnlp().expect("build TNLP");
        let mut values = vec![0.0; model.problem().m];
        assert!(tnlp.eval_g(x, true, &mut values));
        values
    }

    fn jacobian_structure(tnlp: &mut NlTnlp) -> (Vec<i32>, Vec<i32>) {
        let nnz = usize::try_from(tnlp.get_nlp_info().expect("NLP dimensions").nnz_jac_g)
            .expect("nonnegative Jacobian nnz");
        let mut rows = vec![0; nnz];
        let mut columns = vec![0; nnz];
        assert!(tnlp.eval_jac_g(
            None,
            false,
            SparsityRequest::Structure {
                irow: &mut rows,
                jcol: &mut columns,
            },
        ));
        (rows, columns)
    }

    fn lagrangian_gradient(
        tnlp: &mut NlTnlp,
        x: &[f64],
        objective_factor: f64,
        lambda: &[f64],
        jac_rows: &[i32],
        jac_columns: &[i32],
    ) -> Vec<f64> {
        let mut gradient = vec![0.0; x.len()];
        assert!(tnlp.eval_grad_f(x, true, &mut gradient));
        for value in &mut gradient {
            *value *= objective_factor;
        }
        let mut jacobian = vec![0.0; jac_rows.len()];
        assert!(tnlp.eval_jac_g(
            Some(x),
            true,
            SparsityRequest::Values {
                values: &mut jacobian,
            },
        ));
        for ((&row, &column), &value) in jac_rows.iter().zip(jac_columns).zip(&jacobian) {
            gradient[usize::try_from(column).expect("Jacobian column")] +=
                lambda[usize::try_from(row).expect("Jacobian row")] * value;
        }
        gradient
    }

    #[derive(Clone, Copy, Debug)]
    pub(super) struct DirectionalDerivativeErrors {
        pub(super) jacobian_absolute: f64,
        pub(super) jacobian_scaled: f64,
        pub(super) hessian_absolute: f64,
        pub(super) hessian_scaled: f64,
    }

    pub(super) fn directional_derivative_errors(
        model: &CanonicalAcOpfModel,
        tnlp: &mut NlTnlp,
    ) -> DirectionalDerivativeErrors {
        let n = model.problem().n;
        let m = model.problem().m;
        let x = &model.problem().x0;
        let direction = (0..n)
            .map(|column| ((column * 37 % 101) as f64 - 50.0) / 50.0)
            .collect::<Vec<_>>();
        let step = 1.0e-6;
        let plus = x
            .iter()
            .zip(&direction)
            .map(|(&value, &delta)| value + step * delta)
            .collect::<Vec<_>>();
        let minus = x
            .iter()
            .zip(&direction)
            .map(|(&value, &delta)| value - step * delta)
            .collect::<Vec<_>>();

        let (jac_rows, jac_columns) = jacobian_structure(tnlp);
        let mut jacobian = vec![0.0; jac_rows.len()];
        assert!(tnlp.eval_jac_g(
            Some(x),
            true,
            SparsityRequest::Values {
                values: &mut jacobian,
            },
        ));
        let mut exact_constraint_direction = vec![0.0; m];
        for ((&row, &column), &value) in jac_rows.iter().zip(&jac_columns).zip(&jacobian) {
            exact_constraint_direction[usize::try_from(row).expect("Jacobian row")] +=
                value * direction[usize::try_from(column).expect("Jacobian column")];
        }
        let mut plus_constraints = vec![0.0; m];
        let mut minus_constraints = vec![0.0; m];
        assert!(tnlp.eval_g(&plus, true, &mut plus_constraints));
        assert!(tnlp.eval_g(&minus, true, &mut minus_constraints));
        let (jacobian_absolute, jacobian_scaled) = exact_constraint_direction
            .iter()
            .zip(plus_constraints.iter().zip(&minus_constraints))
            .map(|(&exact, (&plus, &minus))| {
                let finite = (plus - minus) / (2.0 * step);
                let absolute = (exact - finite).abs();
                (absolute, absolute / exact.abs().max(finite.abs()).max(1.0))
            })
            .fold((0.0_f64, 0.0_f64), |(max_absolute, max_scaled), error| {
                (max_absolute.max(error.0), max_scaled.max(error.1))
            });

        let info = tnlp.get_nlp_info().expect("NLP dimensions");
        let nnz_h = usize::try_from(info.nnz_h_lag).expect("nonnegative Hessian nnz");
        let mut h_rows = vec![0; nnz_h];
        let mut h_columns = vec![0; nnz_h];
        assert!(tnlp.eval_h(
            None,
            false,
            1.0,
            None,
            false,
            SparsityRequest::Structure {
                irow: &mut h_rows,
                jcol: &mut h_columns,
            },
        ));
        let lambda = (0..m)
            .map(|row| 0.001 + (row * 17 % 31) as f64 * 0.0001)
            .collect::<Vec<_>>();
        let objective_factor = 0.7;
        let mut hessian = vec![0.0; nnz_h];
        assert!(tnlp.eval_h(
            Some(x),
            true,
            objective_factor,
            Some(&lambda),
            true,
            SparsityRequest::Values {
                values: &mut hessian,
            },
        ));
        let mut exact_lagrangian_direction = vec![0.0; n];
        for ((&row, &column), &value) in h_rows.iter().zip(&h_columns).zip(&hessian) {
            let row = usize::try_from(row).expect("Hessian row");
            let column = usize::try_from(column).expect("Hessian column");
            exact_lagrangian_direction[row] += value * direction[column];
            if row != column {
                exact_lagrangian_direction[column] += value * direction[row];
            }
        }
        let plus_gradient = lagrangian_gradient(
            tnlp,
            &plus,
            objective_factor,
            &lambda,
            &jac_rows,
            &jac_columns,
        );
        let minus_gradient = lagrangian_gradient(
            tnlp,
            &minus,
            objective_factor,
            &lambda,
            &jac_rows,
            &jac_columns,
        );
        let (hessian_absolute, hessian_scaled) = exact_lagrangian_direction
            .iter()
            .zip(plus_gradient.iter().zip(&minus_gradient))
            .map(|(&exact, (&plus, &minus))| {
                let finite = (plus - minus) / (2.0 * step);
                let absolute = (exact - finite).abs();
                (absolute, absolute / exact.abs().max(finite.abs()).max(1.0))
            })
            .fold((0.0_f64, 0.0_f64), |(max_absolute, max_scaled), error| {
                (max_absolute.max(error.0), max_scaled.max(error.1))
            });
        DirectionalDerivativeErrors {
            jacobian_absolute,
            jacobian_scaled,
            hessian_absolute,
            hessian_scaled,
        }
    }

    #[test]
    fn canonical_policy_and_layout_are_stable() {
        let first = case3_model();
        let second = case3_model();
        assert_eq!(first.policy, AcOpfAssemblyPolicy::CANONICAL);
        assert_eq!(first.preparation.units, Units::PerUnit);
        assert!(!first.preparation.skip_zero_impedance);
        assert!(!first.preparation.synthesize_unrated_limits);
        assert!(first.preparation.correct_angle_difference_bounds);
        assert_eq!(first.fingerprint, second.fingerprint);
        assert_eq!(first.columns.va, vec![0, 1, 2]);
        assert_eq!(first.columns.vm, vec![3, 4, 5]);
        assert_eq!(first.columns.pg, vec![6, 7]);
        assert_eq!(first.columns.qg, vec![8, 9]);
        assert_eq!(first.rows.p_balance, vec![0, 1, 2]);
        assert_eq!(first.rows.q_balance, vec![3, 4, 5]);
        assert_eq!(first.rows.reference_angle, vec![6]);
        assert_eq!(first.problem().n, 10);
        assert_eq!(first.problem().m, 16);
        assert!(first
            .problem()
            .x0
            .iter()
            .zip(&first.problem().x_l)
            .zip(&first.problem().x_u)
            .all(|((&start, &lower), &upper)| start.is_finite()
                && start >= lower
                && start <= upper));
    }

    #[test]
    fn pounce_solution_passes_independent_full_pi_validation() {
        let network = parse_matpower(CASE3_FULL_PI).expect("parse full pi case");
        let instance = AcOpfInstance::from_network(network).expect("full pi AC OPF instance");
        let solved = solve_ac_opf_cancellable(&instance, None).expect("solve full pi AC OPF");
        assert!(matches!(
            solved.solver_status,
            ApplicationReturnStatus::SolveSucceeded
                | ApplicationReturnStatus::SolvedToAcceptableLevel
        ));
        assert!(solved.iterations > 0);
        assert!(solved.objective.is_finite());
        assert!(solved.residuals.max_violation() < PRIMAL_TOLERANCE);
        assert_eq!(solved.fingerprint.len(), 64);
    }

    #[test]
    fn restoration_recovers_a_canonical_ac_opf() {
        let instance = AcOpfInstance::from_network(parse_matpower(CASE3_FULL_PI).unwrap()).unwrap();
        // Explicitly enter the sub-IPM: an ordinary easy case would pass even
        // if the restoration factory were accidentally removed again.
        let options = format!("{POUNCE_OPTIONS}start_with_resto yes\n");
        let restored = solve_ac_opf_with_options(&instance, None, &options).unwrap();
        let baseline = solve_ac_opf_cancellable(&instance, None).unwrap();
        assert!(restored.recovery.restoration_calls > 0);
        assert!(restored.recovery.base_restoration_calls > 0);
        assert!(restored.residuals.max_violation() < PRIMAL_TOLERANCE);
        assert!((restored.objective - baseline.objective).abs() < 1e-4);
        assert!(restored.recovery.total_iterations >= restored.iterations as usize);
    }

    #[test]
    fn infeasible_recovery_never_emits_a_solution() {
        let mut network = parse_matpower(CASE3_FULL_PI).unwrap();
        // Demand cannot be served by any generator. A local solver verdict
        // remains an error after the retry ladder, never a portable proof.
        for generator in network.generators_mut() {
            generator.pmax = 0.0;
            generator.pmin = 0.0;
        }
        let instance = AcOpfInstance::from_network(network).unwrap();
        let error = solve_ac_opf_cancellable(&instance, None).unwrap_err();
        assert!(error.contains("recovery attempts"), "{error}");
        assert!(!error.contains("recovery attempts []"), "{error}");
        assert!(error.contains("not a proof"), "{error}");
    }

    #[test]
    fn solver_stopping_tolerances_cannot_relax_power_balance() {
        let run = Run::with_settings(
            SolveControl::new(),
            &SolverSettings {
                tolerance: Some(0.1),
                acceptable_tolerance: Some(0.1),
                constraint_tolerance: Some(0.1),
                ..Default::default()
            },
        )
        .unwrap();
        let instance = AcOpfInstance::from_network(parse_matpower(CASE3).unwrap()).unwrap();
        let model = compile_ac_opf_model(&instance).unwrap();
        let solved = solve_ac_opf_cancellable(&instance, None).unwrap();
        let mut x = solved_primal(&model, &solved);
        // A 1e-4 pu mismatch is much smaller than the solver's stopping
        // tolerance but too large for a validated operating point.
        x[model.columns.qg[0]] += 1e-4;
        let error = validate_primal_with(
            &model,
            &x,
            solved.objective,
            1,
            ApplicationReturnStatus::SolveSucceeded,
            0.0,
            0.0,
            AcOpfRecovery::default(),
            run.tolerance,
            None,
        )
        .unwrap_err();
        assert!(
            error.contains("independent AC validation failed"),
            "{error}"
        );
    }

    #[test]
    fn independent_validation_rejects_each_guarded_residual_family() {
        let network = parse_matpower(CASE3).expect("parse case3");
        let instance = AcOpfInstance::from_network(network).expect("case3 AC OPF instance");
        let model = compile_ac_opf_model(&instance).expect("compile case3");
        let solved = solve_ac_opf_cancellable(&instance, None).expect("solve case3");
        let x = solved_primal(&model, &solved);
        validate_primal(
            &model,
            &x,
            solved.objective,
            solved.iterations,
            solved.solver_status,
            solved.solver_constraint_violation,
            solved.solver_kkt_error,
            AcOpfRecovery::default(),
        )
        .expect("the reconstructed solver point is valid");

        let mut non_finite = x.clone();
        non_finite[model.columns.vm[0]] = f64::NAN;
        let error = validate_primal(
            &model,
            &non_finite,
            solved.objective,
            1,
            ApplicationReturnStatus::SolveSucceeded,
            0.0,
            0.0,
            AcOpfRecovery::default(),
        )
        .expect_err("non-finite primal must fail closed");
        assert!(error.contains("non-finite"), "{error}");

        assert_primal_rejected(
            "objective mismatch",
            &model,
            &x,
            solved.objective + solved.objective.abs().max(1.0) * 1.0e-4,
        );

        // A common angle rotation leaves every branch flow and nodal balance
        // unchanged, so this isolates the reference-angle guard.
        let mut bad_reference = x.clone();
        for &column in &model.columns.va {
            bad_reference[column] += 1.0e-4;
        }
        assert_primal_rejected("reference angle", &model, &bad_reference, solved.objective);

        // Tightening only the validator's copy of a bound preserves the exact
        // solved point and all electrical equations while exercising bounds.
        let mut bad_bound_model = model.clone();
        let vm = model.columns.vm[0];
        bad_bound_model.problem.x_l[vm] = x[vm] + 1.0e-4;
        assert_primal_rejected("variable bound", &bad_bound_model, &x, solved.objective);

        let mut bad_active_balance = x.clone();
        bad_active_balance[model.columns.pg[0]] += 1.0e-4;
        let objective = model
            .tnlp()
            .expect("TNLP")
            .eval_f(&bad_active_balance, true)
            .expect("objective");
        assert_primal_rejected("active balance", &model, &bad_active_balance, objective);

        let mut bad_reactive_balance = x.clone();
        bad_reactive_balance[model.columns.qg[0]] += 1.0e-4;
        assert_primal_rejected(
            "reactive balance",
            &model,
            &bad_reactive_balance,
            solved.objective,
        );

        let branch = 0;
        let f = model.preparation.branches.from_bus[branch];
        let t = model.preparation.branches.to_bus[branch];
        let angle = solved.va[f] - solved.va[t];
        let mut bad_angle_model = model.clone();
        bad_angle_model.preparation.branches.angle_bound_active[branch] = true;
        bad_angle_model.preparation.branches.angle_min[branch] = angle - 1.0;
        bad_angle_model.preparation.branches.angle_max[branch] = angle - 1.0e-4;
        assert_primal_rejected("angle limit", &bad_angle_model, &x, solved.objective);

        let flow = solved.p_from[branch]
            .hypot(solved.q_from[branch])
            .max(solved.p_to[branch].hypot(solved.q_to[branch]));
        let mut bad_thermal_model = model.clone();
        bad_thermal_model.preparation.branches.thermal_limit_active[branch] = true;
        bad_thermal_model.preparation.branches.s_max[branch] = flow - 1.0e-4;
        assert_primal_rejected("thermal limit", &bad_thermal_model, &x, solved.objective);
    }

    #[test]
    fn multiple_islands_each_keep_a_reference_angle() {
        let network = parse_matpower(CASE4_TWO_ISLANDS).expect("parse two-island case");
        let instance = AcOpfInstance::from_network(network).expect("two-island AC OPF instance");
        let model = compile_ac_opf_model(&instance).expect("compile two-island AC OPF");
        assert_eq!(model.preparation.reference_buses.iter().len(), 2);
        assert_eq!(model.rows.reference_angle.len(), 2);

        let solved = solve_ac_opf_cancellable(&instance, None).expect("solve two-island AC OPF");
        for &bus in model.preparation.reference_buses.iter() {
            assert!(solved.va[bus].abs() < 1.0e-8, "reference bus {bus}");
        }
        assert!(solved.residuals.max_violation() < PRIMAL_TOLERANCE);
    }

    #[test]
    fn asymmetric_terminal_charging_survives_an_end_to_end_solve() {
        let mut network = parse_matpower(CASE3).expect("parse case3");
        network.branches_mut()[0].charging = Some(BranchCharging::new(0.01, 0.02, 0.03, 0.04));
        let instance = AcOpfInstance::from_network(network).expect("charged AC OPF instance");
        let solved = solve_ac_opf_cancellable(&instance, None).expect("solve charged AC OPF");

        for (actual, expected) in [
            (solved.preparation.branches.g_fr[0], 0.01),
            (solved.preparation.branches.b_fr[0], 0.02),
            (solved.preparation.branches.g_to[0], 0.03),
            (solved.preparation.branches.b_to[0], 0.04),
        ] {
            assert!(
                (actual - expected).abs() < 1.0e-12,
                "{actual} != {expected}"
            );
        }
        assert!(solved.residuals.max_violation() < PRIMAL_TOLERANCE);
        assert!(
            (solved.p_from[0] + solved.p_to[0]).abs() > 1.0e-8
                || (solved.q_from[0] + solved.q_to[0]).abs() > 1.0e-8,
            "asymmetric pi-model losses and charging unexpectedly vanished"
        );
    }

    #[test]
    fn cancellation_decorator_stops_at_an_iteration_boundary() {
        let cancel = Arc::new(AtomicBool::new(false));
        let inner = case3_model().tnlp().expect("TNLP");
        let mut cancellable = CancellableNlTnlp::new(inner, Some(Arc::clone(&cancel)));
        let stats = IterStats {
            mode: pounce_rs::AlgorithmMode::RegularMode,
            iter: 0,
            obj_value: 0.0,
            inf_pr: 0.0,
            inf_du: 0.0,
            mu: 0.0,
            d_norm: 0.0,
            regularization_size: 0.0,
            alpha_du: 0.0,
            alpha_pr: 0.0,
            ls_trials: 0,
        };
        assert!(cancellable.intermediate_callback(
            stats,
            &IpoptData::default(),
            &IpoptCq::default()
        ));
        cancel.store(true, Ordering::Relaxed);
        for mode in [
            pounce_rs::AlgorithmMode::RegularMode,
            pounce_rs::AlgorithmMode::RestorationPhaseMode,
        ] {
            assert!(!cancellable.intermediate_callback(
                IterStats { mode, ..stats },
                &IpoptData::default(),
                &IpoptCq::default()
            ));
        }
    }

    #[test]
    fn cancelled_recovery_refuses_another_solver_initialization() {
        let cancel = Arc::new(AtomicBool::new(false));
        let target = Rc::new(RefCell::new(CancellableNlTnlp::new(
            case3_model().tnlp().expect("TNLP"),
            Some(Arc::clone(&cancel)),
        )));
        let mut application = IpoptApplication::new();
        application
            .initialize_with_options_str(POUNCE_OPTIONS)
            .unwrap();
        application.initialize().unwrap();
        configure_restoration(&mut application);
        assert!(target.borrow_mut().get_nlp_info().is_some());

        // A retry already in flight stops at its callback. Every subsequent
        // retry must stop before initialization, not evaluate the model until
        // another iteration-zero callback. Exercise POUNCE's actual entry.
        cancel.store(true, Ordering::Relaxed);
        let status = application.optimize_tnlp(target.clone() as Rc<RefCell<dyn TNLP>>);
        assert_eq!(status, ApplicationReturnStatus::InvalidProblemDefinition);
        assert!(target.borrow().inner.final_x().is_none());
    }

    #[test]
    fn full_pi_constraints_match_independent_equations() {
        let model = full_pi_model();
        let prep = &model.preparation;
        assert_eq!(prep.n_source_generators, 4);
        assert_eq!(prep.n_generators(), 3);
        assert_eq!(prep.n_source_branches, 4);
        assert_eq!(prep.n_branches(), 3);
        assert_eq!(prep.generators.source_rows, vec![Some(0), Some(1), Some(2)]);
        assert!(prep.branches.analysis_sources.len() == 3);
        assert!(prep
            .branches
            .tap
            .iter()
            .any(|tap| (*tap - 1.0).abs() > 1.0e-12));
        assert!(prep
            .branches
            .shift
            .iter()
            .any(|shift| shift.abs() > 1.0e-12));
        assert!(prep
            .branches
            .b_fr
            .iter()
            .any(|charging| charging.abs() > 0.0));
        assert!(prep.buses.g_s.iter().any(|shunt| shunt.abs() > 0.0));
        assert!(prep.buses.b_s.iter().any(|shunt| shunt.abs() > 0.0));

        let mut x = model.problem().x0.clone();
        x[model.columns.va[0]] = 0.08;
        x[model.columns.va[1]] = -0.06;
        x[model.columns.va[2]] = 0.03;
        x[model.columns.vm[0]] = 1.04;
        x[model.columns.vm[1]] = 0.96;
        x[model.columns.vm[2]] = 1.01;
        x[model.columns.pg[0]] = 0.60;
        x[model.columns.pg[1]] = 0.18;
        x[model.columns.pg[2]] = 0.24;
        x[model.columns.qg[0]] = 0.09;
        x[model.columns.qg[1]] = -0.02;
        x[model.columns.qg[2]] = 0.06;

        let values = evaluate_constraints(&model, &x);
        // The complex-current flows (PowerIO's `calc_branch_flows`) the polar
        // DAG rows must reproduce.
        let vm = model.columns.vm.iter().map(|&c| x[c]).collect::<Vec<_>>();
        let va = model.columns.va.iter().map(|&c| x[c]).collect::<Vec<_>>();
        let branch_flows = prep.branches.calc_branch_flows(&vm, &va);
        let flows = (0..prep.n_branches())
            .map(|e| {
                [
                    branch_flows.pf[e],
                    branch_flows.qf[e],
                    branch_flows.pt[e],
                    branch_flows.qt[e],
                ]
            })
            .collect::<Vec<_>>();
        let mut p = (0..prep.n_buses)
            .map(|bus| {
                -prep.buses.p_d[bus] - prep.buses.g_s[bus] * x[model.columns.vm[bus]].powi(2)
            })
            .collect::<Vec<_>>();
        let mut q = (0..prep.n_buses)
            .map(|bus| {
                -prep.buses.q_d[bus] + prep.buses.b_s[bus] * x[model.columns.vm[bus]].powi(2)
            })
            .collect::<Vec<_>>();
        for generator in 0..prep.n_generators() {
            let bus = prep.generators.bus_of_gen[generator];
            p[bus] += x[model.columns.pg[generator]];
            q[bus] += x[model.columns.qg[generator]];
        }
        for (branch, [pf, qf, pt, qt]) in flows.iter().copied().enumerate() {
            p[prep.branches.from_bus[branch]] -= pf;
            q[prep.branches.from_bus[branch]] -= qf;
            p[prep.branches.to_bus[branch]] -= pt;
            q[prep.branches.to_bus[branch]] -= qt;
        }
        for bus in 0..prep.n_buses {
            assert!((values[model.rows.p_balance[bus]] - p[bus]).abs() < 2.0e-12);
            assert!((values[model.rows.q_balance[bus]] - q[bus]).abs() < 2.0e-12);
        }
        for (position, &bus) in prep.reference_buses.iter().enumerate() {
            assert_eq!(
                values[model.rows.reference_angle[position]],
                x[model.columns.va[bus]]
            );
        }
        for (branch, &[pf, qf, pt, qt]) in flows.iter().enumerate() {
            let f = prep.branches.from_bus[branch];
            let t = prep.branches.to_bus[branch];
            if let Some(row) = model.rows.angle_difference[branch] {
                assert!(
                    (values[row] - (x[model.columns.va[f]] - x[model.columns.va[t]])).abs()
                        < 1.0e-14
                );
            }
            let limit_squared = prep.branches.s_max[branch].powi(2);
            if let Some(row) = model.rows.thermal_from[branch] {
                assert!((values[row] - (limit_squared - pf * pf - qf * qf)).abs() < 2.0e-12);
            }
            if let Some(row) = model.rows.thermal_to[branch] {
                assert!((values[row] - (limit_squared - pt * pt - qt * qt)).abs() < 2.0e-12);
            }
        }
    }

    #[test]
    fn full_pi_directional_derivatives_match_finite_differences() {
        let model = full_pi_model();
        let mut tnlp = model.tnlp().unwrap();
        let errors = directional_derivative_errors(&model, &mut tnlp);
        let (jacobian, hessian) = (errors.jacobian_scaled, errors.hessian_scaled);
        assert!(jacobian < 2e-5, "Jacobian error {jacobian}");
        assert!(hessian < 2e-4, "Hessian error {hessian}");
    }

    #[test]
    fn exact_sparse_derivatives_match_finite_differences() {
        let model = full_pi_model();
        let mut tnlp = model.tnlp().expect("build TNLP");
        let info = tnlp.get_nlp_info().expect("NLP dimensions");
        let n = usize::try_from(info.n).expect("nonnegative variable count");
        let m = usize::try_from(info.m).expect("nonnegative constraint count");
        assert_eq!((n, m), (model.problem().n, model.problem().m));

        let x = model.problem().x0.clone();
        let mut analytic = vec![0.0; n];
        assert!(tnlp.eval_grad_f(&x, true, &mut analytic));
        let step = 1.0e-6;
        for column in 0..n {
            let mut plus = x.clone();
            let mut minus = x.clone();
            plus[column] += step;
            minus[column] -= step;
            let finite = (tnlp.eval_f(&plus, true).expect("f+")
                - tnlp.eval_f(&minus, true).expect("f-"))
                / (2.0 * step);
            assert!(
                (analytic[column] - finite).abs() < 2.0e-5,
                "objective derivative {column}: analytic={} finite={finite}",
                analytic[column]
            );
        }

        let (jac_rows, jac_columns) = jacobian_structure(&mut tnlp);
        let mut jacobian = vec![0.0; jac_rows.len()];
        assert!(tnlp.eval_jac_g(
            Some(&x),
            true,
            SparsityRequest::Values {
                values: &mut jacobian,
            },
        ));
        for ((&row, &column), &analytic_value) in jac_rows.iter().zip(&jac_columns).zip(&jacobian) {
            let row = usize::try_from(row).expect("Jacobian row");
            let column = usize::try_from(column).expect("Jacobian column");
            let mut plus = x.clone();
            let mut minus = x.clone();
            plus[column] += step;
            minus[column] -= step;
            let mut plus_values = vec![0.0; m];
            let mut minus_values = vec![0.0; m];
            assert!(tnlp.eval_g(&plus, true, &mut plus_values));
            assert!(tnlp.eval_g(&minus, true, &mut minus_values));
            let finite = (plus_values[row] - minus_values[row]) / (2.0 * step);
            assert!(
                (analytic_value - finite).abs() < 2.0e-5,
                "Jacobian ({row}, {column}): analytic={analytic_value} finite={finite}"
            );
        }

        let nnz_h = usize::try_from(info.nnz_h_lag).expect("nonnegative Hessian nnz");
        let mut h_rows = vec![0; nnz_h];
        let mut h_columns = vec![0; nnz_h];
        assert!(tnlp.eval_h(
            None,
            false,
            1.0,
            None,
            false,
            SparsityRequest::Structure {
                irow: &mut h_rows,
                jcol: &mut h_columns,
            },
        ));
        let lambda = (0..m)
            .map(|row| 0.05 + row as f64 * 0.013)
            .collect::<Vec<_>>();
        let objective_factor = 0.7;
        let mut hessian = vec![0.0; nnz_h];
        assert!(tnlp.eval_h(
            Some(&x),
            true,
            objective_factor,
            Some(&lambda),
            true,
            SparsityRequest::Values {
                values: &mut hessian,
            },
        ));
        let hessian_step = 2.0e-5;
        for ((&row, &column), &analytic_value) in h_rows.iter().zip(&h_columns).zip(&hessian) {
            let row = usize::try_from(row).expect("Hessian row");
            let column = usize::try_from(column).expect("Hessian column");
            let mut plus = x.clone();
            let mut minus = x.clone();
            plus[column] += hessian_step;
            minus[column] -= hessian_step;
            let plus_gradient = lagrangian_gradient(
                &mut tnlp,
                &plus,
                objective_factor,
                &lambda,
                &jac_rows,
                &jac_columns,
            );
            let minus_gradient = lagrangian_gradient(
                &mut tnlp,
                &minus,
                objective_factor,
                &lambda,
                &jac_rows,
                &jac_columns,
            );
            let finite = (plus_gradient[row] - minus_gradient[row]) / (2.0 * hessian_step);
            let tolerance = 2.0e-4 * analytic_value.abs().max(1.0);
            assert!(
                (analytic_value - finite).abs() < tolerance,
                "Hessian ({row}, {column}): analytic={analytic_value} finite={finite} tolerance={tolerance}"
            );
        }
    }

    #[test]
    #[ignore = "set TELLEGEN_ACOPF_FIXTURES to a directory containing case14.m, case30.m, and case300.m"]
    fn external_model_build_ladder() {
        let directory = std::env::var_os("TELLEGEN_ACOPF_FIXTURES")
            .map(std::path::PathBuf::from)
            .expect("TELLEGEN_ACOPF_FIXTURES is required for the ignored build ladder");
        println!("case,buses,generators,branches,variables,constraints,nnz_jacobian,nnz_hessian,compile_ms,tape_ms,jacobian_direction_absolute_error,jacobian_direction_scaled_error,hessian_direction_absolute_error,hessian_direction_scaled_error");
        for (filename, expected_buses) in [("case14.m", 14), ("case30.m", 30), ("case300.m", 300)] {
            let text = std::fs::read_to_string(directory.join(filename))
                .unwrap_or_else(|error| panic!("read {filename}: {error}"));
            let network =
                parse_matpower(&text).unwrap_or_else(|error| panic!("parse {filename}: {error}"));
            let instance = AcOpfInstance::from_network(network)
                .unwrap_or_else(|error| panic!("build {filename} instance: {error}"));
            let compile_started = Instant::now();
            let model = compile_ac_opf_model(&instance)
                .unwrap_or_else(|error| panic!("compile {filename}: {error}"));
            let compile_ms = compile_started.elapsed().as_secs_f64() * 1_000.0;
            let tape_started = Instant::now();
            let mut tnlp = model
                .tnlp()
                .unwrap_or_else(|error| panic!("build {filename} derivative tape: {error}"));
            let tape_ms = tape_started.elapsed().as_secs_f64() * 1_000.0;
            let info = tnlp
                .get_nlp_info()
                .unwrap_or_else(|| panic!("read {filename} NLP dimensions"));
            assert_eq!(model.preparation.n_buses, expected_buses);
            let errors = directional_derivative_errors(&model, &mut tnlp);
            assert!(
                errors.jacobian_scaled < 2.0e-5,
                "{filename} Jacobian directional errors {errors:?}"
            );
            assert!(
                errors.hessian_scaled < 2.0e-4,
                "{filename} Hessian directional errors {errors:?}"
            );
            println!(
                "{filename},{},{},{},{},{},{},{},{compile_ms:.3},{tape_ms:.3},{:.3e},{:.3e},{:.3e},{:.3e}",
                model.preparation.n_buses,
                model.preparation.n_generators(),
                model.preparation.n_branches(),
                info.n,
                info.m,
                info.nnz_jac_g,
                info.nnz_h_lag,
                errors.jacobian_absolute,
                errors.jacobian_scaled,
                errors.hessian_absolute,
                errors.hessian_scaled,
            );
        }
    }

    #[test]
    fn piecewise_cost_uses_an_exact_epigraph() {
        let text = CASE3.replacen("2 0 0 3 0.11  5   0;", "1 0 0 3 0 0 100 500 250 2000;", 1);
        let network = parse_matpower(&text).expect("parse piecewise case");
        let instance = AcOpfInstance::from_network(network).expect("piecewise AC OPF instance");
        let model = compile_ac_opf_model(&instance).expect("compile piecewise AC OPF");
        let epigraph = model.columns.piecewise_epigraph[0].expect("piecewise epigraph");
        assert_eq!(model.rows.piecewise_segments[0].len(), 2);
        assert_eq!(model.problem().n, 11);
        let x = &model.problem().x0;
        let constraints = evaluate_constraints(&model, x);
        assert!(model.rows.piecewise_segments[0]
            .iter()
            .all(|&row| constraints[row] >= -1.0e-12));
        let mut tnlp = model.tnlp().expect("build TNLP");
        let objective = tnlp.eval_f(x, true).expect("objective");
        let p0 = x[model.columns.pg[0]];
        let p1 = x[model.columns.pg[1]];
        let curve = model.preparation.generators.piecewise_linear[0]
            .as_ref()
            .expect("prepared piecewise curve");
        let expected_piecewise = (0..curve.power.len() - 1)
            .map(|segment| {
                let slope = (curve.value[segment + 1] - curve.value[segment])
                    / (curve.power[segment + 1] - curve.power[segment]);
                slope * p0 + curve.value[segment] - slope * curve.power[segment]
            })
            .fold(f64::NEG_INFINITY, f64::max);
        let expected_quadratic = 0.5 * model.preparation.generators.q[1] * p1 * p1
            + model.preparation.generators.c[1] * p1
            + model.preparation.generators.c0[1];
        assert!((x[epigraph] - expected_piecewise).abs() < 1.0e-12);
        assert!((objective - expected_piecewise - expected_quadratic).abs() < 1.0e-9);

        let feasibility = AcOpfInstance::from_network(
            parse_matpower(&text).expect("parse feasibility piecewise case"),
        )
        .expect("feasibility AC OPF instance")
        .with_objective(Objective::none());
        let feasibility = compile_ac_opf_model(&feasibility).expect("compile feasibility AC OPF");
        assert_eq!(feasibility.problem().n, 10);
        assert!(feasibility
            .columns
            .piecewise_epigraph
            .iter()
            .all(Option::is_none));
        assert!(feasibility
            .rows
            .piecewise_segments
            .iter()
            .all(Vec::is_empty));
        let mut tnlp = feasibility.tnlp().expect("build feasibility TNLP");
        assert_eq!(tnlp.eval_f(&feasibility.problem().x0, true), Some(0.0));
    }

    #[test]
    fn piecewise_cost_solves_and_the_validator_checks_its_epigraph() {
        let text = CASE3.replacen("2 0 0 3 0.11  5   0;", "1 0 0 3 0 0 100 500 250 2000;", 1);
        let network = parse_matpower(&text).expect("parse piecewise case");
        let instance = AcOpfInstance::from_network(network).expect("piecewise AC OPF instance");
        let model = compile_ac_opf_model(&instance).expect("compile piecewise AC OPF");
        let solved = solve_ac_opf_cancellable(&instance, None).expect("solve piecewise AC OPF");
        assert!(solved.residuals.max_violation() < PRIMAL_TOLERANCE);

        let mut x = solved_primal(&model, &solved);
        let epigraph = model.columns.piecewise_epigraph[0].expect("piecewise epigraph");
        x[epigraph] -= 1.0e-4;
        assert_primal_rejected("piecewise epigraph", &model, &x, solved.objective);
    }

    #[test]
    fn the_thread_count_reaches_the_linear_solver() {
        let count = |threads: Option<u32>| {
            let settings = SolverSettings {
                threads,
                ..SolverSettings::default()
            };
            let run = Run::with_settings(SolveControl::new(), &settings).unwrap();
            let mut application = IpoptApplication::new();
            application
                .initialize_with_options_str(&run.options)
                .unwrap();
            pounce_rs::pounce_algorithm::application::feral_config_from_options(
                application.options(),
            )
            .num_threads
        };
        assert_eq!(count(Some(1)), Some(1));
        assert_eq!(count(Some(4)), Some(4));
        // Without a count the solver derives one from the machine.
        assert_eq!(count(None), None);
    }

    // POUNCE rescales variables and the objective on its own when generator
    // cost curvatures span many orders of magnitude. The dispatch and the
    // multipliers must come back in the model's units.
    #[test]
    fn automatic_curvature_scaling_keeps_the_dispatch_and_multipliers() {
        use pounce_rs::pounce_nlp::scaling_tnlp::hessian_diagonal_scaling;

        let text = CASE3.replacen("2 0 0 3 0.085 1.2 0;", "2 0 0 3 3e-12 1.2 0;", 1);
        assert_ne!(text, CASE3);
        let instance = AcOpfInstance::from_network(parse_matpower(&text).unwrap()).unwrap();
        let model = compile_ac_opf_model(&instance).unwrap();
        let tnlp: Rc<RefCell<dyn TNLP>> = Rc::new(RefCell::new(model.tnlp().unwrap()));
        // The solver's default span, and ten times the tolerance.
        assert!(
            hessian_diagonal_scaling(&tnlp, 1e8, 1e-7, 1.0, false).is_some(),
            "the case must trigger the scaling"
        );

        let scaled = solve_ac_opf_with_options(&instance, None, POUNCE_OPTIONS).unwrap();
        let plain = solve_ac_opf_with_options(
            &instance,
            None,
            &format!("{POUNCE_OPTIONS}hessian_diagonal_scaling no\n"),
        )
        .unwrap();
        let close = |name: &str, a: &[f64], b: &[f64], tolerance: f64| {
            assert_eq!(a.len(), b.len(), "{name}");
            for (i, (a, b)) in a.iter().zip(b).enumerate() {
                assert!(
                    (a - b).abs() <= tolerance * a.abs().max(b.abs()).max(1.0),
                    "{name}[{i}]: {a} against {b}"
                );
            }
        };
        close("objective", &[scaled.objective], &[plain.objective], 1e-8);
        close("pg", &scaled.pg, &plain.pg, 1e-6);
        close("vm", &scaled.vm, &plain.vm, 1e-6);
        let scaled = scaled.dual.expect("multipliers with scaling");
        let plain = plain.dual.expect("multipliers without scaling");
        close("lambda", &scaled.lambda, &plain.lambda, 1e-5);
        close("z_lower", &scaled.z_lower, &plain.z_lower, 1e-5);
        close("z_upper", &scaled.z_upper, &plain.z_upper, 1e-5);
    }

    #[test]
    fn objective_forms_are_exact_and_unsupported_curves_fail_closed() {
        let text = CASE3
            .replacen("2 0 0 3 0.11  5   0;", "2 0 0 2 5 10;", 1)
            .replacen("2 0 0 3 0.085 1.2 0;", "2 0 0 1 7;", 1);
        let network = parse_matpower(&text).expect("parse mixed objective case");
        let instance = AcOpfInstance::from_network(network).expect("mixed objective instance");
        let model = compile_ac_opf_model(&instance).expect("compile mixed objective");
        assert_eq!(model.preparation.generators.q, vec![0.0, 0.0]);
        assert_eq!(model.preparation.generators.c0, vec![10.0, 7.0]);
        let p0 = model.problem().x0[model.columns.pg[0]];
        let expected = model.preparation.generators.c[0] * p0 + 17.0;
        let objective = model
            .tnlp()
            .expect("TNLP")
            .eval_f(&model.problem().x0, true)
            .expect("objective");
        assert!((objective - expected).abs() < 1.0e-10);
        let solved = solve_ac_opf_cancellable(&instance, None).expect("solve mixed objective");
        assert!(solved.residuals.max_violation() < PRIMAL_TOLERANCE);

        let cubic = CASE3.replacen("2 0 0 3 0.11  5   0;", "2 0 0 4 1 0.11 5 0;", 1);
        let network = parse_matpower(&cubic).expect("parse cubic cost");
        let instance = AcOpfInstance::from_network(network).expect("cubic objective instance");
        let error = compile_ac_opf_model(&instance).expect_err("reject cubic cost");
        assert!(error.contains("unsupported cost model"), "{error}");

        let concave = CASE3.replacen("2 0 0 3 0.11  5   0;", "2 0 0 3 -0.11 5 0;", 1);
        let network = parse_matpower(&concave).expect("parse concave cost");
        let instance = AcOpfInstance::from_network(network).expect("concave objective instance");
        let error = compile_ac_opf_model(&instance).expect_err("reject concave cost");
        assert!(error.contains("concave cost"), "{error}");
    }

    #[test]
    fn negative_slack_roundoff_cannot_increase_the_measured_thermal_violation() {
        let mut net = parse_matpower(CASE3_FULL_PI).unwrap();
        for line in net.branches_mut() {
            line.rate_a = 0.1;
        }
        let instance = AcOpfInstance::from_network(net).unwrap();
        let model = compile_soft_ac_opf_model(
            &instance,
            &ProgramOptions::default(),
            SoftLimitPolicy {
                penalty: 100.,
                thermal: true,
                voltage: false,
                angle: false,
            },
        )
        .unwrap();
        let measured = |slack: f64| {
            let mut x = model.problem.x0.clone();
            x[model.columns.va[1]] = 0.015;
            for &column in model.soft.as_ref().unwrap().thermal.iter().flatten() {
                x[column] = slack;
            }
            validate_primal_with(
                &model,
                &x,
                f64::NAN,
                20,
                ApplicationReturnStatus::UserRequestedStop,
                f64::NAN,
                f64::NAN,
                AcOpfRecovery::default(),
                PRIMAL_TOLERANCE,
                Some(StopReason::IterationLimit),
            )
            .unwrap()
            .residuals
            .thermal_limits
        };
        assert!(measured(0.) > PRIMAL_TOLERANCE);
        assert_eq!(measured(-1e-8), measured(0.));
    }

    #[test]
    fn powerio_constraint_selections_control_bounds_and_rows() {
        let network = parse_matpower(CASE3_FULL_PI).expect("parse full pi case");
        let mut constraints = ActiveConstraints::default();
        constraints.generator_capability = ConstraintSelection::None;
        constraints.voltage_bounds = ConstraintSelection::None;
        constraints.thermal_limits = ConstraintSelection::None;
        constraints.angle_bounds = ConstraintSelection::None;
        let instance = AcOpfInstance::from_network(network)
            .expect("AC OPF instance")
            .with_constraints(constraints);
        let model = compile_ac_opf_model(&instance).expect("compile relaxed AC OPF");

        for &column in &model.columns.vm {
            assert_eq!(model.problem().x_l[column], 0.0);
            assert_eq!(model.problem().x_u[column], INF);
        }
        for &column in model.columns.pg.iter().chain(&model.columns.qg) {
            assert_eq!(model.problem().x_l[column], -INF);
            assert_eq!(model.problem().x_u[column], INF);
        }
        assert!(model.rows.angle_difference.iter().all(Option::is_none));
        assert!(model.rows.thermal_from.iter().all(Option::is_none));
        assert!(model.rows.thermal_to.iter().all(Option::is_none));
        assert_eq!(
            model.problem().m,
            2 * model.preparation.n_buses + model.preparation.reference_buses.iter().len()
        );
    }

    #[test]
    fn unsupported_features_name_the_source_element() {
        let mut network = parse_matpower(CASE3).expect("parse case3");
        network.loads_mut()[0].uid = Some("zip-load".into());
        network.loads_mut()[0].voltage_model = Some(LoadVoltageModel::Exponential {
            p: 90.0,
            q: 30.0,
            v_nom: Some(1.0),
            gamma_p: 1.0,
            gamma_q: 2.0,
        });
        let instance = AcOpfInstance::from_network(network).expect("ZIP AC OPF instance");
        let error = compile_ac_opf_model(&instance).expect_err("reject ZIP load");
        assert!(error.contains("zip-load") && error.contains("voltage-dependent"));

        let mut network = parse_matpower(CASE3).expect("parse case3");
        network.generators_mut()[0].uid = Some("remote-gen".into());
        network.generators_mut()[0].regulated_bus = Some(BusId(2));
        let instance = AcOpfInstance::from_network(network).expect("remote control instance");
        let error = compile_ac_opf_model(&instance).expect_err("reject remote control");
        assert!(error.contains("remote-gen") && error.contains("remote bus"));

        let mut network = parse_matpower(CASE3).expect("parse case3");
        let mut storage = Storage::new(BusId(2));
        storage.uid = Some("battery-2".into());
        network.storage_mut().push(storage);
        let instance = AcOpfInstance::from_network(network).expect("storage AC OPF instance");
        let error = compile_ac_opf_model(&instance).expect_err("reject storage");
        assert!(error.contains("battery-2") && error.contains("storage behavior"));
    }
    #[test]
    fn inactive_injections_preserve_instance_semantics_and_source_rows() {
        let mut network = parse_matpower(CASE3).unwrap();
        network.loads_mut()[0].in_service = false;
        let mut shunt = powerio::Shunt::new(BusId(2), 12.0, 8.0);
        shunt.g = 12.0;
        shunt.b = 8.0;
        shunt.in_service = false;
        network.shunts_mut().push(shunt);
        let point = powerio_prob::BalancedOperatingPointBuilder::for_point(network.clone())
            .generator_active_powers(vec![37.0, 40.0])
            .bus_voltage_magnitudes(vec![1.02, 0.98, 1.01])
            .build_point()
            .unwrap();
        let mut constraints = ActiveConstraints::default();
        constraints.voltage_bounds = ConstraintSelection::Only(vec!["2".into()]);
        constraints.generator_capability =
            ConstraintSelection::Only(vec![network.generators()[0].uid.clone().unwrap()]);
        constraints.thermal_limits =
            ConstraintSelection::Only(vec![network.branches()[1].uid.clone().unwrap()]);
        constraints.angle_bounds = ConstraintSelection::None;
        let instance = AcOpfInstance::from_network(network)
            .unwrap()
            .with_objective(Objective::none())
            .with_constraints(constraints)
            .with_initial_point(point);
        let original = crate::ir::serialize_module(&powerio::PioModule::new(
            powerio::PioValue::AcOpfInstance(instance.clone()),
        ))
        .unwrap();
        let model = compile_ac_opf_model(&instance).unwrap();
        let prep = &model.preparation;
        assert!(prep
            .buses
            .p_d
            .iter()
            .chain(&prep.buses.q_d)
            .chain(&prep.buses.g_s)
            .chain(&prep.buses.b_s)
            .all(|v| *v == 0.0));
        assert_eq!(prep.buses.voltage_bound_active, vec![false, true, false]);
        assert_eq!(prep.generators.capability_active, vec![true, false]);
        assert_eq!(
            model
                .rows
                .thermal_from
                .iter()
                .map(Option::is_some)
                .collect::<Vec<_>>(),
            vec![false, true, false]
        );
        assert!(model.rows.angle_difference.iter().all(Option::is_none));
        assert!((model.problem.x0[model.columns.pg[0]] - 0.37).abs() < 1e-12);
        for (bus, expected) in [1.02, 0.98, 1.01].into_iter().enumerate() {
            assert!((model.problem.x0[model.columns.vm[bus]] - expected).abs() < 1e-12);
        }
        assert_eq!(prep.objective, PreparedObjective::Feasibility);
        assert_eq!(prep.bus_source_rows, vec![Some(0), Some(1), Some(2)]);
        assert_eq!(prep.generators.source_rows, vec![Some(0), Some(1)]);
        assert_eq!(
            crate::ir::serialize_module(&powerio::PioModule::new(
                powerio::PioValue::AcOpfInstance(instance.clone())
            ))
            .unwrap(),
            original
        );
    }

    #[test]
    fn invalid_active_bounds_return_source_errors() {
        for (lower, upper) in [(1.1, 0.9), (f64::NAN, 1.1), (0.9, f64::INFINITY)] {
            for family in ["vm", "pg", "qg"] {
                let mut network = parse_matpower(CASE3).unwrap();
                match family {
                    "vm" => {
                        network.buses_mut()[0].vmin = lower;
                        network.buses_mut()[0].vmax = upper;
                    }
                    "pg" => {
                        network.generators_mut()[0].pmin = lower;
                        network.generators_mut()[0].pmax = upper;
                    }
                    _ => {
                        network.generators_mut()[0].qmin = lower;
                        network.generators_mut()[0].qmax = upper;
                    }
                }
                let instance = AcOpfInstance::from_network(network).unwrap();
                let error = compile_ac_opf_model(&instance).unwrap_err();
                assert!(
                    error.contains(family) && error.contains("invalid bounds"),
                    "{error}"
                );
            }
        }
    }

    #[test]
    fn invalid_branch_bounds_are_rejected_and_zero_rating_requires_zero_flow() {
        // A negative or NaN rating is refused: by the instance itself where
        // PowerIO validates ratings, else by the model compiler.
        for rating in [-1.0, f64::NAN] {
            let mut network = parse_matpower(CASE3).unwrap();
            network.branches_mut()[0].rate_a = rating;
            match AcOpfInstance::from_network(network) {
                Err(error) => {
                    let text = error.to_string().to_lowercase();
                    assert!(text.contains("thermal"), "{text}");
                }
                Ok(instance) => {
                    // Tellegen's own bound check names `thermal_limit[...]`; a
                    // PowerIO preparation refusal names the thermal limit by its
                    // code and message.
                    let error = compile_ac_opf_model(&instance).unwrap_err();
                    assert!(error.to_lowercase().contains("thermal"), "{error}");
                }
            }
        }
        // Infinity is the stated way to say no bound, and the model carries no
        // thermal row for it.
        let mut network = parse_matpower(CASE3).unwrap();
        network.branches_mut()[0].rate_a = f64::INFINITY;
        let model = compile_ac_opf_model(&AcOpfInstance::from_network(network).unwrap()).unwrap();
        assert!(model.rows.thermal_from[0].is_none());
        assert!(model.rows.thermal_to[0].is_none());
        for (lower, upper) in [(20.0, -20.0), (f64::NAN, 30.0)] {
            let mut network = parse_matpower(CASE3).unwrap();
            network.branches_mut()[0].angmin = lower;
            network.branches_mut()[0].angmax = upper;
            let instance = AcOpfInstance::from_network(network).unwrap();
            let error = compile_ac_opf_model(&instance).unwrap_err();
            assert!(error.contains("angle_difference"), "{error}");
        }
        // On an uncharged line a finite zero requires a zero voltage drop.
        let mut network = parse_matpower(CASE3).unwrap();
        network.branches_mut()[0].rate_a = 0.0;
        let model = compile_ac_opf_model(&AcOpfInstance::from_network(network).unwrap()).unwrap();
        assert!(model.rows.thermal_from[0].is_none());
        assert!(model.rows.thermal_to[0].is_none());
        assert!(model
            .problem
            .con_names
            .iter()
            .any(|s| s.starts_with("zero_drop_re[")));
        assert!(model
            .problem
            .con_names
            .iter()
            .any(|s| s.starts_with("zero_drop_im[")));
    }

    #[test]
    fn raw_and_normalized_models_have_equivalent_equations() {
        let raw = parse_matpower(CASE3_FULL_PI).unwrap();
        let normalized = raw
            .to_normalized_with_source_rows(&powerio_tx::NormalizeOptions::default())
            .unwrap()
            .0
            .network;
        let raw = compile_ac_opf_model(&AcOpfInstance::from_network(raw).unwrap()).unwrap();
        let normalized =
            compile_ac_opf_model(&AcOpfInstance::from_network(normalized).unwrap()).unwrap();
        assert_eq!(raw.columns, normalized.columns);
        let x = raw.problem.x0.clone();
        let a = evaluate_constraints(&raw, &x);
        let b = evaluate_constraints(&normalized, &x);
        assert_eq!(a.len(), b.len());
        for (a, b) in a.iter().zip(&b) {
            assert!((a - b).abs() < 1e-10, "{a} != {b}");
        }
        let a = raw.tnlp().unwrap().eval_f(&x, true).unwrap();
        let b = normalized.tnlp().unwrap().eval_f(&x, true).unwrap();
        assert!((a - b).abs() < 1e-8);
    }

    #[test]
    fn malformed_topology_and_false_normalization_fail_closed() {
        let mut network = parse_matpower(CASE3).unwrap();
        network.buses_mut()[1].id = network.buses()[0].id;
        let instance = AcOpfInstance::from_network(network).unwrap();
        assert!(compile_ac_opf_model(&instance)
            .unwrap_err()
            .contains("duplicate bus"));
        let mut network = parse_matpower(CASE3).unwrap();
        *network.source_format_mut() = powerio::SourceFormat::Normalized;
        network.loads_mut()[0].in_service = false;
        let instance = AcOpfInstance::from_network(network).unwrap();
        assert!(compile_ac_opf_model(&instance)
            .unwrap_err()
            .contains("out-of-service load"));
    }
}
