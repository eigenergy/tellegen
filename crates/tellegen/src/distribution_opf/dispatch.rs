use super::{invalid, unsupported, McAcOpfInstance, Result};
use powerio_dist::{
    calc_element_connection, Configuration, ConnectionChannel, IbrPrimeMover, MulticonductorNetwork,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// The source import objective is net real power in kW. At a negative price
/// the cost objective can prefer exporting less or drawing more power.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Objective {
    #[default]
    Auto,
    DispatchCost,
    SourceImport,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum DeviceKind {
    Generator,
    Inverter,
}

/// Zero-based physical coil index within this device's power table. A delta
/// channel spans two terminals and cannot be addressed by a bus phase alone.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ChannelId {
    pub kind: DeviceKind,
    pub device: String,
    pub channel: usize,
}

/// A channel omitted from the request stays at its baseline P and Q.
/// Supplying an explicit zero fixes that quantity at zero.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DispatchBounds {
    pub target: ChannelId,
    pub active_w: [f64; 2],
    pub reactive_var: [f64; 2],
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Dispatch {
    pub objective: Objective,
    pub controls: Vec<DispatchBounds>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Channel {
    pub target: ChannelId,
    pub bus: String,
    pub terminals: Vec<String>,
    pub baseline_w: f64,
    pub baseline_var: f64,
    #[cfg_attr(feature = "schema", schemars(with = "(Option<f64>, Option<f64>)"))]
    pub active_w: [Option<f64>; 2],
    #[cfg_attr(feature = "schema", schemars(with = "(Option<f64>, Option<f64>)"))]
    pub reactive_var: [Option<f64>; 2],
    pub rating_va: Option<f64>,
    pub rating_a: Option<f64>,
}

/// A dispatchable copy. The original network remains unchanged even if the
/// last edit fails validation. All source constraints remain in force.
#[derive(Clone, Debug)]
pub struct DispatchPlan {
    pub(super) instance: McAcOpfInstance,
    pub(super) objective: Objective,
    pub(super) channels: Vec<Channel>,
    /// Bounds in the same order as the returned inventory, including fixed rows.
    pub(super) bounds: Vec<DispatchBounds>,
}

fn member(vector: Option<&[f64]>, n: usize, channel: usize, name: &str) -> Result<Option<f64>> {
    let Some(row) = vector else { return Ok(None) };
    let value = if row.len() == 1 {
        row[0]
    } else if row.len() == n {
        row[channel]
    } else {
        return Err(invalid(format!(
            "{name} needs one entry or one per channel"
        )));
    };
    if !value.is_finite() {
        return Err(invalid(format!("Nonfinite value for {name}")));
    }
    Ok(Some(value))
}

fn interval(
    lower: Option<&[f64]>,
    upper: Option<&[f64]>,
    n: usize,
    k: usize,
    name: &str,
) -> Result<[Option<f64>; 2]> {
    let low = member(lower, n, k, name)?;
    let high = member(upper, n, k, name)?;
    if low.zip(high).is_some_and(|(a, b)| a > b) {
        return Err(invalid(format!("Inverted capability bounds for {name}")));
    }
    Ok([low, high])
}

pub(super) fn costs(net: &MulticonductorNetwork) -> bool {
    net.sources().iter().any(|s| s.energy_cost_rate.is_some())
        || net.generators().iter().any(|g| g.cost.is_some())
        || net
            .ibrs()
            .iter()
            .any(|g| g.extras.contains_key("energy_cost_rate") || g.extras.contains_key("cost"))
}

fn objective(net: &mut MulticonductorNetwork, request: Objective) -> Result<Objective> {
    let selected = match request {
        Objective::Auto if costs(net) => Objective::DispatchCost,
        Objective::Auto => Objective::SourceImport,
        other => other,
    };
    if selected == Objective::SourceImport {
        // PowerIO multiplies watts by the per-kWh rate divided by 1000.
        for s in net.sources_mut() {
            s.energy_cost_rate = Some(vec![1.0]);
        }
        for g in net.generators_mut() {
            g.cost = None;
        }
        for g in net.ibrs_mut() {
            g.extras.remove("energy_cost_rate");
            g.extras.remove("cost");
        }
    } else if !costs(net) {
        return Err(invalid(
            "This feeder has no dispatch costs. Choose source import.",
        ));
    }
    Ok(selected)
}

fn check(
    target: &ChannelId,
    quantity: &str,
    [a, b]: [f64; 2],
    [lo, hi]: [Option<f64>; 2],
) -> Result<()> {
    if !a.is_finite()
        || !b.is_finite()
        || a > b
        || lo.is_some_and(|x| a < x)
        || hi.is_some_and(|x| b > x)
    {
        return Err(invalid(format!(
            "Check {quantity} bounds on {} channel {}. Use ordered finite values inside its capability",
            target.device, target.channel
        )));
    }
    Ok(())
}

#[derive(Default)]
struct Limits {
    p_min: Vec<f64>,
    p_max: Vec<f64>,
    q_min: Vec<f64>,
    q_max: Vec<f64>,
}

impl Limits {
    fn push(&mut self, row: &DispatchBounds) {
        self.p_min.push(row.active_w[0]);
        self.p_max.push(row.active_w[1]);
        self.q_min.push(row.reactive_var[0]);
        self.q_max.push(row.reactive_var[1]);
    }
}

impl DispatchPlan {
    pub fn instance(&self) -> &McAcOpfInstance {
        &self.instance
    }

    pub fn objective(&self) -> Objective {
        self.objective
    }

    pub fn channels(&self) -> &[Channel] {
        &self.channels
    }

    pub fn bounds(&self) -> &[DispatchBounds] {
        &self.bounds
    }

    /// Discover the available controls independently of any dispatch choices.
    /// An inverter has no stated nominal output in this model. Its baseline
    /// allocates available power in proportion to its phase ratings, at zero Q.
    pub fn inventory(source: &McAcOpfInstance) -> Result<Vec<Channel>> {
        Ok(Self::rated_channels(source)?
            .into_iter()
            .map(|(channel, _)| channel)
            .collect())
    }

    pub(super) fn rated_channels(source: &McAcOpfInstance) -> Result<Vec<(Channel, usize)>> {
        let net = source.network();
        let mut names = BTreeSet::new();
        let mut rows = vec![];
        for g in net.generators() {
            let n = g.p_nom.len();
            if n == 0 || n != g.q_nom.len() || !names.insert((DeviceKind::Generator, &g.name)) {
                return Err(invalid(format!(
                    "Check generator identity and power channels on {}",
                    g.name
                )));
            }
            let coils =
                calc_element_connection(net, &g.bus, &g.terminal_map, g.configuration, Some(n))
                    .map_err(invalid)?;
            for (k, coil) in coils.into_iter().enumerate() {
                let name = &g.name;
                let target = ChannelId {
                    kind: DeviceKind::Generator,
                    device: name.clone(),
                    channel: k,
                };
                if !g.p_nom[k].is_finite() || !g.q_nom[k].is_finite() {
                    return Err(invalid(format!("Nonfinite baseline dispatch for {name}")));
                }
                let (rating_a, axis) =
                    current(g.i_max.as_deref(), n, k, name, g.configuration, coil)?;
                let channel = Channel {
                    target,
                    bus: g.bus.clone(),
                    terminals: std::iter::once(coil.from)
                        .chain(coil.to)
                        .map(|i| g.terminal_map[i].clone())
                        .collect(),
                    baseline_w: g.p_nom[k],
                    baseline_var: g.q_nom[k],
                    active_w: interval(g.p_min.as_deref(), g.p_max.as_deref(), n, k, name)?,
                    reactive_var: interval(g.q_min.as_deref(), g.q_max.as_deref(), n, k, name)?,
                    rating_va: member(g.s_max.as_deref(), n, k, name)?,
                    rating_a,
                };
                rows.push((channel, axis));
            }
        }
        for g in net.ibrs() {
            let n = g.s_max.len();
            let rating = g.s_max.iter().sum::<f64>();
            if n == 0
                || !rating.is_finite()
                || g.s_max.iter().any(|v| *v <= 0.0)
                || !names.insert((DeviceKind::Inverter, &g.name))
                || g.p_avail.is_some_and(|v| !v.is_finite() || v < 0.0)
            {
                return Err(invalid(format!(
                    "Check inverter identity, ratings and available power on {}",
                    g.name
                )));
            }
            let coils = calc_element_connection(
                net,
                &g.bus,
                &g.terminal_map,
                g.topology.configuration(),
                Some(n),
            )
            .map_err(invalid)?;
            for (k, coil) in coils.into_iter().enumerate() {
                let name = &g.name;
                let target = ChannelId {
                    kind: DeviceKind::Inverter,
                    device: name.clone(),
                    channel: k,
                };
                let baseline = g.p_avail.unwrap_or_default() * (g.s_max[k] / rating);
                let mut active = interval(g.p_min.as_deref(), g.p_max.as_deref(), n, k, name)?;
                if g.p_avail.is_some() {
                    active[1] = Some(active[1].map_or(baseline, |v| v.min(baseline)));
                    if active[0].is_none()
                        && matches!(g.prime_mover, IbrPrimeMover::Pv | IbrPrimeMover::Generic)
                    {
                        active[0] = Some(0.0);
                    }
                }
                let (rating_a, axis) = current(
                    g.i_max.as_deref(),
                    n,
                    k,
                    name,
                    g.topology.configuration(),
                    coil,
                )?;
                let channel = Channel {
                    target,
                    bus: g.bus.clone(),
                    terminals: std::iter::once(coil.from)
                        .chain(coil.to)
                        .map(|i| g.terminal_map[i].clone())
                        .collect(),
                    baseline_w: baseline,
                    baseline_var: 0.0,
                    active_w: active,
                    reactive_var: interval(g.q_min.as_deref(), g.q_max.as_deref(), n, k, name)?,
                    rating_va: Some(g.s_max[k]),
                    rating_a,
                };
                rows.push((channel, axis));
            }
        }
        Ok(rows)
    }

    pub fn new(source: &McAcOpfInstance, request: &Dispatch) -> Result<Self> {
        let channels = Self::inventory(source)?;
        let mut net = source.network().clone();
        let objective = objective(&mut net, request.objective)?;
        let mut edits = BTreeMap::new();
        for row in &request.controls {
            if edits.insert(&row.target, row).is_some() {
                return Err(invalid(format!(
                    "Duplicate dispatch channel on {}",
                    row.target.device
                )));
            }
        }
        let mut bounds = vec![];
        for row in &channels {
            let name = &row.target.device;
            let key = if row.target.kind == DeviceKind::Inverter {
                format!("ibr:{name}")
            } else {
                name.clone()
            };
            if !source.constraints().generator_capability.selects(&key) {
                return Err(unsupported(format!(
                    "Enable generator capability for {key} to enforce the requested dispatch"
                )));
            }
            let limits = edits
                .remove(&row.target)
                .cloned()
                .unwrap_or_else(|| DispatchBounds {
                    target: row.target.clone(),
                    active_w: [row.baseline_w; 2],
                    reactive_var: [row.baseline_var; 2],
                });
            check(&row.target, "W", limits.active_w, row.active_w)?;
            check(&row.target, "var", limits.reactive_var, row.reactive_var)?;
            bounds.push(limits);
        }
        if let Some((key, _)) = edits.first_key_value() {
            return Err(invalid(format!(
                "Unknown device or channel {} on {}",
                key.channel, key.device
            )));
        }
        let mut rows = bounds.iter();
        for g in net.generators_mut() {
            let mut limits = Limits::default();
            for row in rows.by_ref().take(g.p_nom.len()) {
                limits.push(row);
            }
            g.p_min = Some(limits.p_min);
            g.p_max = Some(limits.p_max);
            g.q_min = Some(limits.q_min);
            g.q_max = Some(limits.q_max);
        }
        for g in net.ibrs_mut() {
            let mut limits = Limits::default();
            for row in rows.by_ref().take(g.s_max.len()) {
                limits.push(row);
            }
            g.p_min = Some(limits.p_min);
            g.p_max = Some(limits.p_max);
            g.q_min = Some(limits.q_min);
            g.q_max = Some(limits.q_max);
        }
        let instance = source
            .clone()
            .with_network(net)
            .map_err(|e| invalid(e.to_string()))?
            .with_objective(powerio_prob::Objective::active_power_dispatch_cost());
        Ok(Self {
            instance,
            objective,
            channels,
            bounds,
        })
    }
}

// Current limits use terminal positions except on delta circuits. Return the
// physical parameter axis with the rating so a price addresses that same limit.
fn current(
    values: Option<&[f64]>,
    n: usize,
    k: usize,
    name: &str,
    configuration: Configuration,
    coil: ConnectionChannel,
) -> Result<(Option<f64>, usize)> {
    let (phase, ret) = if configuration == Configuration::Delta {
        (k, None)
    } else {
        (coil.from, coil.to)
    };
    let Some(row) = values else {
        return Ok((None, phase));
    };
    if row.len() != n + usize::from(ret.is_some())
        || [Some(phase), ret]
            .into_iter()
            .flatten()
            .any(|i| row[i].is_nan() || row[i] < 0.)
    {
        return Err(invalid(format!("Check current ratings on {name}")));
    }
    // Both wires carry the same current in a two-wire circuit. A shared
    // neutral is constrained separately on the phasor sum.
    let axis = ret
        .filter(|&r| n == 1 && row[r] < row[phase])
        .unwrap_or(phase);
    Ok((row[axis].is_finite().then_some(row[axis]), axis))
}
