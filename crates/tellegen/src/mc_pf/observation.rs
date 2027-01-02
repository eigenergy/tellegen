//! Values recorded at each step of a simulation, and totals over its run.

use num_complex::Complex64;
use powerio::{McObservationRequest, McSequentialSimulation};
use serde::{Deserialize, Serialize};

use super::{
    element_port_current, passive_current, visit_load_voltages, McComplex, McPfSession,
    McSimulationStep, McStepStatus,
};

/// What a recorded number measures. The name ends in the unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum McQuantity {
    /// Voltage magnitude to ground.
    VoltageV,
    VoltageDeg,
    CurrentA,
    CurrentDeg,
    PW,
    QVar,
}

impl McQuantity {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::VoltageV => "voltage_v",
            Self::VoltageDeg => "voltage_deg",
            Self::CurrentA => "current_a",
            Self::CurrentDeg => "current_deg",
            Self::PW => "p_w",
            Self::QVar => "q_var",
        }
    }
}

/// One recorded number per step.
///
/// Currents and powers of lines, transformers and loads are positive into the
/// equipment. Those of a source are positive into the network.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct McChannel {
    pub quantity: McQuantity,
    /// Equipment as `kind.name`, or `None` for a voltage.
    pub element: Option<String>,
    pub bus: String,
    pub terminal: String,
    /// Position among the equipment's ports, set only if it has several ports
    /// at this terminal.
    pub port: Option<usize>,
}

impl std::fmt::Display for McChannel {
    /// For example `voltage_v[b1.2]` or `p_w[line.l1:b1.2]`.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}[", self.quantity.as_str())?;
        if let Some(element) = &self.element {
            write!(f, "{element}:")?;
        }
        write!(f, "{}.{}", self.bus, self.terminal)?;
        if let Some(port) = self.port {
            write!(f, "#{port}")?;
        }
        write!(f, "]")
    }
}

/// What to record, by the names in the case. Letter case is ignored, as in
/// OpenDSS.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(default, deny_unknown_fields)]
#[non_exhaustive]
pub struct McRecording {
    /// Buses whose terminal voltages to record. `all` takes every bus.
    pub voltages: Vec<String>,
    /// Equipment whose terminal currents and powers to record, as `KIND.NAME`
    /// with the kind `line`, `transformer`, `load` or `source`.
    pub flows: Vec<String>,
}

impl McRecording {
    /// These names as requests for [`McSimulationSession::observe`].
    ///
    /// [`McSimulationSession::observe`]: super::McSimulationSession::observe
    pub fn requests(
        &self,
        simulation: &McSequentialSimulation,
    ) -> Result<Vec<McObservationRequest>, String> {
        let network = simulation.network();
        let mut requests = Vec::new();
        if self.voltages.iter().any(|v| v.eq_ignore_ascii_case("all")) {
            requests.push(McObservationRequest::AllTerminalVoltages);
        } else if !self.voltages.is_empty() {
            let mut terminals = Vec::new();
            for name in &self.voltages {
                let bus = network
                    .buses()
                    .iter()
                    .find(|bus| bus.id.eq_ignore_ascii_case(name))
                    .ok_or_else(|| format!("the network has no bus `{name}`"))?;
                terminals.extend(bus.terminals.iter().map(|t| (bus.id.clone(), t.clone())));
            }
            requests.push(McObservationRequest::TerminalVoltages { terminals });
        }
        for flow in &self.flows {
            let (kind, name) = flow
                .split_once('.')
                .ok_or_else(|| format!("`{flow}` is not KIND.NAME, such as line.l1"))?;
            requests.push(match kind.to_ascii_lowercase().as_str() {
                "line" => McObservationRequest::LineFlows {
                    lines: named(kind, name, network.lines().iter().map(|l| &l.name))?,
                },
                "transformer" => McObservationRequest::TransformerFlows {
                    transformers: named(
                        kind,
                        name,
                        network.transformers().iter().map(|t| &t.name),
                    )?,
                },
                "load" => McObservationRequest::LoadPowers {
                    loads: named(kind, name, network.loads().iter().map(|l| &l.name))?,
                },
                "source" | "vsource" => McObservationRequest::SourcePowers {
                    sources: named(kind, name, network.sources().iter().map(|s| &s.name))?,
                },
                _ => {
                    return Err(format!(
                        "`{flow}`: flows are of a line, transformer, load or source"
                    ))
                }
            });
        }
        Ok(requests)
    }
}

/// The network's spelling of `name`, as the one-item list a request takes.
fn named<'a>(
    kind: &str,
    name: &str,
    mut names: impl Iterator<Item = &'a String>,
) -> Result<Vec<String>, String> {
    names
        .find(|candidate| candidate.eq_ignore_ascii_case(name))
        .map(|found| vec![found.clone()])
        .ok_or_else(|| format!("the network has no {kind} `{name}`"))
}

/// Where a recorded phasor is read in the prepared network.
#[derive(Clone, Copy, Debug)]
enum Site {
    Voltage(usize),
    Source(usize),
    /// A load's total current at one terminal, over all its branches.
    Load {
        load: usize,
        terminal: usize,
    },
    Element {
        element: usize,
        row: usize,
    },
}

/// The sites a simulation records, resolved once.
#[derive(Debug, Default)]
pub(super) struct Observer {
    sites: Vec<Site>,
    pub(super) channels: Vec<McChannel>,
}

impl Observer {
    pub(super) fn new(
        session: &McPfSession,
        requests: &[McObservationRequest],
    ) -> Result<Self, String> {
        let network = &session.prepared;
        let mut observer = Self::default();
        for request in requests {
            match request {
                McObservationRequest::AllTerminalVoltages => {
                    for i in 0..network.index.terminal_ids().len() {
                        observer.push(session, Site::Voltage(i), None, None);
                    }
                }
                McObservationRequest::TerminalVoltages { terminals } => {
                    for (bus, terminal) in terminals {
                        let i = network.index.resolve((bus, terminal))?;
                        observer.push(session, Site::Voltage(i), None, None);
                    }
                }
                McObservationRequest::SourcePowers { sources } => {
                    for name in sources {
                        observer.push_source(session, name)?;
                    }
                }
                McObservationRequest::LoadPowers { loads } => {
                    for name in loads {
                        observer.push_load(session, name)?;
                    }
                }
                McObservationRequest::LineFlows { lines } => {
                    for name in lines {
                        observer.push_element(session, "line", name)?;
                    }
                }
                McObservationRequest::TransformerFlows { transformers } => {
                    for name in transformers {
                        observer.push_element(session, "transformer", name)?;
                    }
                }
                // Every step and the totals already carry these.
                McObservationRequest::SummaryEnergyAndLosses => {}
                other => return Err(format!("observation {other:?} is not supported")),
            }
        }
        Ok(observer)
    }

    fn push_source(&mut self, session: &McPfSession, name: &str) -> Result<(), String> {
        let before = self.sites.len();
        for (k, source) in session.prepared.source_terminals.iter().enumerate() {
            if source.source == name {
                let element = format!("source.{name}");
                self.push(session, Site::Source(k), Some(element), None);
            }
        }
        found(before < self.sites.len(), "source", name)
    }

    fn push_load(&mut self, session: &McPfSession, name: &str) -> Result<(), String> {
        let position = session.prepared.loads.iter().position(|l| l.name == name);
        found(position.is_some(), "load", name)?;
        let load = position.unwrap_or_default();
        let mut terminals: Vec<usize> = Vec::new();
        for &(i, _) in session.prepared.loads[load].incidence.iter().flatten() {
            if !terminals.contains(&i) {
                terminals.push(i);
            }
        }
        for terminal in terminals {
            let element = format!("load.{name}");
            let site = Site::Load { load, terminal };
            self.push(session, site, Some(element), None);
        }
        Ok(())
    }

    fn push_element(
        &mut self,
        session: &McPfSession,
        kind: &str,
        name: &str,
    ) -> Result<(), String> {
        let elements = &session.prepared.elements;
        let position = elements
            .iter()
            .position(|e| e.kind == kind && e.name == name);
        found(position.is_some(), kind, name)?;
        let element = position.unwrap_or_default();
        let terminals = &elements[element].terminals;
        for (row, i) in terminals.iter().enumerate() {
            let repeated = terminals.iter().filter(|&other| other == i).count() > 1;
            self.push(
                session,
                Site::Element { element, row },
                Some(format!("{kind}.{name}")),
                repeated.then_some(row),
            );
        }
        Ok(())
    }

    fn push(
        &mut self,
        session: &McPfSession,
        site: Site,
        element: Option<String>,
        port: Option<usize>,
    ) {
        let network = &session.prepared;
        let (position, quantities): (usize, &[McQuantity]) = match site {
            Site::Voltage(i) => (i, &[McQuantity::VoltageV, McQuantity::VoltageDeg]),
            Site::Source(k) => (network.source_terminals[k].index, PORT),
            Site::Load { terminal, .. } => (terminal, PORT),
            Site::Element { element, row } => (network.elements[element].terminals[row], PORT),
        };
        let (bus, terminal) = &network.index.terminal_ids()[position];
        self.sites.push(site);
        for &quantity in quantities {
            self.channels.push(McChannel {
                quantity,
                element: element.clone(),
                bus: bus.clone(),
                terminal: terminal.clone(),
                port,
            });
        }
    }

    /// One number per channel, in channel order, at the session's solution.
    pub(super) fn read(&self, session: &McPfSession) -> Result<Vec<f64>, String> {
        let network = &session.prepared;
        let voltage = &session.state.voltage;
        let mut values = Vec::with_capacity(self.channels.len());
        for &site in &self.sites {
            let (position, current) = match site {
                Site::Voltage(i) => {
                    let (magnitude, angle) = voltage[i].to_polar();
                    values.extend([magnitude, angle.to_degrees()]);
                    continue;
                }
                Site::Source(k) => {
                    let i = network.source_terminals[k].index;
                    let passive = passive_current(network, voltage, i);
                    (i, passive + session.state.load_current[i])
                }
                Site::Load { load, terminal } => {
                    let load = &network.loads[load];
                    let mut total = Complex64::default();
                    for (branch, incidence) in load.incidence.iter().enumerate() {
                        for &(i, c) in incidence {
                            if i == terminal {
                                total += c.conj()
                                    * load.branch_current(branch, voltage, &session.options)?;
                            }
                        }
                    }
                    (terminal, total)
                }
                Site::Element { element, row } => {
                    let element = &network.elements[element];
                    let ports: Vec<_> = element.terminals.iter().map(|&i| voltage[i]).collect();
                    let current = element_port_current(element, row, &ports);
                    (element.terminals[row], current)
                }
            };
            let power = voltage[position] * current.conj();
            let (magnitude, angle) = current.to_polar();
            values.extend([magnitude, angle.to_degrees(), power.re, power.im]);
        }
        Ok(values)
    }
}

/// The quantities of a current-carrying port.
const PORT: &[McQuantity] = &[
    McQuantity::CurrentA,
    McQuantity::CurrentDeg,
    McQuantity::PW,
    McQuantity::QVar,
];

fn found(found: bool, kind: &str, name: &str) -> Result<(), String> {
    if found {
        Ok(())
    } else {
        Err(format!("the prepared network has no {kind} `{name}`"))
    }
}

/// The elements PowerIO made from the impedance of an OpenDSS source: lines
/// it names `_pio_vsource_*`, leaving the bus of an ideal source.
pub(super) fn source_impedances(session: &McPfSession) -> Vec<usize> {
    let network = &session.prepared;
    let buses: Vec<&str> = network
        .source_terminals
        .iter()
        .map(|s| network.index.terminal_ids()[s.index].0.as_str())
        .collect();
    let elements = network.elements.iter().enumerate();
    elements
        .filter(|(_, e)| {
            e.kind == "line"
                && e.name.to_ascii_lowercase().starts_with("_pio_vsource_")
                && e.terminals
                    .first()
                    .is_some_and(|&i| buses.contains(&network.index.terminal_ids()[i].0.as_str()))
        })
        .map(|(k, _)| k)
        .collect()
}

/// Power absorbed by these elements, VA.
pub(super) fn absorbed_power(session: &McPfSession, elements: &[usize]) -> Complex64 {
    let voltage = &session.state.voltage;
    let mut total = Complex64::default();
    for &k in elements {
        let element = &session.prepared.elements[k];
        let ports: Vec<_> = element.terminals.iter().map(|&i| voltage[i]).collect();
        for (row, v) in ports.iter().enumerate() {
            total += v * element_port_current(element, row, &ports).conj();
        }
    }
    total
}

/// Power absorbed by all loads, VA.
pub(super) fn load_power(session: &McPfSession) -> Result<Complex64, String> {
    let voltage = &session.state.voltage;
    let mut total = Complex64::default();
    for load in &session.prepared.loads {
        for branch in 0..load.power.len() {
            let current = load.branch_current(branch, voltage, &session.options)?;
            total += load.branch_voltage(branch, voltage) * current.conj();
        }
    }
    Ok(total)
}

/// A load voltage and when it occurred.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct McVoltageExtreme {
    pub voltage_pu: f64,
    pub load: String,
    pub branch: usize,
    pub bus: String,
    pub step_index: u64,
    /// Time the step's loads were sampled, seconds.
    pub sample_time_s: f64,
}

/// A source power and when it occurred.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct McPowerExtreme {
    pub p_w: f64,
    pub step_index: u64,
    /// Time the step's loads were sampled, seconds.
    pub sample_time_s: f64,
}

/// Totals over the completed steps of a simulation.
///
/// Energies hold each step's power for the whole step, in watt-hours (`re`)
/// and var-hours (`im`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct McSimulationTotals {
    pub steps: u64,
    pub duration_s: f64,
    /// Steps that converged only with lower damping.
    pub retried_steps: u64,
    /// Energy the sources delivered to the feeder, after the loss in their
    /// own impedance.
    pub source_energy_wh: McComplex,
    pub load_energy_wh: McComplex,
    /// Energy into lines, transformers, capacitors and shunts.
    pub loss_energy_wh: McComplex,
    /// Energy lost in the impedance of OpenDSS sources, in neither figure
    /// above.
    pub source_impedance_loss_wh: McComplex,
    pub peak_source_power: Option<McPowerExtreme>,
    /// Lowest and highest voltage across a load branch, per unit of the
    /// load's nominal voltage.
    pub lowest_load_voltage: Option<McVoltageExtreme>,
    pub highest_load_voltage: Option<McVoltageExtreme>,
    /// Time with at least one load outside `v_min_pu` to `v_max_pu`.
    pub outside_voltage_band_s: f64,
}

impl McSimulationTotals {
    pub(super) fn add(&mut self, step: &McSimulationStep, session: &McPfSession) {
        let seconds = step.schedule.interval_duration.as_seconds_f64();
        let sample_time_s = step.schedule.sample_time.as_seconds_f64();
        let step_index = step.schedule.step_index;
        let hours = seconds / 3600.0;
        let summary = &step.summary;
        self.steps += 1;
        self.duration_s += seconds;
        self.retried_steps += u64::from(step.status != McStepStatus::Converged);
        for (energy, power) in [
            (&mut self.source_energy_wh, step.source_power),
            (&mut self.load_energy_wh, step.load_power),
            (&mut self.loss_energy_wh, step.loss_power),
            (
                &mut self.source_impedance_loss_wh,
                step.source_impedance_loss,
            ),
        ] {
            energy.re += power.re * hours;
            energy.im += power.im * hours;
        }
        let p_w = step.source_power.re;
        if self.peak_source_power.is_none_or(|peak| p_w > peak.p_w) {
            self.peak_source_power = Some(McPowerExtreme {
                p_w,
                step_index,
                sample_time_s,
            });
        }
        if !summary.voltage_valid {
            self.outside_voltage_band_s += seconds;
        }
        let lowest = self.lowest_load_voltage.as_ref().map(|v| v.voltage_pu);
        let highest = self.highest_load_voltage.as_ref().map(|v| v.voltage_pu);
        // Most steps set no new extreme; look for the load only when one does.
        let below = |pu: f64| lowest.is_none_or(|low| pu < low);
        let above = |pu: f64| highest.is_none_or(|high| pu > high);
        let new_low = summary.min_voltage_pu.filter(|&pu| below(pu));
        let new_high = summary.max_voltage_pu.filter(|&pu| above(pu));
        if new_low.is_none() && new_high.is_none() {
            return;
        }
        visit_load_voltages(
            &session.prepared,
            &session.state.voltage,
            &session.options,
            |load, branch, _, _, pu, _| {
                let extreme = || {
                    Some(McVoltageExtreme {
                        voltage_pu: pu,
                        load: load.name.clone(),
                        branch,
                        bus: load.bus.clone(),
                        step_index,
                        sample_time_s,
                    })
                };
                if new_low == Some(pu) {
                    self.lowest_load_voltage = extreme();
                }
                if new_high == Some(pu) {
                    self.highest_load_voltage = extreme();
                }
            },
        );
    }
}
