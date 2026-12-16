//! Shared progress, deadlines and interruption. Each host supplies its own
//! stopped report and small amount of solver-specific state. The water crate
//! compiles this source directly so neither engine depends on the other.
use super::StoppedSolve;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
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
    Checkpoint { point: Box<StoppedSolve> },
}

/// The observer's answer: go on, or stop the solve at this iteration.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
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

/// An observer of a solve's progress. It runs on the solver's thread.
pub type Observer = Box<dyn FnMut(&SolveEvent) -> Flow + Send>;

/// What a caller hands a solve to watch and stop it. The default watches
/// nothing and never stops.
#[derive(Default)]
pub struct SolveControl {
    pub(super) stop: Option<Arc<AtomicBool>>,
    pub(super) deadline: Option<Instant>,
    pub(super) observer: Option<Observer>,
    pub(super) min_interval: Option<Duration>,
    pub(super) checkpoint_interval: Option<Duration>,
    pub(super) driver: super::Driver,
}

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
    /// solve has reached at most once per `interval`, so a caller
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
    pub(crate) fn remaining(&self) -> Option<Duration> {
        self.deadline
            .map(|deadline| deadline.saturating_duration_since(Instant::now()))
    }

    /// Why the solve should stop now, if it should: the flag, then the
    /// deadline.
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
    pub(crate) fn emit(&mut self, event: &SolveEvent) -> Flow {
        match &mut self.observer {
            Some(observer) => observer(event),
            None => Flow::Continue,
        }
    }

    pub(crate) fn has_observer(&self) -> bool {
        self.observer.is_some()
    }
}
