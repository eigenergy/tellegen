//! A single versioned wire format for the two experimental worker operations.
//! Keep solver workspaces, raw multipliers and source modules on this side.
use super::*;
use crate::{McOpfMarginalStatus, SolveControl, StopReason};
use powerio_prob::LinDist3FlowReferenceProvenance;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(tag = "calculation", rename_all = "snake_case", deny_unknown_fields)]
enum Request {
    Inspect {},
    McLinearOpf {
        #[serde(default)]
        dispatch: Dispatch,
        #[serde(default)]
        options: LinearOptions,
    },
    McAcOpf {
        #[serde(default)]
        dispatch: Dispatch,
        #[serde(default)]
        options: Box<NonlinearOptions>,
    },
}

#[derive(Serialize)]
struct Inventory {
    calculation: &'static str,
    default_objective: Objective,
    channels: Vec<Channel>,
}

#[derive(Serialize)]
struct Setpoint<'a> {
    target: &'a ChannelId,
    bus: &'a str,
    terminals: &'a [String],
    baseline_w: f64,
    baseline_var: f64,
    active_w: f64,
    reactive_var: f64,
    bounds_w: [f64; 2],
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

#[derive(Serialize)]
struct Report<'a> {
    calculation: &'static str,
    status: &'static str,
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
    max_residual: f64,
    reference: Option<&'static str>,
    start: Option<NonlinearStart>,
    /// The aggregate IVR qualification. Missing when no audit ran.
    marginal_status: Option<McOpfMarginalStatus>,
}

fn encode<T: Serialize>(value: &T) -> Result<String> {
    serde_json::to_string(value).map_err(|e| EngineError::new(ErrorCode::Internal, e.to_string()))
}

impl LinearStudy {
    fn report(&self, plan: &DispatchPlan, options: &LinearOptions) -> Result<String> {
        let reference = match self.solution.instance().reference().provenance {
            LinDist3FlowReferenceProvenance::SourcePropagated => "source_propagated",
            LinDist3FlowReferenceProvenance::InitialPoint
                if self.baseline.is_ok()
                    && matches!(
                        options.reference,
                        LinearReference::Baseline | LinearReference::Explicit
                    ) =>
            {
                "baseline"
            }
            LinDist3FlowReferenceProvenance::InitialPoint => "initial_point",
            _ => return Err(unsupported("Unknown linear reference provenance")),
        };
        encode(&Report {
            calculation: "mc_linear_opf",
            status: "linear_estimate",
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
            max_residual: self.scaled_violation,
            reference: Some(reference),
            start: None,
            marginal_status: None,
        })
    }
}

impl NonlinearStudy {
    fn report(&self, plan: &DispatchPlan) -> Result<String> {
        encode(&Report {
            calculation: "mc_ac_opf",
            status: if self.stopped.is_some() {
                "stopped"
            } else {
                "nonlinear_solution"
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
            max_residual: self.result.residuals.maximum(),
            reference: None,
            start: Some(self.start),
            marginal_status: self.result.duals.as_ref().map(|d| d.status),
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
    let source = instance_from_module(module)?;
    check_control(&control)?;
    match input {
        Request::Inspect {} => encode(&Inventory {
            calculation: "inspect",
            default_objective: if dispatch::costs(source.network()) {
                Objective::DispatchCost
            } else {
                Objective::SourceImport
            },
            channels: DispatchPlan::inventory(&source)?,
        }),
        Request::McLinearOpf { dispatch, options } => {
            let plan = DispatchPlan::new(&source, &dispatch)?;
            plan.linear(&options, control)?.report(&plan, &options)
        }
        Request::McAcOpf { dispatch, options } => {
            let plan = DispatchPlan::new(&source, &dispatch)?;
            plan.nonlinear(&options, control)?.report(&plan)
        }
    }
}
