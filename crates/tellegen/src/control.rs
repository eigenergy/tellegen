//! How a caller watches and stops a solve on POUNCE: a stop flag any thread
//! may set, an optional deadline, and an optional observer that receives
//! progress events on the solver's thread and may itself ask to stop.
//!
//! The solve polls all three once per interior point iteration, through
//! POUNCE's intermediate callback, across the base solve and every recovery
//! attempt. A stopped solve reports why it stopped ([`StopReason`]) and the
//! last point it reached (see [`crate::StoppedSolve`]).
//!
//! Iteration events are throttled to [`SolveControl::min_interval`] (a tenth
//! of a second unless changed), so a fast solve costs its observer almost
//! nothing; phase events are always delivered.

use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// One progress report from a running solve.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "event", rename_all = "snake_case")]
#[non_exhaustive]
pub enum SolveEvent {
    /// A phase begins: the base solve, or a recovery attempt after it.
    Phase {
        /// What the phase is, in words.
        label: String,
    },
    /// One interior point iteration.
    Iteration {
        /// Iterations so far in this solve, every phase included.
        iteration: usize,
        /// The objective at the iterate, in the solver's scaling.
        objective: f64,
        /// The largest constraint violation (POUNCE's `inf_pr`).
        primal_infeasibility: f64,
        /// The dual infeasibility (POUNCE's `inf_du`).
        dual_infeasibility: f64,
        /// The barrier parameter μ.
        barrier: f64,
        /// POUNCE is in its feasibility restoration phase.
        restoration: bool,
        /// Seconds since the solve started.
        elapsed_s: f64,
    },
    /// The point the solve has reached (see
    /// [`SolveControl::with_checkpoints`]). Not a solution. Its response is
    /// compact: voltages, dispatch and the residual summary, without flows,
    /// injections, line states or prices; a stopped solve's final report
    /// carries those.
    Checkpoint { point: Box<crate::StoppedSolve> },
}

/// The observer's answer: go on, or stop the solve at this iteration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flow {
    Continue,
    Stop,
}

/// Why a solve stopped before it converged.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum StopReason {
    /// The stop flag was set or the observer asked to stop.
    Requested,
    /// The deadline passed.
    TimeLimit,
    /// The iteration limit, across the base solve and its recovery attempts,
    /// ran out.
    IterationLimit,
}

impl StopReason {
    /// The reason in words, for messages.
    pub fn describe(self) -> &'static str {
        match self {
            Self::Requested => "stopped on request",
            Self::TimeLimit => "stopped at its time limit",
            Self::IterationLimit => "stopped at its iteration limit",
        }
    }
}

/// How accurate an accepted AC OPF point must be. Each level sets the
/// solver's tolerances and the independent check every accepted point
/// passes; an explicit tolerance in [`SolverSettings`] overrides the level's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Accuracy {
    /// Every bus balanced to 1e-6 per unit (0.0001 MW and Mvar at a 100 MVA
    /// base), the solver at `tol` 1e-8.
    #[default]
    Standard,
    /// Every bus balanced to 1e-8 per unit (0.000001 MW and Mvar at a 100
    /// MVA base), the solver at `tol` 1e-10. Takes a few more iterations, and
    /// a badly conditioned case may fail where Standard succeeds.
    Tight,
}

impl Accuracy {
    /// The largest bus power mismatch the independent check accepts, per
    /// unit of the case's base.
    pub fn mismatch_pu(self) -> f64 {
        match self {
            Self::Standard => 1e-6,
            Self::Tight => 1e-8,
        }
    }
}

/// One raw POUNCE option value: a number or a word.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(untagged)]
pub enum PounceValue {
    Number(f64),
    Word(String),
}

impl PounceValue {
    /// The value as POUNCE's options file spells it.
    pub fn spelled(&self) -> String {
        match self {
            // An integral value in range reads as an integer, so it also
            // fills an integer option.
            Self::Number(v) if v.fract() == 0.0 && v.abs() < 1e15 => format!("{}", *v as i64),
            Self::Number(v) => format!("{v:e}"),
            Self::Word(word) => word.clone(),
        }
    }
}

/// The raw POUNCE options a request may set (`solver.pounce_options`). They
/// tune the interior point method's starting point, bounds and acceptance;
/// none changes the model, the Hessian, the barrier strategy, the scaling or
/// the linear solver, which stay the engine's.
pub const POUNCE_OPTION_ALLOWLIST: [&str; 21] = [
    "acceptable_compl_inf_tol",
    "acceptable_constr_viol_tol",
    "acceptable_dual_inf_tol",
    "acceptable_iter",
    "acceptable_obj_change_tol",
    "bound_frac",
    "bound_mult_init_val",
    "bound_push",
    "bound_relax_factor",
    "compl_inf_tol",
    "constr_mult_init_max",
    "dual_inf_tol",
    "expect_infeasible_problem",
    "honor_original_bounds",
    "kappa_d",
    "max_soc",
    "recalc_y",
    "required_infeasibility_reduction",
    "slack_bound_frac",
    "slack_bound_push",
    "watchdog_shortened_iter_trigger",
];

/// The most detailed solver log: every iteration and every phase.
pub const MAX_PRINT_LEVEL: u8 = 12;

/// A caller's limits and tolerances for a nonlinear solve (AC OPF). Every
/// field is optional; an omitted one keeps the engine's default.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct SolverSettings {
    /// Stop after this many seconds (wall clock), keeping the last point.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_limit_s: Option<f64>,
    /// Stop after this many interior point iterations in total, across the
    /// base solve and every recovery attempt (default 2000; at most
    /// 2147483647). Each solve alone runs at most 1000, so recovery attempts
    /// still follow a base solve that runs out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_iterations: Option<u32>,
    /// How accurate an accepted point must be (default `standard`). The
    /// tolerances below override the level's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accuracy: Option<Accuracy>,
    /// The convergence tolerance on the scaled problem (POUNCE's `tol`,
    /// default 1e-8).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tolerance: Option<f64>,
    /// The largest constraint violation accepted, per unit (POUNCE's
    /// `constr_viol_tol`, default 1e-8). The independent check of the
    /// answer uses the larger of this and the accuracy's mismatch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub constraint_tolerance: Option<f64>,
    /// The tolerance a solve that cannot reach `tolerance` may stop at
    /// (POUNCE's `acceptable_tol`, default 1e-7).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub acceptable_tolerance: Option<f64>,
    /// Re-solve along other trajectories when the first solve fails
    /// (default true). Off, a failed base solve is the answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recovery: Option<bool>,
    /// Threads for the sparse factorisation. `1` keeps every factorisation
    /// on the solving thread; omitted, the linear solver hands large ones to
    /// a pool over the machine's cores. The triangular solves of a large
    /// factor may still use that pool. POUNCE has no option to size it, so
    /// other counts are refused (the `RAYON_NUM_THREADS` environment
    /// variable sizes it for a whole process).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub threads: Option<u32>,
    /// Capture a solver log in the response's `solver_log` (default 0, none;
    /// at most 12). 1 to 4 record each phase, every recovery attempt and the
    /// verdict; 5 and above add one line per iteration.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub print_level: Option<u8>,
    /// Raw POUNCE options, by name, from [`POUNCE_OPTION_ALLOWLIST`]. They
    /// are applied after every other setting and echoed in the response's
    /// `pounce_options`.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub pounce_options: std::collections::BTreeMap<String, PounceValue>,
}

impl SolverSettings {
    /// Every given value usable: tolerances and the time limit finite and
    /// positive, counts in range, raw options allowed and spelled as one
    /// word. POUNCE checks each raw option's type and range when it reads
    /// them.
    pub fn validate(&self) -> Result<(), String> {
        let positive = |name: &str, value: Option<f64>| match value {
            Some(v) if !(v.is_finite() && v > 0.0) => {
                Err(format!("solver.{name} must be a positive number, not {v}"))
            }
            _ => Ok(()),
        };
        positive("time_limit_s", self.time_limit_s)?;
        positive("tolerance", self.tolerance)?;
        positive("constraint_tolerance", self.constraint_tolerance)?;
        positive("acceptable_tolerance", self.acceptable_tolerance)?;
        match self.max_iterations {
            Some(0) => return Err("solver.max_iterations must be at least 1".into()),
            // POUNCE's integer options are 32-bit.
            Some(n) if n > i32::MAX as u32 => {
                return Err(format!(
                    "solver.max_iterations must be at most {}",
                    i32::MAX
                ))
            }
            _ => {}
        }
        match self.threads {
            None | Some(1) => {}
            Some(n) => {
                return Err(format!(
                    "solver.threads must be 1 (serial factorisation) or omitted, not {n}; \
                     POUNCE has no option to size its thread pool"
                ))
            }
        }
        if let Some(level) = self.print_level {
            if level > MAX_PRINT_LEVEL {
                return Err(format!(
                    "solver.print_level must be at most {MAX_PRINT_LEVEL}, not {level}"
                ));
            }
        }
        for (name, value) in &self.pounce_options {
            if !POUNCE_OPTION_ALLOWLIST.contains(&name.as_str()) {
                return Err(format!(
                    "solver.pounce_options.{name} is not an option a request may set; \
                     allowed: {}",
                    POUNCE_OPTION_ALLOWLIST.join(", ")
                ));
            }
            let fine = match value {
                PounceValue::Number(v) => v.is_finite(),
                PounceValue::Word(word) => {
                    !word.is_empty()
                        && word
                            .chars()
                            .all(|c| c.is_ascii_alphanumeric() || "_.+-".contains(c))
                }
            };
            if !fine {
                return Err(format!(
                    "solver.pounce_options.{name} must be a finite number or one word"
                ));
            }
        }
        Ok(())
    }

    /// Whether every field is omitted.
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// The raw options as POUNCE reads them, for the response's provenance.
    pub fn pounce_options_spelled(&self) -> std::collections::BTreeMap<String, String> {
        self.pounce_options
            .iter()
            .map(|(name, value)| (name.clone(), value.spelled()))
            .collect()
    }
}

/// An observer of a solve's progress. It runs on the solver's thread.
pub type Observer = Box<dyn FnMut(&SolveEvent) -> Flow + Send>;

/// What a caller hands a solve to watch and stop it. The default watches
/// nothing and never stops.
#[derive(Default)]
pub struct SolveControl {
    stop: Option<Arc<AtomicBool>>,
    deadline: Option<Instant>,
    observer: Option<Observer>,
    min_interval: Option<Duration>,
    checkpoint_interval: Option<Duration>,
    checkpointer: Option<Checkpointer>,
}

/// Turns the solver's current point and iteration count into a checkpoint
/// event; installed by the solve, which knows how to read the point.
pub(crate) type Checkpointer = Box<dyn FnMut(&[f64], usize) -> Option<SolveEvent> + Send>;

impl std::fmt::Debug for SolveControl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SolveControl")
            .field("stop", &self.stop)
            .field("deadline", &self.deadline)
            .field("observer", &self.observer.is_some())
            .field("min_interval", &self.min_interval)
            .field("checkpoint_interval", &self.checkpoint_interval)
            .finish()
    }
}

impl From<Option<Arc<AtomicBool>>> for SolveControl {
    fn from(stop: Option<Arc<AtomicBool>>) -> Self {
        Self {
            stop,
            ..Self::default()
        }
    }
}

impl SolveControl {
    /// Watch nothing and never stop.
    pub fn new() -> Self {
        Self::default()
    }

    /// Stop once `flag` is set, from any thread.
    pub fn with_stop(mut self, flag: Arc<AtomicBool>) -> Self {
        self.stop = Some(flag);
        self
    }

    /// Stop once `deadline` has passed.
    pub fn with_deadline(mut self, deadline: Instant) -> Self {
        self.deadline = Some(deadline);
        self
    }

    /// Stop `limit` after now (the earlier of this and any deadline set).
    pub fn with_time_limit(self, limit: Duration) -> Self {
        // A limit past what the clock can represent is no limit.
        let Some(deadline) = Instant::now().checked_add(limit) else {
            return self;
        };
        match self.deadline {
            Some(earlier) if earlier <= deadline => self,
            _ => self.with_deadline(deadline),
        }
    }

    /// Send progress events to `observer`; its [`Flow::Stop`] stops the solve.
    pub fn with_observer(
        mut self,
        observer: impl FnMut(&SolveEvent) -> Flow + Send + 'static,
    ) -> Self {
        self.observer = Some(Box::new(observer));
        self
    }

    /// The least time between two iteration events (default 0.1 s; zero
    /// sends every iteration).
    pub fn with_min_interval(mut self, interval: Duration) -> Self {
        self.min_interval = Some(interval);
        self
    }

    /// Send the observer a [`SolveEvent::Checkpoint`] with the point the
    /// solve has reached at most once per `interval` (AC OPF), so a caller
    /// that can only end a solve abruptly (a terminated browser worker) still
    /// has a recent point.
    pub fn with_checkpoints(mut self, interval: Duration) -> Self {
        self.checkpoint_interval = Some(interval);
        self
    }

    /// The least time between two checkpoints, when asked for.
    pub fn checkpoint_interval(&self) -> Option<Duration> {
        self.checkpoint_interval.filter(|_| self.observer.is_some())
    }

    #[cfg_attr(not(feature = "acopf"), allow(dead_code))]
    pub(crate) fn set_checkpointer(&mut self, checkpointer: Checkpointer) {
        self.checkpointer = Some(checkpointer);
    }

    /// A checkpoint event for `x`, when a checkpointer is installed.
    #[cfg_attr(not(feature = "acopf"), allow(dead_code))]
    pub(crate) fn checkpoint(&mut self, x: &[f64], iterations: usize) -> Option<SolveEvent> {
        self.checkpointer
            .as_mut()
            .and_then(|make| make(x, iterations))
    }

    /// The least time between two iteration events.
    pub fn min_interval(&self) -> Duration {
        self.min_interval.unwrap_or(Duration::from_millis(100))
    }

    /// Whether the stop flag is set.
    pub fn stop_requested(&self) -> bool {
        self.stop
            .as_ref()
            .is_some_and(|flag| flag.load(Ordering::Relaxed))
    }

    /// Why the solve should stop now, if it should: the flag, then the
    /// deadline.
    #[cfg_attr(not(feature = "acopf"), allow(dead_code))]
    pub(crate) fn should_stop(&self) -> Option<StopReason> {
        if self.stop_requested() {
            return Some(StopReason::Requested);
        }
        if self.deadline.is_some_and(|d| Instant::now() >= d) {
            return Some(StopReason::TimeLimit);
        }
        None
    }

    /// Deliver `event` to the observer; whether it asked to stop.
    #[cfg_attr(not(feature = "acopf"), allow(dead_code))]
    pub(crate) fn emit(&mut self, event: &SolveEvent) -> Flow {
        match &mut self.observer {
            Some(observer) => observer(event),
            None => Flow::Continue,
        }
    }

    #[cfg_attr(not(feature = "acopf"), allow(dead_code))]
    pub(crate) fn has_observer(&self) -> bool {
        self.observer.is_some()
    }

    /// The shared stop flag, for code that only polls a flag.
    pub(crate) fn stop_flag(&self) -> Option<Arc<AtomicBool>> {
        self.stop.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_flag_wins_over_the_deadline_and_both_report_their_reason() {
        let flag = Arc::new(AtomicBool::new(false));
        let past = Instant::now() - Duration::from_secs(1);
        let control = SolveControl::new()
            .with_stop(flag.clone())
            .with_deadline(past);
        assert_eq!(control.should_stop(), Some(StopReason::TimeLimit));
        flag.store(true, Ordering::Relaxed);
        assert_eq!(control.should_stop(), Some(StopReason::Requested));
        assert_eq!(SolveControl::new().should_stop(), None);
    }

    #[test]
    fn a_time_limit_keeps_an_earlier_deadline() {
        let soon = Instant::now() + Duration::from_secs(1);
        let control = SolveControl::new()
            .with_deadline(soon)
            .with_time_limit(Duration::from_secs(60));
        assert_eq!(control.deadline, Some(soon));
    }

    #[test]
    fn settings_refuse_unusable_values() {
        assert!(SolverSettings::default().validate().is_ok());
        let bad = [
            SolverSettings {
                time_limit_s: Some(0.0),
                ..Default::default()
            },
            SolverSettings {
                tolerance: Some(f64::NAN),
                ..Default::default()
            },
            SolverSettings {
                constraint_tolerance: Some(-1.0),
                ..Default::default()
            },
            SolverSettings {
                max_iterations: Some(0),
                ..Default::default()
            },
        ];
        for settings in bad {
            assert!(settings.validate().is_err(), "{settings:?}");
        }
    }

    #[test]
    fn events_serialize_with_their_kind() {
        let event = SolveEvent::Phase {
            label: "base solve".into(),
        };
        assert_eq!(
            serde_json::to_value(&event).unwrap(),
            serde_json::json!({"event": "phase", "label": "base solve"})
        );
    }
}
