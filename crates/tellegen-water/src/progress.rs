//! Progress reports from long solves, and the caller's say in stopping.
//!
//! No solve here limits its own running time: POUNCE runs without an
//! iteration cap unless one is asked for, and a simulation takes as many
//! instants as its duration needs. A caller who wants to watch or stop a
//! solve passes a [`ProgressSink`]; every report goes to it, and returning
//! [`Flow::Stop`] ends the solve at the next report (a simulation then
//! returns the instants it has finished).

use std::cell::RefCell;
use std::rc::Rc;

use serde::{Deserialize, Serialize};

use crate::simulation::{SimulationStep, StepSolver};

/// One progress report.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub enum Progress {
    /// A phase begins: a formulation's solve, an MPCC stage (as POUNCE's
    /// driver reports it), a refit.
    Phase(String),
    /// One interior point iteration of POUNCE. `iteration` counts within
    /// the current phase.
    Iteration {
        iteration: i64,
        objective: f64,
        primal_infeasibility: f64,
        dual_infeasibility: f64,
        /// The barrier parameter μ.
        barrier: f64,
        /// POUNCE is in its feasibility restoration phase.
        restoration: bool,
    },
    /// A refit of the curve-based pump power around the last solve's
    /// operating point begins (see `EfficiencyModel`).
    Refit { refit: usize },
    /// A simulation is about to solve its first instant: the node and link
    /// order of every [`SimulationStep`] it will report and return.
    Layout {
        nodes: Vec<String>,
        links: Vec<String>,
    },
    /// A simulation finished an instant.
    Instant {
        time: u64,
        duration: u64,
        solver: StepSolver,
        /// Control and tank events so far.
        events: usize,
        /// The instant's state, as the result will hold it, so a watcher can
        /// show a run as it goes and keep what it saw if it stops the run
        /// some other way (a browser terminating the worker).
        step: Box<SimulationStep>,
    },
}

/// Whether a solve goes on after a report.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum Flow {
    Continue,
    Stop,
}

/// Where progress goes. Shared and single-threaded, as a browser worker is.
pub type ProgressSink = Rc<RefCell<dyn FnMut(&Progress) -> Flow>>;

/// Report `p`; `Flow::Continue` without a sink.
pub(crate) fn emit(sink: Option<&ProgressSink>, p: &Progress) -> Flow {
    sink.map_or(Flow::Continue, |s| (s.borrow_mut())(p))
}
