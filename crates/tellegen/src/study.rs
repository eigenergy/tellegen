//! A retained interactive solve over a PowerIO module.
//!
//! Parse and build the model once, then [`commit`](Study::commit) exactly solves
//! at the new operating point and [`preview`](Study::preview) returns a first-order
//! linearization at the committed point with no re-solve. Interactive callers can use
//! `preview` while an edit is in flight and `commit` when it is accepted.
//!
//! A `Study` is one live solver session: the base case plus an ordered edit log, re-solved
//! from the base at every commit. Saving writes the current materialized network as a
//! stored PowerIO module ([`save_module`](Study::save_module)) with one descriptive
//! history entry per committed edit; a reloaded module starts a fresh session.
//!
//! The formulation coupling is a single boxed `SolvedState` trait object: the same
//! `Differentiable` dispatch the module solver uses, captured once at construction
//! and at every commit. Every formulation the build includes is supported — DC OPF and
//! AC power flow always, and the SOCWR relaxation behind `conic` — and a formulation this
//! build omits returns a typed error.

use std::collections::{BTreeMap, HashMap};

use powerio::{BalancedNetwork, PioModule, PioValue};

use crate::EngineError;
#[cfg(feature = "conic")]
use powerio_prob::AcOpfInstance;
use powerio_prob::{AcPfInstance, DcOpfInstance};
use serde::Serialize;

use crate::api::{
    ac_pf_assemble, ac_pf_solved_with_options, dc_opf_assemble, dc_opf_solved, run_cells,
    validate_canonical_edits, Edits, ElementKey, LinearConstraint, PowerFlowStart, Problem,
    SensRequest, SolveDiagnostic, SolveRequest, SolveResponse,
};
use crate::model::islands::{require_stated_references, StatedReferences};
use crate::model::{AcNetwork, DcNetwork};
use crate::problem::AcPfSolution;
use crate::problem::DcOpfSolution;
use crate::sens::{
    AcNewton, Axis, DcKkt, Differentiable, ElementId, Mode, Operand, Parameter, Power,
};

#[cfg(feature = "conic")]
use crate::api::{socwr_assemble, socwr_solved};
#[cfg(feature = "conic")]
use crate::problem::SocWrSolution;
#[cfg(feature = "conic")]
use crate::sens::ConicKkt;

use crate::network_edit::fold;
pub use crate::network_edit::{apply_network_edits, NetworkEdit};

const RESULT_ACCURACY: &str = "PARTNER.TELLEGEN.REDUCED_ACCURACY";

impl NetworkEdit {
    /// The edited element's key, on the axis [`parameter`](Self::parameter) names.
    /// The id and uid forms of the same element are distinct keys in a fold; they
    /// resolve to the same dense element when applied, so their steps accumulate.
    fn element_key(&self) -> &ElementKey {
        match self {
            NetworkEdit::AddLoad { bus, .. } => bus,
            NetworkEdit::AdjustBranchRating { branch, .. } => branch,
        }
    }
    /// The edit's step magnitude in MW along its parameter.
    fn magnitude_mw(&self) -> f64 {
        match self {
            NetworkEdit::AddLoad { p_mw, .. } => *p_mw,
            NetworkEdit::AdjustBranchRating { delta_mw, .. } => *delta_mw,
        }
    }

    /// The [`Parameter`] this edit perturbs, so [`preview`](Study::preview) differentiates
    /// the watched operands with respect to the right axis. The active-demand drag maps to
    /// `Demand(Active)`, the rating drag to `LineLimit`; new edit kinds add their own arm
    /// here.
    fn parameter(&self) -> Parameter {
        match self {
            NetworkEdit::AddLoad { .. } => Parameter::Demand(Power::Active),
            NetworkEdit::AdjustBranchRating { .. } => Parameter::LineLimit,
        }
    }
}

/// A first-order preview of an edit at the committed operating point: the predicted
/// change in each watched operand, the predicted objective change, and the
/// linearization caveat.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Preview {
    /// One predicted operand-delta column per watched operand, in request order.
    pub operands: Vec<PreviewColumn>,
    /// First-order change in the declared objective along the edit. `None` for power
    /// flow or a feasibility objective. For a demand edit this is the committed
    /// marginal objective value dotted with the demand step.
    pub objective_delta: Option<f64>,
    /// Always `true`: a continuous edit's preview is a local linearization, valid only
    /// until a binding constraint changes. [`commit`](Study::commit) is the truth.
    pub local_only: bool,
}

/// The predicted change in one operand across the elements it ranges over.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct PreviewColumn {
    pub operand: Operand,
    pub values: Vec<PreviewValue>,
    /// Served unit label of the prediction (for example `objective_unit/MW` or `pu`).
    pub units: String,
}

/// One element's predicted operand change, keyed by its source element id.
#[derive(Clone, Copy, Debug, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct PreviewValue {
    pub element: ElementId,
    pub index: usize,
    pub value: f64,
}

/// The price sensitivity requested for a bus, plus the corresponding
/// dispatch and flow response when suitable for an interactive estimate.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct DemandSensitivity {
    pub bus: usize,
    /// The same derivative as a price/demand sensitivity request, including
    /// at points where the regularized derivative cannot predict an edit.
    pub prices: PreviewColumn,
    pub response: Option<DemandResponse>,
}

/// Local DC OPF derivatives with respect to active demand at one bus.
/// The open interval bounds the change in MW from this operating point.
/// A step outside the interval needs an exact solve. Input restrictions,
/// including nonnegative demand, still apply within it.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct DemandResponse {
    pub minimum_step_mw: f64,
    pub maximum_step_mw: f64,
    /// Signed active flow at the from terminal, in MW per MW.
    pub flows: PreviewColumn,
    /// Generator output change in MW per MW.
    pub dispatch: PreviewColumn,
}

/// A committed solve together with its convergence record and sensitivities.
#[derive(Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct StudyCommit<'a> {
    pub solution: &'a crate::SolveOutput,
    pub iterations: &'a Option<crate::Iterations>,
    pub sensitivities: &'a Vec<crate::sens::SensitivityMatrix>,
}

impl<'a> StudyCommit<'a> {
    pub fn new(solution: &'a crate::SolveOutput) -> Self {
        Self {
            solution,
            iterations: &solution.response.iterations,
            sensitivities: &solution.response.sensitivities,
        }
    }
}

/// The preview callback [`with_system`](SolvedState::with_system) hands the freshly built
/// KKT to: it runs the watched cells against the borrowed `&dyn Differentiable` and returns
/// their predicted columns. Factored out so the trait and its impls name one type.
type PreviewFn<'a> = dyn FnMut(&dyn Differentiable) -> Result<Vec<PreviewColumn>, String> + 'a;

/// The committed solved state of one formulation, retained so [`commit`](Study::commit)
/// can re-assemble its response (with any watched sensitivity cell) and
/// [`preview`](Study::preview) can build its differentiable KKT — both without re-solving.
///
/// This is the *sole* formulation coupling in the study: a `Box<dyn SolvedState>` carries
/// the formulation's model + solution and the three operations the study needs over them.
/// Each implementor builds its KKT *on the stack* in [`with_system`](SolvedState::with_system)
/// — the same on-the-stack borrow trick `run_cells` uses — so the `&dyn Differentiable`
/// borrow never escapes the callback and no factorization is ever cached across commits.
///
/// `Send + Sync` keeps [`Study`] itself `Send + Sync`, which a foreign binding needs to
/// hold a study across threads (and to drop the GIL around a solve). Every implementor is
/// a plain model + solution pair, so the bound costs nothing; the trait is private, so it
/// is not part of the public API.
trait SolvedState: Send + Sync {
    fn clone_box(&self) -> Box<dyn SolvedState>;
    /// Re-assemble this formulation's [`SolveResponse`] at the committed point, computing
    /// any sensitivity cells in `req.sensitivities` in the same pass (no second solve).
    fn assemble(&self, req: &SolveRequest) -> Result<SolveResponse, String>;

    /// Build this formulation's differentiable KKT on the stack and hand the borrow to
    /// `f`. The borrow lives only for the call; `f` runs the preview cells against it.
    fn with_system(&self, f: &mut PreviewFn<'_>) -> Result<Vec<PreviewColumn>, String>;

    /// The committed marginal objective value per MW, per dense bus, for the
    /// preview's objective delta. `None` for power flow formulations (no objective).
    fn lmp(&self) -> Option<Vec<f64>>;

    /// Whether balance and limit duals have the economic interpretation used by
    /// price sensitivities and objective previews.
    fn has_economic_objective(&self) -> bool {
        false
    }

    /// Clarabel distinguishes full and reduced accuracy on its accepted iterates.
    fn solver_termination(&self) -> Option<ConicSolverTermination> {
        None
    }

    /// What the committed OPF minimized; `None` for a power flow.
    fn objective_kind(&self) -> Option<crate::ObjectiveKind> {
        None
    }

    /// The committed flow limit shadow value per MW of rating,
    /// per dense branch, for the rating preview's objective delta: ∂objective/∂rating
    /// = −shadow. `None` when the formulation exposes no flow-limit duals; the preview
    /// then reports no objective delta rather than a partial one.
    fn line_shadow_prices(&self) -> Option<Vec<f64>> {
        None
    }

    fn ac_exact(&self) -> Option<(&AcNetwork, &AcPfSolution)> {
        None
    }
    #[cfg(feature = "conic")]
    fn socwr_exact(&self) -> Option<(&AcNetwork, &SocWrSolution)> {
        None
    }

    /// The committed DC model, when this formulation is the DC OPF; `None`
    /// otherwise. The planning engine differentiates only through the DC
    /// KKT today.
    fn dc_exact(&self) -> Option<(&DcNetwork, &DcOpfSolution)> {
        None
    }
}

/// DC OPF committed state.
#[derive(Clone)]
struct DcState {
    net: DcNetwork,
    sol: DcOpfSolution,
}

impl SolvedState for DcState {
    fn clone_box(&self) -> Box<dyn SolvedState> {
        Box::new(self.clone())
    }
    fn assemble(&self, req: &SolveRequest) -> Result<SolveResponse, String> {
        dc_opf_assemble(&self.net, &self.sol, req).map_err(String::from)
    }
    fn with_system(&self, f: &mut PreviewFn<'_>) -> Result<Vec<PreviewColumn>, String> {
        f(&DcKkt::new(&self.net, &self.sol).map_err(|error| error.to_string())?)
    }
    fn lmp(&self) -> Option<Vec<f64>> {
        self.has_economic_objective()
            .then(|| self.sol.nodal_marginal_values(self.net.base_mva))
    }
    fn solver_termination(&self) -> Option<ConicSolverTermination> {
        Some(ConicSolverTermination::from_optimal(self.sol.optimal))
    }
    fn has_economic_objective(&self) -> bool {
        self.net.objective == powerio_matrix::PreparedObjective::NetworkGeneratorCost
    }
    fn objective_kind(&self) -> Option<crate::ObjectiveKind> {
        crate::ObjectiveKind::of(self.net.objective)
    }
    fn line_shadow_prices(&self) -> Option<Vec<f64>> {
        // Both limit rows relax when the rating grows, so the shadow is the dual sum;
        // the raw duals are per-unit, and the served value divides by base (the same
        // scaling as the LMP).
        let base = self.net.base_mva;
        self.has_economic_objective().then(|| {
            self.sol
                .lam_ub
                .iter()
                .zip(&self.sol.lam_lb)
                .map(|(&ub, &lb)| (ub + lb) / base)
                .collect()
        })
    }
    fn dc_exact(&self) -> Option<(&DcNetwork, &DcOpfSolution)> {
        Some((&self.net, &self.sol))
    }
}

/// AC power flow committed state.
#[derive(Clone)]
struct AcPfState {
    net: AcNetwork,
    sol: AcPfSolution,
}

impl SolvedState for AcPfState {
    fn clone_box(&self) -> Box<dyn SolvedState> {
        Box::new(self.clone())
    }
    fn assemble(&self, req: &SolveRequest) -> Result<SolveResponse, String> {
        ac_pf_assemble(&self.net, &self.sol, req).map_err(String::from)
    }
    fn with_system(&self, f: &mut PreviewFn<'_>) -> Result<Vec<PreviewColumn>, String> {
        f(&AcNewton::new(&self.net, &self.sol))
    }
    fn ac_exact(&self) -> Option<(&AcNetwork, &AcPfSolution)> {
        Some((&self.net, &self.sol))
    }
    fn lmp(&self) -> Option<Vec<f64>> {
        None
    }
}

/// SOCWR conic relaxation committed state.
#[cfg(feature = "conic")]
#[derive(Clone)]
struct ConicState {
    net: AcNetwork,
    sol: SocWrSolution,
}

#[cfg(feature = "conic")]
impl SolvedState for ConicState {
    fn clone_box(&self) -> Box<dyn SolvedState> {
        Box::new(self.clone())
    }
    fn assemble(&self, req: &SolveRequest) -> Result<SolveResponse, String> {
        socwr_assemble(&self.net, &self.sol, req).map_err(String::from)
    }
    fn with_system(&self, f: &mut PreviewFn<'_>) -> Result<Vec<PreviewColumn>, String> {
        let sys = ConicKkt::new(&self.net, &self.sol).map_err(|e| e.to_string())?;
        f(&sys)
    }
    fn socwr_exact(&self) -> Option<(&AcNetwork, &SocWrSolution)> {
        Some((&self.net, &self.sol))
    }
    fn lmp(&self) -> Option<Vec<f64>> {
        let base = self.net.base_mva;
        self.has_economic_objective()
            .then(|| self.sol.lmp.iter().map(|v| v / base).collect())
    }
    fn solver_termination(&self) -> Option<ConicSolverTermination> {
        Some(ConicSolverTermination::from_optimal(self.sol.optimal))
    }
    fn has_economic_objective(&self) -> bool {
        self.net.objective == powerio_matrix::PreparedObjective::NetworkGeneratorCost
    }
    fn objective_kind(&self) -> Option<crate::ObjectiveKind> {
        crate::ObjectiveKind::of(self.net.objective)
    }
}

/// Solve `req`'s formulation at `base + edits` from the retained PowerIO input and box the
/// committed state. The boxed [`SolvedState`] is the only formulation `match` the study
/// performs.
fn solve_state(
    input: &StudyInput,
    net: &BalancedNetwork,
    req: &SolveRequest,
    options: &crate::settings::Options,
) -> Result<Box<dyn SolvedState>, EngineError> {
    match (input, req.formulation) {
        (StudyInput::BalancedNetwork, Problem::DcOpf) => {
            let instance = DcOpfInstance::from_network(net.clone()).map_err(|e| e.to_string())?;
            let (net, sol) = dc_opf_solved(DcNetwork::from_instance(&instance)?, req, None)?;
            Ok(Box::new(DcState { net, sol }))
        }
        (StudyInput::DcOpf(instance), Problem::DcOpf) => {
            let (net, sol) = dc_opf_solved(DcNetwork::from_instance(instance)?, req, None)?;
            Ok(Box::new(DcState { net, sol }))
        }
        (StudyInput::BalancedNetwork, Problem::AcPf) => {
            // ZIP and exponential loads are solved exactly inside the Newton
            // iteration; the retained model carries them, so sensitivities and
            // previews differentiate the system that was solved.
            let options = crate::settings::ac_options(options)?;
            require_stated_references(net, StatedReferences::Network, options.reference_policy)?;
            let instance = AcNetwork::infer_pf_instance(net.clone()).map_err(|e| e.to_string())?;
            let (net, sol) = ac_pf_solved_with_options(
                AcNetwork::from_pf_instance(&instance)?,
                req,
                options,
                &crate::SolveControl::new(),
            )?;
            Ok(Box::new(AcPfState { net, sol }))
        }
        (StudyInput::AcPf(instance), Problem::AcPf) => {
            let options = crate::settings::ac_options(options)?;
            require_stated_references(
                instance.network(),
                StatedReferences::Specifications(instance.specifications()),
                options.reference_policy,
            )?;
            let (net, sol) = ac_pf_solved_with_options(
                AcNetwork::from_pf_instance(instance)?,
                req,
                options,
                &crate::SolveControl::new(),
            )?;
            Ok(Box::new(AcPfState { net, sol }))
        }
        #[cfg(feature = "conic")]
        (StudyInput::BalancedNetwork, Problem::Socwr) => {
            let instance = AcOpfInstance::from_network(net.clone()).map_err(|e| e.to_string())?;
            let (net, sol) = socwr_solved(AcNetwork::from_instance(&instance)?, req)?;
            Ok(Box::new(ConicState { net, sol }))
        }
        #[cfg(feature = "conic")]
        (StudyInput::AcOpf(instance), Problem::Socwr) => {
            let (net, sol) = socwr_solved(AcNetwork::from_instance(instance)?, req)?;
            Ok(Box::new(ConicState { net, sol }))
        }
        (input, formulation) => Err(format!(
            "PowerIO {} input cannot start a {formulation:?} Study",
            input.kind()
        )
        .into()),
    }
}

#[derive(Clone)]
enum StudyInput {
    BalancedNetwork,
    DcOpf(DcOpfInstance),
    AcPf(AcPfInstance),
    #[cfg(feature = "conic")]
    AcOpf(AcOpfInstance),
}

impl StudyInput {
    fn kind(&self) -> &'static str {
        match self {
            StudyInput::BalancedNetwork => "balanced_network",
            StudyInput::DcOpf(_) => "dc_opf_instance",
            StudyInput::AcPf(_) => "ac_pf_instance",
            #[cfg(feature = "conic")]
            StudyInput::AcOpf(_) => "ac_opf_instance",
        }
    }
}

/// A stateful, build-once handle. Construct with a network and a formulation; the base
/// network is retained as the source of truth, and the base case is solved immediately,
/// so [`solution`](Study::solution) and [`preview`](Study::preview) are available right
/// away. Every commit re-solves from a fresh clone of that base, so the operating point
/// is always `base + the whole edit log` — never an accumulated drift.
pub struct Study {
    formulation: Problem,
    input: StudyInput,
    /// The parsed base network: the source of truth re-solved (cloned) at every commit.
    base: BalancedNetwork,
    /// The stored source module without its retained byte owner. Re-reading it
    /// lets a save replace only the value while carrying the producer, source
    /// descriptors, diagnostics, history, and extensions. The save severs the
    /// obsolete source map and diagnostic targets after replacing the value.
    base_module_json: String,
    log: Vec<NetworkEdit>,
    /// Commit boundaries partitioning `log` into the batches each [`commit`](Study::commit)
    /// call appended. Each entry is a running prefix length into `log`, one per commit,
    /// non-decreasing, with `commit_bounds.last() == log.len()`. A study with no edits
    /// has no commits.
    commit_bounds: Vec<usize>,
    /// Caller-supplied linear constraints enforced at every solve (DC OPF only).
    /// They are analysis settings, not network data: no saved module carries them.
    constraints: Vec<LinearConstraint>,
    calculation_options: crate::settings::Options,
    /// Findings about the Study's own setup, such as saved settings it could not
    /// apply. Every solve response repeats them after the network's diagnostics.
    notices: Vec<SolveDiagnostic>,
    /// The committed solved state, the sole formulation coupling.
    solved: Box<dyn SolvedState>,
    last: SolveResponse,
}

/// Accepted Clarabel termination, preserving its native names on the wire.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum ConicSolverTermination {
    Solved,
    AlmostSolved,
}

impl ConicSolverTermination {
    fn from_optimal(optimal: bool) -> Self {
        if optimal {
            Self::Solved
        } else {
            Self::AlmostSolved
        }
    }
}

/// Exact comparisons over the source network. Missing metrics serialize as null.
#[derive(Debug, serde::Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ScenarioMetrics {
    /// Raw termination for convex DC and SOCWR solves.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub solver_termination: Option<ConicSolverTermination>,
    pub generation_cost_per_hour: Option<f64>,
    pub bus_count: usize,
    pub price_count: usize,
    pub lmp_mean: Option<f64>,
    pub lmp_min: Option<f64>,
    pub lmp_max: Option<f64>,
    pub lmp_stddev: Option<f64>,
    pub max_loading: Option<f64>,
    pub min_voltage: Option<f64>,
    pub fully_served: bool,
}

impl ScenarioMetrics {
    pub(crate) fn from_solution(
        network: &BalancedNetwork,
        sol: &SolveResponse,
        objective: Option<crate::ObjectiveKind>,
        solver_termination: Option<ConicSolverTermination>,
    ) -> Self {
        let ids: std::collections::HashSet<_> = network.buses().iter().map(|b| b.id.0).collect();
        let mut remaining = ids;
        let bus_count = remaining.len();
        let (mut count, mut mean, mut sum_sq) = (0, 0.0, 0.0);
        let (mut min, mut max) = (f64::INFINITY, f64::NEG_INFINITY);
        for entry in sol.lmp.iter().flatten() {
            if !entry.value.is_finite() || !remaining.remove(&entry.bus) {
                continue;
            }
            count += 1;
            let delta = entry.value - mean;
            mean += delta / count as f64;
            sum_sq += delta * (entry.value - mean);
            min = min.min(entry.value);
            max = max.max(entry.value);
        }
        let complete = count > 0 && count == bus_count;
        Self {
            solver_termination,
            generation_cost_per_hour: sol
                .objective
                .filter(|x| x.is_finite() && objective == Some(crate::ObjectiveKind::Cost)),
            bus_count,
            price_count: count,
            lmp_mean: complete.then_some(mean),
            lmp_min: complete.then_some(min),
            lmp_max: complete.then_some(max),
            lmp_stddev: complete.then(|| (sum_sq / count as f64).max(0.0).sqrt()),
            max_loading: sol
                .flows
                .iter()
                .flatten()
                .filter(|r| r.loading_info.is_some_and(|info| info.rating.is_some()))
                .map(|r| r.loading)
                .filter(|v| v.is_finite())
                .reduce(f64::max),
            min_voltage: sol
                .vm
                .iter()
                .flatten()
                .map(|r| r.value)
                .filter(|v| v.is_finite())
                .reduce(f64::min),
            fully_served: crate::model::islands::stated_isolated_demand(network).is_none()
                && !sol.diagnostics.iter().any(|d| {
                    d.code == "island_deenergized" && d.unserved_mw.is_none_or(|mw| mw > 0.0)
                }),
        }
    }
}

/// Opening a module and validating its saved result must interpret the same settings.
fn saved_options(
    module: &PioModule<PioValue>,
    formulation: Problem,
) -> Result<(crate::settings::Options, Vec<String>), String> {
    let mut notes = Vec::new();
    let mut options = crate::settings::Options::new();
    if let Some(record) = module.extensions().get(crate::settings::record::EXTENSION) {
        let recorded = crate::settings::record::read(record);
        notes = recorded.notes;
        let requested = crate::settings::Calculation::from(formulation);
        match recorded.settings {
            Some(request) if request.calculation == requested => {
                options = crate::settings::resolve(&request)?.effective;
            }
            // Settings chosen for another calculation say nothing about this one.
            Some(request) => notes.push(format!(
                "saved calculation settings are for {}, not {requested}; engine defaults are in use",
                request.calculation
            )),
            None => {}
        }
    }
    Ok((options, notes))
}

/// Canonical controls for saved solutions and comparisons against a goal.
pub(crate) fn saved_ac_controls(
    module: &PioModule<PioValue>,
) -> Result<(PowerFlowStart, crate::AcPfOptions), String> {
    let (options, _) = saved_options(module, Problem::AcPf)?;
    let start = options
        .get("start")
        .cloned()
        .map(serde_json::from_value)
        .transpose()
        .map_err(|e| e.to_string())?
        .unwrap_or_default();
    Ok((start, crate::settings::ac_options(&options)?))
}

/// An edited PowerIO instance retains its explicit specifications. Reinferring
/// them from the bus kinds could change the supplied reference or PV controls.
pub(crate) fn edited_ac_pf_instance(
    instance: &AcPfInstance,
    network: BalancedNetwork,
    edits: &[NetworkEdit],
) -> Result<AcPfInstance, String> {
    let mut specifications = instance.specifications().to_vec();
    let deltas =
        crate::network_edit::demand_deltas_by_bus(instance.network(), &fold(edits).deltas)?;
    let scale = network.per_unit_base() / network.base_mva();
    for (row, bus) in network.buses().iter().enumerate() {
        let Some(&mw) = deltas.get(&bus.id.0) else {
            continue;
        };
        match &mut specifications[row] {
            powerio::AcBusSpecification::Pq { p, .. }
            | powerio::AcBusSpecification::Pv { p, .. } => *p -= mw * scale,
            _ => {}
        }
    }
    let mut exact = AcPfInstance::new_with_hvdc(network, specifications, instance.hvdc_treatment())
        .map_err(|e| e.to_string())?;
    if let Some(initial) = instance.initial_point() {
        // PowerIO stores an assignment on the edited instance, checks its
        // column lengths and binds it to that network when the module opens.
        exact = exact.with_initial_point(initial.clone());
    }
    Ok(exact)
}

impl Study {
    /// Read a retained PowerIO module and solve its declared network or problem
    /// instance. Bare model JSON is not a Study input.
    pub fn new(module_json: &str, formulation: Problem) -> Result<Self, String> {
        Ok(Self::try_new(module_json, formulation)?)
    }

    /// [`new`](Study::new) with the error's code and, for a reference policy
    /// refusal, the islands it names.
    pub fn try_new(module_json: &str, formulation: Problem) -> Result<Self, EngineError> {
        let module = crate::ir::deserialize_module(module_json).map_err(|e| e.to_string())?;
        Self::from_saved_module(module, formulation)
    }

    fn from_saved_module(
        module: PioModule<PioValue>,
        formulation: Problem,
    ) -> Result<Self, EngineError> {
        let (options, notes) = saved_options(&module, formulation)?;
        let mut study = Self::from_dynamic_module(module, formulation, options)?;
        study.notices = notes
            .into_iter()
            .map(|message| SolveDiagnostic {
                unserved_mw: None,
                code: crate::settings::record::SETTINGS_IGNORED.into(),
                message,
                buses: Vec::new(),
            })
            .collect();
        study.last.diagnostics.extend(study.notices.iter().cloned());
        Ok(study)
    }

    /// Start a retained interactive solve with the common calculation settings.
    pub fn new_with_settings(
        module_json: &str,
        request: &crate::settings::SettingsRequest,
    ) -> Result<Self, String> {
        Ok(Self::try_new_with_settings(module_json, request)?)
    }

    /// [`new_with_settings`](Study::new_with_settings) with the error's code
    /// and, for a reference policy refusal, the islands it names.
    pub fn try_new_with_settings(
        module_json: &str,
        request: &crate::settings::SettingsRequest,
    ) -> Result<Self, EngineError> {
        let resolved = crate::settings::resolve(request)?;
        let formulation = resolved.calculation.problem().ok_or_else(|| {
            format!(
                "a Study runs a balanced formulation, not {}",
                resolved.calculation
            )
        })?;
        Self::from_dynamic_module(
            crate::ir::deserialize_module(module_json)?,
            formulation,
            resolved.effective,
        )
    }

    /// Effective non-default options used by every commit and sensitivity solve.
    pub fn calculation_options(&self) -> &crate::settings::Options {
        &self.calculation_options
    }

    /// Start with explicit DC options. A typed instance remains authoritative.
    pub fn new_with_options(
        module_json: &str,
        formulation: Problem,
        options: crate::StudyOptions,
    ) -> Result<Self, String> {
        Ok(Self::try_new_with_options(
            module_json,
            formulation,
            options,
        )?)
    }

    /// [`new_with_options`](Study::new_with_options) with the error's code
    /// and, for a reference policy refusal, the islands it names.
    pub fn try_new_with_options(
        module_json: &str,
        formulation: Problem,
        options: crate::StudyOptions,
    ) -> Result<Self, EngineError> {
        crate::dc_formula::validate(formulation, options.branch_susceptance_formula)?;
        if options.branch_susceptance_formula.is_none() {
            return Self::try_new(module_json, formulation);
        }
        let module = crate::ir::deserialize_module(module_json).map_err(|e| e.to_string())?;
        Self::from_dynamic_module_with_options(module, formulation, options)
    }

    fn from_dynamic_module_with_options(
        module: PioModule<PioValue>,
        formulation: Problem,
        options: crate::StudyOptions,
    ) -> Result<Self, EngineError> {
        let mut request = crate::settings::SettingsRequest::new(formulation.into());
        if let Some(record) = module.extensions().get(crate::settings::record::EXTENSION) {
            if let Some(saved) = crate::settings::record::read(record).settings {
                if saved.calculation == request.calculation {
                    request.baseline = saved.overrides;
                }
            }
        }
        if let Some(formula) = options.branch_susceptance_formula {
            request.overrides.insert(
                "branch_susceptance_formula".into(),
                serde_json::to_value(formula).map_err(|e| e.to_string())?,
            );
        }
        let resolved = crate::settings::resolve(&request)?;
        Self::from_dynamic_module(module, formulation, resolved.effective)
    }

    /// Typed network-module constructor with explicit analysis options.
    pub fn from_module_with_options(
        module: PioModule<BalancedNetwork>,
        formulation: Problem,
        options: crate::StudyOptions,
    ) -> Result<Self, String> {
        Ok(Self::from_dynamic_module_with_options(
            module.map_value(PioValue::BalancedNetwork),
            formulation,
            options,
        )?)
    }

    /// Build a retained module from a network for crate tests. Public callers
    /// use [`Study::new`] or [`Study::from_module`].
    #[cfg(test)]
    fn from_network(net: &BalancedNetwork, formulation: Problem) -> Result<Self, String> {
        let producer = powerio::Producer::new("tellegen", env!("CARGO_PKG_VERSION"))
            .map_err(|e| e.to_string())?;
        let module = PioModule::new(PioValue::BalancedNetwork(net.clone())).with_producer(producer);
        Ok(Self::from_dynamic_module(
            module,
            formulation,
            crate::settings::Options::new(),
        )?)
    }

    /// Build from a typed PowerIO module, retaining all module records as the
    /// basis for a later materialized save.
    pub fn from_module(
        module: PioModule<BalancedNetwork>,
        formulation: Problem,
    ) -> Result<Self, String> {
        Ok(Self::from_saved_module(
            module.map_value(PioValue::BalancedNetwork),
            formulation,
        )?)
    }

    fn from_dynamic_module(
        module: PioModule<PioValue>,
        formulation: Problem,
        calculation_options: crate::settings::Options,
    ) -> Result<Self, EngineError> {
        let module = crate::dc_formula::apply_study_options(
            module,
            formulation,
            crate::settings::dc_formula(&calculation_options)?,
        )?;
        let module_json = crate::ir::serialize_module(&module).map_err(|e| e.to_string())?;
        match module.into_value() {
            PioValue::BalancedNetwork(net) => Self::from_network_and_module(
                &net,
                StudyInput::BalancedNetwork,
                formulation,
                module_json,
                calculation_options,
            ),
            PioValue::DcOpfInstance(instance) => {
                let net = instance.network().clone();
                Self::from_network_and_module(
                    &net,
                    StudyInput::DcOpf(instance),
                    formulation,
                    module_json,
                    calculation_options,
                )
            }
            PioValue::AcPfInstance(instance) => {
                let net = instance.network().clone();
                Self::from_network_and_module(
                    &net,
                    StudyInput::AcPf(instance),
                    formulation,
                    module_json,
                    calculation_options,
                )
            }
            #[cfg(feature = "conic")]
            PioValue::AcOpfInstance(instance) => {
                let net = instance.network().clone();
                Self::from_network_and_module(
                    &net,
                    StudyInput::AcOpf(instance),
                    formulation,
                    module_json,
                    calculation_options,
                )
            }
            other => Err(format!(
                "PowerIO module holds {}, which cannot start a Study",
                other.type_name()
            )
            .into()),
        }
    }

    fn from_network_and_module(
        net: &BalancedNetwork,
        input: StudyInput,
        formulation: Problem,
        base_module_json: String,
        calculation_options: crate::settings::Options,
    ) -> Result<Self, EngineError> {
        // A base study must be safe before the first edit. Otherwise an empty
        // study could solve successfully and only discover ambiguous uid lookup
        // when its first preview, commit, save, or export is attempted.
        validate_canonical_edits(net, &Edits::default())?;
        let mut req = SolveRequest {
            formulation,
            edits: Edits::default(),
            ..Default::default()
        };
        apply_calculation_options(&mut req, &calculation_options)?;
        let solved = solve_state(&input, net, &req, &calculation_options)?;
        let last = solved.assemble(&req)?;
        Ok(Study {
            formulation,
            input,
            base: net.clone(),
            base_module_json,
            log: Vec::new(),
            commit_bounds: Vec::new(),
            constraints: Vec::new(),
            calculation_options,
            notices: Vec::new(),
            solved,
            last,
        })
    }

    /// Evaluate an outer goal and its full derivative at this exact state.
    /// `changes` names the interventions relative to the goal's base state.
    pub fn objective_gradient(
        &self,
        objective: &crate::objective::StudyObjective,
        space: &crate::objective::DecisionSpace,
        changes: &[f64],
    ) -> Result<crate::objective::ObjectiveResult, String> {
        use crate::objective::{
            source_element_id, DecisionDerivative, DerivativeMethod, DerivativeNumerics,
            ObjectiveResult,
        };
        space.validate(self.formulation)?;
        objective.validate(space)?;
        if changes.len() != space.variables.len() || changes.iter().any(|v| !v.is_finite()) {
            return Err("objective requires one finite change per decision".into());
        }
        let interventions = space
            .variables
            .iter()
            .zip(changes)
            .map(|(v, &x)| (v.id.clone(), x))
            .collect();
        let evaluation = objective.evaluate(&self.last, &self.base, &interventions)?;
        let mut derivative = None;
        let mut numerics = None;
        self.solved.with_system(&mut |system| {
            let resolve = |axis: Axis, key: &ElementKey, length: usize| -> Result<usize, String> {
                let id = source_element_id(&self.base, axis, key)?;
                (0..length)
                    .find(|&index| match system.element_id(axis, index) {
                        ElementId::Bus(value)
                        | ElementId::Branch(value)
                        | ElementId::Generator(value) => value == id,
                        // Constraint positions name no network element.
                        ElementId::Constraint(_) => false,
                    })
                    .ok_or_else(|| {
                        format!("{axis:?} {key} is unavailable in the selected formulation")
                    })
            };
            let mut seeds: Vec<(Operand, Vec<(usize, f64)>)> = Vec::new();
            for (operand, key, weight) in &evaluation.observables {
                let count = system
                    .operand_len(*operand)
                    .ok_or_else(|| format!("unsupported objective observable {operand:?}"))?;
                // Selectors can omit fixed voltages; their indices remain in the
                // full source axis rather than becoming new dense identities.
                let selector = system
                    .operand_selector(*operand)
                    .map_err(|e| e.to_string())?;
                let id = source_element_id(&self.base, operand.axis(), key)?;
                let index = selector.elements.iter().copied().find(|&index| {
                    match system.element_id(operand.axis(), index) {
                        ElementId::Bus(value)
                        | ElementId::Branch(value)
                        | ElementId::Generator(value) => value == id,
                        // Constraint positions name no network element.
                        ElementId::Constraint(_) => false,
                    }
                });
                let Some(index) = index else {
                    // AC reference angles and prescribed magnitudes have zero
                    // demand derivatives because the solve fixes those values.
                    if self.formulation == Problem::AcPf
                        && matches!(
                            operand,
                            Operand::Voltage(
                                crate::VoltageKind::Magnitude | crate::VoltageKind::Angle
                            )
                        )
                    {
                        continue;
                    }
                    return Err(format!(
                        "objective element {key} is not among {count} supported {operand:?} values"
                    ));
                };
                if let Some((_, weights)) = seeds.iter_mut().find(|(op, _)| op == operand) {
                    weights.push((index, *weight));
                } else {
                    seeds.push((*operand, vec![(index, *weight)]));
                }
            }
            let mut decisions = Vec::new();
            for variable in &space.variables {
                let parameter = variable.intervention.parameter();
                let count = system
                    .parameter_len(parameter)
                    .ok_or_else(|| format!("unsupported decision {parameter:?}"))?;
                decisions.push((
                    parameter,
                    resolve(parameter.axis(), &variable.element, count)?,
                ));
            }
            let spec = system.solve_spec();
            numerics = Some(DerivativeNumerics {
                method: DerivativeMethod::CombinedAdjoint,
                regularization: spec.eps,
                refinement_iterations: spec.refine_iters,
                residual_tolerance_factor: spec.tol_factor,
            });
            derivative = Some(
                crate::sens::functional_gradient(system, &seeds, &decisions)
                    .map_err(|e| e.to_string())?,
            );
            Ok(Vec::new())
        })?;
        let gradient = space
            .variables
            .iter()
            .zip(derivative.ok_or("missing objective derivative")?)
            .map(|(v, implicit)| DecisionDerivative {
                decision: v.id.clone(),
                value: implicit + evaluation.direct.get(&v.id).copied().unwrap_or(0.0),
                units: format!("objective_unit/{}", v.intervention.units(self.formulation)),
            })
            .collect::<Vec<_>>();
        if gradient.iter().any(|g| !g.value.is_finite()) {
            return Err("objective derivative is not finite".into());
        }
        Ok(ObjectiveResult {
            value: evaluation.value,
            gradient,
            local_only: true,
            numerics: numerics.ok_or("missing derivative numerical settings")?,
        })
    }

    pub(crate) fn check_decision_state(
        &self,
        space: &crate::objective::DecisionSpace,
        changes: &[f64],
    ) -> Result<(), String> {
        let mut seen = std::collections::BTreeSet::new();
        for variable in &space.variables {
            let axis = variable.intervention.parameter().axis();
            let id = crate::objective::source_element_id(&self.base, axis, &variable.element)?;
            if !seen.insert((format!("{axis:?}"), id)) {
                return Err("decision aliases resolve to the same equipment".into());
            }
        }
        let mut expected = self.base.clone();
        apply_network_edits(
            &mut expected,
            &crate::exploration::decision_edits(space, changes),
        )?;
        let mut expected = serde_json::to_value(expected).map_err(|e| e.to_string())?;
        let selected =
            serde_json::to_value(self.materialized_network()?).map_err(|e| e.to_string())?;
        if expected != selected {
            let base = serde_json::to_value(&self.base).map_err(|e| e.to_string())?;
            crate::network_edit::align_edited_network(&base, &mut expected, &selected);
            if expected != selected {
                return Err(
                    "declared decisions do not reproduce the starting electrical state".into(),
                );
            }
        }
        Ok(())
    }

    /// Fork the exact retained solver state without performing another solve.
    pub fn fork(&self) -> Self {
        Self {
            formulation: self.formulation,
            input: self.input.clone(),
            base: self.base.clone(),
            base_module_json: self.base_module_json.clone(),
            log: self.log.clone(),
            commit_bounds: self.commit_bounds.clone(),
            constraints: self.constraints.clone(),
            calculation_options: self.calculation_options.clone(),
            notices: self.notices.clone(),
            solved: self.solved.clone_box(),
            last: self.last.clone(),
        }
    }

    /// Evaluate a scalar outer goal without factoring its derivative system.
    pub fn objective_value(
        &self,
        objective: &crate::objective::StudyObjective,
        space: &crate::objective::DecisionSpace,
        changes: &[f64],
    ) -> Result<f64, String> {
        space.validate(self.formulation)?;
        objective.validate(space)?;
        if changes.len() != space.variables.len() || changes.iter().any(|x| !x.is_finite()) {
            return Err("objective requires one finite value per decision".into());
        }
        let values = space
            .variables
            .iter()
            .zip(changes)
            .map(|(v, &x)| (v.id.clone(), x))
            .collect();
        Ok(objective.evaluate(&self.last, &self.base, &values)?.value)
    }

    /// The formulation this study solves.
    /// Inequality boundaries active in the compiled inner problem, at 1e-7 scaled tolerance.
    pub fn active_constraints(&self) -> std::collections::BTreeSet<String> {
        let mut active = std::collections::BTreeSet::new();
        let mut bound = |id: String, value: f64, limit: f64| {
            if limit.is_finite() && (value - limit).abs() <= 1e-7 * (1.0 + limit.abs()) {
                active.insert(id);
            }
        };
        if let Some((net, sol)) = self.solved.dc_exact() {
            for e in 0..net.m {
                let id = &net.branch_identities[e];
                if net.thermal_limit_active[e] {
                    bound(format!("branch:{id}:flow_max"), sol.f[e], net.fmax[e]);
                    bound(format!("branch:{id}:flow_min"), sol.f[e], -net.fmax[e]);
                }
                if net.angle_bound_active[e] {
                    let angle = net.angle_difference(&sol.va, e);
                    bound(format!("branch:{id}:angle_min"), angle, net.angmin[e]);
                    bound(format!("branch:{id}:angle_max"), angle, net.angmax[e]);
                }
            }
            for g in 0..net.k {
                let id = net.gen_ids[g];
                if net.generator_capability_active[g] {
                    bound(format!("generator:{id}:p_min"), sol.pg[g], net.gmin[g]);
                    bound(format!("generator:{id}:p_max"), sol.pg[g], net.gmax[g]);
                }
                if let (Some(cost), Some(value)) = (&net.piecewise_costs[g], sol.cost_epigraph[g]) {
                    for (segment, (&slope, &intercept)) in
                        cost.slopes.iter().zip(&cost.intercepts).enumerate()
                    {
                        bound(
                            format!("generator:{id}:cost_segment:{segment}"),
                            value,
                            slope * sol.pg[g] + intercept,
                        );
                    }
                }
            }
            for (row, &value) in net.linear_rows.iter().zip(&sol.linear_values) {
                if let Some(limit) = row.lower_mw {
                    let limit = limit / net.base_mva;
                    bound(format!("constraint:{}:lower", row.id), value, limit);
                }
                if let Some(limit) = row.upper_mw {
                    let limit = limit / net.base_mva;
                    bound(format!("constraint:{}:upper", row.id), value, limit);
                }
            }
            if net.allow_shed {
                for i in 0..net.n {
                    bound(format!("bus:{}:shed_min", net.bus_ids[i]), sol.psh[i], 0.0);
                    bound(
                        format!("bus:{}:shed_max", net.bus_ids[i]),
                        sol.psh[i],
                        net.prep.p_d[i],
                    );
                }
            }
        }
        #[cfg(feature = "conic")]
        if let Some((net, sol)) = self.solved.socwr_exact() {
            for i in 0..net.n {
                if net.voltage_bound_active[i] {
                    bound(
                        format!("bus:{}:voltage_min", net.bus_ids[i]),
                        sol.w[i],
                        net.vm_min[i].powi(2),
                    );
                    bound(
                        format!("bus:{}:voltage_max", net.bus_ids[i]),
                        sol.w[i],
                        net.vm_max[i].powi(2),
                    );
                }
            }
            for g in 0..net.k {
                let id = net.gen_ids[g];
                if net.generator_capability_active[g] {
                    bound(format!("generator:{id}:p_min"), sol.pg[g], net.pmin[g]);
                    bound(format!("generator:{id}:p_max"), sol.pg[g], net.pmax[g]);
                    bound(format!("generator:{id}:q_min"), sol.qg[g], net.qmin[g]);
                    bound(format!("generator:{id}:q_max"), sol.qg[g], net.qmax[g]);
                }
                if let Some(cost) = &net.piecewise_costs[g] {
                    let value = cost.evaluate(sol.pg[g]);
                    for (segment, (&slope, &intercept)) in
                        cost.slopes.iter().zip(&cost.intercepts).enumerate()
                    {
                        bound(
                            format!("generator:{id}:cost_segment:{segment}"),
                            value,
                            slope * sol.pg[g] + intercept,
                        );
                    }
                }
            }
            for e in 0..net.m {
                let id = net.branch_ids[e];
                if net.thermal_limit_active[e] {
                    bound(
                        format!("branch:{id}:thermal_from"),
                        sol.pf[e].hypot(sol.qf[e]),
                        net.rate_a[e],
                    );
                    bound(
                        format!("branch:{id}:thermal_to"),
                        sol.pt[e].hypot(sol.qt[e]),
                        net.rate_a[e],
                    );
                }
                if net.angle_bound_active[e] {
                    bound(
                        format!("branch:{id}:angle_min"),
                        sol.wi[e],
                        sol.wr[e] * net.angmin[e].tan(),
                    );
                    bound(
                        format!("branch:{id}:angle_max"),
                        sol.wi[e],
                        sol.wr[e] * net.angmax[e].tan(),
                    );
                }
                bound(
                    format!("branch:{id}:voltage_product_cone"),
                    sol.wr[e].powi(2) + sol.wi[e].powi(2),
                    sol.w[net.branches.from_bus[e]] * sol.w[net.branches.to_bus[e]],
                );
            }
        }
        active
    }

    pub fn formulation(&self) -> Problem {
        self.formulation
    }

    /// The most recent committed solution.
    pub fn solution(&self) -> &SolveResponse {
        &self.last
    }

    /// Clarabel's termination and dual objective for the committed economic DC
    /// OPF. The numerical dual estimate includes the same fixed generator cost
    /// as the reported primal.
    pub fn dc_cost_dual(&self) -> Option<(ConicSolverTermination, f64)> {
        let (model, solution) = self.solved.dc_exact()?;
        (model.objective == powerio_matrix::PreparedObjective::NetworkGeneratorCost).then(|| {
            let fixed_cost: f64 = model
                .cc
                .iter()
                .zip(&model.piecewise_costs)
                .filter(|(_, piecewise)| piecewise.is_none())
                .map(|(cost, _)| *cost)
                .sum();
            (
                ConicSolverTermination::from_optimal(solution.optimal),
                solution.dual_objective + fixed_cost,
            )
        })
    }

    /// What the committed OPF minimized: a declared generator cost, or
    /// nothing (a feasibility problem). `None` for a power flow Study. Read
    /// from the solved problem, so it follows the Study's current case.
    pub fn objective_kind(&self) -> Option<crate::ObjectiveKind> {
        self.solved.objective_kind()
    }

    /// `response` as the adapters emit it: its fields plus this Study's
    /// `objective_kind`. Use it for any response this Study returned.
    pub fn output(&self, response: SolveResponse) -> crate::SolveOutput {
        let mut output = crate::SolveOutput::new(response, self.objective_kind());
        if self.formulation == Problem::AcPf {
            output.reference_policy = crate::settings::ac_options(&self.calculation_options)
                .ok()
                .map(|options| options.reference_policy);
        }
        output
    }

    /// The most recent committed solution as the adapters emit it.
    pub fn solution_output(&self) -> crate::SolveOutput {
        self.output(self.last.clone())
    }

    /// PV buses still switched to PQ at the committed operating point.
    /// Returns `Some([])` when none switched and `None` for other formulations.
    pub fn ac_pf_q_limits(&self) -> Option<Vec<crate::AcPfQLimit>> {
        self.solved.ac_exact().map(|(net, sol)| sol.q_limits(net))
    }

    /// The committed edit log (the study): base case + these edits = the current point.
    pub fn edits(&self) -> &[NetworkEdit] {
        &self.log
    }

    /// The caller-supplied linear constraints every solve of this study enforces.
    pub fn constraints(&self) -> &[LinearConstraint] {
        &self.constraints
    }

    /// Replace the study's caller-supplied linear constraints and exact-re-solve the
    /// committed operating point under them; an empty list removes them. Only a DC
    /// OPF study accepts constraints. Every later commit enforces the same set, and
    /// previews, objective gradients, planning, and sensitivity cells differentiate
    /// the program with them. While any are present, saving the problem instance or
    /// its solution is refused: the PowerIO problem instance has no place for the
    /// extra rows. On error the study keeps its previous constraints and solution.
    pub fn set_constraints(
        &mut self,
        constraints: Vec<LinearConstraint>,
    ) -> Result<SolveResponse, String> {
        let previous = std::mem::replace(&mut self.constraints, constraints);
        match self.solve_log(&self.log, &[]) {
            Ok((solved, resp)) => {
                self.solved = solved;
                self.last = resp.clone();
                Ok(resp)
            }
            Err(error) => {
                self.constraints = previous;
                Err(error.into())
            }
        }
    }

    /// Refuse an operation whose output would silently drop the study's
    /// caller-supplied linear constraints.
    fn reject_constraints(&self, operation: &str) -> Result<(), String> {
        if self.constraints.is_empty() {
            return Ok(());
        }
        Err(format!(
            "{operation} is not available while the study carries caller-supplied linear constraints"
        ))
    }

    /// Apply `edits` to the committed operating point and exact-re-solve, with no
    /// sensitivity cells. The zero-sensitivity convenience over
    /// [`commit_with`](Study::commit_with).
    pub fn commit(&mut self, edits: &[NetworkEdit]) -> Result<SolveResponse, String> {
        self.commit_with(edits, &[])
    }

    /// Apply `edits` to the committed operating point and exact-re-solve, attaching the
    /// requested `sensitivities` to the response in the **same** solve. This is the
    /// source of truth; the new solution becomes the committed point. The base network is
    /// reused (cloned and perturbed), so this never re-parses, and the watched cell rides
    /// back on `SolveResponse.sensitivities` with no second solve.
    pub fn commit_with(
        &mut self,
        edits: &[NetworkEdit],
        sensitivities: &[SensRequest],
    ) -> Result<SolveResponse, String> {
        Ok(self.try_commit_with(edits, sensitivities)?)
    }

    /// [`commit_with`](Study::commit_with) with the error's code and, for a
    /// reference policy refusal, the islands it names.
    pub fn try_commit_with(
        &mut self,
        edits: &[NetworkEdit],
        sensitivities: &[SensRequest],
    ) -> Result<SolveResponse, EngineError> {
        let mut next_log = self.log.clone();
        next_log.extend_from_slice(edits);
        // One bound per call, so the log keeps this batch as its own commit
        // instead of folding it into the history.
        let mut next_bounds = self.commit_bounds.clone();
        next_bounds.push(next_log.len());
        self.commit_log(next_log, next_bounds, sensitivities)
    }

    /// Replace the committed edit set with `edits` and exact-re-solve, with no
    /// sensitivity cells. Use this when the caller owns an absolute state such as
    /// `base demand + deltas`, rather than an append-only edit log.
    pub fn replace_edits(&mut self, edits: &[NetworkEdit]) -> Result<SolveResponse, String> {
        self.replace_edits_with(edits, &[])
    }

    /// Replace the committed edit set with `edits` and exact-re-solve, attaching the
    /// requested `sensitivities` to the response in the same solve.
    ///
    /// This is the absolute state companion to [`commit_with`](Study::commit_with):
    /// `commit_with` appends new edits to the study log; `replace_edits_with` treats
    /// the supplied edits as the whole current operating point.
    pub fn replace_edits_with(
        &mut self,
        edits: &[NetworkEdit],
        sensitivities: &[SensRequest],
    ) -> Result<SolveResponse, String> {
        Ok(self.try_replace_edits_with(edits, sensitivities)?)
    }

    /// [`replace_edits_with`](Study::replace_edits_with) with the error's code
    /// and, for a reference policy refusal, the islands it names.
    pub fn try_replace_edits_with(
        &mut self,
        edits: &[NetworkEdit],
        sensitivities: &[SensRequest],
    ) -> Result<SolveResponse, EngineError> {
        // Replacing the operating point discards the append history: the whole absolute
        // state becomes one commit (or none, when reset to base).
        let bounds = if edits.is_empty() {
            Vec::new()
        } else {
            vec![edits.len()]
        };
        self.commit_log(edits.to_vec(), bounds, sensitivities)
    }

    fn commit_log(
        &mut self,
        log: Vec<NetworkEdit>,
        commit_bounds: Vec<usize>,
        sensitivities: &[SensRequest],
    ) -> Result<SolveResponse, EngineError> {
        validate_network_edits(&self.base, &log)?;
        let (solved, resp) = self.solve_log(&log, sensitivities)?;
        self.log = log;
        self.commit_bounds = commit_bounds;
        self.solved = solved;
        self.last = resp.clone();
        Ok(resp)
    }

    fn solve_log(
        &self,
        log: &[NetworkEdit],
        sensitivities: &[SensRequest],
    ) -> Result<(Box<dyn SolvedState>, SolveResponse), EngineError> {
        let mut req = SolveRequest {
            formulation: self.formulation,
            branch_susceptance_formula: None,
            edits: fold(log),
            start: PowerFlowStart::Flat,
            constraints: self.constraints.clone(),
            limits: None,
            sensitivities: sensitivities.to_vec(),
        };
        apply_calculation_options(&mut req, &self.calculation_options)?;
        // Re-solve from a fresh clone of the base (the source of truth), then assemble the
        // response — including the requested sensitivity cells — from the committed state.
        let solved = solve_state(&self.input, &self.base, &req, &self.calculation_options)?;
        let mut resp = solved.assemble(&req)?;
        resp.diagnostics.extend(self.notices.iter().cloned());
        Ok((solved, resp))
    }

    /// Solve an independent replacement edit set against the original network.
    /// Only compact, source-bus metrics cross the worker boundary. The caller's
    /// operating point and edit log stay available, including after a failed trial.
    pub fn scenario_metrics(&self, edits: &[NetworkEdit]) -> Result<ScenarioMetrics, String> {
        validate_network_edits(&self.base, edits)?;
        if edits.is_empty() && self.log.is_empty() {
            return Ok(ScenarioMetrics::from_solution(
                &self.base,
                &self.last,
                self.objective_kind(),
                self.solved.solver_termination(),
            ));
        }
        let (state, response) = self.solve_log(edits, &[])?;
        Ok(ScenarioMetrics::from_solution(
            &self.base,
            &response,
            state.objective_kind(),
            state.solver_termination(),
        ))
    }

    /// Read one price, flow and dispatch column at the committed DC OPF
    /// point. Returns `None` for an unknown bus or an unsupported formulation.
    /// Use the column for estimates only when `response` is present.
    pub fn demand_sensitivity(&self, bus: usize) -> Result<Option<DemandSensitivity>, String> {
        let Some((model, sol)) = self.solved.dc_exact() else {
            return Ok(None);
        };
        if !self.solved.has_economic_objective() {
            return Ok(None);
        }
        DcKkt::demand_sensitivity(model, sol, bus).map_err(|err| err.to_string())
    }

    /// First-order prediction of applying `edits` at the committed point, for each
    /// `watched` operand, without re-solving. Builds the committed state's differentiable
    /// system **fresh** (never a cached factorization) and dots its `dz/dp` column with
    /// the edit step. The result is a local linearization (`local_only = true`); `commit`
    /// to confirm. Linearizes at the *last committed* state, not the base.
    pub fn preview(&self, edits: &[NetworkEdit], watched: &[Operand]) -> Result<Preview, String> {
        validate_network_edits(&self.base, edits)?;
        if !self.solved.has_economic_objective()
            && watched
                .iter()
                .any(|operand| matches!(operand, Operand::Price(_)))
        {
            return Err("price preview requires a network_generator_cost objective".to_owned());
        }
        // Group step magnitudes by the parameter each edit perturbs, keyed by the edited
        // element's key. A mixed edit set previews as the sum of the groups'
        // first-order terms (the linearization is additive across parameters). Groups
        // keep first-appearance order so errors and results are a function of the
        // request alone.
        let mut groups: Vec<(Parameter, HashMap<ElementKey, f64>)> = Vec::new();
        for e in edits {
            let p = e.parameter();
            let group = match groups.iter_mut().find(|(gp, _)| *gp == p) {
                Some((_, g)) => g,
                None => {
                    groups.push((p, HashMap::new()));
                    &mut groups.last_mut().expect("just pushed").1
                }
            };
            *group.entry(e.element_key().clone()).or_insert(0.0) += e.magnitude_mw();
        }

        // Dense element ids and uids per parameter axis, from the committed response's
        // ordering (the same order the sensitivity matrix reports).
        let bus_axis = response_bus_axis(&self.last);
        let branch_axis = response_branch_axis(&self.last);

        // An empty edit set previews as a zero demand step, preserving the demand-only
        // behavior (zero columns; objective delta 0 for OPF, None for power flow).
        if groups.is_empty() {
            groups.push((Parameter::Demand(Power::Active), HashMap::new()));
        }

        let resolved: Vec<(Parameter, Vec<usize>, Vec<f64>)> = groups
            .iter()
            .map(|(p, mag)| {
                let axis = match p.axis() {
                    Axis::Branch => &branch_axis,
                    _ => &bus_axis,
                };
                let (cols, col_mag) = dense_cols(axis, mag);
                (*p, cols, col_mag)
            })
            .collect();

        // Run each group's cells against one freshly built system, summing the per-operand
        // predictions elementwise: rows range over the operand axis, identical across
        // groups, so the merge is a plain vector add.
        let operands = self.solved.with_system(&mut |sys| {
            let mut merged: Option<Vec<PreviewColumn>> = None;
            for (parameter, cols, col_mag) in &resolved {
                let cols = preview_columns(sys, *parameter, cols, col_mag, watched)?;
                merged = Some(match merged.take() {
                    None => cols,
                    Some(acc) => merge_preview_columns(acc, cols)?,
                });
            }
            Ok(merged.unwrap_or_default())
        })?;

        // First-order objective change, summed across groups: balance marginal times
        // demand step, or negative limit marginal times a rating increase.
        // `None` when any group's dual vector is unavailable (power flow, or a formulation
        // without line shadow prices) — a partial sum would misreport the prediction.
        let mut objective_delta = Some(0.0);
        for (parameter, cols, col_mag) in &resolved {
            let contribution = match parameter {
                Parameter::LineLimit => self.solved.line_shadow_prices().map(|mu| {
                    -cols
                        .iter()
                        .zip(col_mag)
                        .map(|(&i, &m)| mu[i] * m)
                        .sum::<f64>()
                }),
                _ => self.solved.lmp().map(|lmp| {
                    cols.iter()
                        .zip(col_mag)
                        .map(|(&i, &m)| lmp[i] * m)
                        .sum::<f64>()
                }),
            };
            objective_delta = match (objective_delta, contribution) {
                (Some(acc), Some(x)) => Some(acc + x),
                _ => None,
            };
        }

        Ok(Preview {
            operands,
            objective_delta,
            local_only: true,
        })
    }

    /// First-order prediction for replacing the committed edit set with `target`.
    ///
    /// This accepts the same absolute edit state as [`replace_edits`](Study::replace_edits)
    /// while preserving [`preview`](Study::preview)'s semantics internally: it computes
    /// the incremental step from the current committed edits to `target`, then previews
    /// that step at the committed point.
    pub fn preview_replacement(
        &self,
        target: &[NetworkEdit],
        watched: &[Operand],
    ) -> Result<Preview, String> {
        validate_network_edits(&self.base, target)?;
        let step = replacement_step(&self.log, target);
        self.preview(&step, watched)
    }

    /// Run a bounded differentiable planning search over the committed
    /// operating point: the implicit gradient of the outer objective through
    /// the exact DC OPF KKT orders capacity trials whose every step is
    /// verified by an exact re-solve. Read only — the committed case,
    /// solution, edit log, and revision are untouched; the returned outcome
    /// carries the unapplied proposal and recorded search trace.
    pub fn plan(
        &self,
        spec: &crate::plan::CapacityPlanSpec,
    ) -> Result<crate::plan::CapacityPlanOutcome, String> {
        let Some((dc, solution)) = self.solved.dc_exact() else {
            return Err(format!(
                "planning requires the DC OPF formulation; this study solves {:?}",
                self.formulation
            ));
        };
        crate::plan::plan_capacity_from_exact(dc, solution, spec)
    }

    /// The number of committed edit batches. A study with no edits has zero.
    pub fn commits(&self) -> usize {
        self.commit_bounds.len()
    }

    /// Apply a geographic layer onto the base network: matched bus points land in
    /// `Bus.location`, matched routes in `Branch.route`. Locations are
    /// coordinate metadata the model never reads, so nothing re-solves; this keeps
    /// a live study's saved module consistent with the coordinates on screen
    /// (a save after this call carries them).
    pub fn apply_geo_layer(
        &mut self,
        layer: &powerio::geo::GeoLayer,
    ) -> powerio::geo::GeoApplyReport {
        self.base.apply_geo_layer(layer)
    }

    /// The current operating point as a network: a fresh clone of the base
    /// with the whole committed edit log applied.
    pub fn materialized_network(&self) -> Result<BalancedNetwork, String> {
        let mut net = self.base.clone();
        apply_network_edits(&mut net, &self.log)?;
        Ok(net)
    }

    /// Serialize the current operating point as a stored PowerIO module — a
    /// plain `pio-ir` document any PowerIO 0.12 reader understands, with no
    /// tellegen format around it. The value is the materialized balanced
    /// network; each committed edit rides along as one descriptive `Edit`
    /// history entry created by the internal `history::edit_entry` helper.
    /// History describes how the value came to be and is never interpreted as state: a
    /// reader gets the correct network without it, and reloading the module
    /// starts a fresh session at this operating point.
    pub fn save_module(&self) -> Result<String, String> {
        crate::validate_canonical_identity(&self.base)?;
        let net = self.materialized_network()?;
        let module = self.retained_module(PioValue::BalancedNetwork(net))?;
        crate::ir::serialize_module(&module).map_err(|e| e.to_string())
    }

    /// Save the exact problem definition without adding Study history to PowerIO.
    pub fn save_instance_module(&self) -> Result<String, String> {
        self.reject_constraints("saving the problem instance")?;
        let value = self.materialized_instance()?;
        crate::ir::serialize_module(&self.electrical_module(value)?)
    }

    pub(crate) fn materialized_instance(&self) -> Result<PioValue, String> {
        let network = self.materialized_network()?;
        let value = match &self.input {
            StudyInput::BalancedNetwork => match self.formulation {
                Problem::DcOpf => DcOpfInstance::from_network(network).map(PioValue::DcOpfInstance),
                Problem::AcPf => AcNetwork::infer_pf_instance(network).map(PioValue::AcPfInstance),
                #[cfg(feature = "conic")]
                Problem::Socwr => AcOpfInstance::from_network(network).map(PioValue::AcOpfInstance),
                _ => return Err("unsupported Study formulation".into()),
            },
            StudyInput::DcOpf(instance) => instance
                .clone()
                .with_network(network)
                .map(PioValue::DcOpfInstance),
            StudyInput::AcPf(instance) => {
                return edited_ac_pf_instance(instance, network, &self.log)
                    .map(PioValue::AcPfInstance);
            }
            #[cfg(feature = "conic")]
            StudyInput::AcOpf(instance) => instance
                .clone()
                .with_network(network)
                .map(PioValue::AcOpfInstance),
        }
        .map_err(|e| e.to_string())?;
        match value {
            PioValue::DcOpfInstance(instance) => self
                .configured_dc_instance(instance)
                .map(PioValue::DcOpfInstance),
            other => Ok(other),
        }
    }

    fn configured_dc_instance(&self, instance: DcOpfInstance) -> Result<DcOpfInstance, String> {
        if self.calculation_options.is_empty() {
            return Ok(instance);
        }
        let limits = crate::settings::dc_limits(&self.calculation_options)?;
        let mut model = DcNetwork::from_instance(&instance)?;
        let enforceable = crate::api::apply_limit_options(&mut model, &limits)?;
        let mut constraints = instance.constraints().clone();
        if !limits.angle_difference {
            constraints.angle_bounds = powerio_prob::ConstraintSelection::None;
        }
        if !matches!(limits.thermal, crate::ThermalLimits::All) {
            constraints.thermal_limits = powerio_prob::ConstraintSelection::Only(
                enforceable
                    .iter()
                    .enumerate()
                    .filter(|(_, active)| **active)
                    .map(|(i, _)| model.branch_identities[i].clone())
                    .collect(),
            );
        }
        Ok(instance.with_constraints(constraints))
    }

    /// Serialize the exact solution without embedding application Study semantics.
    pub fn save_exact_module(&self) -> Result<String, String> {
        self.reject_constraints("saving the solution")?;
        let producer = format!("tellegen {}", env!("CARGO_PKG_VERSION"));
        let value = match self.materialized_instance()? {
            PioValue::DcOpfInstance(instance) => {
                let (model, solution) = self.solved.dc_exact().ok_or("missing DC solution")?;
                PioValue::DcOpfSolution(crate::emit::emit_dc_opf_solution(
                    std::sync::Arc::new(instance),
                    model,
                    solution,
                    producer,
                )?)
            }
            PioValue::AcPfInstance(instance) => {
                let (model, solution) = self
                    .solved
                    .ac_exact()
                    .ok_or("missing AC power flow solution")?;
                PioValue::AcPfSolution(crate::emit::emit_ac_pf_solution(
                    std::sync::Arc::new(instance),
                    model,
                    solution,
                    producer,
                )?)
            }
            #[cfg(feature = "conic")]
            PioValue::AcOpfInstance(instance) => {
                let (model, solution) =
                    self.solved.socwr_exact().ok_or("missing SOCWR solution")?;
                PioValue::SocwrOpfSolution(crate::emit::emit_socwr_solution(
                    std::sync::Arc::new(instance),
                    model,
                    solution,
                    producer,
                )?)
            }
            _ => return Err("unsupported exact Study solution".into()),
        };
        self.serialize_solution(self.electrical_module(value)?)
    }

    // PowerIO reports convergence, but has no separate termination variant
    // for a solver's reduced tolerances. Carry that distinction as a warning
    // on the result. The network and problem instance are unaffected.
    fn serialize_solution(&self, mut module: PioModule<PioValue>) -> Result<String, String> {
        if let Some(note) = self
            .solution()
            .diagnostics
            .iter()
            .find(|d| d.code == crate::api::REDUCED_ACCURACY)
        {
            let code = powerio::DiagnosticCode::new(RESULT_ACCURACY).map_err(|e| e.to_string())?;
            module
                .add_diagnostic(powerio::Diagnostic::new(
                    code,
                    powerio::DiagnosticSeverity::Warning,
                    note.message.clone(),
                ))
                .map_err(|e| e.to_string())?;
        }
        crate::ir::serialize_module(&module)
    }

    /// Record the settings this Study was given, as the overrides of its
    /// calculation's engine defaults. A Study given no settings records none, so a
    /// legacy input does not acquire invented provenance. A typed DC OPF instance
    /// whose convention the options inherit (null) contributes that convention
    /// when it is not the legacy default: a network-valued save drops the
    /// instance, and the record is then the only place the choice survives.
    fn record_settings(&self, module: &mut PioModule<PioValue>) -> Result<(), String> {
        let mut options = self.calculation_options.clone();
        if let StudyInput::DcOpf(instance) = &self.input {
            if crate::settings::dc_formula(&options)?.is_none() {
                let formula = crate::DcFormula::try_from(instance.branch_susceptance_formula())?;
                if formula != crate::DcFormula::default() {
                    options.insert(
                        "branch_susceptance_formula".into(),
                        serde_json::to_value(formula).map_err(|e| e.to_string())?,
                    );
                }
            }
        }
        if options.is_empty() {
            return Ok(());
        }
        let record = crate::settings::record::write(self.formulation.into(), &options)?;
        module
            .insert_extension(crate::settings::record::EXTENSION, record)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    fn electrical_module(&self, value: PioValue) -> Result<PioModule<PioValue>, String> {
        let source = crate::ir::deserialize_module(&self.base_module_json)?;
        let mut module = source.map_value(|_| value).sever_source();
        module.sever_value_targets();
        self.record_settings(&mut module)?;
        Ok(module)
    }

    /// Serialize the committed result as a PowerIO solution module with the
    /// instance and electrical values used by the solve.
    pub fn save_solution_module(&self) -> Result<String, String> {
        self.reject_constraints("saving the solution")?;
        let Some((model, solution)) = self.solved.dc_exact() else {
            return self.save_exact_module();
        };
        let PioValue::DcOpfInstance(instance) = self.materialized_instance()? else {
            return Err("missing DC instance".into());
        };
        let exact = crate::emit::emit_dc_opf_solution(
            std::sync::Arc::new(instance),
            model,
            solution,
            format!("tellegen {}", env!("CARGO_PKG_VERSION")),
        )?;
        let module = self.retained_module(PioValue::DcOpfSolution(exact))?;
        self.serialize_solution(module)
    }

    fn retained_module(&self, value: PioValue) -> Result<PioModule<PioValue>, String> {
        let source_module =
            crate::ir::deserialize_module(&self.base_module_json).map_err(|e| e.to_string())?;
        let mut module = source_module.map_value(|_| value).sever_source();
        module.sever_value_targets();
        self.record_settings(&mut module)?;
        let mut used_ids: std::collections::BTreeSet<String> = module
            .history()
            .iter()
            .map(|entry| entry.id().as_str().to_owned())
            .collect();
        let mut next_id = module.history().len();
        for edit in &self.log {
            while used_ids.contains(&format!("tellegen-edit-{next_id}")) {
                next_id += 1;
            }
            let entry = crate::history::edit_entry(next_id, edit)?;
            used_ids.insert(entry.id().as_str().to_owned());
            module.add_history_entry(entry).map_err(|e| e.to_string())?;
            next_id += 1;
        }
        Ok(module)
    }

    /// Export the committed operating point to a grid exchange `format`
    /// (`matpower`, `psse`, ...). The returned diagnostics belong to this output
    /// operation. Parse diagnostics remain on the retained PowerIO module.
    pub fn export(&self, format: &str) -> Result<ExportedCase, String> {
        let balanced = self.materialized_network()?;
        let module = self.retained_module(PioValue::BalancedNetwork(balanced))?;
        emit_network(&module, format)
    }
}

/// Write a balanced operating point independently of the solver that produced
/// it. Preserve module history and remove source targets invalidated by edits.
/// A DC OPF solution already contains the committed network and its history.
/// Pass empty edits to export that network without another solve.
pub fn export_network_case(
    module_json: &str,
    edits: &Edits,
    format: &str,
) -> Result<ExportedCase, crate::EngineError> {
    export_network(module_json, edits, format, None)
}

/// Save an edited balanced network with the settings of an accepted
/// calculation. For a module with no accepted changes, use
/// [`export_network_case`] to retain its original settings verbatim.
pub fn export_network_case_with_settings(
    module_json: &str,
    edits: &Edits,
    format: &str,
    settings: &crate::settings::SettingsRequest,
) -> Result<ExportedCase, crate::EngineError> {
    if format != "pio-module" || settings.calculation == crate::settings::Calculation::McAcPf {
        return Err(crate::EngineError::new(
            crate::ErrorCode::InvalidRequest,
            "Calculation settings require a balanced PowerIO module",
        ));
    }
    export_network(module_json, edits, format, Some(settings))
}

/// A detached solution retains the input records, plus a warning when the
/// solver used reduced tolerances. That warning applies only to the result.
/// PowerIO keeps diagnostics across value changes, so copy the input records
/// explicitly in this case. Targets and source bytes have already been severed.
fn input_records(module: PioModule<PioValue>) -> Result<PioModule<PioValue>, powerio::Error> {
    if !module
        .diagnostics()
        .iter()
        .any(|d| d.code() == RESULT_ACCURACY)
    {
        return Ok(module);
    }
    let mut input = PioModule::new(()).with_producer(module.producer().clone());
    for source in module.sources() {
        input.add_source_descriptor(source.clone())?;
    }
    for diagnostic in module.diagnostics() {
        if diagnostic.code() != RESULT_ACCURACY {
            input.add_diagnostic(diagnostic.clone())?;
        }
    }
    for entry in module.history() {
        input.add_history_entry(entry.clone())?;
    }
    for (name, value) in module.extensions() {
        input.insert_extension(name, value.clone())?;
    }
    Ok(input.map_value(|_| module.into_value()))
}

fn export_network(
    module_json: &str,
    edits: &Edits,
    format: &str,
    settings: Option<&crate::settings::SettingsRequest>,
) -> Result<ExportedCase, crate::EngineError> {
    use crate::error::WithCode;
    let source = crate::ir::deserialize_module(module_json).code(crate::ErrorCode::InvalidInput)?;
    let from_solution = matches!(source.value(), PioValue::DcOpfSolution(_));
    let mut module = source
        .try_map_value(|value| {
            let net = match value {
                PioValue::BalancedNetwork(net) => net,
                PioValue::AcOpfInstance(instance) => instance.network().clone(),
                PioValue::DcOpfSolution(solution) => {
                    if !edits.deltas.is_empty() || !edits.rates.is_empty() || settings.is_some() {
                        return Err(crate::EngineError::new(
                            crate::ErrorCode::InvalidRequest,
                            "A DC OPF solution already includes its edits and settings",
                        ));
                    }
                    solution.network().clone()
                }
                _ => {
                    return Err(crate::EngineError::new(
                        crate::ErrorCode::Unsupported,
                        "Export requires a balanced network, AC OPF instance or DC OPF solution",
                    ))
                }
            };
            let net = if edits.deltas.is_empty() && edits.rates.is_empty() {
                net
            } else {
                crate::network_edit::edited_network(&net, edits)?
            };
            Ok(PioValue::BalancedNetwork(net))
        })?
        .sever_source();
    module.sever_value_targets();
    if from_solution {
        module = input_records(module).code(crate::ErrorCode::InvalidInput)?;
    }
    if let Some(settings) = settings {
        let resolved = crate::settings::resolve(settings).code(crate::ErrorCode::InvalidRequest)?;
        let record = crate::settings::record::write(resolved.calculation, &resolved.effective)
            .code(crate::ErrorCode::InvalidRequest)?;
        module
            .insert_extension(crate::settings::record::EXTENSION, record)
            .map_err(|e| e.to_string())
            .code(crate::ErrorCode::InvalidInput)?;
    }
    if format == "pio-module" {
        let text = crate::ir::serialize_module(&module).code(crate::ErrorCode::Internal)?;
        return Ok(ExportedCase {
            text,
            diagnostics: vec![],
            format: format.to_owned(),
            extension: "pio.json".into(),
        });
    }
    emit_network(&module, format).code(crate::ErrorCode::Unsupported)
}

fn emit_network(module: &PioModule<PioValue>, format: &str) -> Result<ExportedCase, String> {
    let format_info = powerio::resolve_format(format);
    let destination_name = format_info.and_then(|info| info.extension).map_or_else(
        || "case".to_owned(),
        |extension| format!("case.{extension}"),
    );
    let emitted = powerio::emit(
        module,
        format,
        powerio::Destination::memory(destination_name).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let diagnostics = emitted.diagnostics().to_vec();
    let powerio::EmittedOutput::Memory { mut artifacts } = emitted.into_output() else {
        return Err("PowerIO returned a path output for a memory destination".to_owned());
    };
    if artifacts.len() != 1 {
        return Err(format!(
            "PowerIO returned {} artifacts for a one file export",
            artifacts.len()
        ));
    }
    let artifact = artifacts.pop().expect("length checked");
    let artifact_name = artifact
        .name()
        .as_str()
        .rsplit('/')
        .next()
        .expect("artifact names are nonempty");
    let extension = artifact_name
        .strip_prefix("case.")
        .ok_or_else(|| format!("PowerIO returned the unexpected artifact name {artifact_name:?}"))?
        .to_owned();
    let text = String::from_utf8(artifact.into_bytes())
        .map_err(|_| "PowerIO returned a non-UTF-8 text export".to_owned())?;
    let normalized_format = format_info
        .map(|info| info.token.to_owned())
        .unwrap_or_else(|| format.to_ascii_lowercase());
    Ok(ExportedCase {
        diagnostics,
        text,
        format: normalized_format,
        extension,
    })
}

/// Validate every stateful edit against the canonical PowerIO payload before
/// commit or preview. Folding preserves zero-magnitude keys, so even a no-op
/// edit cannot use a display-only lowered row as a public target.
fn validate_network_edits(net: &BalancedNetwork, edits: &[NetworkEdit]) -> Result<(), String> {
    validate_canonical_edits(net, &fold(edits)).map_err(String::from)
}

/// A study state written to a target format: the serialized case text, this
/// output operation's diagnostics, and the format token and file extension.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ExportedCase {
    pub text: String,
    #[cfg_attr(
        feature = "schema",
        schemars(with = "Vec<std::collections::BTreeMap<String, serde_json::Value>>")
    )]
    pub diagnostics: Vec<powerio::Diagnostic>,
    pub format: String,
    pub extension: String,
}

impl std::fmt::Debug for Study {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The cached models are large; summarize rather than dump them.
        f.debug_struct("Study")
            .field("formulation", &self.formulation)
            .field("edits", &self.log.len())
            .finish_non_exhaustive()
    }
}

/// Compute the incremental edits that move from `current` to `target`, both treated as
/// absolute edit states. Every edit kind is additive, so the state is the pair of folded
/// delta maps and the step is their difference.
fn replacement_step(current: &[NetworkEdit], target: &[NetworkEdit]) -> Vec<NetworkEdit> {
    fn diff(
        current: HashMap<ElementKey, f64>,
        target: HashMap<ElementKey, f64>,
    ) -> BTreeMap<ElementKey, f64> {
        let mut diff: BTreeMap<ElementKey, f64> = target.into_iter().collect();
        for (key, mw) in current {
            *diff.entry(key).or_default() -= mw;
        }
        diff.retain(|_, mw| *mw != 0.0);
        diff
    }
    let current = fold(current);
    let target = fold(target);
    let mut step: Vec<NetworkEdit> = diff(current.deltas, target.deltas)
        .into_iter()
        .map(|(bus, p_mw)| NetworkEdit::AddLoad { bus, p_mw })
        .collect();
    step.extend(
        diff(current.rates, target.rates)
            .into_iter()
            .map(|(branch, delta_mw)| NetworkEdit::AdjustBranchRating { branch, delta_mw }),
    );
    step
}

/// One dense element axis of a committed solution: the original ids and the row
/// uids (where carried), both in dense order.
struct ResponseAxis {
    ids: Vec<usize>,
    uids: Vec<Option<String>>,
}

/// The dense bus axis of a committed solution, read off whichever per-bus block the
/// formulation populated (`lmp`/`vm`/`va`/`w`). The preview maps edited bus keys onto
/// these dense indices, so it must use the same order the committed sensitivity
/// matrix reports.
fn response_bus_axis(resp: &SolveResponse) -> ResponseAxis {
    let scalars = resp
        .lmp
        .as_deref()
        .or(resp.vm.as_deref())
        .or(resp.va.as_deref())
        .or(resp.w.as_deref());
    if let Some(s) = scalars {
        return ResponseAxis {
            ids: s.iter().map(|b| b.bus).collect(),
            uids: s.iter().map(|b| b.uid.clone()).collect(),
        };
    }
    if let Some(inj) = resp.injections.as_deref() {
        return ResponseAxis {
            ids: inj.iter().map(|b| b.bus).collect(),
            uids: inj.iter().map(|b| b.uid.clone()).collect(),
        };
    }
    ResponseAxis {
        ids: Vec::new(),
        uids: Vec::new(),
    }
}

/// The dense branch axis of a committed solution, read off the flows block — the
/// branch-axis counterpart of [`response_bus_axis`].
fn response_branch_axis(resp: &SolveResponse) -> ResponseAxis {
    match resp.flows.as_deref() {
        Some(flows) => ResponseAxis {
            ids: flows.iter().map(|f| f.branch).collect(),
            uids: flows.iter().map(|f| f.uid.clone()).collect(),
        },
        None => ResponseAxis {
            ids: Vec::new(),
            uids: Vec::new(),
        },
    }
}

/// Map edited element keys to dense indices with aligned magnitudes (MW), dropping
/// keys that are not in this case. The uid lookup is built only when a uid key is
/// present, so a numeric-id drag pays nothing for it.
fn dense_cols(axis: &ResponseAxis, mag: &HashMap<ElementKey, f64>) -> (Vec<usize>, Vec<f64>) {
    let idx: HashMap<usize, usize> = axis
        .ids
        .iter()
        .enumerate()
        .map(|(i, &id)| (id, i))
        .collect();
    let uid_idx: Option<HashMap<&str, usize>> = mag
        .keys()
        .any(|k| matches!(k, ElementKey::Uid(_)))
        .then(|| {
            axis.uids
                .iter()
                .enumerate()
                .filter_map(|(i, uid)| uid.as_deref().map(|u| (u, i)))
                .collect()
        });
    let mut dense_magnitudes = BTreeMap::<usize, f64>::new();
    for (key, &m) in mag {
        let dense = match key {
            ElementKey::Id(id) => usize::try_from(*id)
                .ok()
                .and_then(|id| idx.get(&id).copied()),
            ElementKey::Uid(uid) => uid_idx
                .as_ref()
                .and_then(|ix| ix.get(uid.as_str()).copied()),
        };
        if let Some(i) = dense {
            *dense_magnitudes.entry(i).or_default() += m;
        }
    }
    dense_magnitudes.into_iter().unzip()
}

/// Sum two per-operand prediction sets elementwise. The row axis is the operand's own
/// (identical across parameter groups), so the merge is positional; a group whose edits
/// named no known element carries empty values and defers to the other side.
fn merge_preview_columns(
    mut acc: Vec<PreviewColumn>,
    other: Vec<PreviewColumn>,
) -> Result<Vec<PreviewColumn>, String> {
    if acc.len() != other.len() {
        return Err("preview merge: operand count mismatch".into());
    }
    for (a, o) in acc.iter_mut().zip(other) {
        if a.values.is_empty() {
            *a = o;
            continue;
        }
        if o.values.is_empty() {
            continue;
        }
        if a.values.len() != o.values.len() {
            return Err("preview merge: operand row mismatch".into());
        }
        for (av, ov) in a.values.iter_mut().zip(o.values) {
            av.value += ov.value;
        }
    }
    Ok(acc)
}

/// For each watched operand, run the `parameter` sensitivity over the edited buses and dot
/// it with the edit step to get the predicted operand change (in served units).
fn preview_columns(
    sys: &dyn Differentiable,
    parameter: Parameter,
    cols: &[usize],
    col_mag: &[f64],
    watched: &[Operand],
) -> Result<Vec<PreviewColumn>, String> {
    if cols.is_empty() {
        // No (known) edited bus: every predicted change is zero.
        return Ok(watched
            .iter()
            .map(|&operand| PreviewColumn {
                operand,
                values: Vec::new(),
                units: String::new(),
            })
            .collect());
    }

    let reqs: Vec<SensRequest> = watched
        .iter()
        .map(|&operand| SensRequest {
            operand,
            parameter,
            indices: Some(cols.to_vec()),
            mode: Mode::Auto,
        })
        .collect();
    let mats = run_cells(sys, &reqs)?;

    Ok(watched
        .iter()
        .zip(mats)
        .map(|(&operand, m)| {
            // values[r][c] = d(operand_r)/d(parameter at cols[c]); the column order matches
            // col_mag, so the predicted change is the row dotted with the edit step.
            let values = m
                .values
                .iter()
                .zip(&m.rows)
                .map(|(row, meta)| PreviewValue {
                    element: meta.element,
                    index: meta.index,
                    value: row.iter().zip(col_mag).map(|(&x, &mw)| x * mw).sum(),
                })
                .collect();
            PreviewColumn {
                operand,
                values,
                units: operand_unit(&m.units),
            }
        })
        .collect())
}

/// The served unit of a predicted operand delta. The sensitivity is `(operand)/MW` or
/// `(operand)/MVA` (differentiated w.r.t. active demand or a thermal rating); the
/// predicted value is already multiplied by the MW step, so it carries the operand
/// unit — strip the denominator and parens.
fn operand_unit(ratio: &str) -> String {
    let s = ratio
        .strip_suffix("/MW")
        .or_else(|| ratio.strip_suffix("/MVA"))
        .unwrap_or(ratio)
        .trim();
    s.strip_prefix('(')
        .and_then(|inner| inner.strip_suffix(')'))
        .unwrap_or(s)
        .to_string()
}

fn apply_calculation_options(
    req: &mut SolveRequest,
    options: &crate::settings::Options,
) -> Result<(), String> {
    if options.is_empty() {
        return Ok(());
    }
    let resolved = crate::settings::resolve(
        &crate::settings::SettingsRequest::new(req.formulation.into())
            .with_overrides(options.clone()),
    )?;
    crate::settings::apply_balanced_settings(req, &resolved).map_err(String::from)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn module_json(network: BalancedNetwork) -> String {
        let module = PioModule::new(PioValue::BalancedNetwork(network));
        crate::ir::serialize_module(&module).expect("write module")
    }

    fn case3_network() -> BalancedNetwork {
        crate::model::parse_matpower(crate::model::CASE3).expect("parse")
    }

    fn case3_network_json() -> String {
        serde_json::to_string(&case3_network()).expect("network JSON")
    }

    fn case3_json() -> String {
        module_json(case3_network())
    }

    #[test]
    fn module_export_changes_only_the_accepted_calculation_record() {
        use crate::settings::{record::EXTENSION, Calculation, SettingsRequest};
        use serde_json::json;
        let mut input: Value = serde_json::from_str(&case3_json()).unwrap();
        let original = json!({"version":1, "calculation":"acpf", "overrides":{}});
        input["extensions"] = json!({
            EXTENSION: original,
            "example.sequence": {"id":9007199254740993u64},
        });
        let source = input.to_string();
        let edits = Edits::default();
        let saved = export_network_case(&source, &edits, "pio-module").unwrap();
        let value: Value = serde_json::from_str(&saved.text).unwrap();
        assert_eq!(value["extensions"][EXTENSION], original);
        let mut settings = SettingsRequest::new(Calculation::DcPf);
        settings.overrides.insert(
            "branch_susceptance_formula".into(),
            json!("series_susceptance"),
        );
        let saved =
            export_network_case_with_settings(&source, &edits, "pio-module", &settings).unwrap();
        let value: Value = serde_json::from_str(&saved.text).unwrap();
        assert_eq!(
            value["extensions"][EXTENSION],
            json!({
                "version":1, "calculation":"dcpf", "overrides":settings.overrides
            })
        );
        assert_eq!(
            value["extensions"]["example.sequence"]["id"],
            9007199254740993u64
        );
        assert!(export_network_case_with_settings(&source, &edits, "psse", &settings).is_err());
        settings.overrides.insert("invalid".into(), json!(true));
        assert!(
            export_network_case_with_settings(&source, &edits, "pio-module", &settings).is_err()
        );
    }

    #[test]
    fn dc_cost_dual_includes_polynomial_and_piecewise_cost_offsets() {
        let case = crate::model::CASE3
            .replace("0.11  5   0", "0.11  5   500")
            .replace("2 0 0 3 0.085 1.2 0", "1 0 0 2 0 7 100 207");
        let net = crate::model::parse_matpower(&case).unwrap();
        let study = Study::from_network(&net, Problem::DcOpf).unwrap();
        let (termination, dual_cost) = study.dc_cost_dual().unwrap();
        let cost = study.solution().objective.unwrap();
        assert_eq!(termination, ConicSolverTermination::Solved);
        assert!(cost > 507.0);
        assert!((dual_cost - cost).abs() < 1e-4, "{dual_cost} vs {cost}");
    }

    #[test]
    fn scenario_metrics_require_an_available_loading_and_count_isolated_load() {
        let mut net = crate::model::parse_matpower(crate::model::CASE3).unwrap();
        for branch in net.branches_mut() {
            branch.rate_a = f64::INFINITY;
        }
        let study = Study::from_network(&net, Problem::AcPf).unwrap();
        let metrics = study.scenario_metrics(&[]).unwrap();
        assert!(metrics.max_loading.is_none());
        assert_eq!(metrics.solver_termination, None);
        assert!(metrics.fully_served);
        let mut isolated = crate::model::parse_matpower(crate::model::CASE_ISLANDS).unwrap();
        isolated.buses_mut()[6].kind = powerio::BusType::Isolated;
        isolated.buses_mut()[7].kind = powerio::BusType::Isolated;
        let study = Study::from_network(&isolated, Problem::DcOpf).unwrap();
        let isolated_metrics = study.scenario_metrics(&[]).unwrap();
        assert!(!isolated_metrics.fully_served);
        assert_eq!(
            isolated_metrics.solver_termination,
            Some(ConicSolverTermination::Solved)
        );
        assert_eq!(
            ConicSolverTermination::from_optimal(false),
            ConicSolverTermination::AlmostSolved
        );
    }

    #[test]
    fn a_grid_with_an_hvdc_line_opens_solves_and_exports() {
        // A generated OpenStreetMap grid keeps its HVDC links in service. The
        // viewer opens it as a DC OPF Study and writes case files from it.
        let mut net = crate::model::parse_matpower(crate::model::CASE3).expect("parse");
        let mut line = powerio::Hvdc::new(powerio::BusId(3), powerio::BusId(2));
        line.pf = 10.0;
        line.pt = 10.0;
        net.hvdc_mut().push(line);
        let study = Study::from_network(&net, Problem::DcOpf).expect("study");
        assert!(matches!(
            study.solution().status,
            crate::api::SolveStatus::Optimal
        ));
        let exported = study.export("matpower").expect("export");
        assert!(exported.text.contains("mpc.dcline"), "{}", exported.text);
    }

    #[test]
    fn commit_matches_module_solve() {
        // A Study commit is the stateful face of the same driver: the response is
        // byte-identical to the stateless module solve at the same operating point.
        let net = case3_json();
        let mut s = Study::new(&net, Problem::DcOpf).expect("study");
        let resp = s
            .commit(&[NetworkEdit::AddLoad {
                bus: 2.into(),
                p_mw: 50.0,
            }])
            .expect("commit");
        let from_study = serde_json::to_string(&s.output(resp)).unwrap();
        let stateless = crate::solve_module_json(
            &net,
            r#"{"formulation":"dcopf","edits":{"deltas":{"2":50.0}}}"#,
        )
        .expect("module solve");
        assert_eq!(from_study, stateless);
    }

    #[test]
    fn commit_with_sensitivities_matches_module_solve() {
        // A commit that carries a Price/Demand cell returns the sensitivity column in the
        // same solve, byte-equal to the same stateless module request — so the
        // frontend never needs a second solve for the ∂LMP/∂d column.
        let net = case3_json();
        let mut s = Study::new(&net, Problem::DcOpf).expect("study");
        let resp = s
            .commit_with(
                &[NetworkEdit::AddLoad {
                    bus: 2.into(),
                    p_mw: 50.0,
                }],
                &[SensRequest {
                    operand: Operand::Price(Power::Active),
                    parameter: Parameter::Demand(Power::Active),
                    indices: Some(vec![1]),
                    mode: Mode::Auto,
                }],
            )
            .expect("commit_with");
        // The cell is present in the committed response (no second solve needed).
        assert_eq!(resp.sensitivities.len(), 1);
        let from_study = serde_json::to_string(&s.output(resp)).unwrap();
        let stateless = crate::solve_module_json(
            &net,
            r#"{"formulation":"dcopf","edits":{"deltas":{"2":50.0}},"sensitivities":[{"operand":{"Price":"Active"},"parameter":{"Demand":"Active"},"indices":[1]}]}"#,
        )
        .expect("module solve");
        assert_eq!(from_study, stateless);
    }

    #[test]
    fn feasibility_study_withholds_economic_previews() {
        let mut network = case3_network();
        for generator in network.generators_mut() {
            generator.cost = None;
        }
        let module = module_json(network);
        let study = Study::new(&module, Problem::DcOpf).expect("feasibility study");
        let edit = NetworkEdit::AddLoad {
            bus: 2.into(),
            p_mw: 1.0,
        };

        let price_error = study
            .preview(
                std::slice::from_ref(&edit),
                &[Operand::Price(Power::Active)],
            )
            .expect_err("a feasibility dual must not be exposed as a price");
        assert!(
            price_error.contains("network_generator_cost"),
            "{price_error}"
        );

        let preview = study.preview(&[edit], &[]).expect("physical preview");
        assert_eq!(preview.objective_delta, None);
    }

    /// CASE3 with explicit PowerIO row UIDs for keyed edit coverage.
    fn case3_with_uids_network() -> BalancedNetwork {
        let mut net = crate::model::parse_matpower(crate::model::CASE3).expect("parse");
        for (i, b) in net.buses_mut().iter_mut().enumerate() {
            b.uid = Some(format!("buses:{i}"));
        }
        for (i, br) in net.branches_mut().iter_mut().enumerate() {
            br.uid = Some(format!("branches:{i}"));
        }
        net
    }

    fn case3_with_uids_json() -> String {
        module_json(case3_with_uids_network())
    }

    #[test]
    fn uid_keyed_edits_commit_and_preview_like_id_keyed_edits() {
        // Bus id 2 is row 1 (`buses:1`): the same drag addressed by uid must commit
        // to the same operating point and preview the same first-order column.
        let net = case3_with_uids_json();
        let mut by_id = Study::new(&net, Problem::DcOpf).expect("study");
        let mut by_uid = Study::new(&net, Problem::DcOpf).expect("study");

        let id_edit = NetworkEdit::AddLoad {
            bus: 2.into(),
            p_mw: 50.0,
        };
        let uid_edit = NetworkEdit::AddLoad {
            bus: ElementKey::Uid("buses:1".into()),
            p_mw: 50.0,
        };

        let watched = [Operand::Price(Power::Active)];
        let p_id = by_id
            .preview(std::slice::from_ref(&id_edit), &watched)
            .expect("preview");
        let p_uid = by_uid
            .preview(std::slice::from_ref(&uid_edit), &watched)
            .expect("preview");
        assert_eq!(
            serde_json::to_string(&p_id).unwrap(),
            serde_json::to_string(&p_uid).unwrap()
        );

        let r_id = by_id.commit(&[id_edit]).unwrap();
        let r_uid = by_uid.commit(&[uid_edit]).unwrap();
        assert_eq!(
            serde_json::to_string(&r_id).unwrap(),
            serde_json::to_string(&r_uid).unwrap()
        );
    }

    #[test]
    fn unknown_uid_key_fails_commit_and_keeps_the_committed_point() {
        let net = case3_with_uids_json();
        let mut s = Study::new(&net, Problem::DcOpf).expect("study");
        let before = serde_json::to_string(s.solution()).unwrap();
        let err = s
            .commit(&[NetworkEdit::AddLoad {
                bus: ElementKey::Uid("buses:99".into()),
                p_mw: 10.0,
            }])
            .unwrap_err();
        assert!(
            err.contains(r#"unknown demand delta bus "buses:99""#),
            "got: {err}"
        );
        assert_eq!(before, serde_json::to_string(s.solution()).unwrap());
        assert!(s.edits().is_empty());
    }

    #[test]
    fn duplicate_uids_reject_before_a_study_is_constructed() {
        let mut net = crate::model::parse_matpower(crate::model::CASE3).expect("parse");
        net.buses_mut()[0].uid = Some("duplicate".into());
        net.buses_mut()[1].uid = Some("duplicate".into());
        let error = match Study::from_network(&net, Problem::DcOpf) {
            Ok(_) => panic!("duplicate base identity must reject"),
            Err(error) => error,
        };
        assert!(error.contains("duplicate bus uid"), "{error}");
    }

    #[test]
    fn an_explicit_duplicate_uid_rejects_construction() {
        // Two buses sharing a uid make edit keys ambiguous, so the session
        // refuses to construct rather than letting an ambiguous key land on
        // the wrong row later.
        let mut net = crate::model::parse_matpower(crate::model::CASE3).expect("parse");
        net.buses_mut()[0].uid = Some("buses:1".into());
        net.buses_mut()[1].uid = Some("buses:1".into());

        let error = Study::from_network(&net, Problem::DcOpf)
            .expect_err("a duplicate uid must reject the study");
        assert!(error.contains("duplicate bus uid"), "{error}");
    }

    #[test]
    fn study_rejects_display_only_three_winding_rows_before_they_enter_the_log() {
        let mut net = crate::model::parse_matpower(crate::model::CASE3).expect("parse");
        let mut windings = [1, 2, 3].map(|id| powerio::Winding::new(powerio::BusId(id)));
        for winding in &mut windings {
            winding.rate_a = net.base_mva();
        }
        let impedance = powerio::Impedance::new(0.02, 0.2, net.base_mva());
        net.transformers_3w_mut()
            .push(powerio::Transformer3W::new(windings, [impedance; 3]));
        let synthetic_bus = net.buses().iter().map(|bus| bus.id.0).max().unwrap() + 1;
        let synthetic_branch = net.branches().len() + 1;
        let mut study = Study::from_network(&net, Problem::DcOpf).expect("3W study");
        let before = serde_json::to_string(study.solution()).unwrap();

        let bus_error = study
            .commit(&[NetworkEdit::AddLoad {
                bus: (synthetic_bus as i64).into(),
                p_mw: 1.0,
            }])
            .unwrap_err();
        assert!(
            bus_error.contains("unknown demand delta bus"),
            "{bus_error}"
        );

        let branch_error = study
            .commit(&[NetworkEdit::AdjustBranchRating {
                branch: (synthetic_branch as i64).into(),
                delta_mw: 1.0,
            }])
            .unwrap_err();
        assert!(
            branch_error.contains("unknown rating delta branch"),
            "{branch_error}"
        );
        assert!(study.edits().is_empty());
        assert_eq!(before, serde_json::to_string(study.solution()).unwrap());
    }

    #[test]
    fn preview_and_commit_reject_rows_omitted_from_analysis() {
        let mut isolated = crate::model::parse_matpower(crate::model::CASE3).expect("parse");
        isolated.buses_mut()[2].kind = powerio::BusType::Isolated;
        let isolated_id = isolated.buses()[2].id.0 as i64;
        let mut study = Study::from_network(&isolated, Problem::DcOpf).expect("isolated study");
        let bus_edit = NetworkEdit::AddLoad {
            bus: isolated_id.into(),
            p_mw: 1.0,
        };
        let preview_error = study
            .preview(
                std::slice::from_ref(&bus_edit),
                &[Operand::Price(Power::Active)],
            )
            .expect_err("isolated preview must reject");
        assert!(preview_error.contains("not editable"), "{preview_error}");
        let commit_error = study
            .commit(&[bus_edit])
            .expect_err("isolated commit must reject");
        assert!(commit_error.contains("not editable"), "{commit_error}");

        let mut inactive = crate::model::parse_matpower(crate::model::CASE3).expect("parse");
        inactive.branches_mut()[0].in_service = false;
        let mut study = Study::from_network(&inactive, Problem::DcOpf).expect("inactive study");
        let branch_edit = NetworkEdit::AdjustBranchRating {
            branch: 1.into(),
            delta_mw: 1.0,
        };
        let preview_error = study
            .preview(
                std::slice::from_ref(&branch_edit),
                &[Operand::Price(Power::Active)],
            )
            .expect_err("inactive preview must reject");
        assert!(preview_error.contains("not editable"), "{preview_error}");
        let commit_error = study
            .commit(&[branch_edit])
            .expect_err("inactive commit must reject");
        assert!(commit_error.contains("not editable"), "{commit_error}");
    }

    #[test]
    fn edits_accumulate_across_commits() {
        let net = case3_json();
        let mut a = Study::new(&net, Problem::DcOpf).unwrap();
        a.commit(&[NetworkEdit::AddLoad {
            bus: 2.into(),
            p_mw: 30.0,
        }])
        .unwrap();
        let two = a
            .commit(&[NetworkEdit::AddLoad {
                bus: 2.into(),
                p_mw: 20.0,
            }])
            .unwrap();
        assert_eq!(a.edits().len(), 2);
        // Two commits of +30 then +20 reach the same point as one +50.
        let mut b = Study::new(&net, Problem::DcOpf).unwrap();
        let once = b
            .commit(&[NetworkEdit::AddLoad {
                bus: 2.into(),
                p_mw: 50.0,
            }])
            .unwrap();
        assert_eq!(
            serde_json::to_string(&two).unwrap(),
            serde_json::to_string(&once).unwrap()
        );
    }

    #[test]
    fn replace_edits_sets_absolute_operating_point() {
        let net = case3_json();
        let mut s = Study::new(&net, Problem::DcOpf).unwrap();
        s.commit(&[NetworkEdit::AddLoad {
            bus: 2.into(),
            p_mw: 30.0,
        }])
        .unwrap();
        let replaced = s
            .replace_edits(&[NetworkEdit::AddLoad {
                bus: 2.into(),
                p_mw: 50.0,
            }])
            .unwrap();

        let stateless = crate::solve_module_json(
            &net,
            r#"{"formulation":"dcopf","edits":{"deltas":{"2":50.0}}}"#,
        )
        .expect("module solve");
        assert_eq!(
            serde_json::to_string(&s.output(replaced)).unwrap(),
            stateless
        );
        assert_eq!(s.edits().len(), 1);
    }

    #[test]
    fn replace_edits_can_reset_to_base() {
        let net = case3_json();
        let mut s = Study::new(&net, Problem::DcOpf).unwrap();
        s.commit(&[NetworkEdit::AddLoad {
            bus: 2.into(),
            p_mw: 30.0,
        }])
        .unwrap();
        let reset = s.replace_edits(&[]).unwrap();
        let base =
            crate::solve_module_json(&net, r#"{"formulation":"dcopf"}"#).expect("solve module");
        assert_eq!(serde_json::to_string(&s.output(reset)).unwrap(), base);
        assert!(s.edits().is_empty());
    }

    #[test]
    fn failed_replace_keeps_last_committed_point() {
        let net = case3_json();
        let mut s = Study::new(&net, Problem::DcOpf).unwrap();
        s.replace_edits(&[NetworkEdit::AddLoad {
            bus: 2.into(),
            p_mw: 30.0,
        }])
        .unwrap();
        let committed = serde_json::to_string(s.solution()).unwrap();

        let err = s
            .replace_edits(&[NetworkEdit::AddLoad {
                bus: 2.into(),
                p_mw: 1_000_000.0,
            }])
            .unwrap_err();
        assert!(!err.is_empty());
        assert_eq!(s.edits().len(), 1);
        assert_eq!(serde_json::to_string(s.solution()).unwrap(), committed);
    }

    #[test]
    fn preview_replacement_uses_delta_from_committed_point() {
        let net = case3_json();
        let mut absolute = Study::new(&net, Problem::DcOpf).unwrap();
        absolute
            .replace_edits(&[NetworkEdit::AddLoad {
                bus: 2.into(),
                p_mw: 30.0,
            }])
            .unwrap();
        let toward_fifty = absolute
            .preview_replacement(
                &[NetworkEdit::AddLoad {
                    bus: 2.into(),
                    p_mw: 50.0,
                }],
                &[Operand::Price(Power::Active)],
            )
            .unwrap();

        let mut incremental = Study::new(&net, Problem::DcOpf).unwrap();
        incremental
            .replace_edits(&[NetworkEdit::AddLoad {
                bus: 2.into(),
                p_mw: 30.0,
            }])
            .unwrap();
        let plus_twenty = incremental
            .preview(
                &[NetworkEdit::AddLoad {
                    bus: 2.into(),
                    p_mw: 20.0,
                }],
                &[Operand::Price(Power::Active)],
            )
            .unwrap();

        assert_eq!(
            serde_json::to_string(&toward_fifty).unwrap(),
            serde_json::to_string(&plus_twenty).unwrap()
        );
    }

    #[test]
    fn preview_is_first_order_accurate_for_a_small_step() {
        // The preview at the committed (base) point predicts the LMP change of a small
        // demand step; the DC OPF QP is smooth, so first order ≈ the exact commit.
        let net = case3_json();
        let study = Study::new(&net, Problem::DcOpf).unwrap();
        let step = 1.0_f64; // MW
        let prev = study
            .preview(
                &[NetworkEdit::AddLoad {
                    bus: 2.into(),
                    p_mw: step,
                }],
                &[Operand::Price(Power::Active)],
            )
            .unwrap();
        assert!(prev.local_only);
        assert_eq!(prev.operands.len(), 1);
        assert_eq!(prev.operands[0].units, "objective_unit/MW");

        let base: Value =
            serde_json::from_str(&serde_json::to_string(study.solution()).unwrap()).unwrap();
        let mut committed_study = Study::new(&net, Problem::DcOpf).unwrap();
        let committed = committed_study
            .commit(&[NetworkEdit::AddLoad {
                bus: 2.into(),
                p_mw: step,
            }])
            .unwrap();
        let committed_json: Value =
            serde_json::from_str(&serde_json::to_string(&committed).unwrap()).unwrap();

        // Compare predicted ΔLMP to the exact ΔLMP bus by bus.
        for col in &prev.operands[0].values {
            let bus = match col.element {
                ElementId::Bus(b) => b,
                _ => panic!("price operand should be bus-keyed"),
            };
            let base_lmp = lmp_at(&base, bus);
            let new_lmp = lmp_at(&committed_json, bus);
            let exact = new_lmp - base_lmp;
            assert!(
                (col.value - exact).abs() < 1e-3,
                "bus {bus}: predicted Δlmp {} vs exact {exact}",
                col.value
            );
        }
        // Adding load raises system cost: the objective gradient is positive.
        assert!(prev.objective_delta.unwrap() > 0.0);
    }

    #[test]
    fn commit_with_rating_edit_matches_module_solve() {
        let net = case3_json();
        let mut s = Study::new(&net, Problem::DcOpf).expect("study");
        let resp = s
            .commit(&[NetworkEdit::AdjustBranchRating {
                branch: 3.into(),
                delta_mw: -210.0,
            }])
            .expect("commit");
        let stateless = crate::solve_module_json(
            &net,
            r#"{"formulation":"dcopf","edits":{"rates":{"3":-210.0}}}"#,
        )
        .expect("module solve");
        assert_eq!(serde_json::to_string(&s.output(resp)).unwrap(), stateless);
    }

    #[test]
    fn rating_preview_is_first_order_accurate_on_a_binding_line() {
        // Congest the bus2-bus3 line through the rating edit itself (250 -> 40 MW,
        // the same operating point as sens/dc.rs's congested_case3), then preview a
        // further 1 MW tightening against the exact re-solve.
        let net = case3_json();
        let mut study = Study::new(&net, Problem::DcOpf).unwrap();
        study
            .replace_edits(&[NetworkEdit::AdjustBranchRating {
                branch: 3.into(),
                delta_mw: -210.0,
            }])
            .unwrap();

        let step = -1.0_f64; // MW
        let prev = study
            .preview(
                &[NetworkEdit::AdjustBranchRating {
                    branch: 3.into(),
                    delta_mw: step,
                }],
                &[Operand::Price(Power::Active)],
            )
            .unwrap();
        assert_eq!(prev.operands.len(), 1);
        assert_eq!(prev.operands[0].units, "objective_unit/MW");

        let committed: Value =
            serde_json::from_str(&serde_json::to_string(study.solution()).unwrap()).unwrap();
        let mut exact_study = Study::new(&net, Problem::DcOpf).unwrap();
        let exact = exact_study
            .replace_edits(&[NetworkEdit::AdjustBranchRating {
                branch: 3.into(),
                delta_mw: -210.0 + step,
            }])
            .unwrap();
        let exact_json: Value =
            serde_json::from_str(&serde_json::to_string(&exact).unwrap()).unwrap();

        let mut moved = 0.0_f64;
        for col in &prev.operands[0].values {
            let bus = match col.element {
                ElementId::Bus(b) => b,
                _ => panic!("price operand should be bus-keyed"),
            };
            let exact_delta = lmp_at(&exact_json, bus) - lmp_at(&committed, bus);
            assert!(
                (col.value - exact_delta).abs() < 1e-3,
                "bus {bus}: predicted Δlmp {} vs exact {exact_delta}",
                col.value
            );
            moved = moved.max(col.value.abs());
        }
        // The binding line's rating must actually move prices, so this is a real
        // validation rather than a trivial 0 == 0.
        assert!(
            moved > 1e-5,
            "rating preview at binding line is trivial: {moved}"
        );

        // Tightening a binding limit raises cost, and the gradient objective agrees
        // with the exact re-solve to first order.
        let pred_obj = prev.objective_delta.expect("dc opf has an objective");
        let exact_obj =
            exact_json["objective"].as_f64().unwrap() - committed["objective"].as_f64().unwrap();
        assert!(
            pred_obj > 0.0,
            "tightening a binding limit should raise cost"
        );
        assert!(
            (pred_obj - exact_obj).abs() <= 0.15 * exact_obj.abs() + 1e-9,
            "objective gradient {pred_obj} vs exact {exact_obj}"
        );
    }

    #[test]
    fn rating_preview_on_a_non_binding_line_is_zero() {
        // Uncongested base: no line binds, so the rating column and its objective
        // gradient are exactly zero.
        let net = case3_json();
        let study = Study::new(&net, Problem::DcOpf).unwrap();
        let prev = study
            .preview(
                &[NetworkEdit::AdjustBranchRating {
                    branch: 3.into(),
                    delta_mw: -10.0,
                }],
                &[Operand::Price(Power::Active)],
            )
            .unwrap();
        for v in &prev.operands[0].values {
            assert!(v.value.abs() < 1e-9, "expected zero, got {}", v.value);
        }
        assert!(prev.objective_delta.unwrap().abs() < 1e-9);
    }

    #[test]
    fn save_replays_partial_and_full_reversals_at_a_net_exporting_bus() {
        let mut source = case3_network();
        source.buses_mut()[2].uid = Some("exporter".into());
        source
            .loads_mut()
            .push(powerio::Load::new(powerio::BusId(3), -40.0, 7.0));
        for net in [source.clone(), source.to_normalized().unwrap()] {
            let scale = net.per_unit_base() / net.base_mva();
            let mut study = Study::from_network(&net, Problem::DcOpf).unwrap();
            let by_uid = ElementKey::Uid("exporter".into());
            for (key, change, added) in [
                (3.into(), 30.0, 30.0),
                (by_uid, -10.0, 20.0),
                (3.into(), -20.0, 0.0),
            ] {
                study
                    .commit(&[NetworkEdit::AddLoad {
                        bus: key,
                        p_mw: change,
                    }])
                    .unwrap();
                let saved = study.materialized_network().unwrap();
                let loads: Vec<_> = saved.loads().iter().filter(|l| l.bus.0 == 3).collect();
                assert_eq!((loads[0].p, loads[0].q), (-40.0 * scale, 7.0 * scale));
                assert_eq!(loads.len(), if added > 0.0 { 2 } else { 1 });
                if added > 0.0 {
                    assert_eq!((loads[1].p, loads[1].q), (added * scale, 0.0));
                }
                let reopened =
                    Study::new(&study.save_instance_module().unwrap(), Problem::DcOpf).unwrap();
                assert!(
                    (reopened.solution().objective.unwrap() - study.solution().objective.unwrap())
                        .abs()
                        < 1e-6
                );
            }
            study.replace_edits(&[]).unwrap();
            assert!(study.edits().is_empty());
            assert_eq!(study.materialized_network().unwrap().loads(), net.loads());
        }
    }

    #[test]
    fn normalized_ac_pf_save_preserves_edited_pq_and_pv_injections_and_controls() {
        let net = case3_network().to_normalized().unwrap();
        let pf =
            AcPfInstance::from_network_with_hvdc(net, powerio_tx::HvdcTreatment::Ignore).unwrap();
        let before = pf.specifications().to_vec();
        let module =
            crate::ir::serialize_module(&PioModule::new(PioValue::AcPfInstance(pf))).unwrap();
        let mut study = Study::new(&module, Problem::AcPf).unwrap();
        let edits = [(2, 3.0), (3, 10.0)].map(|(bus, p_mw)| NetworkEdit::AddLoad {
            bus: bus.into(),
            p_mw,
        });
        study.commit(&edits).unwrap();
        let saved = study.save_instance_module().unwrap();
        let PioValue::AcPfInstance(pf) =
            crate::ir::deserialize_module(&saved).unwrap().into_value()
        else {
            panic!("saved AC PF instance");
        };
        assert_eq!(pf.hvdc_treatment(), powerio_tx::HvdcTreatment::Ignore);
        let mut expected = before;
        let powerio::AcBusSpecification::Pq { p, .. } = &mut expected[1] else {
            panic!("PQ bus");
        };
        *p -= 0.03;
        let powerio::AcBusSpecification::Pv { p, .. } = &mut expected[2] else {
            panic!("PV bus");
        };
        *p -= 0.10;
        assert_eq!(pf.specifications(), &expected);
        let reopened = Study::new(&saved, Problem::AcPf).unwrap();
        for (online, replayed) in study
            .solution()
            .vm
            .as_ref()
            .unwrap()
            .iter()
            .zip(reopened.solution().vm.as_ref().unwrap())
        {
            assert_eq!(online.bus, replayed.bus);
            assert!((online.value - replayed.value).abs() < 1e-9);
        }
    }

    #[test]
    fn mixed_demand_and_rating_edits_fold_reset_and_preview() {
        let net = case3_json();
        let mut s = Study::new(&net, Problem::DcOpf).unwrap();
        let resp = s
            .commit(&[
                NetworkEdit::AddLoad {
                    bus: 2.into(),
                    p_mw: 20.0,
                },
                NetworkEdit::AdjustBranchRating {
                    branch: 3.into(),
                    delta_mw: -210.0,
                },
            ])
            .unwrap();
        let stateless = crate::solve_module_json(
            &net,
            r#"{"formulation":"dcopf","edits":{"deltas":{"2":20.0},"rates":{"3":-210.0}}}"#,
        )
        .unwrap();
        assert_eq!(serde_json::to_string(&s.output(resp)).unwrap(), stateless);

        // A mixed preview is the sum of the groups' first-order terms (this used to
        // error on mixed edit kinds, which replacement_step now legitimately emits).
        let prev = s
            .preview(
                &[
                    NetworkEdit::AddLoad {
                        bus: 2.into(),
                        p_mw: 1.0,
                    },
                    NetworkEdit::AdjustBranchRating {
                        branch: 3.into(),
                        delta_mw: -1.0,
                    },
                ],
                &[Operand::Price(Power::Active)],
            )
            .unwrap();
        assert_eq!(prev.operands.len(), 1);
        assert!(!prev.operands[0].values.is_empty());
        assert!(prev.objective_delta.is_some());

        // Resetting a mixed log reconstructs the base solve (replacement_step emits
        // both edit kinds).
        let reset = s.replace_edits(&[]).unwrap();
        let base = crate::solve_module_json(&net, r#"{"formulation":"dcopf"}"#).unwrap();
        assert_eq!(serde_json::to_string(&s.output(reset)).unwrap(), base);
        assert!(s.edits().is_empty());
    }

    #[test]
    fn rating_edit_validation_errors() {
        let net = case3_json();
        let mut s = Study::new(&net, Problem::DcOpf).unwrap();
        let err = s
            .commit(&[NetworkEdit::AdjustBranchRating {
                branch: 99.into(),
                delta_mw: -10.0,
            }])
            .unwrap_err();
        assert!(err.contains("unknown rating delta branch 99"), "got: {err}");
        let err = s
            .commit(&[NetworkEdit::AdjustBranchRating {
                branch: 3.into(),
                delta_mw: -250.0,
            }])
            .unwrap_err();
        assert!(
            err.contains("would make the line limit non-positive"),
            "got: {err}"
        );
    }

    #[cfg(feature = "sensitivity")]
    #[test]
    fn acpf_rejects_rating_edits() {
        let net = case3_json();
        let mut s = Study::new(&net, Problem::AcPf).expect("acpf study");
        let err = s
            .commit(&[NetworkEdit::AdjustBranchRating {
                branch: 3.into(),
                delta_mw: -10.0,
            }])
            .unwrap_err();
        assert!(
            err.contains("branch rating edits are not supported by acpf"),
            "got: {err}"
        );
    }

    #[cfg(feature = "conic")]
    #[test]
    fn socwr_commit_with_rating_edit_matches_module_solve() {
        let net = case3_json();
        let mut s = Study::new(&net, Problem::Socwr).expect("socwr study");
        let resp = s
            .commit(&[NetworkEdit::AdjustBranchRating {
                branch: 3.into(),
                delta_mw: -210.0,
            }])
            .expect("commit");
        let stateless = crate::solve_module_json(
            &net,
            r#"{"formulation":"socwr","edits":{"rates":{"3":-210.0}}}"#,
        )
        .expect("module solve");
        assert_eq!(serde_json::to_string(&s.output(resp)).unwrap(), stateless);
    }

    #[test]
    fn preview_without_an_edit_is_zero() {
        let net = case3_json();
        let study = Study::new(&net, Problem::DcOpf).unwrap();
        let prev = study
            .preview(&[], &[Operand::Price(Power::Active)])
            .unwrap();
        assert_eq!(prev.objective_delta, Some(0.0));
        assert!(prev.operands[0].values.is_empty());
    }

    #[test]
    fn preview_works_for_ac_pf_study() {
        // An AC power flow study has no objective, so the preview's objective_delta is
        // None, but the watched voltage operand still gets a finite first-order column.
        let net = case3_json();
        let study = Study::new(&net, Problem::AcPf).expect("acpf study");
        let prev = study
            .preview(
                &[NetworkEdit::AddLoad {
                    bus: 2.into(),
                    p_mw: 1.0,
                }],
                &[Operand::Voltage(crate::sens::VoltageKind::Magnitude)],
            )
            .expect("acpf preview");
        assert!(prev.local_only);
        assert!(
            prev.objective_delta.is_none(),
            "power flow has no objective"
        );
        assert_eq!(prev.operands.len(), 1);
        assert_eq!(prev.operands[0].units, "pu");
        for v in &prev.operands[0].values {
            assert!(v.value.is_finite());
        }
    }

    #[cfg(feature = "conic")]
    #[test]
    fn socwr_study_constructs_and_commits() {
        // A SOCWR study is constructible and commits successfully through the boxed state
        // (the conic KKT builds on the stack in with_system / socwr_assemble), and the
        // commit is byte-equal to the same stateless module request.
        let net = case3_json();
        let mut s = Study::new(&net, Problem::Socwr).expect("socwr study");
        assert_eq!(s.formulation(), Problem::Socwr);
        let resp = s
            .commit(&[NetworkEdit::AddLoad {
                bus: 2.into(),
                p_mw: 10.0,
            }])
            .expect("socwr commit");
        assert!(resp.w.is_some(), "socwr reports w");
        let from_study = serde_json::to_string(&s.output(resp)).unwrap();
        let stateless = crate::solve_module_json(
            &net,
            r#"{"formulation":"socwr","edits":{"deltas":{"2":10.0}}}"#,
        )
        .expect("module solve");
        assert_eq!(from_study, stateless);
    }

    #[cfg(not(feature = "conic"))]
    #[test]
    fn study_rejects_unbuilt_formulation() {
        // Without the conic feature SOCWR is not in this build.
        let err = Study::new(&case3_json(), Problem::Socwr).unwrap_err();
        assert!(err.contains("cannot start a Socwr Study"), "got: {err}");
    }

    fn lmp_at(v: &Value, bus: usize) -> f64 {
        v["lmp"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["bus"].as_u64() == Some(bus as u64))
            .map(|e| e["value"].as_f64().unwrap())
            .unwrap_or_else(|| panic!("no lmp for bus {bus}"))
    }

    // -----------------------------------------------------------------------
    // Module save / export
    // -----------------------------------------------------------------------

    #[test]
    fn study_rejects_bare_model_json() {
        let error = Study::new(&case3_network_json(), Problem::DcOpf)
            .expect_err("a Study requires a retained PowerIO module");
        assert!(!error.is_empty());
    }

    fn dcopf_objective(network: &BalancedNetwork) -> f64 {
        let module = module_json(network.clone());
        let out = crate::solve_module_json(&module, r#"{"formulation":"dcopf"}"#).unwrap();
        let v: Value = serde_json::from_str(&out).unwrap();
        v["objective"].as_f64().unwrap()
    }

    #[test]
    fn save_module_writes_the_materialized_network_with_edit_history() {
        // A demand edit and a rating edit save as one stored PowerIO module:
        // the value is the edited network, the retained producer stays intact, and each
        // committed edit is one descriptive Edit history entry. No tellegen
        // format wraps the module.
        let net = case3_with_uids_json();
        let mut s = Study::new(&net, Problem::DcOpf).unwrap();
        s.commit(&[
            NetworkEdit::AddLoad {
                bus: ElementKey::Uid("buses:1".into()),
                p_mw: 20.0,
            },
            NetworkEdit::AdjustBranchRating {
                branch: ElementKey::Uid("branches:2".into()),
                delta_mw: -210.0,
            },
        ])
        .unwrap();

        let text = s.save_module().unwrap();
        // A detached copy can export the same network, including both edits,
        // directly from the saved result. Never apply those changes twice.
        let result = s.save_solution_module().unwrap();
        for format in ["pio-module", "matpower"] {
            let saved = export_network_case(&result, &Edits::default(), format).unwrap();
            if format == "pio-module" {
                assert_eq!(saved.text, text);
            } else {
                assert_eq!(saved.text, s.export(format).unwrap().text);
            }
        }
        let mut extra = Edits::default();
        extra.deltas.insert(ElementKey::Uid("buses:1".into()), 20.);
        assert!(export_network_case(&result, &extra, "pio-module").is_err());
        let value: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["schema"], "pio-ir");
        assert_eq!(value["version"], serde_json::json!(powerio::IR_VERSION));
        assert_eq!(value["value"]["type"], "powerio.BalancedNetwork");
        assert_eq!(value["producer"]["name"], "powerio");
        let history = value["history"].as_array().unwrap();
        assert_eq!(history.len(), 2);
        assert_eq!(history[0]["kind"], "edit");
        assert_eq!(history[0]["name"], "tellegen.add_load");
        assert_eq!(history[0]["parameters"]["bus"], "buses:1");
        assert_eq!(history[0]["parameters"]["p_mw"], 20.0);
        assert_eq!(history[1]["name"], "tellegen.adjust_branch_rating");
        assert_eq!(history[1]["parameters"]["delta_mw"], -210.0);
    }

    #[test]
    fn reduced_accuracy_follows_the_result_but_not_the_inputs() {
        // Control the termination flag directly, independent of roundoff
        // in any particular solver build.
        let mut study = Study::new(&case3_json(), Problem::DcOpf).unwrap();
        let (dc, sol) = study.solved.dc_exact().unwrap();
        let mut reduced = sol.clone();
        reduced.optimal = false;
        let response = crate::api::dc_opf_assemble(dc, &reduced, &SolveRequest::default()).unwrap();
        assert!(response
            .diagnostics
            .iter()
            .any(|d| d.code == "reduced_accuracy"));
        study.last = response;

        const CODE: &str = "PARTNER.TELLEGEN.REDUCED_ACCURACY";
        let solution = study.save_solution_module().unwrap();
        assert!(solution.contains(CODE));
        let detached = export_network_case(&solution, &Edits::default(), "pio-module").unwrap();
        assert_eq!(detached.text, study.save_module().unwrap());
        let reopened = Study::new(&detached.text, Problem::DcOpf).unwrap();
        assert!(!reopened.save_solution_module().unwrap().contains(CODE));
        assert!(study.save_exact_module().unwrap().contains(CODE));
        assert!(!study.save_instance_module().unwrap().contains(CODE));
        assert!(!study.save_module().unwrap().contains(CODE));
        study
            .commit(&[NetworkEdit::AddLoad {
                bus: 2.into(),
                p_mw: 1.,
            }])
            .unwrap();
        assert!(!study.save_solution_module().unwrap().contains(CODE));
    }

    #[test]
    fn save_solution_module_embeds_the_amended_instance_that_was_solved() {
        let mut study = Study::new(&case3_json(), Problem::DcOpf).unwrap();
        let committed = study
            .commit(&[NetworkEdit::AddLoad {
                bus: 2.into(),
                p_mw: 25.0,
            }])
            .unwrap();

        let module = crate::ir::deserialize_module(&study.save_solution_module().unwrap()).unwrap();
        let PioValue::DcOpfSolution(solution) = module.into_value() else {
            panic!("saved value is not a DC OPF solution");
        };
        let amended_load: f64 = solution
            .instance()
            .network()
            .loads()
            .iter()
            .filter(|load| load.in_service && load.bus.0 == 2)
            .map(|load| load.p)
            .sum();
        let base_load: f64 = case3_network()
            .loads()
            .iter()
            .filter(|load| load.in_service && load.bus.0 == 2)
            .map(|load| load.p)
            .sum();
        assert!((amended_load - base_load - 25.0).abs() < 1e-9);
        assert_eq!(solution.objective(), committed.objective.unwrap());
    }

    #[test]
    fn save_module_retains_existing_module_records_and_uses_unique_history_ids() {
        use powerio::{
            Diagnostic, DiagnosticCode, DiagnosticSeverity, HistoryEntry, HistoryId, HistoryKind,
        };

        let network = case3_with_uids_network();
        let producer = powerio::Producer::new("source-tool", "1.2.3").unwrap();
        let mut module = PioModule::new(network).with_producer(producer);
        module
            .insert_extension("org.example.keep", serde_json::json!({"answer": 42}))
            .unwrap();
        module
            .add_history_entry(
                HistoryEntry::new(
                    HistoryId::new("tellegen-edit-1").unwrap(),
                    HistoryKind::Parse,
                    "source-tool.parse",
                )
                .unwrap(),
            )
            .unwrap();
        module
            .add_diagnostic(
                Diagnostic::new(
                    DiagnosticCode::new("READ.TEST.NOTE").unwrap(),
                    DiagnosticSeverity::Warning,
                    "retained finding",
                )
                .with_target("/loads/0/p")
                .unwrap(),
            )
            .unwrap();

        // Exercise obsolete source linkage through the public stored module
        // boundary. SourceMapEntry is intentionally not required from a
        // component crate merely to consume a module through the facade.
        let dynamic = module.map_value(PioValue::BalancedNetwork);
        let mut stored: Value = serde_json::from_str(
            &crate::ir::serialize_module(&dynamic).expect("write source module"),
        )
        .expect("stored JSON");
        stored["source_map"] = serde_json::json!([{
            "target": "/loads/0/p",
            "relation": "synthetic"
        }]);
        let module =
            crate::ir::deserialize_module(&serde_json::to_string(&stored).expect("stored JSON"))
                .expect("read source module");
        let module = crate::ir::balanced_module(module).expect("typed source module");

        let mut study = Study::from_module(module, Problem::DcOpf).unwrap();
        let exported = study.export("matpower").unwrap();
        assert!(
            exported
                .diagnostics
                .iter()
                .all(|diagnostic| diagnostic.code() != "READ.TEST.NOTE"),
            "parse diagnostics stay on the module instead of becoming output diagnostics"
        );
        study
            .commit(&[NetworkEdit::AddLoad {
                bus: 2.into(),
                p_mw: 5.0,
            }])
            .unwrap();

        let saved = crate::ir::deserialize_module(&study.save_module().unwrap()).unwrap();
        assert_eq!(saved.producer().name(), "source-tool");
        assert_eq!(saved.producer().version(), "1.2.3");
        assert_eq!(saved.extensions()["org.example.keep"]["answer"], 42);
        assert_eq!(saved.history().len(), 2);
        assert_eq!(saved.history()[0].id().as_str(), "tellegen-edit-1");
        assert_eq!(saved.history()[1].id().as_str(), "tellegen-edit-2");
        assert!(saved.sources().is_empty(), "{:?}", saved.sources());
        assert!(saved.source_map().is_empty());
        assert_eq!(saved.diagnostics().len(), 1);
        assert_eq!(saved.diagnostics()[0].message(), "retained finding");
        assert!(saved.diagnostics()[0].target().is_none());

        // Projecting a detached result must preserve all of the same input records.
        let mut result =
            crate::ir::deserialize_module(&study.save_solution_module().unwrap()).unwrap();
        result
            .add_diagnostic(Diagnostic::new(
                DiagnosticCode::new("PARTNER.TELLEGEN.REDUCED_ACCURACY").unwrap(),
                DiagnosticSeverity::Warning,
                "reduced tolerance",
            ))
            .unwrap();
        let result = crate::ir::serialize_module(&result).unwrap();
        let exported = export_network_case(&result, &Edits::default(), "pio-module").unwrap();
        assert_eq!(exported.text, study.save_module().unwrap());
    }

    #[test]
    fn a_saved_module_reads_back_as_a_fresh_base_at_the_committed_point() {
        // The saved value is materialized: reading the module back through
        // powerio and starting a new session solves to the committed
        // objective with an empty edit log — history is descriptive, never
        // interpreted as state.

        let net = case3_with_uids_json();
        let mut s = Study::new(&net, Problem::DcOpf).unwrap();
        s.commit(&[NetworkEdit::AddLoad {
            bus: 2.into(),
            p_mw: 50.0,
        }])
        .unwrap();
        let committed = s.solution().objective.unwrap();

        let module = crate::ir::deserialize_module(&s.save_module().unwrap()).unwrap();
        let module: PioModule<BalancedNetwork> = crate::ir::balanced_module(module).unwrap();
        let restored = Study::from_module(module, Problem::DcOpf).unwrap();
        assert!(restored.edits().is_empty());
        assert_eq!(restored.commits(), 0);
        assert!((restored.solution().objective.unwrap() - committed).abs() < 1e-9);
    }

    #[test]
    fn save_module_with_no_edits_writes_the_base_and_no_history() {
        let s = Study::new(&case3_json(), Problem::DcOpf).unwrap();
        let value: Value = serde_json::from_str(&s.save_module().unwrap()).unwrap();
        assert_eq!(value["value"]["type"], "powerio.BalancedNetwork");
        assert!(value["history"]
            .as_array()
            .unwrap_or(&Vec::new())
            .is_empty());
        assert!(
            value["value"].is_object(),
            "module value payload: {}",
            value["value"]
        );
    }

    #[test]
    fn export_of_the_committed_point_reparses_and_solves_to_the_same_objective() {
        let net = case3_with_uids_json();
        let mut s = Study::new(&net, Problem::DcOpf).unwrap();
        s.commit(&[NetworkEdit::AddLoad {
            bus: ElementKey::Uid("buses:1".into()),
            p_mw: 50.0,
        }])
        .unwrap();
        let committed = s.solution().objective.unwrap();

        // PowerIO IR is the exact snapshot and re-solves to the
        // identical objective.
        let pio = s.save_module().unwrap();
        let restored = Study::new(&pio, Problem::DcOpf).unwrap();
        assert!((restored.solution().objective.unwrap() - committed).abs() < 1e-9);

        // MATPOWER reparses to the same materialized model (to writer precision).
        let m = s.export("matpower").unwrap();
        assert_eq!(m.extension, "m");
        let reparsed = crate::model::parse_matpower(&m.text).unwrap();
        assert!((dcopf_objective(&reparsed) - committed).abs() < 1e-3);
    }

    #[test]
    fn export_with_no_commits_writes_the_base_case() {
        let s = Study::new(&case3_json(), Problem::DcOpf).unwrap();
        let base = s.save_module().unwrap();
        let restored = Study::new(&base, Problem::DcOpf).unwrap();
        assert!(
            (restored.solution().objective.unwrap() - s.solution().objective.unwrap()).abs() < 1e-9
        );
    }

    /// A dropped case names its own buses, and tellegen writes those names into
    /// the export a user downloads. A name holding a line terminator used to end
    /// the record early, so the rest of it parsed as further records. powerio
    /// replaces the terminator in the writer; every text target tellegen can
    /// reach must hold.
    #[test]
    fn an_export_cannot_gain_records_from_a_bus_name() {
        let mut net: Value = serde_json::from_str(&case3_network_json()).unwrap();
        net["buses"].as_array_mut().unwrap()[1]["name"] =
            serde_json::json!("A\n 999,'B',1,1,1,1,1,1.0,0.0,1.0,1.0,1.1,0.9");
        let network: BalancedNetwork = serde_json::from_value(net).unwrap();
        let s = Study::new(&module_json(network), Problem::DcOpf).unwrap();

        for format in [
            "matpower",
            "psse",
            "psse35",
            "pslf",
            "powerworld",
            "powermodels-json",
            "pandapower-json",
        ] {
            let exported = s.export(format).expect(format);
            assert!(
                !exported.text.contains("\n 999,"),
                "{format}: a bus name ended its record"
            );
            assert!(
                !exported.text.contains("\r 999,"),
                "{format}: a bus name ended its record"
            );
        }
    }

    #[test]
    fn export_rejects_unknown_format() {
        let s = Study::new(&case3_json(), Problem::DcOpf).unwrap();
        let err = s.export("nonesuch").unwrap_err();
        assert!(err.contains("REQUEST.EMIT.UNKNOWN_FORMAT"), "got: {err}");
    }

    #[cfg(feature = "conic")]
    #[test]
    fn a_socwr_study_saves_and_exports_its_materialized_state() {
        let net = case3_with_uids_json();
        let mut s = Study::new(&net, Problem::Socwr).unwrap();
        s.commit(&[NetworkEdit::AddLoad {
            bus: ElementKey::Uid("buses:1".into()),
            p_mw: 10.0,
        }])
        .unwrap();
        let value: Value = serde_json::from_str(&s.save_module().unwrap()).unwrap();
        assert_eq!(value["value"]["type"], "powerio.BalancedNetwork");
        assert_eq!(value["history"].as_array().unwrap().len(), 1);
        assert!(!s.save_module().unwrap().is_empty());
    }
    fn outer_fixture(formulation: Problem) -> (Study, crate::objective::DecisionSpace) {
        use crate::objective::{DecisionSpace, DecisionVariable, DemandConstraint, Intervention};
        let mut network = case3_with_uids_network();
        network.branches_mut()[0].rate_a = 35.0;
        let study = Study::new(&module_json(network), formulation).unwrap();
        let mut variables = vec![
            DecisionVariable {
                id: "demand2".into(),
                element: ElementKey::Uid("buses:1".into()),
                intervention: Intervention::ActiveDemand,
                lower: -20.0,
                upper: 20.0,
                increment: 1.0,
                budget_weight: 1.0,
            },
            DecisionVariable {
                id: "demand3".into(),
                element: ElementKey::Uid("buses:2".into()),
                intervention: Intervention::ActiveDemand,
                lower: -20.0,
                upper: 20.0,
                increment: 1.0,
                budget_weight: 1.0,
            },
        ];
        if formulation == Problem::DcOpf {
            variables.insert(
                0,
                DecisionVariable {
                    id: "capacity".into(),
                    element: ElementKey::Uid("branches:0".into()),
                    intervention: Intervention::BranchRating,
                    lower: 0.0,
                    upper: 20.0,
                    increment: 1.0,
                    budget_weight: 1.0,
                },
            );
        }
        (
            study,
            DecisionSpace {
                max_changed_elements: variables.len(),
                variables,
                total_budget: 40.0,
                demand: Some(DemandConstraint::Redistribution),
            },
        )
    }

    fn outer_value(
        study: &mut Study,
        objective: &crate::objective::StudyObjective,
        space: &crate::objective::DecisionSpace,
        changes: &[f64],
    ) -> f64 {
        use crate::objective::Intervention;
        let edits = space
            .variables
            .iter()
            .zip(changes)
            .map(|(variable, &x)| match variable.intervention {
                Intervention::BranchRating => NetworkEdit::AdjustBranchRating {
                    branch: variable.element.clone(),
                    delta_mw: x,
                },
                Intervention::ActiveDemand => NetworkEdit::AddLoad {
                    bus: variable.element.clone(),
                    p_mw: x,
                },
            })
            .collect::<Vec<_>>();
        study.replace_edits(&edits).unwrap();
        let values = space
            .variables
            .iter()
            .zip(changes)
            .map(|(v, &x)| (v.id.clone(), x))
            .collect();
        objective
            .evaluate(study.solution(), &study.base, &values)
            .unwrap()
            .value
    }

    #[test]
    fn combined_outer_adjoint_matches_exact_finite_differences() {
        use crate::objective::{ObservableWeight, StudyObjective as O};
        let (mut study, space) = outer_fixture(Problem::DcOpf);
        let weighted = |operand, element, weight| O::WeightedObservable {
            operand,
            weights: vec![ObservableWeight { element, weight }],
        };
        let objective = O::Sum {
            terms: vec![
                weighted(Operand::Price(Power::Active), 2.into(), 0.3),
                O::Scale {
                    factor: 0.02,
                    expression: Box::new(O::SquaredTarget {
                        target: 42.0,
                        expression: Box::new(weighted(
                            Operand::Dispatch(Power::Active),
                            1.into(),
                            1.0,
                        )),
                    }),
                },
                weighted(
                    Operand::Flow {
                        power: Power::Active,
                        end: crate::End::From,
                    },
                    1.into(),
                    0.1,
                ),
                O::SquaredTarget {
                    target: 1.0,
                    expression: Box::new(O::InterventionPenalty {
                        decision: "capacity".into(),
                        linear: 0.05,
                        quadratic: 0.02,
                    }),
                },
            ],
        };
        let changes = vec![2.0, -3.0, 3.0];
        let value = outer_value(&mut study, &objective, &space, &changes);
        let analytic = study
            .objective_gradient(&objective, &space, &changes)
            .unwrap();
        assert!((value - analytic.value).abs() < 1e-12);
        for column in 0..changes.len() {
            let mut plus = changes.clone();
            plus[column] += 0.001;
            let mut minus = changes.clone();
            minus[column] -= 0.001;
            let fd = (outer_value(&mut study, &objective, &space, &plus)
                - outer_value(&mut study, &objective, &space, &minus))
                / 0.002;
            let actual = analytic.gradient[column].value;
            assert!(
                (actual - fd).abs() < 1e-4 * fd.abs().max(1.0),
                "column {column}: adjoint {actual}, finite difference {fd}"
            );
        }
    }

    #[test]
    fn ac_voltage_target_outer_adjoint_matches_paired_transfer() {
        use crate::objective::{ObservableWeight, StudyObjective as O};
        let (mut study, space) = outer_fixture(Problem::AcPf);
        let objective = O::SquaredTarget {
            target: 1.0,
            expression: Box::new(O::WeightedObservable {
                operand: Operand::Voltage(crate::VoltageKind::Magnitude),
                weights: vec![ObservableWeight {
                    element: ElementKey::Uid("buses:1".into()),
                    weight: 1.0,
                }],
            }),
        };
        let changes = vec![-3.0, 3.0];
        outer_value(&mut study, &objective, &space, &changes);
        let analytic = study
            .objective_gradient(&objective, &space, &changes)
            .unwrap();
        let fd = (outer_value(&mut study, &objective, &space, &[-2.999, 2.999])
            - outer_value(&mut study, &objective, &space, &[-3.001, 3.001]))
            / 0.002;
        let actual = analytic.gradient[0].value - analytic.gradient[1].value;
        assert!(
            (actual - fd).abs() < 1e-8,
            "adjoint {actual}, finite difference {fd}"
        );
    }

    #[test]
    fn prescribed_ac_voltages_contribute_zero_outer_derivative() {
        use crate::objective::{ObservableWeight, StudyObjective};
        for kind in [crate::VoltageKind::Magnitude, crate::VoltageKind::Angle] {
            let (mut study, space) = outer_fixture(Problem::AcPf);
            let objective = StudyObjective::WeightedObservable {
                operand: Operand::Voltage(kind),
                weights: vec![ObservableWeight {
                    element: 1.into(),
                    weight: 1.0,
                }],
            };
            let baseline = outer_value(&mut study, &objective, &space, &[-3.0, 3.0]);
            let derivative = study
                .objective_gradient(&objective, &space, &[-3.0, 3.0])
                .unwrap();
            assert!(derivative
                .gradient
                .iter()
                .all(|entry| entry.value.abs() < 1e-12));
            assert_eq!(derivative.numerics.regularization, 0.0);
            assert_eq!(
                baseline,
                outer_value(&mut study, &objective, &space, &[-2.0, 2.0])
            );
        }
    }

    #[test]
    fn outer_goals_reject_unsupported_and_malformed_requests() {
        use crate::objective::{ObservableWeight, StudyObjective as O};
        let (study, mut space) = outer_fixture(Problem::DcOpf);
        assert!(space.feasible(&[2.0, -3.0, 3.0], 1e-8));
        assert!(!space.feasible(&[2.0, -3.0, 4.0], 1e-8));
        assert!(!space.feasible(&[2.5, -3.0, 3.0], 1e-8));
        let mut objective = O::WeightedObservable {
            operand: Operand::Voltage(crate::VoltageKind::Magnitude),
            weights: vec![ObservableWeight {
                element: 2.into(),
                weight: 1.0,
            }],
        };
        assert!(study
            .objective_gradient(&objective, &space, &[0.0; 3])
            .is_err());
        for _ in 0..18 {
            objective = O::Scale {
                factor: 1.0,
                expression: Box::new(objective),
            };
        }
        assert!(objective.validate(&space).is_err());
        space.variables[0].increment = 0.0;
        assert!(space.validate(Problem::DcOpf).is_err());
        let malformed = r#"{"kind":"intervention_penalty","decision":"missing","linear":1,"quadratic":0,"execute":"anything"}"#;
        assert!(serde_json::from_str::<O>(malformed).is_err());
    }
    #[test]
    fn ac_flow_outer_objective_matches_exact_transfer() {
        use crate::objective::{ObservableWeight, StudyObjective};
        let (mut study, space) = outer_fixture(Problem::AcPf);
        let objective = StudyObjective::WeightedObservable {
            operand: Operand::Flow {
                power: Power::Reactive,
                end: crate::End::To,
            },
            weights: vec![ObservableWeight {
                element: 1.into(),
                weight: 1.0,
            }],
        };
        outer_value(&mut study, &objective, &space, &[-3.0, 3.0]);
        let analytic = study
            .objective_gradient(&objective, &space, &[-3.0, 3.0])
            .unwrap();
        let fd = (outer_value(&mut study, &objective, &space, &[-2.999, 2.999])
            - outer_value(&mut study, &objective, &space, &[-3.001, 3.001]))
            / 0.002;
        assert!((analytic.gradient[0].value - analytic.gradient[1].value - fd).abs() < 1e-6);
    }

    #[cfg(feature = "conic")]
    #[test]
    fn zero_socwr_voltage_rejects_a_singular_outer_derivative() {
        use crate::objective::{ObservableWeight, StudyObjective};
        let (study, _) = outer_fixture(Problem::Socwr);
        let mut response = study.solution().clone();
        let bus = response
            .vm
            .as_mut()
            .unwrap()
            .iter_mut()
            .find(|b| b.bus == 2)
            .unwrap();
        bus.value = 0.0;
        let squared = response
            .w
            .as_mut()
            .unwrap()
            .iter_mut()
            .find(|b| b.bus == 2)
            .unwrap();
        squared.value = 0.0;
        let objective = StudyObjective::WeightedObservable {
            operand: Operand::Voltage(crate::VoltageKind::Magnitude),
            weights: vec![ObservableWeight {
                element: 2.into(),
                weight: 1.0,
            }],
        };
        let error = objective
            .evaluate(&response, &study.base, &Default::default())
            .unwrap_err();
        assert!(error.contains("derivative is singular"), "{error}");
    }

    #[cfg(feature = "conic")]
    #[test]
    fn socwr_outer_observables_match_exact_transfer() {
        use crate::objective::{ObservableWeight, StudyObjective};
        for (operand, element) in [
            (Operand::Price(Power::Reactive), 2),
            (Operand::Dispatch(Power::Reactive), 1),
            (Operand::Voltage(crate::VoltageKind::Magnitude), 2),
            (Operand::Voltage(crate::VoltageKind::ProductReal), 1),
            (Operand::Voltage(crate::VoltageKind::ProductImag), 1),
        ] {
            let (mut study, space) = outer_fixture(Problem::Socwr);
            let objective = StudyObjective::WeightedObservable {
                operand,
                weights: vec![ObservableWeight {
                    element: element.into(),
                    weight: 1.0,
                }],
            };
            outer_value(&mut study, &objective, &space, &[-3.0, 3.0]);
            let analytic = study
                .objective_gradient(&objective, &space, &[-3.0, 3.0])
                .unwrap();
            let active = study.active_constraints();
            let plus = outer_value(&mut study, &objective, &space, &[-2.9, 2.9]);
            assert_eq!(study.active_constraints(), active);
            let minus = outer_value(&mut study, &objective, &space, &[-3.1, 3.1]);
            assert_eq!(study.active_constraints(), active);
            let fd = (plus - minus) / 0.2;
            let actual = analytic.gradient[0].value - analytic.gradient[1].value;
            // The conic KKT uses regularization near weakly active constraints.
            // A 0.1 MW perturbation exceeds the exact solver's numerical floor.
            assert!(
                (actual - fd).abs() < 0.01 * fd.abs() + 1e-8,
                "{operand:?}: adjoint {actual}, finite difference {fd}"
            );
            assert_eq!(analytic.numerics.regularization, 1e-9);
        }
    }

    /// Line 1-2 carries 30 + g1/3 MW in CASE3, about 40 MW unconstrained, so a
    /// 38 MW limit binds, and still does with 10 MW more load at bus 2.
    fn interface_limit(upper: f64) -> Vec<LinearConstraint> {
        serde_json::from_value(serde_json::json!([{
            "id": "line 1-2",
            "terms": [{ "kind": "branch_flow", "element": 1, "coefficient": 1.0 }],
            "upper": upper
        }]))
        .expect("constraint")
    }

    #[test]
    fn demand_response_stops_at_a_slack_lazy_limit_but_not_an_excluded_one() {
        use serde_json::json;
        let case = crate::model::CASE3.replacen("250 250 250", "40 40 40", 1);
        let source = module_json(crate::model::parse_matpower(&case).unwrap());
        for (thermal, enforce) in [(json!("all"), true), (json!({"branches":[2,3]}), false)] {
            let settings = serde_json::from_value(json!({
                "calculation": "dcopf",
                "overrides": {"thermal": thermal, "lazy": {"near_binding": 0.98}}
            }))
            .unwrap();
            let mut study = Study::new_with_settings(&source, &settings).unwrap();
            let base = study.solution();
            assert_eq!(base.limit_rounds.as_ref().unwrap()[0].enforced, 0);
            let start = base.flows.as_ref().unwrap()[0].pf;
            assert!((start - 39.82906).abs() < 1e-4);
            let response = study
                .demand_sensitivity(2)
                .unwrap()
                .unwrap()
                .response
                .unwrap();
            let slope = response.flows.values[0].value;
            // For these three identical branches f12 = (demand + pg1) / 3.
            // Equal marginal costs put f12 at 40 MW after just 5/14 MW.
            let end = response.maximum_step_mw;
            if enforce {
                assert!(end > 0.35 && end <= 5. / 14., "step {end}");
            } else {
                assert!(end > 5.);
            }
            for (step, total) in [(0.25, 0.25), (4.75, 5.)] {
                let point = study
                    .commit(&[NetworkEdit::AddLoad {
                        bus: 2.into(),
                        p_mw: step,
                    }])
                    .unwrap();
                let flow = point.flows.as_ref().unwrap()[0].pf;
                if enforce && total > end {
                    assert!((flow - 40.).abs() < 1e-4);
                    assert!(point.branch_constraints.as_ref().unwrap()[0].binding);
                } else {
                    assert!((flow - start - total * slope).abs() < 1e-4);
                }
            }
        }
    }

    #[test]
    fn demand_response_respects_a_rescaled_generator_equality() {
        for scale in [1., 0.0001] {
            let mut study = Study::new(&case3_json(), Problem::DcOpf).unwrap();
            let constraints = serde_json::from_value(serde_json::json!([{
                "id": "fixed output",
                "lower": 35. * scale, "upper": 35. * scale,
                "terms": [{"kind": "generator", "element": 1, "coefficient": scale}]
            }]))
            .unwrap();
            let before = study.set_constraints(constraints).unwrap();
            let pg = before.dispatch.as_ref().unwrap()[0].pg;
            let response = study.demand_sensitivity(2).unwrap().unwrap().response;
            let after = study
                .commit(&[NetworkEdit::AddLoad {
                    bus: 2.into(),
                    p_mw: 10.,
                }])
                .unwrap();
            let actual = after.dispatch.as_ref().unwrap()[0].pg;
            assert!((pg - 35.).abs() < 1e-3 && (actual - 35.).abs() < 1e-3);
            if let Some(r) = response {
                let predicted = pg + 10. * r.dispatch.values[0].value;
                assert!(
                    (predicted - actual).abs() < 1e-3,
                    "row scale {scale} gives {predicted} MW instead of {actual} MW"
                );
                assert!((r.dispatch.values[1].value - 1.).abs() < 1e-4);
            } else {
                assert!(scale < 1.);
            }
        }
    }

    #[test]
    fn demand_response_rejects_a_balanced_column_that_misses_a_binding_line() {
        let mut network = case3_network();
        for (branch, x) in network
            .branches_mut()
            .iter_mut()
            .zip([0.1, 0.000005, 0.000005])
        {
            branch.r = 0.;
            branch.x = x;
        }
        // The bypass carries almost all the power. F12 = (demand + pg1) / 20002,
        // so even a tiny slope error at the binding line can move pg1 by a MW.
        let mut study = Study::from_network(&network, Problem::DcOpf).unwrap();
        let base = study
            .commit(&[NetworkEdit::AdjustBranchRating {
                branch: 1.into(),
                delta_mw: 115. / 20002. - 250.,
            }])
            .unwrap();
        assert!((base.dispatch.as_ref().unwrap()[0].pg - 25.).abs() < 1e-3);
        let response = study.demand_sensitivity(2).unwrap().unwrap().response;
        let after = study
            .commit(&[NetworkEdit::AddLoad {
                bus: 2.into(),
                p_mw: 1.,
            }])
            .unwrap();
        assert!((after.dispatch.as_ref().unwrap()[0].pg - 24.).abs() < 1e-3);
        if let Some(r) = response {
            assert!((r.dispatch.values[0].value + 1.).abs() < 1e-4);
        }
    }

    #[test]
    fn demand_response_checks_constraints_nearly_dependent_on_balance() {
        let mut study = Study::new(&case3_json(), Problem::DcOpf).unwrap();
        // Bus 1 balance gives f12 + f13 = pg1. This row fixes pg1 at 35 MW.
        let constraints = serde_json::from_value(serde_json::json!([{
            "id": "net generation", "lower": 0.0035, "upper": 0.0035,
            "terms": [
                {"kind": "branch_flow", "element": 1, "coefficient": 1.},
                {"kind": "branch_flow", "element": 2, "coefficient": 1.},
                {"kind": "generator", "element": 1, "coefficient": -0.9999}
            ]
        }]))
        .unwrap();
        let before = study.set_constraints(constraints).unwrap();
        assert!((before.dispatch.as_ref().unwrap()[0].pg - 35.).abs() < 1e-3);
        let response = study.demand_sensitivity(2).unwrap().unwrap().response;
        let after = study
            .commit(&[NetworkEdit::AddLoad {
                bus: 2.into(),
                p_mw: 10.,
            }])
            .unwrap();
        assert!((after.dispatch.as_ref().unwrap()[0].pg - 35.).abs() < 1e-3);
        if let Some(r) = response {
            assert!(r.dispatch.values[0].value.abs() < 1e-4);
        }
    }

    #[test]
    fn a_study_carries_its_linear_constraints_through_every_commit() {
        let net = case3_json();
        let mut study = Study::new(&net, Problem::DcOpf).expect("study");
        let constraints = interface_limit(38.0);
        let resp = study
            .set_constraints(constraints.clone())
            .expect("constrain");
        assert_eq!(study.constraints(), constraints.as_slice());
        let row = &resp.constraints.as_ref().expect("constraint results")[0];
        assert!(row.binding);
        assert!(row.shadow_price.unwrap() > 0.0);
        assert!(study
            .active_constraints()
            .contains("constraint:line 1-2:upper"));

        // A commit re-solves under the same constraints and matches the stateless
        // solve of the same request.
        let resp = study
            .commit(&[NetworkEdit::AddLoad {
                bus: 2.into(),
                p_mw: 10.0,
            }])
            .expect("commit");
        let stateless = crate::solve_module_json(
            &net,
            &serde_json::json!({
                "formulation": "dcopf",
                "edits": { "deltas": { "2": 10.0 } },
                "constraints": constraints,
            })
            .to_string(),
        )
        .expect("module solve");
        assert_eq!(
            serde_json::to_string(&study.output(resp)).unwrap(),
            stateless
        );
        assert!(study.fork().solution().constraints.is_some());

        // Removing them restores the unconstrained solve.
        let resp = study.set_constraints(Vec::new()).expect("unconstrain");
        assert!(resp.constraints.is_none());
        let stateless = crate::solve_module_json(
            &net,
            r#"{"formulation":"dcopf","edits":{"deltas":{"2":10.0}}}"#,
        )
        .expect("module solve");
        assert_eq!(
            serde_json::to_string(&study.output(resp)).unwrap(),
            stateless
        );
    }

    #[test]
    fn a_constrained_study_differentiates_its_constraints_and_refuses_to_drop_them() {
        let mut study = Study::new(&case3_json(), Problem::DcOpf).expect("study");
        study
            .set_constraints(interface_limit(38.0))
            .expect("constrain");
        let base = study.solution().clone();

        // A first-order preview of 1 MW more at bus 2 matches the exact re-solve,
        // which keeps the interface binding.
        let edit = [NetworkEdit::AddLoad {
            bus: 2.into(),
            p_mw: 1.0,
        }];
        let preview = study
            .preview(&edit, &[Operand::Dispatch(Power::Active)])
            .expect("preview");
        let committed = study.commit(&edit).expect("commit");
        let dispatch = |resp: &SolveResponse| -> Vec<f64> {
            resp.dispatch
                .as_ref()
                .unwrap()
                .iter()
                .map(|g| g.pg)
                .collect()
        };
        let (before, after) = (dispatch(&base), dispatch(&committed));
        for (column, (b, a)) in preview.operands[0]
            .values
            .iter()
            .zip(before.iter().zip(&after))
        {
            assert!(
                (column.value - (a - b)).abs() < 1e-4,
                "predicted {} vs exact {}",
                column.value,
                a - b
            );
        }
        assert!(committed.constraints.as_ref().unwrap()[0].binding);

        // Sensitivity cells ride along with a commit.
        let resp = study
            .commit_with(
                &[],
                &[SensRequest {
                    operand: Operand::Price(Power::Active),
                    parameter: Parameter::ConstraintLimit,
                    indices: None,
                    mode: Mode::Auto,
                }],
            )
            .expect("sensitivity cells");
        assert_eq!(resp.sensitivities[0].values.len(), 3);

        // Planning differentiates through the same system.
        let spec: crate::plan::CapacityPlanSpec = serde_json::from_value(serde_json::json!({
            "objective": { "kind": "weighted_lmp", "weights": [{ "bus": 2, "weight": 1.0 }] },
            "candidates": ["1-2"],
            "max_increase_per_branch_mw": 5.0,
            "budget_mw": 5.0,
            "increment_mw": 5.0,
            "max_changed_lines": 1,
            "exact_solve_budget": 1
        }))
        .expect("plan spec");
        study.plan(&spec).expect("planning");

        // Saving the problem would drop the constraints PowerIO cannot carry.
        for error in [
            study.save_instance_module().expect_err("instance"),
            study.save_exact_module().expect_err("exact solution"),
            study.save_solution_module().expect_err("solution"),
        ] {
            assert!(
                error.ends_with("while the study carries caller-supplied linear constraints"),
                "{error}"
            );
        }
        // The network itself is not the constraint set, so it still saves.
        study.save_module().expect("network module");

        // A rejected constraint set keeps the previous one and its solution.
        let before = serde_json::to_string(study.solution()).unwrap();
        let mut bad = interface_limit(38.0);
        bad[0].terms[0].element = 99.into();
        study.set_constraints(bad).expect_err("unknown branch");
        assert_eq!(study.constraints(), interface_limit(38.0).as_slice());
        assert_eq!(serde_json::to_string(study.solution()).unwrap(), before);
    }

    #[test]
    fn an_ac_study_refuses_linear_constraints() {
        let mut study = Study::new(&case3_json(), Problem::AcPf).expect("study");
        let error = study
            .set_constraints(interface_limit(38.0))
            .expect_err("acpf has no linear constraints");
        assert_eq!(
            error,
            "linear constraints are supported only by dcopf, not acpf"
        );
        assert!(study.constraints().is_empty());
    }

    #[test]
    fn a_study_over_several_islands_commits_previews_and_saves() {
        let net =
            module_json(crate::model::parse_matpower(crate::model::CASE_ISLANDS).expect("parse"));
        let mut study = Study::new(&net, Problem::DcOpf).expect("study");
        assert_eq!(study.solution().diagnostics.len(), 2);
        let edit = [NetworkEdit::AddLoad {
            bus: 5.into(),
            p_mw: 10.0,
        }];
        let preview = study
            .preview(&edit, &[Operand::Dispatch(Power::Active)])
            .expect("preview");
        let resp = study.commit(&edit).expect("commit");
        let dispatch: Vec<f64> = resp
            .dispatch
            .as_ref()
            .unwrap()
            .iter()
            .map(|g| g.pg)
            .collect();
        // Island 4-6's own unit serves the added load; island 1-3 is untouched.
        assert!((dispatch[0] - 60.0).abs() < 1e-6, "{dispatch:?}");
        assert!((dispatch[1] - 50.0).abs() < 1e-6, "{dispatch:?}");
        let predicted: Vec<f64> = preview.operands[0].values.iter().map(|v| v.value).collect();
        assert!(predicted[0].abs() < 1e-6 && (predicted[1] - 10.0).abs() < 1e-6);
        // A load edit on the de-energized island has nothing to land on.
        let error = study
            .commit(&[NetworkEdit::AddLoad {
                bus: 7.into(),
                p_mw: 1.0,
            }])
            .expect_err("bus 7 is out of the solve");
        assert!(error.contains("bus 7"), "{error}");
        study.save_module().expect("network module");
        study.save_solution_module().expect("solution module");
    }
}
