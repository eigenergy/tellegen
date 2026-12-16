//! Keep numerical errors, missing equipment and unchecked limits distinct.
use super::*;
use powerio_prob::LinDist3FlowPreparationActionKind as Action;
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum FindingGroup {
    Changed,
    Omitted,
    Representation,
    Applicability,
    Unmodeled,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Finding {
    pub group: FindingGroup,
    pub code: String,
    pub message: String,
    pub source: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct VoltageError {
    pub bus: String,
    pub terminal: String,
    pub estimate_v: f64,
    pub checked_v: f64,
    pub error_v: f64,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct LineError {
    pub kind: Edge,
    pub device: String,
    pub conductor: usize,
    pub from_current_error_a: f64,
    pub to_current_error_a: f64,
    pub from_active_error_w: f64,
    pub from_reactive_error_var: f64,
    pub to_active_error_w: f64,
    pub to_reactive_error_var: f64,
}

#[derive(Debug, Clone, Default, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Analysis {
    pub device_bounds: Vec<Limit>,
    pub network_limits: Vec<Limit>,
    pub findings: Vec<Finding>,
    pub voltage_errors: Vec<VoltageError>,
    pub line_errors: Vec<LineError>,
    pub max_voltage_error_v: Option<f64>,
    pub max_current_error_a: Option<f64>,
    pub unmatched_terminals: usize,
    pub unmatched_conductors: usize,
    pub hidden_violations: usize,
    pub unchecked_limits: usize,
}

impl Analysis {
    pub(super) fn from_limits(mut rows: Vec<Limit>) -> Self {
        // Stable order at ties, with unavailable derivatives last.
        rows.sort_by(|a, b| match (a.marginal, b.marginal) {
            (Some(x), Some(y)) => y.abs().total_cmp(&x.abs()),
            _ => b.marginal.is_some().cmp(&a.marginal.is_some()),
        });
        let hidden_violations = rows.iter().filter(|r| r.hidden_violation).count();
        let unchecked_limits = rows.iter().filter(|r| r.checked.is_none()).count();
        let (device_bounds, network_limits) = rows
            .into_iter()
            .partition(|r| matches!(r.target.owner, Owner::Generator | Owner::Inverter));
        Self {
            device_bounds,
            network_limits,
            hidden_violations,
            unchecked_limits,
            ..Self::default()
        }
    }

    pub(super) fn compare(&mut self, estimate: &Point, checked: &Point) {
        let mut volts: BTreeMap<_, _> = checked
            .nodes
            .iter()
            .map(|v| ((&v.bus, &v.terminal), v))
            .collect();
        for n in &estimate.nodes {
            if let Some(exact) = volts.remove(&(&n.bus, &n.terminal)) {
                self.voltage_errors.push(VoltageError {
                    bus: n.bus.clone(),
                    terminal: n.terminal.clone(),
                    estimate_v: n.voltage_v,
                    checked_v: exact.voltage_v,
                    error_v: n.voltage_v - exact.voltage_v,
                });
            } else {
                self.unmatched_terminals += 1;
            }
        }
        self.unmatched_terminals += volts.len();
        self.max_voltage_error_v = self
            .voltage_errors
            .iter()
            .map(|n| n.error_v.abs())
            .reduce(f64::max);
        let key = |c: &Conductor| {
            (
                c.kind,
                c.device.clone(),
                c.from.terminal.clone(),
                c.to.terminal.clone(),
            )
        };
        let mut wires: BTreeMap<_, _> = checked.conductors.iter().map(|c| (key(c), c)).collect();
        for c in &estimate.conductors {
            if let Some(exact) = wires.remove(&key(c)) {
                self.line_errors.push(LineError {
                    kind: c.kind,
                    device: c.device.clone(),
                    conductor: c.conductor,
                    from_current_error_a: c.from.current_a - exact.from.current_a,
                    to_current_error_a: c.to.current_a - exact.to.current_a,
                    from_active_error_w: c.from.p_w - exact.from.p_w,
                    from_reactive_error_var: c.from.q_var - exact.from.q_var,
                    to_active_error_w: c.to.p_w - exact.to.p_w,
                    to_reactive_error_var: c.to.q_var - exact.to.q_var,
                });
            } else {
                self.unmatched_conductors += 1;
            }
        }
        self.unmatched_conductors += wires.len();
        self.max_current_error_a = self
            .line_errors
            .iter()
            .map(|l| l.from_current_error_a.abs().max(l.to_current_error_a.abs()))
            .reduce(f64::max);
    }
}

impl LinearStudy {
    pub fn analyze(&self) -> Result<Analysis> {
        let mut analysis = Analysis::from_limits(self.limits()?);
        if let Ok(exact) = &self.checked {
            analysis.compare(&self.estimate, exact);
        }
        let model = self.solution.instance();
        for action in &model.preparation().actions {
            let (group, message) = match action.kind {
                Action::LoadApproximated => (FindingGroup::Changed, "Load approximated"),
                Action::IbrApproximated => (
                    FindingGroup::Changed,
                    "Inverter replaced by a static generator",
                ),
                Action::StaticControlFrozen => (FindingGroup::Changed, "Control frozen"),
                Action::OpenSwitchOmitted => (FindingGroup::Omitted, "Open switch omitted"),
                Action::UntypedObjectOmitted => (FindingGroup::Omitted, "Untyped record omitted"),
                Action::InitialPointOmitted => {
                    (FindingGroup::Omitted, "Case initial point omitted")
                }
                Action::NeutralKronReduced => (
                    FindingGroup::Representation,
                    "Neutral eliminated by Kron reduction",
                ),
                Action::ClosedSwitchLowered => (
                    FindingGroup::Representation,
                    "Closed switch represented by an ideal line",
                ),
                Action::LineShuntLowered => (
                    FindingGroup::Representation,
                    "Line charging represented by shunts",
                ),
                Action::CapacitorLowered => (
                    FindingGroup::Representation,
                    "Capacitor represented by a shunt",
                ),
                _ => (
                    FindingGroup::Applicability,
                    "See the PowerIO preparation record",
                ),
            };
            analysis.findings.push(Finding {
                group,
                code: action.kind.as_str().into(),
                message: message.into(),
                source: Some(action.source.clone()),
            });
        }
        for diagnostic in &model.applicability().diagnostics {
            analysis.findings.push(Finding {
                group: FindingGroup::Applicability,
                code: diagnostic.code().into(),
                message: diagnostic.message().into(),
                source: None,
            });
        }
        for b in model.source_network().buses() {
            for (present, code, message) in [
                (
                    b.vn_max.is_some(),
                    "neutral_voltage",
                    "Neutral-to-ground voltage cap",
                ),
                (
                    b.vpn_min.is_some() || b.vpn_max.is_some(),
                    "phase_neutral",
                    "Phase-to-neutral limits",
                ),
                (
                    b.vpp_min.is_some() || b.vpp_max.is_some(),
                    "phase_phase",
                    "Phase-to-phase limits",
                ),
                (
                    b.vpos_max.is_some()
                        || b.vpos_min.is_some()
                        || b.vneg_max.is_some()
                        || b.vzero_max.is_some(),
                    "sequence",
                    "Sequence voltage limits",
                ),
                (
                    b.extras.contains_key("vuf_max"),
                    "unbalance",
                    "Voltage unbalance limit",
                ),
            ] {
                if present {
                    analysis.findings.push(Finding {
                        group: FindingGroup::Unmodeled,
                        code: code.into(),
                        message: format!("{message} outside LinDist3Flow"),
                        source: Some(b.id.clone()),
                    });
                }
            }
        }
        Ok(analysis)
    }
}
