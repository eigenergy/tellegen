//! A pump schedule started from a simulated one, for networks too large for
//! the complementarity program.
//!
//! That program starts every junction at the highest fixed head and lets the
//! solver choose which pumps and valves act. POUNCE first relaxes each pair to
//! a product of one per unit, far above the products of a pump that is small
//! beside the network, so on a city's network the first stages leave the
//! pumps free and the later ones do not recover. Here instead:
//!
//! 1. [`simulate`] runs the horizon with GGA, filling each tank by its own
//!    pumps, which gives a state close to every law and limit;
//! 2. [`hold`] keeps each pair on the side that state is on, which leaves a
//!    nonlinear program without complementarity;
//! 3. [`flow_units`] measures each flow against its own size, so that a small
//!    pump's curve does not dominate the Hessian;
//! 4. [`least_slopes`] gives each pipe a small linear loss. A loop of pipes
//!    with almost no flow has almost no head loss slope, so its circulation is
//!    undetermined and its multipliers grow without bound. EPANET keeps a
//!    least slope for the same reason.
//!
//! The answer is a local optimum for the simulated pattern of running and
//! idle pumps: speeds vary, but an idle pump stays idle.

use powerio_water::hydraulics::{HydraulicSnapshot, LinkKind, LinkLaw};
use powerio_water::model::ValveKind;

use super::power::PowerLaw;
use super::{
    at_speeds, Bases, ComplementarityPair, LinkVars, Period, PumpEnergyProblem, Row, SolveSettings,
    Term,
};
use crate::content::WaterFlowError;
use crate::gga::{GgaSolution, GgaStart, CSMALL};
use crate::residuals::ZERO_FLOW;

/// Nodes and links from which a network's schedule starts here. L-Town,
/// with 1,694, took 11 iterations from here for a day, and complementarity
/// 839 for six hours.
const LARGE: usize = 800;

/// Whether a network is scheduled from here first. One period is counted, so
/// that neither the time step nor the horizon changes the method.
pub(super) fn is_large(snapshot: &HydraulicSnapshot) -> bool {
    snapshot.nodes.len() + snapshot.links.len() >= LARGE
}

/// Stage reported for a schedule solved from here.
pub(super) const STAGE: &str = "simulated states";

/// A valve throttles when it drops this much more than an open one, m (the
/// tolerance of a level or pressure control).
const THROTTLING: f64 = 1.5e-4;

/// Least unit of a flow, per unit of the network's largest total demand.
const LEAST_FLOW_UNIT: f64 = 1e-4;

/// Head loss a pipe gains at its own flow unit, per unit of head.
const LEAST_LOSS: f64 = 1e-6;

/// A refit samples homologous flows within this fraction of the last
/// solve's, and [`stay_in_fits`] keeps the next solve there. Narrower ranges
/// reach the same cost in more refits.
pub(super) const REFIT_SPAN: f64 = 0.4;

/// Refits end once one lowers the exact cost by less than this fraction.
pub(super) const REFIT_GAIN: f64 = 1e-3;

/// Most a replayed schedule may pass a level or pressure limit, m. The least
/// slopes and the solver's tolerance account for millimetres.
pub(super) const REPLAY_TOLERANCE: f64 = 0.01;

/// Looser than a complementarity solve's: near the optimum of a day the cost
/// is flat, and the last digits take longer than the rest. The barrier starts
/// low to stay near the simulated state. The iteration limit ends a pattern
/// that admits no schedule, for the complementarity program to try.
pub(super) const SETTINGS: SolveSettings = SolveSettings {
    optimality: 1e-4,
    violation: 1e-6,
    barrier: 1e-4,
    iterations: 300,
};

/// A refit starts from the last solve and takes a few tens of iterations; one
/// that takes many more is following a pump into its idle state for nothing.
pub(super) const REFIT_SETTINGS: SolveSettings = SolveSettings {
    iterations: 100,
    ..SETTINGS
};

/// The simulated horizon: each period's state and link speeds, and each
/// tank's head at the end of each period, m.
pub(super) struct Simulated {
    pub states: Vec<GgaSolution>,
    pub speeds: Vec<Vec<f64>>,
    pub ends: Vec<Vec<f64>>,
}

/// Run the horizon with each listed pump at its nominal speed, or at its
/// least while the tank it fills is nearer full than its starting level.
/// `seconds` holds each period's length.
pub(super) fn simulate(
    snapshots: &[HydraulicSnapshot],
    energy: &PumpEnergyProblem,
    seconds: &[f64],
) -> Result<Simulated, WaterFlowError> {
    let tanks = &snapshots[0].tanks;
    let mut level: Vec<f64> = tanks.iter().map(|t| t.initial_head).collect();
    let mut out = Simulated {
        states: Vec::with_capacity(snapshots.len()),
        speeds: Vec::with_capacity(snapshots.len()),
        ends: Vec::with_capacity(snapshots.len()),
    };
    for (snapshot, dt) in snapshots.iter().zip(seconds) {
        let mut speeds = vec![1.0; snapshot.links.len()];
        for range in &energy.speeds {
            let Some(li) = snapshot.links.iter().position(|l| l.id == range.pump) else {
                continue;
            };
            let full = tanks.iter().zip(&level).any(|(t, h)| {
                t.node == snapshot.links[li].to && *h > (t.initial_head + t.max_head) / 2.0
            });
            speeds[li] = if full {
                range.min
            } else {
                1.0_f64.clamp(range.min, range.max)
            };
        }
        let state = state_at(snapshot, &speeds, &level, None)?;
        for (t, h) in tanks.iter().zip(&mut level) {
            let inflow = net_inflow(snapshot, &state.flows, t.node);
            *h += dt * inflow / t.area.unwrap_or(f64::NAN);
            *h = h.clamp(t.min_head, t.max_head);
        }
        out.states.push(state);
        out.speeds.push(speeds);
        out.ends.push(level.clone());
    }
    Ok(out)
}

/// Flow into `node` from its links, m³/s.
pub(super) fn net_inflow(snapshot: &HydraulicSnapshot, flows: &[f64], node: usize) -> f64 {
    let into = |(l, q): (&powerio_water::hydraulics::HydraulicLink, &f64)| {
        if l.to == node {
            *q
        } else if l.from == node {
            -q
        } else {
            0.0
        }
    };
    snapshot.links.iter().zip(flows).map(into).sum()
}

/// The hydraulic state of a period at `speeds`, its tanks at `level`, from
/// `start` where GGA converges from it and from its own start otherwise.
pub(super) fn state_at(
    snapshot: &HydraulicSnapshot,
    speeds: &[f64],
    level: &[f64],
    start: Option<&GgaStart>,
) -> Result<GgaSolution, WaterFlowError> {
    let mut at = at_speeds(snapshot, speeds);
    for (t, h) in snapshot.tanks.iter().zip(level) {
        at.nodes[t.node].fixed_head = Some(*h);
    }
    let options = crate::GgaOptions::default();
    match start.map(|s| crate::solve_gga(&at, options, Some(s))) {
        Some(Ok(state)) => Ok(state),
        _ => crate::solve_gga(&at, options, None),
    }
}

/// Write a period's hydraulic state into the program's variables. Tank heads
/// and pump speeds are the caller's.
pub(super) fn place(
    x: &mut [f64],
    snapshot: &HydraulicSnapshot,
    period: &Period,
    state: &GgaSolution,
    bases: Bases,
) {
    let Bases { q_base, h_base, .. } = bases;
    for ((node, var), head) in snapshot
        .nodes
        .iter()
        .zip(&period.head_var)
        .zip(&state.heads)
    {
        if let (Some(v), None) = (*var, node.fixed_head) {
            x[v] = head / h_base;
        }
    }
    for (vars, &q) in period.link_vars.iter().zip(&state.flows) {
        // A trace of flow the solver leaves in an idle link is none.
        let q = if q.abs() <= ZERO_FLOW {
            0.0
        } else {
            q / q_base
        };
        match *vars {
            LinkVars::Closed => {}
            LinkVars::Signed(v) => x[v] = q,
            LinkVars::Split { plus, minus } => {
                x[plus] = q.max(0.0);
                x[minus] = (-q).max(0.0);
            }
        }
    }
    for (var, &q) in period.emitter_var.iter().zip(&state.emitter_flows) {
        if let Some(v) = *var {
            x[v] = if q <= ZERO_FLOW { 0.0 } else { q / q_base };
        }
    }
    for valve in &period.valves {
        let link = &snapshot.links[valve.link];
        let LinkLaw::Control { kind, setting, m } = link.law else {
            continue;
        };
        let q = state.flows[valve.link];
        let (from, to) = (state.heads[link.from], state.heads[link.to]);
        let open_loss = if m > 0.0 { m * q * q.abs() } else { CSMALL * q };
        let drop = from - to - open_loss;
        // See `control_valve`: a valve that carries flow has no closing
        // slack, and a closed one needs enough to release its set point.
        let slack = match (valve.closing, kind) {
            (None, _) => 0.0,
            _ if q > ZERO_FLOW => 0.0,
            (_, ValveKind::Prv) => (to - snapshot.nodes[link.to].elevation - setting).max(-drop),
            _ => (snapshot.nodes[link.from].elevation + setting - from).max(-drop),
        }
        .max(0.0);
        let throttled = drop + slack;
        x[valve.throttling] = if throttled <= THROTTLING {
            0.0
        } else {
            throttled / h_base
        };
        if let Some(c) = valve.closing {
            x[c] = slack / h_base;
        }
    }
}

/// Keep each pump with a refitted power within the flows its fit covers. Past
/// them the polynomial can fall below zero, which draws the solver there.
pub(super) fn stay_in_fits(periods: &[Period], q_base: f64, rows: &mut Vec<Row>) {
    for period in periods {
        for ((vars, speed), law) in period
            .link_vars
            .iter()
            .zip(&period.speed_var)
            .zip(&period.laws)
        {
            let (LinkVars::Signed(q), Some(PowerLaw::Fitted { s0, range, .. })) = (*vars, law)
            else {
                continue;
            };
            let Some((lo, hi)) = *range else { continue };
            // lo ≤ q / (s₀ s) ≤ hi, with the speed s fixed at one or free.
            let mut bound = |x: f64, sign: f64| {
                let limit = s0 * x / q_base;
                let mut terms = vec![Term::linear(q, sign)];
                let mut least = 0.0;
                match *speed {
                    Some(s) => terms.push(Term::linear(s, -sign * limit)),
                    None => least = sign * limit,
                }
                rows.push(Row {
                    terms,
                    lo: least,
                    hi: super::INF,
                });
            };
            bound(lo, 1.0);
            bound(hi, -1.0);
        }
    }
}

/// Hold each pair on the side the point `x` is on: a variable above zero
/// keeps its row at its limit, one at zero stays there.
pub(super) fn hold(
    pairs: &[ComplementarityPair],
    x: &[f64],
    x_l: &mut [f64],
    x_u: &mut [f64],
    rows: &mut [Row],
) {
    for pair in pairs {
        if x[pair.var] > 0.0 {
            rows[pair.row].hi = rows[pair.row].lo;
        } else {
            x_l[pair.var] = 0.0;
            x_u[pair.var] = 0.0;
        }
    }
}

/// The unit of each variable: a pump's flow against the largest its curve
/// gives, any other link's against its flow at `x`, the rest one.
pub(super) fn flow_units(
    snapshots: &[HydraulicSnapshot],
    periods: &[Period],
    x: &[f64],
    q_base: f64,
) -> Vec<f64> {
    let mut units = vec![1.0; x.len()];
    for (snapshot, period) in snapshots.iter().zip(periods) {
        for (link, vars) in snapshot.links.iter().zip(&period.link_vars) {
            let LinkVars::Signed(v) = *vars else { continue };
            units[v] = match link.law {
                LinkLaw::PumpCurve { a, b, c } if a > 0.0 && b > 0.0 && c > 0.0 => {
                    ((a / b).powf(1.0 / c) / q_base).max(LEAST_FLOW_UNIT)
                }
                _ => x[v].abs().clamp(LEAST_FLOW_UNIT, 1.0),
            };
        }
    }
    units
}

/// Restate a program in `units`: variable `v` becomes `x[v] / units[v]`.
/// Rows left with only small linear coefficients (mass balances of small
/// flows) are scaled back to a largest coefficient of one.
pub(super) fn rescale(
    units: &[f64],
    x: &mut [f64],
    x_l: &mut [f64],
    x_u: &mut [f64],
    rows: &mut [Row],
    objective: &mut [Term],
) {
    for (v, &unit) in units.iter().enumerate() {
        x[v] /= unit;
        for bound in [&mut x_l[v], &mut x_u[v]] {
            if bound.abs() < super::INF {
                *bound /= unit;
            }
        }
    }
    for term in rows
        .iter_mut()
        .flat_map(|r| r.terms.iter_mut())
        .chain(objective)
    {
        term.coef *= units[term.var].powf(term.p);
    }
    for row in rows {
        let largest = row.terms.iter().map(|t| t.coef.abs()).fold(0.0, f64::max);
        if largest > 0.0 && largest < 1.0 && row.terms.iter().all(|t| t.is_linear()) {
            for term in &mut row.terms {
                term.coef /= largest;
            }
            for bound in [&mut row.lo, &mut row.hi] {
                if bound.abs() < super::INF {
                    *bound /= largest;
                }
            }
        }
    }
}

/// Add a linear loss of [`LEAST_LOSS`] per flow unit to each pipe's law,
/// measured from the flow at `x`, so that the law stays exact there. After
/// [`rescale`].
pub(super) fn least_slopes(
    snapshots: &[HydraulicSnapshot],
    periods: &[Period],
    x: &[f64],
    rows: &mut [Row],
) {
    let mut pipes = std::collections::HashSet::new();
    for (snapshot, period) in snapshots.iter().zip(periods) {
        for (link, vars) in snapshot.links.iter().zip(&period.link_vars) {
            if let (LinkKind::Pipe, LinkVars::Signed(v)) = (link.kind, *vars) {
                pipes.insert(v);
            }
        }
    }
    for row in rows {
        let law = row
            .terms
            .iter()
            .find(|t| !t.is_linear() && pipes.contains(&t.var))
            .copied();
        let Some(t) = law else { continue };
        let slope = LEAST_LOSS * t.coef.signum();
        row.terms.push(Term::linear(t.var, slope));
        for bound in [&mut row.lo, &mut row.hi] {
            if bound.abs() < super::INF {
                *bound += slope * x[t.var];
            }
        }
    }
}
