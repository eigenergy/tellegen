//! Sequential simulation of scheduled loads on one fixed network.
//!
//! PowerIO evaluates the load schedules; a single [`McPfSession`] solves each
//! step from the previous step's voltages with the same factorization.

use num_complex::Complex64;
use powerio::{McObservationRequest, McSequentialSimulation, McStepSchedule};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use super::observation::{
    absorbed_power, load_power, source_impedances, McChannel, McSimulationTotals, Observer,
};
use super::{
    input, profile_now, validate_options, McComplex, McPfOptions, McPfSession, McPfSummary,
};

/// Settings of a [`McSimulationSession`].
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(default, deny_unknown_fields)]
#[non_exhaustive]
pub struct McSimulationOptions {
    /// The power-flow options every step starts with.
    pub power_flow: McPfOptions,
    /// How often a step that does not converge is tried again. Each retry
    /// starts from the last converged step, halves the damping factor and
    /// doubles the iteration limit, since a damped iteration moves less far.
    /// The next step returns to the options in `power_flow`.
    pub max_retries: u32,
}

/// Retries beyond this leave a damping factor too small to be useful.
const MAX_RETRIES: u32 = 10;

impl Default for McSimulationOptions {
    fn default() -> Self {
        Self {
            power_flow: McPfOptions::default(),
            max_retries: 3,
        }
    }
}

impl McSimulationOptions {
    fn attempts(&self) -> Result<Vec<McPfOptions>, String> {
        validate_options(&self.power_flow)?;
        if self.max_retries > MAX_RETRIES {
            return Err(format!(
                "a simulation step allows at most {MAX_RETRIES} retries"
            ));
        }
        let mut options = self.power_flow;
        let mut attempts = vec![options];
        for _ in 0..self.max_retries {
            options.damping /= 2.0;
            options.max_iterations = options.max_iterations.saturating_mul(2);
            attempts.push(options);
        }
        Ok(attempts)
    }
}

/// How a completed step converged.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum McStepStatus {
    /// With the requested options.
    Converged,
    /// Only after lowering the damping factor.
    ConvergedWithLowerDamping,
}

/// One completed simulation step.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct McSimulationStep {
    /// Step index, the time the loads were sampled, and the clock afterwards.
    pub schedule: McStepSchedule,
    pub status: McStepStatus,
    /// Power-flow attempts, 1 unless the step was retried.
    pub attempts: usize,
    /// Damping factor of the attempt that converged.
    pub damping: f64,
    /// Iterations of the attempt that converged.
    pub iterations: usize,
    /// Power the sources deliver to the feeder, VA, after the loss in their
    /// own impedance.
    pub source_power: McComplex,
    /// Power absorbed by all loads, VA.
    pub load_power: McComplex,
    /// Power absorbed by lines, transformers, capacitors and shunts, VA.
    pub loss_power: McComplex,
    /// Power absorbed by the impedance of OpenDSS sources, VA, in neither
    /// `source_power` nor `loss_power`.
    pub source_impedance_loss: McComplex,
    /// The power-flow summary. Its source power and loss are those of the
    /// ideal source voltages, so both include `source_impedance_loss`.
    pub summary: McPfSummary,
    /// The recorded values, one per [`McSimulationSession::channels`] entry.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub values: Vec<f64>,
}

/// The step that stopped a simulation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct McStepFailure {
    pub step_index: u64,
    /// Time the step's loads were sampled, seconds.
    pub sample_time_s: f64,
    /// Every damping factor tried, in order.
    pub damping: Vec<f64>,
    /// Why the last attempt failed.
    pub message: String,
}

impl std::fmt::Display for McStepFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "simulation step {} at {} s failed with damping {:?}: {}",
            self.step_index, self.sample_time_s, self.damping, self.message
        )
    }
}

impl std::error::Error for McStepFailure {}

/// Where a simulation stands.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum McSimulationStatus {
    /// Steps remain.
    Running,
    /// Every requested step is complete.
    Finished,
    /// A step failed. The steps before it stand.
    Failed(McStepFailure),
}

/// The steps one [`McSimulationSession::run`] call completed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct McSimulationChunk {
    pub steps: Vec<McSimulationStep>,
    /// Status after the last of `steps`.
    pub status: McSimulationStatus,
}

/// A PowerIO sequential simulation being solved step by step.
///
/// Loads follow their schedules; sources, taps and every other device stay at
/// their written settings. The network is prepared and factored once. Each
/// step starts from the voltages of the step before it.
///
/// Every step carries its summary, and [`Self::totals`] adds up energy and
/// extremes. Call [`Self::observe`] to record voltages, currents and powers as
/// well. Nothing else is stored, so a long run does not grow in memory unless
/// the caller keeps its steps.
#[derive(Debug)]
pub struct McSimulationSession {
    simulation: McSequentialSimulation,
    power_flow: McPfSession,
    /// What each step tries, in order.
    attempts: Vec<McPfOptions>,
    /// Prepared load and branch of each PowerIO load branch.
    slots: Vec<(usize, usize)>,
    /// Branch count of each prepared load.
    branch_counts: Vec<usize>,
    /// Prepared elements that are the impedance of an OpenDSS source.
    source_impedances: Vec<usize>,
    /// Evaluated powers, in PowerIO load-branch order.
    sampled: Vec<(f64, f64)>,
    /// Step 0, solved while preparing and not yet handed out.
    first: Option<McSimulationStep>,
    observer: Observer,
    totals: McSimulationTotals,
    completed: u64,
    failure: Option<McStepFailure>,
}

impl McSimulationSession {
    /// [`Self::new`] for an imported module. Also refuses an import that
    /// reported unsupported or lost data.
    pub fn from_module(
        module: &powerio::PioModule<McSequentialSimulation>,
        options: McSimulationOptions,
    ) -> Result<Self, String> {
        input::reject_lossy_diagnostics(module)?;
        Self::new(module.value().clone(), options)
    }

    /// Prepare and factor the network, and solve the first step.
    ///
    /// [`Self::step`] or [`Self::run`] returns that step. Fails if the
    /// simulation has no steps, if the network holds equipment the power flow
    /// does not support, or if the first step does not converge.
    pub fn new(
        simulation: McSequentialSimulation,
        options: McSimulationOptions,
    ) -> Result<Self, String> {
        let attempts = options.attempts()?;
        if !simulation.settings().controls_off {
            return Err("sequential simulation supports controls off only".to_owned());
        }
        if simulation.settings().step_count == 0 {
            return Err("sequential simulation has no steps".to_owned());
        }
        let schedule = simulation.step_schedule(0).map_err(|e| e.to_string())?;
        let (instance, _) = simulation
            .to_mc_ac_pf_at(schedule.sample_time)
            .map_err(|e| e.to_string())?;
        input::validate_mc_network(instance.network())?;
        let (power_flow, used) = McPfSession::prepare(instance, &attempts, true)
            .map_err(|error| format!("simulation step 0 could not be solved: {error}"))?;
        let (slots, branch_counts) = load_slots(&simulation, &power_flow)?;
        let source_impedances = source_impedances(&power_flow);
        let first = completed_step(schedule, used, &power_flow, &source_impedances)?;
        Ok(Self {
            sampled: vec![(0.0, 0.0); slots.len()],
            simulation,
            power_flow,
            attempts,
            slots,
            branch_counts,
            source_impedances,
            first: Some(first),
            observer: Observer::default(),
            totals: McSimulationTotals::default(),
            completed: 0,
            failure: None,
        })
    }

    pub fn simulation(&self) -> &McSequentialSimulation {
        &self.simulation
    }

    /// The power flow at the last converged step: voltages, currents and the
    /// full result. Before the first [`Self::step`] it already holds step 0.
    /// After a failure it holds the step before the failed one.
    pub fn power_flow(&self) -> &McPfSession {
        &self.power_flow
    }

    /// Record these values at every step, in place of any earlier request.
    ///
    /// The simulation's own requests are not recorded unless they are passed
    /// here (`simulation().observations()`): an OpenDSS import asks for every
    /// terminal voltage, which is large for a long run. Fails once a step has
    /// been taken, so that every step has the same channels.
    pub fn observe(&mut self, requests: &[McObservationRequest]) -> Result<(), String> {
        if self.completed > 0 || self.failure.is_some() {
            return Err("choose the values to record before the first step".to_owned());
        }
        self.observer = Observer::new(&self.power_flow, requests)?;
        Ok(())
    }

    /// What each entry of [`McSimulationStep::values`] holds.
    pub fn channels(&self) -> &[McChannel] {
        &self.observer.channels
    }

    /// Totals over the completed steps.
    pub fn totals(&self) -> &McSimulationTotals {
        &self.totals
    }

    pub fn completed_steps(&self) -> u64 {
        self.completed
    }

    pub fn status(&self) -> McSimulationStatus {
        match &self.failure {
            Some(failure) => McSimulationStatus::Failed(failure.clone()),
            None if self.completed == self.simulation.settings().step_count => {
                McSimulationStatus::Finished
            }
            None => McSimulationStatus::Running,
        }
    }

    /// Solve the next step, or return `None` when all steps are complete.
    ///
    /// A step that fails every attempt stops the simulation: the last
    /// converged step is retained and every later call returns the same failure.
    pub fn step(&mut self) -> Result<Option<McSimulationStep>, McStepFailure> {
        if let Some(failure) = &self.failure {
            return Err(failure.clone());
        }
        if self.completed == self.simulation.settings().step_count {
            return Ok(None);
        }
        let mut step = match self.first.take() {
            Some(step) => step,
            None => self.solve(self.completed).inspect_err(|failure| {
                self.failure = Some(failure.clone());
            })?,
        };
        match self.observer.read(&self.power_flow) {
            Ok(values) => step.values = values,
            Err(message) => {
                let failure = McStepFailure {
                    step_index: self.completed,
                    sample_time_s: step.schedule.sample_time.as_seconds_f64(),
                    damping: vec![step.damping],
                    message,
                };
                self.failure = Some(failure.clone());
                return Err(failure);
            }
        }
        self.totals.add(&step, &self.power_flow);
        self.completed += 1;
        Ok(Some(step))
    }

    /// Solve up to `max_steps` further steps, stopping early at the end of the
    /// simulation or at a failure.
    pub fn run(&mut self, max_steps: usize) -> McSimulationChunk {
        let mut steps = Vec::new();
        while steps.len() < max_steps {
            match self.step() {
                Ok(Some(step)) => steps.push(step),
                Ok(None) | Err(_) => break,
            }
        }
        McSimulationChunk {
            steps,
            status: self.status(),
        }
    }

    fn solve(&mut self, step_index: u64) -> Result<McSimulationStep, McStepFailure> {
        let started = profile_now();
        let mut failure = McStepFailure {
            step_index,
            sample_time_s: 0.0,
            damping: Vec::new(),
            message: String::new(),
        };
        let schedule = match self.simulation.step_schedule(step_index) {
            Ok(schedule) => schedule,
            Err(error) => {
                failure.message = error.to_string();
                return Err(failure);
            }
        };
        failure.sample_time_s = schedule.sample_time.as_seconds_f64();
        if let Err(error) = self
            .simulation
            .evaluate_loads_into(schedule.sample_time, &mut self.sampled)
        {
            failure.message = error.to_string();
            return Err(failure);
        }
        let mut power: Vec<Vec<Complex64>> = self
            .branch_counts
            .iter()
            .map(|&count| vec![Complex64::default(); count])
            .collect();
        for (&(load, branch), &(p_w, q_var)) in self.slots.iter().zip(&self.sampled) {
            power[load][branch] = Complex64::new(p_w, q_var);
        }
        match self.power_flow.solve_powers(power, &self.attempts, started) {
            Ok(used) => completed_step(schedule, used, &self.power_flow, &self.source_impedances)
                .map_err(|message| {
                    failure.damping = vec![self.power_flow.options().damping];
                    failure.message = message;
                    failure
                }),
            Err(message) => {
                failure.damping = self.attempts.iter().map(|o| o.damping).collect();
                failure.message = message;
                Err(failure)
            }
        }
    }
}

fn completed_step(
    schedule: McStepSchedule,
    used: usize,
    power_flow: &McPfSession,
    source_impedances: &[usize],
) -> Result<McSimulationStep, String> {
    let summary = power_flow.summary().clone();
    let behind_source = absorbed_power(power_flow, source_impedances);
    let feeder = |p: McComplex| (Complex64::new(p.re, p.im) - behind_source).into();
    Ok(McSimulationStep {
        schedule,
        status: if used == 0 {
            McStepStatus::Converged
        } else {
            McStepStatus::ConvergedWithLowerDamping
        },
        attempts: used + 1,
        damping: power_flow.options().damping,
        iterations: summary.iterations,
        source_power: feeder(summary.source_power_into_network),
        load_power: load_power(power_flow)?.into(),
        loss_power: feeder(summary.passive_loss),
        source_impedance_loss: behind_source.into(),
        summary,
        values: Vec::new(),
    })
}

/// The prepared load and branch each PowerIO load branch drives, and the
/// branch count of each prepared load. Every prepared branch must be driven.
#[allow(clippy::type_complexity)]
fn load_slots(
    simulation: &McSequentialSimulation,
    power_flow: &McPfSession,
) -> Result<(Vec<(usize, usize)>, Vec<usize>), String> {
    let index = power_flow.load_index.as_ref().map_err(Clone::clone)?;
    let branch_counts: Vec<usize> = power_flow.base_power.iter().map(Vec::len).collect();
    let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
    let mut slots = Vec::with_capacity(simulation.load_branches().len());
    for branch in simulation.load_branches() {
        let name = branch.id.load();
        let &load = index
            .get(name)
            .ok_or_else(|| format!("scheduled load `{name}` is not in the prepared network"))?;
        // PowerIO lists a load's branches in the order of its powers.
        let position = seen.entry(name).or_default();
        slots.push((load, *position));
        *position += 1;
    }
    for (name, &load) in index {
        let scheduled = seen.get(name.as_str()).copied().unwrap_or(0);
        if scheduled != branch_counts[load] {
            return Err(format!(
                "load `{name}` has {} branches but {scheduled} scheduled powers",
                branch_counts[load]
            ));
        }
    }
    Ok((slots, branch_counts))
}
