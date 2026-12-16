use super::{invalid, Result};
use crate::{McComplex, McOpfResult, McPfResult};
use powerio_dist::MulticonductorNetwork;
use powerio_prob::{McAcOpfInstance, MulticonductorOperatingPointBuilder};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Method {
    PowerFlow,
    FixedIvr,
    LinDist3Flow,
    Ivr,
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Node {
    pub bus: String,
    pub terminal: String,
    pub voltage_v: f64,
    /// The linear formulation estimates magnitudes only.
    pub angle_rad: Option<f64>,
}

impl Node {
    fn new(bus: &str, terminal: &str, [x, y]: [f64; 2]) -> Self {
        Self {
            bus: bus.into(),
            terminal: terminal.into(),
            voltage_v: x.hypot(y),
            angle_rad: Some(y.atan2(x)),
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Edge {
    Line,
    Switch,
}

/// Positive P and Q enter the element at this end.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Port {
    pub bus: String,
    pub terminal: String,
    pub p_w: f64,
    pub q_var: f64,
    pub current_a: f64,
}

impl Port {
    fn new(bus: &str, terminal: &str, [p_w, q_var]: [f64; 2], [x, y]: [f64; 2]) -> Self {
        Self {
            bus: bus.into(),
            terminal: terminal.into(),
            p_w,
            q_var,
            current_a: x.hypot(y),
        }
    }
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Conductor {
    pub kind: Edge,
    pub device: String,
    pub conductor: usize,
    pub from: Port,
    pub to: Port,
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Point {
    pub method: Method,
    pub iterations: usize,
    pub source_kw: f64,
    /// Real losses across the represented lines. Linear power balance
    /// omits line losses and therefore supplies no loss estimate.
    pub line_losses_w: Option<f64>,
    pub nodes: Vec<Node>,
    pub conductors: Vec<Conductor>,
}

fn complex(z: &McComplex) -> [f64; 2] {
    [z.re, z.im]
}

fn losses(rows: &[Conductor]) -> f64 {
    rows.iter()
        .filter(|r| r.kind == Edge::Line)
        .map(|r| r.from.p_w + r.to.p_w)
        .sum()
}

impl Point {
    pub(super) fn from_pf(net: &MulticonductorNetwork, result: &McPfResult) -> Result<Self> {
        if !result.converged {
            return Err(super::failed(
                "The fixed-dispatch power flow did not converge",
            ));
        }
        let nodes = result
            .terminals
            .iter()
            .map(|a| Node::new(&a.bus, &a.terminal, complex(&a.voltage)))
            .collect();
        let source_kw = result
            .source_reactions
            .iter()
            .map(|s| s.power_into_network.re)
            .sum::<f64>()
            / 1000.;
        let mut ports = BTreeMap::new();
        for p in result.element_ports.iter().filter(|p| p.kind == "line") {
            if ports
                .insert((p.element.as_str(), p.bus.as_str(), p.terminal.as_str()), p)
                .is_some()
            {
                return Err(invalid(format!(
                    "Ambiguous power flow port for line {}",
                    p.element
                )));
            }
        }
        let mut conductors = vec![];
        for l in net.lines() {
            let port = |bus: &str, terminal: &str| -> Result<Port> {
                let p = ports
                    .get(&(l.name.as_str(), bus, terminal))
                    .ok_or_else(|| {
                        invalid(format!("Missing line {} port {bus}/{terminal}", l.name))
                    })?;
                Ok(Port::new(
                    bus,
                    terminal,
                    complex(&p.power_into_element),
                    complex(&p.current_into_element),
                ))
            };
            for (conductor, (a, b)) in l
                .terminal_map_from
                .iter()
                .zip(&l.terminal_map_to)
                .enumerate()
            {
                conductors.push(Conductor {
                    kind: Edge::Line,
                    device: l.name.clone(),
                    conductor,
                    from: port(&l.bus_from, a)?,
                    to: port(&l.bus_to, b)?,
                });
            }
        }
        Ok(Self {
            method: Method::PowerFlow,
            iterations: result.iterations,
            source_kw,
            line_losses_w: Some(losses(&conductors)),
            nodes,
            conductors,
        })
    }

    pub(super) fn from_ivr(result: &McOpfResult, method: Method) -> Result<Self> {
        let source_kw = result
            .solution
            .source_active_injections()
            .iter()
            .sum::<f64>()
            / 1000.;
        let nodes = result
            .terminals
            .iter()
            .map(|a| Node::new(&a.terminal.bus, &a.terminal.terminal, a.voltage_v))
            .collect();
        let mut conductors = vec![];
        for br in result.branches.iter().filter(|b| !b.open) {
            let (kind, name) = if let Some(name) = br.identity.strip_prefix("line:") {
                (Edge::Line, name)
            } else if let Some(name) = br.identity.strip_prefix("switch:") {
                (Edge::Switch, name)
            } else {
                return Err(invalid(format!("Unknown IVR branch {}", br.identity)));
            };
            for (i, (a, b)) in br.from_terminals.iter().zip(&br.to_terminals).enumerate() {
                conductors.push(Conductor {
                    kind,
                    device: name.into(),
                    conductor: i,
                    from: Port::new(
                        &a.bus,
                        &a.terminal,
                        br.power_from_va[i],
                        br.current_from_a[i],
                    ),
                    to: Port::new(&b.bus, &b.terminal, br.power_to_va[i], br.current_to_a[i]),
                });
            }
        }
        Ok(Self {
            method,
            iterations: result.iterations.max(0) as usize,
            source_kw,
            line_losses_w: Some(losses(&conductors)),
            nodes,
            conductors,
        })
    }

    /// Bind a measured AC voltage point to the original network in terminal
    /// table order. A changed phase set or a magnitude-only point is rejected.
    pub fn as_start(&self, instance: &McAcOpfInstance) -> Result<McAcOpfInstance> {
        let net = instance.network();
        let map: BTreeMap<_, _> = self
            .nodes
            .iter()
            .map(|n| ((&n.bus, &n.terminal), n))
            .collect();
        let (mut magnitude, mut angle) = (vec![], vec![]);
        for bus in net.buses() {
            for terminal in &bus.terminals {
                let n = map.get(&(&bus.id, terminal)).ok_or_else(|| {
                    invalid(format!("Missing initial voltage at {}/{terminal}", bus.id))
                })?;
                let a = n
                    .angle_rad
                    .ok_or_else(|| invalid("AC initial voltages need phase angles"))?;
                if !n.voltage_v.is_finite() || n.voltage_v < 0.0 || !a.is_finite() {
                    return Err(invalid("Invalid initial voltage"));
                }
                magnitude.push(n.voltage_v);
                angle.push(a);
            }
        }
        if magnitude.len() != self.nodes.len() || map.len() != self.nodes.len() {
            return Err(invalid("Initial point and feeder terminals differ"));
        }
        let start = MulticonductorOperatingPointBuilder::for_point(net.clone())
            .terminal_voltage_magnitudes(magnitude)
            .terminal_voltage_angles(angle)
            .build_point()
            .map_err(|e| invalid(e.to_string()))?;
        Ok(instance.clone().with_initial_point(start))
    }
}
