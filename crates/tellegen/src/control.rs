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
#[cfg(feature = "ots")]
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// One progress report from a running solve.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "event", rename_all = "snake_case")]
#[non_exhaustive]
pub enum SolveEvent {
    /// A new solve or recovery attempt has started. A switching search
    /// also emits this event for each topology.
    Phase {
        /// What the phase is, in words.
        label: String,
    },
    /// One interior point iteration.
    Iteration {
        /// Iterations so far in this solve, every phase included. In a
        /// switching search, within the current topology's solve.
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
        /// Seconds since the solve (or switching search) started.
        elapsed_s: f64,
    },
    /// The point the solve has reached (see
    /// [`SolveControl::with_checkpoints`]). Not a solution. Its response is
    /// compact: voltages, dispatch and the residual summary, without flows,
    /// injections or prices. A stopped solve's final report also includes
    /// flows and injections.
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

/// A caller's limits and tolerances for a nonlinear solve (AC OPF,
/// multiconductor OPF, and the AC dispatches of a switching search). Every
/// field is optional; an omitted one keeps the engine's default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct SolverSettings {
    /// Stop after this many seconds (wall clock), keeping the last point.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(extend("exclusiveMinimum" = 0)))]
    pub time_limit_s: Option<f64>,
    /// Total interior point iterations across all attempts, up to 2147483647.
    /// AC OPF allows 2000 by default and at most 1000 per attempt. Each AC
    /// switching dispatch gets its own budget. Multiconductor OPF defaults
    /// to the budget in McOpfOptions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(range(min = 1, max = 2147483647)))]
    pub max_iterations: Option<u32>,
    /// The convergence tolerance on the scaled problem (POUNCE's `tol`,
    /// default 1e-8 for AC OPF and 1e-9 for multiconductor OPF).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(extend("exclusiveMinimum" = 0)))]
    pub tolerance: Option<f64>,
    /// POUNCE's `constr_viol_tol` in per unit (default 1e-8 for AC OPF
    /// and 1e-9 for multiconductor OPF). AC OPF checks the answer at the
    /// larger of this and 1e-6. Switching keeps its independent 1e-6 check
    /// and multiconductor OPF uses McOpfOptions.acceptance_tolerance.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(extend("exclusiveMinimum" = 0)))]
    pub constraint_tolerance: Option<f64>,
    /// The tolerance a solve that cannot reach `tolerance` may stop at
    /// (POUNCE's `acceptable_tol`, default 1e-7 for AC OPF and 1e-8 for
    /// multiconductor OPF).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(extend("exclusiveMinimum" = 0)))]
    pub acceptable_tolerance: Option<f64>,
}

impl SolverSettings {
    /// Every given value finite and positive.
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
        Ok(())
    }

    /// Whether every field is omitted.
    pub fn is_default(&self) -> bool {
        *self == Self::default()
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

    /// Start the wall clock once. Inner solves inherit the resulting deadline.
    #[cfg(any(feature = "mc-opf", feature = "ots"))]
    pub(crate) fn apply_time_limit(
        mut self,
        mut settings: SolverSettings,
    ) -> (Self, SolverSettings) {
        if let Some(limit) = settings
            .time_limit_s
            .take()
            .and_then(|s| Duration::try_from_secs_f64(s).ok())
        {
            self = self.with_time_limit(limit);
        }
        (self, settings)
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

    /// Seconds left for the nonlinear solver, including all its recovery attempts.
    #[cfg(feature = "acopf")]
    pub(crate) fn remaining(&self) -> Option<Duration> {
        self.deadline
            .map(|deadline| deadline.saturating_duration_since(Instant::now()))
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

    /// Share the observer, flag and deadline across a sequence of dispatches.
    #[cfg(feature = "ots")]
    pub(crate) fn into_shared(self) -> Arc<SharedControl> {
        Arc::new(SharedControl {
            inner: Mutex::new(self),
            observer_stopped: AtomicBool::new(false),
            started: Instant::now(),
        })
    }
}

#[cfg(feature = "ots")]
pub(crate) struct SharedControl {
    inner: Mutex<SolveControl>,
    observer_stopped: AtomicBool,
    started: Instant,
}

#[cfg(feature = "ots")]
impl SharedControl {
    fn control(&self) -> MutexGuard<'_, SolveControl> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn should_stop(&self) -> Option<StopReason> {
        if self.observer_stopped.load(Ordering::Relaxed) {
            Some(StopReason::Requested)
        } else {
            self.control().should_stop()
        }
    }

    pub(crate) fn emit(&self, event: &SolveEvent) -> Flow {
        let flow = self.control().emit(event);
        if flow == Flow::Stop {
            self.observer_stopped.store(true, Ordering::Relaxed);
        }
        flow
    }

    /// Iterations count within each solve and elapsed time spans the sequence.
    pub(crate) fn child(self: &Arc<Self>, prefix: &str) -> SolveControl {
        let parent = self.control();
        let child = SolveControl {
            stop: parent.stop_flag(),
            deadline: parent.deadline,
            min_interval: parent.min_interval,
            ..SolveControl::default()
        };
        if !parent.has_observer() {
            return child;
        }
        let sequence = Arc::clone(self);
        let prefix = prefix.to_owned();
        child.with_observer(move |event| {
            let mut event = event.clone();
            match &mut event {
                SolveEvent::Phase { label } => *label = format!("{prefix}: {label}"),
                SolveEvent::Iteration { elapsed_s, .. } => {
                    *elapsed_s = sequence.started.elapsed().as_secs_f64()
                }
                _ => {}
            }
            sequence.emit(&event)
        })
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
