//! Experimental native multiconductor IVR OPF.
//!
//! The `mc-opf` feature is opt-in. PowerIO owns preparation and identities;
//! POUNCE evaluates exact sparse derivatives. Accepted points are independently
//! checked against the physical equations. Optional dual diagnostics and
//! conditional marginal values do not certify global optimality.
#[cfg(test)]
mod control_parameter_tests;
mod control_parameters;
mod diagnostics;
mod duals;
pub use duals::{
    McOpfActiveRank, McOpfConstraintDual, McOpfConstraintId, McOpfDualReport, McOpfKktResiduals,
    McOpfMarginalStatus, McOpfMarginalValue, McOpfOmittedConstraint, McOpfParameter,
    McOpfParameterKind, McOpfParameterOwner, McOpfParameterUnit, McOpfRowOmission,
};
#[cfg(test)]
mod dual_tests;
mod initial;
#[cfg(test)]
mod initial_tests;
pub use initial::mc_opf_initial_point_from_pf;
#[cfg(test)]
mod inverter_parameter_tests;
mod inverter_parameters;
#[cfg(test)]
mod load_parameter_tests;
mod load_parameters;
mod model;
mod rank;
#[cfg(test)]
mod rank_tests;
pub use rank::{McOpfRankDiagnostics, McOpfRankOutcome};
mod result;
mod sensitivity;
mod session;
pub use sensitivity::*;
#[cfg(test)]
mod sensitivity_tests;
#[cfg(test)]
mod transformer_parameter_tests;
pub use diagnostics::{McOpfDiagnostic, McOpfError, McOpfErrorKind, McOpfStage, McOpfViolation};
pub use result::{
    McOpfCoilAxis, McOpfPortResult, McOpfShuntResult, McOpfTerminalId, McOpfTerminalVoltage,
    MC_OPF_RESULT_EXTENSION,
};
pub use session::{
    McOpfEdit, McOpfSession, McOpfSessionOutcome, McOpfSessionResult, McOpfStart, McOpfStartUsed,
};
#[cfg(test)]
mod tests;
mod validate;

use crate::control::{SolveControl, SolverSettings, StopReason};
use crate::nlp::{configure_restoration, CancellableNlTnlp};
use pounce_nl::nl_reader::NlTnlp;
use pounce_rs::{ApplicationReturnStatus, IpoptApplication, TNLP};
use powerio::{McAcOpfInstance, McAcOpfSolution, PioModule, PioValue, Termination};
use powerio_matrix::{build_mc_ac_opf_preparation, McAcOpfAssemblyOptions};
use serde::{Deserialize, Serialize};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    rc::Rc,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Instant,
};

/// Numerical choices, separate from the declared PowerIO problem.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct McOpfOptions {
    pub voltage_base_v: f64,
    pub power_base_va: f64,
    /// Independent maximum normalized residual accepted after a solve.
    pub acceptance_tolerance: f64,
    pub max_iterations: u32,
    /// Positive numerical objective scaling; reported costs retain physical units.
    pub objective_scale: f64,
    /// Collect stage and detailed solver timings. Off by default: timers add overhead.
    pub collect_profile: bool,
    /// Analyze original-scale multipliers, KKT residuals and conditional local
    /// marginal costs. Opt-in; the sparse active-rank audit has fill/work budgets.
    pub collect_duals: bool,
}
impl Default for McOpfOptions {
    fn default() -> Self {
        Self {
            voltage_base_v: 230.0,
            power_base_va: 1000.0,
            acceptance_tolerance: 1e-6,
            max_iterations: 1000,
            objective_scale: 1.0,
            collect_profile: false,
            collect_duals: false,
        }
    }
}
impl McOpfOptions {
    fn validate(&self) -> Result<(), McOpfError> {
        let mut invalid: Vec<_> = [
            ("voltage_base_v", self.voltage_base_v),
            ("power_base_va", self.power_base_va),
            ("acceptance_tolerance", self.acceptance_tolerance),
            ("objective_scale", self.objective_scale),
        ]
        .into_iter()
        .filter(|(_, v)| !v.is_finite() || *v <= 0.0)
        .map(|(name, _)| (name, "must be finite and positive"))
        .collect();
        if self.max_iterations == 0 || self.max_iterations > i32::MAX as u32 {
            invalid.push(("max_iterations", "must be in 1..=i32::MAX"));
        }
        if invalid.is_empty() {
            return Ok(());
        }
        let mut error = McOpfError::new(
            McOpfErrorKind::InvalidInput,
            McOpfStage::Input,
            "invalid multiconductor OPF options",
        );
        error.diagnostics = invalid
            .into_iter()
            .map(|(name, requirement)| McOpfDiagnostic {
                code: "MC_OPF.INVALID_OPTION".into(),
                severity: powerio::DiagnosticSeverity::Error,
                message: format!("{name} {requirement}"),
                target: Some(format!("/options/{name}")),
            })
            .collect();
        Err(error)
    }
}
/// Independently recomputed residuals, in the explicitly selected working units.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct McOpfResiduals {
    pub kcl_pu: f64,
    pub kvl_pu: f64,
    pub power_link_pu: f64,
    pub prescribed_power_pu: f64,
    pub relative_limit_violation: f64,
    pub objective_relative_error: f64,
}
impl McOpfResiduals {
    pub fn maximum(&self) -> f64 {
        [
            self.kcl_pu,
            self.kvl_pu,
            self.power_link_pu,
            self.prescribed_power_pu,
            self.relative_limit_violation,
            self.objective_relative_error,
        ]
        .into_iter()
        .fold(0.0, f64::max)
    }
}
/// A current and power ledger at one branch end; positive current leaves the bus.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct McOpfBranchResult {
    pub from_terminals: Vec<McOpfTerminalId>,
    pub to_terminals: Vec<McOpfTerminalId>,
    pub open: bool,
    pub identity: String,
    pub current_from_a: Vec<[f64; 2]>,
    pub current_to_a: Vec<[f64; 2]>,
    pub power_from_va: Vec<[f64; 2]>,
    pub power_to_va: Vec<[f64; 2]>,
}
/// Coil powers and currents are distinct from terminal powers, especially for delta.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct McOpfDeviceResult {
    pub terminals: Vec<McOpfTerminalId>,
    pub coils: Vec<McOpfCoilAxis>,
    /// Same injection/withdrawal sign convention as terminal_power_va.
    pub terminal_current_a: Vec<[f64; 2]>,
    pub identity: String,
    pub kind: powerio_matrix::McOpfDeviceKind,
    pub coil_power_va: Vec<[f64; 2]>,
    pub coil_current_a: Vec<[f64; 2]>,
    /// In original terminal-map order; positive is injection for sources/generators
    /// and withdrawal for loads. Includes the neutral return contribution.
    pub terminal_power_va: Vec<[f64; 2]>,
}
/// Bare winding coil quantities, in winding then coil order. Core/grounding
/// shunts are separate electrical stamps and are excluded from these currents.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct McOpfTransformerResult {
    pub coils: Vec<McOpfCoilAxis>,
    /// Prepared rating ports; these can include magnetizing current and have
    /// different axes from bare winding coils. They are not additive terminals.
    pub ports: Vec<McOpfPortResult>,
    pub identity: String,
    /// Optimized physical tap coefficient, in the canonical winding convention.
    /// None means fixed taps, retained in solution.instance().network().
    pub tap: Option<f64>,
    pub coil_current_a: Vec<[f64; 2]>,
    pub coil_power_va: Vec<[f64; 2]>,
}
/// Opt-in wall-clock measurements. Solver subsystem timers overlap the stage
/// timers and each other; they must not be summed as a disjoint breakdown.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct McOpfProfile {
    pub stages_s: BTreeMap<String, f64>,
    pub solver_s: BTreeMap<String, f64>,
    pub evaluations: BTreeMap<String, i32>,
    pub linear_solver: Option<McOpfLinearProfile>,
    pub restoration_calls: i32,
    pub quality_escalations: i32,
    pub final_unscaled_dual_inf: f64,
    pub final_unscaled_complementarity: f64,
}
/// Backend counters distinguish numeric factor work from regularization retries
/// and symbolic pattern changes. Missing values mean the backend did not report them.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct McOpfLinearProfile {
    pub factors: u64,
    pub pattern_reuses: u64,
    pub pattern_changes: u64,
    pub numeric_factor_s: f64,
    pub delayed_columns: u64,
    pub last_matrix_nnz: Option<usize>,
    pub last_factor_nnz: Option<usize>,
    pub max_fill_ratio: Option<f64>,
    pub last_ordering: Option<String>,
}
#[derive(Clone, Debug)]
pub struct McOpfResult {
    pub duals: Option<McOpfDualReport>,
    // Retain provenance and unrelated extensions when a saved result is read.
    pub(super) module: Option<PioModule<PioValue>>,
    pub terminals: Vec<McOpfTerminalVoltage>,
    pub shunts: Vec<McOpfShuntResult>,
    pub options: McOpfOptions,
    pub diagnostics: Vec<McOpfDiagnostic>,
    pub solution: McAcOpfSolution,
    pub residuals: McOpfResiduals,
    pub branches: Vec<McOpfBranchResult>,
    pub devices: Vec<McOpfDeviceResult>,
    pub transformers: Vec<McOpfTransformerResult>,
    pub iterations: i32,
    pub fingerprint: String,
    pub profile: Option<McOpfProfile>,
}
fn cancelled(cancel: Option<&AtomicBool>, stage: McOpfStage) -> Result<(), McOpfError> {
    if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
        Err(McOpfError::new(
            McOpfErrorKind::Cancelled,
            stage,
            "multiconductor OPF cancelled",
        ))
    } else {
        Ok(())
    }
}
/// Solve and validate a typed fixed-equipment multiconductor OPF instance.
/// Source data are immutable. No result is returned on an unaccepted NLP status.
pub fn solve_mc_ac_opf_instance(
    instance: Arc<McAcOpfInstance>,
    options: &McOpfOptions,
) -> Result<McOpfResult, McOpfError> {
    solve_mc_ac_opf_instance_cancellable(instance, options, None)
}
/// As [`solve_mc_ac_opf_instance`], with cancellation before/after compilation
/// and at POUNCE iteration boundaries. Browser hard termination is separate.
pub fn solve_mc_ac_opf_instance_cancellable(
    instance: Arc<McAcOpfInstance>,
    options: &McOpfOptions,
    cancel: Option<Arc<AtomicBool>>,
) -> Result<McOpfResult, McOpfError> {
    match solve_one_shot(instance, options, McRun::new(cancel))? {
        McOpfOutcome::Solved(result) => Ok(*result),
        // Without point tracking a stop is an error before it gets here.
        McOpfOutcome::Stopped(stopped) => Err(stopped.to_error()),
    }
}

/// What a controlled multiconductor OPF returned: a validated result, or the
/// last point of a solve stopped before it converged.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum McOpfOutcome {
    Solved(Box<McOpfResult>),
    Stopped(Box<McOpfStopped>),
}

/// A multiconductor OPF stopped before it converged, with the last point it
/// reached.
///
/// The point is not a solution. `result` carries its voltages, currents and
/// powers and the residuals of the same independent check an accepted point
/// passes, without the check's verdict and without duals; its solution's
/// termination is `IterationLimit` for an iteration limit and `Failed`
/// otherwise.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct McOpfStopped {
    pub reason: StopReason,
    /// Interior point iterations, POUNCE's restoration phase included.
    pub iterations: usize,
    /// The point's largest normalized residual.
    pub max_violation: f64,
    pub result: McOpfResult,
}

impl McOpfStopped {
    /// The error the uncontrolled entry points report for this stop:
    /// `Cancelled` for a requested stop, `NumericalFailure` for a limit.
    pub fn to_error(&self) -> McOpfError {
        stopped_error(self.reason, self.iterations, Some(self.max_violation))
    }
}

fn stopped_error(reason: StopReason, iterations: usize, residual: Option<f64>) -> McOpfError {
    let (kind, opening) = match reason {
        StopReason::Requested => (
            McOpfErrorKind::Cancelled,
            "multiconductor OPF cancelled".to_owned(),
        ),
        reason => (
            McOpfErrorKind::NumericalFailure,
            format!("multiconductor OPF {}", reason.describe()),
        ),
    };
    let residual = residual.map_or_else(String::new, |r| format!(" (largest residual {r:.3e})"));
    McOpfError::new(
        kind,
        McOpfStage::Solver,
        format!("{opening} after {iterations} iterations{residual}"),
    )
}

/// As [`solve_mc_ac_opf_instance`], under `control` (stop flag, deadline,
/// progress observer) and `settings`. A solve stopped by the control, by
/// `settings.time_limit_s`, or by its iteration limit returns
/// [`McOpfOutcome::Stopped`] with its last point; every other failure is an
/// error.
///
/// `settings` override `options` where both speak: `max_iterations`
/// replaces `options.max_iterations` (the solve has no recovery attempts, so
/// it is that one solve's limit), the tolerances replace POUNCE's `tol`
/// (1e-9), `constr_viol_tol` (1e-9) and `acceptable_tol` (1e-8), and the
/// independent check accepts the larger of `options.acceptance_tolerance`
/// and `constraint_tolerance`. Checkpoints are AC OPF only.
pub fn solve_mc_ac_opf_instance_controlled(
    instance: Arc<McAcOpfInstance>,
    options: &McOpfOptions,
    control: SolveControl,
    settings: &SolverSettings,
) -> Result<McOpfOutcome, McOpfError> {
    solve_one_shot(instance, options, McRun::controlled(control, settings)?)
}

/// How one multiconductor solve runs: the caller's control, the settings
/// that amend the options, and whether a stopped point is returned.
struct McRun {
    control: SolveControl,
    settings: SolverSettings,
    keep_stopped: bool,
}

impl McRun {
    fn new(cancel: Option<Arc<AtomicBool>>) -> Self {
        Self {
            control: cancel.into(),
            settings: SolverSettings::default(),
            keep_stopped: false,
        }
    }

    /// A controlled caller's run: `settings` checked, their time limit
    /// joined to the control's deadline, and stopped points kept.
    fn controlled(control: SolveControl, settings: &SolverSettings) -> Result<Self, McOpfError> {
        settings.validate().map_err(|message| {
            let mut error = McOpfError::new(
                McOpfErrorKind::InvalidInput,
                McOpfStage::Input,
                "invalid solver settings",
            );
            error.diagnostics.push(McOpfDiagnostic {
                code: "MC_OPF.INVALID_OPTION".into(),
                severity: powerio::DiagnosticSeverity::Error,
                message,
                target: Some("/solver".into()),
            });
            error
        })?;
        let control = match settings
            .time_limit_s
            .and_then(|limit| std::time::Duration::try_from_secs_f64(limit).ok())
        {
            Some(limit) => control.with_time_limit(limit),
            None => control,
        };
        Ok(Self {
            control,
            settings: *settings,
            keep_stopped: true,
        })
    }

    /// POUNCE's options for `options`, amended by the settings.
    fn pounce_options(&self, options: &McOpfOptions) -> String {
        let s = &self.settings;
        let max_iter = s.max_iterations.unwrap_or(options.max_iterations);
        let tol = s.tolerance.unwrap_or(1e-9);
        let constr = s.constraint_tolerance.unwrap_or(1e-9);
        let acceptable = s.acceptable_tolerance.unwrap_or(1e-8);
        format!("linear_solver feral\nhessian_approximation exact\nnlp_scaling_method none\nlinear_system_scaling none\nbound_relax_factor 0\ntol {tol:e}\nconstr_viol_tol {constr:e}\nacceptable_tol {acceptable:e}\nmax_iter {max_iter}\nobj_scaling_factor {}\nprint_level 0\n", options.objective_scale)
    }

    /// The independent check's tolerance.
    fn acceptance_tolerance(&self, options: &McOpfOptions) -> f64 {
        options
            .acceptance_tolerance
            .max(self.settings.constraint_tolerance.unwrap_or(0.0))
    }
}

fn solve_one_shot(
    instance: Arc<McAcOpfInstance>,
    options: &McOpfOptions,
    run: McRun,
) -> Result<McOpfOutcome, McOpfError> {
    let cancel = run.control.stop_flag();
    cancelled(cancel.as_deref(), McOpfStage::Input)?;
    options.validate()?;
    let mut profile = options.collect_profile.then(McOpfProfile::default);
    let mut stage = Instant::now();
    let prep = initial::prepare(
        &instance,
        &McAcOpfAssemblyOptions::new(options.voltage_base_v, options.power_base_va),
    )?;
    record_stage(&mut profile, &mut stage, "preparation");
    let fingerprint = result::fingerprint(&prep)?;
    record_stage(&mut profile, &mut stage, "fingerprint");
    let mut model = model::compile_with_parameters(prep, instance.network())
        .map_err(|e| McOpfError::new(McOpfErrorKind::InvalidInput, McOpfStage::Compilation, e))?;
    record_stage(&mut profile, &mut stage, "model_compile");
    let initial_diagnostics = initial::apply(&mut model, &instance)?;
    record_stage(&mut profile, &mut stage, "initial_point");
    solve_prepared(
        instance,
        options,
        run,
        PreparedSolve {
            model,
            fingerprint,
            initial_diagnostics,
            profile,
            stage,
        },
    )
    .map(|(outcome, _)| outcome)
}

struct PreparedSolve {
    model: model::Model,
    fingerprint: String,
    initial_diagnostics: Vec<McOpfDiagnostic>,
    profile: Option<McOpfProfile>,
    stage: Instant,
}

/// Both one-shot and retained solves use the same optimizer and acceptance
/// gate. The primal point is returned with a solved outcome only.
fn solve_prepared(
    instance: Arc<McAcOpfInstance>,
    options: &McOpfOptions,
    run: McRun,
    prepared: PreparedSolve,
) -> Result<(McOpfOutcome, Vec<f64>), McOpfError> {
    let PreparedSolve {
        model,
        fingerprint,
        mut initial_diagnostics,
        mut profile,
        mut stage,
    } = prepared;
    let cancel = run.control.stop_flag();
    let pounce_options = run.pounce_options(options);
    let acceptance_tolerance = run.acceptance_tolerance(options);
    let McRun {
        control,
        keep_stopped,
        ..
    } = run;
    if let Some(reason) = control.should_stop() {
        return Err(match reason {
            StopReason::Requested => McOpfError::new(
                McOpfErrorKind::Cancelled,
                McOpfStage::Compilation,
                "multiconductor OPF cancelled",
            ),
            reason => stopped_error(reason, 0, None),
        });
    }
    let mut decorated = CancellableNlTnlp::new(
        NlTnlp::try_new(model.problem.clone()).map_err(|e| {
            McOpfError::new(McOpfErrorKind::NumericalFailure, McOpfStage::Compilation, e)
        })?,
        control,
    );
    if keep_stopped {
        // Tracking the point costs a gradient and a Jacobian evaluation per
        // iteration: only for a caller that receives stopped points.
        decorated = decorated.with_point_tracking();
    }
    let tnlp = Rc::new(RefCell::new(decorated));
    record_stage(&mut profile, &mut stage, "evaluator_setup");
    let mut app = IpoptApplication::new();
    app.initialize_with_options_str(&pounce_options)
        .map_err(|e| {
            McOpfError::new(
                McOpfErrorKind::NumericalFailure,
                McOpfStage::Solver,
                e.to_string(),
            )
        })?;
    if options.collect_profile {
        app.initialize_with_options_str("timing_statistics yes\n")
            .map_err(|e| {
                McOpfError::new(
                    McOpfErrorKind::NumericalFailure,
                    McOpfStage::Solver,
                    e.to_string(),
                )
            })?;
    }
    configure_restoration(&mut app);
    app.initialize().map_err(|e| {
        McOpfError::new(
            McOpfErrorKind::NumericalFailure,
            McOpfStage::Solver,
            e.to_string(),
        )
    })?;
    record_stage(&mut profile, &mut stage, "solver_setup");
    let status = app.optimize_tnlp(Rc::clone(&tnlp) as Rc<RefCell<dyn TNLP>>);
    record_stage(&mut profile, &mut stage, "solve");
    let converged = matches!(
        status,
        ApplicationReturnStatus::SolveSucceeded | ApplicationReturnStatus::SolvedToAcceptableLevel
    );
    // POUNCE's own iteration limit is this solve's whole limit (it has no
    // recovery attempts), so running out of it is a stop at that limit.
    let stop = tnlp.borrow().stop_reason().or((status
        == ApplicationReturnStatus::MaximumIterationsExceeded)
        .then_some(StopReason::IterationLimit));
    if let (false, Some(reason)) = (converged, stop) {
        let iterations = tnlp.borrow().total_iterations();
        let point = keep_stopped
            .then(|| tnlp.borrow().last_point().map(<[f64]>::to_vec))
            .flatten();
        if let Some(x) = point {
            if let Ok(result) = stopped_result(
                &instance,
                options,
                &model,
                &x,
                reason,
                iterations,
                fingerprint.clone(),
                initial_diagnostics.clone(),
            ) {
                let max_violation = result.residuals.maximum();
                let stopped = McOpfStopped {
                    reason,
                    iterations,
                    max_violation,
                    result,
                };
                return Ok((McOpfOutcome::Stopped(Box::new(stopped)), x));
            }
        }
        match reason {
            // The message and stage a cancelled solve always had.
            StopReason::Requested => {
                return Err(McOpfError::new(
                    McOpfErrorKind::Cancelled,
                    McOpfStage::Solver,
                    "multiconductor OPF cancelled",
                ))
            }
            // Without a controlled caller, running out of iterations stays
            // the numerical failure it always was, below.
            StopReason::IterationLimit if !keep_stopped => {}
            reason => {
                let mut error = stopped_error(reason, iterations, None);
                error.solver_status = Some(format!("{status:?}"));
                error.diagnostics.extend(initial_diagnostics);
                return Err(error);
            }
        }
    }
    cancelled(cancel.as_deref(), McOpfStage::Solver)?;
    if !converged {
        let mut error = McOpfError::new(McOpfErrorKind::NumericalFailure, McOpfStage::Solver, format!("multiconductor OPF stopped with {status:?}; a local NLP failure is not an infeasibility proof"));
        error.solver_status = Some(format!("{status:?}"));
        error.diagnostics.extend(initial_diagnostics);
        return Err(error);
    }
    if status == ApplicationReturnStatus::SolvedToAcceptableLevel {
        initial_diagnostics.push(McOpfDiagnostic {
            code: "MC_OPF.SOLVED_TO_ACCEPTABLE_LEVEL".into(),
            severity: powerio::DiagnosticSeverity::Warning,
            message: "POUNCE reached its acceptable stopping level; independent physical validation still gates this result".into(),
            target: None,
        });
    }
    let t = tnlp.borrow();
    let x = t.inner.final_x().ok_or_else(|| {
        McOpfError::new(
            McOpfErrorKind::NumericalFailure,
            McOpfStage::Solver,
            "solver returned no primal point",
        )
    })?;
    let checked = validate::check(&model, x, t.inner.final_obj(), acceptance_tolerance).map_err(
        |mut error| {
            error.diagnostics.extend(initial_diagnostics.clone());
            error
        },
    )?;
    let pf_diagnostics = validate::check_power_factors(
        instance.network(),
        &checked.devices,
        options.power_base_va,
        acceptance_tolerance,
    )
    .map_err(|mut error| {
        error.diagnostics.extend(initial_diagnostics.clone());
        error
    })?;
    initial_diagnostics.extend(pf_diagnostics);
    cancelled(cancel.as_deref(), McOpfStage::Validation)?;
    record_stage(&mut profile, &mut stage, "validation");
    let duals = if options.collect_duals {
        let analyzed = t
            .inner
            .final_lambda()
            .zip(t.inner.final_bound_multipliers())
            .ok_or_else(|| "solver did not return multipliers".to_owned())
            .and_then(|(lambda, (zl, zu))| duals::analyze(&model, x, lambda, zl, zu));
        match analyzed {
            Ok(report) => Some(report),
            Err(message) => {
                initial_diagnostics.push(McOpfDiagnostic {
                    code: "MC_OPF.DUALS_UNAVAILABLE".into(),
                    severity: powerio::DiagnosticSeverity::Warning,
                    message,
                    target: None,
                });
                None
            }
        }
    } else {
        None
    };
    record_stage(&mut profile, &mut stage, "dual_analysis");
    cancelled(cancel.as_deref(), McOpfStage::Validation)?;
    let (solution, terminals) =
        project(&instance, options, &model, &checked, Termination::Converged)?;
    record_stage(&mut profile, &mut stage, "solution_projection");
    if let Some(p) = &mut profile {
        collect_solver_profile(p, &app);
    }
    Ok((
        McOpfResult {
            duals,
            module: None,
            terminals,
            shunts: checked.shunts,
            options: options.clone(),
            diagnostics: initial_diagnostics,
            solution,
            residuals: checked.residuals,
            branches: checked.branches,
            transformers: checked.transformers,
            devices: checked.devices,
            iterations: app.statistics().iteration_count,
            fingerprint,
            profile,
        }
        .into_outcome(),
        x.to_vec(),
    ))
}

impl McOpfResult {
    fn into_outcome(self) -> McOpfOutcome {
        McOpfOutcome::Solved(Box::new(self))
    }
}

/// The canonical solution and terminal voltages of a checked point.
fn project(
    instance: &Arc<McAcOpfInstance>,
    options: &McOpfOptions,
    model: &model::Model,
    checked: &validate::Checked,
    termination: Termination,
) -> Result<(McAcOpfSolution, Vec<McOpfTerminalVoltage>), McOpfError> {
    let source = checked
        .devices
        .iter()
        .filter(|d| d.kind == powerio_matrix::McOpfDeviceKind::Source)
        .flat_map(|d| d.terminal_power_va.iter().map(|p| p[0]))
        .collect();
    let generators = checked
        .devices
        .iter()
        .filter(|d| d.kind == powerio_matrix::McOpfDeviceKind::Generator)
        .flat_map(|d| d.terminal_power_va.iter().map(|p| p[0]))
        .collect();
    // Per coil, in PowerIO's order: the preparation lists generators in
    // table order and takes each one's coils from
    // `powerio_dist::calc_element_connection`. Positive is generation.
    let generator_coils = checked
        .devices
        .iter()
        .filter(|d| d.kind == powerio_matrix::McOpfDeviceKind::Generator)
        .flat_map(|d| d.coil_power_va.iter().map(|p| p[0]))
        .collect();
    let producer = if termination == Termination::Converged {
        "POUNCE local solution"
    } else {
        "POUNCE stopped point, not a solution"
    };
    let solution = McAcOpfSolution::new(
        initial::canonical_instance(Arc::clone(instance))?,
        termination,
        checked
            .voltage
            .iter()
            .map(|v| v.norm() * options.voltage_base_v)
            .collect(),
        checked.voltage.iter().map(|v| v.arg()).collect(),
        source,
        generators,
        checked.objective,
    )
    .map_err(|e| McOpfError::from_powerio(McOpfStage::Export, e))?
    .with_generator_coil_active_powers(generator_coils)
    .map_err(|e| McOpfError::from_powerio(McOpfStage::Export, e))?
    .with_residuals(checked.power_residuals)
    .with_producer(format!("tellegen {} mc-ivr-v2 {producer}", crate::VERSION));
    let terminals = model
        .prep
        .terminals
        .iter()
        .zip(&checked.voltage)
        .map(|(t, v)| McOpfTerminalVoltage {
            terminal: McOpfTerminalId {
                bus: t.bus.clone(),
                terminal: t.terminal.clone(),
            },
            voltage_v: [v.re * options.voltage_base_v, v.im * options.voltage_base_v],
        })
        .collect();
    Ok((solution, terminals))
}

/// The last point of a stopped solve, checked like an accepted one but kept
/// whatever its residuals, with no duals or power factor findings.
#[allow(clippy::too_many_arguments)]
fn stopped_result(
    instance: &Arc<McAcOpfInstance>,
    options: &McOpfOptions,
    model: &model::Model,
    x: &[f64],
    reason: StopReason,
    iterations: usize,
    fingerprint: String,
    mut diagnostics: Vec<McOpfDiagnostic>,
) -> Result<McOpfResult, McOpfError> {
    let checked = validate::check_stopped(model, x)?;
    let termination = if reason == StopReason::IterationLimit {
        Termination::IterationLimit
    } else {
        Termination::Failed
    };
    let (solution, terminals) = project(instance, options, model, &checked, termination)?;
    diagnostics.push(McOpfDiagnostic {
        code: "MC_OPF.STOPPED".into(),
        severity: powerio::DiagnosticSeverity::Warning,
        message: format!(
            "the solve {} after {iterations} iterations; this point is not a solution (largest residual {:.3e})",
            reason.describe(),
            checked.residuals.maximum()
        ),
        target: None,
    });
    Ok(McOpfResult {
        duals: None,
        module: None,
        terminals,
        shunts: checked.shunts,
        options: options.clone(),
        diagnostics,
        solution,
        residuals: checked.residuals,
        branches: checked.branches,
        transformers: checked.transformers,
        devices: checked.devices,
        iterations: i32::try_from(iterations).unwrap_or(i32::MAX),
        fingerprint,
        profile: None,
    })
}
/// Solve an explicitly declared MC OPF module and emit a canonical solution module.
/// A bare network is refused, so no objective or constraint selection is invented.
pub fn solve_mc_ac_opf_module_json(
    input: &str,
    options: &McOpfOptions,
) -> Result<String, McOpfError> {
    let module = crate::ir::deserialize_module_with_diagnostics(input)
        .map_err(|e| McOpfError::from_powerio(McOpfStage::Input, e))?;
    validate_mc_opf_input_diagnostics(&module)?;
    let PioValue::McAcOpfInstance(instance) = module.value() else {
        return Err(McOpfError::new(
            McOpfErrorKind::InvalidInput,
            McOpfStage::Input,
            "expected a PowerIO McAcOpfInstance module",
        ));
    };
    let mut result =
        solve_mc_ac_opf_instance(Arc::new(instance.clone()), options).map_err(|mut error| {
            let mut findings: Vec<_> = module.diagnostics().iter().map(Into::into).collect();
            findings.append(&mut error.diagnostics);
            error.diagnostics = findings;
            error
        })?;
    result
        .diagnostics
        .splice(0..0, module.diagnostics().iter().map(Into::into));
    let mut output = module
        .map_value(|_| PioValue::McAcOpfSolution(result.solution.clone()))
        .sever_source();
    output.sever_value_targets();
    result.insert_report(&mut output)?;
    crate::ir::serialize_module(&output)
        .map_err(|e| McOpfError::new(McOpfErrorKind::SerializationFailure, McOpfStage::Export, e))
}

/// Reject conversion errors and dropped or unsupported physical data before
/// extracting a network or instance from its module. Typed-instance callers
/// importing external data must retain and check these module diagnostics:
/// physical validation cannot recover constraints already lost during parsing.
pub fn validate_mc_opf_input_diagnostics<T>(module: &PioModule<T>) -> Result<(), McOpfError> {
    let rejected: Vec<_> = module
        .diagnostics()
        .iter()
        .filter(|diagnostic| {
            diagnostic.severity() == powerio::DiagnosticSeverity::Error
                || [
                    "UNSUPPORTED",
                    "MALFORMED",
                    "FIELD_DROPPED",
                    "RECORD_DROPPED",
                ]
                .iter()
                .any(|code| diagnostic.code().contains(code))
        })
        .collect();
    if let Some(first) = rejected.first() {
        let kind = if rejected.iter().any(|d| d.code().contains("UNSUPPORTED")) {
            McOpfErrorKind::UnsupportedInput
        } else {
            McOpfErrorKind::InvalidInput
        };
        let mut error = McOpfError::new(
            kind,
            McOpfStage::Input,
            format!(
                "MC OPF input has a lossy or unsupported diagnostic: {}: {}",
                first.code(),
                first.message()
            ),
        );
        error.diagnostics = module.diagnostics().iter().map(Into::into).collect();
        return Err(error);
    }
    Ok(())
}

fn record_stage(profile: &mut Option<McOpfProfile>, stage: &mut Instant, name: &str) {
    if let Some(p) = profile {
        let now = Instant::now();
        p.stages_s
            .insert(name.into(), now.duration_since(*stage).as_secs_f64());
        *stage = now;
    }
}
fn collect_solver_profile(profile: &mut McOpfProfile, app: &IpoptApplication) {
    let t = app.timing_stats();
    for (name, timer) in [
        ("overall_algorithm", &t.overall_alg),
        ("initialize_iterates", &t.initialize_iterates),
        ("update_hessian", &t.update_hessian),
        ("barrier_update", &t.update_barrier_parameter),
        ("search_direction", &t.compute_search_direction),
        ("line_search", &t.compute_acceptable_trial_point),
        ("check_convergence", &t.check_convergence),
        (
            "symbolic_factorization",
            &t.linear_system_symbolic_factorization,
        ),
        ("factorization", &t.linear_system_factorization),
        ("back_solve", &t.linear_system_back_solve),
        ("function_evaluations", &t.total_function_evaluation_time),
        ("objective", &t.eval_obj),
        ("objective_gradient", &t.eval_grad_obj),
        ("constraints", &t.eval_constr),
        ("jacobian", &t.eval_constr_jac),
        ("hessian", &t.eval_lag_hess),
    ] {
        profile
            .solver_s
            .insert(name.into(), timer.total_wallclock_time());
    }
    profile.linear_solver = app.linear_solver_summary().map(|s| McOpfLinearProfile {
        factors: s.n_factors,
        pattern_reuses: s.n_pattern_reuse,
        pattern_changes: s.n_pattern_changes,
        numeric_factor_s: s.total_factor_secs,
        delayed_columns: s.total_delayed_cols,
        last_matrix_nnz: s.last_nnz_a,
        last_factor_nnz: s.last_nnz_l,
        max_fill_ratio: s.max_fill_ratio,
        last_ordering: s.last_ordering,
    });
    let s = app.statistics();
    for (name, count) in [
        ("objective", s.num_obj_evals),
        ("constraints", s.num_constr_evals),
        ("objective_gradient", s.num_obj_grad_evals),
        ("jacobian", s.num_constr_jac_evals),
        ("hessian", s.num_hess_evals),
    ] {
        profile.evaluations.insert(name.into(), count);
    }
    profile.restoration_calls = s.restoration_calls;
    profile.quality_escalations = s.quality_escalations;
    profile.final_unscaled_dual_inf = s.final_unscaled_dual_inf;
    profile.final_unscaled_complementarity = s.final_unscaled_compl;
}
