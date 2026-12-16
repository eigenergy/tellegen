//! Extended period simulation: EPANET's stepping, one hydraulic solve per
//! instant.
//!
//! At each instant the simulator
//!
//! 1. applies the `[CONTROLS]` due: `AT TIME` and `AT CLOCKTIME` controls at
//!    their time, tank level controls against the levels the instant
//!    starts with;
//! 2. builds the snapshot under the current operating state and solves it
//!    with GGA (EPANET's own method, warm-started from the previous
//!    instant's flows), falling back to the content model and then to NC
//!    where GGA does not converge;
//! 3. applies junction pressure controls against that solution, and closes
//!    the links that feed a full tank or drain an empty one, re-solving
//!    until nothing changes.
//!
//! The next instant is the earliest of the next hydraulic time step, the
//! next pattern time step, the next timed control, and the time a tank
//! reaches a control level, its maximum, or its minimum at its current net
//! inflow, rounded to the nearest second (EPANET's tank and control time
//! steps; a level counts only for a control the tank is moving towards and
//! that would change its link). Tank heads then advance by
//! `A Δh = Δt · inflow`, so a level control acts when its tank reaches the
//! level, not at the next whole step.
//!
//! What differs from EPANET: `[RULES]` are not applied (the result notes
//! them); a closed tank inlet reopens at the next instant rather than when
//! EPANET's status checks would reopen it; Darcy-Weisbach friction factors
//! are fixed per pipe (see [`ResistanceOptions`]); and a pump's speed in
//! EPANET's `[STATUS]` acts as the status of a running pump.

use powerio_water::controls::{Control, ControlCondition};
use powerio_water::hydraulics::{
    HydraulicSnapshot, HydraulicTank, LinkLaw, NodeKind, OperatingState, ResistanceOptions,
};
use powerio_water::model::{LinkStatus, StatusOverride, Unbalanced};
use powerio_water::WaterNetwork;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

use crate::content::{solve_water_flow, WaterFlowError, WaterFlowOptions};
use crate::control::{controlled, Monitor, SolveControl, WaterOutcome};
use crate::gga::GgaOptions;
use crate::nonconvex::{flow_with_monitor, solve_water_flow_nlp, NlpFormulation, WaterNlpOptions};
use crate::progress::{emit, Flow, Progress, ProgressSink};
use crate::residuals::HydraulicResiduals;

/// Options for [`simulate`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(default)]
pub struct SimulationOptions {
    pub resistance: ResistanceOptions,
    /// Seconds to simulate; the network's duration when `None`.
    pub duration: Option<u64>,
    /// Instants at most (time steps, control events, and tank events);
    /// `None` (the default) takes as many as the duration needs.
    pub max_steps: Option<usize>,
    pub content: WaterFlowOptions,
    pub nlp: WaterNlpOptions,
    pub gga: GgaOptions,
    /// How each instant is solved.
    pub method: InstantMethod,
}

/// How a simulation solves each instant.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum InstantMethod {
    /// GGA, falling back to the content model and then NC where it fails.
    #[default]
    Automatic,
    /// GGA alone; an instant it cannot solve fails the simulation.
    Gga,
    /// The content model alone (no active control valves).
    Content,
    /// NC on POUNCE alone.
    Nc,
}

/// Which solver produced an instant's state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum StepSolver {
    /// The global gradient algorithm with EPANET's status logic.
    Gga,
    /// The content model on Clarabel, Newton-polished.
    Content,
    /// NC on POUNCE.
    Nc,
}

/// The hydraulic state at one instant.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct SimulationStep {
    /// Seconds since the start.
    pub time: u64,
    /// Flow on each snapshot link, m³/s.
    pub flows: Vec<f64>,
    /// Head at each snapshot node, m (tanks at their level at this instant).
    pub heads: Vec<f64>,
    /// Sorted node indices with no hydraulic reference. Ignore the stored
    /// head at these positions when reading pressure or applying controls.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub undefined_heads: Vec<usize>,
    /// Emitter outflow at each node, m³/s.
    pub emitter_flows: Vec<f64>,
    pub solver: StepSolver,
    pub residuals: HydraulicResiduals,
    /// Links closed for this instant because they fed a full tank or drew
    /// from an empty one.
    pub tank_closed: Vec<String>,
}

/// Something that changed the network's operation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub enum SimulationEvent {
    /// Control `index` (in `[CONTROLS]` order) set `link` to `action`.
    Control {
        time: u64,
        index: usize,
        link: String,
        action: StatusOverride,
    },
    /// A tank at its maximum (`full`) or minimum level closed these links.
    TankLimit {
        time: u64,
        tank: String,
        full: bool,
        links: Vec<String>,
    },
}

/// An extended period simulation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Simulation {
    /// Node IDs in the order of every step's `heads`.
    pub nodes: Vec<String>,
    /// Link IDs in the order of every step's `flows`.
    pub links: Vec<String>,
    pub steps: Vec<SimulationStep>,
    pub events: Vec<SimulationEvent>,
    /// Largest volume by which a tank limit set a level, m³: as in EPANET,
    /// a tank within a second of its maximum or minimum is set to it, and a
    /// step that would carry it past a limit ends there (the excess
    /// spills).
    pub max_tank_residual: f64,
    /// What the simulation left out (rules, for one).
    pub notes: Vec<String>,
    /// A progress sink stopped the simulation; `steps` ends at the last
    /// instant finished.
    pub stopped: bool,
}

/// Head tolerance of a level or pressure control, m (EPANET's 0.0005 ft is
/// 0.00015 m).
const CONTROL_TOLERANCE: f64 = 1.5e-4;

/// Head tolerance of a tank at its maximum or minimum level, m (EPANET's
/// 0.0005 ft).
pub(crate) const LIMIT_TOLERANCE: f64 = 1.5e-4;

/// Re-solves of one instant at most, as controls and tank limits settle.
const MAX_RESOLVES: usize = 10;

struct Solved {
    flows: Vec<f64>,
    heads: Vec<f64>,
    emitter_flows: Vec<f64>,
    solver: StepSolver,
    residuals: HydraulicResiduals,
    undefined_heads: Vec<usize>,
    disconnected: Vec<usize>,
    /// Why GGA did not solve the instant, when another method did.
    gga_failure: Option<String>,
    /// GGA's iterations ran out and the file's UNBALANCED CONTINUE
    /// accepted the state.
    unbalanced: bool,
    /// Where the next GGA solve starts.
    start: crate::gga::GgaStart,
}

/// The global gradient algorithm, started from the previous instant's
/// flows; where it does not converge, the content model where it applies,
/// else NC.
fn solve_instant(
    snap: &HydraulicSnapshot,
    options: &SimulationOptions,
    progress: Option<&Monitor>,
    previous: Option<&crate::gga::GgaStart>,
) -> Result<Solved, WaterFlowError> {
    let nc = |gga_failure: Option<String>| -> Result<Solved, WaterFlowError> {
        let s = match progress {
            Some(p) => flow_with_monitor(snap, NlpFormulation::Nc, options.nlp, p)?,
            None => solve_water_flow_nlp(snap, NlpFormulation::Nc, options.nlp)?,
        };
        Ok(Solved {
            start: crate::gga::GgaStart::from_flows(&s.flows),
            flows: s.flows,
            heads: s.heads,
            emitter_flows: s.emitter_flows,
            solver: StepSolver::Nc,
            residuals: s.residuals,
            undefined_heads: Vec::new(),
            disconnected: Vec::new(),
            gga_failure,
            unbalanced: false,
        })
    };
    let content = |s: crate::content::WaterFlowSolution, gga_failure: Option<String>| Solved {
        start: crate::gga::GgaStart::from_flows(&s.flows),
        flows: s.flows,
        heads: s.heads,
        emitter_flows: s.emitter_flows,
        solver: StepSolver::Content,
        residuals: s.residuals,
        undefined_heads: Vec::new(),
        disconnected: Vec::new(),
        gga_failure,
        unbalanced: false,
    };
    match options.method {
        InstantMethod::Automatic | InstantMethod::Gga => {}
        InstantMethod::Content => {
            return solve_water_flow(snap, options.content).map(|s| content(s, None));
        }
        InstantMethod::Nc => return nc(None),
    }
    let failure = match crate::gga::solve_gga(snap, options.gga, previous) {
        Ok(s) => {
            return Ok(Solved {
                flows: s.flows,
                heads: s.heads,
                emitter_flows: s.emitter_flows,
                solver: StepSolver::Gga,
                residuals: s.residuals,
                undefined_heads: s.undefined_heads,
                disconnected: s.disconnected,
                gga_failure: None,
                unbalanced: s.unbalanced,
                start: s.start,
            })
        }
        Err(e @ WaterFlowError::Unanchored(_)) => return Err(e),
        Err(e) if options.method == InstantMethod::Gga => return Err(e),
        Err(e) => e.to_string(),
    };
    if options.gga.max_iterations > 0
        && crate::progress::emit(
            progress,
            &crate::progress::Progress::Phase(format!("GGA: {failure}; trying other methods")),
        ) == crate::progress::Flow::Stop
    {
        return Err(WaterFlowError::Stopped);
    }
    let gga_failure = (options.gga.max_iterations > 0).then_some(failure);
    match solve_water_flow(snap, options.content) {
        Ok(s) => Ok(content(s, gga_failure)),
        Err(e @ WaterFlowError::Unanchored(_)) => Err(e),
        // The last fallback's failure says why GGA's did not stand either.
        Err(_) => nc(gga_failure.clone()).map_err(|e| match (e, &gga_failure) {
            (WaterFlowError::Solver(e), Some(g)) => {
                WaterFlowError::Solver(format!("GGA: {g}; then {e}"))
            }
            (e, _) => e,
        }),
    }
}

/// Set `link` to `action` in `state`; whether it changed anything.
fn set_status(state: &mut OperatingState, link: &str, action: &StatusOverride) -> bool {
    match state.status.iter_mut().find(|(id, _)| id == link) {
        Some((_, s)) if s == action => false,
        Some((_, s)) => {
            *s = action.clone();
            true
        }
        None => {
            state.status.push((link.to_owned(), action.clone()));
            true
        }
    }
}

/// The status a link starts with: its `[STATUS]` entry, else its own
/// (a pipe's stated status, an open pump, a valve at its setting).
fn initial_status(net: &WaterNetwork, link: &str) -> Option<StatusOverride> {
    if patterned(net, link) {
        return None;
    }
    if let Some((_, s)) = net.status.iter().rev().find(|(id, _)| id == link) {
        return Some(s.clone());
    }
    if let Some(p) = net.pipes.iter().find(|p| p.id == link) {
        return Some(StatusOverride::Status(match p.status {
            LinkStatus::Closed => LinkStatus::Closed,
            _ => LinkStatus::Open,
        }));
    }
    if net.pumps.iter().any(|p| p.id == link) {
        return Some(StatusOverride::Status(LinkStatus::Open));
    }
    net.valves
        .iter()
        .find(|v| v.id == link)
        .and_then(|v| match v.setting {
            powerio_water::model::ValveSetting::Value(x) => Some(StatusOverride::Setting(x)),
            _ => None,
        })
}

/// EPANET sets a patterned pump's speed at every hydraulic instant,
/// before controls due at that instant, even between pattern changes.
fn patterned(net: &WaterNetwork, link: &str) -> bool {
    net.pumps
        .iter()
        .any(|p| p.id == link && p.speed_pattern.is_some())
}

/// The operating state `[STATUS]` and the timed controls (`AT TIME`,
/// `AT CLOCKTIME`) give at `t`: for each link, the last timed control to
/// act at or before `t`. Level and pressure controls depend on the state
/// and are left to the caller.
pub(crate) fn timed_state(net: &WaterNetwork, controls: &[Control], t: u64) -> OperatingState {
    let clock = net.start_clock_time();
    // (time it last acted, control order) per control that has acted.
    let mut acted: Vec<(u64, usize)> = Vec::new();
    for (i, c) in controls.iter().enumerate() {
        let last = match c.condition {
            ControlCondition::Time(tc) => (tc <= t).then_some(tc),
            ControlCondition::ClockTime(cc) => {
                // First firing at `(cc − clock) mod day`, then daily.
                let first = (cc + 86_400 - clock % 86_400) % 86_400;
                (first <= t).then(|| first + (t - first) / 86_400 * 86_400)
            }
            _ => None,
        };
        if let Some(when) = last {
            acted.push((when, i));
        }
    }
    acted.sort_unstable();
    let mut state = OperatingState::default();
    for (when, i) in acted {
        if when == t || !patterned(net, &controls[i].link) {
            set_status(&mut state, &controls[i].link, &controls[i].action);
        }
    }
    state
}

/// Reject unresolved control targets before either simulation or optimization.
pub(crate) fn validate_tank_areas(first: &HydraulicSnapshot) -> Result<(), WaterFlowError> {
    for t in &first.tanks {
        if t.area.is_none() {
            return Err(WaterFlowError::Solver(format!(
                "tank `{}` has a volume curve, which the simulation does not yet represent",
                first.nodes[t.node].id
            )));
        }
    }
    Ok(())
}

/// Simulation reuses the node index at every control event.
pub(crate) fn validate_controls(
    first: &HydraulicSnapshot,
    controls: &[Control],
) -> Result<HashMap<String, usize>, WaterFlowError> {
    let node_ix: HashMap<String, usize> = first
        .nodes
        .iter()
        .enumerate()
        .map(|(i, n)| (n.id.clone(), i))
        .collect();
    let link_ids: HashSet<&str> = first.links.iter().map(|l| l.id.as_str()).collect();
    for c in controls {
        if !link_ids.contains(c.link.as_str()) {
            return Err(WaterFlowError::Solver(format!(
                "a control names link `{}`, which the network does not define",
                c.link
            )));
        }
        if let ControlCondition::Above { node, .. } | ControlCondition::Below { node, .. } =
            &c.condition
        {
            if !node_ix.contains_key(node) {
                return Err(WaterFlowError::Solver(format!(
                    "a control names node `{node}`, which the network does not define"
                )));
            }
        }
    }
    Ok(node_ix)
}

/// The snapshots of a multi-period program: period `k` at `k · step`, under
/// the timed controls in force then.
pub(crate) fn schedule_snapshots(
    net: &WaterNetwork,
    n_periods: usize,
    step: u64,
    resistance: ResistanceOptions,
) -> Result<Vec<HydraulicSnapshot>, WaterFlowError> {
    if n_periods == 0 {
        return Err(WaterFlowError::Solver("no periods to schedule".into()));
    }
    // Reject an unrepresentable horizon before reserving any snapshots.
    if (n_periods as u64).checked_mul(step).is_none()
        || n_periods > isize::MAX as usize / std::mem::size_of::<HydraulicSnapshot>()
    {
        return Err(WaterFlowError::Solver("schedule is too long".into()));
    }
    if net.options.specific_gravity != 1.0 {
        return Err(WaterFlowError::Solver(
            "pump costs require water with specific gravity 1".into(),
        ));
    }
    let controls = net.controls().map_err(solver_err)?;
    (0..n_periods)
        .map(|k| {
            let t = k as u64 * step;
            let snap =
                HydraulicSnapshot::build_with(net, t, resistance, &timed_state(net, &controls, t))
                    .map_err(|e| WaterFlowError::Solver(format!("snapshot at period {k}: {e}")))?;
            if k == 0 {
                validate_controls(&snap, &controls)?;
            }
            Ok(snap)
        })
        .collect()
}

/// A PowerIO error as a solver error.
#[allow(clippy::needless_pass_by_value)] // used as a `map_err` argument
fn solver_err(e: impl std::fmt::Display) -> WaterFlowError {
    WaterFlowError::Solver(e.to_string())
}

/// Simulate `net` over its duration (or `options.duration`).
///
/// # Errors
/// An element the snapshot or the solvers cannot represent, a malformed
/// control, a tank with a volume curve, a junction left without supply,
/// or more than `options.max_steps` instants when that is set.
pub fn simulate(
    net: &WaterNetwork,
    options: SimulationOptions,
) -> Result<Simulation, WaterFlowError> {
    run_simulation(net, options, None, true).map(|(sim, _)| sim)
}

/// [`simulate`], reporting each instant (and each NC solve's iterations)
/// to `progress`. When the sink asks to stop, the simulation returns the
/// instants it has finished, with [`Simulation::stopped`] set.
///
/// # Errors
/// As [`simulate`].
pub fn simulate_with(
    net: &WaterNetwork,
    options: SimulationOptions,
    progress: &ProgressSink,
) -> Result<Simulation, WaterFlowError> {
    run_simulation(net, options, Some(&Monitor::legacy(progress)), true).map(|(sim, _)| sim)
}

/// [`simulate`] with a stop flag, shared limits and a solve observer.
///
/// # Errors
/// As [`simulate`]. A stop is reported separately in [`WaterOutcome`].
pub fn simulate_controlled(
    net: &WaterNetwork,
    options: SimulationOptions,
    control: SolveControl,
) -> Result<WaterOutcome<Simulation>, WaterFlowError> {
    controlled_simulation(net, options, control, None, true)
        .map(|result| result.map(|(sim, _)| sim))
}

pub(crate) fn controlled_simulation(
    net: &WaterNetwork,
    options: SimulationOptions,
    control: SolveControl,
    sink: Option<&ProgressSink>,
    keep_steps: bool,
) -> Result<WaterOutcome<(Simulation, usize)>, WaterFlowError> {
    let mut outcome = controlled(control, sink, "Hydraulic simulation", true, |progress| {
        run_simulation(net, options, Some(progress), keep_steps)
    })?;
    if let WaterOutcome::Stopped { partial, .. } = &mut outcome {
        *partial = partial.take().filter(|(_, count)| *count > 0);
        if let Some((sim, _)) = partial {
            sim.stopped = true;
        }
    }
    Ok(outcome)
}

/// [`simulate_with`] for a watcher that keeps the steps itself: each
/// instant's step goes only into its [`Progress::Instant`] report, the
/// returned simulation's `steps` is empty, and the count is the number of
/// steps reported. A long run then holds no step but the current one.
///
/// # Errors
/// As [`simulate`].
pub fn simulate_streamed(
    net: &WaterNetwork,
    options: SimulationOptions,
    progress: &ProgressSink,
) -> Result<(Simulation, usize), WaterFlowError> {
    run_simulation(net, options, Some(&Monitor::legacy(progress)), false)
}

/// What a simulation fixes before its first instant: the controls with
/// their nodes and the controlled links' initial statuses, the tanks, and
/// the time steps and units it steps with.
struct Stepper<'a> {
    net: &'a WaterNetwork,
    options: SimulationOptions,
    controls: Vec<Control>,
    /// Seconds after midnight at the start.
    clock: u64,
    duration: u64,
    h_step: u64,
    p_step: u64,
    p_start: u64,
    /// Metres per source length unit, and per source pressure unit (divided
    /// by the specific gravity, as the snapshot converts pressures).
    lf: f64,
    pf: f64,
    /// The snapshot at t = 0: node and link order, node kinds and
    /// elevations.
    first: HydraulicSnapshot,
    tanks: Vec<HydraulicTank>,
    node_ix: HashMap<String, usize>,
    /// Each controlled link's status before any control acts.
    initial: HashMap<String, Option<StatusOverride>>,
}

/// What the notes report, gathered over the instants.
#[derive(Default)]
struct Tally {
    disconnected: std::collections::BTreeSet<usize>,
    resolve_limit_hits: usize,
    first_resolve_limit: Option<u64>,
    gga_failures: usize,
    first_gga_failure: Option<String>,
    unbalanced: usize,
    first_unbalanced: Option<u64>,
}

/// One instant, solved with its controls and tank limits settled.
struct Instant {
    snap: HydraulicSnapshot,
    solved: Solved,
    /// Links a full or empty tank closed.
    closed: Vec<String>,
}

impl<'a> Stepper<'a> {
    fn new(net: &'a WaterNetwork, options: SimulationOptions) -> Result<Self, WaterFlowError> {
        let mut options = options;
        // The file's convergence options, as EPANET reads them: UNBALANCED
        // decides what an instant whose iterations run out does (unless the
        // caller set it), and TRIALS raises the iteration limit. GGA keeps
        // its own, tighter, convergence test rather than ACCURACY, so it
        // keeps at least its own limit too. CHECKFREQ, MAXCHECK and
        // DAMPLIMIT apply where the caller left EPANET's defaults.
        if options.gga.max_iterations > 0 {
            let d = GgaOptions::default();
            let o = &net.options;
            if options.gga.check_freq == d.check_freq {
                options.gga.check_freq = usize::try_from(o.check_freq).unwrap_or(d.check_freq);
            }
            if options.gga.max_check == d.max_check {
                options.gga.max_check = usize::try_from(o.max_check).unwrap_or(d.max_check);
            }
            #[allow(clippy::float_cmp)] // the default is zero exactly
            if options.gga.damp_limit == d.damp_limit {
                options.gga.damp_limit = o.damp_limit;
            }
            let trials = usize::try_from(net.options.trials).unwrap_or(usize::MAX);
            options.gga.max_iterations = options.gga.max_iterations.max(trials);
            if options.gga.unbalanced_continue.is_none() {
                if let Unbalanced::Continue(n) = net.options.unbalanced {
                    options.gga.unbalanced_continue = Some(usize::try_from(n).unwrap_or(0));
                }
            }
        }
        let controls: Vec<Control> = net.controls().map_err(solver_err)?;
        let units = net.options.flow_units;
        let first = HydraulicSnapshot::build(net, 0, options.resistance).map_err(solver_err)?;
        let tanks = first.tanks.clone();
        validate_tank_areas(&first)?;
        let node_ix = validate_controls(&first, &controls)?;
        let initial = controls
            .iter()
            .map(|c| (c.link.clone(), initial_status(net, &c.link)))
            .collect();
        Ok(Self {
            net,
            options,
            clock: net.start_clock_time(),
            duration: options.duration.unwrap_or(net.times.duration),
            h_step: net.times.effective_hydraulic_timestep().max(1),
            p_step: net.times.effective_pattern_timestep().max(1),
            p_start: net.times.pattern_start,
            lf: units.length_to_m(),
            pf: net.options.pressure_to_m(),
            controls,
            first,
            tanks,
            node_ix,
            initial,
        })
    }

    fn node_index(&self, id: &str) -> Option<usize> {
        self.node_ix.get(id).copied()
    }

    /// A link's status now: as `state` sets it, else its initial one.
    fn current(&self, state: &OperatingState, link: &str) -> Option<StatusOverride> {
        state
            .status
            .iter()
            .find(|(id, _)| id == link)
            .map(|(_, s)| s.clone())
            .or_else(|| self.initial.get(link).cloned().flatten())
    }

    /// A control's threshold as a head, m, at node `i`.
    fn threshold(&self, i: usize, value: f64) -> f64 {
        let n = &self.first.nodes[i];
        match n.kind {
            // A tank's level is above its bottom, in length units.
            NodeKind::Tank => n.elevation + value * self.lf,
            // A junction's pressure, in pressure units.
            _ => n.elevation + value * self.pf,
        }
    }

    /// Whether a level or pressure control's condition holds at `heads`.
    fn holds(&self, c: &Control, heads: &[f64], undefined: &[usize]) -> bool {
        match &c.condition {
            ControlCondition::Above { node, value } => self
                .node_index(node)
                .filter(|i| undefined.binary_search(i).is_err())
                .is_some_and(|i| heads[i] >= self.threshold(i, *value) - CONTROL_TOLERANCE),
            ControlCondition::Below { node, value } => self
                .node_index(node)
                .filter(|i| undefined.binary_search(i).is_err())
                .is_some_and(|i| heads[i] <= self.threshold(i, *value) + CONTROL_TOLERANCE),
            _ => false,
        }
    }

    fn is_tank(&self, c: &Control) -> bool {
        match &c.condition {
            ControlCondition::Above { node, .. } | ControlCondition::Below { node, .. } => self
                .node_index(node)
                .is_some_and(|i| self.first.nodes[i].kind == NodeKind::Tank),
            _ => false,
        }
    }

    /// Set `c`'s action at time `t` unless it is already the link's status;
    /// whether it changed anything (and was logged as an event).
    fn act(
        &self,
        index: usize,
        t: u64,
        state: &mut OperatingState,
        events: &mut Vec<SimulationEvent>,
    ) -> bool {
        let c = &self.controls[index];
        if self.current(state, &c.link).as_ref() == Some(&c.action)
            || !set_status(state, &c.link, &c.action)
        {
            return false;
        }
        events.push(SimulationEvent::Control {
            time: t,
            index,
            link: c.link.clone(),
            action: c.action.clone(),
        });
        true
    }

    /// The controls due as instant `t` starts: timed and clock-timed ones,
    /// and tank level ones against the levels the instant starts with.
    fn apply_due_controls(
        &self,
        t: u64,
        tank_heads: &[f64],
        state: &mut OperatingState,
        events: &mut Vec<SimulationEvent>,
    ) {
        // Heads as the instant starts: tanks at their levels; other nodes
        // are not consulted.
        let mut start_heads = vec![f64::NAN; self.first.nodes.len()];
        for (tk, h) in self.tanks.iter().zip(tank_heads) {
            start_heads[tk.node] = *h;
        }
        for (index, c) in self.controls.iter().enumerate() {
            let due = match c.condition {
                ControlCondition::Time(tc) => tc == t,
                ControlCondition::ClockTime(cc) => (self.clock + t) % 86_400 == cc,
                _ => self.is_tank(c) && self.holds(c, &start_heads, &[]),
            };
            if due {
                self.act(index, t, state, events);
            }
        }
        state.tank_heads = self
            .tanks
            .iter()
            .zip(tank_heads)
            .map(|(tk, h)| (self.first.nodes[tk.node].id.clone(), *h))
            .collect();
    }

    /// Solve instant `t`, then settle junction pressure controls and tank
    /// limits, re-solving until nothing changes (at most MAX_RESOLVES
    /// times). `None` when the progress sink asked to stop.
    #[allow(clippy::too_many_arguments)] // the run's state, in pieces
    fn solve_and_settle(
        &self,
        t: u64,
        tank_heads: &[f64],
        state: &mut OperatingState,
        previous: &mut Option<crate::gga::GgaStart>,
        events: &mut Vec<SimulationEvent>,
        tally: &mut Tally,
        progress: Option<&Monitor>,
    ) -> Result<Option<Instant>, WaterFlowError> {
        let mut closed: Vec<String> = Vec::new();
        let mut resolves = 0;
        loop {
            if progress.is_some_and(Monitor::stopped) {
                return Ok(None);
            }
            let mut instant = state.clone();
            for id in &closed {
                instant
                    .status
                    .push((id.clone(), StatusOverride::Status(LinkStatus::Closed)));
            }
            let snap =
                HydraulicSnapshot::build_with(self.net, t, self.options.resistance, &instant)
                    .map_err(solver_err)?;
            let solved = match solve_instant(&snap, &self.options, progress, previous.as_ref()) {
                Ok(s) => s,
                Err(WaterFlowError::Stopped) => return Ok(None),
                Err(WaterFlowError::Solver(s)) => {
                    return Err(WaterFlowError::Solver(format!("t = {t} s: {s}")));
                }
                Err(e) => return Err(e),
            };
            *previous = Some(solved.start.clone());
            if solved.unbalanced {
                tally.unbalanced += 1;
                tally.first_unbalanced.get_or_insert(t);
            }
            if let Some(f) = &solved.gga_failure {
                tally.gga_failures += 1;
                tally
                    .first_gga_failure
                    .get_or_insert_with(|| format!("t = {t} s: {f}"));
            }
            if resolves == MAX_RESOLVES {
                tally.resolve_limit_hits += 1;
                tally.first_resolve_limit.get_or_insert(t);
                return Ok(Some(Instant {
                    snap,
                    solved,
                    closed,
                }));
            }
            let mut changed = false;
            for (index, c) in self.controls.iter().enumerate() {
                // As at the instant's start: a control whose action is the
                // link's current status (stated, else the file's) changes
                // nothing and is no event.
                if !self.is_tank(c) && self.holds(c, &solved.heads, &solved.undefined_heads) {
                    changed |= self.act(index, t, state, events);
                }
            }
            for (tk, h) in self.tanks.iter().zip(tank_heads) {
                let full = *h >= tk.max_head - LIMIT_TOLERANCE;
                let empty = *h <= tk.min_head + LIMIT_TOLERANCE;
                if !full && !empty {
                    continue;
                }
                // Links whose flow fills a full tank or drains an empty one.
                let shut: Vec<String> = snap
                    .links
                    .iter()
                    .zip(&solved.flows)
                    .filter(|(l, q)| {
                        let into = if l.to == tk.node {
                            **q
                        } else if l.from == tk.node {
                            -**q
                        } else {
                            return false;
                        };
                        !matches!(l.law, LinkLaw::Closed)
                            && ((full && into > 0.0) || (empty && into < 0.0))
                    })
                    .map(|(l, _)| l.id.clone())
                    .filter(|id| !closed.contains(id))
                    .collect();
                if !shut.is_empty() {
                    changed = true;
                    events.push(SimulationEvent::TankLimit {
                        time: t,
                        tank: self.first.nodes[tk.node].id.clone(),
                        full,
                        links: shut.clone(),
                    });
                    closed.extend(shut);
                }
            }
            if !changed {
                return Ok(Some(Instant {
                    snap,
                    solved,
                    closed,
                }));
            }
            resolves += 1;
        }
    }

    /// Each tank's net inflow, m³/s.
    fn tank_inflows(&self, snap: &HydraulicSnapshot, flows: &[f64]) -> Vec<f64> {
        self.tanks
            .iter()
            .map(|tk| {
                snap.links
                    .iter()
                    .zip(flows)
                    .map(|(l, q)| {
                        if l.to == tk.node {
                            *q
                        } else if l.from == tk.node {
                            -q
                        } else {
                            0.0
                        }
                    })
                    .sum()
            })
            .collect()
    }

    /// The next instant after `t`: the earliest of the next hydraulic and
    /// pattern time steps, the next timed control, and the time a tank
    /// reaches a limit or a control level it is moving towards (EPANET's
    /// tank and control time steps), at least a second on.
    fn next_instant(
        &self,
        t: u64,
        state: &OperatingState,
        tank_heads: &[f64],
        inflow: &[f64],
    ) -> u64 {
        let mut next = (t / self.h_step + 1) * self.h_step;
        next = next.min(((t + self.p_start) / self.p_step + 1) * self.p_step - self.p_start);
        next = next.min(self.duration);
        for c in &self.controls {
            match c.condition {
                ControlCondition::Time(tc) if tc > t => next = next.min(tc),
                ControlCondition::ClockTime(cc) => {
                    let now = (self.clock + t) % 86_400;
                    let wait = (cc + 86_400 - now) % 86_400;
                    if wait > 0 {
                        next = next.min(t + wait);
                    }
                }
                _ => {}
            }
        }
        for (j, tk) in self.tanks.iter().enumerate() {
            let q = inflow[j];
            if q.abs() < 1e-12 {
                continue;
            }
            let area = tk.area.unwrap_or(f64::NAN);
            let h = tank_heads[j];
            // EPANET's tank time step: the time to fill or drain the tank.
            let mut targets = Vec::new();
            if (q > 0.0 && h < tk.max_head) || (q < 0.0 && h > tk.min_head) {
                targets.push(if q > 0.0 { tk.max_head } else { tk.min_head });
            }
            // EPANET's control time step: an ABOVE level the tank rises to,
            // a BELOW level it falls to, for a control that would change
            // its link.
            for c in &self.controls {
                let (node, value, above) = match &c.condition {
                    ControlCondition::Above { node, value } => (node, *value, true),
                    ControlCondition::Below { node, value } => (node, *value, false),
                    _ => continue,
                };
                if self.node_index(node) != Some(tk.node) {
                    continue;
                }
                let level = self.threshold(tk.node, value);
                let towards = if above {
                    h < level && q > 0.0
                } else {
                    h > level && q < 0.0
                };
                if towards && self.current(state, &c.link).as_ref() != Some(&c.action) {
                    targets.push(level);
                }
            }
            for target in targets {
                // Rounded to the nearest second, as EPANET does, but at
                // least one: EPANET drops a step that rounds to zero, and a
                // tank that a rounded step left just short of a control
                // level (outside its tolerance) would then pass it
                // unnoticed until the next scheduled instant.
                let raw = (target - h) * area / q;
                let dt = raw.round().max(1.0);
                if raw.is_finite() && raw > 0.0 {
                    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                    let dt = dt as u64;
                    next = next.min(t + dt);
                }
            }
        }
        next.max(t + 1)
    }

    /// Move each tank `dt` seconds at its inflow. As EPANET: a tank that
    /// would reach a limit within the next second is at it; past a limit,
    /// it stays at the limit. Returns the largest volume a limit set, m³.
    fn advance_tanks(&self, dt: f64, inflow: &[f64], tank_heads: &mut [f64]) -> f64 {
        let mut residual: f64 = 0.0;
        for (j, tk) in self.tanks.iter().enumerate() {
            let area = tk.area.unwrap_or(f64::NAN);
            let raw = tank_heads[j] + dt * inflow[j] / area;
            let next_second = raw + inflow[j] / area;
            let clamped = if inflow[j] > 0.0 && next_second >= tk.max_head {
                tk.max_head
            } else if inflow[j] < 0.0 && next_second <= tk.min_head {
                tk.min_head
            } else {
                raw.clamp(tk.min_head, tk.max_head)
            };
            // The balance is exact unless a limit set the level.
            if (raw - clamped).abs() > 0.0 {
                residual = residual.max((raw - clamped).abs() * area);
            }
            tank_heads[j] = clamped;
        }
        residual
    }
}

impl Tally {
    /// The notes this run's instants call for, after `notes` already made.
    fn notes(&self, mut notes: Vec<String>, first: &HydraulicSnapshot) -> Vec<String> {
        if let Some(t) = self.first_resolve_limit {
            let n = self.resolve_limit_hits;
            notes.push(format!(
                "controls and tank limits had not settled after {MAX_RESOLVES} re-solves at {n} instant{} (the first at t = {t} s); the last state was kept",
                if n == 1 { "" } else { "s" }
            ));
        }
        if let Some(t) = self.first_unbalanced {
            let n = self.unbalanced;
            notes.push(format!(
                "{n} solve{} did not converge within the file's iterations and {} accepted as UNBALANCED CONTINUE directs (the first at t = {t} s); their residuals show how far each is from balance",
                if n == 1 { "" } else { "s" },
                if n == 1 { "was" } else { "were" }
            ));
        }
        if let Some(at) = &self.first_gga_failure {
            let n = self.gga_failures;
            notes.push(format!(
                "GGA did not solve {n} solve{} (the first at {at}); the content model or NC did",
                if n == 1 { "" } else { "s" }
            ));
        }
        if !self.disconnected.is_empty() {
            let count = self.disconnected.len();
            let ids: Vec<&str> = self
                .disconnected
                .iter()
                .take(10)
                .map(|&i| first.nodes[i].id.as_str())
                .collect();
            let more = count.saturating_sub(ids.len());
            notes.push(format!(
                "{count} junction{} had no open path to a reservoir or tank at some instant, so {} demand went unmet and {} head is not defined: {}{}",
                if count == 1 { "" } else { "s" },
                if count == 1 { "its" } else { "their" },
                if count == 1 { "its" } else { "each one's" },
                ids.join(", "),
                if more > 0 { format!(" and {more} more") } else { String::new() },
            ));
        }
        notes
    }
}

fn run_simulation(
    net: &WaterNetwork,
    options: SimulationOptions,
    progress: Option<&Monitor>,
    keep_steps: bool,
) -> Result<(Simulation, usize), WaterFlowError> {
    let stepper = Stepper::new(net, options)?;
    let mut notes = Vec::new();
    if net
        .retained
        .iter()
        .any(|s| s.name == "RULES" && !s.lines.is_empty())
    {
        notes.push("[RULES] are not applied; only [CONTROLS] act".to_owned());
    }
    let mut tally = Tally::default();
    let mut state = OperatingState::default();
    let mut tank_heads: Vec<f64> = stepper.tanks.iter().map(|t| t.initial_head).collect();
    let mut steps: Vec<SimulationStep> = Vec::new();
    // Instants finished, kept or not.
    let mut count: usize = 0;
    // The last instant's state: the next instant's start.
    let mut previous: Option<crate::gga::GgaStart> = None;
    let mut events = Vec::new();
    let mut max_tank_residual: f64 = 0.0;
    let mut t: u64 = 0;
    let mut stopped = false;
    let mut completed = (0, 0.0);
    let watcher = progress.filter(|m| m.streams_steps());
    loop {
        if progress.is_some_and(|m| m.start_instant(t) == Flow::Stop) {
            stopped = true;
            break;
        }
        if let Some(max) = options.max_steps {
            if count >= max {
                return Err(WaterFlowError::Solver(format!(
                    "more than {max} instants before {} s",
                    stepper.duration
                )));
            }
        }
        state.status.retain(|(link, _)| !patterned(net, link));
        stepper.apply_due_controls(t, &tank_heads, &mut state, &mut events);
        let Some(Instant {
            snap,
            solved,
            closed,
        }) = stepper.solve_and_settle(
            t,
            &tank_heads,
            &mut state,
            &mut previous,
            &mut events,
            &mut tally,
            progress,
        )?
        else {
            stopped = true;
            break;
        };
        let inflow = stepper.tank_inflows(&snap, &solved.flows);
        if count == 0 && watcher.is_some() {
            let layout = Progress::Layout {
                nodes: snap.nodes.iter().map(|n| n.id.clone()).collect(),
                links: snap.links.iter().map(|l| l.id.clone()).collect(),
            };
            if emit(progress, &layout) == Flow::Stop {
                stopped = true;
                break;
            }
        }
        tally.disconnected.extend(solved.disconnected);
        let solver = solved.solver;
        let step = SimulationStep {
            time: t,
            flows: solved.flows,
            heads: solved.heads,
            undefined_heads: solved.undefined_heads,
            emitter_flows: solved.emitter_flows,
            solver,
            residuals: solved.residuals,
            tank_closed: closed,
        };
        count += 1;
        completed = (events.len(), max_tank_residual);
        if let Some(progress) = watcher {
            // A kept step is cloned for the watcher; an unkept one moves.
            let step = if keep_steps {
                let report = Box::new(step.clone());
                steps.push(step);
                report
            } else {
                Box::new(step)
            };
            let report = Progress::Instant {
                time: t,
                duration: stepper.duration,
                solver,
                events: events.len(),
                step,
            };
            if emit(Some(progress), &report) == Flow::Stop {
                stopped = true;
                break;
            }
        } else {
            steps.push(step);
        }
        if t >= stepper.duration {
            break;
        }
        let next = stepper.next_instant(t, &state, &tank_heads, &inflow);
        #[allow(clippy::cast_precision_loss)]
        let dt = (next - t) as f64;
        max_tank_residual =
            max_tank_residual.max(stepper.advance_tanks(dt, &inflow, &mut tank_heads));
        t = next;
    }
    if stopped {
        // Discard tentative actions and volume adjustments for an unfinished instant.
        events.truncate(completed.0);
        max_tank_residual = completed.1;
    }
    let first = &stepper.first;
    Ok((
        Simulation {
            nodes: first.nodes.iter().map(|n| n.id.clone()).collect(),
            links: first.links.iter().map(|l| l.id.clone()).collect(),
            notes: tally.notes(notes, first),
            steps,
            events,
            max_tank_residual,
            stopped,
        },
        count,
    ))
}
