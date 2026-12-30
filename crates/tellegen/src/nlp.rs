//! Shared POUNCE restoration and cancellation boundary for native formulations.
use pounce_nl::nl_reader::NlTnlp;
use pounce_rs::pounce_algorithm::application::{
    default_backend_factory, feral_config_from_options, ma57_config_from_options,
};
use pounce_rs::pounce_restoration::{
    resto_alg_builder::RestoAlgorithmBuilder,
    resto_inner_solver::{make_default_restoration_factory_provider, InnerBackendFactoryFactory},
};
use pounce_rs::{
    AlgorithmMode, BoundsInfo, Index, IpoptApplication, IpoptCq, IpoptData, IterStats, Linearity,
    MetaData, NlpInfo, Number, ScalingRequest, Solution, SparsityRequest, StartingPoint, TNLP,
};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use crate::control::{Flow, SolveControl, SolveEvent, StopReason};
use pounce_rs::pounce_nlp::live_iterate::with_current_user_iterate;

/// Install the same multi-pass restoration factory used by POUNCE's released
/// WASI frontend. A bare IpoptApplication has no restoration sub-IPM.
pub(crate) fn configure_restoration(application: &mut IpoptApplication) {
    let feral = feral_config_from_options(application.options());
    let ma57 = ma57_config_from_options(application.options(), "resto.");
    let mint = move || -> InnerBackendFactoryFactory {
        let feral = feral.clone();
        let ma57 = ma57.clone();
        Box::new(move || default_backend_factory(feral.clone(), ma57.clone()))
    };
    let provider = make_default_restoration_factory_provider(
        RestoAlgorithmBuilder::new(),
        application.algorithm_builder_from_options(),
        mint,
    );
    application.set_restoration_factory_provider(provider);
}

/// The most lines a [`SolverLog`] keeps; a longer solve's log ends with a
/// note that it was cut.
const SOLVER_LOG_MAX_LINES: usize = 20_000;

/// A solver log, written by the solve as it runs. POUNCE 0.17 writes its own
/// iteration table to standard output, which neither a server nor a browser
/// worker can read, so the log is composed here from the same intermediate
/// callback the progress events come from, in the solver's layout. Level 1
/// to 4 records phases and the verdict; 5 and above adds one line per
/// iteration. Clones share one buffer.
#[derive(Clone, Debug)]
pub(crate) struct SolverLog {
    level: u8,
    buffer: Arc<Mutex<LogBuffer>>,
}

#[derive(Debug, Default)]
struct LogBuffer {
    text: String,
    lines: usize,
    truncated: bool,
}

impl SolverLog {
    pub(crate) fn new(level: u8) -> Self {
        Self {
            level,
            buffer: Arc::default(),
        }
    }

    /// Append one line (a phase, a recovery attempt, the verdict).
    pub(crate) fn line(&self, text: &str) {
        if self.level == 0 {
            return;
        }
        let Ok(mut buffer) = self.buffer.lock() else {
            return;
        };
        for line in text.lines() {
            if buffer.lines >= SOLVER_LOG_MAX_LINES {
                if !buffer.truncated {
                    buffer.truncated = true;
                    buffer
                        .text
                        .push_str(&format!("(log cut after {SOLVER_LOG_MAX_LINES} lines)\n"));
                }
                return;
            }
            buffer.text.push_str(line);
            buffer.text.push('\n');
            buffer.lines += 1;
        }
    }

    /// The column header of the iteration table, at the start of a solve.
    fn header(&self) {
        if self.level >= 5 {
            self.line(
                "iter    objective    inf_pr   inf_du lg(mu)  ||d||  lg(rg) alpha_du alpha_pr  ls",
            );
        }
    }

    /// One iteration's line; restoration iterations carry an `r`.
    fn iteration(&self, stats: &IterStats) {
        if self.level < 5 {
            return;
        }
        let log10 = |v: f64| if v > 0.0 { v.log10() } else { f64::NAN };
        let regularization = if stats.regularization_size > 0.0 {
            format!("{:5.1}", log10(stats.regularization_size))
        } else {
            "    -".to_owned()
        };
        let marker = if stats.mode == AlgorithmMode::RestorationPhaseMode {
            "r"
        } else {
            " "
        };
        self.line(&format!(
            "{:4}{marker} {:14.7e} {:8.2e} {:8.2e} {:5.1} {:8.2e} {regularization} {:8.2e} {:8.2e} {:3}",
            stats.iter,
            stats.obj_value,
            stats.inf_pr,
            stats.inf_du,
            log10(stats.mu),
            stats.d_norm,
            stats.alpha_du,
            stats.alpha_pr,
            stats.ls_trials,
        ));
    }

    /// The log so far, or `None` when nothing was asked for.
    pub(crate) fn text(&self) -> Option<String> {
        (self.level > 0).then(|| {
            self.buffer
                .lock()
                .map(|buffer| buffer.text.clone())
                .unwrap_or_default()
        })
    }
}

/// Transparent POUNCE model decorator that applies Tellegen's
/// [`SolveControl`] (stop flag, deadline, observer) and the total iteration
/// budget from each intermediate callback made by the currently wired solve.
#[cfg(test)]
pub(crate) type IntermediateTestHook = Box<dyn FnMut(&IterStats)>;

pub(crate) struct CancellableNlTnlp {
    pub(crate) inner: NlTnlp,
    control: SolveControl,
    /// Iterations left across every solve this model is handed to: the base
    /// solve, POUNCE's own re-solves and each recovery attempt. `None` is no
    /// limit beyond the solver's per-solve `max_iter`.
    iterations_left: Option<usize>,
    budget_exhausted: bool,
    /// Why a solve on this model was stopped, once one was.
    stop_reason: Option<StopReason>,
    started: Instant,
    /// Iterations across every solve on this model.
    total_iterations: usize,
    /// Solves started on this model (the base solve is the first).
    solves: usize,
    last_event: Option<Instant>,
    /// Ask POUNCE for the live iterate at each callback and keep the last
    /// one, so a stopped solve can report where it was.
    track_point: bool,
    last_x: Option<Vec<f64>>,
    last_checkpoint: Option<Instant>,
    log: Option<SolverLog>,
    /// Column and row factors for POUNCE's `user-scaling`, in place of the
    /// inner model's.
    user_scaling: Option<(Vec<f64>, Vec<f64>)>,
    #[cfg(test)]
    pub(crate) on_intermediate: Option<IntermediateTestHook>,
}

impl CancellableNlTnlp {
    pub(crate) fn new(inner: NlTnlp, control: impl Into<SolveControl>) -> Self {
        Self {
            inner,
            control: control.into(),
            iterations_left: None,
            budget_exhausted: false,
            stop_reason: None,
            started: Instant::now(),
            total_iterations: 0,
            solves: 0,
            last_event: None,
            track_point: false,
            last_x: None,
            last_checkpoint: None,
            log: None,
            user_scaling: None,
            #[cfg(test)]
            on_intermediate: None,
        }
    }

    /// Answer POUNCE's scaling request with these column and row factors.
    /// They are read only under `nlp_scaling_method user-scaling`.
    #[cfg(feature = "mc-opf")]
    pub(crate) fn with_user_scaling(mut self, columns: Vec<f64>, rows: Vec<f64>) -> Self {
        self.user_scaling = Some((columns, rows));
        self
    }

    /// Stop every solve on this model once `budget` iterations have run in
    /// total. POUNCE applies `max_iter` to each solve separately, so without
    /// this a failing case runs the full count once per recovery attempt.
    pub(crate) fn with_iteration_budget(mut self, budget: usize) -> Self {
        self.iterations_left = Some(budget);
        self
    }

    /// Keep the last iterate of every solve (POUNCE materialises it before
    /// each callback, which costs a gradient and a Jacobian evaluation).
    pub(crate) fn with_point_tracking(mut self) -> Self {
        self.track_point = true;
        self
    }

    /// Write each phase and (at level 5 and above) each iteration to `log`.
    pub(crate) fn with_log(mut self, log: SolverLog) -> Self {
        self.log = Some(log);
        self
    }

    /// The last iterate a solve on this model reached, when point
    /// tracking is on.
    pub(crate) fn last_point(&self) -> Option<&[f64]> {
        self.last_x.as_deref()
    }

    /// Whether the total iteration budget stopped a solve.
    pub(crate) fn budget_exhausted(&self) -> bool {
        self.budget_exhausted || self.iterations_left == Some(0)
    }

    /// Why a solve on this model stopped early: the stop flag or observer,
    /// the deadline, or the iteration budget. `None` when nothing stopped it.
    pub(crate) fn stop_reason(&self) -> Option<StopReason> {
        self.stop_reason
            .or_else(|| self.control.should_stop())
            .or_else(|| {
                self.budget_exhausted()
                    .then_some(StopReason::IterationLimit)
            })
    }

    /// Iterations across every solve on this model.
    pub(crate) fn total_iterations(&self) -> usize {
        self.total_iterations
    }

    fn stopped(&self) -> bool {
        self.budget_exhausted || self.stop_reason.is_some() || self.control.stop_requested()
    }

    /// Record the first reason a solve stopped.
    fn stop_for(&mut self, reason: StopReason) {
        self.stop_reason.get_or_insert(reason);
    }
}

impl TNLP for CancellableNlTnlp {
    fn get_nlp_info(&mut self) -> Option<NlpInfo> {
        // POUNCE's ladder (0.13 through at least 0.15) continues to the next
        // rung even after a UserRequestedStop; it breaks only on a promoted
        // retry. Refuse its next initialization before it can rebuild or
        // evaluate the NLP; the caller maps the flag to cancellation. A spent
        // iteration budget refuses later attempts the same way.
        if self.stopped() {
            return None;
        }
        self.inner.get_nlp_info()
    }

    fn get_bounds_info(&mut self, bounds: BoundsInfo<'_>) -> bool {
        self.inner.get_bounds_info(bounds)
    }

    fn get_starting_point(&mut self, point: StartingPoint<'_>) -> bool {
        // POUNCE may ask for model dimensions again while finalizing an
        // accepted point. Block a fresh retry here, after finalization.
        if self.iterations_left == Some(0) {
            self.budget_exhausted = true;
            self.stop_for(StopReason::IterationLimit);
            return false;
        }
        if let Some(reason) = self.control.should_stop() {
            self.stop_for(reason);
            return false;
        }
        self.inner.get_starting_point(point)
    }

    fn eval_f(&mut self, x: &[Number], new_x: bool) -> Option<Number> {
        self.inner.eval_f(x, new_x)
    }

    fn eval_grad_f(&mut self, x: &[Number], new_x: bool, gradient: &mut [Number]) -> bool {
        self.inner.eval_grad_f(x, new_x, gradient)
    }

    fn eval_g(&mut self, x: &[Number], new_x: bool, constraints: &mut [Number]) -> bool {
        self.inner.eval_g(x, new_x, constraints)
    }

    fn eval_jac_g(
        &mut self,
        x: Option<&[Number]>,
        new_x: bool,
        request: SparsityRequest<'_>,
    ) -> bool {
        self.inner.eval_jac_g(x, new_x, request)
    }

    fn eval_h(
        &mut self,
        x: Option<&[Number]>,
        new_x: bool,
        objective_factor: Number,
        lambda: Option<&[Number]>,
        new_lambda: bool,
        request: SparsityRequest<'_>,
    ) -> bool {
        self.inner
            .eval_h(x, new_x, objective_factor, lambda, new_lambda, request)
    }

    fn finalize_solution(&mut self, solution: Solution<'_>, data: &IpoptData, cq: &IpoptCq) {
        self.inner.finalize_solution(solution, data, cq);
    }

    fn get_var_con_metadata(
        &mut self,
        variables: &mut MetaData,
        constraints: &mut MetaData,
    ) -> bool {
        self.inner.get_var_con_metadata(variables, constraints)
    }

    fn get_scaling_parameters(&mut self, request: ScalingRequest<'_>) -> bool {
        let Some((columns, rows)) = &self.user_scaling else {
            return self.inner.get_scaling_parameters(request);
        };
        if columns.len() != request.x_scaling.len() || rows.len() != request.g_scaling.len() {
            return false;
        }
        *request.obj_scaling = 1.0;
        request.x_scaling.copy_from_slice(columns);
        request.g_scaling.copy_from_slice(rows);
        request.g_scaling_given.fill(true);
        *request.use_x_scaling = true;
        *request.use_g_scaling = true;
        true
    }

    fn get_variables_linearity(&mut self, types: &mut [Linearity]) -> bool {
        self.inner.get_variables_linearity(types)
    }

    fn get_objective_variables_linearity(&mut self, types: &mut [Linearity]) -> bool {
        self.inner.get_objective_variables_linearity(types)
    }

    fn get_constraints_linearity(&mut self, types: &mut [Linearity]) -> bool {
        self.inner.get_constraints_linearity(types)
    }

    fn get_number_of_nonlinear_variables(&mut self) -> Index {
        self.inner.get_number_of_nonlinear_variables()
    }

    fn get_list_of_nonlinear_variables(&mut self, variables: &mut [Index]) -> bool {
        self.inner.get_list_of_nonlinear_variables(variables)
    }

    fn derivative_proofs(
        &mut self,
    ) -> pounce_rs::pounce_nlp::constant_derivatives::DerivativeProofs {
        self.inner.derivative_proofs()
    }

    fn hessian_from_algebra(&self) -> bool {
        self.inner.hessian_from_algebra()
    }

    fn intermediate_callback(
        &mut self,
        statistics: IterStats,
        data: &IpoptData,
        cq: &IpoptCq,
    ) -> bool {
        #[cfg(test)]
        if let Some(callback) = &mut self.on_intermediate {
            callback(&statistics);
        }
        // A fallback can reuse the TNLP without asking for a starting
        // point. Never replace the last permitted point with its initial
        // iterate, or deliver an extra progress event.
        if self.iterations_left == Some(0) {
            self.budget_exhausted = true;
            self.stop_for(StopReason::IterationLimit);
            return false;
        }
        if self.track_point && statistics.mode == AlgorithmMode::RegularMode {
            // The restoration phase solves another problem; keep only
            // iterates of this one.
            let n = self.inner.problem().n;
            if let Some(x) =
                with_current_user_iterate(|it| (it.x.len() == n).then(|| it.x.clone())).flatten()
            {
                self.last_x = Some(x);
            }
            if let Some(interval) = self.control.checkpoint_interval() {
                let now = Instant::now();
                let due = self
                    .last_checkpoint
                    .is_none_or(|last| now.duration_since(last) >= interval);
                if due && statistics.iter > 0 {
                    if let Some(x) = self.last_x.clone() {
                        self.last_checkpoint = Some(now);
                        let event = self.control.checkpoint(&x, self.total_iterations + 1);
                        if event.is_some_and(|event| self.control.emit(&event) == Flow::Stop) {
                            self.stop_for(StopReason::Requested);
                        }
                    }
                }
            }
        }
        // The callback also reports iteration zero of each solve, which is
        // the starting point and costs no step: a new solve begins.
        if statistics.iter == 0 {
            self.solves += 1;
            let label = || {
                if self.solves == 1 {
                    "base solve".to_owned()
                } else {
                    format!("recovery attempt {}", self.solves - 1)
                }
            };
            if let Some(log) = &self.log {
                log.line(&format!("{}:", label()));
                log.header();
                log.iteration(&statistics);
            }
            if self.control.has_observer() {
                let label = label();
                if self.control.emit(&SolveEvent::Phase { label }) == Flow::Stop {
                    self.stop_for(StopReason::Requested);
                }
            }
        } else {
            if let Some(log) = &self.log {
                log.iteration(&statistics);
            }
            self.total_iterations += 1;
            if let Some(left) = &mut self.iterations_left {
                // Let POUNCE test the last permitted step for convergence.
                *left -= 1;
            }
            // A checkpoint at this step may already have stopped the observer.
            if self.control.has_observer() && !self.stopped() {
                let now = Instant::now();
                let due = self
                    .last_event
                    .is_none_or(|last| now.duration_since(last) >= self.control.min_interval());
                if due {
                    self.last_event = Some(now);
                    let event = SolveEvent::Iteration {
                        iteration: self.total_iterations,
                        objective: statistics.obj_value,
                        primal_infeasibility: statistics.inf_pr,
                        dual_infeasibility: statistics.inf_du,
                        barrier: statistics.mu,
                        restoration: statistics.mode == AlgorithmMode::RestorationPhaseMode,
                        elapsed_s: now.duration_since(self.started).as_secs_f64(),
                    };
                    if self.control.emit(&event) == Flow::Stop {
                        self.stop_for(StopReason::Requested);
                    }
                }
            }
        }
        if let Some(reason) = self.control.should_stop() {
            self.stop_for(reason);
        }
        if self.stopped() {
            return false;
        }
        self.inner.intermediate_callback(statistics, data, cq)
    }

    fn wants_current_iterate(&self) -> bool {
        self.track_point || self.inner.wants_current_iterate()
    }

    fn finalize_metadata(&mut self, variables: &MetaData, constraints: &MetaData) {
        self.inner.finalize_metadata(variables, constraints);
    }

    fn is_presolve_wrapper(&self) -> bool {
        self.inner.is_presolve_wrapper()
    }

    fn scaling_factors(&self) -> Option<Vec<Number>> {
        self.inner.scaling_factors()
    }

    fn presolve_infeasibility_proof(
        &self,
    ) -> Option<pounce_rs::pounce_nlp::tnlp::InfeasibilityProof> {
        self.inner.presolve_infeasibility_proof()
    }
}
