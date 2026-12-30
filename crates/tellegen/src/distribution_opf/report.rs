//! A single versioned wire format for the two experimental worker operations.
//! Keep solver workspaces, raw multipliers and source modules on this side.
use super::*;
use crate::{McOpfMarginalStatus, SolveControl, StopReason};
use powerio_prob::LinDist3FlowReferenceProvenance;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(tag = "calculation", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Request {
    Inspect {},
    McLinearOpf {
        #[serde(default)]
        energized_only: bool,
        #[serde(default)]
        dispatch: Dispatch,
        #[serde(default)]
        options: LinearOptions,
    },
    McAcOpf {
        #[serde(default)]
        energized_only: bool,
        #[serde(default)]
        dispatch: Dispatch,
        #[serde(default)]
        options: Box<NonlinearOptions>,
    },
}

#[derive(Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
enum Inspection {
    Inspect,
}

#[derive(Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
enum Calculation {
    McLinearOpf,
    McAcOpf,
}

#[derive(Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
enum Status {
    LinearEstimate,
    NonlinearSolution,
    Stopped,
}

#[derive(Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
enum Reference {
    Baseline,
    InitialPoint,
    SourcePropagated,
}

#[derive(Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
struct Inventory {
    calculation: Inspection,
    default_objective: Objective,
    channels: Vec<Channel>,
    scope: Option<crate::mc_pf::McNetworkScope>,
    selection_required: bool,
}

#[derive(Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
struct Setpoint<'a> {
    target: &'a ChannelId,
    bus: &'a str,
    terminals: &'a [String],
    baseline_w: f64,
    baseline_var: f64,
    active_w: f64,
    reactive_var: f64,
    #[cfg_attr(feature = "schema", schemars(with = "(f64, f64)"))]
    bounds_w: [f64; 2],
    #[cfg_attr(feature = "schema", schemars(with = "(f64, f64)"))]
    bounds_var: [f64; 2],
}

fn setpoints<'a>(plan: &'a DispatchPlan, rows: &[Injection]) -> Result<Vec<Setpoint<'a>>> {
    let mut values: BTreeMap<_, _> = rows.iter().map(|r| (&r.target, r)).collect();
    if values.len() != rows.len() || values.len() != plan.channels.len() {
        return Err(invalid("Dispatch readout and channel counts differ"));
    }
    plan.channels
        .iter()
        .zip(&plan.bounds)
        .map(|(item, bound)| {
            let row = values
                .remove(&item.target)
                .ok_or_else(|| invalid("Missing dispatch channel in the solution"))?;
            Ok(Setpoint {
                target: &item.target,
                bus: &item.bus,
                terminals: &item.terminals,
                baseline_w: item.baseline_w,
                baseline_var: item.baseline_var,
                active_w: row.active_w,
                reactive_var: row.reactive_var,
                bounds_w: bound.active_w,
                bounds_var: bound.reactive_var,
            })
        })
        .collect()
}

/// One galvanic zone and the bases the solver's coordinates gave it.
#[derive(Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
struct ScalingZone<'a> {
    /// The zone's buses, in bus table order.
    buses: &'a [String],
    /// Phase to neutral voltage base, volts.
    voltage_base_v: f64,
    power_base_va: f64,
    /// The rule that set the power base. Missing when the caller chose it.
    power_rule: Option<crate::McOpfPowerBaseRule>,
    /// The zone has two or more buses and no rated line or switch, so its
    /// power base may not fit its currents.
    weakly_based: bool,
}
impl<'a> ScalingZone<'a> {
    fn new(zone: &'a crate::McOpfScalingZone) -> Self {
        Self {
            buses: &zone.buses,
            voltage_base_v: zone.voltage_base_v,
            power_base_va: zone.power_base_va,
            power_rule: zone.power_rule,
            weakly_based: zone.weakly_based(),
        }
    }
}

#[derive(Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
struct Report<'a> {
    calculation: Calculation,
    status: Status,
    stop_reason: Option<StopReason>,
    objective: Objective,
    objective_value: Option<f64>,
    setpoints: Vec<Setpoint<'a>>,
    baseline: Option<&'a Point>,
    baseline_error: Option<&'a EngineError>,
    /// For a stopped solve this is only the last iterate.
    point: &'a Point,
    checked: Option<&'a Point>,
    check_error: Option<&'a EngineError>,
    analysis: Analysis,
    scope: Option<&'a crate::mc_pf::McNetworkScope>,
    max_residual: f64,
    reference: Option<Reference>,
    start: Option<NonlinearStart>,
    /// The aggregate IVR qualification. Missing when no audit ran.
    marginal_status: Option<McOpfMarginalStatus>,
    /// The voltage and power base the nonlinear solve's coordinates gave each
    /// galvanic zone. Empty when the coordinates have no zones.
    scaling_zones: Vec<ScalingZone<'a>>,
}

fn encode<T: Serialize>(value: &T) -> Result<String> {
    serde_json::to_string(value).map_err(|e| EngineError::new(ErrorCode::Internal, e.to_string()))
}

impl LinearStudy {
    fn report(
        &self,
        plan: &DispatchPlan,
        options: &LinearOptions,
        prepared: &Prepared,
    ) -> Result<String> {
        let reference = match self.solution.instance().reference().provenance {
            LinDist3FlowReferenceProvenance::SourcePropagated => Reference::SourcePropagated,
            LinDist3FlowReferenceProvenance::InitialPoint
                if self.baseline.is_ok()
                    && matches!(
                        options.reference,
                        LinearReference::Baseline | LinearReference::Explicit
                    ) =>
            {
                Reference::Baseline
            }
            LinDist3FlowReferenceProvenance::InitialPoint => Reference::InitialPoint,
            _ => return Err(unsupported("Unknown linear reference provenance")),
        };
        encode(&Report {
            calculation: Calculation::McLinearOpf,
            status: Status::LinearEstimate,
            stop_reason: None,
            objective: plan.objective,
            objective_value: Some(self.solution.objective()),
            setpoints: setpoints(plan, &self.dispatch)?,
            baseline: self.baseline.as_ref().ok(),
            baseline_error: self.baseline.as_ref().err(),
            point: &self.estimate,
            checked: self.checked.as_ref().ok(),
            check_error: self.checked.as_ref().err(),
            analysis: self.analyze()?,
            scope: prepared.scope.as_ref(),
            max_residual: self.scaled_violation,
            reference: Some(reference),
            start: None,
            marginal_status: None,
            scaling_zones: Vec::new(),
        })
    }
}

impl NonlinearStudy {
    fn report(&self, plan: &DispatchPlan, prepared: &Prepared) -> Result<String> {
        encode(&Report {
            calculation: Calculation::McAcOpf,
            status: if self.stopped.is_some() {
                Status::Stopped
            } else {
                Status::NonlinearSolution
            },
            stop_reason: self.stopped,
            objective: plan.objective,
            objective_value: self
                .stopped
                .is_none()
                .then(|| self.result.solution.objective()),
            setpoints: setpoints(plan, &self.dispatch)?,
            baseline: self.baseline.as_ref().ok(),
            baseline_error: self.baseline.as_ref().err(),
            point: &self.point,
            checked: self.checked.as_ref().ok(),
            check_error: self.checked.as_ref().err(),
            analysis: self.analyze()?,
            scope: prepared.scope.as_ref(),
            max_residual: self.result.residuals.maximum(),
            reference: None,
            start: Some(self.start),
            marginal_status: self.result.duals.as_ref().map(|d| d.status),
            scaling_zones: self
                .result
                .scaling_zones
                .iter()
                .map(ScalingZone::new)
                .collect(),
        })
    }
}

/// Run the experimental worker request against a canonical PowerIO module.
/// `inspect` lists available channels without starting a solver. Use
/// `mc_linear_opf` or `mc_ac_opf` with an optional dispatch and options object
/// for a common report. An unavailable AC point has a separate error.
pub fn run_module_json(module: &str, request: &str, control: SolveControl) -> Result<String> {
    check_control(&control)?;
    let input: Request = serde_json::from_str(request).map_err(|e| {
        EngineError::new(
            ErrorCode::InvalidRequest,
            format!("Invalid distribution OPF request. {e}"),
        )
    })?;
    let prepared = prepare_module(module)?;
    let source = &prepared.instance;
    check_control(&control)?;
    match input {
        Request::Inspect {} => encode(&Inventory {
            calculation: Inspection::Inspect,
            scope: prepared.scope.clone(),
            selection_required: prepared.selection_required,
            default_objective: if dispatch::costs(source.network()) {
                Objective::DispatchCost
            } else {
                Objective::SourceImport
            },
            channels: DispatchPlan::inventory(source)?,
        }),
        Request::McLinearOpf {
            dispatch,
            options,
            energized_only,
        } => {
            prepared.check_scope(energized_only)?;
            let plan = DispatchPlan::new(source, &dispatch)?;
            plan.linear(&options, control)?
                .report(&plan, &options, &prepared)
        }
        Request::McAcOpf {
            dispatch,
            options,
            energized_only,
        } => {
            prepared.check_scope(energized_only)?;
            let plan = DispatchPlan::new(source, &dispatch)?;
            plan.nonlinear(&options, control)?.report(&plan, &prepared)
        }
    }
}

/// Serialized outputs for the lazy browser validator.
#[cfg(feature = "schema")]
pub fn schema() -> serde_json::Value {
    #[allow(dead_code)]
    #[derive(schemars::JsonSchema)]
    struct Outputs {
        inventory: Inventory,
        report: Report<'static>,
    }
    schemars::generate::SchemaSettings::draft2020_12()
        .for_serialize()
        .into_generator()
        .into_root_schema_for::<Outputs>()
        .to_value()
}
