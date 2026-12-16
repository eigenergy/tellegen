//! Convert standard-form rows and their derivatives back to physical units.
use super::*;
use num_complex::Complex64;
use powerio_matrix::{
    LinDist3FlowConeOrigin as Raw, LinDist3FlowDecisionVariable as Decision,
    LinDist3FlowStandardRowOrigin as Row, LinDist3FlowVariable as Variable,
};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Owner {
    Generator,
    Inverter,
    Bus,
    Line,
    Switch,
    Transformer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Quantity {
    ActiveW,
    ReactiveVar,
    ApparentVa,
    CurrentA,
    VoltageV,
    AngleRad,
    Tap,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Location {
    From,
    To,
    Both,
    Terminal,
    Coil,
    DcLink,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Lower,
    Upper,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum LimitState {
    AtLimit,
    WeaklyActive,
    NearLimit,
    Interior,
    Violated,
    NotEnforced,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Target {
    pub owner: Owner,
    pub element: String,
    pub channel: usize,
    pub terminals: Vec<String>,
    pub location: Location,
}

impl Target {
    pub(super) fn device(row: &Channel) -> Self {
        Self {
            owner: match row.target.kind {
                DeviceKind::Generator => Owner::Generator,
                DeviceKind::Inverter => Owner::Inverter,
            },
            element: row.target.device.clone(),
            channel: row.target.channel,
            terminals: row.terminals.clone(),
            location: Location::Coil,
        }
    }

    pub(super) fn branch(c: &Conductor, location: Location) -> Self {
        Self {
            owner: if c.kind == Edge::Line {
                Owner::Line
            } else {
                Owner::Switch
            },
            element: c.device.clone(),
            channel: c.conductor,
            terminals: vec![c.from.terminal.clone(), c.to.terminal.clone()],
            location,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Limit {
    pub target: Target,
    pub quantity: Quantity,
    pub side: Side,
    pub state: LimitState,
    pub value: f64,
    pub limit: f64,
    /// Signed change in the objective per SI unit increase in this limit.
    pub marginal: Option<f64>,
    pub checked: Option<f64>,
    pub checked_violation: bool,
    pub hidden_violation: bool,
}

pub(super) struct Reading {
    pub value: f64,
    pub limit: f64,
    pub marginal: Option<f64>,
    pub checked: Option<f64>,
    pub enforced: bool,
}

impl Limit {
    pub(super) fn new(target: Target, quantity: Quantity, side: Side, row: Reading) -> Self {
        let Reading {
            value,
            limit,
            marginal,
            checked,
            enforced,
        } = row;
        let scale = limit.abs().max(1.);
        let tolerance = 1e-6 * scale;
        let slack = |v: f64| match side {
            Side::Lower => v - limit,
            Side::Upper => limit - v,
        };
        let marginal = marginal.filter(|m| enforced && m.is_finite());
        let state = if !enforced {
            LimitState::NotEnforced
        } else if slack(value) < -tolerance {
            LimitState::Violated
        } else if slack(value) <= tolerance {
            if marginal.is_some_and(|d| d.abs() * scale <= 1e-7) {
                LimitState::WeaklyActive
            } else {
                LimitState::AtLimit
            }
        } else if slack(value) <= 0.02 * scale {
            LimitState::NearLimit
        } else {
            LimitState::Interior
        };
        let checked_violation = checked.is_some_and(|v| slack(v) < -tolerance);
        Self {
            target,
            quantity,
            side,
            state,
            value,
            limit,
            marginal,
            checked,
            checked_violation,
            hidden_violation: checked_violation && enforced && state != LimitState::Violated,
        }
    }
}

type Voltages<'a> = BTreeMap<(&'a str, &'a str), &'a Node>;

fn phasor(map: &Voltages<'_>, bus: &str, terminal: &str) -> Option<Complex64> {
    let n = map.get(&(bus, terminal))?;
    Some(Complex64::from_polar(n.voltage_v, n.angle_rad?))
}

fn winding_v(map: &Voltages<'_>, channel: &Channel) -> Option<f64> {
    let mut v = phasor(map, &channel.bus, channel.terminals.first()?)?;
    if let Some(return_path) = channel.terminals.get(1) {
        v -= phasor(map, &channel.bus, return_path)?;
    }
    Some(v.norm())
}

fn vector(values: Option<&[f64]>, i: usize) -> Option<f64> {
    let values = values?;
    values.get(if values.len() == 1 { 0 } else { i }).copied()
}

fn amps(z: [f64; 2], v: f64, reference: f64) -> f64 {
    // Rotated cone axes are I*(V²/Vref ± Vref/2).
    let a = v * v / reference;
    let b = reference * 0.5;
    -(z[0] * (a + b) + z[1] * (a - b))
}

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Origin {
    GeneratorApparentPower {
        generator: usize,
        channel: usize,
    },
    GeneratorCurrent {
        generator: usize,
        channel: usize,
    },
    LineApparentPower {
        line: usize,
        conductor: usize,
    },
    LineCurrent {
        line: usize,
        conductor: usize,
        node: usize,
    },
}

impl Origin {
    fn read(origin: &Raw) -> Result<Self> {
        Ok(match *origin {
            Raw::GeneratorApparentPower { generator, channel } => {
                Self::GeneratorApparentPower { generator, channel }
            }
            Raw::GeneratorCurrent { generator, channel } => {
                Self::GeneratorCurrent { generator, channel }
            }
            Raw::LineApparentPower { line, conductor } => {
                Self::LineApparentPower { line, conductor }
            }
            Raw::LineCurrent {
                line,
                conductor,
                node,
            } => Self::LineCurrent {
                line,
                conductor,
                node,
            },
            _ => return Err(unsupported("Unknown linear limit origin")),
        })
    }
}

impl LinearStudy {
    pub(super) fn limits(&self) -> Result<Vec<Limit>> {
        let source = self.solution.instance().source_instance();
        let channels = DispatchPlan::inventory(source)?;
        let inventory: BTreeMap<_, _> = channels.iter().map(|row| (&row.target, row)).collect();
        let settings = self.program();
        let prep = &settings.canonical.preparation;
        let mut bounds = BTreeMap::new();
        let mut cones = BTreeMap::new();
        for (i, row) in settings.row_origins.iter().enumerate() {
            let z = self.row_multipliers()[i];
            match row {
                Row::VariableLowerBound { column } => {
                    bounds.insert((*column, Side::Lower), z);
                }
                Row::VariableUpperBound { column } => {
                    bounds.insert((*column, Side::Upper), -z);
                }
                Row::Cone {
                    origin,
                    row_in_cone,
                } if *row_in_cone < 2 => {
                    cones.entry(Origin::read(origin)?).or_insert([0.; 2])[*row_in_cone] = z;
                }
                _ => {}
            }
        }
        if self.estimate.nodes.len() != prep.network.nodes.len()
            || self.estimate.conductors.len() != self.solution.values().line_active_power.len()
            || self.dispatch.len() != self.solution.values().generator_active_power.len()
        {
            return Err(invalid(
                "The displayed linear point no longer matches the solved case",
            ));
        }
        let measured = self.checked.as_ref().ok();
        let ac: Voltages = measured
            .into_iter()
            .flat_map(|p| &p.nodes)
            .map(|n| ((n.bus.as_str(), n.terminal.as_str()), n))
            .collect();
        let ac_line: BTreeMap<_, _> = measured
            .into_iter()
            .flat_map(|p| &p.conductors)
            .map(|c| ((c.kind, &c.device, &c.from.terminal, &c.to.terminal), c))
            .collect();
        let mut rows = vec![];
        let offsets: Vec<_> = prep
            .devices
            .generators
            .iter()
            .scan(0usize, |offset, g| {
                let first = *offset;
                *offset += g.channels.len();
                Some(first)
            })
            .collect();
        for (index, data) in settings.canonical.variables.iter().enumerate() {
            // Fixed rows can carry arbitrary opposite duals. A single side
            // has no independent sensitivity when lower and upper coincide.
            let derivative = |side| {
                bounds
                    .get(&(index, side))
                    .copied()
                    .filter(|_| data.lower != data.upper)
            };
            match &data.variable {
                Decision::SquaredVoltage { node } => {
                    let n = &self.estimate.nodes[*node];
                    let spec = &prep.network.nodes[*node];
                    let bus = self
                        .solution
                        .instance()
                        .network()
                        .bus(&n.bus)
                        .ok_or_else(|| invalid("Missing voltage specification"))?;
                    let position = bus
                        .terminals
                        .iter()
                        .position(|s| s == &n.terminal)
                        .ok_or_else(|| invalid("Missing voltage terminal"))?;
                    let checked = ac
                        .get(&(n.bus.as_str(), n.terminal.as_str()))
                        .map(|m| m.voltage_v);
                    for (side, stated, used) in [
                        (
                            Side::Lower,
                            bus.v_min
                                .or_else(|| vector(bus.v_min_phase.as_deref(), position)),
                            spec.squared_voltage_min,
                        ),
                        (
                            Side::Upper,
                            bus.v_max
                                .or_else(|| vector(bus.v_max_phase.as_deref(), position)),
                            spec.squared_voltage_max,
                        ),
                    ] {
                        if let Some(limit) = stated {
                            rows.push(Limit::new(
                                Target {
                                    owner: Owner::Bus,
                                    element: n.bus.clone(),
                                    channel: position,
                                    terminals: vec![n.terminal.clone()],
                                    location: Location::Terminal,
                                },
                                Quantity::VoltageV,
                                side,
                                Reading {
                                    value: n.voltage_v,
                                    limit,
                                    checked,
                                    marginal: derivative(side).map(|z| 2. * limit * z),
                                    enforced: used.is_some()
                                        && spec.fixed_squared_voltage.is_none(),
                                },
                            ));
                        }
                    }
                }
                Decision::Power(
                    v @ (Variable::GeneratorActive { generator, channel }
                    | Variable::GeneratorReactive { generator, channel }),
                ) => {
                    let point = &self.dispatch[offsets[*generator] + *channel];
                    let channel = inventory
                        .get(&point.target)
                        .ok_or_else(|| invalid("Unknown dispatch target"))?;
                    let (quantity, value) = if matches!(v, Variable::GeneratorActive { .. }) {
                        (Quantity::ActiveW, point.active_w)
                    } else {
                        (Quantity::ReactiveVar, point.reactive_var)
                    };
                    for (side, lim) in [(Side::Lower, data.lower), (Side::Upper, data.upper)] {
                        if let Some(limit) = lim {
                            rows.push(Limit::new(
                                Target::device(channel),
                                quantity,
                                side,
                                Reading {
                                    value,
                                    limit,
                                    checked: measured.map(|_| value),
                                    marginal: derivative(side),
                                    enforced: true,
                                },
                            ));
                        }
                    }
                }
                _ => {}
            }
        }
        let mut position = 0;
        for (generator, g) in prep.devices.generators.iter().enumerate() {
            for (channel, spec) in g.channels.iter().enumerate() {
                let p = &self.dispatch[position];
                let card = inventory
                    .get(&p.target)
                    .ok_or_else(|| invalid("Unknown generator or inverter"))?;
                let s = p.active_w.hypot(p.reactive_var);
                if let Some(limit) = spec.apparent_power_limit {
                    rows.push(Limit::new(
                        Target::device(card),
                        Quantity::ApparentVa,
                        Side::Upper,
                        Reading {
                            value: s,
                            limit,
                            checked: measured.map(|_| s),
                            enforced: true,
                            marginal: cones
                                .get(&Origin::GeneratorApparentPower { generator, channel })
                                .map(|z| -z[0]),
                        },
                    ));
                }
                if let Some(limit) = spec.current_limit {
                    let affine = &spec.squared_winding_voltage;
                    let squared = affine.constant
                        + affine
                            .voltage_terms
                            .iter()
                            .map(|x| {
                                x.coefficient
                                    * self.solution.values().terminal_voltage_magnitude_squared
                                        [x.node]
                            })
                            .sum::<f64>();
                    if !squared.is_finite() || squared <= 0. {
                        return Err(failed(
                            "Cannot evaluate a nonpositive linear winding voltage",
                        ));
                    }
                    let v = squared.sqrt();
                    rows.push(Limit::new(
                        Target::device(card),
                        Quantity::CurrentA,
                        Side::Upper,
                        Reading {
                            value: s / v,
                            limit,
                            enforced: true,
                            checked: winding_v(&ac, card).filter(|x| *x > 0.).map(|x| s / x),
                            marginal: cones
                                .get(&Origin::GeneratorCurrent { generator, channel })
                                .map(|z| amps(*z, v, spec.reference_winding_voltage)),
                        },
                    ));
                }
                position += 1;
            }
        }
        let net = self.solution.instance().network();
        let codes: BTreeMap<_, _> = net
            .line_codes()
            .iter()
            .map(|code| (code.name.to_ascii_lowercase(), code))
            .collect();
        let mut index = 0;
        for (line, wire) in prep.network.lines.iter().enumerate() {
            let input = &net.lines()[wire.source_line_row];
            let code = codes
                .get(&input.linecode.to_ascii_lowercase())
                .ok_or_else(|| invalid("Missing line code"))?;
            for conductor in 0..wire.parent_nodes.len() {
                let c = &self.estimate.conductors[index];
                let exact = ac_line.get(&(c.kind, &c.device, &c.from.terminal, &c.to.terminal));
                if let Some(limit) =
                    vector(input.s_max.as_deref().or(code.s_max.as_deref()), conductor)
                {
                    let va = |p: &Port| p.p_w.hypot(p.q_var);
                    rows.push(Limit::new(
                        Target::branch(c, Location::Both),
                        Quantity::ApparentVa,
                        Side::Upper,
                        Reading {
                            value: va(&c.from),
                            limit,
                            checked: exact.map(|l| va(&l.from).max(va(&l.to))),
                            enforced: wire.apparent_power_limit[conductor].is_some(),
                            marginal: cones
                                .get(&Origin::LineApparentPower { line, conductor })
                                .map(|z| -z[0]),
                        },
                    ));
                }
                if let Some(limit) =
                    vector(input.i_max.as_deref().or(code.i_max.as_deref()), conductor)
                {
                    let mut ends = [wire.parent_nodes[conductor], wire.child_nodes[conductor]];
                    if wire.reversed {
                        ends.reverse();
                    }
                    for (end, port, node, checked) in [
                        (
                            Location::From,
                            &c.from,
                            ends[0],
                            exact.map(|l| l.from.current_a),
                        ),
                        (Location::To, &c.to, ends[1], exact.map(|l| l.to.current_a)),
                    ] {
                        let v = self.estimate.nodes[node].voltage_v;
                        let reference = prep.network.nodes[node].reference_magnitude;
                        rows.push(Limit::new(
                            Target::branch(c, end),
                            Quantity::CurrentA,
                            Side::Upper,
                            Reading {
                                value: port.current_a,
                                limit,
                                checked,
                                enforced: wire.current_limit[conductor].is_some(),
                                marginal: cones
                                    .get(&Origin::LineCurrent {
                                        line,
                                        conductor,
                                        node,
                                    })
                                    .map(|z| amps(*z, v, reference)),
                            },
                        ));
                    }
                }
                index += 1;
            }
        }
        Ok(rows)
    }
}
