//! The browser- and server-facing entry point: one driver over every formulation.
//!
//! Read a PowerIO module or typed problem instance, apply operating point edits, solve the requested
//! formulation, attach any requested sensitivity cells, and serve a
//! formulation-agnostic response. The frontend picks three things in one request:
//! the **problem** it solves (`dcpf`/`dcopf`/`acpf`/`socwr`), the **operand** it
//! differentiates, and the **parameter** it differentiates with respect to. The same
//! physical vocabulary the [`sensitivity`] driver uses ([`Operand`]/[`Parameter`])
//! crosses the JSON edge unchanged.
//!
//! Keeping the JSON layer here (not behind `#[wasm_bindgen]`) makes it testable
//! natively; the wasm crate wraps [`solve_module_json`] and [`capabilities_json`].

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, OnceLock};

#[cfg(any(feature = "conic", feature = "acopf"))]
use powerio::AcOpfInstance;
#[cfg(feature = "sensitivity")]
use powerio::AcPfInstance;
use powerio::BalancedNetwork;
use powerio::{DcOpfInstance, PioValue};
use serde::{Deserialize, Serialize};

use super::control::{SolveControl, SolverSettings, StopReason};
use super::error::{coded, EngineError, ErrorCode, WithCode};
use super::model::DcNetwork;
use super::problem::dc_opf_cancellable;
use super::solve::SolveIteration;

#[cfg(feature = "sensitivity")]
use super::sens::{
    sensitivity, served_units_label, Bound, CostTerm, Differentiable, End, Mode, Operand,
    Parameter, Power, SensitivityMatrix, VoltageKind, GB,
};

// ---------------------------------------------------------------------------
// Request
// ---------------------------------------------------------------------------

/// Which problem to solve. The convex/power flow solve paths, as the lowercase JSON
/// tags `"dcpf"`/`"dcopf"`/`"acpf"`/`"socwr"`. A plain (not internally tagged) enum
/// so a request that omits it defaults to [`DcOpf`](Problem::DcOpf), and `{}` is a
/// valid base-case DC OPF request.
///
/// The `"acopf"` tag enables full nonlinear AC OPF only when the opt-in `acopf`
/// feature is built. The capabilities response reports whether the current build includes it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum Problem {
    /// DC power flow: angles and flows at the fixed generator setpoints. No prices,
    /// no dispatch, no sensitivity.
    DcPf,
    /// DC OPF: the LMP / dispatch / flow workhorse. Differentiable via the DC KKT.
    #[default]
    DcOpf,
    /// AC polar Newton power flow. Voltages, injections and dispatch. Differentiable
    /// via the AC Newton system.
    AcPf,
    /// SOCWR (Jabr) conic relaxation of AC OPF. Differentiable via the conic KKT.
    Socwr,
    /// Full nonlinear AC OPF through the opt-in POUNCE backend.
    Acopf,
}

/// How an edit names its element: the original numeric id (bus id, 1-based branch
/// position) or the powerio row uid (`"buses:0"`, `"branches:1"`, or a source uid
/// where the format defines one, e.g. GOC3). Untagged on the wire — a JSON number
/// (or all-digit string, since JSON object keys are strings) reads as [`Id`](Self::Id),
/// any other string as [`Uid`](Self::Uid) — so existing numeric clients keep working
/// unchanged. Uid keys resolve against the uids the network carried when the model
/// was built; a uid the network does not carry is an unknown-element error.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ElementKey {
    /// Original numeric id: bus id or 1-based branch position.
    Id(i64),
    /// powerio row uid, e.g. `"branches:1"`.
    Uid(String),
}

#[cfg(feature = "schema")]
impl schemars::JsonSchema for ElementKey {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "ElementKey".into()
    }
    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({ "oneOf": [{ "type": "integer" }, { "type": "string" }] })
    }
}

impl std::fmt::Display for ElementKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ElementKey::Id(id) => write!(f, "{id}"),
            ElementKey::Uid(uid) => write!(f, "\"{uid}\""),
        }
    }
}

impl From<i64> for ElementKey {
    fn from(id: i64) -> Self {
        ElementKey::Id(id)
    }
}

impl Serialize for ElementKey {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            // A numeric key serializes as a JSON number in value position (the
            // pre-uid `NetworkEdit` wire shape) and as its decimal string in map-key
            // position (the pre-uid `Edits` wire shape) — serde_json does the
            // key-position stringification.
            ElementKey::Id(id) => serializer.serialize_i64(*id),
            ElementKey::Uid(uid) => serializer.serialize_str(uid),
        }
    }
}

impl<'de> Deserialize<'de> for ElementKey {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct KeyVisitor;
        impl serde::de::Visitor<'_> for KeyVisitor {
            type Value = ElementKey;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("an integer element id or a `table:row` uid string")
            }
            fn visit_i64<E: serde::de::Error>(self, v: i64) -> Result<ElementKey, E> {
                Ok(ElementKey::Id(v))
            }
            fn visit_u64<E: serde::de::Error>(self, v: u64) -> Result<ElementKey, E> {
                i64::try_from(v)
                    .map(ElementKey::Id)
                    .map_err(|_| E::custom(format!("element id {v} out of range")))
            }
            fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<ElementKey, E> {
                // JSON object keys arrive as strings, so an all-digit string is the
                // numeric-id wire form (`{"deltas":{"2":50}}`), never a uid.
                Ok(match v.parse::<i64>() {
                    Ok(id) => ElementKey::Id(id),
                    Err(_) => ElementKey::Uid(v.to_owned()),
                })
            }
        }
        deserializer.deserialize_any(KeyVisitor)
    }
}

/// Operating-point edits applied before the model is built: demand deltas in MW
/// keyed by bus (the operating point is `base demand + delta`) and branch rating
/// deltas in MW keyed by branch (the thermal limit is `base rating + delta`). Keys
/// are [`ElementKey`]s — the original numeric id or the powerio row uid. A struct
/// (not a bare map) so the structural-edit vocabulary (add line, add generator,
/// retune a parameter) can grow without breaking the wire format: a client that
/// knows only `deltas` keeps working.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Edits {
    /// Active-power demand delta in MW per bus key.
    #[serde(default)]
    pub deltas: HashMap<ElementKey, f64>,
    /// Thermal rating delta in MW per branch key. Supported by the DC OPF
    /// and SOCWR paths; the AC power flow has no flow limits and rejects them.
    #[serde(default)]
    pub rates: HashMap<ElementKey, f64>,
}

/// One requested sensitivity cell: an [`Operand`] differentiated with respect to a
/// [`Parameter`], over an optional parameter-index subset, in an optional direction.
/// The operand/parameter are the public serde-tagged enums verbatim
/// (`{"Price":"Active"}` / `{"Demand":"Active"}`).
#[cfg(feature = "sensitivity")]
#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct SensRequest {
    pub operand: Operand,
    pub parameter: Parameter,
    /// Dense parameter-column indices; `None` computes the whole axis.
    #[serde(default)]
    pub indices: Option<Vec<usize>>,
    /// Forward / Adjoint / Auto. `Auto` when omitted.
    #[serde(default = "default_mode")]
    pub mode: Mode,
}

#[cfg(feature = "sensitivity")]
fn default_mode() -> Mode {
    Mode::Auto
}

/// The quantity a [`ConstraintTerm`] weights, as the snake_case JSON tags
/// `"branch_flow"`, `"bus_injection"`, and `"generator"`. Every quantity is
/// active power in MW.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum ConstraintTermKind {
    /// A branch's from-end active flow, positive from its `from` bus toward its
    /// `to` bus. Keyed like a rating edit: the 1-based branch position or the
    /// branch uid.
    BranchFlow,
    /// A bus's net active injection: generation minus demand and shunt
    /// conductance withdrawal, which equals the flow leaving the bus on its
    /// branches. Keyed like a demand edit: the bus id or the bus uid.
    BusInjection,
    /// A generator's active output. Keyed by the 1-based generator position or
    /// the generator uid.
    Generator,
}

/// One weighted term of a [`LinearConstraint`]: `coefficient` times the MW
/// quantity `kind` names at `element`. Terms naming the same quantity add.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ConstraintTerm {
    pub kind: ConstraintTermKind,
    pub element: ElementKey,
    pub coefficient: f64,
}

/// A caller-supplied linear constraint on the DC OPF, such as an interface or
/// transfer limit: `lower <= sum(coefficient * quantity) <= upper`, in MW. Either
/// limit may be omitted, not both; equal limits state an equality. The row is
/// enforced alongside the network's own limits, and the response reports its
/// value and shadow price in [`SolveResponse::constraints`].
///
/// ```json
/// { "id": "north-south", "upper": 400.0,
///   "terms": [ { "kind": "branch_flow", "element": 3, "coefficient": 1.0 },
///              { "kind": "branch_flow", "element": 7, "coefficient": -1.0 } ] }
/// ```
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct LinearConstraint {
    /// The caller's name for the row, unique within a request and echoed in the
    /// response.
    pub id: String,
    pub terms: Vec<ConstraintTerm>,
    /// Lower limit in MW.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lower: Option<f64>,
    /// Upper limit in MW.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upper: Option<f64>,
}

/// Which limits the DC OPF program carries. Omitted from a request, the program
/// carries every limit the instance declares, as before.
///
/// ```json
/// { "angle_difference": false, "thermal": "rated", "lazy": { "near_binding": 0.98 } }
/// ```
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct LimitOptions {
    /// Keep the branch angle-difference rows (default `true`). Each branch
    /// costs two rows, and at the default +-60 degree window they rarely bind.
    /// They also keep the angles bounded: a lazy first round without them has
    /// no inequality on any angle or flow, which an interior point method can
    /// fail to make progress on when every cost is linear.
    #[serde(default = "default_true")]
    pub angle_difference: bool,
    /// Which thermal limits the program may enforce (default `all`).
    #[serde(default)]
    pub thermal: ThermalLimits,
    /// Enforce the thermal limits lazily: solve with none, add the violated ones
    /// and the near-binding ones, and re-solve until every limit left out is
    /// strictly slack.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lazy: Option<LazyLimits>,
}

impl Default for LimitOptions {
    fn default() -> Self {
        Self {
            angle_difference: true,
            thermal: ThermalLimits::All,
            lazy: None,
        }
    }
}

fn default_true() -> bool {
    true
}

/// The thermal limits a DC OPF may enforce, as `"all"`, `"rated"`, or
/// `{"branches": [keys]}`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum ThermalLimits {
    /// Every limit the instance declares, including those synthesized for
    /// unrated branches.
    #[default]
    All,
    /// Only limits from a stated rating; an unrated branch's synthesized limit
    /// is dropped.
    Rated,
    /// Only the limits of these branches, keyed like rating edits.
    Branches(Vec<ElementKey>),
}

/// Lazy thermal limit enforcement settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct LazyLimits {
    /// The most solves to run (default 20). A solution that still violates or
    /// meets a limit left out after the last one is an error.
    #[serde(default = "default_max_rounds")]
    pub max_rounds: usize,
    /// Loading, as a fraction of the limit, at which a limit not yet enforced
    /// joins the next round alongside the violated ones (default 0.98).
    #[serde(default = "default_near_binding")]
    pub near_binding: f64,
}

fn default_max_rounds() -> usize {
    20
}

fn default_near_binding() -> f64 {
    0.98
}

/// Where the AC power flow's Newton iteration starts, as the lowercase JSON tags
/// `"flat"` and `"case"`. Only `acpf` iterates from a start; every other
/// formulation refuses `"case"`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum PowerFlowStart {
    /// Voltage setpoint magnitudes and every angle at its island's reference angle.
    #[default]
    Flat,
    /// The case's stored bus voltages: each bus's magnitude and its angle
    /// relative to its island's reference bus (star buses of three-winding transformers
    /// where the source carries them), or a typed instance's initial point. A
    /// stored state that does not converge falls back to the flat start by default.
    Case,
}

/// Where the AC power flow takes each island's reference bus, as the lowercase
/// JSON tags `"designate"` and `"stated"`. Each island solves on its own
/// reference under both, with its angles measured from that bus.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum AcPfReferencePolicy {
    /// Repair the case's references and report each change: an energized
    /// island with no usable reference takes its largest generator's bus
    /// (`island_reference_designated`), a reference with no in-service
    /// generator is solved as a PQ bus (`island_reference_demoted`), and extra
    /// references in an island hold only their voltage magnitude
    /// (`island_extra_reference`).
    #[default]
    Designate,
    /// Solve the references the case states, or fail before iterating. Every
    /// in-service reference bus holds its stated voltage magnitude and angle
    /// and absorbs its own mismatch, however many an island states, as
    /// MATPOWER's `newtonpf` does. The case fails when an energized island
    /// states no in-service reference (`none`), or a network's reference bus
    /// hosts no in-service generator (`out_of_service`). Unlike `newtonpf`, it
    /// also fails when every bus of an energized island is a reference
    /// (`all_reference`). The error has code `island_reference` and names each
    /// such island. AC load service and N-1 screening do not take this policy.
    Stated,
}

/// Per-solve settings for balanced AC power flow. The initial voltage source
/// is [`SolveRequest::start`]. Each start begins with the original bus types.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(default, deny_unknown_fields)]
#[non_exhaustive]
pub struct AcPfOptions {
    /// Require the largest absolute power mismatch to be below this value (pu).
    #[cfg_attr(feature = "schema", schemars(extend("exclusiveMinimum" = 0)))]
    pub tolerance: f64,
    /// Maximum Newton steps per round of each start, including the first round.
    #[cfg_attr(feature = "schema", schemars(range(min = 1)))]
    pub max_iterations: usize,
    /// Try a flat start if the stored case voltages fail.
    pub fallback_to_flat: bool,
    /// Maximum deterministic perturbations of the flat start after the
    /// requested start and optional flat fallback. Zero disables perturbations.
    pub restarts: usize,
    /// Switch PV buses to PQ when their aggregate reactive limits bind.
    pub enforce_q_limits: bool,
    /// Ignore PV reactive limit violations up to this amount (pu).
    #[cfg_attr(feature = "schema", schemars(range(min = 0)))]
    pub q_limit_tolerance: f64,
    /// Maximum rounds per start, including the initial solve with PV buses.
    #[cfg_attr(feature = "schema", schemars(range(min = 1)))]
    pub max_q_rounds: usize,
    /// Where each island's reference bus comes from: `designate` (the
    /// default) or `stated`.
    pub reference_policy: AcPfReferencePolicy,
}

impl Default for AcPfOptions {
    fn default() -> Self {
        Self {
            tolerance: 1e-8,
            max_iterations: 50,
            fallback_to_flat: true,
            restarts: 4,
            enforce_q_limits: true,
            q_limit_tolerance: 1e-6,
            max_q_rounds: 12,
            reference_policy: AcPfReferencePolicy::Designate,
        }
    }
}

impl AcPfOptions {
    /// Check all values, including settings for disabled algorithms. The step
    /// count must fit on 32-bit targets even with both case and flat starts.
    pub fn validate(&self) -> Result<(), String> {
        if !self.tolerance.is_finite() || self.tolerance <= 0.0 {
            return Err("ac_options.tolerance must be finite and positive".into());
        }
        if !self.q_limit_tolerance.is_finite() || self.q_limit_tolerance < 0.0 {
            return Err("ac_options.q_limit_tolerance must be finite and nonnegative".into());
        }
        if self.max_iterations == 0 {
            return Err("ac_options.max_iterations must be at least 1".into());
        }
        if self.max_q_rounds == 0 {
            return Err("ac_options.max_q_rounds must be at least 1".into());
        }
        let steps = self
            .restarts
            .checked_add(2)
            .and_then(|n| n.checked_mul(self.max_q_rounds))
            .and_then(|n| n.checked_mul(self.max_iterations));
        if steps.is_none_or(|n| n > u32::MAX as usize) {
            return Err("ac_options.restarts, max_q_rounds and max_iterations together exceed the portable step count".into());
        }
        Ok(())
    }
}

/// Where an AC OPF starts. Each variant names its source in `from`.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "from", rename_all = "snake_case", deny_unknown_fields)]
#[non_exhaustive]
pub enum OpfStart {
    /// The case's stored voltages and dispatch.
    Case {},
    /// Every voltage at 1 pu and angle zero, every generator at the middle
    /// of its range.
    Flat {},
    /// The voltages of an AC power flow of the case, with its dispatch.
    PowerFlow {},
    /// The dispatch and angles of a DC OPF of the case, voltages at 1 pu.
    DcOpf {},
    /// A previous solution: the `vm`, `va` and `dispatch` blocks of a
    /// response, as it returned them. Anything left out keeps the case's
    /// value.
    Solution {
        #[serde(default)]
        vm: Vec<BusScalar>,
        #[serde(default)]
        va: Vec<BusScalar>,
        #[serde(default)]
        dispatch: Vec<GenDispatch>,
    },
}

impl Default for OpfStart {
    fn default() -> Self {
        Self::Case {}
    }
}

/// Which limits an AC OPF may violate at a cost.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct SoftLimits {
    /// Cost of one per unit of violation in the objective's units: one
    /// system base of MVA over a rating, 1 pu outside a voltage band, or one
    /// radian outside an angle difference band. Default 1e5.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(extend("exclusiveMinimum" = 0)))]
    pub penalty: Option<f64>,
    /// Soften branch thermal ratings (default true).
    #[serde(default = "yes")]
    pub thermal: bool,
    /// Soften bus voltage bands (default true).
    #[serde(default = "yes")]
    pub voltage: bool,
    /// Soften branch angle difference limits (default true).
    #[serde(default = "yes")]
    pub angle: bool,
}

fn yes() -> bool {
    true
}

impl Default for SoftLimits {
    fn default() -> Self {
        Self {
            penalty: None,
            thermal: true,
            voltage: true,
            angle: true,
        }
    }
}

impl SoftLimits {
    /// The penalty when none is given.
    pub const DEFAULT_PENALTY: f64 = 1e5;
}

/// What an AC OPF minimizes, as `"cost"`, `"losses"` or `"feasibility"`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum OpfObjective {
    /// The generation cost the case declares (a case without cost data has
    /// none, and is solved for feasibility).
    #[default]
    Cost,
    /// Total active generation less the fixed demand: the network's series
    /// and shunt losses, in MW. Generation costs are ignored, and the
    /// response carries no prices.
    Losses,
    /// Nothing: any point that meets every limit. The response carries no
    /// prices.
    Feasibility,
}

/// What kind of limit a soft-limit solve violated.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum LimitKind {
    /// A branch's apparent power over its rating, MVA.
    Thermal,
    /// A bus voltage below its band, pu.
    VoltageMin,
    /// A bus voltage above its band, pu.
    VoltageMax,
    /// A branch angle difference below its band, radians.
    AngleMin,
    /// A branch angle difference above its band, radians.
    AngleMax,
}

/// One limit a soft-limit AC OPF violated. `limit`, `value` and `amount`
/// (how far past the limit) are in the kind's units: MVA, pu or radians.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct LimitViolation {
    pub kind: LimitKind,
    /// The bus, for a voltage limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bus: Option<usize>,
    /// The branch, for a thermal or angle limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uid: Option<String>,
    pub limit: f64,
    pub value: f64,
    pub amount: f64,
}

/// Initialization that produced a converged AC power flow.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum AcPfStartStrategy {
    Case,
    Flat,
    Perturbed,
}

/// Successful AC initialization, including any fallback from the requested start.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct AcPfInitialization {
    pub requested: PowerFlowStart,
    pub used: AcPfStartStrategy,
    /// Starts attempted, including the successful one (one-based).
    pub attempts: usize,
    /// Deterministic perturbation number (one-based), only for `perturbed`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restart: Option<usize>,
}

/// Which aggregate reactive limit caused a PV bus to release its voltage.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum AcPfQLimitSide {
    Lower,
    Upper,
}

/// A PV bus still operating as PQ at the converged AC power flow point.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct AcPfQLimit {
    /// Original bus number.
    pub bus: usize,
    pub side: AcPfQLimitSide,
    /// Aggregate generator output at the enforced limit in MVAr.
    pub qg_mvar: f64,
    /// Voltage magnitude the generators were asked to hold, per unit.
    pub vm_set_pu: f64,
    /// Solved voltage magnitude after releasing voltage control, per unit.
    pub vm_pu: f64,
}

/// The one solve request: a formulation, an operating-point edit set, zero or more
/// caller-supplied linear constraints, and zero or more sensitivity cells. A bare
/// `{"formulation":"acpf"}` (or even `{}`, which defaults to DC OPF) is valid.
///
/// ```json
/// {
///   "formulation": "dcopf",
///   "edits": { "deltas": { "2": 50.0 }, "rates": { "3": -25.0 } },
///   "sensitivities": [
///     { "operand": {"Price":"Active"}, "parameter": {"Demand":"Active"}, "indices": [1] }
///   ]
/// }
/// ```
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct SolveRequest {
    /// DC branch convention. Omitted: inherit the instance, or use the legacy default.
    #[serde(default)]
    pub branch_susceptance_formula: Option<crate::DcFormula>,
    #[serde(default)]
    pub formulation: Problem,
    #[serde(default)]
    pub edits: Edits,
    /// The AC power flow start; `flat` when omitted.
    #[serde(default)]
    pub start: PowerFlowStart,
    /// Caller-supplied linear constraints, enforced by the DC OPF only. Every
    /// other formulation refuses a request that carries any. Sensitivity cells
    /// differentiate the program with them, and `ConstraintLimit` differentiates
    /// with respect to their limits.
    #[serde(default)]
    pub constraints: Vec<LinearConstraint>,
    /// Which limits the DC OPF or AC OPF carries, and whether a DC OPF finds
    /// the binding thermal limits lazily (an AC OPF refuses `lazy`). Other
    /// formulations refuse it; omitted, every declared limit is enforced.
    #[serde(default)]
    pub limits: Option<LimitOptions>,
    /// Zero or more sensitivity cells, computed against the solved system in request
    /// order. Ignored by a build without the `sensitivity` feature.
    #[cfg(feature = "sensitivity")]
    #[serde(default)]
    pub sensitivities: Vec<SensRequest>,
}

/// A request with optional AC power flow or AC OPF controls. Its JSON fields share
/// the top level with the base request. Native callers can keep constructing
/// the original [`SolveRequest`] and add controls only when needed.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct ControlledRequest {
    #[serde(flatten)]
    pub request: SolveRequest,
    /// What an AC OPF minimizes (AC OPF only). Omitted, the generation cost.
    #[serde(default)]
    pub objective: Option<OpfObjective>,

    /// AC power flow only. Omit to use [`AcPfOptions::default`].
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "ac_options_object"
    )]
    pub ac_options: Option<AcPfOptions>,
    /// Include the final switched PV buses in [`SolveOutput::q_limits`] (AC power flow only).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub report_q_limits: bool,
    /// Limits and tolerances of the nonlinear solve (AC OPF only; other
    /// formulations refuse a request that sets any). Omitted, the defaults.
    #[serde(default)]
    pub solver: Option<SolverSettings>,
    /// Where an AC OPF starts (AC OPF only). Omitted, the case's stored
    /// voltages and dispatch.
    #[serde(default)]
    pub opf_start: Option<OpfStart>,
    /// Let an AC OPF violate limits at a cost and report each violation
    /// (AC OPF only). Omitted, every limit is hard.
    #[serde(default)]
    pub soft_limits: Option<SoftLimits>,
}

// A derived struct also accepts positional arrays, including [] when all
// fields have defaults. Require named settings and retain duplicate-key errors.
fn ac_options_object<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<AcPfOptions>, D::Error> {
    struct Options;
    impl<'de> serde::de::Visitor<'de> for Options {
        type Value = Option<AcPfOptions>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("an ac_options object or null")
        }
        fn visit_unit<E: serde::de::Error>(self) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_map<A: serde::de::MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
            AcPfOptions::deserialize(serde::de::value::MapAccessDeserializer::new(map)).map(Some)
        }
    }
    deserializer.deserialize_any(Options)
}

impl From<SolveRequest> for ControlledRequest {
    fn from(request: SolveRequest) -> Self {
        Self {
            request,
            ..Self::default()
        }
    }
}

/// Validate edit keys against the caller's canonical PowerIO tables before any
/// analysis lowering occurs. The solver view may contain star buses and winding
/// branches synthesized for a three-winding transformer; those rows are valid
/// model axes, but they are not source elements and therefore are never edit
/// targets on a public API.
pub(crate) fn validate_canonical_edits(
    net: &BalancedNetwork,
    edits: &Edits,
) -> Result<(), EngineError> {
    validate_edits(net, edits, None)
}

fn validate_edits(
    net: &BalancedNetwork,
    edits: &Edits,
    models: Option<&Models>,
) -> Result<(), EngineError> {
    // Only the identity check is invariant. The requested source rows still
    // need validation on every solve, including after a failed edit.
    let validate = || validate_canonical_identity(net).code(ErrorCode::InvalidInput);
    if let Some(models) = models {
        models.identity.get_or_init(validate).clone()?;
    } else {
        validate()?;
    }
    if edits.deltas.is_empty() && edits.rates.is_empty() {
        return Ok(());
    }
    // One pass builds each lookup the edits need, so validating an edit set is
    // linear in the network, not in the network times the edits. The first row
    // with a key wins, as a scan would find it.
    let keyed = |keys: &HashMap<ElementKey, f64>| {
        keys.keys()
            .fold((false, false), |(ids, uids), key| match key {
                ElementKey::Id(_) => (true, uids),
                ElementKey::Uid(_) => (ids, true),
            })
    };
    let (bus_ids, bus_uids) = keyed(&edits.deltas);
    let (_, branch_uids) = keyed(&edits.rates);
    let mut bus_by_id: HashMap<usize, &powerio::Bus> = HashMap::new();
    if bus_ids {
        for bus in net.buses() {
            bus_by_id.entry(bus.id.0).or_insert(bus);
        }
    }
    let mut bus_by_uid: HashMap<&str, &powerio::Bus> = HashMap::new();
    if bus_uids {
        for bus in net.buses() {
            if let Some(uid) = bus.uid.as_deref() {
                bus_by_uid.entry(uid).or_insert(bus);
            }
        }
    }
    let mut branch_by_uid: HashMap<&str, usize> = HashMap::new();
    if branch_uids {
        for (row, branch) in net.branches().iter().enumerate() {
            if let Some(uid) = branch.uid.as_deref() {
                branch_by_uid.entry(uid).or_insert(row);
            }
        }
    }
    for (bus, mw) in sorted_deltas(&edits.deltas) {
        if !mw.is_finite() {
            return Err(coded(
                ErrorCode::InvalidRequest,
                format!("demand delta for bus {bus} must be finite"),
            ));
        }
        let target = match bus {
            ElementKey::Id(id) if *id <= 0 => {
                return Err(coded(
                    ErrorCode::InvalidRequest,
                    "demand delta bus must be positive",
                ));
            }
            ElementKey::Id(id) => usize::try_from(*id)
                .ok()
                .and_then(|id| bus_by_id.get(&id).copied()),
            ElementKey::Uid(uid) => bus_by_uid.get(uid.as_str()).copied(),
        };
        let Some(target) = target else {
            return Err(coded(
                ErrorCode::UnknownElement,
                format!("unknown demand delta bus {bus}"),
            ));
        };
        if target.kind == powerio::BusType::Isolated {
            return Err(coded(
                ErrorCode::InvalidRequest,
                format!("demand delta bus {bus} is not editable"),
            ));
        }
    }
    let mut analysis: Option<powerio_tx::IndexedNetwork> = None;
    for (branch, mw) in sorted_deltas(&edits.rates) {
        if !mw.is_finite() {
            return Err(coded(
                ErrorCode::InvalidRequest,
                format!("rating delta for branch {branch} must be finite"),
            ));
        }
        let target = match branch {
            ElementKey::Id(id) if *id <= 0 => {
                return Err(coded(
                    ErrorCode::InvalidRequest,
                    "rating delta branch must be positive",
                ));
            }
            ElementKey::Id(id) => usize::try_from(*id)
                .ok()
                .and_then(|id| id.checked_sub(1))
                .filter(|&row| row < net.branches().len()),
            ElementKey::Uid(uid) => branch_by_uid.get(uid.as_str()).copied(),
        };
        let Some(row) = target else {
            return Err(coded(
                ErrorCode::UnknownElement,
                format!("unknown rating delta branch {branch}"),
            ));
        };
        // PowerIO's analysis predicate: the branch the preparation keeps.
        // Source branch rows keep their positions in the lowered view.
        let view = analysis.get_or_insert_with(|| powerio_tx::IndexedNetwork::new(net));
        if !view.is_analysis_branch(row) {
            return Err(coded(
                ErrorCode::InvalidRequest,
                format!("rating delta branch {branch} is not editable"),
            ));
        }
    }
    Ok(())
}

/// Require canonical row identity to be unambiguous on each editable axis.
///
/// A bus and a branch may intentionally share a uid because their edit axes are
/// distinct. Two buses (or two branches) may not: key lookup and module
/// persistence would otherwise disagree about which source row the uid names.
/// Missing uids remain valid for callers that use numeric keys.
pub fn validate_canonical_identity(net: &BalancedNetwork) -> Result<(), String> {
    super::model::validate_canonical_identity(net)
}

// ---------------------------------------------------------------------------
// Response
// ---------------------------------------------------------------------------

/// A solve outcome that succeeded. A failed solve is the `Err` arm of a solve entry.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum SolveStatus {
    /// An OPF reached optimality within the solver's tolerances. Check the
    /// `reduced_accuracy` diagnostic for convergence at relaxed tolerances.
    Optimal,
    /// A power flow or local AC OPF solve reached a validated feasible point.
    Feasible,
}

/// What the solved OPF minimized, as PowerIO declared it for the case. A case
/// with no generator cost data declares a feasibility problem: the reported
/// `objective` is then zero by construction and prices and limit multipliers
/// are left out, because any feasible point is optimal and they are not unique.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ObjectiveKind {
    /// Total generator cost, in the case's cost units.
    Cost,
    /// No cost was declared, or the request asked for any feasible point;
    /// the solve found a feasible operating point.
    Feasibility,
    /// The network's active losses, in MW (an AC OPF whose request's
    /// `objective` is `losses`).
    Losses,
}

impl ObjectiveKind {
    /// The wire name: `cost`, `feasibility` or `losses`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Cost => "cost",
            Self::Feasibility => "feasibility",
            Self::Losses => "losses",
        }
    }

    /// The kind of the objective a PowerIO OPF instance declares, read as the
    /// solvers read it: no terms is a feasibility problem, the network's
    /// generator cost alone is a cost problem. `None` for any other
    /// declaration, which the balanced OPF solvers refuse.
    ///
    /// Use it with `instance.objective()` when calling a typed entry point
    /// that returns a bare [`SolveResponse`].
    pub fn declared(objective: &powerio_prob::Objective) -> Option<Self> {
        match objective.terms() {
            [] => Some(Self::Feasibility),
            [powerio_prob::ObjectiveTerm::NetworkGeneratorCost] => Some(Self::Cost),
            _ => None,
        }
    }

    /// The kind of a prepared objective. `None` for a declaration this
    /// engine version does not know.
    pub(crate) fn of(objective: powerio_matrix::PreparedObjective) -> Option<Self> {
        match objective {
            powerio_matrix::PreparedObjective::NetworkGeneratorCost => Some(Self::Cost),
            powerio_matrix::PreparedObjective::Feasibility => Some(Self::Feasibility),
            _ => None,
        }
    }
}

/// Read the objective declaration without solving or guessing from its value.
#[cfg(feature = "sensitivity")]
pub(crate) fn module_objective_kind(
    module_json: &str,
    formulation: Problem,
) -> Result<Option<ObjectiveKind>, String> {
    if !matches!(
        formulation,
        Problem::DcOpf | Problem::Socwr | Problem::Acopf
    ) {
        return Ok(None);
    }
    let module = crate::ir::deserialize_module(module_json)?;
    Ok(match module.into_value() {
        powerio::PioValue::BalancedNetwork(network) => {
            let instance = DcOpfInstance::from_network(network).map_err(|e| e.to_string())?;
            ObjectiveKind::declared(instance.objective())
        }
        powerio::PioValue::DcOpfInstance(instance) => ObjectiveKind::declared(instance.objective()),
        powerio::PioValue::AcOpfInstance(instance) => ObjectiveKind::declared(instance.objective()),
        _ => None,
    })
}

/// A solve result as the JSON entry points and adapters emit it: every
/// [`SolveResponse`] field at the top level, plus facts about the solved
/// problem that the response does not hold.
///
/// `objective_kind` is derived from the problem each time a result is emitted,
/// never stored: it says whether the OPF minimized a declared generator cost
/// or only looked for a feasible point. It is present for every OPF
/// formulation (`dcopf`, `socwr`, `acopf`) and absent for power flows.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct SolveOutput {
    #[serde(flatten)]
    pub response: SolveResponse,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub objective_kind: Option<ObjectiveKind>,
    /// PV buses still switched to PQ. Present only for an AC power flow
    /// with [`ControlledRequest::report_q_limits`], empty if none switched.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub q_limits: Option<Vec<AcPfQLimit>>,
    /// The reference policy an AC power flow solved under
    /// ([`AcPfOptions::reference_policy`]). Absent for other formulations.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference_policy: Option<AcPfReferencePolicy>,
    /// The limits a soft-limit AC OPF violated (`soft_limits` requests
    /// only; empty when it met them all).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit_violations: Option<Vec<LimitViolation>>,
    /// What those violations cost in the objective; `objective` is the
    /// generation cost alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub violation_cost: Option<f64>,
    /// The solver log, when the request's `solver.print_level` asked for
    /// one (AC OPF only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub solver_log: Option<String>,
    /// The raw POUNCE options the request set (`solver.pounce_options`), as
    /// the solver read them: part of the result's provenance.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pounce_options: Option<std::collections::BTreeMap<String, String>>,
}

impl SolveOutput {
    pub fn new(response: SolveResponse, objective_kind: Option<ObjectiveKind>) -> Self {
        Self {
            response,
            objective_kind,
            q_limits: None,
            reference_policy: None,
            limit_violations: None,
            violation_cost: None,
            solver_log: None,
            pounce_options: None,
        }
    }
}

/// The convergence record. OPF paths carry the full interior-point trace (for the
/// solve-card sparkline); the AC power flow carries its Newton count and final
/// mismatch. Untagged: the OPF arm serializes to the same bare array the DC OPF
/// always returned.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(untagged)]
pub enum Iterations {
    /// Interior-point iterate trace (dcopf / socwr).
    Ipm(Vec<SolveIteration>),
    /// Total Newton steps across all Q-limit rounds and starts (including
    /// failed starts) and final infinity-norm mismatch in pu (acpf).
    Newton { count: usize, residual: f64 },
    /// Nonlinear-program diagnostics. The primal residual is Tellegen's
    /// independent maximum P/Q balance mismatch in MW/MVAr; other residuals
    /// are separated by family below or reported by POUNCE.
    Nlp {
        nlp_iterations: usize,
        primal_residual: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        residuals: Option<Box<AcOpfResiduals>>,
        solver_status: String,
        solver_constraint_violation: f64,
        solver_kkt_error: f64,
        model_fingerprint: String,
        /// Status before recovery; absent in older responses.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        base_solver_status: Option<String>,
        /// Base plus every retry, including rejected attempts.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        total_nlp_iterations: Option<usize>,
        /// Restoration entries in the selected solve (not the whole ladder).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        restoration_calls: Option<usize>,
        /// Restoration entries in the original solve, even when a retry wins.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        base_restoration_calls: Option<usize>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        recovery_attempts: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        recovered_by: Option<String>,
    },
}

/// Independent AC OPF checks, with units stated per family. Objective agreement
/// is separate from primal feasibility. Bounds are evaluated only when selected.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct AcOpfResiduals {
    pub active_balance_mw: f64,
    pub reactive_balance_mvar: f64,
    pub voltage_bounds_pu: f64,
    pub active_generation_bounds_mw: f64,
    pub reactive_generation_bounds_mvar: f64,
    pub reference_angles_rad: f64,
    pub angle_limits_rad: f64,
    pub thermal_limits_mva: f64,
    pub piecewise_epigraph_cost: f64,
    pub objective_relative_error: f64,
}

/// A scalar keyed by original bus id (LMP, voltage, angle, squared magnitude).
/// `uid` is the bus's powerio row uid when the solved network carried one, so an
/// overlay can re-key on stable identity instead of the positional id.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct BusScalar {
    pub bus: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uid: Option<String>,
    pub value: f64,
}

/// A nodal net injection (MW / MVAr), keyed by original bus id (plus the row uid
/// when carried, as in [`BusScalar`]). Injections describe the net nodal power balance.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct BusInjection {
    pub bus: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uid: Option<String>,
    pub p: f64,
    pub q: f64,
}

/// A branch-indexed voltage product, in squared per unit.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct BranchScalar {
    pub branch: usize,
    pub value: f64,
}

/// Basis of the dimensionless branch utilization, with the rating in MW or MVA.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum LoadingBasis {
    Mw,
    Mva,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum RatingSource {
    Stated,
    Synthesized,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum LoadingEnd {
    From,
    To,
    Both,
}

/// Interpretation of `loading`, independent of economic binding or enforcement.
/// An absent rating means no known equipment limit, even if a numerical solver
/// fallback produced a finite utilization. Older responses omit this object.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct BranchLoading {
    pub basis: LoadingBasis,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rating: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rating_source: Option<RatingSource>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limiting_end: Option<LoadingEnd>,
}

/// Power entering a modeled branch at each terminal (MW and MVAr). DC reports
/// only `pf`. Use `loading_info` to check the rating behind the loading ratio.
/// `branch` is the one-based row in the expanded network, including open rows
/// in the count. A source `uid` is optional. Join by identity, since an open
/// branch has no flow row and a reported zero is a valid measurement.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct BranchFlow {
    pub branch: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uid: Option<String>,
    pub pf: f64,
    pub loading: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loading_info: Option<BranchLoading>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub qf: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pt: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub qt: Option<f64>,
}

/// Active generators in source order. AC power flow recovers dispatch from
/// the solved bus balance and the generators' schedules and reactive ranges.
/// DC results omit reactive power.
#[derive(Clone, PartialEq, Copy, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct GenDispatch {
    /// One-based generator row in the original network, including offline rows in the count.
    pub gen: usize,
    /// Original bus identity, allowing exact aggregation of co-located dispatch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bus: Option<usize>,
    /// Active generation in MW.
    pub pg: f64,
    /// Reactive generation in MVAr on AC paths.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub qg: Option<f64>,
}

/// One solve of a DC OPF run under [`LimitOptions`]: the program it solved and
/// how the solution met the enforceable thermal limits. A run without lazy
/// enforcement has one round.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct LimitRound {
    /// Thermal limits the round's program enforced.
    pub enforced: usize,
    /// Enforceable limits the round's solution violated; zero on the last round.
    pub violated: usize,
    /// Limits added for the next round: the unenforced ones the flows violate
    /// or meet, and those loaded at or above `near_binding`.
    pub added: usize,
    /// The largest loading over the enforceable limits, as a fraction.
    pub max_loading: f64,
    /// Variables and constraint rows of the round's program.
    pub variables: usize,
    pub rows: usize,
    /// Interior-point iterations of the round's solve.
    pub ipm_iterations: usize,
}

/// A DC OPF branch's thermal constraint in the final solved program.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct BranchConstraintResult {
    pub branch: usize,
    pub enforced: bool,
    /// An enforced bound is met to the solver's reporting tolerance.
    pub binding: bool,
    /// Objective decrease per additional MW of symmetric rating. Only present
    /// for an enforced row with an economic objective.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub relief_per_mw: Option<f64>,
}

/// The solved state of one [`LinearConstraint`], in request order. `value`,
/// `lower`, and `upper` are MW; `shadow_price` is in objective units per MW, the
/// same units as `lmp`.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ConstraintResult {
    pub id: String,
    /// Branches in the resolved row, including flows implied by injection terms.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub branches: Vec<usize>,
    /// `sum(coefficient * quantity)` at the solution.
    pub value: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lower: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub upper: Option<f64>,
    /// The objective decrease per MW the binding limit is raised:
    /// `-d objective / d limit`. Positive when the upper limit binds, negative
    /// when the lower limit binds, zero when neither does. A bus's price then
    /// differs from its island's reference bus's by `-shadow_price` times the
    /// change in `value` per MW injected at the bus and withdrawn at that reference.
    /// Absent when the declared objective gives prices no economic meaning, as
    /// for `lmp`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shadow_price: Option<f64>,
    /// `value` sits at a limit, within solver tolerance. Always true for an
    /// equality.
    pub binding: bool,
}

/// A finding about how the solve treated the network, such as an island left out
/// because nothing supplies it. `code` is stable for programs; `message` is for
/// people. `buses` names the original ids of the buses concerned.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct SolveDiagnostic {
    /// Known unserved active load in MW, for an island the model de-energized.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unserved_mw: Option<f64>,
    /// `island_deenergized`: an island with no in-service generator was left
    /// out of the solve; its buses carry no results and its load is unserved.
    /// The message is PowerIO's finding; for an island an HVDC line fed, it
    /// names the lines taken out of service with the island and the power
    /// they scheduled into it.
    /// `island_reference_designated`: a supplied island stated no reference bus,
    /// so the bus of its largest generator became the island's reference.
    /// `island_reference_demoted`: a reference bus hosts no in-service
    /// generator, so the solve does not hold it as a reference while its
    /// island keeps another. Every balanced solve reports it.
    /// `island_extra_reference`: the AC power flow found several reference
    /// buses in one island and kept the first as its slack; the others hold
    /// their voltage magnitude as PV (or PQ) buses. The AC power flow makes
    /// these changes only under the `designate` reference policy; `stated`
    /// holds every stated reference at its voltage and angle, and refuses an
    /// island it cannot solve as stated ([`AcPfReferencePolicy`]).
    /// `BUILD.HVDC.FIXED_INJECTION`: PowerIO's statement of what the in-service
    /// HVDC lines inject as fixed transfers at their terminal buses.
    /// `BUILD.HVDC.TERMINAL_INACTIVE`: an in-service HVDC line has a terminal bus
    /// outside the solve, so neither end injects; `buses` are its two terminals.
    /// `TRANSFORM.INSTANCE.ASSUMPTION`: a bus coded PV has no in service
    /// generator to hold its voltage, so the AC power flow solves for that
    /// voltage; `buses` is the bus.
    /// `reduced_accuracy`: the conic solver met only its reduced tolerances.
    /// `settings_ignored`: a reopened Study could not apply some or all of the
    /// calculation settings its saved module recorded, such as an option this
    /// engine does not know; engine defaults stand in for what was dropped.
    pub code: String,
    pub message: String,
    pub buses: Vec<usize>,
}

/// The formulation-agnostic solve result. A superset: every block is optional, and
/// each formulation fills what it produces. Powers are MW/MVAr, nodal values are
/// in objective units per selected power unit, angles radians, `vm` per unit, and
/// `w = |V|^2` per unit squared. Element ids
/// are the original bus/branch/generator ids, so the frontend joins straight onto
/// its case.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct SolveResponse {
    /// Resolved DC convention; absent for AC results and older saved responses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch_susceptance_formula: Option<crate::DcFormula>,
    /// The formulation that produced this, echoed for the client.
    pub formulation: Problem,
    pub status: SolveStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub objective: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub iterations: Option<Iterations>,
    /// Successful AC power-flow start. Absent for other formulations and legacy results.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initialization: Option<AcPfInitialization>,
    /// Active nodal price when the solved OPF declares a network generator
    /// cost objective. Feasibility solves leave this absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lmp: Option<Vec<BusScalar>>,
    /// Reactive nodal price. Always `None` in this build; the field is retained for
    /// wire-format stability.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lmp_q: Option<Vec<BusScalar>>,
    /// Voltage magnitude, per unit (ACPF or square root of SOCWR squared magnitude).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vm: Option<Vec<BusScalar>>,
    /// Voltage angle, radians (every path except socwr, which is W-space).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub va: Option<Vec<BusScalar>>,
    /// Squared voltage magnitude `w = |V|^2`, per unit squared (socwr). The conic
    /// relaxation does not guarantee a globally consistent set of voltage angles.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub w: Option<Vec<BusScalar>>,
    /// Real and imaginary oriented branch voltage products (SOCWR).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wr: Option<Vec<BranchScalar>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wi: Option<Vec<BranchScalar>>,
    /// Nodal injections (acpf), MW/MVAr.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub injections: Option<Vec<BusInjection>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flows: Option<Vec<BranchFlow>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dispatch: Option<Vec<GenDispatch>>,
    /// The request's linear constraints, in request order (dcopf). Absent when
    /// the request stated none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub constraints: Option<Vec<ConstraintResult>>,
    /// Thermal constraint state and marginal relief, when exposed by the formulation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub branch_constraints: Option<Vec<BranchConstraintResult>>,
    /// How the solve treated the network's islands. Empty, and omitted, when
    /// every island is supplied and referenced as stated.
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub diagnostics: Vec<SolveDiagnostic>,
    /// The solves a DC OPF ran under the request's `limits` (dcopf with
    /// `limits` only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit_rounds: Option<Vec<LimitRound>>,
    /// One self-describing matrix per requested cell, in request order. Each carries
    /// its own row/column element ids and the served-unit label.
    #[cfg(feature = "sensitivity")]
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub sensitivities: Vec<SensitivityMatrix>,
}

// ---------------------------------------------------------------------------
// The driver
// ---------------------------------------------------------------------------

/// Parse a network for crate tests, solve the requested formulation at `base + edits`,
/// attach every requested sensitivity cell, and return the [`SolveResponse`] as JSON.
#[cfg(test)]
pub(crate) fn solve_test_network_json(
    network_json: &str,
    request_json: &str,
) -> Result<String, String> {
    let net: BalancedNetwork = serde_json::from_str(network_json).map_err(|e| e.to_string())?;
    let request: ControlledRequest = if request_json.trim().is_empty() {
        ControlledRequest::default()
    } else {
        serde_json::from_str(request_json).map_err(|e| format!("bad request JSON: {e}"))?
    };
    let req = &request.request;
    request.validate_formulation()?;
    #[cfg(feature = "sensitivity")]
    if request.ac_options.is_some() || request.report_q_limits {
        crate::model::islands::require_stated_references(
            &net,
            crate::model::islands::StatedReferences::Network,
            request.ac_options.unwrap_or_default().reference_policy,
        )?;
        let instance =
            super::model::AcNetwork::infer_pf_instance(net).map_err(|e| e.to_string())?;
        let output = solve_ac_pf_with_settings(&instance, &request)?;
        return serde_json::to_string(&output).map_err(|e| e.to_string());
    }
    #[cfg(feature = "acopf")]
    if req.formulation == Problem::Acopf {
        let instance = AcOpfInstance::from_network(net).map_err(|error| error.to_string())?;
        let output = solve_ac_opf_with_settings(&instance, &request).map_err(String::from)?;
        return serde_json::to_string(&output).map_err(|e| e.to_string());
    }
    let resp = solve_network(&net, req)?;
    serde_json::to_string(&resp).map_err(|e| e.to_string())
}

/// Solve a PowerIO stored module. A balanced network is promoted to the
/// default problem instance for the requested formulation; a stored DC or AC
/// OPF instance keeps its declared objective and constraint selections.
///
/// The JSON is a [`SolveOutput`]: the [`SolveResponse`] fields plus
/// `objective_kind` for an OPF.
pub fn solve_module_json(module_json: &str, request_json: &str) -> Result<String, String> {
    solve_module_json_cancellable(module_json, request_json, None)
}

/// As [`solve_module_json`], with an [`EngineError`] that carries a stable
/// code beside the same message.
pub fn solve_module_output_json(
    module_json: &str,
    request_json: &str,
) -> Result<String, EngineError> {
    solve_module_output_json_cancellable(module_json, request_json, None)
}

pub(crate) fn solve_module_json_cancellable(
    module_json: &str,
    request_json: &str,
    cancel: Option<Arc<AtomicBool>>,
) -> Result<String, String> {
    solve_module_output_json_cancellable(module_json, request_json, cancel).map_err(String::from)
}

pub(crate) fn solve_module_output_json_cancellable(
    module_json: &str,
    request_json: &str,
    cancel: Option<Arc<AtomicBool>>,
) -> Result<String, EngineError> {
    match solve_module_with(module_json, request_json, SolveControl::from(cancel), false)? {
        SolveOutcome::Solved(output) => serde_json::to_string(&output).code(ErrorCode::Internal),
        SolveOutcome::Stopped(stopped) => Err(stopped.to_error()),
    }
}

/// As [`solve_module_output_json`], under `control`: the JSON of a
/// [`SolveOutcome`], `{"outcome": "solved", ...}` with the solution or
/// `{"outcome": "stopped", ...}` with the last point of an AC OPF solve that
/// the control or a `solver` limit stopped. Other formulations poll the
/// control's stop flag only.
pub fn solve_module_controlled_json(
    module_json: &str,
    request_json: &str,
    control: SolveControl,
) -> Result<String, EngineError> {
    serde_json::to_string(&solve_module_controlled(
        module_json,
        request_json,
        control,
    )?)
    .code(ErrorCode::Internal)
}

/// As [`solve_module_controlled_json`], returning the [`SolveOutcome`].
pub fn solve_module_controlled(
    module_json: &str,
    request_json: &str,
    control: SolveControl,
) -> Result<SolveOutcome, EngineError> {
    solve_module_with(module_json, request_json, control, true)
}

fn solve_module_with(
    module_json: &str,
    request_json: &str,
    control: SolveControl,
    keep_stopped: bool,
) -> Result<SolveOutcome, EngineError> {
    if !keep_stopped {
        control.check_cancelled()?;
    }
    let module = crate::ir::deserialize_module(module_json).code(ErrorCode::InvalidInput)?;
    let request = read_request(request_json, &control)?;
    let source = module.into_value();
    require_source_references(&source, &request)?;
    let value = promote(source, &request.request)?;
    solve_value(&value, &request, control, keep_stopped, None)
}

/// Check a bare network's own references under the AC power flow's reference
/// policy before [`promote`] infers an instance from it, since inference
/// already designates the references `stated` refuses to. A typed instance is
/// checked where it is solved.
#[cfg_attr(not(feature = "sensitivity"), allow(unused_variables))]
fn require_source_references(
    source: &PioValue,
    request: &ControlledRequest,
) -> Result<(), EngineError> {
    match source {
        #[cfg(feature = "sensitivity")]
        PioValue::BalancedNetwork(network) if request.request.formulation == Problem::AcPf => {
            crate::model::islands::require_stated_references(
                network,
                crate::model::islands::StatedReferences::Network,
                request.ac_options.unwrap_or_default().reference_policy,
            )
        }
        _ => Ok(()),
    }
}

/// A parsed PowerIO module for repeated solves. The last formulation and DC
/// convention retain their unedited model. A new request gets its own workspace,
/// including when two threads solve the same module at once.
pub struct PreparedModule {
    source: PioValue,
    current: Mutex<Option<Arc<PreparedProblem>>>,
}

struct PreparedProblem {
    formulation: Problem,
    formula: Option<crate::DcFormula>,
    value: PioValue,
    models: Models,
}

impl PreparedModule {
    /// Parse a stored module once. Preparation waits for the first request
    /// because a balanced network can supply several different problems.
    pub fn from_json(module_json: &str) -> Result<Self, EngineError> {
        let module = crate::ir::deserialize_module(module_json).code(ErrorCode::InvalidInput)?;
        Ok(Self {
            source: module.into_value(),
            current: Mutex::new(None),
        })
    }

    /// As [`solve_module_controlled`], using the retained input. The lock covers
    /// only problem selection. Solving and progress callbacks may re-enter.
    pub fn solve_controlled(
        &self,
        request_json: &str,
        control: SolveControl,
    ) -> Result<SolveOutcome, EngineError> {
        let request = read_request(request_json, &control)?;
        require_source_references(&self.source, &request)?;
        let req = &request.request;
        let problem = {
            let mut current = self.current.lock().unwrap_or_else(|err| err.into_inner());
            match current.as_ref() {
                Some(problem)
                    if problem.formulation == req.formulation
                        && problem.formula == req.branch_susceptance_formula =>
                {
                    Arc::clone(problem)
                }
                _ => {
                    let problem = Arc::new(PreparedProblem {
                        formulation: req.formulation,
                        formula: req.branch_susceptance_formula,
                        value: promote(self.source.clone(), req)?,
                        models: Models::default(),
                    });
                    *current = Some(Arc::clone(&problem));
                    problem
                }
            }
        };
        solve_value(
            &problem.value,
            &request,
            control,
            true,
            Some(&problem.models),
        )
    }
}

// A problem uses at most one of these cells. Only immutable base data enters
// them. Exact AC OPF retains its typed instance and builds a fresh nonlinear
// problem from the edited network, starts and limits for each solve.
#[derive(Default)]
struct Models {
    identity: OnceLock<Result<(), EngineError>>,
    dc: Base<DcNetwork>,
    #[cfg(feature = "sensitivity")]
    ac: Base<super::model::AcNetwork>,
}

type Base<T> = OnceLock<Result<Box<T>, EngineError>>;

fn lower<T: Clone>(
    base: Option<&Base<T>>,
    build: impl FnOnce() -> Result<T, String>,
) -> Result<T, EngineError> {
    let Some(base) = base else {
        // A one-shot caller takes the built model directly.
        return build().code(ErrorCode::InvalidInput);
    };
    base.get_or_init(|| build().map(Box::new).code(ErrorCode::InvalidInput))
        .as_deref()
        .cloned()
        .map_err(Clone::clone)
}

fn read_request(
    request_json: &str,
    control: &SolveControl,
) -> Result<ControlledRequest, EngineError> {
    let request: ControlledRequest = if request_json.trim().is_empty() {
        ControlledRequest::default()
    } else {
        serde_json::from_str(request_json).map_err(|error| {
            coded(
                ErrorCode::InvalidRequest,
                format!("bad request JSON: {error}"),
            )
        })?
    };
    let req = &request.request;
    request.validate_formulation()?;
    if req.formulation != Problem::Acopf {
        control.check_cancelled()?;
    }
    Ok(request)
}

// A stored instance already declares its objective, constraints or bus
// specifications. Only a bare network takes defaults from the request.
fn promote(source: PioValue, req: &SolveRequest) -> Result<PioValue, EngineError> {
    let PioValue::BalancedNetwork(network) = source else {
        return Ok(source);
    };
    Ok(match req.formulation {
        Problem::DcOpf => PioValue::DcOpfInstance(
            DcOpfInstance::from_network(network)
                .code(ErrorCode::InvalidInput)?
                .with_branch_susceptance_formula(
                    req.branch_susceptance_formula.unwrap_or_default().into(),
                ),
        ),
        #[cfg(feature = "sensitivity")]
        Problem::AcPf => PioValue::AcPfInstance(
            super::model::AcNetwork::infer_pf_instance(network).code(ErrorCode::InvalidInput)?,
        ),
        #[cfg(feature = "conic")]
        Problem::Socwr => PioValue::AcOpfInstance(
            AcOpfInstance::from_network(network).code(ErrorCode::InvalidInput)?,
        ),
        #[cfg(feature = "acopf")]
        Problem::Acopf => PioValue::AcOpfInstance(
            AcOpfInstance::from_network(network).code(ErrorCode::InvalidInput)?,
        ),
        _ => PioValue::BalancedNetwork(network),
    })
}

fn solve_value(
    value: &PioValue,
    request: &ControlledRequest,
    control: SolveControl,
    #[cfg_attr(not(feature = "acopf"), allow(unused_variables))] keep_stopped: bool,
    models: Option<&Models>,
) -> Result<SolveOutcome, EngineError> {
    let req = &request.request;
    let output = match value {
        PioValue::BalancedNetwork(network) => solve_network_with(network, req, models)?,
        PioValue::DcOpfInstance(instance) => {
            solve_dc_instance_with(instance, req, control, models)?
        }
        #[cfg(feature = "sensitivity")]
        PioValue::AcPfInstance(instance) => solve_ac_pf_instance_config(
            instance,
            req,
            request.ac_options.unwrap_or_default(),
            request.report_q_limits,
            &control,
            models,
        )?,
        #[cfg(any(feature = "conic", feature = "acopf"))]
        PioValue::AcOpfInstance(instance) => match req.formulation {
            #[cfg(feature = "conic")]
            Problem::Socwr => solve_socwr_with(instance, req, models)?,
            #[cfg(feature = "acopf")]
            Problem::Acopf => return ac_opf_controlled(instance, request, control, keep_stopped),
            _ => return Err(wrong_formulation("an ac_opf_instance", req.formulation)),
        },
        other => {
            return Err(coded(
                ErrorCode::Unsupported,
                format!(
                    "PowerIO module holds {}, which this solve entry does not support",
                    other.type_name()
                ),
            ));
        }
    };
    Ok(SolveOutcome::Solved(Box::new(output)))
}

/// Solve an already-parsed [`BalancedNetwork`] under `req`. Dispatches on the formulation to
/// the matching solver, then runs each requested sensitivity against the matching
/// differentiable system. Problems this build does not include return a clean
/// `Err` rather than degrading silently.
pub(crate) fn solve_network(
    net: &BalancedNetwork,
    req: &SolveRequest,
) -> Result<SolveResponse, String> {
    solve_network_output(net, req)
        .map(|output| output.response)
        .map_err(String::from)
}

/// [`solve_network`] with the coded error and the facts a [`SolveOutput`] adds.
pub(crate) fn solve_network_output(
    net: &BalancedNetwork,
    req: &SolveRequest,
) -> Result<SolveOutput, EngineError> {
    solve_network_with(net, req, None)
}

fn solve_network_with(
    net: &BalancedNetwork,
    req: &SolveRequest,
    models: Option<&Models>,
) -> Result<SolveOutput, EngineError> {
    crate::dc_formula::validate(req.formulation, req.branch_susceptance_formula)
        .code(ErrorCode::Unsupported)?;
    validate_edits(net, &req.edits, models)?;
    match req.formulation {
        Problem::DcOpf => solve_dc_opf(net, req),
        #[cfg(feature = "sensitivity")]
        Problem::DcPf => solve_dc_pf(net, req, models),
        #[cfg(not(feature = "sensitivity"))]
        Problem::DcPf => Err(coded(
            ErrorCode::Unsupported,
            "dcpf requires the `sensitivity` feature",
        )),
        #[cfg(feature = "sensitivity")]
        Problem::AcPf => solve_ac_pf(net, req),
        #[cfg(not(feature = "sensitivity"))]
        Problem::AcPf => Err(coded(
            ErrorCode::Unsupported,
            "acpf requires the `sensitivity` feature",
        )),
        #[cfg(feature = "conic")]
        Problem::Socwr => solve_socwr(net, req),
        #[cfg(not(feature = "conic"))]
        Problem::Socwr => Err(coded(
            ErrorCode::Unsupported,
            "socwr requires the `conic` feature",
        )),
        #[cfg(feature = "acopf")]
        Problem::Acopf => {
            let instance =
                AcOpfInstance::from_network(net.clone()).code(ErrorCode::InvalidInput)?;
            solve_ac_opf_instance_output_cancellable(&instance, req, None)
        }
        #[cfg(not(feature = "acopf"))]
        Problem::Acopf => Err(coded(
            ErrorCode::Unsupported,
            "acopf (full nonlinear AC OPF) requires the `acopf` feature",
        )),
    }
}

/// The message for a typed instance asked to solve as another formulation.
fn wrong_formulation(instance: &str, formulation: Problem) -> EngineError {
    coded(
        ErrorCode::Unsupported,
        format!("{instance} cannot be solved as {formulation:?}"),
    )
}

/// Solve a typed PowerIO DC OPF instance. This is the public numerical entry
/// for callers that already own the problem declaration; the solver workspace
/// and its dense arrays remain private to Tellegen.
pub fn solve_instance(
    instance: &DcOpfInstance,
    req: &SolveRequest,
) -> Result<SolveResponse, String> {
    solve_instance_cancellable(instance, req, None)
}

/// As [`solve_instance`], with cancellation polled by the interior point solve.
pub fn solve_instance_cancellable(
    instance: &DcOpfInstance,
    req: &SolveRequest,
    cancel: Option<Arc<AtomicBool>>,
) -> Result<SolveResponse, String> {
    solve_instance_output_cancellable(instance, req, cancel)
        .map(|output| output.response)
        .map_err(String::from)
}

/// As [`solve_instance`], returning the [`SolveOutput`] (the response plus
/// `objective_kind`) and an [`EngineError`] that carries a stable code.
pub fn solve_instance_output(
    instance: &DcOpfInstance,
    req: &SolveRequest,
) -> Result<SolveOutput, EngineError> {
    solve_instance_output_cancellable(instance, req, None)
}

/// As [`solve_instance_output`], with cancellation polled by the interior
/// point solve.
pub fn solve_instance_output_cancellable(
    instance: &DcOpfInstance,
    req: &SolveRequest,
    cancel: Option<Arc<AtomicBool>>,
) -> Result<SolveOutput, EngineError> {
    solve_dc_instance_with(instance, req, cancel.into(), None)
}

fn solve_dc_instance_with(
    instance: &DcOpfInstance,
    req: &SolveRequest,
    cancel: SolveControl,
    models: Option<&Models>,
) -> Result<SolveOutput, EngineError> {
    if req.formulation != Problem::DcOpf {
        return Err(wrong_formulation("a dc_opf_instance", req.formulation));
    }
    crate::dc_formula::validate(req.formulation, req.branch_susceptance_formula)
        .code(ErrorCode::Unsupported)?;
    validate_edits(instance.network(), &req.edits, models)?;
    crate::dc_formula::validate_instance(instance, req.branch_susceptance_formula)
        .code(ErrorCode::InvalidRequest)?;
    dc_opf_response(
        lower(models.map(|m| &m.dc), || DcNetwork::from_instance(instance))?,
        req,
        cancel,
    )
}

/// Solve a typed PowerIO AC power flow instance. The instance's PQ, PV, and
/// reference specifications define the Newton system; they are not inferred
/// again from the network tables.
#[cfg(feature = "sensitivity")]
pub fn solve_ac_pf_instance(
    instance: &AcPfInstance,
    req: &SolveRequest,
) -> Result<SolveResponse, String> {
    solve_ac_pf_instance_output(instance, req)
        .map(|output| output.response)
        .map_err(String::from)
}

/// As [`solve_ac_pf_instance`], returning the [`SolveOutput`] and an
/// [`EngineError`] that carries a stable code.
#[cfg(feature = "sensitivity")]
pub fn solve_ac_pf_instance_output(
    instance: &AcPfInstance,
    req: &SolveRequest,
) -> Result<SolveOutput, EngineError> {
    solve_ac_pf_instance_config(
        instance,
        req,
        AcPfOptions::default(),
        false,
        &SolveControl::new(),
        None,
    )
}

/// Solve a typed AC power flow instance with per-call [`AcPfOptions`].
/// The base [`SolveRequest`] selects the initial voltages, edits and sensitivities.
#[cfg(feature = "sensitivity")]
pub fn solve_ac_pf_with_settings(
    instance: &AcPfInstance,
    req: &ControlledRequest,
) -> Result<SolveOutput, EngineError> {
    req.validate_formulation()?;
    solve_ac_pf_instance_config(
        instance,
        &req.request,
        req.ac_options.unwrap_or_default(),
        req.report_q_limits,
        &SolveControl::new(),
        None,
    )
}

#[cfg(feature = "sensitivity")]
fn solve_ac_pf_instance_config(
    instance: &AcPfInstance,
    req: &SolveRequest,
    options: AcPfOptions,
    report_q_limits: bool,
    control: &SolveControl,
    models: Option<&Models>,
) -> Result<SolveOutput, EngineError> {
    if req.formulation != Problem::AcPf {
        return Err(wrong_formulation("an ac_pf_instance", req.formulation));
    }
    crate::dc_formula::validate(req.formulation, req.branch_susceptance_formula)
        .code(ErrorCode::Unsupported)?;
    validate_edits(instance.network(), &req.edits, models)?;
    crate::model::islands::require_stated_references(
        instance.network(),
        crate::model::islands::StatedReferences::Specifications(instance.specifications()),
        options.reference_policy,
    )?;
    let (model, solution) = ac_pf_solved_with_options(
        lower(models.map(|m| &m.ac), || {
            super::model::AcNetwork::from_pf_instance(instance)
        })?,
        req,
        options,
        control,
    )?;
    let mut output = SolveOutput::new(ac_pf_assemble(&model, &solution, req)?, None);
    output.q_limits = report_q_limits.then(|| solution.q_limits(&model));
    output.reference_policy = Some(options.reference_policy);
    control.check_cancelled()?;
    Ok(output)
}

/// Solve a typed PowerIO AC OPF instance with the SOCWR relaxation. The
/// private conic workspace retains the instance's objective and active
/// constraint selections.
#[cfg(feature = "conic")]
pub fn solve_ac_instance(
    instance: &AcOpfInstance,
    req: &SolveRequest,
) -> Result<SolveResponse, String> {
    solve_ac_instance_output(instance, req)
        .map(|output| output.response)
        .map_err(String::from)
}

/// As [`solve_ac_instance`], returning the [`SolveOutput`] (the response plus
/// `objective_kind`) and an [`EngineError`] that carries a stable code.
#[cfg(feature = "conic")]
pub fn solve_ac_instance_output(
    instance: &AcOpfInstance,
    req: &SolveRequest,
) -> Result<SolveOutput, EngineError> {
    solve_socwr_with(instance, req, None)
}

#[cfg(feature = "conic")]
fn solve_socwr_with(
    instance: &AcOpfInstance,
    req: &SolveRequest,
    models: Option<&Models>,
) -> Result<SolveOutput, EngineError> {
    if req.formulation != Problem::Socwr {
        return Err(wrong_formulation("an ac_opf_instance", req.formulation));
    }
    crate::dc_formula::validate(req.formulation, req.branch_susceptance_formula)
        .code(ErrorCode::Unsupported)?;
    validate_edits(instance.network(), &req.edits, models)?;
    let (model, solution) = socwr_solved(
        lower(models.map(|m| &m.ac), || {
            super::model::AcNetwork::from_instance(instance)
        })?,
        req,
    )?;
    Ok(SolveOutput::new(
        socwr_assemble(&model, &solution, req)?,
        ObjectiveKind::of(model.objective),
    ))
}

/// Solve a typed PowerIO AC OPF instance with the exact polar POUNCE model.
/// Request edits are rejected until their canonical-instance transformation
/// is implemented. Requested sensitivities differentiate the KKT system of
/// the returned local solution with its active set held fixed, and fail with
/// an error where that derivative is not defined.
#[cfg(feature = "acopf")]
pub fn solve_ac_opf_instance(
    instance: &AcOpfInstance,
    req: &SolveRequest,
) -> Result<SolveResponse, String> {
    solve_ac_opf_instance_cancellable(instance, req, None)
}

/// As [`solve_ac_opf_instance`], with cancellation polled before model
/// construction and once per POUNCE iteration.
#[cfg(feature = "acopf")]
pub fn solve_ac_opf_instance_cancellable(
    instance: &AcOpfInstance,
    req: &SolveRequest,
    cancel: Option<Arc<AtomicBool>>,
) -> Result<SolveResponse, String> {
    solve_ac_opf_instance_output_cancellable(instance, req, cancel)
        .map(|output| output.response)
        .map_err(String::from)
}

/// As [`solve_ac_opf_instance`], returning the [`SolveOutput`] (the response
/// plus `objective_kind`) and an [`EngineError`] that carries a stable code.
#[cfg(feature = "acopf")]
pub fn solve_ac_opf_instance_output(
    instance: &AcOpfInstance,
    req: &SolveRequest,
) -> Result<SolveOutput, EngineError> {
    solve_ac_opf_instance_output_cancellable(instance, req, None)
}

/// As [`solve_ac_opf_instance_output`], with cancellation polled before model
/// construction and once per POUNCE iteration.
#[cfg(feature = "acopf")]
pub fn solve_ac_opf_instance_output_cancellable(
    instance: &AcOpfInstance,
    req: &SolveRequest,
    cancel: Option<Arc<AtomicBool>>,
) -> Result<SolveOutput, EngineError> {
    // This entry point reports a stop as an error, so the solve need not
    // keep the stopped point.
    match ac_opf_controlled(
        instance,
        &req.clone().into(),
        SolveControl::from(cancel),
        false,
    )? {
        SolveOutcome::Solved(output) => Ok(*output),
        SolveOutcome::Stopped(stopped) => Err(stopped.to_error()),
    }
}

/// What a controlled solve returned: a solution, or the last point of a solve
/// stopped before it converged.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "outcome", rename_all = "snake_case")]
#[non_exhaustive]
pub enum SolveOutcome {
    Solved(Box<SolveOutput>),
    Stopped(Box<StoppedSolve>),
}

/// A partial iterate can be inspected without being accepted as a solution.
/// It contains only primal values and independently evaluated residuals.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct StoppedPoint {
    pub status: PointStatus,
    pub formulation: Problem,
    pub objective: Option<f64>,
    pub vm: Option<Vec<BusScalar>>,
    pub va: Option<Vec<BusScalar>>,
    pub dispatch: Option<Vec<GenDispatch>>,
    pub injections: Option<Vec<BusInjection>>,
    pub flows: Option<Vec<BranchFlow>>,
    pub residuals: Option<Box<AcOpfResiduals>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit_violations: Option<Vec<LimitViolation>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub violation_cost: Option<f64>,
    /// The solver log, when the request's `solver.print_level` asked for
    /// one (AC OPF only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub solver_log: Option<String>,
    /// The raw POUNCE options the request set (`solver.pounce_options`), as
    /// the solver read them: part of the result's provenance.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pounce_options: Option<std::collections::BTreeMap<String, String>>,
}

/// A separate wire status prevents interpreting an iterate as a solution.
#[derive(Clone, PartialEq, Copy, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum PointStatus {
    Stopped,
}

/// A stop may precede the first usable iterate. In that case the point,
/// residual and independent feasibility assessment are all absent.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct StoppedSolve {
    pub reason: StopReason,
    pub iterations: usize,
    /// Largest independent residual, including physical limits before
    /// relaxation. Powers are per unit and angles are radians.
    pub max_violation: Option<f64>,
    /// Whether the point passes the fixed primal checks and physical limits.
    /// A feasible iterate has no optimality or price guarantee.
    pub feasible: Option<bool>,
    pub response: Option<StoppedPoint>,
}

impl StoppedSolve {
    #[cfg(feature = "acopf")]
    fn without_point(reason: StopReason, iterations: usize) -> SolveOutcome {
        SolveOutcome::Stopped(Box::new(Self {
            reason,
            iterations,
            max_violation: None,
            feasible: None,
            response: None,
        }))
    }

    /// Convert a stop to the error reported by the original entry points.
    pub fn to_error(&self) -> EngineError {
        let code = match self.reason {
            StopReason::Requested => ErrorCode::Cancelled,
            _ => ErrorCode::NotConverged,
        };
        let opening = match self.reason {
            StopReason::Requested => "AC OPF solve cancelled".to_owned(),
            reason => format!("AC OPF solve {}", reason.describe()),
        };
        let residual = self.max_violation.map_or_else(
            || "before a point was available".to_string(),
            |value| format!("(largest residual {value:.3e} per unit)"),
        );
        coded(
            code,
            format!(
                "{opening} after {} total iterations {residual}",
                self.iterations
            ),
        )
    }
}

/// Solve a native request with settings, reporting a stop as an error.
#[cfg(feature = "acopf")]
pub fn solve_ac_opf_with_settings(
    instance: &AcOpfInstance,
    req: &ControlledRequest,
) -> Result<SolveOutput, EngineError> {
    match ac_opf_controlled(instance, req, SolveControl::new(), false)? {
        SolveOutcome::Solved(output) => Ok(*output),
        SolveOutcome::Stopped(stopped) => Err(stopped.to_error()),
    }
}

/// As [`solve_ac_opf_instance_output`], under `control` (stop flag, deadline,
/// progress observer) and the request's `solver` settings. A solve stopped
/// by the control or by a limit returns [`SolveOutcome::Stopped`] with its
/// last point; every other failure is an error.
#[cfg(feature = "acopf")]
pub fn solve_ac_opf_instance_controlled(
    instance: &AcOpfInstance,
    req: &ControlledRequest,
    control: SolveControl,
) -> Result<SolveOutcome, EngineError> {
    ac_opf_controlled(instance, req, control, true)
}

/// [`solve_ac_opf_instance_controlled`]; `keep_stopped` false reports a stop
/// as an error without tracking the point.
#[cfg(feature = "acopf")]
fn ac_opf_controlled(
    instance: &AcOpfInstance,
    options: &ControlledRequest,
    control: SolveControl,
    keep_stopped: bool,
) -> Result<SolveOutcome, EngineError> {
    let req = &options.request;
    if req.formulation != Problem::Acopf {
        return Err(wrong_formulation("an ac_opf_instance", req.formulation));
    }
    options.validate_formulation()?;
    reject_case_start(req, "acopf")?;
    reject_linear_constraints(&req.constraints, "acopf")?;
    crate::dc_formula::validate(req.formulation, req.branch_susceptance_formula)
        .code(ErrorCode::Unsupported)?;
    validate_canonical_edits(instance.network(), &req.edits)?;
    let materialized;
    let instance = if !req.edits.deltas.is_empty() || !req.edits.rates.is_empty() {
        let net = crate::network_edit::edited_network(instance.network(), &req.edits)?;
        materialized = instance
            .clone()
            .with_network(net)
            .code(ErrorCode::InvalidInput)?;
        &materialized
    } else {
        instance
    };
    let program = ac_opf_program(instance.network(), options)?;
    let settings = options.solver.clone().unwrap_or_default();
    let spelled = (!settings.pounce_options.is_empty()).then(|| settings.pounce_options_spelled());
    settings
        .validate()
        .and_then(|()| super::model::check_solver_settings(&settings))
        .map_err(|message| coded(ErrorCode::OutOfRange, message))?;
    #[cfg(feature = "sensitivity")]
    if options.soft_limits.is_some() && !req.sensitivities.is_empty() {
        // The KKT sensitivities differentiate the hard program; a softened
        // limit row has other derivatives.
        return Err(coded(
            ErrorCode::Unsupported,
            "sensitivities are not available with soft_limits",
        ));
    }
    let control = match settings
        .time_limit_s
        .and_then(|s| std::time::Duration::try_from_secs_f64(s).ok())
    {
        Some(limit) => control.with_time_limit(limit),
        None => control,
    };
    if let Some(reason) = control.should_stop() {
        return Ok(StoppedSolve::without_point(reason, 0));
    }
    let start = ac_opf_start(
        instance,
        options.opf_start.as_ref().unwrap_or(&OpfStart::Case {}),
        req.limits.as_ref(),
        &control,
    );
    if let Some(reason) = control.should_stop() {
        return Ok(StoppedSolve::without_point(reason, 0));
    }
    let start = start?;
    let soft = options
        .soft_limits
        .map(|limits| {
            let penalty = limits.penalty.unwrap_or(SoftLimits::DEFAULT_PENALTY);
            if !(penalty.is_finite() && penalty > 0.0) {
                return Err(coded(
                    ErrorCode::OutOfRange,
                    format!("soft_limits.penalty must be a positive number, not {penalty}"),
                ));
            }
            Ok(super::model::SoftLimitPolicy {
                penalty,
                thermal: limits.thermal,
                voltage: limits.voltage,
                angle: limits.angle,
            })
        })
        .transpose()?;
    let cancel = control.stop_flag();
    let checkpoint = control.checkpoint_interval().map(|_| {
        let network = instance.network().clone();
        Box::new(move |point: &super::model::AcOpfSolved| {
            let response = ac_opf_assemble(&network, point).ok()?;
            let mut checkpoint = stopped_report(point, response, None, StopReason::Requested);
            let response = checkpoint.response.as_mut()?;
            response.flows = None;
            response.injections = None;
            Some(crate::SolveEvent::Checkpoint {
                point: Box::new(checkpoint),
            })
        }) as super::model::CheckpointEvent
    });
    let solved = match super::model::solve_ac_opf_controlled(
        instance,
        control,
        &settings,
        &program,
        &start,
        soft,
        checkpoint,
        keep_stopped,
    ) {
        Ok(solved) => solved,
        Err(super::model::AcOpfFailure::NoPoint(reason, iterations)) => {
            return Ok(StoppedSolve::without_point(reason, iterations));
        }
        Err(super::model::AcOpfFailure::InvalidStart(message)) => {
            return Err(coded(ErrorCode::InvalidRequest, message));
        }
        Err(super::model::AcOpfFailure::Failed(message)) => {
            return Err(coded(
                ac_opf_failure_code(&message, cancel.as_ref()),
                message,
            ));
        }
    };
    #[cfg_attr(not(feature = "sensitivity"), allow(unused_mut))]
    let mut response = ac_opf_assemble(instance.network(), &solved).code(ErrorCode::Internal)?;
    let violations = soft
        .map(|_| limit_violations(instance.network(), &solved))
        .transpose()
        .code(ErrorCode::Internal)?;
    if let Some(reason) = solved.stopped {
        let mut stopped = stopped_report(&solved, response, violations, reason);
        if let Some(point) = &mut stopped.response {
            point.pounce_options = spelled;
        }
        return Ok(SolveOutcome::Stopped(Box::new(stopped)));
    }
    #[cfg(feature = "sensitivity")]
    if !req.sensitivities.is_empty() {
        response.sensitivities = ac_opf_sensitivities(instance.network(), &solved, req)?;
    }
    let objective_kind = match program.goal {
        super::model::AcOpfGoal::Declared => ObjectiveKind::of(solved.preparation.objective),
        super::model::AcOpfGoal::Losses => Some(ObjectiveKind::Losses),
        super::model::AcOpfGoal::Feasibility => Some(ObjectiveKind::Feasibility),
    };
    let mut output = SolveOutput::new(response, objective_kind);
    output.solver_log = solved.log.clone();
    output.pounce_options = spelled;
    output.limit_violations = violations;
    output.violation_cost = solved.violation_cost;
    Ok(SolveOutcome::Solved(Box::new(output)))
}

/// The program an AC OPF request asks for: its objective and the limits
/// its `limits` keep. A `lazy` round is a DC OPF method and is refused.
#[cfg(feature = "acopf")]
fn ac_opf_program(
    network: &BalancedNetwork,
    options: &ControlledRequest,
) -> Result<super::model::ProgramOptions, EngineError> {
    use super::model::{AcOpfGoal, ProgramOptions};
    let req = &options.request;
    let goal = match options.objective.unwrap_or_default() {
        OpfObjective::Cost => AcOpfGoal::Declared,
        OpfObjective::Losses => AcOpfGoal::Losses,
        OpfObjective::Feasibility => AcOpfGoal::Feasibility,
    };
    let Some(limits) = &req.limits else {
        return Ok(ProgramOptions {
            goal,
            ..ProgramOptions::default()
        });
    };
    if limits.lazy.is_some() {
        return Err(coded(
            ErrorCode::Unsupported,
            "lazy limits apply only to dcopf, not acopf",
        ));
    }
    let thermal: Option<super::model::ThermalSelection> = match &limits.thermal {
        ThermalLimits::All => None,
        // An AC OPF never synthesizes a rating: an unrated branch carries an
        // unlimited one, which keeps no row either way.
        ThermalLimits::Rated => Some(Box::new(|prep: &powerio_matrix::AcOpfPreparation| {
            Ok(prep.branches.s_max.iter().map(|s| s.is_finite()).collect())
        })),
        ThermalLimits::Branches(keys) => {
            let keys = keys.clone();
            let network = network.clone();
            Some(Box::new(move |prep: &powerio_matrix::AcOpfPreparation| {
                use super::model::{branch_source_rows, network_branch_ids, uids_for_source_rows};
                let rows = branch_source_rows(&prep.branches.analysis_sources);
                let ids = network_branch_ids(&prep.branches.analysis_rows)?;
                let uids = uids_for_source_rows(&rows, network.branches(), |b| &b.uid, "branch")?;
                let needs_uids = keys.iter().any(|key| matches!(key, ElementKey::Uid(_)));
                let index = KeyIndex::with_uids(&ids, &uids, needs_uids);
                let mut keep = vec![false; ids.len()];
                for key in &keys {
                    let branch = index
                        .get(key)
                        .ok_or_else(|| format!("unknown thermal limit branch {key}"))?;
                    keep[branch] = true;
                }
                Ok(keep)
            }))
        }
    };
    Ok(ProgramOptions {
        goal,
        angle_limits: limits.angle_difference,
        thermal,
    })
}

#[cfg(feature = "acopf")]
fn stopped_report(
    solved: &super::model::AcOpfSolved,
    response: SolveResponse,
    violations: Option<Vec<LimitViolation>>,
    reason: StopReason,
) -> StoppedSolve {
    let residual = solved.residuals.max_violation();
    let feasible = solved.physically_feasible();
    let point = StoppedPoint {
        status: PointStatus::Stopped,
        formulation: response.formulation,
        objective: response.objective,
        vm: response.vm,
        va: response.va,
        dispatch: response.dispatch,
        injections: response.injections,
        flows: response.flows,
        residuals: match response.iterations {
            Some(Iterations::Nlp { residuals, .. }) => residuals,
            _ => None,
        },
        limit_violations: violations,
        violation_cost: solved.violation_cost,
        solver_log: solved.log.clone(),
        pounce_options: None,
    };
    StoppedSolve {
        reason,
        iterations: solved.recovery.total_iterations,
        max_violation: Some(residual),
        feasible: Some(feasible),
        response: Some(point),
    }
}

/// The model's starting point for `start`, solving the power flow or DC OPF
/// it names first.
#[cfg(feature = "acopf")]
fn ac_opf_start(
    instance: &AcOpfInstance,
    start: &OpfStart,
    limits: Option<&LimitOptions>,
    control: &SolveControl,
) -> Result<super::model::StartPoint, EngineError> {
    use super::model::{StartPoint, StartValues};
    let by_bus = |values: &[BusScalar]| values.iter().map(|v| (v.bus, v.value)).collect();
    let values = match start {
        OpfStart::Case {} => return Ok(StartPoint::Case),
        OpfStart::Flat {} => return Ok(StartPoint::Flat),
        OpfStart::PowerFlow {} => {
            #[cfg(feature = "sensitivity")]
            {
                let pf = super::model::AcNetwork::infer_pf_instance(instance.network().clone())
                    .code(ErrorCode::InvalidInput)?;
                let response = solve_ac_pf_instance_config(
                    &pf,
                    &SolveRequest {
                        formulation: Problem::AcPf,
                        ..SolveRequest::default()
                    },
                    AcPfOptions::default(),
                    false,
                    control,
                    None,
                )
                .map_err(|error| {
                    error.map_message(|m| format!("the power flow start did not solve: {m}"))
                })?
                .response;
                StartValues {
                    vm: by_bus(response.vm.as_deref().unwrap_or_default()),
                    va: by_bus(response.va.as_deref().unwrap_or_default()),
                    ..StartValues::default()
                }
            }
            #[cfg(not(feature = "sensitivity"))]
            {
                return Err(coded(
                    ErrorCode::Unsupported,
                    "opf_start \"power_flow\" needs the AC power flow (the `sensitivity` feature)",
                ));
            }
        }
        OpfStart::DcOpf {} => {
            // Preserve the instance selections and apply the same request limits.
            let (dc, _) = instance.to_dc_opf();
            let response = solve_dc_instance_with(
                &dc,
                &SolveRequest {
                    formulation: Problem::DcOpf,
                    limits: limits.cloned(),
                    ..SolveRequest::default()
                },
                control.polling_only(),
                None,
            )
            .map_err(|error| error.map_message(|m| format!("the DC OPF start did not solve: {m}")))?
            .response;
            let buses = instance
                .network()
                .buses()
                .iter()
                .map(|b| (b.id.0, 1.0))
                .collect();
            StartValues {
                vm: buses,
                va: by_bus(response.va.as_deref().unwrap_or_default()),
                pg: response
                    .dispatch
                    .unwrap_or_default()
                    .iter()
                    .map(|d| (d.gen, d.pg))
                    .collect(),
                ..StartValues::default()
            }
        }
        OpfStart::Solution { vm, va, dispatch } => {
            let network = instance.network();
            let buses: HashMap<_, _> = network
                .buses()
                .iter()
                .map(|bus| (bus.id.0, bus.uid.as_deref()))
                .collect();
            let invalid = |what: &str, id| {
                coded(
                    ErrorCode::InvalidRequest,
                    format!("opf_start contains a repeated, unknown or inconsistent {what} {id}"),
                )
            };
            for (name, items) in [("vm bus", vm), ("va bus", va)] {
                let mut seen = std::collections::HashSet::new();
                for item in items {
                    // A three-winding transformer can add a star bus with no
                    // source UID. Check membership after preparing the model.
                    let uid = buses.get(&item.bus).copied().flatten();
                    if !item.value.is_finite()
                        || !seen.insert(item.bus)
                        || (item.uid.is_some() && item.uid.as_deref() != uid)
                    {
                        return Err(invalid(name, item.bus));
                    }
                }
            }
            let mut seen = std::collections::HashSet::new();
            for item in dispatch {
                let Some(generator) = item
                    .gen
                    .checked_sub(1)
                    .and_then(|i| network.generators().get(i))
                else {
                    return Err(invalid("generator", item.gen));
                };
                if !generator.in_service
                    || !item.pg.is_finite()
                    || item.qg.is_some_and(|q| !q.is_finite())
                    || item.bus.is_some_and(|b| b != generator.bus.0)
                    || !seen.insert(item.gen)
                {
                    return Err(invalid("generator", item.gen));
                }
            }
            StartValues {
                from_solution: true,
                vm: by_bus(vm),
                va: by_bus(va),
                pg: dispatch.iter().map(|d| (d.gen, d.pg)).collect(),
                qg: dispatch
                    .iter()
                    .filter_map(|d| d.qg.map(|q| (d.gen, q)))
                    .collect(),
            }
        }
    };
    Ok(StartPoint::Values(values))
}

/// The violations of a soft-limit AC OPF point, by source identity and in
/// engineering units.
#[cfg(feature = "acopf")]
fn limit_violations(
    network: &BalancedNetwork,
    solved: &super::model::AcOpfSolved,
) -> Result<Vec<LimitViolation>, String> {
    use super::model::{
        branch_source_rows, network_branch_ids, uids_for_source_rows, ViolationKind,
    };
    let prep = &solved.preparation;
    let base = prep.base_mva;
    let rows = branch_source_rows(&prep.branches.analysis_sources);
    let branch_ids = network_branch_ids(&prep.branches.analysis_rows)?;
    let branch_uids = uids_for_source_rows(&rows, network.branches(), |b| &b.uid, "branch")?;
    let bus_uids = uids_for_source_rows(&prep.bus_source_rows, network.buses(), |b| &b.uid, "bus")?;
    Ok(solved
        .violations
        .iter()
        .map(|v| {
            let (kind, scale, on_bus) = match v.kind {
                ViolationKind::Thermal => (LimitKind::Thermal, base, false),
                ViolationKind::VoltageMin => (LimitKind::VoltageMin, 1.0, true),
                ViolationKind::VoltageMax => (LimitKind::VoltageMax, 1.0, true),
                ViolationKind::AngleMin => (LimitKind::AngleMin, 1.0, false),
                ViolationKind::AngleMax => (LimitKind::AngleMax, 1.0, false),
            };
            LimitViolation {
                kind,
                bus: on_bus.then(|| prep.bus_ids[v.index].0),
                branch: (!on_bus).then(|| branch_ids[v.index]),
                uid: if on_bus {
                    bus_uids[v.index].clone()
                } else {
                    branch_uids[v.index].clone()
                },
                limit: v.limit * scale,
                value: v.value * scale,
                amount: v.amount * scale,
            }
        })
        .collect())
}

/// The code for a failed AC OPF solve. The nonlinear solver reports failures
/// as messages, so this reads the cancel flag first and then the fixed
/// openings that solver writes; anything else is the model refusing the
/// instance before the solve started.
#[cfg(feature = "acopf")]
fn ac_opf_failure_code(message: &str, cancel: Option<&Arc<AtomicBool>>) -> ErrorCode {
    let cancelled = cancel.is_some_and(|flag| flag.load(std::sync::atomic::Ordering::Relaxed));
    if cancelled || message.starts_with("AC OPF solve cancelled") {
        ErrorCode::Cancelled
    } else if message.starts_with("POUNCE AC OPF stopped with")
        || message.starts_with("POUNCE returned ")
        || message.starts_with("AC OPF solve stopped at")
    {
        // A local solver's infeasibility report is not a proof, so it is
        // reported as a solve that did not converge.
        ErrorCode::NotConverged
    } else if message.starts_with("could not configure POUNCE")
        || message.starts_with("could not initialize POUNCE")
    {
        ErrorCode::Internal
    } else {
        ErrorCode::InvalidInput
    }
}

/// The requested sensitivity cells of one accepted AC OPF point.
#[cfg(all(feature = "acopf", feature = "sensitivity"))]
fn ac_opf_sensitivities(
    network: &BalancedNetwork,
    solved: &super::model::AcOpfSolved,
    req: &SolveRequest,
) -> Result<Vec<SensitivityMatrix>, EngineError> {
    use super::model::{network_branch_ids, source_position_ids};
    let prep = &solved.preparation;
    if prep.objective != powerio_matrix::PreparedObjective::NetworkGeneratorCost
        && req
            .sensitivities
            .iter()
            .any(|cell| matches!(cell.operand, Operand::Price(_)))
    {
        return Err(coded(
            ErrorCode::Unsupported,
            "price sensitivity requires a network_generator_cost objective",
        ));
    }
    let ids = super::sens::AcOpfElementIds {
        bus: prep.bus_ids.iter().map(|bus| bus.0).collect(),
        branch: network_branch_ids(&prep.branches.analysis_rows).code(ErrorCode::Internal)?,
        generator: source_position_ids(
            &prep.generators.source_rows,
            network.generators().len(),
            "generator",
        )
        .code(ErrorCode::Internal)?,
    };
    let system = super::sens::AcOpfKkt::new(solved, ids).code(ErrorCode::Unsupported)?;
    run_cells(&system, &req.sensitivities)
}

#[cfg(feature = "acopf")]
fn bound_violation(values: &[f64], lower: &[f64], upper: &[f64], active: &[bool]) -> f64 {
    values
        .iter()
        .zip(lower)
        .zip(upper)
        .zip(active)
        .filter(|(_, active)| **active)
        .map(|(((&value, &lower), &upper), _)| (lower - value).max(value - upper).max(0.0))
        .fold(0.0, f64::max)
}

#[cfg(feature = "acopf")]
pub(crate) fn ac_opf_assemble(
    network: &BalancedNetwork,
    solved: &super::model::AcOpfSolved,
) -> Result<SolveResponse, String> {
    use super::model::{branch_source_rows, network_branch_ids, uids_for_source_rows};
    let prep = &solved.preparation;
    let base = prep.base_mva;
    let bus_ids = prep.bus_ids.iter().map(|bus| bus.0).collect::<Vec<_>>();
    let bus_uids = uids_for_source_rows(&prep.bus_source_rows, network.buses(), |b| &b.uid, "bus")?;
    let injections = zip_injections(
        &bus_ids,
        &bus_uids,
        &solved.p_injection,
        &solved.q_injection,
        base,
    );
    // Nodal prices are the marginal cost of demand, so they exist only for
    // the economic objective. Per unit to objective units per MW or MVAr.
    let prices = solved
        .nodal_prices()
        .filter(|_| prep.objective == powerio_matrix::PreparedObjective::NetworkGeneratorCost)
        .map(|(active, reactive)| {
            let served = |values: Vec<f64>| -> Vec<f64> {
                values.into_iter().map(|value| value / base).collect()
            };
            (
                zip_bus(&bus_ids, &bus_uids, &served(active)),
                zip_bus(&bus_ids, &bus_uids, &served(reactive)),
            )
        });
    let (lmp, lmp_q) = match prices {
        Some((active, reactive)) => (Some(active), Some(reactive)),
        None => (None, None),
    };
    let branch_source_rows = branch_source_rows(&prep.branches.analysis_sources);
    let branch_ids = network_branch_ids(&prep.branches.analysis_rows)?;
    let branch_uids = uids_for_source_rows(
        &branch_source_rows,
        network.branches(),
        |b| &b.uid,
        "branch",
    )?;
    let flows = ac_branch_flows(
        &branch_ids,
        &branch_uids,
        &solved.p_from,
        &solved.q_from,
        &solved.p_to,
        &solved.q_to,
        &prep.branches.s_max,
        &prep
            .branches
            .s_max
            .iter()
            .map(|rate| rate.is_finite())
            .collect::<Vec<_>>(),
        base,
    );
    let dispatch = prep
        .generators
        .source_rows
        .iter()
        .enumerate()
        .filter_map(|(dense, &row)| {
            Some(GenDispatch {
                gen: row? + 1,
                bus: Some(prep.bus_ids[prep.generators.bus_of_gen[dense]].0),
                pg: solved.pg[dense] * base,
                qg: Some(solved.qg[dense] * base),
            })
        })
        .collect();
    Ok(SolveResponse {
        branch_susceptance_formula: None,
        initialization: None,
        formulation: Problem::Acopf,
        // A locally converged nonconvex NLP is independently feasible, but
        // does not establish global optimality.
        status: SolveStatus::Feasible,
        objective: Some(solved.objective),
        iterations: Some(Iterations::Nlp {
            nlp_iterations: usize::try_from(solved.iterations).unwrap_or(0),
            primal_residual: solved
                .residuals
                .active_balance
                .max(solved.residuals.reactive_balance)
                * base,
            residuals: Some(Box::new(AcOpfResiduals {
                active_balance_mw: solved.residuals.active_balance * base,
                reactive_balance_mvar: solved.residuals.reactive_balance * base,
                voltage_bounds_pu: bound_violation(
                    &solved.vm,
                    &prep.buses.vm_min,
                    &prep.buses.vm_max,
                    &prep.buses.voltage_bound_active,
                ),
                active_generation_bounds_mw: bound_violation(
                    &solved.pg,
                    &prep.generators.pmin,
                    &prep.generators.pmax,
                    &prep.generators.capability_active,
                ) * base,
                reactive_generation_bounds_mvar: bound_violation(
                    &solved.qg,
                    &prep.generators.qmin,
                    &prep.generators.qmax,
                    &prep.generators.capability_active,
                ) * base,
                reference_angles_rad: solved.residuals.reference_angles,
                angle_limits_rad: solved.residuals.angle_limits,
                thermal_limits_mva: solved.residuals.thermal_limits * base,
                piecewise_epigraph_cost: solved.residuals.piecewise_epigraph,
                objective_relative_error: solved.residuals.objective,
            })),
            solver_status: solved.solver_status.upstream_name().to_owned(),
            solver_constraint_violation: solved.solver_constraint_violation,
            solver_kkt_error: solved.solver_kkt_error,
            model_fingerprint: solved.fingerprint.clone(),
            base_solver_status: Some(solved.recovery.base_status.clone()),
            total_nlp_iterations: Some(solved.recovery.total_iterations),
            restoration_calls: Some(solved.recovery.restoration_calls),
            base_restoration_calls: Some(solved.recovery.base_restoration_calls),
            recovery_attempts: solved.recovery.attempts.clone(),
            recovered_by: solved.recovery.promoted_by.clone(),
        }),
        lmp,
        lmp_q,
        vm: Some(zip_bus(&bus_ids, &bus_uids, &solved.vm)),
        va: Some(zip_bus(&bus_ids, &bus_uids, &solved.va)),
        w: None,
        wr: None,
        wi: None,
        injections: Some(injections),
        flows: Some(flows),
        dispatch: Some(dispatch),
        diagnostics: if solved.stopped.is_none()
            && prep.objective == powerio_matrix::PreparedObjective::NetworkGeneratorCost
            && solved.dual.is_none()
        {
            vec![SolveDiagnostic {
                code: "acopf_prices_unavailable".into(),
                message: format!(
                    "The dispatch passed the physical checks. Prices and sensitivities require finite multipliers and an unscaled KKT error at most 1e-6 (observed {:.3e}).",
                    solved.solver_kkt_error
                ),
                buses: Vec::new(),
                unserved_mw: None,
            }]
        } else {
            Vec::new()
        },
        constraints: None,
        branch_constraints: None,
        limit_rounds: None,
        #[cfg(feature = "sensitivity")]
        sensitivities: Vec::new(),
    })
}

fn solve_dc_opf(net: &BalancedNetwork, req: &SolveRequest) -> Result<SolveOutput, EngineError> {
    let dc = DcNetwork::from_network_with_formula(
        net,
        req.branch_susceptance_formula.unwrap_or_default().into(),
    )
    .code(ErrorCode::InvalidInput)?;
    dc_opf_response(dc, req, SolveControl::new())
}

/// Apply the request's operating-point edits to an owned [`DcNetwork`] and solve the
/// DC OPF, returning the perturbed model alongside its solution. Kept separate from
/// [`dc_opf_assemble`] so a [`Study`](crate::study::Study) can retain the solved
/// model + solution and build a `DcKkt` for first-order previews without re-solving.
pub(crate) fn dc_opf_solved(
    mut dc: DcNetwork,
    req: &SolveRequest,
    cancel: impl Into<SolveControl>,
) -> Result<(DcNetwork, super::problem::DcOpfSolution), EngineError> {
    dc.allow_shed = false;
    dispatch_dc(dc, req, cancel)
}

fn dispatch_dc(
    mut dc: DcNetwork,
    req: &SolveRequest,
    cancel: impl Into<SolveControl>,
) -> Result<(DcNetwork, super::problem::DcOpfSolution), EngineError> {
    let cancel = cancel.into();
    cancel.check_cancelled()?;
    reject_case_start(req, "dcopf")?;
    apply_demand_deltas(&mut dc, &req.edits.deltas)?;
    apply_rating_deltas(&mut dc, &req.edits.rates)?;
    apply_linear_constraints(&mut dc, &req.constraints)?;
    let Some(limits) = &req.limits else {
        let sol = dc_opf_cancellable(&dc, cancel)?;
        return Ok((dc, sol));
    };
    let enforceable = apply_limit_options(&mut dc, limits)?;
    let sol = match &limits.lazy {
        None => {
            let mut sol = dc_opf_cancellable(&dc, cancel)?;
            let mut round = limit_round(&dc, &sol, &enforceable);
            round.added = 0;
            sol.limit_rounds = Some(vec![round]);
            sol
        }
        Some(lazy) => {
            let sol = solve_with_lazy_limits(&mut dc, &enforceable, lazy, cancel)?;
            #[cfg(feature = "sensitivity")]
            {
                dc.lazy_thermal_limits = Some(enforceable);
            }
            sol
        }
    };
    Ok((dc, sol))
}

#[path = "load_service.rs"]
pub mod load_service;

/// Apply a request's [`LimitOptions`] to the model's constraint masks, and
/// return the thermal limits it allows the program to enforce.
pub(crate) fn apply_limit_options(
    dc: &mut DcNetwork,
    limits: &LimitOptions,
) -> Result<Vec<bool>, EngineError> {
    if !limits.angle_difference {
        dc.angle_bound_active.fill(false);
    }
    match &limits.thermal {
        ThermalLimits::All => {}
        ThermalLimits::Rated => {
            for (active, &rated) in dc.thermal_limit_active.iter_mut().zip(&dc.thermal_rated) {
                *active &= rated;
            }
        }
        ThermalLimits::Branches(keys) => {
            let needs_uids = keys.iter().any(|key| matches!(key, ElementKey::Uid(_)));
            let idx = KeyIndex::with_uids(&dc.branch_ids, &dc.branch_uids, needs_uids);
            let mut selected = vec![false; dc.m];
            for key in keys {
                let e = idx.get(key).ok_or_else(|| {
                    coded(
                        ErrorCode::UnknownElement,
                        format!("unknown thermal limit branch {key}"),
                    )
                })?;
                selected[e] = true;
            }
            for (active, &keep) in dc.thermal_limit_active.iter_mut().zip(&selected) {
                *active &= keep;
            }
        }
    }
    if let Some(lazy) = &limits.lazy {
        if lazy.max_rounds == 0 {
            return Err(coded(
                ErrorCode::OutOfRange,
                "lazy limits need at least one round",
            ));
        }
        if !(lazy.near_binding > 0.0 && lazy.near_binding <= 1.0) {
            return Err(coded(
                ErrorCode::OutOfRange,
                "lazy near_binding must be in (0, 1]",
            ));
        }
    }
    Ok(dc.thermal_limit_active.clone())
}

/// A flow exceeds its limit by more than this fraction of the limit.
const LIMIT_VIOLATION_TOL: f64 = 1e-6;

/// Summarize one solve against the enforceable thermal limits. `added` counts
/// the limits the next lazy round would add: the violated ones and, when any is
/// violated, the unenforced ones at or above `near_binding` (filled in by the
/// caller; zero here).
fn limit_round(
    dc: &DcNetwork,
    sol: &super::problem::DcOpfSolution,
    enforceable: &[bool],
) -> LimitRound {
    let (variables, rows) = super::problem::dc_opf_size(dc);
    let mut violated = 0;
    let mut max_loading = 0.0_f64;
    for (e, _) in enforceable.iter().enumerate().filter(|&(_, &on)| on) {
        if dc.fmax[e] == 0.0 {
            // Zero capacity has no loading ratio. Test its flow in per unit.
            violated += usize::from(sol.f[e].abs() > LIMIT_VIOLATION_TOL);
            continue;
        }
        let loading = sol.f[e].abs() / dc.fmax[e];
        max_loading = max_loading.max(loading);
        if loading > 1.0 + LIMIT_VIOLATION_TOL {
            violated += 1;
        }
    }
    LimitRound {
        enforced: dc
            .thermal_limit_active
            .iter()
            .filter(|&&active| active)
            .count(),
        violated,
        added: 0,
        max_loading,
        variables,
        rows,
        ipm_iterations: sol.iterations.len(),
    }
}

/// Lazy thermal limits: start with none enforced, and after each solve add every
/// enforceable limit the flows violate or meet together with the unenforced ones
/// loaded at or above `near_binding`, until a solve leaves every unenforced limit
/// strictly slack. A solution that violates none of the limits it was not held
/// to is optimal for the program with all of them, since adding satisfied rows
/// cannot improve a relaxation's optimum. Requiring the omitted limits to be
/// slack, not merely satisfied, also makes the last round's program carry every
/// limit that binds at the optimum, so the KKT system built from it, which
/// treats an omitted limit as absent, has the full program's derivatives. Leaves
/// `dc` with the last round's limits enforced.
fn solve_with_lazy_limits(
    dc: &mut DcNetwork,
    enforceable: &[bool],
    lazy: &LazyLimits,
    cancel: SolveControl,
) -> Result<super::problem::DcOpfSolution, EngineError> {
    dc.thermal_limit_active.fill(false);
    // An unenforced limit loaded at least this much is met: it joins the next
    // round even when nothing is violated.
    let met = 1.0 - LIMIT_VIOLATION_TOL;
    let mut rounds = Vec::new();
    loop {
        let mut sol = dc_opf_cancellable(dc, cancel.polling_only()).map_err(|error| {
            error.map_message(|message| format!("lazy limit round {}: {message}", rounds.len() + 1))
        })?;
        let mut round = limit_round(dc, &sol, enforceable);
        let unenforced_at = |e: usize, threshold: f64| {
            // A zero-flow limit is always either binding or violated.
            enforceable[e]
                && !dc.thermal_limit_active[e]
                && (dc.fmax[e] == 0.0 || sol.f[e].abs() / dc.fmax[e] >= threshold)
        };
        let met_unenforced = (0..dc.m).filter(|&e| unenforced_at(e, met)).count();
        if round.violated == 0 && met_unenforced == 0 {
            rounds.push(round);
            sol.limit_rounds = Some(rounds);
            return Ok(sol);
        }
        if rounds.len() + 1 >= lazy.max_rounds {
            let message = if round.violated > 0 {
                format!(
                    "lazy thermal limits still violate {} limit(s) after {} round(s)",
                    round.violated, lazy.max_rounds
                )
            } else {
                format!(
                    "lazy thermal limits still leave {met_unenforced} limit(s) at their limit \
                     unenforced after {} round(s)",
                    lazy.max_rounds
                )
            };
            return Err(coded(ErrorCode::NotConverged, message));
        }
        let threshold = lazy.near_binding.min(met);
        let added: Vec<usize> = (0..dc.m).filter(|&e| unenforced_at(e, threshold)).collect();
        for e in added {
            dc.thermal_limit_active[e] = true;
            round.added += 1;
        }
        rounds.push(round);
    }
}

pub(crate) const REDUCED_ACCURACY: &str = "reduced_accuracy";

fn conic_diagnostics(network: &[SolveDiagnostic], optimal: bool) -> Vec<SolveDiagnostic> {
    let mut diagnostics = network.to_vec();
    if !optimal {
        diagnostics.push(SolveDiagnostic {
            code: REDUCED_ACCURACY.to_owned(),
            message: "The solver met only its reduced tolerances. Check power balance and prices before using this result.".to_owned(),
            buses: Vec::new(),
            unserved_mw: None,
        });
    }
    diagnostics
}

/// Assemble the DC OPF [`SolveResponse`] (and any requested sensitivity cells) from a
/// solved model. Shared by the one-shot path and the cached [`Study`] path.
#[cfg_attr(not(feature = "sensitivity"), allow(unused_variables))]
pub(crate) fn dc_opf_assemble(
    dc: &DcNetwork,
    sol: &super::problem::DcOpfSolution,
    req: &SolveRequest,
) -> Result<SolveResponse, EngineError> {
    let base = dc.base_mva;

    #[cfg(feature = "sensitivity")]
    if dc.objective != powerio_matrix::PreparedObjective::NetworkGeneratorCost
        && req
            .sensitivities
            .iter()
            .any(|cell| matches!(cell.operand, Operand::Price(_)))
    {
        return Err(coded(
            ErrorCode::Unsupported,
            "price sensitivity requires a network_generator_cost objective",
        ));
    }

    #[cfg(feature = "sensitivity")]
    let sensitivities = run_cells(
        &super::sens::DcKkt::new(dc, sol).map_err(sens_error)?,
        &req.sensitivities,
    )?;

    let lmp_is_economic = dc.objective == powerio_matrix::PreparedObjective::NetworkGeneratorCost;
    let lmp = lmp_is_economic.then(|| {
        let values = sol.nodal_marginal_values(base);
        zip_bus(&dc.bus_ids, &dc.bus_uids, &values)
    });

    Ok(SolveResponse {
        branch_susceptance_formula: Some(dc.formula),
        initialization: None,
        formulation: Problem::DcOpf,
        status: SolveStatus::Optimal,
        objective: Some(sol.objective),
        iterations: Some(Iterations::Ipm(sol.iterations.clone())),
        lmp,
        lmp_q: None,
        vm: None,
        va: Some(zip_bus(&dc.bus_ids, &dc.bus_uids, &sol.va)),
        w: None,
        wr: None,
        wi: None,
        injections: None,
        flows: Some(dc_branch_flows(
            &dc.branch_ids,
            &dc.branch_uids,
            &sol.f,
            &dc.fmax,
            &dc.thermal_rated,
            base,
        )),
        dispatch: Some(zip_gen_pg(dc, &sol.pg, base)),
        constraints: (!dc.linear_rows.is_empty())
            .then(|| linear_constraint_results(dc, sol, lmp_is_economic)),
        branch_constraints: Some(branch_constraint_results(dc, sol, lmp_is_economic)),
        diagnostics: conic_diagnostics(&dc.diagnostics, sol.optimal),
        limit_rounds: sol.limit_rounds.clone(),
        #[cfg(feature = "sensitivity")]
        sensitivities,
    })
}

/// Solve the DC OPF for an owned private workspace and assemble the response.
fn dc_opf_response(
    dc: DcNetwork,
    req: &SolveRequest,
    cancel: SolveControl,
) -> Result<SolveOutput, EngineError> {
    let (dc, sol) = dc_opf_solved(dc, req, cancel)?;
    Ok(SolveOutput::new(
        dc_opf_assemble(&dc, &sol, req)?,
        ObjectiveKind::of(dc.objective),
    ))
}

#[cfg(feature = "sensitivity")]
fn solve_dc_pf(
    net: &BalancedNetwork,
    req: &SolveRequest,
    models: Option<&Models>,
) -> Result<SolveOutput, EngineError> {
    // Flow limits do not constrain a power flow, so a rating edit cannot enter
    // the model, and neither can a linear constraint.
    reject_rating_deltas(&req.edits.rates, "dcpf")?;
    reject_case_start(req, "dcpf")?;
    reject_linear_constraints(&req.constraints, "dcpf")?;
    reject_limit_options(req, "dcpf")?;
    // The DC power flow has no sensitivity system here. Refuse a request for
    // one instead of returning an empty list as if it had been answered.
    if !req.sensitivities.is_empty() {
        return Err(coded(
            ErrorCode::Unsupported,
            "sensitivities are not supported by dcpf; request them with dcopf or acpf",
        ));
    }
    let mut dc = lower(models.map(|m| &m.dc), || {
        DcNetwork::from_network_with_formula(
            net,
            req.branch_susceptance_formula.unwrap_or_default().into(),
        )
    })?;
    let base = dc.base_mva;
    apply_demand_deltas(&mut dc, &req.edits.deltas)?;

    // Per-unit generation per dense bus at the generator setpoints. The model
    // withdraws the (edited) load itself; the slack absorbs the imbalance, and
    // its generation entry is recomputed, not echoed.
    let input_power_base = net.per_unit_base();
    let pg = (0..dc.k)
        .map(|j| {
            dc.gen_source_rows[j]
                .map(|row| net.generators()[row].pg / input_power_base)
                .ok_or_else(|| format!("generator column {j} has no source row"))
        })
        .collect::<Result<Vec<f64>, String>>()
        .code(ErrorCode::Internal)?;
    let generation = powerio_matrix::calc_bus_totals(dc.n, &dc.gen_bus, &pg);
    let sol = super::problem::dc_pf(&dc, &generation).code(ErrorCode::NotConverged)?;

    let response = SolveResponse {
        branch_susceptance_formula: Some(dc.formula),
        initialization: None,
        formulation: Problem::DcPf,
        status: SolveStatus::Feasible,
        objective: None,
        iterations: None,
        lmp: None,
        lmp_q: None,
        vm: None,
        va: Some(zip_bus(&dc.bus_ids, &dc.bus_uids, &sol.va)),
        w: None,
        wr: None,
        wi: None,
        injections: None,
        flows: Some(dc_branch_flows(
            &dc.branch_ids,
            &dc.branch_uids,
            &sol.f,
            &dc.fmax,
            &dc.thermal_rated,
            base,
        )),
        dispatch: None,
        constraints: None,
        branch_constraints: None,
        diagnostics: dc.diagnostics.clone(),
        limit_rounds: None,
        sensitivities: Vec::new(),
    };
    Ok(SolveOutput::new(response, None))
}

#[cfg(feature = "sensitivity")]
fn solve_ac_pf(net: &BalancedNetwork, req: &SolveRequest) -> Result<SolveOutput, EngineError> {
    // The network's own AC model has no HVDC term. With in-service HVDC lines,
    // solve PowerIO's power flow instance, whose bus specifications state each
    // line's transfer as fixed injections.
    // ZIP and exponential loads are solved exactly inside the Newton iteration.
    let acnet = if net.hvdc().iter().any(|line| line.in_service) {
        let instance = super::model::AcNetwork::infer_pf_instance(net.clone())
            .code(ErrorCode::InvalidInput)?;
        super::model::AcNetwork::from_pf_instance(&instance).code(ErrorCode::InvalidInput)?
    } else {
        super::model::AcNetwork::from_network_pf(net).code(ErrorCode::InvalidInput)?
    };
    let (acnet, sol) = ac_pf_solved(acnet, req)?;
    Ok(SolveOutput::new(ac_pf_assemble(&acnet, &sol, req)?, None))
}

/// Apply the request's demand edits to an owned [`AcNetwork`] and solve the AC power
/// flow, returning the perturbed model and its solution (retained for previews).
#[cfg(feature = "sensitivity")]
pub(crate) fn ac_pf_solved(
    acnet: super::model::AcNetwork,
    req: &SolveRequest,
) -> Result<(super::model::AcNetwork, super::problem::AcPfSolution), EngineError> {
    ac_pf_solved_with_options(acnet, req, AcPfOptions::default(), &SolveControl::new())
}

#[cfg(feature = "sensitivity")]
pub(crate) fn ac_pf_solved_with_options(
    mut acnet: super::model::AcNetwork,
    req: &SolveRequest,
    options: AcPfOptions,
    control: &SolveControl,
) -> Result<(super::model::AcNetwork, super::problem::AcPfSolution), EngineError> {
    if acnet.has_remote_voltage_control {
        return Err(coded(
            ErrorCode::Unsupported,
            "acpf does not yet support a generator regulating a remote bus",
        ));
    }
    if options.reference_policy == AcPfReferencePolicy::Stated {
        acnet.hold_every_reference();
    }
    reject_rating_deltas(&req.edits.rates, "acpf")?;
    reject_linear_constraints(&req.constraints, "acpf")?;
    reject_limit_options(req, "acpf")?;
    apply_demand_deltas_ac(&mut acnet, &req.edits.deltas)?;
    let sol = super::problem::ac_pf_controlled(
        &super::formulation::AcPolar::new(),
        &acnet,
        req.start,
        options,
        control,
    )?;
    Ok((acnet, sol))
}

/// Assemble the AC power flow [`SolveResponse`] (and sensitivity cells) from a solved
/// model. Shared by the one-shot path and the cached [`Study`] path.
#[cfg(feature = "sensitivity")]
pub(crate) fn ac_pf_assemble(
    acnet: &super::model::AcNetwork,
    sol: &super::problem::AcPfSolution,
    req: &SolveRequest,
) -> Result<SolveResponse, EngineError> {
    let base = acnet.base_mva;
    let [pf, qf, pt, qt] = crate::emit::ac_terminal_flows(acnet, sol);
    let (pg, qg) = sol.dispatch(acnet)?;
    let sensitivities = run_cells(&super::sens::AcNewton::new(acnet, sol), &req.sensitivities)?;

    Ok(SolveResponse {
        branch_susceptance_formula: None,
        initialization: Some(sol.initialization),
        formulation: Problem::AcPf,
        status: SolveStatus::Feasible,
        objective: None,
        iterations: Some(Iterations::Newton {
            count: sol.iterations,
            residual: sol.residual,
        }),
        lmp: None,
        lmp_q: None,
        vm: Some(zip_bus(&acnet.bus_ids, &acnet.bus_uids, &sol.vm)),
        va: Some(zip_bus(&acnet.bus_ids, &acnet.bus_uids, &sol.va)),
        w: None,
        wr: None,
        wi: None,
        injections: Some(zip_injections(
            &acnet.bus_ids,
            &acnet.bus_uids,
            &sol.p,
            &sol.q,
            base,
        )),
        flows: Some(ac_branch_flows(
            &acnet.branch_ids,
            &acnet.branch_uids,
            &pf,
            &qf,
            &pt,
            &qt,
            &acnet.rate_a,
            &acnet.thermal_rated,
            base,
        )),
        dispatch: Some(zip_gen_pq(acnet, &pg, &qg, base)),
        constraints: None,
        branch_constraints: None,
        diagnostics: acnet.diagnostics.clone(),
        limit_rounds: None,
        sensitivities,
    })
}

#[cfg(feature = "conic")]
fn solve_socwr(net: &BalancedNetwork, req: &SolveRequest) -> Result<SolveOutput, EngineError> {
    let (acnet, sol) = socwr_solved(
        super::model::AcNetwork::from_network(net).code(ErrorCode::InvalidInput)?,
        req,
    )?;
    Ok(SolveOutput::new(
        socwr_assemble(&acnet, &sol, req)?,
        ObjectiveKind::of(acnet.objective),
    ))
}

/// Apply the request's demand edits to an owned [`AcNetwork`] and solve the SOCWR
/// relaxation, returning the perturbed model and its solution (retained for previews).
/// Kept separate from [`socwr_assemble`] so a [`Study`](crate::study::Study) can retain
/// the solved model + solution and build a `ConicKkt` without re-solving.
#[cfg(feature = "conic")]
pub(crate) fn socwr_solved(
    mut acnet: super::model::AcNetwork,
    req: &SolveRequest,
) -> Result<(super::model::AcNetwork, super::problem::SocWrSolution), EngineError> {
    reject_case_start(req, "socwr")?;
    reject_linear_constraints(&req.constraints, "socwr")?;
    reject_limit_options(req, "socwr")?;
    apply_demand_deltas_ac(&mut acnet, &req.edits.deltas)?;
    apply_rating_deltas_ac(&mut acnet, &req.edits.rates)?;
    let sol = super::problem::socwr_opf(&acnet)?;
    Ok((acnet, sol))
}

/// Assemble the SOCWR [`SolveResponse`] (and sensitivity cells) from a solved model.
/// Shared by the one-shot path and the cached [`Study`] path.
#[cfg(feature = "conic")]
pub(crate) fn socwr_assemble(
    acnet: &super::model::AcNetwork,
    sol: &super::problem::SocWrSolution,
    req: &SolveRequest,
) -> Result<SolveResponse, EngineError> {
    use super::sens::ConicKkt;
    let base = acnet.base_mva;

    if acnet.objective != powerio_matrix::PreparedObjective::NetworkGeneratorCost
        && req
            .sensitivities
            .iter()
            .any(|cell| matches!(cell.operand, Operand::Price(_)))
    {
        return Err(coded(
            ErrorCode::Unsupported,
            "price sensitivity requires a network_generator_cost objective",
        ));
    }

    let sensitivities = {
        let sys = ConicKkt::new(acnet, sol).map_err(sens_error)?;
        run_cells(&sys, &req.sensitivities)?
    };

    Ok(SolveResponse {
        branch_susceptance_formula: None,
        initialization: None,
        formulation: Problem::Socwr,
        status: SolveStatus::Optimal,
        objective: Some(sol.objective),
        iterations: Some(Iterations::Ipm(sol.iterations.clone())),
        lmp: (acnet.objective == powerio_matrix::PreparedObjective::NetworkGeneratorCost)
            .then(|| zip_scaled(&acnet.bus_ids, &acnet.bus_uids, &sol.lmp, 1.0 / base)),
        lmp_q: (acnet.objective == powerio_matrix::PreparedObjective::NetworkGeneratorCost)
            .then(|| zip_scaled(&acnet.bus_ids, &acnet.bus_uids, &sol.lmp_q, 1.0 / base)),
        vm: Some(zip_bus(
            &acnet.bus_ids,
            &acnet.bus_uids,
            &sol.w.iter().map(|w| w.sqrt()).collect::<Vec<_>>(),
        )),
        va: None,
        w: Some(zip_bus(&acnet.bus_ids, &acnet.bus_uids, &sol.w)),
        wr: Some(
            acnet
                .branch_ids
                .iter()
                .zip(&sol.wr)
                .map(|(&branch, &value)| BranchScalar { branch, value })
                .collect(),
        ),
        wi: Some(
            acnet
                .branch_ids
                .iter()
                .zip(&sol.wi)
                .map(|(&branch, &value)| BranchScalar { branch, value })
                .collect(),
        ),
        injections: None,
        flows: Some(ac_branch_flows(
            &acnet.branch_ids,
            &acnet.branch_uids,
            &sol.pf,
            &sol.qf,
            &sol.pt,
            &sol.qt,
            &acnet.rate_a,
            &acnet.thermal_rated,
            base,
        )),
        dispatch: Some(zip_gen_pq(acnet, &sol.pg, &sol.qg, base)),
        constraints: None,
        branch_constraints: None,
        diagnostics: conic_diagnostics(&acnet.diagnostics, sol.optimal),
        limit_rounds: None,
        sensitivities,
    })
}

// ---------------------------------------------------------------------------
// Sensitivity cells
// ---------------------------------------------------------------------------

/// Run each requested cell against the solved system and rescale to served units.
/// Takes `&dyn Differentiable` — the trait object — so every concrete system
/// (`DcKkt`, `AcNewton`, `ConicKkt`) coerces here; the `dyn` boundary is crossed once
/// per cell, never inside the linear algebra.
#[cfg(feature = "sensitivity")]
pub(crate) fn run_cells(
    sys: &dyn Differentiable,
    cells: &[SensRequest],
) -> Result<Vec<SensitivityMatrix>, EngineError> {
    cells
        .iter()
        .map(|c| {
            let mut m = sensitivity(sys, c.operand, c.parameter, c.indices.as_deref(), c.mode)
                .map_err(sens_error)?;
            rescale_to_served(
                &mut m,
                sys.unit_scale(c.operand, c.parameter),
                c.operand,
                c.parameter,
            );
            Ok(m)
        })
        .collect()
}

/// The coded form of a sensitivity error, with its message unchanged.
#[cfg(feature = "sensitivity")]
fn sens_error(error: super::sens::SensError) -> EngineError {
    use super::sens::SensError;
    let code = match &error {
        SensError::Unsupported { .. } => ErrorCode::Unsupported,
        SensError::IndexOutOfRange { .. } => ErrorCode::UnknownElement,
        SensError::InvalidInput(_) => ErrorCode::InvalidRequest,
        _ => ErrorCode::Internal,
    };
    coded(code, error.to_string())
}

/// Apply the per-unit -> served-unit rescale to a sensitivity matrix at the api edge:
/// multiply by the cell's `unit_scale` and stamp the served-unit label.
#[cfg(feature = "sensitivity")]
fn rescale_to_served(m: &mut SensitivityMatrix, scale: f64, op: Operand, par: Parameter) {
    if scale != 1.0 {
        for row in &mut m.values {
            for v in row {
                *v *= scale;
            }
        }
    }
    m.units = served_units_label(op, par);
}

// ---------------------------------------------------------------------------
// Capabilities
// ---------------------------------------------------------------------------

/// What one formulation can do in this binary: whether it is built, the named
/// output blocks it populates, and (when the `sensitivity` feature is on) the
/// operands and parameters it supports. Any (operand, parameter) pair drawn from
/// the two lists is a valid sensitivity cell, so the UI takes the cross product.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ProblemCaps {
    pub formulation: Problem,
    /// Built in this binary.
    pub available: bool,
    /// Output blocks this formulation fills, e.g. `["lmp","va","flows","dispatch"]`.
    pub blocks: Vec<String>,
    /// The [`ConstraintTermKind`]s this formulation accepts in
    /// `SolveRequest.constraints`. Empty when it refuses linear constraints.
    #[serde(default)]
    pub constraints: Vec<ConstraintTermKind>,
    #[cfg(feature = "sensitivity")]
    pub operands: Vec<Operand>,
    #[cfg(feature = "sensitivity")]
    pub parameters: Vec<Parameter>,
}

/// The capability matrix as JSON, so the UI populates formulation/operand/parameter
/// menus and greys out unsupported combinations with no round-trip. The support set
/// is structural (a function of the formulation), so this takes no network. A
/// `#[cfg(test)]` guard probes each system on the bundled 3-bus case and asserts the
/// static lists match the engine, so the matrix cannot silently drift.
pub fn capabilities_json() -> String {
    serde_json::to_string(&formulation_caps()).unwrap_or_else(|e| e.to_string())
}

fn formulation_caps() -> Vec<ProblemCaps> {
    vec![
        ProblemCaps {
            formulation: Problem::DcPf,
            available: cfg!(feature = "sensitivity"),
            blocks: ["va", "flows"].map(str::to_owned).to_vec(),
            constraints: vec![],
            #[cfg(feature = "sensitivity")]
            operands: vec![],
            #[cfg(feature = "sensitivity")]
            parameters: vec![],
        },
        ProblemCaps {
            formulation: Problem::DcOpf,
            available: true,
            blocks: ["lmp", "va", "flows", "dispatch"]
                .map(str::to_owned)
                .to_vec(),
            constraints: vec![
                ConstraintTermKind::BranchFlow,
                ConstraintTermKind::BusInjection,
                ConstraintTermKind::Generator,
            ],
            #[cfg(feature = "sensitivity")]
            operands: vec![
                Operand::Price(Power::Active),
                Operand::Dispatch(Power::Active),
                Operand::Flow {
                    power: Power::Active,
                    end: End::From,
                },
                Operand::Voltage(VoltageKind::Angle),
            ],
            #[cfg(feature = "sensitivity")]
            parameters: vec![
                Parameter::Demand(Power::Active),
                Parameter::Cost(CostTerm::Quadratic),
                Parameter::Cost(CostTerm::Linear),
                Parameter::LineLimit,
                Parameter::SeriesAdmittance(GB::Susceptance),
                Parameter::Switching,
                Parameter::ConstraintLimit,
            ],
        },
        ProblemCaps {
            formulation: Problem::AcPf,
            available: cfg!(feature = "sensitivity"),
            blocks: ["vm", "va", "injections", "flows", "dispatch"]
                .map(str::to_owned)
                .to_vec(),
            constraints: vec![],
            #[cfg(feature = "sensitivity")]
            operands: vec![
                Operand::Voltage(VoltageKind::Magnitude),
                Operand::Voltage(VoltageKind::Angle),
                Operand::Flow {
                    power: Power::Active,
                    end: End::From,
                },
                Operand::Flow {
                    power: Power::Active,
                    end: End::To,
                },
                Operand::Flow {
                    power: Power::Reactive,
                    end: End::From,
                },
                Operand::Flow {
                    power: Power::Reactive,
                    end: End::To,
                },
            ],
            #[cfg(feature = "sensitivity")]
            parameters: vec![
                Parameter::Demand(Power::Active),
                Parameter::Demand(Power::Reactive),
            ],
        },
        ProblemCaps {
            formulation: Problem::Socwr,
            available: cfg!(feature = "conic"),
            blocks: ["lmp", "lmp_q", "vm", "w", "wr", "wi", "flows", "dispatch"]
                .map(str::to_owned)
                .to_vec(),
            constraints: vec![],
            #[cfg(feature = "sensitivity")]
            operands: vec![
                Operand::Dispatch(Power::Active),
                Operand::Dispatch(Power::Reactive),
                Operand::Price(Power::Active),
                Operand::Price(Power::Reactive),
                Operand::Voltage(VoltageKind::Squared),
                Operand::Voltage(VoltageKind::ProductReal),
                Operand::Voltage(VoltageKind::ProductImag),
                Operand::Flow {
                    power: Power::Active,
                    end: End::From,
                },
                Operand::Flow {
                    power: Power::Active,
                    end: End::To,
                },
                Operand::Flow {
                    power: Power::Reactive,
                    end: End::From,
                },
                Operand::Flow {
                    power: Power::Reactive,
                    end: End::To,
                },
            ],
            #[cfg(feature = "sensitivity")]
            parameters: vec![
                Parameter::Demand(Power::Active),
                Parameter::Demand(Power::Reactive),
                Parameter::LineLimit,
                Parameter::VoltageBound(Bound::Min),
                Parameter::VoltageBound(Bound::Max),
                Parameter::GenBound {
                    power: Power::Active,
                    bound: Bound::Min,
                },
                Parameter::GenBound {
                    power: Power::Active,
                    bound: Bound::Max,
                },
                Parameter::GenBound {
                    power: Power::Reactive,
                    bound: Bound::Min,
                },
                Parameter::GenBound {
                    power: Power::Reactive,
                    bound: Bound::Max,
                },
                Parameter::Cost(CostTerm::Quadratic),
                Parameter::Cost(CostTerm::Linear),
                Parameter::SeriesAdmittance(GB::Conductance),
                Parameter::SeriesAdmittance(GB::Susceptance),
                Parameter::ShuntAdmittance(GB::Conductance),
                Parameter::ShuntAdmittance(GB::Susceptance),
            ],
        },
        // Full nonlinear AC OPF remains opt-in. Its sensitivities come from
        // the KKT system of the local solution with the active set held fixed.
        ProblemCaps {
            formulation: Problem::Acopf,
            available: cfg!(feature = "acopf"),
            blocks: [
                "lmp",
                "lmp_q",
                "vm",
                "va",
                "injections",
                "flows",
                "dispatch",
            ]
            .map(str::to_owned)
            .to_vec(),
            constraints: vec![],
            #[cfg(feature = "sensitivity")]
            operands: if cfg!(feature = "acopf") {
                vec![
                    Operand::Price(Power::Active),
                    Operand::Price(Power::Reactive),
                    Operand::Dispatch(Power::Active),
                    Operand::Dispatch(Power::Reactive),
                    Operand::Voltage(VoltageKind::Magnitude),
                    Operand::Voltage(VoltageKind::Angle),
                    Operand::Flow {
                        power: Power::Active,
                        end: End::From,
                    },
                    Operand::Flow {
                        power: Power::Active,
                        end: End::To,
                    },
                    Operand::Flow {
                        power: Power::Reactive,
                        end: End::From,
                    },
                    Operand::Flow {
                        power: Power::Reactive,
                        end: End::To,
                    },
                ]
            } else {
                vec![]
            },
            #[cfg(feature = "sensitivity")]
            parameters: if cfg!(feature = "acopf") {
                vec![
                    Parameter::Demand(Power::Active),
                    Parameter::Demand(Power::Reactive),
                    Parameter::LineLimit,
                    Parameter::GenBound {
                        power: Power::Active,
                        bound: Bound::Min,
                    },
                    Parameter::GenBound {
                        power: Power::Active,
                        bound: Bound::Max,
                    },
                    Parameter::GenBound {
                        power: Power::Reactive,
                        bound: Bound::Min,
                    },
                    Parameter::GenBound {
                        power: Power::Reactive,
                        bound: Bound::Max,
                    },
                ]
            } else {
                vec![]
            },
        },
    ]
}

// ---------------------------------------------------------------------------
// Element-id joins and edit application
// ---------------------------------------------------------------------------

/// Original element id → dense model index, for any id-ordered axis (buses,
/// branches).
fn id_index_map(ids: &[usize]) -> HashMap<usize, usize> {
    ids.iter().enumerate().map(|(i, &id)| (id, i)).collect()
}

/// powerio row uid → dense model index, over a model's dense-aligned uid vector.
/// Built only when an edit set actually carries a uid key, so numeric-id clients
/// pay nothing for the uid path.
fn uid_index_map(uids: &[Option<String>]) -> HashMap<&str, usize> {
    uids.iter()
        .enumerate()
        .filter_map(|(i, uid)| uid.as_deref().map(|u| (u, i)))
        .collect()
}

/// Dense-index resolution maps for one edit axis: numeric ids always, uids only
/// when `keys` contains a uid (see [`uid_index_map`]).
struct KeyIndex<'a> {
    ids: HashMap<usize, usize>,
    uids: Option<HashMap<&'a str, usize>>,
}

impl<'a> KeyIndex<'a> {
    fn new(
        ids: &[usize],
        uids: &'a [Option<String>],
        keys: &HashMap<ElementKey, f64>,
    ) -> KeyIndex<'a> {
        let needs_uids = keys.keys().any(|k| matches!(k, ElementKey::Uid(_)));
        Self::with_uids(ids, uids, needs_uids)
    }

    fn with_uids(ids: &[usize], uids: &'a [Option<String>], needs_uids: bool) -> KeyIndex<'a> {
        KeyIndex {
            ids: id_index_map(ids),
            uids: needs_uids.then(|| uid_index_map(uids)),
        }
    }

    /// Resolve one key to a dense index; `None` for an unknown element. A numeric
    /// id is cast through `usize::try_from`, not `as`, so an id that doesn't fit
    /// `usize` (reachable on the 32-bit wasm32 target) is rejected as unknown
    /// instead of silently truncating onto whatever element the wrapped value
    /// happens to name.
    fn get(&self, key: &ElementKey) -> Option<usize> {
        match key {
            ElementKey::Id(id) => {
                let id = usize::try_from(*id).ok()?;
                self.ids.get(&id).copied()
            }
            ElementKey::Uid(uid) => self.uids.as_ref()?.get(uid.as_str()).copied(),
        }
    }
}

/// `deltas` sorted by key. `HashMap`'s randomized hashing means iterating it
/// directly could surface a different validation error first on different runs of
/// the same invalid request; a deterministic order keeps `apply_demand_deltas`'s
/// error a function of the request alone.
fn sorted_deltas(deltas: &HashMap<ElementKey, f64>) -> Vec<(&ElementKey, f64)> {
    let mut entries: Vec<(&ElementKey, f64)> = deltas.iter().map(|(k, &mw)| (k, mw)).collect();
    entries.sort_unstable_by_key(|&(k, _)| k);
    entries
}

fn aggregate_demand_deltas(
    deltas: &HashMap<ElementKey, f64>,
    idx: &KeyIndex<'_>,
) -> Result<BTreeMap<usize, (ElementKey, f64)>, EngineError> {
    let mut aggregated = BTreeMap::<usize, (ElementKey, f64)>::new();
    for (bus, mw) in sorted_deltas(deltas) {
        if matches!(bus, ElementKey::Id(id) if *id <= 0) {
            return Err(coded(
                ErrorCode::InvalidRequest,
                "demand delta bus must be positive",
            ));
        }
        if !mw.is_finite() {
            return Err(coded(
                ErrorCode::InvalidRequest,
                format!("demand delta for bus {bus} must be finite"),
            ));
        }
        let dense = idx.get(bus).ok_or_else(|| {
            coded(
                ErrorCode::UnknownElement,
                format!("unknown demand delta bus {bus}"),
            )
        })?;
        let entry = aggregated
            .entry(dense)
            .or_insert_with(|| (bus.clone(), 0.0));
        entry.1 += mw;
        if !entry.1.is_finite() {
            return Err(coded(
                ErrorCode::InvalidRequest,
                format!("aggregate demand delta for bus {bus} must be finite"),
            ));
        }
    }
    Ok(aggregated)
}

/// Establish the operating point: `demand += delta` (per unit) at each named bus.
fn apply_demand_deltas(
    dc: &mut DcNetwork,
    deltas: &HashMap<ElementKey, f64>,
) -> Result<(), EngineError> {
    let base = dc.base_mva;
    let idx = KeyIndex::new(&dc.bus_ids, &dc.bus_uids, deltas);
    for (i, (bus, mw)) in aggregate_demand_deltas(deltas, &idx)? {
        if mw < 0.0 && dc.prep.p_d[i] * base + mw < -1e-9 {
            return Err(coded(
                ErrorCode::OutOfRange,
                format!("demand delta for bus {bus} would make demand negative"),
            ));
        }
        dc.prep.p_d[i] += mw / base;
    }
    Ok(())
}

/// AC analogue of [`apply_demand_deltas`]: active-power demand deltas onto `pd`. At a
/// bus with a ZIP or exponential load the delta is constant-power demand added beside
/// it; the sign check reads the bus demand with every load at its nominal voltage.
#[cfg(feature = "sensitivity")]
fn apply_demand_deltas_ac(
    acnet: &mut super::model::AcNetwork,
    deltas: &HashMap<ElementKey, f64>,
) -> Result<(), EngineError> {
    let base = acnet.base_mva;
    let idx = KeyIndex::new(&acnet.bus_ids, &acnet.bus_uids, deltas);
    for (i, (bus, mw)) in aggregate_demand_deltas(deltas, &idx)? {
        if mw < 0.0 && acnet.nominal_pd(i) * base + mw < -1e-9 {
            return Err(coded(
                ErrorCode::OutOfRange,
                format!("demand delta for bus {bus} would make demand negative"),
            ));
        }
        acnet.pd[i] += mw / base;
    }
    Ok(())
}

/// Validate one branch rating delta and resolve its branch to a dense index. Mirrors
/// Resolve and combine rating aliases before checking the final limit, so an ID
/// and UID naming the same row cannot make validation order-dependent.
fn aggregate_rating_deltas(
    rates: &HashMap<ElementKey, f64>,
    idx: &KeyIndex<'_>,
) -> Result<BTreeMap<usize, (ElementKey, f64)>, EngineError> {
    let mut aggregated = BTreeMap::<usize, (ElementKey, f64)>::new();
    for (branch, mw) in sorted_deltas(rates) {
        if matches!(branch, ElementKey::Id(id) if *id <= 0) {
            return Err(coded(
                ErrorCode::InvalidRequest,
                "rating delta branch must be positive",
            ));
        }
        if !mw.is_finite() {
            return Err(coded(
                ErrorCode::InvalidRequest,
                format!("rating delta for branch {branch} must be finite"),
            ));
        }
        let dense = idx.get(branch).ok_or_else(|| {
            coded(
                ErrorCode::UnknownElement,
                format!("unknown rating delta branch {branch}"),
            )
        })?;
        let entry = aggregated
            .entry(dense)
            .or_insert_with(|| (branch.clone(), 0.0));
        entry.1 += mw;
        if !entry.1.is_finite() {
            return Err(coded(
                ErrorCode::InvalidRequest,
                format!("aggregate rating delta for branch {branch} must be finite"),
            ));
        }
    }
    Ok(aggregated)
}

/// Perturb the thermal limits: `fmax += delta` (per unit) at each named branch.
fn apply_rating_deltas(
    dc: &mut DcNetwork,
    rates: &HashMap<ElementKey, f64>,
) -> Result<(), EngineError> {
    let base = dc.base_mva;
    let idx = KeyIndex::new(&dc.branch_ids, &dc.branch_uids, rates);
    for (i, (branch, mw)) in aggregate_rating_deltas(rates, &idx)? {
        if dc.fmax[i] * base + mw <= 1e-9 {
            return Err(coded(
                ErrorCode::OutOfRange,
                format!("rating delta for branch {branch} would make the line limit non-positive"),
            ));
        }
        dc.fmax[i] += mw / base;
    }
    Ok(())
}

/// SOCWR analogue of [`apply_rating_deltas`]: rating deltas onto the apparent-power
/// limit `rate_a`.
#[cfg(feature = "conic")]
fn apply_rating_deltas_ac(
    acnet: &mut super::model::AcNetwork,
    rates: &HashMap<ElementKey, f64>,
) -> Result<(), EngineError> {
    let base = acnet.base_mva;
    let idx = KeyIndex::new(&acnet.branch_ids, &acnet.branch_uids, rates);
    for (i, (branch, mw)) in aggregate_rating_deltas(rates, &idx)? {
        if acnet.rate_a[i] * base + mw <= 1e-9 {
            return Err(coded(
                ErrorCode::OutOfRange,
                format!("rating delta for branch {branch} would make the line limit non-positive"),
            ));
        }
        acnet.rate_a[i] += mw / base;
    }
    Ok(())
}

impl ControlledRequest {
    /// Reject settings that the selected formulation would ignore.
    pub(crate) fn validate_formulation(&self) -> Result<(), EngineError> {
        let formulation = self.request.formulation;
        if self.report_q_limits && formulation != Problem::AcPf {
            return Err(coded(
                ErrorCode::Unsupported,
                "report_q_limits applies only to acpf",
            ));
        }
        if self.ac_options.is_some() && formulation != Problem::AcPf {
            return Err(coded(
                ErrorCode::Unsupported,
                format!("ac_options apply only to acpf, not {formulation:?}"),
            ));
        }
        if formulation == Problem::Acopf {
            return Ok(());
        }
        let refuse = |what: &str| {
            Err(coded(
                ErrorCode::Unsupported,
                format!("{what} apply only to acopf, not {formulation:?}"),
            ))
        };
        if self.objective.is_some() {
            return refuse("objective choices");
        }
        if self
            .solver
            .as_ref()
            .is_some_and(|settings| !settings.is_default())
        {
            return refuse("solver settings");
        }
        if self
            .opf_start
            .as_ref()
            .is_some_and(|start| !matches!(start, OpfStart::Case {}))
        {
            return refuse("opf_start values");
        }
        if self.soft_limits.is_some() {
            return refuse("soft limits");
        }
        Ok(())
    }
}

/// Limit options shape the DC OPF program only; refuse them elsewhere instead
/// of solving as if they were absent.
#[cfg(any(feature = "sensitivity", feature = "acopf"))]
fn reject_limit_options(req: &SolveRequest, formulation: &str) -> Result<(), EngineError> {
    match req.limits {
        None => Ok(()),
        Some(_) => Err(coded(
            ErrorCode::Unsupported,
            format!("limit options apply only to dcopf and acopf, not {formulation}"),
        )),
    }
}

/// Validate the request's linear constraints and resolve them onto the DC OPF
/// columns. Every term must name a source element of the solved network: an
/// unknown, out-of-service, or lowering-synthesized element is refused by name,
/// as is a constraint with no limit, crossed limits, a non-finite number, or
/// terms that cancel to nothing. A bus injection term expands onto the flows
/// of the bus's branches (`+` where the bus is the `from` end, `-` where it is
/// the `to` end), which equals generation minus demand and shunt withdrawal by
/// power balance, so the row does not move with demand and `nu_bal` stays the
/// marginal cost of demand.
fn apply_linear_constraints(
    dc: &mut DcNetwork,
    constraints: &[LinearConstraint],
) -> Result<(), EngineError> {
    dc.linear_rows.clear();
    if constraints.is_empty() {
        return Ok(());
    }
    let needs_uids = constraints
        .iter()
        .flat_map(|constraint| &constraint.terms)
        .any(|term| matches!(term.element, ElementKey::Uid(_)));
    let buses = KeyIndex::with_uids(&dc.bus_ids, &dc.bus_uids, needs_uids);
    let branches = KeyIndex::with_uids(&dc.branch_ids, &dc.branch_uids, needs_uids);
    let generators = KeyIndex::with_uids(&dc.gen_ids, &dc.gen_uids, needs_uids);
    let mut seen = std::collections::HashSet::new();
    let mut rows = Vec::with_capacity(constraints.len());
    for constraint in constraints {
        let id = &constraint.id;
        if id.is_empty() {
            return Err(coded(
                ErrorCode::InvalidRequest,
                "constraint id must not be empty",
            ));
        }
        if !seen.insert(id.as_str()) {
            return Err(coded(
                ErrorCode::InvalidRequest,
                format!("duplicate constraint id \"{id}\""),
            ));
        }
        match (constraint.lower, constraint.upper) {
            (None, None) => {
                return Err(coded(
                    ErrorCode::InvalidRequest,
                    format!("constraint \"{id}\" needs a lower limit, an upper limit, or both"),
                ));
            }
            (lower, upper)
                if lower.is_some_and(|v| !v.is_finite())
                    || upper.is_some_and(|v| !v.is_finite()) =>
            {
                return Err(coded(
                    ErrorCode::InvalidRequest,
                    format!("constraint \"{id}\" limits must be finite"),
                ));
            }
            (Some(lower), Some(upper)) if lower > upper => {
                return Err(coded(
                    ErrorCode::InvalidRequest,
                    format!(
                        "constraint \"{id}\" lower limit {lower} exceeds its upper limit {upper}"
                    ),
                ));
            }
            _ => {}
        }
        if constraint.terms.is_empty() {
            return Err(coded(
                ErrorCode::InvalidRequest,
                format!("constraint \"{id}\" has no terms"),
            ));
        }
        let mut flow = BTreeMap::<usize, f64>::new();
        let mut generation = BTreeMap::<usize, f64>::new();
        for term in &constraint.terms {
            let key = &term.element;
            if !term.coefficient.is_finite() {
                return Err(coded(
                    ErrorCode::InvalidRequest,
                    format!("constraint \"{id}\" coefficient for {key} must be finite"),
                ));
            }
            match term.kind {
                ConstraintTermKind::BranchFlow => {
                    let e = branches
                        .get(key)
                        .filter(|&e| dc.branch_source_rows[e].is_some())
                        .ok_or_else(|| {
                            coded(ErrorCode::UnknownElement, {
                                format!(
                                    "constraint \"{id}\": unknown or out-of-service branch {key}"
                                )
                            })
                        })?;
                    *flow.entry(e).or_default() += term.coefficient;
                }
                ConstraintTermKind::BusInjection => {
                    let i = buses
                        .get(key)
                        .filter(|&i| dc.bus_source_rows[i].is_some())
                        .ok_or_else(|| {
                            coded(ErrorCode::UnknownElement, {
                                format!("constraint \"{id}\": unknown or out-of-service bus {key}")
                            })
                        })?;
                    // Row `i` of PowerIO's incidence lists the bus's branches.
                    for (e, sign) in crate::model::csr_row(&dc.incidence, i) {
                        *flow.entry(e).or_default() += sign * term.coefficient;
                    }
                }
                ConstraintTermKind::Generator => {
                    if let ElementKey::Uid(uid) = key {
                        let named = dc
                            .gen_uids
                            .iter()
                            .filter(|candidate| candidate.as_deref() == Some(uid.as_str()))
                            .count();
                        if named > 1 {
                            return Err(coded(
                                ErrorCode::InvalidRequest,
                                format!(
                                "constraint \"{id}\": generator uid {key} names {named} generators"
                            ),
                            ));
                        }
                    }
                    let j = generators
                        .get(key)
                        .filter(|&j| dc.gen_source_rows[j].is_some())
                        .ok_or_else(|| {
                            coded(ErrorCode::UnknownElement, {
                                format!(
                                "constraint \"{id}\": unknown or out-of-service generator {key}"
                            )
                            })
                        })?;
                    *generation.entry(j).or_default() += term.coefficient;
                }
            }
        }
        let nonzero = |terms: BTreeMap<usize, f64>| -> Result<Vec<(usize, f64)>, EngineError> {
            let terms: Vec<(usize, f64)> = terms.into_iter().filter(|&(_, c)| c != 0.0).collect();
            if terms.iter().any(|&(_, c)| !c.is_finite()) {
                return Err(coded(
                    ErrorCode::InvalidRequest,
                    format!("constraint \"{id}\" combined coefficients must be finite"),
                ));
            }
            Ok(terms)
        };
        let flow = nonzero(flow)?;
        let generation = nonzero(generation)?;
        if flow.is_empty() && generation.is_empty() {
            return Err(coded(
                ErrorCode::InvalidRequest,
                format!(
                    "constraint \"{id}\" has no nonzero coefficient once its terms are combined"
                ),
            ));
        }
        rows.push(super::model::LinearRow {
            id: id.clone(),
            flow,
            generation,
            lower_mw: constraint.lower,
            upper_mw: constraint.upper,
        });
    }
    dc.linear_rows = rows;
    Ok(())
}

fn branch_constraint_results(
    dc: &DcNetwork,
    sol: &super::problem::DcOpfSolution,
    economic: bool,
) -> Vec<BranchConstraintResult> {
    dc.branch_ids
        .iter()
        .enumerate()
        .map(|(edge, &branch)| {
            let enforced = dc.thermal_limit_active[edge];
            let limit = dc.fmax[edge];
            let binding =
                enforced && (sol.f[edge].abs() - limit).abs() <= LIMIT_VIOLATION_TOL * limit;
            BranchConstraintResult {
                branch,
                enforced,
                binding,
                relief_per_mw: (economic && enforced)
                    .then(|| (sol.lam_ub[edge] + sol.lam_lb[edge]) / dc.base_mva),
            }
        })
        .collect()
}

/// The response block for the solved model's linear constraints. `economic`
/// gates the shadow price exactly as it gates `lmp`.
fn linear_constraint_results(
    dc: &DcNetwork,
    sol: &super::problem::DcOpfSolution,
    economic: bool,
) -> Vec<ConstraintResult> {
    let base = dc.base_mva;
    dc.linear_rows
        .iter()
        .zip(sol.linear_values.iter().zip(&sol.linear_duals))
        .map(|(row, (&value, &dual))| {
            let value = value * base;
            // The interior point solve meets an active limit to about its 1e-9
            // per unit feasibility tolerance; allow a margin above that.
            let at = |limit: Option<f64>| {
                limit.is_some_and(|limit| (value - limit).abs() <= 1e-6 * (1.0 + limit.abs()))
            };
            ConstraintResult {
                id: row.id.clone(),
                branches: row
                    .flow
                    .iter()
                    .map(|&(edge, _)| dc.branch_ids[edge])
                    .collect(),
                value,
                lower: row.lower_mw,
                upper: row.upper_mw,
                shadow_price: economic.then_some(dual / base),
                binding: row.is_equality() || at(row.lower_mw) || at(row.upper_mw),
            }
        })
        .collect()
}

/// Linear constraints are a DC OPF feature; refuse them anywhere else instead
/// of silently solving without them.
#[cfg(any(feature = "sensitivity", feature = "acopf"))]
fn reject_linear_constraints(
    constraints: &[LinearConstraint],
    formulation: &str,
) -> Result<(), EngineError> {
    if constraints.is_empty() {
        return Ok(());
    }
    Err(coded(
        ErrorCode::Unsupported,
        format!("linear constraints are supported only by dcopf, not {formulation}"),
    ))
}

/// Only the AC power flow iterates from a requested start. The convex solves and the
/// DC power flow have none to choose, and AC OPF starts from its instance's own
/// initial point, so refuse a requested case start rather than ignore it.
fn reject_case_start(req: &SolveRequest, formulation: &str) -> Result<(), EngineError> {
    match req.start {
        PowerFlowStart::Flat => Ok(()),
        PowerFlowStart::Case => Err(coded(
            ErrorCode::Unsupported,
            format!("start \"case\" applies only to acpf, not {formulation}"),
        )),
    }
}

/// The AC power flow has no flow limits, so a rating edit cannot enter the model;
/// reject it instead of silently solving without it.
#[cfg(feature = "sensitivity")]
fn reject_rating_deltas(
    rates: &HashMap<ElementKey, f64>,
    formulation: &str,
) -> Result<(), EngineError> {
    if rates.is_empty() {
        return Ok(());
    }
    Err(coded(
        ErrorCode::Unsupported,
        format!("branch rating edits are not supported by {formulation}"),
    ))
}

/// The uid for dense index `i`, cloned off a model's dense-aligned uid vector.
fn uid_at(uids: &[Option<String>], i: usize) -> Option<String> {
    uids.get(i).cloned().flatten()
}

fn zip_bus(ids: &[usize], uids: &[Option<String>], vals: &[f64]) -> Vec<BusScalar> {
    ids.iter()
        .zip(vals)
        .enumerate()
        .map(|(i, (&bus, &value))| BusScalar {
            bus,
            uid: uid_at(uids, i),
            value,
        })
        .collect()
}

#[cfg(feature = "conic")]
fn zip_scaled(ids: &[usize], uids: &[Option<String>], vals: &[f64], scale: f64) -> Vec<BusScalar> {
    ids.iter()
        .zip(vals)
        .enumerate()
        .map(|(i, (&bus, &v))| BusScalar {
            bus,
            uid: uid_at(uids, i),
            value: v * scale,
        })
        .collect()
}

fn zip_gen_pg(network: &DcNetwork, pg: &[f64], base: f64) -> Vec<GenDispatch> {
    network
        .gen_ids
        .iter()
        .zip(pg)
        .enumerate()
        .map(|(j, (&gen, &p))| GenDispatch {
            gen,
            bus: Some(network.bus_ids[network.gen_bus[j]]),
            pg: p * base,
            qg: None,
        })
        .collect()
}

#[cfg(feature = "sensitivity")]
fn zip_gen_pq(
    network: &crate::model::AcNetwork,
    pg: &[f64],
    qg: &[f64],
    base: f64,
) -> Vec<GenDispatch> {
    network
        .gen_ids
        .iter()
        .enumerate()
        .map(|(j, &gen)| GenDispatch {
            gen,
            bus: Some(network.bus_ids[network.gen_bus[j]]),
            pg: pg[j] * base,
            qg: Some(qg[j] * base),
        })
        .collect()
}

#[cfg(any(feature = "sensitivity", feature = "acopf"))]
fn zip_injections(
    bus_ids: &[usize],
    bus_uids: &[Option<String>],
    p: &[f64],
    q: &[f64],
    base: f64,
) -> Vec<BusInjection> {
    bus_ids
        .iter()
        .enumerate()
        .map(|(i, &bus)| BusInjection {
            bus,
            uid: uid_at(bus_uids, i),
            p: p[i] * base,
            q: q[i] * base,
        })
        .collect()
}

/// DC branch flows: from-end active power (MW) and loading (|f|/limit). The reactive
/// and to-end legs are absent in DC.
fn dc_branch_flows(
    branch_ids: &[usize],
    branch_uids: &[Option<String>],
    f: &[f64],
    fmax: &[f64],
    thermal_rated: &[bool],
    base: f64,
) -> Vec<BranchFlow> {
    branch_ids
        .iter()
        .enumerate()
        .map(|(e, &branch)| {
            let loading = if fmax[e] > 0.0 {
                f[e].abs() / fmax[e]
            } else {
                0.0
            };
            let rating = (fmax[e].is_finite() && fmax[e] > 0.0).then_some(fmax[e] * base);
            BranchFlow {
                branch,
                uid: uid_at(branch_uids, e),
                pf: f[e] * base,
                loading,
                loading_info: Some(BranchLoading {
                    basis: LoadingBasis::Mw,
                    rating,
                    // As in AC: no source when there is no rating.
                    rating_source: rating.map(|_| {
                        if thermal_rated[e] {
                            RatingSource::Stated
                        } else {
                            RatingSource::Synthesized
                        }
                    }),
                    limiting_end: None,
                }),
                qf: None,
                pt: None,
                qt: None,
            }
        })
        .collect()
}

/// AC/conic branch flows: all four legs (MW/MVAr) and loading as the larger end's
/// apparent power over the rating (both per unit, dimensionless).
#[cfg(any(feature = "sensitivity", feature = "acopf"))]
#[allow(clippy::too_many_arguments)]
fn ac_branch_flows(
    branch_ids: &[usize],
    branch_uids: &[Option<String>],
    pf: &[f64],
    qf: &[f64],
    pt: &[f64],
    qt: &[f64],
    rate_a: &[f64],
    thermal_rated: &[bool],
    base: f64,
) -> Vec<BranchFlow> {
    branch_ids
        .iter()
        .enumerate()
        .map(|(e, &branch)| {
            let s_from = (pf[e] * pf[e] + qf[e] * qf[e]).sqrt();
            let s_to = (pt[e] * pt[e] + qt[e] * qt[e]).sqrt();
            let loading = if rate_a[e] > 0.0 && rate_a[e].is_finite() {
                s_from.max(s_to) / rate_a[e]
            } else {
                0.0
            };
            BranchFlow {
                branch,
                uid: uid_at(branch_uids, e),
                pf: pf[e] * base,
                loading,
                loading_info: Some(BranchLoading {
                    basis: LoadingBasis::Mva,
                    rating: (thermal_rated[e] && rate_a[e].is_finite() && rate_a[e] >= 0.0)
                        .then_some(rate_a[e] * base),
                    rating_source: thermal_rated[e].then_some(RatingSource::Stated),
                    limiting_end: (s_from.is_finite() && s_to.is_finite()).then_some(
                        if s_from > s_to {
                            LoadingEnd::From
                        } else if s_to > s_from {
                            LoadingEnd::To
                        } else {
                            LoadingEnd::Both
                        },
                    ),
                }),
                qf: Some(qf[e] * base),
                pt: Some(pt[e] * base),
                qt: Some(qt[e] * base),
            }
        })
        .collect()
}

#[cfg(test)]
#[path = "api_boundary_tests.rs"]
mod boundary_tests;

#[cfg(all(test, feature = "sensitivity"))]
#[path = "ac_pf_dispatch_tests.rs"]
mod ac_pf_dispatch_tests;

#[cfg(all(test, feature = "sensitivity"))]
#[path = "reference_policy_tests.rs"]
mod reference_policy_tests;

#[cfg(test)]
mod tests {
    use super::super::model::CASE3;
    use super::*;
    use serde_json::Value;

    #[test]
    fn loading_metadata_distinguishes_effective_dc_bounds_from_equipment_ratings() {
        let flows = dc_branch_flows(
            &[42, 91, 120],
            &[],
            &[0.5, -0.3, 0.0],
            &[1.0, 2.0, f64::INFINITY],
            &[true, false, false],
            100.0,
        );
        assert_eq!(flows[0].branch, 42);
        assert_eq!(flows[0].pf, 50.0);
        assert_eq!(flows[0].loading, 0.5);
        let stated = flows[0].loading_info.unwrap();
        assert_eq!(stated.basis, LoadingBasis::Mw);
        assert_eq!(stated.rating, Some(100.0));
        assert_eq!(stated.rating_source, Some(RatingSource::Stated));
        let synthesized = flows[1].loading_info.unwrap();
        assert_eq!(synthesized.rating, Some(200.0));
        assert_eq!(synthesized.rating_source, Some(RatingSource::Synthesized));
        assert_eq!(flows[2].loading_info.unwrap().rating, None);
        assert!(flows[0].qf.is_none());
        assert!(flows[0].pt.is_none());
        // Saved responses from before the additive metadata field still deserialize.
        let legacy: BranchFlow = serde_json::from_value(serde_json::json!({
            "branch": 42, "pf": 50.0, "loading": 0.5
        }))
        .unwrap();
        assert!(legacy.loading_info.is_none());
    }

    #[cfg(feature = "sensitivity")]
    #[test]
    fn loading_metadata_uses_the_larger_ac_end_and_hides_unrated_sentinels() {
        let flows = ac_branch_flows(
            &[42, 91],
            &[],
            &[0.3, 0.0],
            &[0.4, 0.0],
            &[-0.6, 0.0],
            &[-0.8, 0.0],
            &[2.0, 1.0e3],
            &[true, false],
            100.0,
        );
        assert_eq!(flows[0].pf, 30.0);
        assert_eq!(flows[0].qf, Some(40.0));
        assert_eq!(flows[0].pt, Some(-60.0));
        assert_eq!(flows[0].qt, Some(-80.0));
        assert_eq!(flows[0].loading, 0.5);
        let info = flows[0].loading_info.unwrap();
        assert_eq!(info.basis, LoadingBasis::Mva);
        assert_eq!(info.rating, Some(200.0));
        assert_eq!(info.limiting_end, Some(LoadingEnd::To));
        assert_eq!(flows[1].loading_info.unwrap().rating, None);
        assert_eq!(flows[1].loading_info.unwrap().rating_source, None);
    }

    fn case3_json() -> String {
        serde_json::to_string(&crate::model::parse_matpower(CASE3).expect("parse"))
            .expect("network JSON")
    }

    fn case3_module_json() -> String {
        let network = crate::model::parse_matpower(CASE3).expect("parse");
        let module = powerio::PioModule::new(powerio::PioValue::BalancedNetwork(network));
        crate::ir::serialize_module(&module).expect("module JSON")
    }

    #[test]
    fn ac_pf_options_have_portable_checked_defaults() {
        let options = AcPfOptions::default();
        assert_eq!(
            serde_json::to_value(options).unwrap(),
            serde_json::json!({
                "tolerance": 1e-8, "max_iterations": 50, "restarts": 4, "fallback_to_flat": true,
                "enforce_q_limits": true, "q_limit_tolerance": 1e-6, "max_q_rounds": 12,
                "reference_policy": "designate"
            })
        );
        assert_eq!(serde_json::from_str::<AcPfOptions>("{}").unwrap(), options);
        for value in [f64::INFINITY, f64::NEG_INFINITY, f64::NAN, -1.0] {
            assert!(AcPfOptions {
                tolerance: value,
                ..options
            }
            .validate()
            .is_err());
            assert!(AcPfOptions {
                q_limit_tolerance: value,
                ..options
            }
            .validate()
            .is_err());
        }
        for invalid in [
            AcPfOptions {
                tolerance: 0.0,
                ..options
            },
            AcPfOptions {
                max_iterations: 0,
                ..options
            },
            AcPfOptions {
                max_q_rounds: 0,
                ..options
            },
            AcPfOptions {
                restarts: usize::MAX,
                ..options
            },
            AcPfOptions {
                max_iterations: usize::MAX,
                ..options
            },
            AcPfOptions {
                max_q_rounds: u32::MAX as usize,
                ..options
            },
        ] {
            assert!(invalid.validate().is_err());
        }
        AcPfOptions {
            q_limit_tolerance: 0.0,
            restarts: 0,
            ..options
        }
        .validate()
        .unwrap();
    }

    #[test]
    fn ac_pf_options_refuse_unknown_fields_and_other_formulations() {
        let module = case3_module_json();
        for formulation in ["dcopf", "dcpf", "socwr", "acopf"] {
            let req = serde_json::json!({"formulation": formulation, "ac_options": {}});
            let error = solve_module_output_json(&module, &req.to_string()).unwrap_err();
            assert_eq!(error.code, ErrorCode::Unsupported);
            assert!(error.message.contains("ac_options"));
        }
        for options in [
            r#"{"unknown":1}"#,
            r#"{"start":"case"}"#,
            r#"{"restarts":-1}"#,
            r#"{"max_iterations":1.5}"#,
            r#"{"enforce_q_limits":1}"#,
            r#"{"restarts":2,"restarts":1}"#,
            "[]",
            "false",
        ] {
            let req = format!(r#"{{"formulation":"acpf","ac_options":{options}}}"#);
            let error = solve_module_output_json(&module, &req).unwrap_err();
            assert_eq!(error.code, ErrorCode::InvalidRequest, "{options}");
        }
        #[cfg(feature = "acopf")]
        {
            let mut req = acopf_request(None);
            req.ac_options = Some(AcPfOptions::default());
            let error = solve_ac_opf_with_settings(&case3_acopf_instance(), &req).unwrap_err();
            assert_eq!(error.code, ErrorCode::Unsupported);
        }
    }

    #[test]
    fn module_entry_solves_a_balanced_network_and_rejects_bare_model_json() {
        let response = solve_module_json(&case3_module_json(), "{}").expect("module solve");
        let response: Value = serde_json::from_str(&response).unwrap();
        assert_eq!(response["formulation"], "dcopf");
        assert_eq!(response["status"], "optimal");
        let buses: Vec<_> = response["dispatch"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| entry["bus"].as_u64().unwrap())
            .collect();
        assert_eq!(buses, vec![1, 3]);

        let error = solve_module_json(&case3_json(), "{}")
            .expect_err("bare model JSON is not a portable solve input");
        assert!(!error.is_empty());
    }

    fn case3_with_outages_json() -> String {
        let mut net = crate::model::parse_matpower(CASE3).expect("parse");
        net.branches_mut()[0].in_service = false;
        net.generators_mut()[0].in_service = false;
        serde_json::to_string(&net).expect("network JSON")
    }

    #[test]
    fn empty_request_defaults_to_dc_opf() {
        // `{}` and `""` both deserialize to a base-case DC OPF.
        for body in ["", "{}"] {
            let out = solve_test_network_json(&case3_json(), body).expect("solve");
            let v: Value = serde_json::from_str(&out).unwrap();
            assert_eq!(v["formulation"], "dcopf");
            assert_eq!(v["status"], "optimal");
        }
    }

    #[test]
    fn retired_solver_options_are_rejected() {
        let error = solve_test_network_json(
            &case3_json(),
            r#"{"formulation":"dcopf","options":{"shed":true}}"#,
        )
        .expect_err("retired solver options must not be ignored");
        assert!(error.contains("unknown field `options`"), "{error}");
    }

    #[test]
    fn unknown_edit_fields_are_rejected_before_solving() {
        let request = r#"{"formulation":"dcopf","edits":{"deltas":{"2":5},"outages":["1-4"]}}"#;
        let error = solve_module_json(&case3_module_json(), request)
            .expect_err("unsupported edits must not be silently discarded");
        assert!(error.contains("unknown field `outages`"), "{error}");
    }

    #[test]
    fn feasibility_instance_omits_prices() {
        let network = crate::model::parse_matpower(CASE3).expect("parse");
        let instance = DcOpfInstance::from_network(network)
            .expect("instance")
            .with_objective(powerio_prob::Objective::none());
        let response = solve_instance(&instance, &SolveRequest::default()).expect("solve");
        assert_eq!(response.objective, Some(0.0));
        assert!(response.lmp.is_none());
    }

    #[cfg(feature = "sensitivity")]
    #[test]
    fn feasibility_instance_rejects_price_sensitivity() {
        let network = crate::model::parse_matpower(CASE3).expect("parse");
        let instance = DcOpfInstance::from_network(network)
            .expect("instance")
            .with_objective(powerio_prob::Objective::none());
        let request: SolveRequest = serde_json::from_str(
            r#"{"sensitivities":[{"operand":{"Price":"Active"},"parameter":{"Demand":"Active"}}]}"#,
        )
        .expect("request");
        let error = solve_instance(&instance, &request).unwrap_err();
        assert!(error.contains("network_generator_cost"), "{error}");
    }

    #[cfg(feature = "conic")]
    #[test]
    fn typed_ac_instance_uses_the_socwr_entry() {
        let network = crate::model::parse_matpower(CASE3).expect("parse");
        let instance = AcOpfInstance::from_network(network).expect("instance");
        let request = SolveRequest {
            formulation: Problem::Socwr,
            ..SolveRequest::default()
        };
        let response = solve_ac_instance(&instance, &request).expect("solve");
        assert!(response.objective.is_some_and(|value| value > 0.0));
        assert_eq!(response.lmp.as_ref().map(Vec::len), Some(3));
    }

    #[test]
    fn dc_opf_payload_shapes() {
        let out =
            solve_test_network_json(&case3_json(), r#"{"formulation":"dcopf"}"#).expect("solve");
        let v: Value = serde_json::from_str(&out).unwrap();
        assert!(v["objective"].as_f64().unwrap() > 0.0);

        let lmp = v["lmp"].as_array().unwrap();
        assert_eq!(lmp.len(), 3);
        let buses: Vec<i64> = lmp.iter().map(|e| e["bus"].as_i64().unwrap()).collect();
        assert_eq!(buses, vec![1, 2, 3]);
        for e in lmp {
            assert!(e["value"].as_f64().unwrap() > 0.0);
        }

        assert_eq!(v["flows"].as_array().unwrap().len(), 3);
        let dispatch = v["dispatch"].as_array().unwrap();
        assert_eq!(dispatch.len(), 2);
        let total: f64 = dispatch.iter().map(|g| g["pg"].as_f64().unwrap()).sum();
        assert!((total - 90.0).abs() < 1e-2, "dispatch total {total}");

        // No sensitivity asked -> the array is omitted.
        assert!(v.get("sensitivities").is_none());

        // The interior-point trace is present for the solve plot.
        let iters = v["iterations"].as_array().unwrap();
        assert!(!iters.is_empty());
        for it in iters {
            assert!(it["inf_pr"].as_f64().unwrap().is_finite());
        }
    }

    #[test]
    fn deltas_shift_the_operating_point() {
        let base: Value = serde_json::from_str(
            &solve_test_network_json(&case3_json(), r#"{"formulation":"dcopf"}"#).unwrap(),
        )
        .unwrap();
        let bumped: Value = serde_json::from_str(
            &solve_test_network_json(
                &case3_json(),
                r#"{"formulation":"dcopf","edits":{"deltas":{"2":50.0}}}"#,
            )
            .unwrap(),
        )
        .unwrap();
        let lmp0 = base["lmp"][0]["value"].as_f64().unwrap();
        let lmp1 = bumped["lmp"][0]["value"].as_f64().unwrap();
        assert!(lmp1 > lmp0, "LMP should rise with demand: {lmp0} -> {lmp1}");
    }

    #[test]
    fn unknown_demand_delta_bus_errors() {
        let err = solve_test_network_json(
            &case3_json(),
            r#"{"formulation":"dcopf","edits":{"deltas":{"999":1.0}}}"#,
        )
        .unwrap_err();
        assert!(err.contains("unknown demand delta bus 999"), "got: {err}");
    }

    #[test]
    fn demand_delta_cannot_make_demand_negative() {
        let err = solve_test_network_json(
            &case3_json(),
            r#"{"formulation":"dcopf","edits":{"deltas":{"2":-1000.0}}}"#,
        )
        .unwrap_err();
        assert!(
            err.contains("demand delta for bus 2 would make demand negative"),
            "got: {err}"
        );
    }

    /// CASE3 with explicit PowerIO row UIDs for keyed edit coverage.
    fn case3_with_uids_json() -> String {
        let mut net = crate::model::parse_matpower(CASE3).expect("parse");
        for (i, b) in net.buses_mut().iter_mut().enumerate() {
            b.uid = Some(format!("buses:{i}"));
        }
        for (i, br) in net.branches_mut().iter_mut().enumerate() {
            br.uid = Some(format!("branches:{i}"));
        }
        serde_json::to_string(&net).expect("network JSON")
    }

    #[test]
    fn element_key_wire_forms() {
        // Value position: a JSON number and its decimal string both read as the
        // numeric id (object keys are always strings on the wire); anything else
        // reads as a uid.
        assert_eq!(
            serde_json::from_str::<ElementKey>("2").unwrap(),
            ElementKey::Id(2)
        );
        assert_eq!(
            serde_json::from_str::<ElementKey>("\"2\"").unwrap(),
            ElementKey::Id(2)
        );
        assert_eq!(
            serde_json::from_str::<ElementKey>("\"branches:1\"").unwrap(),
            ElementKey::Uid("branches:1".into())
        );
        // An id serializes back as a number, a uid as a string.
        assert_eq!(serde_json::to_string(&ElementKey::Id(2)).unwrap(), "2");
        assert_eq!(
            serde_json::to_string(&ElementKey::Uid("buses:0".into())).unwrap(),
            "\"buses:0\""
        );
    }

    #[test]
    fn uid_keyed_edits_match_id_keyed_edits() {
        // Bus id 2 is row 1 (`buses:1`); branch 3 is row 2 (`branches:2`). The same
        // edit through either key must build the same model, so the responses are
        // identical.
        let net = case3_with_uids_json();
        let by_id: Value = serde_json::from_str(
            &solve_test_network_json(
                &net,
                r#"{"formulation":"dcopf","edits":{"deltas":{"2":50.0},"rates":{"3":-25.0}}}"#,
            )
            .unwrap(),
        )
        .unwrap();
        let by_uid: Value = serde_json::from_str(
            &solve_test_network_json(
                &net,
                r#"{"formulation":"dcopf","edits":{"deltas":{"buses:1":50.0},"rates":{"branches:2":-25.0}}}"#,
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(by_id["objective"], by_uid["objective"]);
        assert_eq!(by_id["lmp"], by_uid["lmp"]);
        assert_eq!(by_id["flows"], by_uid["flows"]);
    }

    #[test]
    fn unknown_uid_key_errors() {
        let err = solve_test_network_json(
            &case3_with_uids_json(),
            r#"{"formulation":"dcopf","edits":{"deltas":{"buses:99":1.0}}}"#,
        )
        .unwrap_err();
        assert!(
            err.contains(r#"unknown demand delta bus "buses:99""#),
            "got: {err}"
        );
        // A network that was never stamped resolves no uid key at all.
        let err = solve_test_network_json(
            &case3_json(),
            r#"{"formulation":"dcopf","edits":{"deltas":{"buses:1":1.0}}}"#,
        )
        .unwrap_err();
        assert!(err.contains("unknown demand delta bus"), "got: {err}");
    }

    #[test]
    fn duplicate_canonical_uids_reject_even_an_unedited_solve() {
        let mut net = crate::model::parse_matpower(CASE3).expect("parse");
        net.buses_mut()[0].uid = Some("same-bus".into());
        net.buses_mut()[1].uid = Some("same-bus".into());
        let error = solve_network(&net, &SolveRequest::default()).unwrap_err();
        assert!(error.contains("duplicate bus uid"), "{error}");

        net.buses_mut()[1].uid = Some("different-bus".into());
        net.branches_mut()[0].uid = Some("same-branch".into());
        net.branches_mut()[1].uid = Some("same-branch".into());
        let error = solve_network(&net, &SolveRequest::default()).unwrap_err();
        assert!(error.contains("duplicate branch uid"), "{error}");
    }

    #[test]
    fn numeric_looking_uids_reject_before_key_resolution() {
        for uid in ["2", "02", "+2", "-2", "9007199254740993"] {
            let mut net = crate::model::parse_matpower(CASE3).expect("parse");
            net.buses_mut()[0].uid = Some(uid.into());
            let error = solve_network(&net, &SolveRequest::default()).unwrap_err();
            assert!(
                error.contains("ambiguous with a numeric element id"),
                "{error}"
            );
        }
    }

    #[test]
    #[cfg(feature = "sensitivity")]
    fn acpf_rejects_remote_generator_voltage_control() {
        let mut net = crate::model::parse_matpower(CASE3).expect("parse");
        net.generators_mut()[0].regulated_bus = Some(powerio::BusId(2));
        let request = SolveRequest {
            formulation: Problem::AcPf,
            ..SolveRequest::default()
        };
        let error = solve_network(&net, &request).unwrap_err();
        assert!(error.contains("regulating a remote bus"), "{error}");
    }

    #[test]
    fn id_and_uid_aliases_are_aggregated_before_bounds() {
        let network = case3_with_uids_json();
        let base: Value = serde_json::from_str(
            &solve_test_network_json(&network, r#"{"formulation":"dcopf"}"#).unwrap(),
        )
        .unwrap();
        let cancelled: Value = serde_json::from_str(
            &solve_test_network_json(
                &network,
                r#"{"formulation":"dcopf","edits":{"deltas":{"2":-1000.0,"buses:1":1000.0},"rates":{"1":-1000.0,"branches:0":1000.0}}}"#,
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(base["objective"], cancelled["objective"]);
        assert_eq!(base["flows"], cancelled["flows"]);

        for edits in [
            r#"{"deltas":{"2":-1000.0,"buses:1":1.0}}"#,
            r#"{"deltas":{"2":1.0,"buses:1":-1000.0}}"#,
        ] {
            let request = format!(r#"{{"formulation":"dcopf","edits":{edits}}}"#);
            let error = solve_test_network_json(&network, &request).unwrap_err();
            assert!(error.contains("would make demand negative"), "{error}");
        }
        for edits in [
            r#"{"rates":{"1":-100000.0,"branches:0":1.0}}"#,
            r#"{"rates":{"1":1.0,"branches:0":-100000.0}}"#,
        ] {
            let request = format!(r#"{{"formulation":"dcopf","edits":{edits}}}"#);
            let error = solve_test_network_json(&network, &request).unwrap_err();
            assert!(error.contains("line limit non-positive"), "{error}");
        }
    }

    #[test]
    fn response_scalars_echo_uids() {
        let out =
            solve_test_network_json(&case3_with_uids_json(), r#"{"formulation":"dcopf"}"#).unwrap();
        let v: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["lmp"][1]["uid"], "buses:1");
        assert_eq!(v["va"][0]["uid"], "buses:0");
        assert_eq!(v["flows"][0]["uid"], "branches:0");
        // A network whose source supplied no uids carries the ones PowerIO
        // assigned: the bus number and the branch terminals.
        let out = solve_test_network_json(&case3_json(), r#"{"formulation":"dcopf"}"#).unwrap();
        let v: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["lmp"][1]["uid"], "2");
        assert_eq!(v["flows"][0]["uid"], "1-2");
    }

    #[test]
    fn payload_ids_survive_out_of_service_elements() {
        let out = solve_test_network_json(&case3_with_outages_json(), r#"{"formulation":"dcopf"}"#)
            .expect("solve");
        let v: Value = serde_json::from_str(&out).unwrap();
        let branches: Vec<i64> = v["flows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["branch"].as_i64().unwrap())
            .collect();
        let gens: Vec<i64> = v["dispatch"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["gen"].as_i64().unwrap())
            .collect();
        assert_eq!(branches, vec![2, 3]);
        assert_eq!(gens, vec![2]);
    }

    #[test]
    fn portable_solve_disables_undeclared_load_shedding() {
        // Generation capacity (0.8 pu) below the 0.9 pu load is infeasible under the
        // declared PowerIO instance. The public response cannot hide a private shed.
        let mut net = crate::model::parse_matpower(CASE3).expect("parse");
        for generator in net.generators_mut() {
            generator.pmax = 40.0;
        }
        let instance = DcOpfInstance::from_network(net).expect("instance");

        let result = solve_instance(&instance, &SolveRequest::default());
        assert!(
            result.is_err(),
            "expected infeasible without shedding, got {result:?}"
        );
    }

    #[test]
    fn capabilities_lists_formulations() {
        let v: Value = serde_json::from_str(&capabilities_json()).unwrap();
        let arr = v.as_array().unwrap();
        let tags: Vec<&str> = arr
            .iter()
            .map(|f| f["formulation"].as_str().unwrap())
            .collect();
        assert_eq!(tags, vec!["dcpf", "dcopf", "acpf", "socwr", "acopf"]);
        // DC OPF is always built. AC OPF keeps a stable JSON format entry and
        // reports availability according to the opt-in feature.
        let dc_opf = arr.iter().find(|f| f["formulation"] == "dcopf").unwrap();
        assert_eq!(dc_opf["available"], true);
        let acopf = arr.iter().find(|f| f["formulation"] == "acopf").unwrap();
        assert_eq!(acopf["available"], cfg!(feature = "acopf"));
    }

    #[cfg(feature = "sensitivity")]
    #[test]
    fn dc_opf_sensitivity_cell() {
        // sens_bus 2 is dense index 1 in case3 (bus ids 1, 2, 3).
        let req = r#"{"formulation":"dcopf","sensitivities":[{"operand":{"Price":"Active"},"parameter":{"Demand":"Active"},"indices":[1]}]}"#;
        let out = solve_test_network_json(&case3_json(), req).expect("solve");
        let v: Value = serde_json::from_str(&out).unwrap();
        let sens = v["sensitivities"].as_array().unwrap();
        assert_eq!(sens.len(), 1);
        let m = &sens[0];
        assert_eq!(m["units"], "(objective_unit/MW)/MW");
        assert_eq!(m["cols"].as_array().unwrap()[0]["element"]["Bus"], 2);
        let rows = m["values"].as_array().unwrap();
        assert_eq!(rows.len(), 3);
        for r in rows {
            assert!(r.as_array().unwrap()[0].as_f64().unwrap() > 0.0);
        }
    }

    #[cfg(feature = "sensitivity")]
    #[test]
    fn unsupported_cell_errors() {
        // DC has no W-space squared voltage.
        let req = r#"{"formulation":"dcopf","sensitivities":[{"operand":{"Voltage":"Squared"},"parameter":{"Demand":"Active"}}]}"#;
        let err = solve_test_network_json(&case3_json(), req).unwrap_err();
        assert!(err.contains("does not support"), "got: {err}");
    }

    #[cfg(feature = "sensitivity")]
    #[test]
    fn ac_pf_reports_voltages_and_injections() {
        let out =
            solve_test_network_json(&case3_json(), r#"{"formulation":"acpf"}"#).expect("solve");
        let v: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["formulation"], "acpf");
        assert_eq!(v["vm"].as_array().unwrap().len(), 3);
        assert_eq!(v["va"].as_array().unwrap().len(), 3);
        assert_eq!(v["injections"].as_array().unwrap().len(), 3);
        assert!(v["lmp"].is_null());
    }

    #[cfg(feature = "sensitivity")]
    #[test]
    fn typed_ac_pf_instance_uses_its_declared_bus_specifications() {
        let network = crate::model::parse_matpower(CASE3).expect("parse");
        let instance = AcPfInstance::from_network(network).expect("instance");
        let request = SolveRequest {
            formulation: Problem::AcPf,
            ..Default::default()
        };
        let response = solve_ac_pf_instance(&instance, &request).expect("typed AC PF");
        assert_eq!(response.formulation, Problem::AcPf);
        assert_eq!(response.vm.as_ref().unwrap().len(), 3);
        assert_eq!(response.injections.as_ref().unwrap().len(), 3);
        assert!(response.lmp.is_none());
    }

    /// A bus coded PV whose only generator is out of service has nothing to
    /// hold its voltage. PowerIO 0.12.4 specifies it as PQ, so the voltage is
    /// solved for; it was held at the stated magnitude before.
    #[cfg(feature = "sensitivity")]
    #[test]
    fn ac_pf_frees_a_pv_bus_whose_generator_is_out_of_service() {
        let mut network = case9_network();
        let bus = powerio::BusId(2);
        let position = network
            .buses()
            .iter()
            .position(|b| b.id == bus)
            .expect("bus 2");
        assert_eq!(network.buses()[position].kind, powerio::BusType::Pv);
        for generator in network.generators_mut() {
            if generator.bus == bus {
                generator.in_service = false;
            }
        }
        let instance = AcPfInstance::from_network(network).expect("instance");
        assert!(matches!(
            instance.specifications()[position],
            powerio::AcBusSpecification::Pq { .. }
        ));
        let request = SolveRequest {
            formulation: Problem::AcPf,
            ..Default::default()
        };
        let response = solve_ac_pf_instance(&instance, &request).expect("typed AC PF");
        let vm = by_bus(response.vm.as_ref().expect("magnitudes"))[&2];
        // pypowsybl 1.16.1 solves the same case to 1.0109 pu at this bus; held
        // at its stated magnitude it would be 1.0.
        assert!((vm - 1.0109).abs() < 1e-3, "bus 2 solved to {vm}");
        let freed: Vec<_> = response
            .diagnostics
            .iter()
            .filter(|d| d.code == "TRANSFORM.INSTANCE.ASSUMPTION")
            .collect();
        assert_eq!(freed.len(), 1, "{:?}", response.diagnostics);
        assert_eq!(freed[0].buses, vec![2]);
    }

    #[cfg(feature = "sensitivity")]
    #[test]
    fn dc_pf_reports_angles_and_flows() {
        let out =
            solve_test_network_json(&case3_json(), r#"{"formulation":"dcpf"}"#).expect("solve");
        let v: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["formulation"], "dcpf");
        assert_eq!(v["va"].as_array().unwrap().len(), 3);
        assert_eq!(v["flows"].as_array().unwrap().len(), 3);
        assert!(v["lmp"].is_null());
        assert!(v["dispatch"].is_null());
    }

    #[cfg(feature = "sensitivity")]
    #[test]
    fn dc_pf_served_results_match_for_raw_and_normalized_inputs() {
        let raw = crate::model::parse_matpower(CASE3).expect("parse case3");
        let normalized = raw.to_normalized().expect("normalize case3");
        let request = SolveRequest {
            formulation: Problem::DcPf,
            ..Default::default()
        };
        let a = solve_network(&raw, &request).expect("solve raw DCPF");
        let b = solve_network(&normalized, &request).expect("solve normalized DCPF");

        let a_va = a.va.as_ref().expect("raw angles");
        let b_va = b.va.as_ref().expect("normalized angles");
        assert_eq!(a_va.len(), b_va.len());
        for (left, right) in a_va.iter().zip(b_va) {
            assert_eq!(left.bus, right.bus);
            assert!((left.value - right.value).abs() < 1e-8);
        }
        let a_flows = a.flows.as_ref().expect("raw flows");
        let b_flows = b.flows.as_ref().expect("normalized flows");
        assert_eq!(a_flows.len(), b_flows.len());
        for (left, right) in a_flows.iter().zip(b_flows) {
            assert_eq!(left.branch, right.branch);
            assert!((left.pf - right.pf).abs() < 1e-8);
        }
    }

    #[cfg(feature = "conic")]
    #[test]
    fn socwr_reports_w_and_reactive_capable_sensitivity() {
        let req = r#"{"formulation":"socwr","sensitivities":[{"operand":{"Price":"Reactive"},"parameter":{"Demand":"Active"}}]}"#;
        let out = solve_test_network_json(&case3_json(), req).expect("solve");
        let v: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["formulation"], "socwr");
        assert_eq!(v["w"].as_array().unwrap().len(), 3);
        let m = &v["sensitivities"].as_array().unwrap()[0];
        assert_eq!(m["units"], "(objective_unit/MVAr)/MW");
        for row in m["values"].as_array().unwrap() {
            for x in row.as_array().unwrap() {
                assert!(x.as_f64().unwrap().is_finite());
            }
        }
    }

    #[cfg(not(feature = "acopf"))]
    #[test]
    fn acopf_is_not_available_in_this_build() {
        let err = solve_test_network_json(&case3_json(), r#"{"formulation":"acopf"}"#).unwrap_err();
        assert!(err.contains("requires the `acopf` feature"), "got: {err}");
    }

    #[cfg(feature = "acopf")]
    #[test]
    fn acopf_residuals_keep_units_and_objective_error_separate() {
        let network = crate::model::parse_matpower(CASE3).unwrap();
        let instance = AcOpfInstance::from_network(network.clone()).unwrap();
        let mut solved = crate::model::solve_ac_opf_cancellable(&instance, None).unwrap();
        solved.residuals.active_balance = 1e-7;
        solved.residuals.reactive_balance = 2e-7;
        solved.residuals.objective = 0.25;
        let value = serde_json::to_value(ac_opf_assemble(&network, &solved).unwrap()).unwrap();
        let diagnostics = &value["iterations"];
        assert!((diagnostics["primal_residual"].as_f64().unwrap() - 2e-5).abs() < 1e-12);
        assert!(
            (diagnostics["residuals"]["active_balance_mw"]
                .as_f64()
                .unwrap()
                - 1e-5)
                .abs()
                < 1e-12
        );
        assert_eq!(diagnostics["residuals"]["objective_relative_error"], 0.25);
    }

    #[cfg(feature = "acopf")]
    #[test]
    fn acopf_is_available_with_prices() {
        let out = solve_test_network_json(&case3_json(), r#"{"formulation":"acopf"}"#)
            .expect("solve AC OPF");
        let value: Value = serde_json::from_str(&out).expect("response JSON");
        assert_eq!(value["formulation"], "acopf");
        assert_eq!(value["status"], "feasible");
        assert_eq!(value["vm"].as_array().map(Vec::len), Some(3));
        assert_eq!(value["va"].as_array().map(Vec::len), Some(3));
        assert_eq!(value["dispatch"].as_array().map(Vec::len), Some(2));
        assert_eq!(value["injections"].as_array().map(Vec::len), Some(3));
        assert_eq!(value["flows"].as_array().map(Vec::len), Some(3));
        assert_eq!(value["iterations"]["solver_status"], "Solve_Succeeded");
        assert!(value["iterations"]["primal_residual"]
            .as_f64()
            .is_some_and(|residual| residual < 1.0e-6));
        assert!(value["iterations"]["solver_kkt_error"].is_number());
        assert_eq!(
            value["iterations"]["model_fingerprint"]
                .as_str()
                .map(str::len),
            Some(64)
        );
        // Marginal cost of demand in objective units per MW: generator 1 is
        // unconstrained at bus 1, so its marginal cost is the price there.
        let lmp = value["lmp"].as_array().expect("active prices");
        assert_eq!(lmp.len(), 3);
        let pg1 = value["dispatch"][0]["pg"].as_f64().unwrap();
        let price1 = lmp[0]["value"].as_f64().unwrap();
        assert!((price1 - (2.0 * 0.11 * pg1 + 5.0)).abs() < 1e-5, "{price1}");
        assert_eq!(lmp[1]["bus"], 2);
        assert!(lmp[1]["value"].as_f64().unwrap() > price1);
        assert_eq!(value["lmp_q"].as_array().map(Vec::len), Some(3));

        let capabilities: Value = serde_json::from_str(&capabilities_json()).expect("capabilities");
        let capability = capabilities
            .as_array()
            .expect("capability array")
            .iter()
            .find(|capability| capability["formulation"] == "acopf")
            .expect("AC OPF capability");
        assert_eq!(capability["available"], true);
        assert_eq!(
            capability["blocks"],
            serde_json::json!([
                "lmp",
                "lmp_q",
                "vm",
                "va",
                "injections",
                "flows",
                "dispatch"
            ])
        );
    }

    #[cfg(feature = "acopf")]
    #[test]
    fn typed_ac_opf_module_dispatches_and_edits_apply_to_an_independent_case() {
        let network = crate::model::parse_matpower(CASE3).expect("parse");
        let instance = AcOpfInstance::from_network(network).expect("instance");
        let module = powerio::PioModule::new(powerio::PioValue::AcOpfInstance(instance));
        let text = crate::ir::serialize_module(&module).expect("module JSON");

        let response =
            solve_module_json(&text, r#"{"formulation":"acopf"}"#).expect("typed AC OPF solve");
        let response: Value = serde_json::from_str(&response).expect("response JSON");
        assert_eq!(response["formulation"], "acopf");
        assert_eq!(response["status"], "feasible");

        let wrong = solve_module_json(&text, r#"{"formulation":"dcopf"}"#)
            .expect_err("wrong formulation must reject");
        assert!(wrong.contains("ac_opf_instance cannot be solved as DcOpf"));

        let edited = solve_module_json(
            &text,
            r#"{"formulation":"acopf","edits":{"deltas":{"2":1.0}}}"#,
        )
        .expect("edited AC OPF");
        let edited: SolveResponse = serde_json::from_str(&edited).unwrap();
        assert!(edited.objective.unwrap() > response["objective"].as_f64().unwrap());
        let original = solve_module_json(&text, r#"{"formulation":"acopf"}"#).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&original).unwrap(), response);
        assert!(solve_module_json(
            &text,
            r#"{"formulation":"acopf","edits":{"deltas":{"999999":1.0}}}"#
        )
        .is_err());
    }

    #[cfg(feature = "acopf")]
    #[test]
    fn ac_opf_cancellation_is_checked_before_model_construction() {
        let network = crate::model::parse_matpower(CASE3).expect("parse");
        let instance = AcOpfInstance::from_network(network).expect("instance");
        let cancel = Arc::new(AtomicBool::new(true));
        let error = solve_ac_opf_instance_cancellable(
            &instance,
            &SolveRequest {
                formulation: Problem::Acopf,
                ..SolveRequest::default()
            },
            Some(cancel),
        )
        .expect_err("pre-cancelled solve must stop");
        assert!(error.contains("cancelled"), "got: {error}");
    }

    #[cfg(feature = "acopf")]
    fn case3_acopf_instance() -> AcOpfInstance {
        AcOpfInstance::from_network(crate::model::parse_matpower(CASE3).expect("parse"))
            .expect("instance")
    }

    #[cfg(feature = "acopf")]
    fn acopf_request(solver: Option<SolverSettings>) -> ControlledRequest {
        ControlledRequest {
            request: SolveRequest {
                formulation: Problem::Acopf,
                ..SolveRequest::default()
            },
            solver,
            ..ControlledRequest::default()
        }
    }

    #[cfg(feature = "acopf")]
    #[test]
    fn a_controlled_ac_opf_reports_phases_and_iterations_and_solves() {
        use std::sync::Mutex;
        let events = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&events);
        let control = SolveControl::new()
            .with_min_interval(std::time::Duration::ZERO)
            .with_observer(move |event| {
                seen.lock().unwrap().push(event.clone());
                crate::control::Flow::Continue
            });
        let outcome = solve_ac_opf_instance_controlled(
            &case3_acopf_instance(),
            &acopf_request(None),
            control,
        )
        .expect("solve");
        let SolveOutcome::Solved(output) = outcome else {
            panic!("case3 should solve: {outcome:?}");
        };
        assert!(output.response.objective.is_some());
        let events = events.lock().unwrap();
        assert!(matches!(&events[0], crate::SolveEvent::Phase { label } if label == "base solve"));
        let iterations: Vec<usize> = events
            .iter()
            .filter_map(|event| match event {
                crate::SolveEvent::Iteration { iteration, .. } => Some(*iteration),
                _ => None,
            })
            .collect();
        assert!(iterations.len() > 2, "{events:?}");
        assert!(iterations.windows(2).all(|pair| pair[1] > pair[0]));
    }

    #[cfg(feature = "acopf")]
    #[test]
    fn checkpoints_carry_the_point_a_solve_has_reached() {
        use std::sync::Mutex;
        let points = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&points);
        let control = SolveControl::new()
            .with_checkpoints(std::time::Duration::ZERO)
            .with_observer(move |event| {
                if let crate::SolveEvent::Checkpoint { point } = event {
                    seen.lock()
                        .unwrap()
                        .push((point.iterations, point.max_violation.unwrap()));
                    let response = point.response.as_ref().unwrap();
                    assert_eq!(response.vm.as_ref().map(Vec::len), Some(3));
                    assert_eq!(response.dispatch.as_ref().map(Vec::len), Some(2));
                    // Compact: the derived per-element blocks are left out.
                    assert!(response.flows.is_none());
                    assert!(response.injections.is_none());
                }
                crate::control::Flow::Continue
            });
        let outcome = solve_ac_opf_instance_controlled(
            &case3_acopf_instance(),
            &acopf_request(None),
            control,
        )
        .expect("solve");
        assert!(matches!(outcome, SolveOutcome::Solved(_)));
        let points = points.lock().unwrap();
        assert!(points.len() > 2, "{points:?}");
        // The residual falls as the solve converges.
        assert!(points.last().unwrap().1 < points[0].1, "{points:?}");
    }

    #[cfg(feature = "acopf")]
    #[test]
    fn a_checkpoint_stop_is_the_final_observer_call() {
        let mut stopped = false;
        let control = SolveControl::new()
            .with_checkpoints(std::time::Duration::ZERO)
            .with_min_interval(std::time::Duration::ZERO)
            .with_observer(move |event| {
                assert!(!stopped, "event after checkpoint stop: {event:?}");
                if let crate::SolveEvent::Checkpoint { .. } = event {
                    stopped = true;
                    return crate::Flow::Stop;
                }
                crate::Flow::Continue
            });
        let outcome = solve_ac_opf_instance_controlled(
            &case3_acopf_instance(),
            &acopf_request(None),
            control,
        )
        .unwrap();
        let SolveOutcome::Stopped(point) = outcome else {
            panic!("expected a stopped solve");
        };
        assert_eq!(point.reason, StopReason::Requested);
        assert_eq!(point.iterations, 1);
        assert!(point.response.is_some());
    }

    #[cfg(feature = "acopf")]
    #[test]
    fn an_observer_stop_keeps_the_last_point_with_its_residual() {
        let control = SolveControl::new()
            .with_min_interval(std::time::Duration::ZERO)
            .with_observer(|event| match event {
                crate::SolveEvent::Iteration { iteration, .. } if *iteration >= 2 => {
                    crate::control::Flow::Stop
                }
                _ => crate::control::Flow::Continue,
            });
        let outcome = solve_ac_opf_instance_controlled(
            &case3_acopf_instance(),
            &acopf_request(None),
            control,
        )
        .expect("a stop is an outcome");
        let SolveOutcome::Stopped(stopped) = outcome else {
            panic!("expected a stopped solve: {outcome:?}");
        };
        assert_eq!(stopped.reason, StopReason::Requested);
        assert_eq!(stopped.iterations, 2);
        assert!(stopped.max_violation.unwrap().is_finite());
        assert_eq!(
            stopped.response.as_ref().unwrap().vm.as_ref().map(Vec::len),
            Some(3)
        );
        assert!(
            serde_json::to_value(&stopped.response)
                .unwrap()
                .get("lmp")
                .is_none(),
            "a stopped point has no prices"
        );
        let error = stopped.to_error();
        assert_eq!(error.code, ErrorCode::Cancelled);
        assert!(
            error.message.starts_with("AC OPF solve cancelled after 2"),
            "{error}"
        );
    }

    #[cfg(feature = "acopf")]
    #[test]
    fn iteration_caps_retain_the_same_point_as_an_observer_stop() {
        let instance = case3_acopf_instance();
        for cap in [1, 3, 5, 10] {
            let capped = solve_ac_opf_instance_controlled(
                &instance,
                &acopf_request(Some(SolverSettings {
                    max_iterations: Some(cap),
                    ..Default::default()
                })),
                SolveControl::new(),
            )
            .unwrap();
            let control = SolveControl::new()
                .with_min_interval(std::time::Duration::ZERO)
                .with_observer(move |event| match event {
                    crate::SolveEvent::Iteration { iteration, .. }
                        if *iteration == cap as usize =>
                    {
                        crate::Flow::Stop
                    }
                    _ => crate::Flow::Continue,
                });
            let observed =
                solve_ac_opf_instance_controlled(&instance, &acopf_request(None), control).unwrap();
            let json = serde_json::to_value(&capped).unwrap();
            assert_eq!(json["outcome"], "stopped");
            assert_eq!(json["iterations"], cap);
            assert_eq!(json["reason"], "iteration_limit");
            assert_eq!(json["response"]["status"], "stopped");
            for key in ["lmp", "lmp_q", "sensitivities", "iterations"] {
                assert!(json["response"].get(key).is_none());
            }
            let value = serde_json::to_value(&observed).unwrap();
            assert_eq!(json["response"], value["response"]);
            assert_eq!(json["max_violation"], value["max_violation"]);
            serde_json::from_value::<SolveOutcome>(json).expect("round trip the stopped point");
        }
    }

    #[cfg(all(feature = "acopf", feature = "sensitivity"))]
    #[test]
    fn preparatory_iterations_observe_the_parent_deadline_and_stop_flag() {
        let instance = case3_acopf_instance();
        for start in [OpfStart::PowerFlow {}, OpfStart::DcOpf {}] {
            let flag = Arc::new(AtomicBool::new(false));
            let control = SolveControl::new()
                .with_stop(flag.clone())
                .with_deadline(std::time::Instant::now());
            // Call the preparation directly so the outer checks before and
            // after it cannot mask an inner solve that ignored the deadline.
            let timed = ac_opf_start(&instance, &start, None, &control).unwrap_err();
            assert_eq!(timed.code, ErrorCode::NotConverged);
            assert!(timed.message.contains("time limit"));
            flag.store(true, std::sync::atomic::Ordering::Relaxed);
            let stopped = ac_opf_start(&instance, &start, None, &control).unwrap_err();
            assert_eq!(stopped.code, ErrorCode::Cancelled);
        }
    }

    #[cfg(feature = "acopf")]
    #[test]
    fn dc_warm_start_keeps_the_active_ac_constraints() {
        use powerio_prob::ConstraintSelection;
        let mut network = crate::model::parse_matpower(CASE3).unwrap();
        for branch in network.branches_mut() {
            branch.rate_a = 5.;
        }
        let constrained = AcOpfInstance::from_network(network).unwrap();
        let start = OpfStart::DcOpf {};
        assert!(ac_opf_start(&constrained, &start, None, &SolveControl::new()).is_err());
        let mut selection = constrained.constraints().clone();
        selection.thermal_limits = ConstraintSelection::None;
        let instance = constrained.with_constraints(selection);
        let expected = solved_output(&instance, &acopf_request(None));
        let actual = solved_output(
            &instance,
            &ControlledRequest {
                opf_start: Some(start),
                ..acopf_request(None)
            },
        );
        let difference = actual.response.objective.unwrap() - expected.response.objective.unwrap();
        assert!(difference.abs() < 1e-4, "objective changed by {difference}");
    }

    #[cfg(feature = "acopf")]
    #[test]
    fn dc_start_of_a_feasibility_problem_needs_no_generator_cost() {
        let mut network = crate::model::parse_matpower(CASE3).unwrap();
        network.generators_mut()[1].cost = None;
        let instance = AcOpfInstance::from_network(network)
            .unwrap()
            .with_objective(powerio_prob::Objective::none());
        ac_opf_start(&instance, &OpfStart::DcOpf {}, None, &SolveControl::new())
            .expect("DC feasibility start");
    }

    #[cfg(feature = "acopf")]
    #[test]
    fn a_solved_iteration_count_matches_the_budget_including_restoration() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let mut network = crate::model::parse_matpower(CASE3).unwrap();
        network.branches_mut()[2].rate_a = 40.;
        let instance = AcOpfInstance::from_network(network).unwrap();
        let mut req = ControlledRequest {
            opf_start: Some(OpfStart::Flat {}),
            soft_limits: Some(SoftLimits {
                penalty: Some(5.),
                ..SoftLimits::default()
            }),
            ..acopf_request(None)
        };
        let count = Arc::new(AtomicUsize::new(0));
        let observed = Arc::clone(&count);
        let control = SolveControl::new()
            .with_min_interval(std::time::Duration::ZERO)
            .with_observer(move |event| {
                if let crate::SolveEvent::Iteration { iteration, .. } = event {
                    observed.store(*iteration, Ordering::Relaxed);
                }
                crate::control::Flow::Continue
            });
        let SolveOutcome::Solved(output) =
            solve_ac_opf_instance_controlled(&instance, &req, control).unwrap()
        else {
            panic!("uncapped solve should converge");
        };
        let Some(Iterations::Nlp {
            total_nlp_iterations: Some(total),
            ..
        }) = output.response.iterations
        else {
            panic!("missing total");
        };
        assert_eq!(total, count.load(Ordering::Relaxed));
        req.solver = Some(SolverSettings {
            max_iterations: Some(total.try_into().unwrap()),
            ..Default::default()
        });
        let repeated = solved_output(&instance, &req);
        assert_eq!(repeated.response.objective, output.response.objective);
    }

    #[cfg(feature = "acopf")]
    #[test]
    fn stop_before_start_has_no_invented_iterate() {
        let instance = case3_acopf_instance();
        for reason in [StopReason::TimeLimit, StopReason::Requested] {
            let control = SolveControl::new()
                .with_stop(Arc::new(AtomicBool::new(reason == StopReason::Requested)));
            let req = ControlledRequest {
                opf_start: Some(OpfStart::DcOpf {}),
                ..acopf_request(Some(SolverSettings {
                    time_limit_s: Some(1e-15),
                    ..Default::default()
                }))
            };
            let SolveOutcome::Stopped(stop) =
                solve_ac_opf_instance_controlled(&instance, &req, control).unwrap()
            else {
                panic!("expected a stop");
            };
            assert_eq!(stop.reason, reason);
            assert_eq!(stop.iterations, 0);
            assert!(
                stop.response.is_none() && stop.max_violation.is_none() && stop.feasible.is_none()
            );
        }
    }

    #[cfg(feature = "acopf")]
    #[test]
    fn warm_starts_refuse_stale_and_duplicate_identities() {
        for data in [
            r#""vm":[{"bus":9999,"value":1.0}]"#,
            r#""va":[{"bus":1,"uid":"other","value":0.0}]"#,
            r#""vm":[{"bus":1,"value":1.0},{"bus":1,"value":0.98}]"#,
            r#""dispatch":[{"gen":0,"pg":10.0}]"#,
            r#""dispatch":[{"gen":1,"bus":3,"pg":10.0}]"#,
        ] {
            let json =
                format!(r#"{{"formulation":"acopf","opf_start":{{"from":"solution",{data}}}}}"#);
            let error = solve_module_output_json(&case3_module_json(), &json).unwrap_err();
            assert_eq!(error.code, ErrorCode::InvalidRequest, "{error}");
            assert!(error.message.contains("opf_start"));
        }
    }

    #[cfg(feature = "acopf")]
    #[test]
    fn the_iteration_limit_stops_a_solve_and_the_old_entry_point_reports_it() {
        let settings = SolverSettings {
            max_iterations: Some(3),
            ..SolverSettings::default()
        };
        let instance = case3_acopf_instance();
        let outcome = solve_ac_opf_instance_controlled(
            &instance,
            &acopf_request(Some(settings.clone())),
            SolveControl::new(),
        )
        .expect("a limit is an outcome");
        let SolveOutcome::Stopped(stopped) = outcome else {
            panic!("expected a stopped solve: {outcome:?}");
        };
        assert_eq!(stopped.reason, StopReason::IterationLimit);
        assert_eq!(stopped.iterations, 3);
        assert_eq!(stopped.feasible, Some(false));
        let error = solve_ac_opf_with_settings(&instance, &acopf_request(Some(settings)))
            .expect_err("the uncontrolled entry point reports the stop as an error");
        // The uncontrolled entry point keeps its earlier report of a spent
        // budget.
        assert_eq!(error.code, ErrorCode::NotConverged);
        assert!(error.message.contains("budget of 3 iterations"), "{error}");
    }

    #[cfg(feature = "acopf")]
    #[test]
    fn a_solve_that_converges_on_its_last_allowed_iteration_is_accepted() {
        let instance = case3_acopf_instance();
        let SolveOutcome::Solved(free) =
            solve_ac_opf_instance_controlled(&instance, &acopf_request(None), SolveControl::new())
                .expect("solve")
        else {
            panic!("case3 should solve");
        };
        let Some(Iterations::Nlp { nlp_iterations, .. }) = free.response.iterations else {
            panic!("an AC OPF reports its iterations");
        };
        let settings = SolverSettings {
            max_iterations: Some(u32::try_from(nlp_iterations).unwrap()),
            ..SolverSettings::default()
        };
        let outcome = solve_ac_opf_instance_controlled(
            &instance,
            &acopf_request(Some(settings)),
            SolveControl::new(),
        )
        .expect("solve");
        assert!(
            matches!(outcome, SolveOutcome::Solved(_)),
            "converging on iteration {nlp_iterations} with that limit: {outcome:?}"
        );
    }

    #[cfg(feature = "acopf")]
    #[test]
    fn limits_beyond_what_the_solver_or_clock_can_hold_are_handled() {
        let instance = case3_acopf_instance();
        let huge = SolverSettings {
            time_limit_s: Some(1e20),
            ..SolverSettings::default()
        };
        let outcome = solve_ac_opf_instance_controlled(
            &instance,
            &acopf_request(Some(huge)),
            SolveControl::new(),
        )
        .expect("a time limit past the clock is no limit");
        assert!(matches!(outcome, SolveOutcome::Solved(_)));
        let too_many = SolverSettings {
            max_iterations: Some(u32::MAX),
            ..SolverSettings::default()
        };
        let error = solve_ac_opf_with_settings(&instance, &acopf_request(Some(too_many)))
            .expect_err("POUNCE takes 32-bit iteration limits");
        assert_eq!(error.code, ErrorCode::OutOfRange);
    }

    #[cfg(all(feature = "acopf", feature = "sensitivity"))]
    #[test]
    fn sensitivities_are_refused_under_soft_limits() {
        let request: ControlledRequest = serde_json::from_str(
            r#"{"formulation":"acopf","soft_limits":{},
                "sensitivities":[{"operand":{"Price":"Active"},"parameter":"LineLimit"}]}"#,
        )
        .expect("request");
        let error = solve_ac_opf_with_settings(&case3_acopf_instance(), &request)
            .expect_err("soft-limit sensitivities");
        assert_eq!(error.code, ErrorCode::Unsupported);
    }

    #[cfg(feature = "acopf")]
    #[test]
    fn a_time_limit_stops_a_solve_that_outlives_it() {
        let settings = SolverSettings {
            time_limit_s: Some(0.2),
            ..SolverSettings::default()
        };
        // The observer holds the first iteration past the limit.
        let control = SolveControl::new().with_observer(|event| {
            if matches!(event, crate::SolveEvent::Iteration { .. }) {
                std::thread::sleep(std::time::Duration::from_millis(300));
            }
            crate::control::Flow::Continue
        });
        let outcome = solve_ac_opf_instance_controlled(
            &case3_acopf_instance(),
            &acopf_request(Some(settings)),
            control,
        )
        .expect("a limit is an outcome");
        let SolveOutcome::Stopped(stopped) = outcome else {
            panic!("expected a stopped solve: {outcome:?}");
        };
        assert_eq!(stopped.reason, StopReason::TimeLimit);
    }

    #[cfg(feature = "acopf")]
    #[test]
    fn solver_settings_are_checked_and_reach_only_acopf() {
        let loose = SolverSettings {
            tolerance: Some(1e-6),
            constraint_tolerance: Some(1e-5),
            acceptable_tolerance: Some(1e-5),
            ..SolverSettings::default()
        };
        let outcome = solve_ac_opf_instance_controlled(
            &case3_acopf_instance(),
            &acopf_request(Some(loose)),
            SolveControl::new(),
        )
        .expect("loose tolerances solve");
        assert!(matches!(outcome, SolveOutcome::Solved(_)));
        let bad = SolverSettings {
            time_limit_s: Some(-1.0),
            ..SolverSettings::default()
        };
        let error = solve_ac_opf_with_settings(&case3_acopf_instance(), &acopf_request(Some(bad)))
            .expect_err("a negative time limit is refused");
        assert_eq!(error.code, ErrorCode::OutOfRange);
        let error = solve_test_network_json(
            &case3_json(),
            r#"{"formulation":"dcopf","solver":{"max_iterations":5}}"#,
        )
        .expect_err("dcopf refuses solver settings");
        assert!(error.contains("apply only to acopf"), "{error}");
    }

    #[cfg(feature = "acopf")]
    fn solved_output(instance: &AcOpfInstance, request: &ControlledRequest) -> SolveOutput {
        match solve_ac_opf_instance_controlled(instance, request, SolveControl::new())
            .expect("solve")
        {
            SolveOutcome::Solved(output) => *output,
            other => panic!("expected a solution: {other:?}"),
        }
    }

    #[cfg(all(feature = "acopf", feature = "sensitivity"))]
    #[test]
    fn power_flow_start_moves_the_slack_off_an_offline_generator() {
        let mut net = crate::model::parse_matpower(CASE3).unwrap();
        net.generators_mut()[0].in_service = false;
        // Only the remaining unit can balance the 90 MW load and losses.
        // Holding its stated MW would require an impossible external transfer.
        net.generators_mut()[1].pmax = 1200.;
        net.generators_mut()[1].pg = 1200.;
        let instance = AcOpfInstance::from_network(net).unwrap();
        let request = ControlledRequest {
            opf_start: Some(OpfStart::PowerFlow {}),
            ..acopf_request(None)
        };
        let response = solved_output(&instance, &request).response;
        let units = response.dispatch.unwrap();
        assert_eq!(units.len(), 1);
        assert_eq!(units[0].gen, 2);
        assert!((90.0..91.0).contains(&units[0].pg));
    }

    #[cfg(all(feature = "acopf", feature = "sensitivity"))]
    #[test]
    fn every_start_reaches_the_same_ac_opf_optimum() {
        let instance = case3_acopf_instance();
        let base = solved_output(&instance, &acopf_request(None)).response;
        let objective = base.objective.unwrap();
        let previous = OpfStart::Solution {
            vm: base.vm.clone().unwrap(),
            va: base.va.clone().unwrap(),
            dispatch: base.dispatch.clone().unwrap(),
        };
        for start in [
            OpfStart::Case {},
            OpfStart::Flat {},
            OpfStart::PowerFlow {},
            OpfStart::DcOpf {},
            previous,
        ] {
            let label = format!("{start:?}");
            let request = ControlledRequest {
                opf_start: Some(start),
                ..acopf_request(None)
            };
            let response = solved_output(&instance, &request).response;
            let found = response.objective.unwrap();
            assert!(
                (found - objective).abs() <= 1e-6 * objective.abs(),
                "{label}: {found} against {objective}"
            );
        }
    }

    #[cfg(feature = "acopf")]
    #[test]
    fn a_start_from_a_solution_parses_from_a_response() {
        for from in ["case", "flat", "power_flow", "dc_opf"] {
            let input = serde_json::json!({"opf_start": {"from": from, "vm": []}});
            assert!(serde_json::from_value::<ControlledRequest>(input).is_err());
        }
        let request: ControlledRequest = serde_json::from_str(
            r#"{"formulation":"acopf","opf_start":{"from":"solution",
                "vm":[{"bus":1,"value":1.0}],"dispatch":[{"gen":1,"pg":30.0,"qg":5.0}]}}"#,
        )
        .expect("request");
        assert!(matches!(request.opf_start, Some(OpfStart::Solution { .. })));
        assert!(
            serde_json::from_str::<ControlledRequest>(r#"{"opf_start":{"from":"nowhere"}}"#)
                .is_err()
        );
    }

    #[cfg(feature = "acopf")]
    #[test]
    fn three_winding_star_voltages_round_trip_as_a_solution_start() {
        let mut net = crate::model::parse_matpower(CASE3).unwrap();
        let mut windings = [1, 2, 3].map(|bus| powerio::Winding::new(powerio::BusId(bus)));
        for winding in &mut windings {
            winding.rate_a = net.base_mva();
        }
        let z = powerio::Impedance::new(0.02, 0.2, net.base_mva());
        net.transformers_3w_mut()
            .push(powerio::Transformer3W::new(windings, [z; 3]));
        let instance = AcOpfInstance::from_network(net).unwrap();
        let point = solved_output(&instance, &acopf_request(None)).response;
        assert_eq!(point.vm.as_ref().unwrap().len(), 4);
        let request = ControlledRequest {
            opf_start: Some(OpfStart::Solution {
                vm: point.vm.unwrap(),
                va: point.va.unwrap(),
                dispatch: point.dispatch.unwrap(),
            }),
            ..acopf_request(None)
        };
        let warm = solved_output(&instance, &request).response;
        assert!((warm.objective.unwrap() - point.objective.unwrap()).abs() < 1e-3);
        let error = solve_ac_opf_instance_controlled(
            &case3_acopf_instance(),
            &request,
            SolveControl::new(),
        )
        .unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidRequest);
    }

    #[cfg(feature = "acopf")]
    #[test]
    fn soft_limits_report_the_rating_a_tight_line_cannot_meet() {
        let network: BalancedNetwork =
            serde_json::from_str(&case3_line_1_2_rated_json(1)).expect("network");
        let instance = AcOpfInstance::from_network(network).expect("instance");
        // A 1 MVA rating no dispatch can meet: the hard program fails.
        assert!(solve_ac_opf_with_settings(&instance, &acopf_request(None)).is_err());
        let request = ControlledRequest {
            soft_limits: Some(SoftLimits::default()),
            ..acopf_request(None)
        };
        let response = solved_output(&instance, &request);
        let violations = response.limit_violations.as_ref().expect("violations");
        let thermal: Vec<_> = violations
            .iter()
            .filter(|v| v.kind == LimitKind::Thermal)
            .collect();
        assert_eq!(thermal.len(), 1, "{violations:?}");
        assert_eq!(thermal[0].branch, Some(1));
        assert!((thermal[0].limit - 1.0).abs() < 1e-9);
        assert!(thermal[0].amount > 0.0);
        assert!((thermal[0].value - thermal[0].limit - thermal[0].amount).abs() < 1e-6);
        assert!(response.violation_cost.unwrap() > 0.0);
        let capped = ControlledRequest {
            soft_limits: request.soft_limits,
            ..acopf_request(Some(SolverSettings {
                max_iterations: Some(10),
                ..Default::default()
            }))
        };
        let SolveOutcome::Stopped(stop) =
            solve_ac_opf_instance_controlled(&instance, &capped, SolveControl::new()).unwrap()
        else {
            panic!("early stop expected")
        };
        let point = stop.response.as_ref().unwrap();
        let thermal = point
            .limit_violations
            .as_ref()
            .unwrap()
            .iter()
            .find(|v| v.kind == LimitKind::Thermal)
            .unwrap();
        assert!(
            (point.residuals.as_ref().unwrap().thermal_limits_mva - thermal.amount).abs() < 1e-7
        );
        assert!(
            stop.max_violation.unwrap() >= thermal.amount / instance.network().base_mva() - 1e-12
        );
        assert_eq!(stop.feasible, Some(false));
        let relaxed = solved_output(
            &instance,
            &ControlledRequest {
                solver: Some(SolverSettings {
                    constraint_tolerance: Some(0.5),
                    ..Default::default()
                }),
                ..request
            },
        );
        let overloads = relaxed.limit_violations.unwrap();
        assert_eq!(overloads.len(), 1);
        let overload = &overloads[0];
        let flows = relaxed.response.flows.unwrap();
        let flow = flows.iter().find(|f| f.branch == 1).unwrap();
        let largest = flow
            .pf
            .hypot(flow.qf.unwrap())
            .max(flow.pt.unwrap().hypot(flow.qt.unwrap()));
        assert!((overload.amount - (largest - 1.0)).abs() < 1e-8);
        let expected = overload.amount / 100.0 * SoftLimits::DEFAULT_PENALTY;
        assert!((relaxed.violation_cost.unwrap() - expected).abs() < 1e-6);
    }

    #[cfg(all(feature = "acopf", feature = "sensitivity"))]
    #[test]
    fn soft_start_does_not_buy_whole_turns_of_angle_slack() {
        for limit in [40., 41., 45., 52.] {
            let mut network = crate::model::parse_matpower(CASE3).unwrap();
            network.branches_mut()[2].rate_a = limit;
            let instance = AcOpfInstance::from_network(network).unwrap();
            for start in [
                OpfStart::PowerFlow {},
                OpfStart::Case {},
                OpfStart::Flat {},
                OpfStart::DcOpf {},
                OpfStart::Solution {
                    vm: vec![],
                    dispatch: vec![],
                    va: vec![BusScalar {
                        bus: 3,
                        uid: None,
                        value: 30. * std::f64::consts::PI,
                    }],
                },
            ] {
                let output = solved_output(
                    &instance,
                    &ControlledRequest {
                        opf_start: Some(start.clone()),
                        soft_limits: Some(SoftLimits {
                            penalty: Some(5.0),
                            ..SoftLimits::default()
                        }),
                        ..acopf_request(None)
                    },
                );
                // An independent reduction of the 3-bus equations gives
                // 52.71992 MVA and V1 = 1.10135845 pu throughout this range.
                let cost = output.violation_cost.unwrap();
                let expected = 5.0 * ((52.71992 - limit) / 100.0 + 0.00135845);
                assert!((cost - expected).abs() < 1e-4, "{start:?}: {cost}");
                assert!((output.response.objective.unwrap() - 631.536064).abs() < 1e-4);
                assert!(output
                    .response
                    .va
                    .unwrap()
                    .iter()
                    .all(|row| row.value.abs() < 0.05));
            }
        }
    }

    #[cfg(feature = "acopf")]
    #[test]
    fn soft_angle_periods_keep_transformer_loops_and_asymmetric_bands() {
        // A no-load radial feeder has zero current, so angle differences
        // equal transformer shifts modulo a turn. A 360 degree loop must
        // have one edge outside the principal period.
        for (n, angle, first_min, max, expected) in [
            (3, 120., -30., 30., 390_f64),
            (3, -120., -30., 30., 390.),
            (2, 179., -30., -10., 151.),
            (2, -179., 10., 30., 151.),
            // One wider band on a 12-transformer loop. Putting the
            // unavoidable extra turn on any other edge costs 45° more.
            (12, 30., -75., 30., 255.),
            // A wider band on the opposite side must not attract the turn.
            (18, 20., -10., 85., 310.),
            // Three full turns reach the minimum on three distinct edges.
            (36, 30., -30., 30., 900.),
        ] {
            let mut rows = String::new();
            let mut branches = String::new();
            for bus in 1..=n {
                let kind = if bus == 1 { 3 } else { 1 };
                let va = -f64::from(bus - 1) * angle;
                rows.push_str(&format!(" {bus} {kind} 0 0 0 0 1 1 {va} 230 1 1.1 0.9;\n"));
                if n == 2 && bus == n {
                    break;
                }
                let next = bus % n + 1;
                let min = if bus == 1 { first_min } else { -30. };
                let max = if bus == 1 { max } else { 30. };
                branches.push_str(&format!(
                    " {bus} {next} 0.002 0.02 0 250 0 0 0 {angle} 1 {min} {max};\n"
                ));
            }
            let text = format!(
                "function mpc = shift\nmpc.version = '2';\nmpc.baseMVA = 100;\n\
                 mpc.bus = [\n{rows}];\nmpc.gen = [\n 1 0 0 300 -300 1 100 1 250 0;\n];\n\
                 mpc.branch = [\n{branches}\n];\nmpc.gencost = [\n 2 0 0 3 0.11 5 0;\n];\n"
            );
            let instance =
                AcOpfInstance::from_network(crate::model::parse_matpower(&text).unwrap()).unwrap();
            let output = solved_output(
                &instance,
                &ControlledRequest {
                    opf_start: Some(OpfStart::Case {}),
                    soft_limits: Some(SoftLimits {
                        penalty: Some(5.),
                        thermal: false,
                        voltage: false,
                        angle: true,
                    }),
                    ..acopf_request(None)
                },
            );
            let cost = output.violation_cost.unwrap();
            assert!(
                (cost - 5. * expected.to_radians()).abs() < 1e-4,
                "{angle}: {cost}"
            );
        }
    }

    #[cfg(feature = "acopf")]
    #[test]
    fn soft_limits_change_nothing_where_every_limit_holds() {
        let instance = case3_acopf_instance();
        let hard = solved_output(&instance, &acopf_request(None)).response;
        let request = ControlledRequest {
            soft_limits: Some(SoftLimits::default()),
            ..acopf_request(None)
        };
        let soft = solved_output(&instance, &request);
        assert_eq!(soft.limit_violations.as_deref().map(<[_]>::len), Some(0));
        assert_eq!(soft.violation_cost, Some(0.0));
        let expensive = solved_output(
            &instance,
            &ControlledRequest {
                soft_limits: Some(SoftLimits {
                    penalty: Some(1e10),
                    ..SoftLimits::default()
                }),
                ..request
            },
        );
        assert_eq!(expensive.violation_cost, Some(0.0));
        let (a, b) = (hard.objective.unwrap(), soft.response.objective.unwrap());
        assert!((a - b).abs() <= 1e-5 * a.abs(), "{a} against {b}");
        let bad = ControlledRequest {
            soft_limits: Some(SoftLimits {
                penalty: Some(0.0),
                ..SoftLimits::default()
            }),
            ..acopf_request(None)
        };
        let error = solve_ac_opf_with_settings(&instance, &bad).expect_err("zero penalty");
        assert_eq!(error.code, ErrorCode::OutOfRange);
        let error =
            solve_test_network_json(&case3_json(), r#"{"formulation":"dcopf","soft_limits":{}}"#)
                .expect_err("dcopf refuses soft limits");
        assert!(error.contains("apply only to acopf"), "{error}");
    }

    #[cfg(feature = "acopf")]
    fn tight_line_instance() -> AcOpfInstance {
        let network: BalancedNetwork =
            serde_json::from_str(&case3_line_1_2_rated_json(1)).expect("network");
        AcOpfInstance::from_network(network).expect("instance")
    }

    #[cfg(feature = "acopf")]
    fn acopf_json(extra: Value) -> ControlledRequest {
        let mut request = serde_json::json!({ "formulation": "acopf" });
        for (key, value) in extra.as_object().expect("object") {
            request[key] = value.clone();
        }
        serde_json::from_value(request).expect("request")
    }

    #[cfg(feature = "acopf")]
    #[test]
    fn ac_opf_limit_choices_keep_only_the_limits_they_name() {
        // Line 1-2 has a 1 MVA rating no dispatch can meet.
        let instance = tight_line_instance();
        assert!(solve_ac_opf_with_settings(&instance, &acopf_request(None)).is_err());
        let rated = acopf_json(serde_json::json!({"limits": {"thermal": "rated"}}));
        assert!(
            solve_ac_opf_with_settings(&instance, &rated).is_err(),
            "the tight rating is a stated one"
        );
        for thermal in [
            serde_json::json!({"branches": []}),
            serde_json::json!({"branches": [2, 3]}),
        ] {
            let request = acopf_json(serde_json::json!({"limits": {"thermal": thermal}}));
            let response = solved_output(&instance, &request).response;
            let flow = &response.flows.as_ref().unwrap()[0];
            assert!(
                flow.pf.hypot(flow.qf.unwrap()) > 1.0,
                "{thermal}: line 1-2 is free"
            );
        }
        let unknown = acopf_json(serde_json::json!({"limits": {"thermal": {"branches": [9]}}}));
        let error = solve_ac_opf_with_settings(&instance, &unknown).expect_err("unknown branch");
        assert!(
            error.message.contains("unknown thermal limit branch 9"),
            "{error}"
        );
        let lazy = acopf_json(serde_json::json!({"limits": {"lazy": {}}}));
        let error = solve_ac_opf_with_settings(&instance, &lazy).expect_err("lazy");
        assert_eq!(error.code, ErrorCode::Unsupported);
    }

    #[cfg(feature = "acopf")]
    #[test]
    fn ac_opf_distinguishes_a_matpower_placeholder_from_a_zero_mva_limit() {
        use serde_json::json;
        let source = CASE3.replace("1 2 0.01 0.1 0 250 250 250", "1 2 0.01 0.1 0 0 0 0");
        let mut net = crate::model::parse_matpower(&source).unwrap();
        net.branches_mut().pop(); // Branch 1 is the only path to 90 MW at bus 2.
        let rated = acopf_json(json!({"limits": {"thermal": "rated"}}));
        assert_eq!(net.branches()[0].rate_a, f64::INFINITY);
        let unlimited = AcOpfInstance::from_network(net.clone()).unwrap();
        let free = solved_output(&unlimited, &rated).response;
        let flow = &free.flows.unwrap()[0];
        assert!(flow.pf > 90.0);
        assert_eq!(flow.loading_info.unwrap().rating, None);

        net.branches_mut()[0].rate_a = 0.0;
        net.branches_mut()[0].uid = Some("feeder".into());
        let module = crate::ir::serialize_module(&powerio::PioModule::new(net)).unwrap();
        let round =
            crate::ir::balanced_module(crate::ir::deserialize_module(&module).unwrap()).unwrap();
        assert_eq!(round.value().branches()[0].rate_a, 0.0);
        let instance = AcOpfInstance::from_network(round.into_value()).unwrap();
        for thermal in [
            json!("all"),
            json!("rated"),
            json!({"branches":[1]}),
            json!({"branches":["feeder"]}),
        ] {
            let request = acopf_json(
                json!({"limits": {"thermal": thermal}, "solver": {"recovery":false, "max_iterations":100}}),
            );
            let error = solve_ac_opf_with_settings(&instance, &request).unwrap_err();
            assert_eq!(error.code, ErrorCode::NotConverged);
        }
        let drop = acopf_json(json!({"limits":{"thermal":{"branches":[2]}}}));
        let free = solved_output(&instance, &drop).response;
        let flow = &free.flows.unwrap()[0];
        assert!(flow.pf > 90.0);
        assert_eq!(flow.loading_info.unwrap().rating, Some(0.0));

        let soft = acopf_json(json!({"soft_limits":{"voltage":false, "angle":false}}));
        let result = solved_output(&instance, &soft);
        let violations = result.limit_violations.unwrap();
        assert_eq!(violations.len(), 1);
        let excess = &violations[0];
        assert_eq!(excess.kind, LimitKind::Thermal);
        assert_eq!(excess.uid.as_deref(), Some("feeder"));
        assert_eq!(excess.limit, 0.0);
        assert!(excess.amount > 90.0);
        assert_eq!(excess.amount, excess.value);
        assert!((result.violation_cost.unwrap() - 1000.0 * excess.amount).abs() < 1e-6);
    }

    #[cfg(feature = "acopf")]
    #[test]
    fn a_zero_mva_limit_can_bind_without_a_soft_penalty() {
        let mut net = crate::model::parse_matpower(CASE3).unwrap();
        net.branches_mut()[1].rate_a = 0.0;
        let instance = AcOpfInstance::from_network(net).unwrap();
        for accuracy in ["standard", "tight"] {
            let soft = acopf_json(serde_json::json!({
                "soft_limits":{"voltage":false,"angle":false},
                "solver":{"accuracy":accuracy, "recovery":false}
            }));
            let result = solved_output(&instance, &soft);
            let flow = &result.response.flows.unwrap()[1];
            assert!(flow.pf.hypot(flow.qf.unwrap()) < 1e-6);
            assert!(flow.pt.unwrap().hypot(flow.qt.unwrap()) < 1e-6);
            assert!(result.limit_violations.unwrap().is_empty());
            assert_eq!(result.violation_cost, Some(0.0));
        }
    }

    #[cfg(feature = "acopf")]
    #[test]
    fn parallel_zero_mva_lines_share_their_voltage_drop() {
        let mut net = crate::model::parse_matpower(CASE3).unwrap();
        net.branches_mut()[1].rate_a = 0.0;
        net.branches_mut()[1].tap = 1.015;
        net.branches_mut()[1].shift = 1.0;
        net.buses_mut()[0].vmin = 0.0;
        net.buses_mut()[2].vmin = 0.0;
        let mut parallel = net.branches()[1].clone();
        parallel.uid = Some("parallel".into());
        net.branches_mut().push(parallel);
        let instance = AcOpfInstance::from_network(net).unwrap();
        let flows = solved_output(&instance, &acopf_request(None))
            .response
            .flows
            .unwrap();
        for flow in [&flows[1], &flows[3]] {
            assert!(flow.pf.hypot(flow.qf.unwrap()) < 1e-4);
            assert!(flow.pt.unwrap().hypot(flow.qt.unwrap()) < 1e-4);
        }
    }

    #[cfg(feature = "acopf")]
    #[test]
    fn ac_opf_can_dispatch_around_a_zero_mva_limit() {
        let mut net = crate::model::parse_matpower(CASE3).unwrap();
        net.branches_mut()[1].rate_a = 0.0;
        // One upper bound binds. A tie would make the sensitivity KKT system singular.
        net.buses_mut()[2].vmax = 1.2;
        let instance = AcOpfInstance::from_network(net).unwrap();
        let output = solved_output(&instance, &acopf_request(None)).response;
        let flow = &output.flows.unwrap()[1];
        assert!(flow.pf.hypot(flow.qf.unwrap()) < 1e-4);
        assert!(flow.pt.unwrap().hypot(flow.qt.unwrap()) < 1e-4);
        #[cfg(feature = "sensitivity")]
        {
            let request = acopf_json(serde_json::json!({"sensitivities":[
                {"operand":{"Dispatch":"Active"},"parameter":"LineLimit","indices":[1]}
            ]}));
            let error = solve_ac_opf_with_settings(&instance, &request).unwrap_err();
            assert!(error.message.contains("zero rating"), "{error}");
        }
    }

    #[cfg(feature = "acopf")]
    #[test]
    fn dc_warm_start_uses_the_request_limit_selection() {
        let instance = tight_line_instance();
        // The first rating makes even the DC start infeasible.
        let start = serde_json::json!({"from": "dc_opf"});
        let default_limits = acopf_json(serde_json::json!({"opf_start": start}));
        let error = solve_ac_opf_with_settings(&instance, &default_limits).unwrap_err();
        assert!(error.message.contains("DC OPF start"), "{error}");
        for branches in [vec![], vec![2, 3]] {
            let request = acopf_json(serde_json::json!({
                "limits": {"thermal": {"branches": branches}},
                "opf_start": start,
            }));
            let result = solved_output(&instance, &request);
            let flow = &result.response.flows.as_ref().unwrap()[0];
            assert!(flow.pf.hypot(flow.qf.unwrap()) > 1.);
        }
    }

    #[cfg(feature = "acopf")]
    #[test]
    fn ac_opf_without_angle_limits_compiles_another_program() {
        let instance = case3_acopf_instance();
        let fingerprint = |response: &SolveResponse| match &response.iterations {
            Some(Iterations::Nlp {
                model_fingerprint, ..
            }) => model_fingerprint.clone(),
            other => panic!("{other:?}"),
        };
        let with = solved_output(&instance, &acopf_request(None)).response;
        let request = acopf_json(serde_json::json!({"limits": {"angle_difference": false}}));
        let without = solved_output(&instance, &request).response;
        assert_ne!(fingerprint(&with), fingerprint(&without));
        // Case3's limits span the whole circle, so the optimum is the same.
        let (a, b) = (with.objective.unwrap(), without.objective.unwrap());
        assert!((a - b).abs() <= 1e-6 * a.abs(), "{a} against {b}");
    }

    #[cfg(feature = "acopf")]
    #[test]
    fn ac_opf_objectives_minimize_what_they_name() {
        let instance = case3_acopf_instance();
        let losses_of = |response: &SolveResponse| {
            response
                .dispatch
                .as_ref()
                .unwrap()
                .iter()
                .map(|d| d.pg)
                .sum::<f64>()
                - 90.0
        };
        let cost = solved_output(&instance, &acopf_request(None));
        assert_eq!(cost.objective_kind, Some(ObjectiveKind::Cost));
        assert!(cost.response.lmp.is_some());

        let losses = solved_output(
            &instance,
            &acopf_json(serde_json::json!({"objective": "losses"})),
        );
        assert_eq!(losses.objective_kind, Some(ObjectiveKind::Losses));
        assert!(losses.response.lmp.is_none(), "losses carry no prices");
        let reported = losses.response.objective.unwrap();
        assert!(
            (reported - losses_of(&losses.response)).abs() < 1e-6,
            "{reported}"
        );
        assert!(reported > 0.0);
        assert!(
            reported < losses_of(&cost.response) - 1e-6,
            "the loss optimum loses less than the cost optimum"
        );

        let feasible = solved_output(
            &instance,
            &acopf_json(serde_json::json!({"objective": "feasibility"})),
        );
        assert_eq!(feasible.objective_kind, Some(ObjectiveKind::Feasibility));
        assert_eq!(feasible.response.objective, Some(0.0));
        assert!(feasible.response.lmp.is_none());
    }

    #[cfg(feature = "acopf")]
    #[test]
    fn tight_accuracy_balances_every_bus_to_its_mismatch() {
        let instance = case3_acopf_instance();
        let request = acopf_json(serde_json::json!({"solver": {"accuracy": "tight"}}));
        let response = solved_output(&instance, &request).response;
        let Some(Iterations::Nlp {
            residuals: Some(residuals),
            ..
        }) = &response.iterations
        else {
            panic!("{:?}", response.iterations);
        };
        // 1e-8 per unit at case3's 100 MVA base.
        assert!(residuals.active_balance_mw <= 1e-6, "{residuals:?}");
        assert!(residuals.reactive_balance_mvar <= 1e-6, "{residuals:?}");
        let standard = solved_output(&instance, &acopf_request(None)).response;
        let (a, b) = (standard.objective.unwrap(), response.objective.unwrap());
        assert!((a - b).abs() <= 1e-6 * a.abs(), "{a} against {b}");
    }

    #[cfg(feature = "acopf")]
    #[test]
    fn recovery_off_leaves_a_failed_base_solve_as_the_answer() {
        let instance = tight_line_instance();
        let with = solve_ac_opf_with_settings(&instance, &acopf_request(None))
            .expect_err("infeasible rating");
        assert!(!with.message.contains("recovery attempts []"), "{with}");
        let request = acopf_json(serde_json::json!({"solver": {"recovery": false}}));
        let without =
            solve_ac_opf_with_settings(&instance, &request).expect_err("infeasible rating");
        assert!(
            without.message.contains("recovery attempts []"),
            "{without}"
        );
    }

    #[cfg(feature = "acopf")]
    #[test]
    fn recovery_off_disables_internal_scaling_retries() {
        // A small objective triggers a scaled re-solve inside POUNCE,
        // before Tellegen has a chance to inspect the base verdict.
        let case = include_str!("../tests/data/dc_variants/case3_variants.m")
            .replace("0.02 5 3;", "2e-7 5e-5 0;")
            .replace("0.04 10 7;", "4e-7 1e-4 0;");
        let network = crate::model::parse_matpower(&case).unwrap();
        let instance = AcOpfInstance::from_network(network).unwrap();
        let log = |recovery: bool| {
            let request = acopf_json(serde_json::json!({"solver": {
                "recovery": recovery, "print_level": 5
            }}));
            solved_output(&instance, &request).solver_log.unwrap()
        };
        assert!(log(true).contains("recovery attempt 1"));
        assert!(!log(false).contains("recovery attempt"));
    }

    #[cfg(feature = "acopf")]
    #[test]
    fn serial_factorisation_solves_and_other_thread_counts_are_refused() {
        let instance = case3_acopf_instance();
        let base = solved_output(&instance, &acopf_request(None)).response;
        let serial = acopf_json(serde_json::json!({"solver": {"threads": 1}}));
        let response = solved_output(&instance, &serial).response;
        let (a, b) = (base.objective.unwrap(), response.objective.unwrap());
        assert!((a - b).abs() <= 1e-9 * a.abs(), "{a} against {b}");
        let four = acopf_json(serde_json::json!({"solver": {"threads": 4}}));
        let error = solve_ac_opf_with_settings(&instance, &four).expect_err("four threads");
        assert_eq!(error.code, ErrorCode::OutOfRange);
    }

    #[cfg(feature = "acopf")]
    #[test]
    fn the_solver_log_records_what_its_level_asks_for() {
        let instance = case3_acopf_instance();
        let log_at = |level: u8| {
            let request = acopf_json(serde_json::json!({"solver": {"print_level": level}}));
            solved_output(&instance, &request).solver_log
        };
        assert_eq!(log_at(0), None);
        assert_eq!(
            solved_output(&instance, &acopf_request(None)).solver_log,
            None
        );
        let summary = log_at(1).expect("a level 1 log");
        assert!(summary.starts_with("base solve:"), "{summary}");
        assert!(summary.contains("Solve_Succeeded after"), "{summary}");
        assert!(!summary.contains("inf_pr"), "{summary}");
        let full = log_at(5).expect("a level 5 log");
        assert!(full.contains("iter    objective    inf_pr"), "{full}");
        let rows = full
            .lines()
            .filter(|line| line.trim_start().starts_with(|c: char| c.is_ascii_digit()))
            .count();
        assert!(rows > 3, "{full}");
        let error = solve_ac_opf_with_settings(
            &instance,
            &acopf_json(serde_json::json!({"solver": {"print_level": 13}})),
        )
        .expect_err("level 13");
        assert_eq!(error.code, ErrorCode::OutOfRange);
    }

    #[cfg(feature = "acopf")]
    #[test]
    fn a_stopped_solve_keeps_its_log() {
        let request = acopf_json(serde_json::json!({
            "solver": {"print_level": 5, "max_iterations": 2}
        }));
        let outcome = solve_ac_opf_instance_controlled(
            &case3_acopf_instance(),
            &request,
            SolveControl::new(),
        )
        .expect("a limit is an outcome");
        let SolveOutcome::Stopped(stopped) = outcome else {
            panic!("expected a stopped solve: {outcome:?}");
        };
        let log = stopped
            .response
            .expect("stopped point")
            .solver_log
            .expect("log");
        assert!(log.contains("stopped at its iteration limit"), "{log}");
    }

    #[cfg(feature = "acopf")]
    #[test]
    fn a_loose_solver_stop_cannot_certify_a_generation_shortfall() {
        let source = CASE3
            .replace(
                "1 0  0 300 -300 1 100 1 250 10",
                "1 1 0 300 -300 1 100 1 2 0",
            )
            .replace(
                "3 60 0 300 -300 1 100 1 270 10",
                "3 1 0 300 -300 1 100 1 2 0",
            );
        assert_eq!(source.matches("300 -300 1 100 1 2 0").count(), 2);
        let instance =
            AcOpfInstance::from_network(crate::model::parse_matpower(&source).unwrap()).unwrap();
        for accuracy in ["standard", "tight"] {
            let request = acopf_json(serde_json::json!({"solver": {
                "accuracy": accuracy,
                "tolerance": 1e6,
                "constraint_tolerance": 1e6,
                "acceptable_tolerance": 1e6,
                "pounce_options": {
                    "acceptable_iter": 1, "acceptable_dual_inf_tol": 1e12,
                    "acceptable_constr_viol_tol": 1e12, "acceptable_compl_inf_tol": 1e12,
                    "dual_inf_tol": 1e12, "compl_inf_tol": 1e12
                }
            }}));
            let error = solve_ac_opf_with_settings(&instance, &request)
                .expect_err("four MW of generation cannot serve 90 MW");
            assert_eq!(error.code, ErrorCode::NotConverged);
            assert!(
                error.message.contains("independent AC validation failed"),
                "{error}"
            );
        }
    }

    #[cfg(feature = "acopf")]
    #[test]
    fn a_balanced_but_nonstationary_start_has_no_prices() {
        let mut net = crate::model::parse_matpower(CASE3).unwrap();
        *net.loads_mut() = vec![
            powerio::Load::new(powerio::BusId(1), 60., 0.),
            powerio::Load::new(powerio::BusId(3), 30., 0.),
        ];
        // The marginal costs at the starting point are 18.2 and 6.3.
        net.generators_mut()[0].pg = 60.;
        net.generators_mut()[1].pg = 30.;
        let instance = AcOpfInstance::from_network(net).unwrap();
        let default = solved_output(&instance, &acopf_request(None));
        assert!(default.response.lmp.is_some());
        for accuracy in ["standard", "tight"] {
            let request = acopf_json(serde_json::json!({"solver": {
                "accuracy": accuracy, "tolerance": 1e6,
                "pounce_options": {
                    "acceptable_iter": 1, "acceptable_dual_inf_tol": 1e12,
                    "acceptable_constr_viol_tol": 1e12, "acceptable_compl_inf_tol": 1e12,
                    "dual_inf_tol": 1e12, "compl_inf_tol": 1e12
                }
            }}));
            let point = solved_output(&instance, &request).response;
            assert!(point.objective.unwrap() > default.response.objective.unwrap() + 1.);
            assert!(point.lmp.is_none() && point.lmp_q.is_none());
            assert!(point
                .diagnostics
                .iter()
                .any(|d| d.code == "acopf_prices_unavailable"));
        }
    }

    #[cfg(feature = "acopf")]
    #[test]
    fn raw_pounce_options_are_checked_and_echoed() {
        let instance = case3_acopf_instance();
        let request = acopf_json(serde_json::json!({
            "solver": {"pounce_options": {"bound_push": 0.001, "max_soc": 2}}
        }));
        let response = solved_output(&instance, &request);
        let echoed = response.pounce_options.expect("echoed options");
        assert_eq!(echoed["bound_push"], "1e-3");
        assert_eq!(echoed["max_soc"], "2");
        assert!(solved_output(&instance, &acopf_request(None))
            .pounce_options
            .is_none());
        for (options, why) in [
            (
                serde_json::json!({"hessian_approximation": "limited-memory"}),
                "hidden option",
            ),
            (
                serde_json::json!({"linear_solver": "ma57"}),
                "hidden option",
            ),
            (serde_json::json!({"print_level": 5}), "not on the list"),
            (serde_json::json!({"bound_push": "inf"}), "infinite word"),
            (serde_json::json!({"bound_push": "1e9999"}), "overflow"),
            (serde_json::json!({"dual_inf_tol": "NaN"}), "not a number"),
            (
                serde_json::json!({"bound_push": -1.0}),
                "out of POUNCE's range",
            ),
            (
                serde_json::json!({"honor_original_bounds": "yes\nmax_iter 1"}),
                "two words",
            ),
        ] {
            let request = acopf_json(serde_json::json!({"solver": {"pounce_options": options}}));
            let error = solve_ac_opf_with_settings(&instance, &request).expect_err(why);
            assert_eq!(error.code, ErrorCode::OutOfRange, "{why}: {error}");
        }
    }

    #[cfg(all(feature = "acopf", feature = "sensitivity"))]
    #[test]
    fn ac_opf_only_settings_are_refused_elsewhere() {
        for (request, refused) in [
            (
                r#"{"formulation":"dcopf","objective":"losses"}"#,
                "apply only to acopf",
            ),
            (
                r#"{"formulation":"dcopf","solver":{"threads":1}}"#,
                "apply only to acopf",
            ),
            (
                r#"{"formulation":"dcopf","solver":{"print_level":5}}"#,
                "apply only to acopf",
            ),
            (
                r#"{"formulation":"dcopf","solver":{"pounce_options":{"bound_push":0.1}}}"#,
                "apply only to acopf",
            ),
            (
                r#"{"formulation":"dcpf","solver":{"accuracy":"tight"}}"#,
                "apply only to acopf",
            ),
            (
                r#"{"formulation":"acpf","solver":{"recovery":false}}"#,
                "apply only to acopf",
            ),
            (
                r#"{"formulation":"acpf","objective":"cost"}"#,
                "apply only to acopf",
            ),
            (
                r#"{"formulation":"acpf","limits":{"thermal":"rated"}}"#,
                "dcopf and acopf",
            ),
        ] {
            let error = solve_test_network_json(&case3_json(), request).expect_err(request);
            assert!(error.contains(refused), "{request}: {error}");
        }
    }

    #[cfg(all(feature = "acopf", feature = "sensitivity"))]
    #[test]
    fn ac_opf_sensitivity_request_is_served_in_engineering_units() {
        let request = r#"{
            "formulation":"acopf",
            "sensitivities":[
                {"operand":{"Price":"Active"},"parameter":{"Demand":"Active"}},
                {"operand":{"Dispatch":"Active"},"parameter":{"Demand":"Active"},"indices":[1]}
            ]
        }"#;
        let out = solve_test_network_json(&case3_json(), request).expect("AC OPF sensitivities");
        let value: Value = serde_json::from_str(&out).expect("response JSON");
        let cells = value["sensitivities"].as_array().expect("sensitivities");
        assert_eq!(cells.len(), 2);
        assert_eq!(cells[0]["units"], "(objective_unit/MW)/MW");
        assert_eq!(cells[0]["values"].as_array().map(Vec::len), Some(3));
        assert_eq!(
            cells[0]["rows"][1]["element"],
            serde_json::json!({"Bus": 2})
        );
        // More demand raises the price at its own bus.
        assert!(cells[0]["values"][1][1].as_f64().unwrap() > 0.0);
        // One more MW at bus 2 is met by the two generators together, plus
        // the extra losses.
        assert_eq!(cells[1]["units"], "(MW)/MW");
        assert_eq!(
            cells[1]["cols"][0]["element"],
            serde_json::json!({"Bus": 2})
        );
        let served: f64 = cells[1]["values"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row[0].as_f64().unwrap())
            .sum();
        assert!(served > 1.0 && served < 1.05, "{served}");

        // The capability table offers the cells the solve accepts.
        let capabilities: Value = serde_json::from_str(&capabilities_json()).expect("capabilities");
        let capability = capabilities
            .as_array()
            .unwrap()
            .iter()
            .find(|capability| capability["formulation"] == "acopf")
            .expect("AC OPF capability");
        assert_eq!(capability["operands"].as_array().map(Vec::len), Some(10));
        assert_eq!(capability["parameters"].as_array().map(Vec::len), Some(7));
    }

    /// Guard against the static capability matrix drifting from the engine: build each
    /// available system on case3 and assert every operand/parameter the matrix lists is
    /// one the engine actually supports (`operand_len`/`parameter_len` are `Some`). Covers
    /// DC OPF and AC PF always, and SOCWR behind the `conic` feature, so a UI menu driven
    /// by `capabilities_json` can never offer a cell that errors at solve time.
    /// (DESIGN §8 open item: the guard used to probe only `dcopf`.)
    #[cfg(feature = "sensitivity")]
    #[test]
    fn capabilities_match_engine() {
        use super::super::formulation::AcPolar;
        use super::super::model::{AcNetwork, DcNetwork};
        use super::super::problem::{ac_pf, dc_opf};
        use super::super::sens::{AcNewton, DcKkt, Differentiable};

        let net = crate::model::parse_matpower(CASE3).unwrap();
        let caps = formulation_caps();

        // Every operand/parameter the matrix lists for `f` must be engine-supported.
        let check = |f: Problem, sys: &dyn Differentiable| {
            let c = caps.iter().find(|c| c.formulation == f).unwrap();
            assert!(
                c.available,
                "{f:?} probed but the matrix lists it unavailable"
            );
            for o in &c.operands {
                assert!(
                    sys.operand_len(*o).is_some(),
                    "{f:?}: listed operand {o:?} unsupported by the engine"
                );
            }
            for p in &c.parameters {
                assert!(
                    sys.parameter_len(*p).is_some(),
                    "{f:?}: listed parameter {p:?} unsupported by the engine"
                );
            }
        };

        // DC OPF (always available under `sensitivity`).
        let dc = DcNetwork::from_network(&net).unwrap();
        let dc_sol = dc_opf(&dc).unwrap();
        check(Problem::DcOpf, &DcKkt::new(&dc, &dc_sol).unwrap());

        // AC power flow (Newton system).
        let ac = AcNetwork::from_network(&net).unwrap();
        let ac_sol = ac_pf(&AcPolar::new(), &ac).unwrap();
        check(Problem::AcPf, &AcNewton::new(&ac, &ac_sol));

        // SOCWR conic relaxation.
        #[cfg(feature = "conic")]
        {
            let soc = super::super::problem::socwr_opf(&ac).unwrap();
            let sys = super::super::sens::ConicKkt::new(&ac, &soc).unwrap();
            check(Problem::Socwr, &sys);
        }

        // Full nonlinear AC OPF (fixed-active-set KKT).
        #[cfg(feature = "acopf")]
        {
            let instance = AcOpfInstance::from_network(net.clone()).unwrap();
            let solved = crate::model::solve_ac_opf_cancellable(&instance, None).unwrap();
            let ids = super::super::sens::AcOpfElementIds {
                bus: vec![1, 2, 3],
                branch: vec![1, 2, 3],
                generator: vec![1, 2],
            };
            let sys = super::super::sens::AcOpfKkt::new(&solved, ids).unwrap();
            check(Problem::Acopf, &sys);
        }
    }
    #[cfg(feature = "acopf")]
    #[test]
    fn ac_opf_invalid_bounds_return_an_error_from_public_api() {
        let mut network = crate::model::parse_matpower(CASE3).unwrap();
        network.buses_mut()[0].vmin = 1.1;
        network.buses_mut()[0].vmax = 0.9;
        let instance = AcOpfInstance::from_network(network).unwrap();
        let error = solve_ac_opf_instance(
            &instance,
            &SolveRequest {
                formulation: Problem::Acopf,
                ..SolveRequest::default()
            },
        )
        .unwrap_err();
        assert!(
            error.contains("vm[1]") && error.contains("invalid bounds"),
            "{error}"
        );
    }

    /// CASE3 with linear costs ($10/MWh at bus 1, $20/MWh at bus 3), zero
    /// minimum output, and line 1-2 rated 50 MW. Unconstrained, line 1-2 would
    /// carry 30 + g1/3 = 60 MW, so its limit binds and holds g1 to 60 MW.
    fn congested_case3_json() -> String {
        case3_line_1_2_rated_json(50)
    }

    /// The linear-cost CASE3 of [`congested_case3_json`] with line 1-2 rated
    /// `rating` MW.
    fn case3_line_1_2_rated_json(rating: impl std::fmt::Display) -> String {
        let text = CASE3
            .replace(" 1 100 1 250 10 ", " 1 100 1 250 0 ")
            .replace(" 1 100 1 270 10 ", " 1 100 1 270 0 ")
            .replace(" 2 0 0 3 0.11  5   0;", " 2 0 0 2 10 0;")
            .replace(" 2 0 0 3 0.085 1.2 0;", " 2 0 0 2 20 0;")
            .replace(
                " 1 2 0.01 0.1 0 250 250 250 0 0 1 -360 360;",
                &format!(" 1 2 0.01 0.1 0 {rating} {rating} {rating} 0 0 1 -360 360;"),
            );
        serde_json::to_string(&crate::model::parse_matpower(&text).expect("parse"))
            .expect("network JSON")
    }

    fn solve_limits(network: &str, limits: Value) -> Result<SolveResponse, String> {
        let request = serde_json::json!({ "formulation": "dcopf", "limits": limits });
        let out = solve_test_network_json(network, &request.to_string())?;
        Ok(serde_json::from_str(&out).expect("response"))
    }

    #[test]
    fn thermal_constraint_relief_matches_dispatch_and_final_enforcement() {
        let network = congested_case3_json();
        let full = solve_limits(&network, serde_json::json!({})).unwrap();
        let row = full.branch_constraints.as_ref().unwrap()[0];
        assert_eq!(row.branch, 1);
        assert!(row.enforced && row.binding);
        close(row.relief_per_mw.unwrap(), 30.0, "thermal relief");

        let relaxed = solve_limits(
            &network,
            serde_json::json!({ "thermal": { "branches": [] } }),
        )
        .unwrap();
        let row = relaxed.branch_constraints.unwrap()[0];
        assert!(!row.enforced && !row.binding);
        assert!(row.relief_per_mw.is_none());
        assert!(relaxed.flows.unwrap()[0].loading > 1.0);

        let near = solve_limits(&case3_line_1_2_rated_json(60.01), serde_json::json!({})).unwrap();
        let row = near.branch_constraints.unwrap()[0];
        assert!(near.flows.unwrap()[0].loading > 0.999);
        assert!(row.enforced && !row.binding);
        close(row.relief_per_mw.unwrap(), 0.0, "slack relief");

        let lazy = solve_limits(&network, serde_json::json!({ "lazy": {} })).unwrap();
        let row = lazy.branch_constraints.as_ref().unwrap()[0];
        assert!(row.enforced && row.binding);
        close(row.relief_per_mw.unwrap(), 30.0, "lazy thermal relief");
    }

    fn assert_same_solution(a: &SolveResponse, b: &SolveResponse) {
        let (oa, ob) = (a.objective.unwrap(), b.objective.unwrap());
        assert!(
            (oa - ob).abs() < 1e-5 * (1.0 + oa.abs()),
            "objective {oa} vs {ob}"
        );
        for (pa, pb) in a.lmp.as_ref().unwrap().iter().zip(b.lmp.as_ref().unwrap()) {
            assert!((pa.value - pb.value).abs() < 1e-4, "lmp {pa:?} vs {pb:?}");
        }
        for (fa, fb) in a
            .flows
            .as_ref()
            .unwrap()
            .iter()
            .zip(b.flows.as_ref().unwrap())
        {
            assert!((fa.pf - fb.pf).abs() < 1e-4, "flow {fa:?} vs {fb:?}");
        }
    }

    #[test]
    fn dropping_angle_rows_shrinks_the_program_without_moving_the_optimum() {
        let network = case3_json();
        let full = solve_limits(&network, serde_json::json!({})).expect("full");
        let lean =
            solve_limits(&network, serde_json::json!({ "angle_difference": false })).expect("lean");
        assert_same_solution(&full, &lean);
        let (full, lean) = (
            &full.limit_rounds.as_ref().unwrap()[0],
            &lean.limit_rounds.as_ref().unwrap()[0],
        );
        // Three branches, two angle rows each.
        assert_eq!(full.rows - lean.rows, 6);
        assert_eq!(full.variables, lean.variables);
        assert_eq!((full.enforced, full.violated, full.added), (3, 0, 0));
    }

    #[test]
    fn a_request_without_limit_options_reports_no_rounds() {
        let out = solve_test_network_json(&case3_json(), r#"{"formulation":"dcopf"}"#).unwrap();
        let value: Value = serde_json::from_str(&out).unwrap();
        assert!(value.get("limit_rounds").is_none());
    }

    #[test]
    fn thermal_policies_select_the_enforced_limits() {
        // Branch 2 (1-3) unrated: PowerIO synthesizes its limit from the angle
        // window, and the rated policy drops it.
        let text = CASE3.replace(
            " 1 3 0.01 0.1 0 250 250 250 0 0 1 -360 360;",
            " 1 3 0.01 0.1 0 0 0 0 0 0 1 -360 360;",
        );
        let network = serde_json::to_string(&crate::model::parse_matpower(&text).unwrap()).unwrap();
        let enforced = |thermal: Value| {
            let response =
                solve_limits(&network, serde_json::json!({ "thermal": thermal })).expect("solve");
            response.limit_rounds.unwrap()[0].enforced
        };
        assert_eq!(enforced(serde_json::json!("all")), 3);
        assert_eq!(enforced(serde_json::json!("rated")), 2);
        assert_eq!(enforced(serde_json::json!({ "branches": [1, 3] })), 2);
        assert_eq!(enforced(serde_json::json!({ "branches": [] })), 0);
        let error = solve_limits(
            &network,
            serde_json::json!({ "thermal": { "branches": [9] } }),
        )
        .expect_err("an unknown branch");
        assert_eq!(error, "unknown thermal limit branch 9");
    }

    #[test]
    fn lazy_limits_reach_the_full_optimum_and_report_their_rounds() {
        let network = congested_case3_json();
        let full = solve_limits(&network, serde_json::json!({})).expect("full");
        let lazy = solve_limits(&network, serde_json::json!({ "lazy": {} })).expect("lazy");
        assert_same_solution(&full, &lazy);
        let lmp: Vec<f64> = lazy.lmp.as_ref().unwrap().iter().map(|p| p.value).collect();
        for (price, expected) in lmp.iter().zip([10.0, 30.0, 20.0]) {
            assert!((price - expected).abs() < 1e-4, "{lmp:?}");
        }
        let rounds = lazy.limit_rounds.unwrap();
        assert_eq!(rounds.len(), 2, "{rounds:?}");
        // The first round enforces nothing and finds line 1-2 at 60 MW against its
        // 50 MW limit; the second enforces it and violates nothing.
        assert_eq!((rounds[0].enforced, rounds[0].violated), (0, 1));
        assert!((rounds[0].max_loading - 1.2).abs() < 1e-6, "{rounds:?}");
        assert_eq!(rounds[0].added, 1);
        assert_eq!(
            (rounds[1].enforced, rounds[1].violated, rounds[1].added),
            (1, 0, 0)
        );
        assert_eq!(rounds[0].rows + 2, rounds[1].rows);
        assert!(rounds.iter().all(|round| round.ipm_iterations > 0));
    }

    #[test]
    fn lazy_limits_refuse_a_solution_still_violated_after_the_last_round() {
        let error = solve_limits(
            &congested_case3_json(),
            serde_json::json!({ "lazy": { "max_rounds": 1 } }),
        )
        .expect_err("one round cannot enforce the binding limit");
        assert_eq!(
            error,
            "lazy thermal limits still violate 1 limit(s) after 1 round(s)"
        );
    }

    #[test]
    fn malformed_limit_options_are_refused() {
        let network = case3_json();
        for (limits, expected) in [
            (
                serde_json::json!({ "lazy": { "max_rounds": 0 } }),
                "lazy limits need at least one round",
            ),
            (
                serde_json::json!({ "lazy": { "near_binding": 1.5 } }),
                "lazy near_binding must be in (0, 1]",
            ),
        ] {
            assert_eq!(solve_limits(&network, limits).unwrap_err(), expected);
        }
        let error = solve_limits(&network, serde_json::json!({ "thermal": "some" }))
            .expect_err("an unknown policy");
        assert!(error.contains("unknown variant `some`"), "{error}");
        let error = solve_limits(&network, serde_json::json!({ "angles": false }))
            .expect_err("an unknown field");
        assert!(error.contains("unknown field `angles`"), "{error}");
    }

    #[cfg(feature = "sensitivity")]
    #[test]
    fn limit_options_are_refused_outside_the_opfs() {
        let mut formulations = vec!["dcpf", "acpf"];
        if cfg!(feature = "conic") {
            formulations.push("socwr");
        }
        for formulation in formulations {
            let request = format!(r#"{{"formulation":"{formulation}","limits":{{}}}}"#);
            let error = solve_test_network_json(&case3_json(), &request).unwrap_err();
            assert_eq!(
                error,
                format!("limit options apply only to dcopf and acopf, not {formulation}")
            );
        }
    }

    #[cfg(feature = "sensitivity")]
    #[test]
    fn lazy_limits_keep_the_sensitivities_of_the_full_program() {
        let network = congested_case3_json();
        let cells = r#"[{"operand":{"Price":"Active"},"parameter":"LineLimit","indices":[0]}]"#;
        let solve = |limits: &str| -> SolveResponse {
            let request =
                format!(r#"{{"formulation":"dcopf","limits":{limits},"sensitivities":{cells}}}"#);
            serde_json::from_str(&solve_test_network_json(&network, &request).unwrap()).unwrap()
        };
        let full = solve("{}");
        let lazy = solve(r#"{"lazy":{}}"#);
        for (a, b) in full.sensitivities[0]
            .values
            .iter()
            .zip(&lazy.sensitivities[0].values)
        {
            assert!((a[0] - b[0]).abs() < 1e-4, "{a:?} vs {b:?}");
        }
    }

    #[test]
    fn lazy_limits_enforce_a_limit_the_relaxation_meets() {
        // Unconstrained, line 1-2 carries exactly the 60 MW it is rated: the
        // first round violates nothing but meets that limit, so it joins the
        // second round instead of being left out at its bound.
        let network = case3_line_1_2_rated_json(60);
        let full = solve_limits(&network, serde_json::json!({})).expect("full");
        let lazy = solve_limits(&network, serde_json::json!({ "lazy": {} })).expect("lazy");
        // A limit met with nothing pressing on it leaves the prices at bus 2
        // degenerate, so compare the primal solution only.
        let (a, b) = (full.objective.unwrap(), lazy.objective.unwrap());
        assert!(
            (a - b).abs() < 1e-5 * (1.0 + a.abs()),
            "objective {a} vs {b}"
        );
        for (fa, fb) in full.flows.unwrap().iter().zip(lazy.flows.as_ref().unwrap()) {
            assert!((fa.pf - fb.pf).abs() < 1e-4, "flow {fa:?} vs {fb:?}");
        }
        let rounds = lazy.limit_rounds.unwrap();
        assert_eq!(rounds.len(), 2, "{rounds:?}");
        assert_eq!(
            (rounds[0].enforced, rounds[0].violated, rounds[0].added),
            (0, 0, 1)
        );
        assert_eq!(
            (rounds[1].enforced, rounds[1].violated, rounds[1].added),
            (1, 0, 0)
        );
        let error = solve_limits(&network, serde_json::json!({ "lazy": { "max_rounds": 1 } }))
            .expect_err("one round leaves the met limit out");
        assert_eq!(
            error,
            "lazy thermal limits still leave 1 limit(s) at their limit unenforced after 1 round(s)"
        );
    }

    /// CASE3_TWIN with line 2-3 rated 45 MW. Unconstrained, it would carry
    /// 60 - g1/3, about 50 MW, so its limit binds in island 1-3.
    fn congested_twin_json() -> String {
        let text = crate::model::CASE3_TWIN.replacen(
            " 2 3 0.01 0.1 0 250 250 250 0 0 1 -360 360;",
            " 2 3 0.01 0.1 0 45 45 45 0 0 1 -360 360;",
            1,
        );
        serde_json::to_string(&crate::model::parse_matpower(&text).expect("parse"))
            .expect("network JSON")
    }

    #[cfg(feature = "sensitivity")]
    #[test]
    fn lazy_and_reduced_limits_keep_the_full_sensitivities_with_constraints_and_islands() {
        let network = congested_twin_json();
        // Island 4-6's bus 6 unit is held to 40 MW, below its unconstrained 43.6,
        // and a row over the bus 1 and bus 4 units, one in each island, sits
        // between its limits.
        let constraints = serde_json::json!([
            {
                "id": "bus 6 unit",
                "terms": [{ "kind": "generator", "element": 4, "coefficient": 1.0 }],
                "upper": 40.0
            },
            {
                "id": "both islands",
                "terms": [
                    { "kind": "generator", "element": 1, "coefficient": 1.0 },
                    { "kind": "generator", "element": 3, "coefficient": 1.0 }
                ],
                "lower": 0.0,
                "upper": 200.0
            }
        ]);
        let cells = serde_json::json!([
            { "operand": { "Price": "Active" }, "parameter": { "Demand": "Active" } },
            { "operand": { "Dispatch": "Active" }, "parameter": "LineLimit" },
            { "operand": { "Price": "Active" }, "parameter": "ConstraintLimit" },
            {
                "operand": { "Flow": { "power": "Active", "end": "From" } },
                "parameter": { "Demand": "Active" }
            }
        ]);
        let solve = |limits: Option<Value>| -> SolveResponse {
            let mut request = serde_json::json!({
                "formulation": "dcopf",
                "constraints": constraints,
                "sensitivities": cells
            });
            if let Some(limits) = limits {
                request["limits"] = limits;
            }
            let out = solve_test_network_json(&network, &request.to_string()).expect("solve");
            serde_json::from_str(&out).expect("response")
        };
        let full = solve(None);
        // The rows the fixture means to bind: line 2-3 and the bus 6 unit.
        let flows = full.flows.as_ref().unwrap();
        assert!((flows[2].pf.abs() - 45.0).abs() < 1e-5, "{flows:?}");
        let rows = full.constraints.as_ref().unwrap();
        assert!(rows[0].binding && !rows[1].binding, "{rows:?}");

        for limits in [
            serde_json::json!({ "lazy": {} }),
            serde_json::json!({ "lazy": {}, "thermal": "rated" }),
            serde_json::json!({ "thermal": { "branches": [3] } }),
        ] {
            let reduced = solve(Some(limits.clone()));
            assert_same_solution(&full, &reduced);
            for (cell, (a, b)) in full
                .sensitivities
                .iter()
                .zip(&reduced.sensitivities)
                .enumerate()
            {
                for (ra, rb) in a.values.iter().zip(&b.values) {
                    for (x, y) in ra.iter().zip(rb) {
                        assert!(
                            (x - y).abs() < 1e-5 * x.abs().max(1.0),
                            "{limits}: cell {cell}: {x} vs {y}"
                        );
                    }
                }
            }
        }
        let lazy = solve(Some(serde_json::json!({ "lazy": {} })));
        let rounds = lazy.limit_rounds.unwrap();
        assert!(rounds.len() >= 2 && rounds[0].violated >= 1, "{rounds:?}");
        assert_eq!(rounds.last().unwrap().violated, 0);
    }

    #[test]
    fn edit_validation_resolves_uid_and_id_keys_through_its_lookups() {
        let net: BalancedNetwork = serde_json::from_str(&case3_with_uids_json()).unwrap();
        let edits: Edits = serde_json::from_value(serde_json::json!({
            "deltas": { "2": 5.0, "buses:2": 1.0 },
            "rates": { "branches:1": 5.0, "3": -5.0 }
        }))
        .unwrap();
        validate_canonical_edits(&net, &edits).expect("known keys");
        let unknown: Edits =
            serde_json::from_value(serde_json::json!({ "rates": { "branches:9": 1.0 } })).unwrap();
        let error = validate_canonical_edits(&net, &unknown).unwrap_err();
        assert_eq!(error.message, "unknown rating delta branch \"branches:9\"");
        assert_eq!(error.code, ErrorCode::UnknownElement);
    }

    /// CASE3 with linear costs ($10/MWh at bus 1, $20/MWh at bus 3) and zero
    /// minimum output, so every dispatch and dual below is exact by hand. The
    /// three lines are identical, so a MW injected at one bus and withdrawn at
    /// another splits 2/3 on the direct line and 1/3 around the other two.
    fn linear_cost_case3_json() -> String {
        let text = CASE3
            .replace(" 1 100 1 250 10 ", " 1 100 1 250 0 ")
            .replace(" 1 100 1 270 10 ", " 1 100 1 270 0 ")
            .replace(" 2 0 0 3 0.11  5   0;", " 2 0 0 2 10 0;")
            .replace(" 2 0 0 3 0.085 1.2 0;", " 2 0 0 2 20 0;");
        serde_json::to_string(&crate::model::parse_matpower(&text).expect("parse"))
            .expect("network JSON")
    }

    fn solve_constrained(network: &str, constraints: Value) -> SolveResponse {
        let request = serde_json::json!({ "formulation": "dcopf", "constraints": constraints });
        let out = solve_test_network_json(network, &request.to_string()).expect("solve");
        serde_json::from_str(&out).expect("response")
    }

    fn close(actual: f64, expected: f64, what: &str) {
        assert!(
            (actual - expected).abs() < 1e-4,
            "{what}: expected {expected}, got {actual}"
        );
    }

    fn prices(response: &SolveResponse) -> Vec<f64> {
        response
            .lmp
            .as_ref()
            .expect("lmp")
            .iter()
            .map(|p| p.value)
            .collect()
    }

    fn dispatch(response: &SolveResponse) -> Vec<f64> {
        response
            .dispatch
            .as_ref()
            .expect("dispatch")
            .iter()
            .map(|g| g.pg)
            .collect()
    }

    #[test]
    fn interface_limit_shadow_price_matches_the_hand_computation() {
        let network = linear_cost_case3_json();
        // Unconstrained, the $10 unit serves all 90 MW and every price is $10.
        let free = solve_constrained(&network, serde_json::json!([]));
        assert!(free.constraints.is_none());
        for price in prices(&free) {
            close(price, 10.0, "unconstrained price");
        }

        // Line 1-2 carries 30 + g1/3 MW, so a 50 MW limit holds g1 to 60 MW and
        // g3 takes the other 30 MW. Each MW of limit lets 3 MW move from the $20
        // unit to the $10 unit: the shadow price is $30/MW.
        let response = solve_constrained(
            &network,
            serde_json::json!([{
                "id": "line 1-2",
                "terms": [{ "kind": "branch_flow", "element": 1, "coefficient": 1.0 }],
                "upper": 50.0
            }]),
        );
        let pg = dispatch(&response);
        close(pg[0], 60.0, "g1");
        close(pg[1], 30.0, "g3");
        close(response.objective.unwrap(), 1200.0, "objective");
        let row = &response.constraints.as_ref().expect("constraints")[0];
        assert_eq!(row.id, "line 1-2");
        assert_eq!(row.branches, [1]);
        assert_eq!(row.upper, Some(50.0));
        assert_eq!(row.lower, None);
        close(row.value, 50.0, "interface value");
        close(row.shadow_price.unwrap(), 30.0, "shadow price");
        assert!(row.binding);

        // Bus 2's price is the cheapest way to serve one more MW there without
        // loading line 1-2: -1 MW at bus 1 and +2 MW at bus 3, $30.
        let lmp = prices(&response);
        close(lmp[0], 10.0, "lmp bus 1");
        close(lmp[1], 30.0, "lmp bus 2");
        close(lmp[2], 20.0, "lmp bus 3");
        // Decomposition against bus 1: a MW injected at bus 2 (bus 3) and
        // withdrawn at bus 1 changes the line 1-2 flow by -2/3 (-1/3) MW.
        let shadow = row.shadow_price.unwrap();
        close(
            lmp[1],
            lmp[0] - shadow * (-2.0 / 3.0),
            "bus 2 decomposition",
        );
        close(
            lmp[2],
            lmp[0] - shadow * (-1.0 / 3.0),
            "bus 3 decomposition",
        );
    }

    #[test]
    fn a_slack_constraint_reports_a_zero_shadow_price() {
        let response = solve_constrained(
            &linear_cost_case3_json(),
            serde_json::json!([{
                "id": "loose",
                "terms": [{ "kind": "branch_flow", "element": 1, "coefficient": 1.0 }],
                "lower": -200.0,
                "upper": 200.0
            }]),
        );
        let row = &response.constraints.unwrap()[0];
        // g1 = 90 MW puts 30 + 90/3 = 60 MW on line 1-2.
        close(row.value, 60.0, "value");
        close(row.shadow_price.unwrap(), 0.0, "shadow price");
        assert!(!row.binding);
    }

    #[test]
    fn one_sided_lower_limit_on_generator_output() {
        // At least 40 MW from the $20 unit costs $10 per MW of requirement. The
        // network is uncongested, so every bus keeps the $10 price.
        let response = solve_constrained(
            &linear_cost_case3_json(),
            serde_json::json!([{
                "id": "bus 3 minimum",
                "terms": [{ "kind": "generator", "element": 2, "coefficient": 1.0 }],
                "lower": 40.0
            }]),
        );
        let pg = dispatch(&response);
        close(pg[0], 50.0, "g1");
        close(pg[1], 40.0, "g3");
        let row = &response.constraints.as_ref().unwrap()[0];
        close(row.value, 40.0, "value");
        close(row.shadow_price.unwrap(), -10.0, "shadow price");
        assert!(row.binding);
        for price in prices(&response) {
            close(price, 10.0, "price");
        }
    }

    #[test]
    fn two_sided_bus_injection_limit_shifts_its_bus_price_by_coefficient_times_shadow() {
        let network = linear_cost_case3_json();
        // Bus 3 has no load, so its net injection is g3. Holding it within
        // [25, 100] MW binds at the lower limit. A MW injected at bus 3 and
        // withdrawn at bus 1 moves the row's value by its coefficient, so bus 3's
        // price sits `-coefficient * shadow` above bus 1's.
        for coefficient in [1.0, 2.0] {
            let response = solve_constrained(
                &network,
                serde_json::json!([{
                    "id": "bus 3 band",
                    "terms": [{
                        "kind": "bus_injection",
                        "element": 3,
                        "coefficient": coefficient
                    }],
                    "lower": 25.0 * coefficient,
                    "upper": 100.0 * coefficient
                }]),
            );
            let pg = dispatch(&response);
            close(pg[1], 25.0, "g3");
            let row = &response.constraints.as_ref().unwrap()[0];
            close(row.value, 25.0 * coefficient, "value");
            close(
                row.shadow_price.unwrap(),
                -10.0 / coefficient,
                "shadow price",
            );
            assert!(row.binding);
            let lmp = prices(&response);
            close(lmp[0], 10.0, "lmp bus 1");
            close(lmp[1], 10.0, "lmp bus 2");
            close(
                lmp[2],
                lmp[0] - coefficient * row.shadow_price.unwrap(),
                "lmp bus 3",
            );
            close(lmp[2], 20.0, "lmp bus 3");
        }

        // The upper side: bus 1's net injection held to [0, 60] MW. Against bus 2,
        // bus 1's price sits one shadow price lower.
        let response = solve_constrained(
            &network,
            serde_json::json!([{
                "id": "bus 1 band",
                "terms": [{ "kind": "bus_injection", "element": 1, "coefficient": 1.0 }],
                "lower": 0.0,
                "upper": 60.0
            }]),
        );
        let row = &response.constraints.as_ref().unwrap()[0];
        close(row.value, 60.0, "value");
        close(row.shadow_price.unwrap(), 10.0, "shadow price");
        let lmp = prices(&response);
        close(lmp[1], 20.0, "lmp bus 2");
        close(lmp[2], 20.0, "lmp bus 3");
        close(lmp[0], lmp[1] - row.shadow_price.unwrap(), "lmp bus 1");
    }

    #[test]
    fn equality_constraint_fixes_its_value() {
        let response = solve_constrained(
            &linear_cost_case3_json(),
            serde_json::json!([{
                "id": "fixed",
                "terms": [{ "kind": "generator", "element": 2, "coefficient": 1.0 }],
                "lower": 35.0,
                "upper": 35.0
            }]),
        );
        let pg = dispatch(&response);
        close(pg[0], 55.0, "g1");
        close(pg[1], 35.0, "g3");
        let row = &response.constraints.as_ref().unwrap()[0];
        close(row.value, 35.0, "value");
        close(row.shadow_price.unwrap(), -10.0, "shadow price");
        assert!(row.binding);
    }

    #[test]
    fn several_constraints_report_in_request_order() {
        let response = solve_constrained(
            &linear_cost_case3_json(),
            serde_json::json!([
                {
                    "id": "b",
                    "terms": [{ "kind": "branch_flow", "element": 1, "coefficient": 1.0 }],
                    "upper": 50.0
                },
                {
                    "id": "a",
                    "terms": [
                        { "kind": "generator", "element": 1, "coefficient": 1.0 },
                        { "kind": "generator", "element": 2, "coefficient": 1.0 }
                    ],
                    "lower": 0.0
                }
            ]),
        );
        let rows = response.constraints.unwrap();
        let ids: Vec<&str> = rows.iter().map(|row| row.id.as_str()).collect();
        assert_eq!(ids, ["b", "a"]);
        close(rows[0].shadow_price.unwrap(), 30.0, "interface");
        close(rows[1].value, 90.0, "total generation");
        close(rows[1].shadow_price.unwrap(), 0.0, "slack row");
    }

    #[cfg(feature = "sensitivity")]
    #[test]
    fn interface_shadow_price_decomposes_the_case9_prices() {
        let network = serde_json::to_string(
            &crate::model::parse_matpower(crate::model::CASE9).expect("parse case9"),
        )
        .unwrap();
        // An interface over lines 4-5 and 6-7 (branches 2 and 5), held 15 MW
        // below its unconstrained value so it binds alone.
        let terms = serde_json::json!([
            { "kind": "branch_flow", "element": 2, "coefficient": 1.0 },
            { "kind": "branch_flow", "element": 5, "coefficient": 1.0 }
        ]);
        let base = solve_constrained(
            &network,
            serde_json::json!([{ "id": "probe", "terms": terms, "lower": -1.0e4 }]),
        );
        let v0 = base.constraints.unwrap()[0].value;
        let limit = if v0 >= 0.0 {
            serde_json::json!({ "upper": v0 - 15.0 })
        } else {
            serde_json::json!({ "lower": v0 + 15.0 })
        };
        let mut constraint = serde_json::json!({ "id": "interface", "terms": terms });
        constraint
            .as_object_mut()
            .unwrap()
            .extend(limit.as_object().unwrap().clone());
        let response = solve_constrained(&network, serde_json::json!([constraint]));
        let row = &response.constraints.as_ref().unwrap()[0];
        assert!(row.binding);
        let shadow = row.shadow_price.unwrap();
        assert!(
            shadow.abs() > 1e-3,
            "the interface must bind, shadow {shadow}"
        );
        for flow in response.flows.as_ref().unwrap() {
            assert!(flow.loading < 0.999, "branch {} binds", flow.branch);
        }

        // Shift factors from DC power flow: a MW of demand at bus i is a MW
        // withdrawn at i and injected at the slack, bus 1.
        let flows = |deltas: Value| -> Vec<f64> {
            let request =
                serde_json::json!({ "formulation": "dcpf", "edits": { "deltas": deltas } });
            let out = solve_test_network_json(&network, &request.to_string()).expect("dcpf");
            let response: SolveResponse = serde_json::from_str(&out).unwrap();
            response.flows.unwrap().iter().map(|f| f.pf).collect()
        };
        let reference = flows(serde_json::json!({}));
        let lmp = prices(&response);
        for (i, price) in lmp.iter().enumerate() {
            let shifted = flows(serde_json::json!({ (i + 1).to_string(): 1.0 }));
            // Interface value per MW injected at bus i and withdrawn at bus 1.
            let shift = -((shifted[1] - reference[1]) + (shifted[4] - reference[4]));
            close(*price, lmp[0] - shadow * shift, &format!("bus {}", i + 1));
        }
    }

    #[test]
    fn uid_keyed_terms_match_id_keyed_terms() {
        // The row is 30 + g1/3 + 0.5 g3 = 75 - g1/6 MW, so 65 MW requires g1 >= 60
        // MW against an unconstrained g1 of about 30 MW.
        let by_id = solve_constrained(
            &case3_with_uids_json(),
            serde_json::json!([{
                "id": "x",
                "terms": [
                    { "kind": "branch_flow", "element": 1, "coefficient": 1.0 },
                    { "kind": "bus_injection", "element": 3, "coefficient": 0.5 }
                ],
                "upper": 65.0
            }]),
        );
        let by_uid = solve_constrained(
            &case3_with_uids_json(),
            serde_json::json!([{
                "id": "x",
                "terms": [
                    { "kind": "branch_flow", "element": "branches:0", "coefficient": 1.0 },
                    { "kind": "bus_injection", "element": "buses:2", "coefficient": 0.5 }
                ],
                "upper": 65.0
            }]),
        );
        let (a, b) = (
            &by_id.constraints.unwrap()[0],
            &by_uid.constraints.unwrap()[0],
        );
        assert!(a.binding && a.shadow_price.unwrap() > 1e-3);
        close(a.value, 65.0, "value");
        close(a.value, b.value, "value");
        close(
            a.shadow_price.unwrap(),
            b.shadow_price.unwrap(),
            "shadow price",
        );
    }

    #[test]
    fn feasibility_instance_omits_constraint_shadow_prices() {
        let network = crate::model::parse_matpower(CASE3).expect("parse");
        let instance = DcOpfInstance::from_network(network)
            .expect("instance")
            .with_objective(powerio_prob::Objective::none());
        let request: SolveRequest = serde_json::from_value(serde_json::json!({
            "constraints": [{
                "id": "x",
                "terms": [{ "kind": "branch_flow", "element": 1, "coefficient": 1.0 }],
                "upper": 40.0
            }]
        }))
        .unwrap();
        let response = solve_instance(&instance, &request).expect("solve");
        let row = &response.constraints.unwrap()[0];
        assert!(row.value <= 40.0 + 1e-6);
        assert!(row.shadow_price.is_none());
    }

    #[test]
    fn unknown_or_unusable_constraint_elements_are_refused() {
        let network = case3_json();
        let refused = |term: Value| {
            let request = serde_json::json!({
                "constraints": [{ "id": "probe", "terms": [term], "upper": 10.0 }]
            });
            solve_test_network_json(&network, &request.to_string())
                .expect_err("an unknown element must be refused")
        };
        for (term, expected) in [
            (
                serde_json::json!({ "kind": "branch_flow", "element": 99, "coefficient": 1.0 }),
                "constraint \"probe\": unknown or out-of-service branch 99",
            ),
            (
                serde_json::json!({ "kind": "bus_injection", "element": 7, "coefficient": 1.0 }),
                "constraint \"probe\": unknown or out-of-service bus 7",
            ),
            (
                serde_json::json!({ "kind": "generator", "element": 3, "coefficient": 1.0 }),
                "constraint \"probe\": unknown or out-of-service generator 3",
            ),
            (
                serde_json::json!({ "kind": "branch_flow", "element": "branches:0", "coefficient": 1.0 }),
                "constraint \"probe\": unknown or out-of-service branch \"branches:0\"",
            ),
            (
                serde_json::json!({ "kind": "generator", "element": -1, "coefficient": 1.0 }),
                "constraint \"probe\": unknown or out-of-service generator -1",
            ),
        ] {
            assert_eq!(refused(term), expected);
        }

        // An out-of-service branch and generator are not in the solved network.
        let outaged = case3_with_outages_json();
        for term in [
            serde_json::json!({ "kind": "branch_flow", "element": 1, "coefficient": 1.0 }),
            serde_json::json!({ "kind": "generator", "element": 1, "coefficient": 1.0 }),
        ] {
            let request = serde_json::json!({
                "constraints": [{ "id": "probe", "terms": [term], "upper": 10.0 }]
            });
            let error = solve_test_network_json(&outaged, &request.to_string())
                .expect_err("an out-of-service element must be refused");
            assert!(error.contains("unknown or out-of-service"), "{error}");
        }

        let error = solve_test_network_json(
            &network,
            r#"{"constraints":[{"id":"x","terms":[{"kind":"line","element":1,"coefficient":1}],"upper":1}]}"#,
        )
        .expect_err("an unknown term kind must be refused");
        assert!(error.contains("unknown variant `line`"), "{error}");
    }

    #[test]
    fn malformed_constraints_are_refused() {
        let network = case3_json();
        let term = serde_json::json!({ "kind": "branch_flow", "element": 1, "coefficient": 1.0 });
        for (constraints, expected) in [
            (
                serde_json::json!([{ "id": "x", "terms": [term] }]),
                "constraint \"x\" needs a lower limit, an upper limit, or both",
            ),
            (
                serde_json::json!([{ "id": "x", "terms": [term], "lower": 5.0, "upper": 1.0 }]),
                "constraint \"x\" lower limit 5 exceeds its upper limit 1",
            ),
            (
                serde_json::json!([{ "id": "x", "terms": [], "upper": 1.0 }]),
                "constraint \"x\" has no terms",
            ),
            (
                serde_json::json!([{ "id": "", "terms": [term], "upper": 1.0 }]),
                "constraint id must not be empty",
            ),
            (
                serde_json::json!([
                    { "id": "x", "terms": [term], "upper": 1.0 },
                    { "id": "x", "terms": [term], "upper": 2.0 }
                ]),
                "duplicate constraint id \"x\"",
            ),
            (
                serde_json::json!([{
                    "id": "x",
                    "terms": [
                        term,
                        { "kind": "branch_flow", "element": 1, "coefficient": -1.0 }
                    ],
                    "upper": 1.0
                }]),
                "constraint \"x\" has no nonzero coefficient once its terms are combined",
            ),
        ] {
            let request = serde_json::json!({ "constraints": constraints });
            let error = solve_test_network_json(&network, &request.to_string())
                .expect_err("a malformed constraint must be refused");
            assert_eq!(error, expected);
        }

        let error = solve_test_network_json(
            &network,
            r#"{"constraints":[{"id":"x","terms":[],"limit":1}]}"#,
        )
        .expect_err("an unknown constraint field must be refused");
        assert!(error.contains("unknown field `limit`"), "{error}");
    }

    #[cfg(feature = "sensitivity")]
    #[test]
    fn constraints_are_refused_outside_dc_opf() {
        let constraints = serde_json::json!([{
            "id": "x",
            "terms": [{ "kind": "branch_flow", "element": 1, "coefficient": 1.0 }],
            "upper": 50.0
        }]);
        let mut formulations = vec!["dcpf", "acpf"];
        if cfg!(feature = "conic") {
            formulations.push("socwr");
        }
        if cfg!(feature = "acopf") {
            formulations.push("acopf");
        }
        for formulation in formulations {
            let request =
                serde_json::json!({ "formulation": formulation, "constraints": constraints });
            let error = solve_test_network_json(&case3_json(), &request.to_string())
                .expect_err("only dcopf accepts linear constraints");
            assert_eq!(
                error,
                format!("linear constraints are supported only by dcopf, not {formulation}")
            );
        }
    }

    #[cfg(feature = "sensitivity")]
    #[test]
    fn constraint_limit_sensitivity_matches_the_hand_computed_prices() {
        // The 50 MW interface on line 1-2 of the linear-cost case: each MW of limit
        // moves 3 MW from the $20 unit to the $10 unit (objective -$30, the shadow
        // price), and every price is piecewise constant in the limit.
        let request = serde_json::json!({
            "formulation": "dcopf",
            "constraints": [{
                "id": "line 1-2",
                "terms": [{ "kind": "branch_flow", "element": 1, "coefficient": 1.0 }],
                "upper": 50.0
            }],
            "sensitivities": [
                { "operand": {"Dispatch":"Active"}, "parameter": "ConstraintLimit" },
                { "operand": {"Price":"Active"}, "parameter": "ConstraintLimit" },
                { "operand": {"Price":"Active"}, "parameter": {"Demand":"Active"} }
            ]
        });
        let out = solve_test_network_json(&linear_cost_case3_json(), &request.to_string())
            .expect("solve");
        let response: SolveResponse = serde_json::from_str(&out).unwrap();
        let dispatch = &response.sensitivities[0];
        assert_eq!(dispatch.units, "(MW)/MW");
        assert_eq!(
            dispatch.cols[0].element,
            crate::sens::ElementId::Constraint(0)
        );
        // dg1/dlimit = 3, dg3/dlimit = -3.
        assert!(
            (dispatch.values[0][0] - 3.0).abs() < 1e-5,
            "{:?}",
            dispatch.values
        );
        assert!(
            (dispatch.values[1][0] + 3.0).abs() < 1e-5,
            "{:?}",
            dispatch.values
        );
        for row in &response.sensitivities[1].values {
            assert!(row[0].abs() < 1e-5, "{row:?}");
        }
        assert_eq!(response.sensitivities[2].units, "(objective_unit/MW)/MW");
    }

    #[test]
    fn capabilities_list_constraint_term_kinds_for_dc_opf_only() {
        for caps in formulation_caps() {
            if caps.formulation == Problem::DcOpf {
                assert_eq!(
                    caps.constraints,
                    vec![
                        ConstraintTermKind::BranchFlow,
                        ConstraintTermKind::BusInjection,
                        ConstraintTermKind::Generator,
                    ]
                );
            } else {
                assert!(caps.constraints.is_empty(), "{:?}", caps.formulation);
            }
        }
        let v: Value = serde_json::from_str(&capabilities_json()).unwrap();
        let dc_opf = v
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["formulation"] == "dcopf")
            .unwrap();
        assert_eq!(
            dc_opf["constraints"],
            serde_json::json!(["branch_flow", "bus_injection", "generator"])
        );
    }

    /// Solve a network as a stored balanced-network module.
    fn solve_islands(network: &BalancedNetwork, request: &str) -> SolveResponse {
        let module = powerio::PioModule::new(powerio::PioValue::BalancedNetwork(network.clone()));
        let module = crate::ir::serialize_module(&module).expect("module JSON");
        let out = solve_module_json(&module, request).expect("solve");
        serde_json::from_str(&out).expect("response")
    }

    fn islands_network() -> BalancedNetwork {
        crate::model::parse_matpower(crate::model::CASE_ISLANDS).expect("parse")
    }

    fn by_bus(scalars: &[BusScalar]) -> BTreeMap<usize, f64> {
        scalars.iter().map(|s| (s.bus, s.value)).collect()
    }

    fn island_codes(response: &SolveResponse) -> Vec<(&str, Vec<usize>)> {
        response
            .diagnostics
            .iter()
            .map(|d| (d.code.as_str(), d.buses.clone()))
            .collect()
    }

    #[test]
    fn two_supplied_islands_clear_at_their_own_prices() {
        let response = solve_islands(&islands_network(), r#"{"formulation":"dcopf"}"#);
        // Island 1-3 is served by the $10 unit, island 4-6 by the $20 unit; no
        // network connects them, so each clears at its own unit's cost.
        let lmp = by_bus(response.lmp.as_ref().expect("prices"));
        assert_eq!(lmp.keys().copied().collect::<Vec<_>>(), [1, 2, 3, 4, 5, 6]);
        for bus in [1, 2, 3] {
            assert!((lmp[&bus] - 10.0).abs() < 1e-6, "bus {bus}: {}", lmp[&bus]);
        }
        for bus in [4, 5, 6] {
            assert!((lmp[&bus] - 20.0).abs() < 1e-6, "bus {bus}: {}", lmp[&bus]);
        }
        let dispatch: Vec<f64> = response
            .dispatch
            .as_ref()
            .unwrap()
            .iter()
            .map(|g| g.pg)
            .collect();
        assert!((dispatch[0] - 60.0).abs() < 1e-6, "{dispatch:?}");
        assert!((dispatch[1] - 40.0).abs() < 1e-6, "{dispatch:?}");
        // Each island's reference holds angle zero.
        let va = by_bus(response.va.as_ref().unwrap());
        assert!(va[&1].abs() < 1e-9 && va[&6].abs() < 1e-9, "{va:?}");
        assert_eq!(
            island_codes(&response),
            [
                ("island_reference_designated", vec![6]),
                ("island_deenergized", vec![7, 8]),
            ]
        );
    }

    #[test]
    fn a_load_only_island_is_deenergized_with_a_diagnostic() {
        let response = solve_islands(&islands_network(), r#"{"formulation":"dcopf"}"#);
        // PowerIO reports the islands in partition order.
        let deenergized = response
            .diagnostics
            .iter()
            .find(|d| d.code == "island_deenergized")
            .expect("de-energized island");
        assert_eq!(deenergized.buses, [7, 8]);
        assert!(
            deenergized
                .message
                .contains("20 MW of in-service load is no longer served"),
            "{}",
            deenergized.message
        );
        // Its buses and its line carry no results.
        assert!(response.va.as_ref().unwrap().iter().all(|s| s.bus < 7));
        assert_eq!(response.flows.as_ref().unwrap().len(), 6);
        // The JSON names the diagnostic block.
        let json: Value = serde_json::to_value(&response).unwrap();
        assert_eq!(json["diagnostics"][1]["code"], "island_deenergized");

        // A connected case reports nothing and omits the block.
        let connected: Value = serde_json::from_str(
            &solve_module_json(&case3_module_json(), r#"{"formulation":"dcopf"}"#).unwrap(),
        )
        .unwrap();
        assert!(connected.get("diagnostics").is_none());
    }

    #[test]
    fn linear_constraints_reach_supplied_islands_only() {
        // Bus 6's injection is island 4-6's whole 40 MW load; its row is measured
        // against that island's own reference.
        let request = serde_json::json!({
            "formulation": "dcopf",
            "constraints": [{
                "id": "island 4-6",
                "terms": [{ "kind": "bus_injection", "element": 6, "coefficient": 1.0 }],
                "upper": 100.0
            }]
        });
        let response = solve_islands(&islands_network(), &request.to_string());
        let row = &response.constraints.as_ref().expect("constraint results")[0];
        assert!((row.value - 40.0).abs() < 1e-6, "{}", row.value);
        assert!(!row.binding);

        // Bus 7's island is de-energized, so nothing in the solve can carry a term.
        let request = serde_json::json!({
            "formulation": "dcopf",
            "constraints": [{
                "id": "dark",
                "terms": [{ "kind": "bus_injection", "element": 7, "coefficient": 1.0 }],
                "upper": 1.0
            }]
        });
        let module = powerio::PioModule::new(powerio::PioValue::BalancedNetwork(islands_network()));
        let module = crate::ir::serialize_module(&module).expect("module JSON");
        let error = solve_module_json(&module, &request.to_string()).expect_err("bus 7 is dark");
        assert!(error.contains("bus 7"), "{error}");
    }

    #[cfg(feature = "sensitivity")]
    #[test]
    fn dc_power_flow_grounds_every_island() {
        let response = solve_islands(&islands_network(), r#"{"formulation":"dcpf"}"#);
        let flows: BTreeMap<usize, f64> = response
            .flows
            .as_ref()
            .unwrap()
            .iter()
            .map(|f| (f.branch, f.pf))
            .collect();
        // Generator setpoints are zero, so each island's slack serves its load:
        // bus 1 sends 60 MW toward bus 2 (40 direct, 20 around), bus 6 sends 40 MW
        // toward bus 5.
        assert!((flows[&1] - 40.0).abs() < 1e-6, "{flows:?}");
        assert!((flows[&6] + 80.0 / 3.0).abs() < 1e-6, "{flows:?}");
        assert_eq!(
            island_codes(&response),
            [
                ("island_reference_designated", vec![6]),
                ("island_deenergized", vec![7, 8]),
            ]
        );
    }

    #[cfg(feature = "sensitivity")]
    #[test]
    fn price_sensitivity_stays_inside_each_island() {
        // A quadratic term on the bus 1 unit makes island 1-3's price move with
        // its demand.
        let network = crate::model::parse_matpower(
            &crate::model::CASE_ISLANDS.replace(" 2 0 0 2 10 0;", " 2 0 0 3 0.05 10 0;"),
        )
        .expect("parse");
        let request = r#"{"formulation":"dcopf","sensitivities":[{"operand":{"Price":"Active"},"parameter":{"Demand":"Active"},"indices":[1]}]}"#;
        let response = solve_islands(&network, request);
        let cell = &response.sensitivities[0];
        let column: Vec<f64> = cell.values.iter().map(|row| row[0]).collect();
        // d(price)/d(demand at bus 2) = 2 * 0.05 $/MW^2 inside island 1-3 and zero
        // in island 4-6.
        for (row, value) in column.iter().enumerate() {
            let expected = if row < 3 { 0.1 } else { 0.0 };
            assert!(
                (value - expected).abs() < 1e-6,
                "row {row}: {value} vs {expected}"
            );
        }
    }

    #[cfg(feature = "sensitivity")]
    #[test]
    fn ac_power_flow_converges_with_one_slack_per_island() {
        let response = solve_islands(&islands_network(), r#"{"formulation":"acpf"}"#);
        let va = by_bus(response.va.as_ref().unwrap());
        assert_eq!(va.keys().copied().collect::<Vec<_>>(), [1, 2, 3, 4, 5, 6]);
        assert!(va[&1].abs() < 1e-12 && va[&6].abs() < 1e-12, "{va:?}");
        let injections: BTreeMap<usize, (f64, f64)> = response
            .injections
            .as_ref()
            .unwrap()
            .iter()
            .map(|i| (i.bus, (i.p, i.q)))
            .collect();
        // Load buses draw exactly their load; each slack supplies its own island
        // plus that island's losses.
        assert!((injections[&2].0 + 60.0).abs() < 1e-6);
        assert!((injections[&5].0 + 40.0).abs() < 1e-6);
        assert!(injections[&1].0 > 60.0 && injections[&1].0 < 61.0);
        assert!(injections[&6].0 > 40.0 && injections[&6].0 < 41.0);
        match response.iterations {
            Some(Iterations::Newton { residual, .. }) => assert!(residual < 1e-8),
            ref other => panic!("{other:?}"),
        }
        assert_eq!(
            island_codes(&response),
            [
                ("island_reference_designated", vec![6]),
                ("island_deenergized", vec![7, 8]),
            ]
        );
    }

    #[cfg(feature = "sensitivity")]
    #[test]
    fn ac_power_flow_keeps_one_slack_when_an_island_states_two() {
        let mut network = crate::model::parse_matpower(CASE3).expect("parse");
        network.buses_mut()[2].kind = powerio::BusType::Ref;
        let response = solve_islands(&network, r#"{"formulation":"acpf"}"#);
        assert_eq!(
            island_codes(&response),
            [("island_extra_reference", vec![3])]
        );
        let vm = by_bus(response.vm.as_ref().unwrap());
        let va = by_bus(response.va.as_ref().unwrap());
        // Bus 1 is the slack; bus 3 holds its magnitude with a free angle.
        assert!(va[&1].abs() < 1e-12);
        assert!(va[&3].abs() > 1e-6, "{va:?}");
        assert!((vm[&3] - 1.0).abs() < 1e-9, "{vm:?}");
    }

    #[cfg(feature = "conic")]
    #[test]
    fn socwr_solves_each_supplied_island() {
        let response = solve_islands(&islands_network(), r#"{"formulation":"socwr"}"#);
        let lmp = by_bus(response.lmp.as_ref().unwrap());
        assert!(lmp[&2] < lmp[&5], "{lmp:?}");
        assert_eq!(response.w.as_ref().unwrap().len(), 6);
        assert!(response
            .diagnostics
            .iter()
            .any(|d| d.code == "island_deenergized"));
    }

    #[cfg(feature = "sensitivity")]
    fn case9_network() -> BalancedNetwork {
        crate::model::parse_matpower(crate::model::CASE9).expect("parse case9")
    }

    /// Solve `network` as a stored balanced-network module under `request`.
    #[cfg(feature = "sensitivity")]
    fn solve_ac_module(network: &BalancedNetwork, request: &str) -> SolveResponse {
        let module = powerio::PioModule::new(powerio::PioValue::BalancedNetwork(network.clone()));
        let module = crate::ir::serialize_module(&module).expect("module JSON");
        let out = solve_module_json(&module, request).expect("acpf solve");
        serde_json::from_str(&out).expect("response")
    }

    #[cfg(feature = "sensitivity")]
    fn newton_count(response: &SolveResponse) -> usize {
        match response.iterations {
            Some(Iterations::Newton { count, .. }) => count,
            ref other => panic!("expected Newton iterations, got {other:?}"),
        }
    }

    #[cfg(feature = "sensitivity")]
    #[test]
    fn ac_pf_options_apply_to_native_and_both_stored_module_types() {
        let network = crate::model::parse_matpower(crate::model::CASE3QLIM).unwrap();
        let instance = AcPfInstance::from_network(network.clone()).unwrap();
        let mut req: ControlledRequest = serde_json::from_str(
            r#"{
            "formulation":"acpf", "start":"case",
            "edits":{"deltas":{"3":1.0}},
            "sensitivities":[{"operand":{"Voltage":"Magnitude"},
                              "parameter":{"Demand":"Reactive"},"indices":[2]}]
        }"#,
        )
        .unwrap();
        let default = solve_ac_pf_instance_output(&instance, &req.request).unwrap();
        req.ac_options = Some(AcPfOptions::default());
        let explicit = solve_ac_pf_with_settings(&instance, &req).unwrap();
        assert_eq!(
            serde_json::to_value(&default).unwrap(),
            serde_json::to_value(explicit).unwrap()
        );
        // With the 1 MVAr ceiling, bus 2 releases its voltage and responds
        // to reactive demand at bus 3. Removing the ceiling restores PV.
        assert!(values(&default.response.vm)[1] < 1.05);
        let bus_two = |response: &SolveResponse| {
            let matrix = &response.sensitivities[0];
            matrix
                .rows
                .iter()
                .position(|r| r.element == crate::ElementId::Bus(2))
                .map(|index| matrix.values[index][0])
        };
        assert!(bus_two(&default.response).unwrap().abs() > 1e-6);
        req.ac_options = Some(AcPfOptions {
            enforce_q_limits: false,
            tolerance: 1e-10,
            max_q_rounds: 1,
            ..Default::default()
        });
        let held = solve_ac_pf_with_settings(&instance, &req).unwrap().response;
        assert_eq!(values(&held.vm)[1], 1.05);
        assert_eq!(bus_two(&held), None);
        assert!(newton_count(&default.response) > newton_count(&held));
        assert!(
            matches!(held.iterations, Some(Iterations::Newton { residual, .. }) if residual < 1e-10)
        );
        let request_json = serde_json::to_string(&req).unwrap();
        for value in [
            powerio::PioValue::BalancedNetwork(network),
            powerio::PioValue::AcPfInstance(instance),
        ] {
            let module = crate::ir::serialize_module(&powerio::PioModule::new(value)).unwrap();
            let solved = solve_module_output_json(&module, &request_json).unwrap();
            let response: SolveResponse = serde_json::from_str(&solved).unwrap();
            assert_eq!(response.initialization, held.initialization);
            assert_eq!(newton_count(&response), newton_count(&held));
            assert_eq!(values(&response.vm)[1], 1.05);
            assert_eq!(bus_two(&response), None);
        }
    }

    #[cfg(feature = "sensitivity")]
    #[test]
    fn ac_pf_options_apply_tolerance_and_iteration_cap_independently() {
        let instance = AcPfInstance::from_network(case9_network()).unwrap();
        let mut request = ControlledRequest::from(SolveRequest {
            formulation: Problem::AcPf,
            ..Default::default()
        });
        let limited = AcPfOptions {
            max_iterations: 1,
            restarts: 0,
            ..Default::default()
        };
        request.ac_options = Some(limited);
        let error = solve_ac_pf_with_settings(&instance, &request).unwrap_err();
        assert_eq!(error.code, ErrorCode::NotConverged);
        request.ac_options = Some(AcPfOptions {
            tolerance: 10.0,
            ..limited
        });
        let loose = solve_ac_pf_with_settings(&instance, &request).unwrap();
        assert_eq!(newton_count(&loose.response), 0);
        request.ac_options = Some(AcPfOptions {
            tolerance: f64::NAN,
            ..limited
        });
        let error = solve_ac_pf_with_settings(&instance, &request).unwrap_err();
        assert_eq!(error.code, ErrorCode::OutOfRange);
        let req = r#"{"formulation":"acpf","ac_options":{"max_q_rounds":0}}"#;
        let error = solve_module_output_json(&case3_module_json(), req).unwrap_err();
        assert_eq!(error.code, ErrorCode::OutOfRange);
        request.solver = Some(SolverSettings {
            max_iterations: Some(3),
            ..Default::default()
        });
        let error = solve_ac_pf_with_settings(&instance, &request).unwrap_err();
        assert_eq!(error.code, ErrorCode::Unsupported);
    }

    #[cfg(feature = "sensitivity")]
    fn values(scalars: &Option<Vec<BusScalar>>) -> Vec<f64> {
        scalars
            .as_ref()
            .expect("bus scalars")
            .iter()
            .map(|s| s.value)
            .collect()
    }

    /// Write a solved voltage state into the network's stored bus values, the way a
    /// case file saved from a converged power flow carries it.
    #[cfg(feature = "sensitivity")]
    fn store_state(network: &mut BalancedNetwork, solved: &SolveResponse) {
        let vm = values(&solved.vm);
        let va = values(&solved.va);
        for (bus, (vm, va)) in network.buses_mut().iter_mut().zip(vm.iter().zip(&va)) {
            bus.vm = *vm;
            bus.va = va.to_degrees();
        }
    }

    #[cfg(feature = "sensitivity")]
    #[test]
    fn case_start_from_the_stored_solved_state_converges_in_two_iterations() {
        let mut network = case9_network();
        let flat = solve_ac_module(&network, r#"{"formulation":"acpf"}"#);
        store_state(&mut network, &flat);

        let warm = solve_ac_module(&network, r#"{"formulation":"acpf","start":"case"}"#);
        let cold = solve_ac_module(&network, r#"{"formulation":"acpf","start":"flat"}"#);
        assert_eq!(
            warm.initialization,
            Some(AcPfInitialization {
                requested: PowerFlowStart::Case,
                used: AcPfStartStrategy::Case,
                attempts: 1,
                restart: None,
            })
        );
        assert_eq!(
            cold.initialization,
            Some(AcPfInitialization {
                requested: PowerFlowStart::Flat,
                used: AcPfStartStrategy::Flat,
                attempts: 1,
                restart: None,
            })
        );
        let mut legacy = serde_json::to_value(&warm).unwrap();
        legacy.as_object_mut().unwrap().remove("initialization");
        assert!(serde_json::from_value::<SolveResponse>(legacy)
            .unwrap()
            .initialization
            .is_none());
        assert!(
            newton_count(&warm) <= 2,
            "case start took {} iterations",
            newton_count(&warm)
        );
        assert!(
            newton_count(&cold) > newton_count(&warm),
            "flat {} vs case {}",
            newton_count(&cold),
            newton_count(&warm)
        );
        for (a, b) in values(&warm.vm).iter().zip(values(&flat.vm)) {
            assert!((a - b).abs() < 1e-8, "vm {a} vs {b}");
        }
        for (a, b) in values(&warm.va).iter().zip(values(&flat.va)) {
            assert!((a - b).abs() < 1e-8, "va {a} vs {b}");
        }
    }

    #[cfg(feature = "sensitivity")]
    #[test]
    fn case_start_reads_a_typed_instance_initial_point() {
        let network = case9_network();
        let flat = solve_ac_module(&network, r#"{"formulation":"acpf"}"#);
        // The network keeps its flat stored values; only the instance's initial
        // point carries the solved state.
        let point = powerio_prob::BalancedOperatingPointBuilder::for_point(network.clone())
            .bus_voltage_magnitudes(values(&flat.vm))
            .bus_voltage_angles(values(&flat.va))
            .build_point()
            .expect("initial point");
        let instance = AcPfInstance::from_network(network)
            .expect("instance")
            .with_initial_point(point);
        let request = SolveRequest {
            formulation: Problem::AcPf,
            start: PowerFlowStart::Case,
            ..Default::default()
        };
        let warm = solve_ac_pf_instance(&instance, &request).expect("warm solve");
        assert!(
            newton_count(&warm) <= 2,
            "{} iterations",
            newton_count(&warm)
        );
    }

    #[cfg(feature = "sensitivity")]
    #[test]
    fn a_nonzero_reference_angle_shifts_every_angle() {
        let zero = solve_ac_module(&case9_network(), r#"{"formulation":"acpf"}"#);
        let mut network = case9_network();
        network.buses_mut()[0].va = 10.0;
        for start in ["flat", "case"] {
            let request = format!(r#"{{"formulation":"acpf","start":"{start}"}}"#);
            let shifted = solve_ac_module(&network, &request);
            let va = values(&shifted.va);
            assert!((va[0] - 10.0_f64.to_radians()).abs() < 1e-12, "{start}");
            for (a, b) in va.iter().zip(values(&zero.va)) {
                assert!(
                    (a - b - 10.0_f64.to_radians()).abs() < 1e-8,
                    "{start}: {a} vs {b}"
                );
            }
            for (a, b) in values(&shifted.vm).iter().zip(values(&zero.vm)) {
                assert!((a - b).abs() < 1e-8, "{start}: vm {a} vs {b}");
            }
        }
    }

    #[cfg(feature = "sensitivity")]
    #[test]
    fn an_unusable_stored_magnitude_falls_back_to_the_setpoint() {
        let mut network = case9_network();
        network.buses_mut()[4].vm = 0.0;
        network.buses_mut()[6].vm = f64::NAN;
        let warm = solve_ac_module(&network, r#"{"formulation":"acpf","start":"case"}"#);
        let flat = solve_ac_module(&case9_network(), r#"{"formulation":"acpf"}"#);
        for (a, b) in values(&warm.vm).iter().zip(values(&flat.vm)) {
            assert!((a - b).abs() < 1e-8, "vm {a} vs {b}");
        }
    }

    #[test]
    fn case_start_is_refused_outside_acpf() {
        let mut formulations = vec!["dcopf"];
        if cfg!(feature = "sensitivity") {
            formulations.push("dcpf");
        }
        if cfg!(feature = "conic") {
            formulations.push("socwr");
        }
        if cfg!(feature = "acopf") {
            formulations.push("acopf");
        }
        for formulation in formulations {
            let request = format!(r#"{{"formulation":"{formulation}","start":"case"}}"#);
            let error = solve_test_network_json(&case3_json(), &request)
                .expect_err("only acpf iterates from a start");
            assert_eq!(
                error,
                format!("start \"case\" applies only to acpf, not {formulation}")
            );
            let request = format!(r#"{{"formulation":"{formulation}","start":"flat"}}"#);
            solve_test_network_json(&case3_json(), &request).expect("flat is the default");
        }
        let error = solve_test_network_json(&case3_json(), r#"{"start":"warm"}"#)
            .expect_err("an unknown start");
        assert!(error.contains("unknown variant `warm`"), "{error}");
    }

    #[cfg(feature = "sensitivity")]
    #[test]
    fn each_island_holds_and_starts_from_its_own_reference() {
        let zero = solve_islands(&islands_network(), r#"{"formulation":"acpf"}"#);
        let zero = by_bus(zero.va.as_ref().unwrap());
        // Island 1-3 states its reference at 10 degrees; island 4-6 states none, so
        // its designated reference at bus 6 holds zero.
        let mut network = islands_network();
        network.buses_mut()[0].va = 10.0;
        let flat = solve_islands(&network, r#"{"formulation":"acpf"}"#);
        let va = by_bus(flat.va.as_ref().unwrap());
        for (bus, shift) in [
            (1, 10.0),
            (2, 10.0),
            (3, 10.0),
            (4, 0.0),
            (5, 0.0),
            (6, 0.0),
        ] {
            let expected = zero[&bus] + f64::to_radians(shift);
            assert!(
                (va[&bus] - expected).abs() < 1e-8,
                "bus {bus}: {} vs {expected}",
                va[&bus]
            );
        }

        // Store the solved state with island 4-6 turned a further 30 degrees. A case
        // start reads each island's angles against that island's own reference bus,
        // so the turn drops out and the stored state is already the solution.
        let vm = by_bus(flat.vm.as_ref().unwrap());
        for bus in network.buses_mut() {
            let id = bus.id.0;
            if let (Some(&vm), Some(&va)) = (vm.get(&id), va.get(&id)) {
                bus.vm = vm;
                bus.va = va.to_degrees() + if id >= 4 { 30.0 } else { 0.0 };
            }
        }
        let warm = solve_islands(&network, r#"{"formulation":"acpf","start":"case"}"#);
        assert!(
            newton_count(&warm) <= 2,
            "case start took {} iterations",
            newton_count(&warm)
        );
        assert!(
            newton_count(&flat) > newton_count(&warm),
            "flat {} vs case {}",
            newton_count(&flat),
            newton_count(&warm)
        );
        for (bus, value) in by_bus(warm.va.as_ref().unwrap()) {
            assert!(
                (value - va[&bus]).abs() < 1e-8,
                "bus {bus}: {value} vs {}",
                va[&bus]
            );
        }
    }
}

#[cfg(test)]
mod hvdc_tests {
    //! An in-service HVDC line enters every balanced power flow and the DC OPF
    //! as fixed injections at its terminal buses: the same answer as the
    //! network with the transfer written as two fixed loads.

    use super::*;
    use crate::model::CASE3;

    /// case3 with an HVDC line taking 10 MW from bus 3 and delivering 9.5 MW to
    /// bus 2.
    fn with_hvdc(case: &str) -> BalancedNetwork {
        let mut net = crate::model::parse_matpower(case).expect("parse");
        let mut line = powerio::Hvdc::new(powerio::BusId(3), powerio::BusId(2));
        line.pf = 10.0;
        line.pt = 9.5;
        line.loss0 = 0.5;
        net.hvdc_mut().push(line);
        net
    }

    /// The same transfer as a 10 MW load at bus 3 and a 9.5 MW negative load at bus 2.
    fn with_loads() -> BalancedNetwork {
        let mut net = crate::model::parse_matpower(CASE3).expect("parse");
        net.loads_mut()
            .push(powerio::Load::new(powerio::BusId(3), 10.0, 0.0));
        net.loads_mut()
            .push(powerio::Load::new(powerio::BusId(2), -9.5, 0.0));
        net
    }

    fn solve(net: &BalancedNetwork, formulation: Problem) -> SolveResponse {
        let request = SolveRequest {
            formulation,
            ..SolveRequest::default()
        };
        solve_network(net, &request).expect("solve")
    }

    fn by_bus(rows: &Option<Vec<BusScalar>>) -> BTreeMap<usize, f64> {
        rows.iter()
            .flatten()
            .map(|row| (row.bus, row.value))
            .collect()
    }

    fn by_branch(rows: &Option<Vec<BranchFlow>>) -> BTreeMap<usize, f64> {
        rows.iter()
            .flatten()
            .map(|row| (row.branch, row.pf))
            .collect()
    }

    fn assert_close(a: &BTreeMap<usize, f64>, b: &BTreeMap<usize, f64>, what: &str) {
        assert_eq!(
            a.keys().collect::<Vec<_>>(),
            b.keys().collect::<Vec<_>>(),
            "{what}"
        );
        for (key, value) in a {
            assert!(
                (value - b[key]).abs() < 1e-7,
                "{what} {key}: {value} vs {}",
                b[key]
            );
        }
    }

    fn codes(response: &SolveResponse) -> Vec<&str> {
        response
            .diagnostics
            .iter()
            .map(|d| d.code.as_str())
            .collect()
    }

    #[test]
    fn dc_opf_carries_the_transfer() {
        let hvdc = solve(&with_hvdc(CASE3), Problem::DcOpf);
        let loads = solve(&with_loads(), Problem::DcOpf);
        assert!(matches!(hvdc.status, SolveStatus::Optimal));
        assert!(matches!(loads.status, SolveStatus::Optimal));
        let (a, b) = (hvdc.objective.unwrap(), loads.objective.unwrap());
        assert!((a - b).abs() < 1e-6 * b.abs(), "objective {a} vs {b}");
        assert_close(&by_bus(&hvdc.va), &by_bus(&loads.va), "angle");
        assert_close(&by_branch(&hvdc.flows), &by_branch(&loads.flows), "flow");
        // Generation covers the load and the line's 0.5 MW loss.
        let generation: f64 = hvdc.dispatch.iter().flatten().map(|g| g.pg).sum();
        assert!((generation - 90.5).abs() < 1e-6, "{generation}");
        assert!(
            codes(&hvdc).contains(&"BUILD.HVDC.FIXED_INJECTION"),
            "{:?}",
            codes(&hvdc)
        );
    }

    #[cfg(feature = "sensitivity")]
    #[test]
    fn dc_and_ac_power_flows_carry_the_transfer() {
        for formulation in [Problem::DcPf, Problem::AcPf] {
            let hvdc = solve(&with_hvdc(CASE3), formulation);
            let loads = solve(&with_loads(), formulation);
            assert_close(&by_bus(&hvdc.va), &by_bus(&loads.va), "angle");
            assert_close(&by_branch(&hvdc.flows), &by_branch(&loads.flows), "flow");
            assert!(
                codes(&hvdc).contains(&"BUILD.HVDC.FIXED_INJECTION"),
                "{formulation:?}: {:?}",
                codes(&hvdc)
            );
        }
        // The AC power flow reports net bus injections, which include the transfer.
        let hvdc = solve(&with_hvdc(CASE3), Problem::AcPf);
        let loads = solve(&with_loads(), Problem::AcPf);
        let injection = |response: &SolveResponse| -> BTreeMap<usize, f64> {
            response
                .injections
                .iter()
                .flatten()
                .map(|i| (i.bus, i.p))
                .collect()
        };
        assert_close(&injection(&hvdc), &injection(&loads), "injection");
    }

    #[test]
    fn a_line_into_a_dead_island_injects_nothing() {
        // Bus 4 has load and no generator, so PowerIO de-energizes its island and
        // takes the line from bus 3 out of service with it: neither end injects.
        let case = CASE3.replace(
            " 3 2 0  0  0 0 1 1 0 230 1 1.1 0.9;\n",
            " 3 2 0  0  0 0 1 1 0 230 1 1.1 0.9;\n 4 1 5 0  0 0 1 1 0 230 1 1.1 0.9;\n",
        );
        let mut net = crate::model::parse_matpower(&case).expect("parse");
        let mut line = powerio::Hvdc::new(powerio::BusId(3), powerio::BusId(4));
        line.pf = 10.0;
        line.pt = 10.0;
        net.hvdc_mut().push(line);
        let plain = crate::model::parse_matpower(CASE3).expect("parse");
        let mut formulations = vec![Problem::DcOpf];
        if cfg!(feature = "sensitivity") {
            formulations.extend([Problem::DcPf, Problem::AcPf]);
        }
        for formulation in formulations {
            let isolated = solve(&net, formulation);
            let reference = solve(&plain, formulation);
            assert_close(
                &by_branch(&isolated.flows),
                &by_branch(&reference.flows),
                "flow",
            );
            let dead = isolated
                .diagnostics
                .iter()
                .find(|d| d.code == "island_deenergized")
                .unwrap_or_else(|| panic!("{formulation:?}: {:?}", codes(&isolated)));
            assert_eq!(dead.buses, vec![4]);
            // PowerIO's finding names the line lost with the island.
            assert!(
                dead.message.contains("HVDC line(s) (3-4)"),
                "{formulation:?}: {}",
                dead.message
            );
        }
    }

    #[test]
    fn the_emitted_dc_opf_solution_restates_the_transfer() {
        let instance = Arc::new(DcOpfInstance::from_network(with_hvdc(CASE3)).expect("instance"));
        let solution = crate::emit::solve_dc_opf_instance(instance, "test").expect("solve");
        let injection = |bus| {
            solution
                .bus_active_injection(powerio::BusId(bus))
                .expect("bus")
        };
        // Bus 2 serves 90 MW, 9.5 MW of it from the line; the injections sum to
        // zero on the lossless AC network.
        assert!((injection(2) + 80.5).abs() < 1e-6, "{}", injection(2));
        let total: f64 = (1..=3).map(injection).sum();
        assert!(total.abs() < 1e-6, "{total}");
    }

    #[cfg(feature = "sensitivity")]
    #[test]
    fn the_ac_network_model_still_refuses_hvdc() {
        let error = crate::model::AcNetwork::from_network(&with_hvdc(CASE3))
            .expect_err("the AC model has no HVDC term");
        assert!(error.contains("in-service HVDC"), "{error}");
    }
}
