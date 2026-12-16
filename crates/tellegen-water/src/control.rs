//! Controls shared with the electrical solver. Water checkpoints report
//! POUNCE diagnostics. Only completed simulation instants have physical
//! heads and flows checked against the hydraulic equations.

use crate::{Progress, ProgressSink, WaterFlowError};
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::rc::Rc;
#[cfg(feature = "pounce")]
use std::time::Duration;
use std::time::Instant;

// The unpublished water crate uses the same runtime definitions without
// linking the electrical solvers or their dependencies into its WASI module.
#[path = "../../tellegen/src/control/runtime.rs"]
#[cfg_attr(not(feature = "pounce"), allow(dead_code))]
mod runtime;
pub use runtime::{Flow, Observer, SolveControl, SolveEvent, StopReason};
use WaterStopped as StoppedSolve;
#[derive(Default)]
struct Driver {
    max_iterations: Option<usize>,
    started: Option<Instant>,
}

impl SolveControl {
    pub(crate) fn started_at(mut self, start: Instant) -> Self {
        self.driver.started = Some(start);
        self
    }

    /// Stop after this many POUNCE iterations across all stages, refits and
    /// simulation instants. Zero stops before the first solve.
    #[must_use]
    pub fn with_max_iterations(mut self, limit: usize) -> Self {
        self.driver.max_iterations = Some(limit);
        self
    }
}

/// Last available diagnostics. A checkpoint uses the reason a caller would
/// get by requesting a stop at that point.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct WaterStopped {
    pub reason: StopReason,
    /// POUNCE iterations across all stages and instants.
    pub iterations: usize,
    /// Latest finite POUNCE primal infeasibility on its scaled constraints.
    /// Absent before an iterate and for an entirely GGA or content run.
    pub max_violation: Option<f64>,
    /// Unknown without a decoded point and independent hydraulic checks.
    pub feasible: Option<bool>,
    pub elapsed_s: f64,
    pub phase: String,
    /// Always null. The driver does not expose a checked physical point at
    /// every callback. A simulation can return separate completed instants.
    pub response: (),
}

/// The ordinary result or a stop. Only simulations can carry a partial
/// result. The last instant in it is the last one the simulation completed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WaterOutcome<T> {
    Solved {
        result: T,
    },
    Stopped {
        stopped: WaterStopped,
        partial: Option<T>,
    },
}

impl<T> WaterOutcome<T> {
    pub(crate) fn map<U>(self, f: impl FnOnce(T) -> U) -> WaterOutcome<U> {
        match self {
            Self::Solved { result } => WaterOutcome::Solved { result: f(result) },
            Self::Stopped { stopped, partial } => WaterOutcome::Stopped {
                stopped,
                partial: partial.map(f),
            },
        }
    }
}

struct Session {
    control: SolveControl,
    phase: String,
    start: Instant,
    last_iteration: Option<Instant>,
    last_checkpoint: Option<Instant>,
    iterations: usize,
    violation: Option<f64>,
    stopped: Option<StopReason>,
}

impl Session {
    fn snapshot(&self, reason: StopReason) -> WaterStopped {
        WaterStopped {
            reason,
            iterations: self.iterations,
            max_violation: self.violation,
            feasible: None,
            elapsed_s: self.start.elapsed().as_secs_f64(),
            phase: self.phase.clone(),
            response: (),
        }
    }

    fn poll(&mut self) -> Flow {
        if self.stopped.is_none() {
            self.stopped = self.control.should_stop().or_else(|| {
                self.control
                    .driver
                    .max_iterations
                    .filter(|&limit| self.iterations >= limit)
                    .map(|_| StopReason::IterationLimit)
            });
        }
        if self.stopped.is_some() {
            Flow::Stop
        } else {
            Flow::Continue
        }
    }

    fn send(&mut self, event: &SolveEvent) {
        if self.control.emit(event) == Flow::Stop {
            self.stopped.get_or_insert(StopReason::Requested);
        }
    }

    fn start_phase(&mut self, label: String) {
        self.phase.clone_from(&label);
        self.send(&SolveEvent::Phase { label });
    }

    fn report(&mut self, progress: &Progress) -> Flow {
        if self.stopped.is_some() {
            return Flow::Stop;
        }
        match progress {
            Progress::Iteration {
                iteration,
                objective,
                primal_infeasibility,
                dual_infeasibility,
                barrier,
                restoration,
            } => {
                // Iteration zero evaluates the initial point of each stage.
                if *iteration > 0 {
                    self.iterations += 1;
                }
                if primal_infeasibility.is_finite() && *primal_infeasibility >= 0.0 {
                    self.violation = Some(*primal_infeasibility);
                }
                let now = Instant::now();
                if self.control.has_observer()
                    && self
                        .last_iteration
                        .is_none_or(|t| now.duration_since(t) >= self.control.min_interval())
                    && [objective, primal_infeasibility, dual_infeasibility, barrier]
                        .iter()
                        .all(|n| n.is_finite())
                {
                    self.last_iteration = Some(now);
                    self.send(&SolveEvent::Iteration {
                        iteration: self.iterations,
                        objective: *objective,
                        primal_infeasibility: *primal_infeasibility,
                        dual_infeasibility: *dual_infeasibility,
                        barrier: *barrier,
                        restoration: *restoration,
                        elapsed_s: self.start.elapsed().as_secs_f64(),
                    });
                }
                if self.stopped.is_none()
                    && self.control.checkpoint_interval().is_some_and(|interval| {
                        self.last_checkpoint
                            .is_none_or(|t| now.duration_since(t) >= interval)
                    })
                {
                    self.last_checkpoint = Some(now);
                    let point = Box::new(self.snapshot(StopReason::Requested));
                    self.send(&SolveEvent::Checkpoint { point });
                }
            }
            Progress::Phase(label) => self.start_phase(label.clone()),
            Progress::Refit { refit } => self.start_phase(format!("Efficiency refit {refit}")),
            Progress::Layout { .. } | Progress::Instant { .. } => {}
        }
        self.poll()
    }
}

/// A single session through model clones, retries, refits and instants.
/// The existing sink can carry the simulation's layouts and full states.
#[derive(Clone)]
pub(crate) struct Monitor {
    sink: Option<ProgressSink>,
    session: Option<Rc<RefCell<Session>>>,
    legacy_stopped: Rc<std::cell::Cell<bool>>,
}

impl Monitor {
    pub(crate) fn legacy(sink: &ProgressSink) -> Self {
        Self {
            sink: Some(sink.clone()),
            session: None,
            legacy_stopped: Rc::default(),
        }
    }

    pub(crate) fn report(&self, progress: &Progress) -> Flow {
        if self.legacy_stopped.get()
            || self
                .session
                .as_ref()
                .is_some_and(|s| s.borrow().stopped.is_some())
        {
            return Flow::Stop;
        }
        if let Some(sink) = &self.sink {
            if (sink.borrow_mut())(progress) == Flow::Stop {
                self.legacy_stopped.set(true);
                if let Some(session) = &self.session {
                    session
                        .borrow_mut()
                        .stopped
                        .get_or_insert(StopReason::Requested);
                }
                return Flow::Stop;
            }
        }
        self.session
            .as_ref()
            .map_or(Flow::Continue, |s| s.borrow_mut().report(progress))
    }

    pub(crate) fn streams_steps(&self) -> bool {
        self.sink.is_some()
    }

    pub(crate) fn start_instant(&self, t: u64) -> Flow {
        if self.stopped() {
            return Flow::Stop;
        }
        self.session.as_ref().map_or(Flow::Continue, |s| {
            s.borrow_mut()
                .report(&Progress::Phase(format!("Hydraulic instant at {t} s")))
        })
    }

    pub(crate) fn stopped(&self) -> bool {
        self.legacy_stopped.get()
            || self
                .session
                .as_ref()
                .is_some_and(|s| s.borrow_mut().poll() == Flow::Stop)
    }

    #[cfg(feature = "pounce")]
    pub(crate) fn remaining(&self) -> Option<Duration> {
        self.session.as_ref()?.borrow().control.remaining()
    }

    #[cfg(feature = "pounce")]
    pub(crate) fn limited(&self, reason: StopReason) -> bool {
        if let Some(s) = &self.session {
            s.borrow_mut().stopped.get_or_insert(reason);
            true
        } else {
            false
        }
    }
}

pub(crate) fn controlled<T>(
    control: SolveControl,
    sink: Option<&ProgressSink>,
    phase: &str,
    keep_partial: bool,
    run: impl FnOnce(&Monitor) -> Result<T, WaterFlowError>,
) -> Result<WaterOutcome<T>, WaterFlowError> {
    let session = Rc::new(RefCell::new(Session {
        start: control.driver.started.unwrap_or_else(Instant::now),
        control,
        phase: phase.into(),
        last_iteration: None,
        last_checkpoint: None,
        iterations: 0,
        violation: None,
        stopped: None,
    }));
    let monitor = Monitor {
        sink: sink.cloned(),
        session: Some(session.clone()),
        legacy_stopped: Rc::default(),
    };
    let result = if monitor.stopped() {
        Err(WaterFlowError::Stopped)
    } else {
        run(&monitor)
    };
    let mut state = session.borrow_mut();
    if matches!(result, Err(WaterFlowError::Stopped)) {
        state.stopped.get_or_insert(StopReason::Requested);
    }
    state.poll();
    if let Some(reason) = state.stopped {
        Ok(WaterOutcome::Stopped {
            stopped: state.snapshot(reason),
            partial: if keep_partial { result.ok() } else { None },
        })
    } else {
        result.map(|result| WaterOutcome::Solved { result })
    }
}
