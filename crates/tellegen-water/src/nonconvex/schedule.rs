//! Multi-period pump scheduling: one NC or NCD program per hydraulic time
//! step, linked by the tanks.
//!
//! Period `k` starts at `t_k = k Δt` and is the single-instant program of
//! the snapshot at `t_k` (its demands, patterns, `[STATUS]`, and the
//! `AT TIME` and `AT CLOCKTIME` controls in force then), except that each
//! tank's head is a variable `h_{j,k}` instead of a fixed head. Scheduling
//! skips level and pressure controls on all links, including fixed-speed
//! pumps. A listed pump closed in a period has no speed
//! decision there and reports speed zero. The period lasts `Δt_k` seconds,
//! a full step or the time left in the schedule, whichever is shorter.
//! Tank levels follow EPANET's explicit step,
//!
//! ```text
//! A_j (h_{j,k+1} − h_{j,k}) = Δt_k · (net inflow of tank j in period k),
//! ```
//!
//! from the initial level `h_{j,0}`, within the tank's minimum and maximum
//! levels at every step, and, when asked, ending no lower than it started
//! so the schedule can repeat. Pump speeds are decisions in every period
//! a pump runs,
//! and the objective is the energy cost `Σ_k Σ_pumps price · Δt_k · P` plus,
//! when given, the cost of the water drawn from each reservoir.
//!
//! A large network's program starts from a simulated schedule and keeps its
//! pumps and valves in the states they have there (see [`simulated`]).

use powerio_water::hydraulics::{
    HydraulicLink, HydraulicNode, HydraulicPumpEnergy, HydraulicSnapshot, HydraulicTank,
    ResistanceOptions,
};
use powerio_water::WaterNetwork;
use serde::{Deserialize, Serialize};

use super::power::{
    fit_errors, homologous_flows, pump_powers, settled, Centres, MAX_REFITS, REFIT_SPAN,
};
use crate::simulation::schedule_snapshots;

use super::simulated::{self, Simulated};
use super::{
    at_speeds, build_period, reported_speed, solve, Bases, Columns, LinkVars, NlpFormulation,
    Period, PumpEnergyProblem, Row, Solved, Term, WaterNlp, WaterNlpOptions, WATER_DENSITY,
};
use crate::content::{check_solvable, WaterFlowError};
use crate::control::{controlled, Monitor, SolveControl, WaterOutcome};
use crate::gga::GgaSolution;
use crate::progress::{emit, Flow, Progress, ProgressSink};
use crate::residuals::{check_solution, HydraulicResiduals};
use powerio_water::hydraulics::{NodeKind, GRAVITY};

/// The energy prices of a schedule.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub enum EnergyPrices {
    /// One per kWh in every period: the cost is the energy in kWh.
    Unit,
    /// One price per kWh for each period, for every pump.
    PerPeriod(Vec<f64>),
    /// Each pump's price from the network's `[ENERGY]` section at each
    /// period's start (its price, else the global one, on its pattern).
    /// A nonzero peak demand charge is unsupported.
    Network,
}

/// A pump schedule over the network's hydraulic time steps.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(default)]
pub struct PumpScheduleProblem {
    /// Efficiency, pressure floors, and the variable-speed pumps with their
    /// ranges, applied in every period.
    pub energy: PumpEnergyProblem,
    pub prices: EnergyPrices,
    /// Cost per m³ of water drawn from a reservoir, by reservoir ID, in the
    /// same currency as the prices (WaterModels.jl's extraction and
    /// treatment cost). Water a reservoir takes back is credited.
    pub water_costs: Vec<(String, f64)>,
    /// `None` covers the network's duration exactly, including a short
    /// final step. `Some(n)` overrides that duration with `n` full hydraulic
    /// steps. A zero-duration network requires an explicit positive count.
    pub periods: Option<usize>,
    /// Require every tank to end no lower than its initial level.
    pub tanks_recover: bool,
    pub resistance: ResistanceOptions,
}

/// The nonlinear schedule and its convex bound use the same period starts,
/// durations and prices. Only the final period can be shorter than `step`.
pub(crate) struct ScheduleHorizon<'a> {
    step: u64,
    duration: u64,
    pub(crate) snapshots: Vec<HydraulicSnapshot>,
    prices: &'a EnergyPrices,
    pub(crate) water_cost_at: Vec<f64>,
}

impl ScheduleHorizon<'_> {
    pub(crate) fn seconds(&self, k: usize) -> u64 {
        self.step.min(self.duration - self.snapshots[k].time)
    }

    pub(crate) fn price(&self, k: usize, li: usize) -> f64 {
        match self.prices {
            EnergyPrices::Unit => 1.0,
            EnergyPrices::PerPeriod(p) => p[k],
            EnergyPrices::Network => self.snapshots[k]
                .pump_energy
                .iter()
                .find(|e| e.link == li)
                .map_or(0.0, |e| e.price),
        }
    }
}

/// Both programs retain the whole series in memory while building the
/// solver matrices. Limit just the fixed snapshot records to 256 MiB
/// before expanding the network. IDs, curves and solver memory are extra.
fn snapshot_limit(nodes: usize, links: usize, tanks: usize, pumps: usize) -> usize {
    use std::mem::size_of;
    const BUDGET: usize = 256 * 1024 * 1024;
    let bytes = size_of::<HydraulicSnapshot>()
        .saturating_add(nodes.saturating_mul(size_of::<HydraulicNode>()))
        .saturating_add(links.saturating_mul(size_of::<HydraulicLink>()))
        .saturating_add(tanks.saturating_mul(size_of::<HydraulicTank>()))
        .saturating_add(pumps.saturating_mul(size_of::<HydraulicPumpEnergy>()));
    BUDGET / bytes
}

#[test]
fn snapshot_budget_accommodates_a_day_at_quarter_hour_intervals() {
    assert!(snapshot_limit(10_000, 15_000, 20, 100) >= 96);
}

impl PumpScheduleProblem {
    pub(crate) fn horizon(
        &self,
        net: &WaterNetwork,
    ) -> Result<ScheduleHorizon<'_>, WaterFlowError> {
        let step = net.times.effective_hydraulic_timestep();
        if step == 0 {
            return Err(WaterFlowError::Solver(
                "the hydraulic time step is zero".into(),
            ));
        }
        let too_long = || WaterFlowError::Solver("schedule is too long".into());
        let duration = match self.periods {
            Some(0) => return Err(WaterFlowError::Solver("no periods to schedule".into())),
            Some(n) => step.checked_mul(n as u64).ok_or_else(too_long)?,
            None => net.times.duration,
        };
        if duration == 0 {
            return Err(WaterFlowError::Solver(
                "the network duration is zero. Set periods to 1 for one full hydraulic step".into(),
            ));
        }
        let n_periods = usize::try_from(duration.div_ceil(step)).map_err(|_| too_long())?;
        let limit = snapshot_limit(
            net.junctions.len() + net.reservoirs.len() + net.tanks.len(),
            net.pipes.len() + net.pumps.len() + net.valves.len(),
            net.tanks.len(),
            net.pumps.len(),
        );
        if n_periods > limit {
            return Err(WaterFlowError::Solver(format!(
                "schedule is too long for this network ({n_periods} periods, at most {limit})"
            )));
        }
        // PowerIO adds the pattern offset to each period's start.
        let last_start = (n_periods - 1) as u64 * step;
        last_start
            .checked_add(net.times.pattern_start)
            .ok_or_else(too_long)?;
        // A peak charge depends on the maximum combined power across
        // periods. A sum of per-pump kWh costs would omit it entirely.
        if matches!(self.prices, EnergyPrices::Network) {
            let tariff = net
                .energy()
                .map_err(|e| WaterFlowError::Solver(e.to_string()))?;
            if tariff.demand_charge != 0.0 {
                return Err(WaterFlowError::Solver(
                    "cost scheduling does not support a nonzero DEMAND CHARGE. \
                     Choose energy (kWh) or supply per-period prices"
                        .into(),
                ));
            }
        }
        if let EnergyPrices::PerPeriod(prices) = &self.prices {
            if prices.len() != n_periods {
                return Err(WaterFlowError::Solver(format!(
                    "expected one energy price per period ({n_periods} required, {} supplied)",
                    prices.len()
                )));
            }
            if prices.iter().any(|p| !p.is_finite()) {
                return Err(WaterFlowError::Solver("nonfinite energy price".into()));
            }
        }
        let snapshots = schedule_snapshots(net, n_periods, step, self.resistance)?;
        for s in &snapshots {
            self.energy.validate(s)?;
            check_solvable(s, true)?;
            crate::content::refuse_pump_tables(s, "pump scheduling")?;
        }
        for t in &snapshots[0].tanks {
            if t.area.is_none() {
                return Err(WaterFlowError::Solver(format!(
                    "tank `{}` has a volume curve. Scheduling requires cylindrical tanks",
                    snapshots[0].nodes[t.node].id
                )));
            }
        }
        let water_cost_at = self.water_costs_at(&snapshots[0])?;
        Ok(ScheduleHorizon {
            step,
            duration,
            snapshots,
            prices: &self.prices,
            water_cost_at,
        })
    }

    fn water_costs_at(&self, snapshot: &HydraulicSnapshot) -> Result<Vec<f64>, WaterFlowError> {
        let mut water_cost_at = vec![0.0; snapshot.nodes.len()];
        let mut ids = std::collections::HashSet::new();
        for (id, cost) in &self.water_costs {
            if !cost.is_finite() || !ids.insert(id) {
                return Err(WaterFlowError::Solver(format!(
                    "invalid or duplicate water cost for {id}"
                )));
            }
            let i = snapshot
                .nodes
                .iter()
                .position(|n| n.id == *id && n.kind == NodeKind::Reservoir)
                .ok_or_else(|| {
                    WaterFlowError::Solver(format!(
                        "water cost names `{id}`, which is not a reservoir"
                    ))
                })?;
            water_cost_at[i] += cost;
        }
        Ok(water_cost_at)
    }
}

impl Default for PumpScheduleProblem {
    fn default() -> Self {
        Self {
            energy: PumpEnergyProblem::default(),
            prices: EnergyPrices::Unit,
            water_costs: Vec::new(),
            periods: None,
            tanks_recover: true,
            resistance: ResistanceOptions::default(),
        }
    }
}

/// The hydraulic state of one period.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct PeriodState {
    /// Seconds since the start.
    pub time: u64,
    /// Actual length of this period, s. Zero on older saved schedules,
    /// where every period lasted the nominal `step`.
    #[serde(default)]
    pub duration: u64,
    /// Flow on each snapshot link, m³/s.
    pub flows: Vec<f64>,
    /// Head at each snapshot node, m, tanks at the start of the period.
    pub heads: Vec<f64>,
    /// Emitter outflow at each node, m³/s.
    pub emitter_flows: Vec<f64>,
    /// Relative speed of each variable-speed pump.
    pub speeds: Vec<(String, f64)>,
    /// Power of every pump, W.
    pub pump_power: Vec<(String, f64)>,
    /// The independent check of this period's laws at its speeds.
    pub residuals: HydraulicResiduals,
}

/// One tank's head at the start of every period and at the end.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct TankTrajectory {
    pub tank: String,
    /// `periods + 1` heads, m.
    pub heads: Vec<f64>,
}

/// An optimised schedule.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct PumpScheduleSolution {
    pub formulation: NlpFormulation,
    /// The nominal hydraulic time step, s.
    pub step: u64,
    /// Total time covered by the schedule, s. Zero on older saved
    /// schedules, where the duration was `periods.len() * step`.
    #[serde(default)]
    pub duration: u64,
    /// Node and link order of every period's heads and flows.
    pub nodes: Vec<String>,
    pub links: Vec<String>,
    pub periods: Vec<PeriodState>,
    pub tanks: Vec<TankTrajectory>,
    /// Pump energy over the horizon, kWh.
    pub energy_kwh: f64,
    /// Energy cost plus water cost.
    pub cost: f64,
    /// The water cost alone.
    pub water_cost: f64,
    /// For each pump with an efficiency curve, the largest error of the
    /// power fit the objective minimised, relative to its peak power, over
    /// the periods the pump runs in.
    pub fit_errors: Vec<(String, f64)>,
    /// Refits of the curve-based power around the operating points after
    /// the first solve (zero without efficiency curves). At ten refits the
    /// operating points did not settle, and the schedule is the refit with
    /// the least exact cost.
    pub refits: usize,
    /// Largest violation of a tank balance, m³ (volume over one step).
    pub max_tank_residual: f64,
    pub iterations: usize,
    pub stage: Option<String>,
    pub pairs: usize,
}

/// Optimise pump speeds over the network's time steps with NC or NCD.
///
/// Nonconvex like [`optimize_pump_energy`](super::optimize_pump_energy):
/// a local solution of the fitted program, with cost evaluated on the
/// supplied efficiency curves. Tanks need a constant cross section.
/// At intermediate instants a tank with multiple connections keeps 1 mm
/// of clearance from either limit to avoid closing one of its links.
/// Initial levels and the terminal requirement retain their physical bounds.
pub fn optimize_pump_schedule(
    net: &WaterNetwork,
    formulation: NlpFormulation,
    problem: &PumpScheduleProblem,
    options: WaterNlpOptions,
) -> Result<PumpScheduleSolution, WaterFlowError> {
    pump_schedule(net, formulation, problem, options, None)
}

/// [`optimize_pump_schedule`], reporting to `progress`, which may stop it
/// ([`WaterFlowError::Stopped`]).
pub fn optimize_pump_schedule_with(
    net: &WaterNetwork,
    formulation: NlpFormulation,
    problem: &PumpScheduleProblem,
    options: WaterNlpOptions,
    progress: &ProgressSink,
) -> Result<PumpScheduleSolution, WaterFlowError> {
    pump_schedule(
        net,
        formulation,
        problem,
        options,
        Some(&Monitor::legacy(progress)),
    )
}

/// [`optimize_pump_schedule`] with a stop flag, shared limits and a solve observer.
///
/// # Errors
/// As [`optimize_pump_schedule`]. A stop is reported separately in [`WaterOutcome`].
pub fn optimize_pump_schedule_controlled(
    net: &WaterNetwork,
    formulation: NlpFormulation,
    problem: &PumpScheduleProblem,
    options: WaterNlpOptions,
    control: SolveControl,
) -> Result<WaterOutcome<PumpScheduleSolution>, WaterFlowError> {
    controlled(control, None, "Pump schedule", false, |progress| {
        pump_schedule(net, formulation, problem, options, Some(progress))
    })
}

/// How a schedule's program treats its pumps and valves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Method {
    /// Every on/off state is a complementarity pair the solver settles.
    Complementarity,
    /// Each state is held as a simulated horizon has it (see
    /// [`simulated`]).
    SimulatedStates,
}

/// Solve by complementarity, or where the program is large, by the simulated
/// states first: the pairs of a city's network do not converge. NCD always
/// takes complementarity.
pub(crate) fn pump_schedule(
    net: &WaterNetwork,
    formulation: NlpFormulation,
    problem: &PumpScheduleProblem,
    options: WaterNlpOptions,
    progress: Option<&Monitor>,
) -> Result<PumpScheduleSolution, WaterFlowError> {
    let horizon = problem.horizon(net)?;
    let solve = |method| schedule_by(&horizon, formulation, problem, options, method, progress);
    if formulation == NlpFormulation::Nc && simulated::is_large(&horizon.snapshots[0]) {
        match solve(Method::SimulatedStates) {
            Err(WaterFlowError::Stopped) => return Err(WaterFlowError::Stopped),
            Err(e) => {
                let message =
                    format!("no schedule from the simulated states ({e}). Trying complementarity");
                if emit(progress, &Progress::Phase(message)) == Flow::Stop {
                    return Err(WaterFlowError::Stopped);
                }
            }
            solved => return solved,
        }
    }
    solve(Method::Complementarity)
}

#[allow(clippy::too_many_lines)] // build, solve, and report, in order
fn schedule_by(
    horizon: &ScheduleHorizon,
    formulation: NlpFormulation,
    problem: &PumpScheduleProblem,
    options: WaterNlpOptions,
    method: Method,
    progress: Option<&Monitor>,
) -> Result<PumpScheduleSolution, WaterFlowError> {
    let energy = &problem.energy;
    let snapshots = &horizon.snapshots;
    let n_periods = snapshots.len();
    let tanks = &snapshots[0].tanks;
    let water_cost_at = &horizon.water_cost_at;
    let bases = Bases::of(snapshots);
    let Bases { q_base, h_base, .. } = bases;
    let last_dt = horizon.seconds(n_periods - 1) as f64;
    // The terminal level has no hydraulic equations, only a storage
    // balance. Scale it by a step of inflow so that projecting a nearly
    // active recovery bound does not turn a tiny head error into a large
    // volume error in the final period.
    let level_scale = |area: f64, k: usize| {
        if k == n_periods {
            (last_dt * q_base / area).min(h_base)
        } else {
            h_base
        }
    };
    // Scale all energy and water terms by the same cost unit, using the
    // longest period and the greatest absolute price per kWh.
    let base_dt = horizon.seconds(0) as f64;
    let max_price = snapshots
        .iter()
        .enumerate()
        .flat_map(|(k, s)| s.pump_energy.iter().map(move |e| (k, e.link)))
        .map(|(k, li)| horizon.price(k, li).abs())
        .fold(0.0, f64::max);
    let max_price = if max_price > 0.0 { max_price } else { 1.0 };
    let unit_cost = max_price * base_dt * WATER_DENSITY * GRAVITY * q_base * h_base / 3.6e6;
    // Simulated before the first build, once for every refit.
    let start = match method {
        Method::Complementarity => None,
        Method::SimulatedStates => {
            let message = "simulating the horizon for a start".to_owned();
            if emit(progress, &Progress::Phase(message)) == Flow::Stop {
                return Err(WaterFlowError::Stopped);
            }
            let seconds: Vec<f64> = (0..n_periods).map(|k| horizon.seconds(k) as f64).collect();
            Some(simulated::simulate(snapshots, energy, &seconds)?)
        }
    };
    // Build and solve the whole program; `centres[k]` are period k's pump
    // power refit centres, and `last` the solution they come from.
    let build_solve =
        |centres: &[Vec<Option<f64>>], last: Option<&[f64]>| -> Result<Built, WaterFlowError> {
            let mut cols = Columns::default();
            let mut rows: Vec<Row> = Vec::new();
            let mut pairs = Vec::new();

            // Tank heads at the start of periods 1..=K; period 0 starts at the
            // snapshot's fixed initial head.
            let tank_vars: Vec<Vec<usize>> = tanks
                .iter()
                .map(|t| {
                    // Net storage alone cannot detect flow through an empty or
                    // full tank. Keep through-flow away from EPANET's closing
                    // threshold. The relaxation keeps the wider physical range.
                    let through = snapshots[0]
                        .links
                        .iter()
                        .filter(|l| l.from == t.node || l.to == t.node)
                        .nth(1)
                        .is_some();
                    (1..=n_periods)
                        .map(|k| {
                            let clearance = if k < n_periods && through {
                                0.001_f64.min((t.max_head - t.min_head) / 4.0)
                            } else {
                                0.0
                            };
                            let lo = if k == n_periods && problem.tanks_recover {
                                t.min_head.max(t.initial_head)
                            } else {
                                t.min_head + clearance
                            };
                            let hi = t.max_head - clearance;
                            let scale = level_scale(t.area.unwrap_or(f64::NAN), k);
                            cols.add(lo / scale, hi / scale, t.initial_head.clamp(lo, hi) / scale)
                        })
                        .collect()
                })
                .collect();

            let mut periods = Vec::with_capacity(n_periods);
            let mut objective = Vec::new();
            for (k, snap) in snapshots.iter().enumerate() {
                let mut tank_heads = vec![None; snap.nodes.len()];
                if k > 0 {
                    for (t, vars) in tanks.iter().zip(&tank_vars) {
                        tank_heads[t.node] = Some(vars[k - 1]);
                    }
                }
                let period = build_period(
                    snap,
                    formulation,
                    Some(energy),
                    &tank_heads,
                    Centres {
                        flows: centres.get(k).map_or(&[][..], Vec::as_slice),
                        span: if start.is_some() {
                            simulated::REFIT_SPAN
                        } else {
                            REFIT_SPAN
                        },
                    },
                    bases,
                    &mut cols,
                    &mut rows,
                    &mut pairs,
                )?;
                let dt = horizon.seconds(k) as f64;
                for (li, terms) in &period.power {
                    let weight = horizon.price(k, *li) / max_price * (dt / base_dt);
                    objective.extend(terms.iter().map(|t| Term {
                        coef: t.coef * weight,
                        ..*t
                    }));
                }
                // Water drawn: the reservoir's net outflow over the step.
                for (l, vars) in snap.links.iter().zip(&period.link_vars) {
                    for (node, sign) in [(l.from, 1.0), (l.to, -1.0)] {
                        let mu = water_cost_at[node];
                        if mu == 0.0 {
                            continue;
                        }
                        let coef = sign * mu * dt * q_base / unit_cost;
                        match *vars {
                            LinkVars::Closed => {}
                            LinkVars::Signed(q) => objective.push(Term::linear(q, coef)),
                            LinkVars::Split { plus, minus } => {
                                objective.push(Term::linear(plus, coef));
                                objective.push(Term::linear(minus, -coef));
                            }
                        }
                    }
                }
                periods.push(period);
            }

            // Tank balances: ĥ_{k+1} − ĥ_k − (Δt_k Q / (A H)) · infloŵ_k = 0.
            for (j, t) in tanks.iter().enumerate() {
                let area = t.area.unwrap_or(f64::NAN);
                for (k, period) in periods.iter().enumerate() {
                    let c = horizon.seconds(k) as f64 * q_base / (area * h_base);
                    let mut terms = vec![Term::linear(
                        tank_vars[j][k],
                        level_scale(area, k + 1) / h_base,
                    )];
                    let mut rhs = 0.0;
                    if k == 0 {
                        rhs = t.initial_head / h_base;
                    } else {
                        terms.push(Term::linear(tank_vars[j][k - 1], -1.0));
                    }
                    for (l, vars) in snapshots[k].links.iter().zip(&period.link_vars) {
                        let sign = if l.to == t.node {
                            1.0
                        } else if l.from == t.node {
                            -1.0
                        } else {
                            continue;
                        };
                        match *vars {
                            LinkVars::Closed => {}
                            LinkVars::Signed(q) => terms.push(Term::linear(q, -c * sign)),
                            LinkVars::Split { plus, minus } => {
                                terms.push(Term::linear(plus, -c * sign));
                                terms.push(Term::linear(minus, c * sign));
                            }
                        }
                    }
                    rows.push(Row {
                        terms,
                        lo: rhs,
                        hi: rhs,
                    });
                }
            }

            let Some(Simulated {
                states,
                speeds,
                ends,
            }) = &start
            else {
                let nlp = WaterNlp::new(cols.x_l, cols.x_u, cols.x0, rows, objective);
                let solved = solve(nlp, pairs, formulation, options, None, progress)?;
                return Ok((solved, periods, tank_vars));
            };
            let Columns {
                mut x_l,
                mut x_u,
                mut x0,
            } = cols;
            for (k, (snap, period)) in snapshots.iter().zip(&periods).enumerate() {
                simulated::place(&mut x0, snap, period, &states[k], bases);
                for (var, speed) in period.speed_var.iter().zip(&speeds[k]) {
                    if let Some(v) = *var {
                        x0[v] = *speed;
                    }
                }
                for ((t, vars), end) in tanks.iter().zip(&tank_vars).zip(&ends[k]) {
                    x0[vars[k]] = end / level_scale(t.area.unwrap_or(f64::NAN), k + 1);
                }
            }
            simulated::hold(&pairs, &x0, &mut x_l, &mut x_u, &mut rows);
            simulated::stay_in_fits(&periods, q_base, &mut rows);
            if let Some(last) = last {
                x0.copy_from_slice(last);
            }
            for ((x, lo), hi) in x0.iter_mut().zip(&x_l).zip(&x_u) {
                *x = x.clamp(*lo, *hi);
            }
            let units = simulated::flow_units(snapshots, &periods, &x0, q_base);
            simulated::rescale(
                &units,
                &mut x0,
                &mut x_l,
                &mut x_u,
                &mut rows,
                &mut objective,
            );
            simulated::least_slopes(snapshots, &periods, &x0, &mut rows);
            let mut solved = solve(
                WaterNlp::new(x_l, x_u, x0, rows, objective),
                Vec::new(),
                formulation,
                options,
                Some(if last.is_some() {
                    simulated::REFIT_SETTINGS
                } else {
                    simulated::SETTINGS
                }),
                progress,
            )?;
            for (x, unit) in solved.x.iter_mut().zip(&units) {
                *x *= unit;
            }
            solved.stage = Some(simulated::STAGE.to_owned());
            solved.pairs = pairs.len();
            Ok((solved, periods, tank_vars))
        };

    // Solve, then refit each efficiency curve's power around every period's
    // operating point until they settle (no refit without a curve).
    // The exact cost of a solve: energy at the curve efficiencies plus water.
    let exact_cost = |x: &[f64], periods: &[Period]| -> Result<f64, WaterFlowError> {
        let mut total = 0.0;
        for (k, (snap, p)) in snapshots.iter().zip(periods).enumerate() {
            let dt = horizon.seconds(k) as f64;
            let flows = period_flows(p, x, q_base);
            let heads = period_heads(p, snap, x, h_base);
            for (li, l) in snap.links.iter().enumerate() {
                if let Some(law) = p.laws.get(li).and_then(Option::as_ref) {
                    let gain = heads[l.to] - heads[l.from];
                    let s = p.speed_var[li].map_or(1.0, |v| x[v]);
                    total += horizon.price(k, li) * law.power(flows[li], gain, s)? * dt / 3.6e6;
                }
                total += (water_cost_at[l.from] - water_cost_at[l.to]) * flows[li] * dt;
            }
        }
        if !total.is_finite() {
            return Err(WaterFlowError::Solver(
                "nonfinite schedule objective".into(),
            ));
        }
        Ok(total)
    };
    let mut last: Option<Vec<f64>> = None;
    let fit = |centres: &FlowCentres| {
        let built = build_solve(centres, last.as_deref())?;
        let (solved, periods, _) = &built;
        let cost = exact_cost(&solved.x, periods)?;
        let next = periods
            .iter()
            .map(|p| {
                homologous_flows(
                    &p.laws,
                    &period_flows(p, &solved.x, q_base),
                    &period_speeds(p, &solved.x),
                )
            })
            .collect();
        if start.is_some() {
            last = Some(solved.x.clone());
        }
        Ok(Fit { built, cost, next })
    };
    let gain = start.as_ref().map(|_| simulated::REFIT_GAIN);
    let Refitted {
        built: (solved, periods, tank_vars),
        centres,
        refits,
    } = refit(fit, gain, progress)?;
    let Solved {
        mut x,
        mut iterations,
        stage,
        pairs: n_pairs,
        ..
    } = solved;

    // The exact hydraulics of the speeds found, without the least slopes,
    // each tank carrying the level those flows give it.
    if let Some(start) = &start {
        let replay = Replay {
            snapshots,
            periods: &periods,
            tank_vars: &tank_vars,
            starts: &start.states,
            energy,
            recover: problem.tanks_recover,
            seconds: &|k| horizon.seconds(k) as f64,
            level_scale: &level_scale,
            bases,
        };
        x = match replay.run(&x) {
            // Flows far from the simulated ones leave the least slopes a loss
            // that adds up over the tanks. Solved again around the flows
            // found, they leave next to none.
            Err(WaterFlowError::Solver(_)) => {
                let (again, ..) = build_solve(&centres, Some(&x))?;
                iterations = again.iterations;
                replay.run(&again.x)?
            }
            replayed => replayed?,
        };
    }
    let tank_heads_at = |j: usize, k: usize| {
        if k == 0 {
            tanks[j].initial_head
        } else {
            x[tank_vars[j][k - 1]] * level_scale(tanks[j].area.unwrap_or(f64::NAN), k)
        }
    };
    let mut states = Vec::with_capacity(n_periods);
    let mut energy_kwh = 0.0;
    let mut cost = 0.0;
    let mut water_cost = 0.0;
    let mut max_tank_residual: f64 = 0.0;
    for (k, (snap, period)) in snapshots.iter().zip(&periods).enumerate() {
        let duration = horizon.seconds(k);
        let dt = duration as f64;
        let flows = period_flows(period, &x, q_base);
        let emitter_flows: Vec<f64> = period
            .emitter_var
            .iter()
            .map(|v| v.map_or(0.0, |e| x[e] * q_base))
            .collect();
        let heads = period_heads(period, snap, &x, h_base);
        let link_speeds = period_speeds(period, &x);
        let residuals = check_solution(
            &at_speeds(snap, &link_speeds),
            &flows,
            &heads,
            &emitter_flows,
        );
        let pump_power = pump_powers(snap, &period.laws, &flows, &heads, &link_speeds)?;
        for (id, watts) in &pump_power {
            let li = snap.links.iter().position(|l| l.id == *id).unwrap_or(0);
            let kwh = watts * dt / 3.6e6;
            energy_kwh += kwh;
            cost += horizon.price(k, li) * kwh;
        }
        for (l, q) in snap.links.iter().zip(&flows) {
            water_cost += (water_cost_at[l.from] - water_cost_at[l.to]) * q * dt;
        }
        // Each tank's balance, from the reported flows alone.
        for (j, t) in tanks.iter().enumerate() {
            check_tank_links(snap, t, tank_heads_at(j, k), &flows, k)?;
            let inflow = simulated::net_inflow(snap, &flows, t.node);
            let stored =
                t.area.unwrap_or(f64::NAN) * (tank_heads_at(j, k + 1) - tank_heads_at(j, k));
            max_tank_residual = max_tank_residual.max((stored - dt * inflow).abs());
        }
        let speeds = energy
            .speeds
            .iter()
            .map(|r| {
                let li = snap.links.iter().position(|l| l.id == r.pump);
                (
                    r.pump.clone(),
                    li.map_or(0.0, |li| reported_speed(snap, &link_speeds, li)),
                )
            })
            .collect();
        states.push(PeriodState {
            time: snap.time,
            duration,
            flows,
            heads,
            emitter_flows,
            speeds,
            pump_power,
            residuals,
        });
    }
    let trajectories = tanks
        .iter()
        .enumerate()
        .map(|(j, t)| TankTrajectory {
            tank: snapshots[0].nodes[t.node].id.clone(),
            heads: (0..=n_periods).map(|k| tank_heads_at(j, k)).collect(),
        })
        .collect();
    let fit_errors = {
        // The worst fit error of each pump over the periods it runs in.
        let mut worst: Vec<(String, f64)> = Vec::new();
        for (snap, (p, state)) in snapshots.iter().zip(periods.iter().zip(&states)) {
            for (id, e) in fit_errors(snap, &p.laws) {
                let li = snap.links.iter().position(|l| l.id == id).unwrap_or(0);
                if state.flows[li] <= 0.0 {
                    continue;
                }
                match worst.iter_mut().find(|w| w.0 == id) {
                    Some(w) => w.1 = w.1.max(e),
                    None => worst.push((id, e)),
                }
            }
        }
        worst
    };
    if !energy_kwh.is_finite() || !(cost + water_cost).is_finite() {
        return Err(WaterFlowError::Solver(
            "nonfinite schedule energy or cost".into(),
        ));
    }
    Ok(PumpScheduleSolution {
        formulation,
        step: horizon.step,
        duration: horizon.duration,
        nodes: snapshots[0].nodes.iter().map(|n| n.id.clone()).collect(),
        links: snapshots[0].links.iter().map(|l| l.id.clone()).collect(),
        periods: states,
        tanks: trajectories,
        energy_kwh,
        cost: cost + water_cost,
        water_cost,
        fit_errors,
        refits,
        max_tank_residual,
        iterations,
        stage,
        pairs: n_pairs,
    })
}

/// A solved schedule program: the solve, each period's parts, and the tank
/// head variables.
type Built = (Solved, Vec<Period>, Vec<Vec<usize>>);

/// The flow each pump's power is fitted around, by period and link.
type FlowCentres = Vec<Vec<Option<f64>>>;

/// One solve of the refit loop: its exact cost, and the centres its flows
/// give the next.
struct Fit<T> {
    built: T,
    cost: f64,
    next: FlowCentres,
}

/// The schedule [`refit`] keeps, with the centres it was built from.
struct Refitted<T> {
    built: T,
    centres: FlowCentres,
    refits: usize,
}

/// Solve, then refit around the flows found until they settle. Unsettled
/// after [`MAX_REFITS`], keep the solve that costs least.
///
/// With a `gain`, also stop once a refit lowers the cost by less than that
/// fraction, and let an earlier solve stand where a refit fails.
fn refit<T>(
    mut fit: impl FnMut(&FlowCentres) -> Result<Fit<T>, WaterFlowError>,
    gain: Option<f64>,
    progress: Option<&Monitor>,
) -> Result<Refitted<T>, WaterFlowError> {
    let mut centres = FlowCentres::new();
    let mut refits = 0;
    let mut best: Option<(f64, T, FlowCentres)> = None;
    loop {
        let Fit { built, cost, next } = match (fit(&centres), best.take()) {
            (Ok(found), kept) => {
                best = kept;
                found
            }
            (Err(e), Some((_, built, centres)))
                if gain.is_some() && !matches!(e, WaterFlowError::Stopped) =>
            {
                return Ok(Refitted {
                    built,
                    centres,
                    refits,
                });
            }
            (Err(e), _) => return Err(e),
        };
        let none = next.iter().flatten().all(Option::is_none);
        let same =
            centres.len() == next.len() && centres.iter().zip(&next).all(|(a, b)| settled(a, b));
        if none || same {
            return Ok(Refitted {
                built,
                centres,
                refits,
            });
        }
        let level =
            gain.is_some_and(|gain| best.as_ref().is_some_and(|b| b.0 - cost < gain * b.0.abs()));
        let kept = match best.take() {
            Some(kept) if kept.0 <= cost => kept,
            _ => (cost, built, centres),
        };
        if level || refits == MAX_REFITS {
            let (_, built, centres) = kept;
            return Ok(Refitted {
                built,
                centres,
                refits,
            });
        }
        best = Some(kept);
        refits += 1;
        if emit(progress, &Progress::Refit { refit: refits }) == Flow::Stop {
            return Err(WaterFlowError::Stopped);
        }
        centres = next;
    }
}

/// Refuse flow a tank limit would stop. At a limit EPANET checks each
/// incident link: a simultaneous inflow cannot make a withdrawal from an
/// empty tank replayable.
fn check_tank_links(
    snap: &HydraulicSnapshot,
    tank: &HydraulicTank,
    level: f64,
    flows: &[f64],
    period: usize,
) -> Result<(), WaterFlowError> {
    let empty = level <= tank.min_head + crate::simulation::LIMIT_TOLERANCE;
    let full = level >= tank.max_head - crate::simulation::LIMIT_TOLERANCE;
    for (link, &q) in snap.links.iter().zip(flows) {
        let into = if link.to == tank.node {
            q
        } else if link.from == tank.node {
            -q
        } else {
            continue;
        };
        if (empty && into < -1e-9) || (full && into > 1e-9) {
            return Err(WaterFlowError::Solver(format!(
                "period {period} needs flow on {} that a tank limit would stop",
                link.id
            )));
        }
    }
    Ok(())
}

/// The exact hydraulics of a schedule found from the simulated states.
struct Replay<'a> {
    snapshots: &'a [HydraulicSnapshot],
    periods: &'a [Period],
    tank_vars: &'a [Vec<usize>],
    /// Each period's simulated state, where GGA starts.
    starts: &'a [GgaSolution],
    energy: &'a PumpEnergyProblem,
    /// Whether tanks end no lower than they start.
    recover: bool,
    seconds: &'a dyn Fn(usize) -> f64,
    level_scale: &'a dyn Fn(f64, usize) -> f64,
    bases: Bases,
}

impl Replay<'_> {
    /// `found` with the heads and flows GGA gives at its speeds, each tank
    /// carrying the level those flows leave.
    ///
    /// # Errors
    /// [`WaterFlowError::Solver`] where the replay leaves demand unserved,
    /// passes a limit, or needs flow a tank limit would stop.
    fn run(&self, found: &[f64]) -> Result<Vec<f64>, WaterFlowError> {
        let within = |id: &str, by: f64| {
            if by <= simulated::REPLAY_TOLERANCE {
                return Ok(());
            }
            Err(WaterFlowError::Solver(format!(
                "replayed exactly, the schedule passes a limit at {id} by {by:.3} m"
            )))
        };
        let Bases { q_base, .. } = self.bases;
        let tanks = &self.snapshots[0].tanks;
        let mut level: Vec<f64> = tanks.iter().map(|t| t.initial_head).collect();
        let mut x = found.to_vec();
        for (k, (snap, period)) in self.snapshots.iter().zip(self.periods).enumerate() {
            let speeds = period_speeds(period, &x);
            let state = simulated::state_at(snap, &speeds, &level, Some(&self.starts[k].start))?;
            if let Some(&i) = state.disconnected.first() {
                return Err(WaterFlowError::Solver(format!(
                    "replayed exactly, period {k} leaves {} without a source for its demand",
                    snap.nodes[i].id
                )));
            }
            for (i, (node, head)) in snap.nodes.iter().zip(&state.heads).enumerate() {
                let defined = node.fixed_head.is_none() && !state.undefined_heads.contains(&i);
                if let Some(floor) = self.energy.floor(node).filter(|_| defined) {
                    within(&node.id, node.elevation + floor - head)?;
                }
            }
            simulated::place(&mut x, snap, period, &state, self.bases);
            let flows = period_flows(period, &x, q_base);
            let dt = (self.seconds)(k);
            for ((t, vars), h) in tanks.iter().zip(self.tank_vars).zip(&mut level) {
                check_tank_links(snap, t, *h, &flows, k)?;
                let area = t.area.unwrap_or(f64::NAN);
                *h += dt * simulated::net_inflow(snap, &flows, t.node) / area;
                let least = if k + 1 == self.snapshots.len() && self.recover {
                    t.initial_head.max(t.min_head)
                } else {
                    t.min_head
                };
                within(&snap.nodes[t.node].id, least - *h)?;
                within(&snap.nodes[t.node].id, *h - t.max_head)?;
                x[vars[k]] = *h / (self.level_scale)(area, k + 1);
            }
        }
        Ok(x)
    }
}

/// Each snapshot link's flow in a period, m³/s.
fn period_flows(period: &Period, x: &[f64], q_base: f64) -> Vec<f64> {
    period
        .link_vars
        .iter()
        .map(|v| match *v {
            LinkVars::Closed => 0.0,
            LinkVars::Signed(q) => x[q] * q_base,
            LinkVars::Split { plus, minus } => (x[plus] - x[minus]) * q_base,
        })
        .zip(&period.laws)
        .map(|(q, law)| {
            if law.is_some() {
                super::pump_flow(q)
            } else {
                q
            }
        })
        .collect()
}

/// Each snapshot link's relative speed in a period (one but for the
/// variable-speed pumps).
fn period_speeds(period: &Period, x: &[f64]) -> Vec<f64> {
    period
        .speed_var
        .iter()
        .map(|v| v.map_or(1.0, |v| x[v]))
        .collect()
}

/// Each snapshot node's head in a period, m (a tank at its period start).
fn period_heads(period: &Period, snap: &HydraulicSnapshot, x: &[f64], h_base: f64) -> Vec<f64> {
    snap.nodes
        .iter()
        .zip(&period.head_var)
        .map(|(n, v)| match (v, n.fixed_head) {
            (Some(v), _) => x[*v] * h_base,
            (None, Some(h)) => h,
            (None, None) => unreachable!("every node is fixed or a junction"),
        })
        .collect()
}

#[cfg(all(test, feature = "pounce"))]
mod tests {
    use super::super::{EfficiencyModel, PumpSpeedRange};
    use super::*;

    /// A pump fills a tank that feeds one zone through a loop of pipes and
    /// another through a pressure reducing valve that throttles. `P5` ends at
    /// a junction without demand, so nothing flows in it.
    const NETWORK: &str = "\
[JUNCTIONS]
J1  0  0
J2  0  100  d
J3  0  0
J4  5  20   d
J5  0  0

[RESERVOIRS]
R   0

[TANKS]
T   40  3  1  6  20  0  *

[PIPES]
P1  J1  J2  500  300  130  0  Open
P2  J2  T   200  300  130  0  Open
P3  J1  J3  400  300  130  0  Open
P4  J3  T   300  300  130  0  Open
P5  J3  J5  100  100  130  0  Open

[PUMPS]
PU  R  J1  HEAD C1

[VALVES]
V   J2  J4  200  PRV  25  0

[CURVES]
C1  200  60
E1  50   40
E1  200  75
E1  350  45

[PATTERNS]
d  1.0  1.5  0.5  1.0

[ENERGY]
Pump  PU  Efficiency  E1

[OPTIONS]
Units     CMH
Headloss  H-W

[TIMES]
Duration           4:00
Hydraulic Timestep 1:00
Pattern Timestep   1:00

[END]
";

    fn solve_by(
        method: Method,
        efficiency: EfficiencyModel,
        min_pressure: f64,
    ) -> Result<PumpScheduleSolution, WaterFlowError> {
        let net = powerio_water::inp::read_inp(NETWORK).unwrap().network;
        let problem = PumpScheduleProblem {
            energy: PumpEnergyProblem {
                efficiency,
                min_pressure,
                speeds: vec![PumpSpeedRange {
                    pump: "PU".into(),
                    min: 0.7,
                    max: 1.3,
                }],
                ..PumpEnergyProblem::default()
            },
            prices: EnergyPrices::PerPeriod(vec![1.0, 3.0, 1.0, 2.0]),
            ..PumpScheduleProblem::default()
        };
        schedule_by(
            &problem.horizon(&net).unwrap(),
            NlpFormulation::Nc,
            &problem,
            WaterNlpOptions::default(),
            method,
            None,
        )
    }

    #[test]
    fn simulated_states_agree_with_complementarity() {
        let constant = EfficiencyModel::Constant(0.75);
        let paired = solve_by(Method::Complementarity, constant.clone(), 0.0).unwrap();
        // Complementarity's cost with the efficiency curve, recorded: its
        // refits are slow.
        for (efficiency, cost) in [(constant, paired.cost), (EfficiencyModel::Network, 88.0356)] {
            let held = solve_by(Method::SimulatedStates, efficiency, 0.0).unwrap();
            eprintln!(
                "{cost} by complementarity, {} from the simulated states ({} iterations, {} refits)",
                held.cost, held.iterations, held.refits
            );
            assert_eq!(held.stage.as_deref(), Some(simulated::STAGE));
            assert!((held.cost - cost).abs() < 1e-3 * cost);
            // The replay leaves every law as exact as GGA solves it.
            assert!(held.max_tank_residual < 1e-6);
            for period in &held.periods {
                assert!(
                    period.residuals.max_head_residual < 1e-5,
                    "{:?}",
                    period.residuals
                );
                assert!(period.residuals.max_balance_residual < 1e-6);
                // The valve holds its set point: J4 at 5 m carries 25 m.
                assert!((period.heads[3] - 30.0).abs() < 1e-3);
            }
            let heads = &held.tanks[0].heads;
            assert!(heads
                .iter()
                .all(|h| (41.0 - 0.01..=46.0 + 0.01).contains(h)));
            assert!(heads[4] >= heads[0] - simulated::REPLAY_TOLERANCE);
        }
    }

    /// Replay the simulated horizon of `inp` as a schedule, with the link
    /// `shut` closed in the replay alone.
    fn replay(inp: &str, shut: Option<&str>) -> Result<Vec<f64>, WaterFlowError> {
        let net = powerio_water::inp::read_inp(inp).unwrap().network;
        let problem = PumpScheduleProblem {
            tanks_recover: false,
            ..PumpScheduleProblem::default()
        };
        let horizon = problem.horizon(&net).unwrap();
        let snapshots = &horizon.snapshots;
        let bases = Bases::of(snapshots);
        let (mut cols, mut rows, mut pairs) = (Columns::default(), Vec::new(), Vec::new());
        let tank_vars: Vec<Vec<usize>> = snapshots[0]
            .tanks
            .iter()
            .map(|_| snapshots.iter().map(|_| cols.add(0.0, 1.0, 0.0)).collect())
            .collect();
        let periods: Vec<Period> = snapshots
            .iter()
            .enumerate()
            .map(|(k, snap)| {
                let mut tank_heads = vec![None; snap.nodes.len()];
                for (t, vars) in snap.tanks.iter().zip(&tank_vars).filter(|_| k > 0) {
                    tank_heads[t.node] = Some(vars[k - 1]);
                }
                build_period(
                    snap,
                    NlpFormulation::Nc,
                    Some(&problem.energy),
                    &tank_heads,
                    Centres::near(&[]),
                    bases,
                    &mut cols,
                    &mut rows,
                    &mut pairs,
                )
                .unwrap()
            })
            .collect();
        let seconds: Vec<f64> = (0..snapshots.len())
            .map(|k| horizon.seconds(k) as f64)
            .collect();
        let start = simulated::simulate(snapshots, &problem.energy, &seconds).unwrap();
        let mut replayed = snapshots.clone();
        for link in replayed.iter_mut().flat_map(|s| &mut s.links) {
            if shut == Some(link.id.as_str()) {
                link.law = powerio_water::hydraulics::LinkLaw::Closed;
            }
        }
        Replay {
            snapshots: &replayed,
            periods: &periods,
            tank_vars: &tank_vars,
            starts: &start.states,
            energy: &problem.energy,
            recover: problem.tanks_recover,
            seconds: &|k| seconds[k],
            level_scale: &|_, _| 1.0,
            bases,
        }
        .run(&cols.x0)
    }

    /// `P2` is the only supply of `J2`.
    #[test]
    fn a_replay_that_leaves_demand_unserved_is_refused() {
        let inp = "\
[JUNCTIONS]
J1  0  10
J2  0  50

[RESERVOIRS]
R   50

[PIPES]
P1  R   J1  100  300  130  0  Open
P2  J1  J2  100  300  130  0  Open

[OPTIONS]
Units     CMH
Headloss  H-W

[TIMES]
Duration           2:00
Hydraulic Timestep 1:00

[END]
";
        replay(inp, None).unwrap();
        match replay(inp, Some("P2")) {
            Err(WaterFlowError::Solver(m)) => {
                assert!(m.contains("period 0 leaves J2 without a source"), "{m}");
            }
            other => panic!("{other:?}"),
        }
    }

    /// The first hour takes the tank 32 mm down, to 5 mm below its minimum;
    /// the second draws 3 mm more. Both levels are within the replay's
    /// tolerance, but the empty tank cannot supply the second.
    #[test]
    fn a_replay_that_draws_from_an_empty_tank_is_refused() {
        let inp = |least: f64| {
            format!(
                "\
[JUNCTIONS]
J   0  10  d

[TANKS]
T   40  3  {least}  6  20  0

[PIPES]
P   T  J  100  300  130  0  Open

[PATTERNS]
d  1.0  0.1

[OPTIONS]
Units     CMH
Headloss  H-W

[TIMES]
Duration           2:00
Hydraulic Timestep 1:00
Pattern Timestep   1:00

[END]
"
            )
        };
        replay(&inp(1.0), None).unwrap();
        match replay(&inp(2.973), None) {
            Err(WaterFlowError::Solver(m)) => {
                assert!(m.contains("period 1 needs flow on P"), "{m}");
            }
            other => panic!("{other:?}"),
        }
    }

    /// Refit through solves of these costs (`None` fails), each asking for
    /// the next whole number as its centre. Returns the solve kept, by
    /// index, and its centres.
    fn refitted(costs: &[Option<f64>]) -> (usize, FlowCentres) {
        let mut solves = 0;
        let fit = |_: &FlowCentres| {
            let built = solves;
            solves += 1;
            let cost = costs[built].ok_or_else(|| WaterFlowError::Solver("no fit".into()))?;
            Ok(Fit {
                built,
                cost,
                next: vec![vec![Some(solves as f64)]],
            })
        };
        let kept = refit(fit, Some(1e-3), None).unwrap();
        (kept.built, kept.centres)
    }

    #[test]
    fn a_kept_schedule_keeps_its_own_centres() {
        let around = |centre: f64| vec![vec![Some(centre)]];
        // A failed refit leaves the solve before it.
        assert_eq!(refitted(&[Some(9.0), Some(5.0), None]), (1, around(1.0)));
        // A dearer refit ends the loop on the cheaper one before it.
        assert_eq!(
            refitted(&[Some(9.0), Some(5.0), Some(6.0)]),
            (1, around(1.0))
        );
        // The first solve has no centres.
        assert_eq!(refitted(&[Some(9.0), None]), (0, FlowCentres::new()));
        // A refit that gains little is still the cheapest.
        assert_eq!(refitted(&[Some(9.0), Some(8.9999)]), (1, around(1.0)));
    }

    /// A line of `n` junctions from a reservoir: `2 n + 1` nodes and links.
    #[test]
    fn the_time_step_does_not_change_the_method() {
        let large = |n: usize, step: &str| {
            let mut inp = String::from("[RESERVOIRS]\nJ0 50\n[JUNCTIONS]\n");
            for i in 1..=n {
                inp += &format!("J{i} 0 0.01\n");
            }
            inp += "[PIPES]\n";
            for i in 1..=n {
                inp += &format!("P{i} J{} J{i} 10 300 130 0 Open\n", i - 1);
            }
            inp += &format!(
                "[OPTIONS]\nUnits CMH\nHeadloss H-W\n[TIMES]\nDuration 24:00\n\
                 Hydraulic Timestep {step}\n[END]\n"
            );
            let net = powerio_water::inp::read_inp(&inp).unwrap().network;
            let problem = PumpScheduleProblem::default();
            simulated::is_large(&problem.horizon(&net).unwrap().snapshots[0])
        };
        for step in ["1:00", "0:15"] {
            assert!(large(400, step));
            assert!(!large(399, step));
        }
    }

    #[test]
    fn a_floor_no_pump_can_reach_is_named() {
        // The shutoff head is 80 m (4/3 of the design head), so 135.2 m at
        // the highest speed.
        let floor = |p| solve_by(Method::Complementarity, EfficiencyModel::default(), p);
        match floor(140.0) {
            Err(WaterFlowError::Infeasible(m)) => {
                // J4 stands 5 m above the rest.
                assert!(m.contains("J4 is 9.80 m above"), "{m}");
            }
            other => panic!("{other:?}"),
        }
    }

    /// `J5` stands on a hill above every source, so no floor of zero can hold
    /// there; it has no demand.
    #[test]
    fn a_floor_only_where_water_is_drawn_leaves_a_dry_hill_alone() {
        let hill = NETWORK.replace("J5  0  0", "J5  200  0");
        let net = powerio_water::inp::read_inp(&hill).unwrap().network;
        let problem = |at_demand: bool| PumpScheduleProblem {
            energy: PumpEnergyProblem {
                floor_at_demand_only: at_demand,
                min_pressure: 20.0,
                speeds: vec![PumpSpeedRange {
                    pump: "PU".into(),
                    min: 0.7,
                    max: 1.3,
                }],
                ..PumpEnergyProblem::default()
            },
            ..PumpScheduleProblem::default()
        };
        let solve_with = |p: &PumpScheduleProblem| {
            optimize_pump_schedule(&net, NlpFormulation::Nc, p, WaterNlpOptions::default())
        };
        match solve_with(&problem(false)) {
            Err(WaterFlowError::Infeasible(m)) => assert!(m.contains("J5"), "{m}"),
            other => panic!("{other:?}"),
        }
        let solved = solve_with(&problem(true)).unwrap();
        for period in &solved.periods {
            // J2 and J4 draw water, at 0 and 5 m.
            assert!(period.heads[1] >= 20.0 - 1e-6 && period.heads[3] >= 25.0 - 1e-6);
            assert!(period.heads[4] < 200.0);
        }
        let options = crate::WaterFlowOptions::default();
        let bound = crate::pump_schedule_lower_bound(&net, &problem(true), options).unwrap();
        assert!(bound.lower_bound <= solved.cost * (1.0 + 1e-6));
        assert!(
            bound.lower_bound > 0.5 * solved.cost,
            "{bound:?} {}",
            solved.cost
        );
    }
}
