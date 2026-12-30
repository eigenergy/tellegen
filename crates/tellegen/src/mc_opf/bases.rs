//! Galvanic zones of a multiconductor network and the bases each one takes.
//!
//! Pure data: nothing here builds or solves a model. A zone is the set of
//! buses joined by copper, so one voltage base and one power base fit all of
//! it. Only an isolating transformer separates two zones.
use powerio::MulticonductorNetwork;
use powerio_dist::transformer::{calc_coil_voltage, is_transformer_regulator};
use powerio_dist::voltage_zones::{
    calc_flooded_zone_bases, calc_voltage_zone_labels, ZoneSwitches,
};
use powerio_dist::{DistTransformer, DistWindingConn, TerminalRole};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The parameters of the zonal ampacity power bases.
///
/// Build one with `..Default::default()`, so a parameter added later does not
/// break the code.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct McOpfAmpacityBases {
    /// The power base of a zone that keeps a fixed base, volt-amperes.
    pub fixed_power_base_va: f64,
    /// The power base of a zone with no rated branch and no transformer
    /// rating, volt-amperes.
    pub fallback_power_base_va: f64,
    /// A zone whose line to line voltage base is above this keeps the fixed
    /// base, volts.
    pub low_voltage_threshold_v: f64,
}
impl Default for McOpfAmpacityBases {
    fn default() -> Self {
        Self {
            fixed_power_base_va: 1e6,
            fallback_power_base_va: 1e6,
            low_voltage_threshold_v: 1000.0,
        }
    }
}

/// How a zone got its voltage base.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum McOpfVoltageBaseRule {
    /// The largest voltage magnitude of the first source in the zone.
    Source,
    /// Carried across an isolating transformer by the ratio of its winding
    /// voltages at their stated taps.
    Transformer,
    /// No transformer path from a source: the first source's base, or one
    /// volt in a network where no source has a positive magnitude.
    Unreached,
}

/// How a zone got its ampacity power base.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum McOpfPowerBaseRule {
    /// Fixed: the zone holds a voltage source.
    SourceZone,
    /// Fixed: the zone's voltage base is above the low voltage threshold.
    AboveLowVoltage,
    /// Fixed: no isolating transformer touches the zone.
    NoIsolatingTransformer,
    /// The voltage base times the largest conductor rating of the zone's
    /// lines and closed switches.
    BranchAmpacity,
    /// The voltage base times the largest rated current of the isolating
    /// transformer windings in the zone.
    TransformerRating,
    /// The fallback base: the zone has no rating to read.
    Fallback,
}

/// One galvanic zone and its bases.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct McOpfZone {
    /// The zone's buses, in bus table order.
    pub buses: Vec<String>,
    /// Phase to neutral voltage base, volts.
    pub voltage_base_v: f64,
    pub voltage_rule: McOpfVoltageBaseRule,
    /// The zonal ampacity power base, volt-amperes.
    pub ampacity_power_base_va: f64,
    pub ampacity_rule: McOpfPowerBaseRule,
    /// Lines and closed switches in the zone with a current or apparent
    /// power rating, and without one.
    pub rated_branches: usize,
    pub unrated_branches: usize,
}

/// The galvanic zones of a network, in the order of each zone's first bus.
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct McOpfZoneTable {
    pub zones: Vec<McOpfZone>,
    /// The zone of each bus, by lowercase bus identity.
    zone_of_bus: BTreeMap<String, usize>,
}
impl McOpfZoneTable {
    /// The index in `zones` of the zone holding `bus`, as the table was
    /// computed. It does not follow later edits to `zones`.
    #[must_use]
    pub fn zone_of(&self, bus: &str) -> Option<usize> {
        self.zone_of_bus.get(&bus.to_ascii_lowercase()).copied()
    }
    /// The zone holding `bus`.
    #[must_use]
    pub fn zone(&self, bus: &str) -> Option<&McOpfZone> {
        self.zone_of(bus).and_then(|index| self.zones.get(index))
    }
    /// Zones of two or more buses whose power base came from a transformer
    /// rating or the fallback: the base says little about their currents.
    pub fn weakly_based_zones(&self) -> impl Iterator<Item = &McOpfZone> {
        self.zones.iter().filter(|zone| {
            zone.buses.len() > 1
                && matches!(
                    zone.ampacity_rule,
                    McOpfPowerBaseRule::TransformerRating | McOpfPowerBaseRule::Fallback
                )
        })
    }
}

fn positive(values: Option<&Vec<f64>>) -> Option<f64> {
    values?
        .iter()
        .copied()
        .filter(|v| v.is_finite() && *v > 0.0)
        .reduce(f64::max)
}

/// The phase to neutral voltage a winding's coil voltage stands for at the
/// winding's tap: the
/// coil voltage itself for a coil from a phase to a neutral or to earth, and
/// that over `√3` for a coil between two phases.
fn winding_phase_voltage(
    network: &MulticonductorNetwork,
    transformer: &DistTransformer,
    winding: usize,
) -> f64 {
    let w = &transformer.windings[winding];
    let coil = calc_coil_voltage(transformer, winding) * w.tap;
    let between_phases = if transformer.phases >= 2 {
        w.conn == DistWindingConn::Delta
    } else {
        let conventions = network.terminal_conventions();
        network.bus(&w.bus).is_some_and(|bus| {
            w.terminal_map.len() >= 2
                && w.terminal_map[..2]
                    .iter()
                    .all(|t| bus.terminal_role(t, conventions) == TerminalRole::Phase)
        })
    };
    if between_phases {
        coil / 3.0_f64.sqrt()
    } else {
        coil
    }
}

/// The galvanic zones of `network` with their voltage bases and zonal
/// ampacity power bases.
///
/// Buses joined by a line, a closed switch or a regulator share a zone; an
/// open switch joins nothing. A zone holding a voltage source takes the
/// source's largest voltage magnitude as its base, the first source's when it
/// holds several. Each isolating transformer carries a base to the zone on its
/// other side by the ratio of the two windings' phase voltages, each at its
/// stated tap. A zone reached twice keeps the first base, and a zone no
/// transformer path reaches takes the first source's. A source without a
/// positive magnitude sets no base; when no source has one, every base is one
/// volt.
///
/// The ampacity power base follows `parameters`:
///
/// 1. A zone keeps `fixed_power_base_va` when it holds a voltage source,
///    when no isolating transformer touches it, or when `√3` times its
///    voltage base is above `low_voltage_threshold_v`.
/// 2. Any other zone takes its voltage base times the largest conductor
///    current rating of its lines and closed switches. A line with an
///    apparent power rating only counts as that over the voltage base.
/// 3. A zone with no rated branch takes its voltage base times the largest
///    rated current of the isolating transformer windings in it (the winding
///    rating over the unit's phases and the voltage base).
/// 4. A zone with neither takes `fallback_power_base_va`.
///
/// # Errors
/// A line, closed switch, transformer winding or voltage source naming a bus
/// the network does not declare, or a parameter that is not finite and
/// positive.
pub fn calc_mc_opf_zone_table(
    network: &MulticonductorNetwork,
    parameters: &McOpfAmpacityBases,
) -> Result<McOpfZoneTable, String> {
    for (name, value) in [
        ("fixed_power_base_va", parameters.fixed_power_base_va),
        ("fallback_power_base_va", parameters.fallback_power_base_va),
        (
            "low_voltage_threshold_v",
            parameters.low_voltage_threshold_v,
        ),
    ] {
        if !value.is_finite() || value <= 0.0 {
            return Err(format!("{name} must be finite and positive"));
        }
    }
    let buses = network.buses();
    let row_of: BTreeMap<String, usize> = buses
        .iter()
        .enumerate()
        .map(|(row, bus)| (bus.id.to_ascii_lowercase(), row))
        .collect();
    let row = |bus: &str| row_of.get(&bus.to_ascii_lowercase()).copied();
    // PowerIO refuses the same for a line or a closed switch, below.
    let windings = network.transformers().iter().flat_map(|t| {
        t.windings
            .iter()
            .map(move |w| ("transformer", &t.name, &w.bus))
    });
    let sources = network
        .sources()
        .iter()
        .map(|s| ("voltage source", &s.name, &s.bus));
    for (kind, name, bus) in windings.chain(sources) {
        if row(bus).is_none() {
            return Err(format!("{kind} `{name}` references unknown bus `{bus}`"));
        }
    }

    // PowerIO's zones stop at every transformer. A regulator bonds its two
    // buses through a common bushing, so join them.
    let mut label = calc_voltage_zone_labels(network, ZoneSwitches::Closed)?;
    for transformer in network
        .transformers()
        .iter()
        .filter(|t| is_transformer_regulator(t))
    {
        let rows: Vec<usize> = transformer
            .windings
            .iter()
            .filter_map(|w| row(&w.bus))
            .collect();
        for pair in rows.windows(2) {
            let (keep, drop) = (label[pair[0]], label[pair[1]]);
            if keep != drop {
                for value in &mut label {
                    if *value == drop {
                        *value = keep;
                    }
                }
            }
        }
    }
    // Number the zones by their first bus.
    let mut index_of_label = BTreeMap::new();
    let mut members: Vec<Vec<usize>> = Vec::new();
    for (bus_row, zone_label) in label.iter().enumerate() {
        let index = *index_of_label.entry(*zone_label).or_insert_with(|| {
            members.push(Vec::new());
            members.len() - 1
        });
        members[index].push(bus_row);
    }
    let zone_of_row = |bus_row: usize| index_of_label[&label[bus_row]];
    let zone_of = |bus: &str| row(bus).map(zone_of_row);

    let mut has_source = vec![false; members.len()];
    let mut seeds = Vec::new();
    for source in network.sources() {
        let Some(zone) = zone_of(&source.bus) else {
            continue;
        };
        has_source[zone] = true;
        if let Some(magnitude) = positive(Some(&source.v_magnitude)) {
            seeds.push((zone, magnitude));
        }
    }
    let first_source_base = seeds.first().map_or(1.0, |seed| seed.1);

    // Isolating transformers: one edge from the first winding's zone to each
    // other winding's, with the ratio of their phase voltages.
    let mut touches = vec![false; members.len()];
    let mut winding_power: Vec<Vec<f64>> = vec![Vec::new(); members.len()];
    let mut edges = Vec::new();
    let mut ratios = Vec::new();
    for transformer in network
        .transformers()
        .iter()
        .filter(|t| !is_transformer_regulator(t))
    {
        let sides: Vec<(usize, f64)> = transformer
            .windings
            .iter()
            .enumerate()
            .filter_map(|(j, w)| {
                Some((
                    zone_of(&w.bus)?,
                    winding_phase_voltage(network, transformer, j),
                ))
            })
            .collect();
        if sides.windows(2).all(|pair| pair[0].0 == pair[1].0) {
            // Every winding in one zone isolates nothing.
            continue;
        }
        for (j, &(zone, phase_voltage)) in sides.iter().enumerate() {
            touches[zone] = true;
            let rating = transformer.windings[j].s_rating;
            if rating.is_finite() && rating > 0.0 {
                // Apparent power per phase; the zone's base divides it.
                winding_power[zone].push(rating / (transformer.phases.max(1) as f64));
            }
            if j > 0 && zone != sides[0].0 && sides[0].1 > 0.0 && phase_voltage > 0.0 {
                edges.push((sides[0].0, zone));
                ratios.push(phase_voltage / sides[0].1);
            }
        }
    }
    let seeded: Vec<usize> = seeds.iter().map(|seed| seed.0).collect();
    let based = calc_flooded_zone_bases(seeds, &edges, |k, forward, base| {
        Some(if forward {
            base * ratios[k]
        } else {
            base / ratios[k]
        })
    });

    // Branch ratings, per zone.
    let mut ampacity: Vec<Option<f64>> = vec![None; members.len()];
    let mut apparent: Vec<Option<f64>> = vec![None; members.len()];
    let mut rated = vec![0_usize; members.len()];
    let mut unrated = vec![0_usize; members.len()];
    let largest =
        |slot: &mut Option<f64>, value: f64| *slot = Some(slot.map_or(value, |v| v.max(value)));
    for line in network.lines() {
        let Some(zone) = zone_of(&line.bus_from) else {
            continue;
        };
        let code = network
            .line_codes()
            .iter()
            .find(|code| code.name.eq_ignore_ascii_case(&line.linecode));
        let current =
            positive(line.i_max.as_ref()).or_else(|| positive(code.and_then(|c| c.i_max.as_ref())));
        let power =
            positive(line.s_max.as_ref()).or_else(|| positive(code.and_then(|c| c.s_max.as_ref())));
        match (current, power) {
            (Some(current), _) => largest(&mut ampacity[zone], current),
            (None, Some(power)) => largest(&mut apparent[zone], power),
            (None, None) => {
                unrated[zone] += 1;
                continue;
            }
        }
        rated[zone] += 1;
    }
    for switch in network.switches().iter().filter(|s| !s.open) {
        let Some(zone) = zone_of(&switch.bus_from) else {
            continue;
        };
        if let Some(current) = positive(switch.i_max.as_ref()) {
            largest(&mut ampacity[zone], current);
            rated[zone] += 1;
        } else {
            unrated[zone] += 1;
        }
    }

    let mut table = McOpfZoneTable::default();
    for (zone, rows) in members.iter().enumerate() {
        let (voltage_base_v, voltage_rule) = match based.get(&zone) {
            Some(&base) if seeded.contains(&zone) => (base, McOpfVoltageBaseRule::Source),
            Some(&base) => (base, McOpfVoltageBaseRule::Transformer),
            None => (first_source_base, McOpfVoltageBaseRule::Unreached),
        };
        let branch_current = [
            ampacity[zone],
            apparent[zone].map(|power| power / voltage_base_v),
        ]
        .into_iter()
        .flatten()
        .reduce(f64::max);
        let transformer_current = winding_power[zone]
            .iter()
            .map(|per_phase| per_phase / voltage_base_v)
            .reduce(f64::max);
        let fixed = parameters.fixed_power_base_va;
        let (ampacity_power_base_va, ampacity_rule) = if has_source[zone] {
            (fixed, McOpfPowerBaseRule::SourceZone)
        } else if !touches[zone] {
            (fixed, McOpfPowerBaseRule::NoIsolatingTransformer)
        } else if 3.0_f64.sqrt() * voltage_base_v > parameters.low_voltage_threshold_v {
            (fixed, McOpfPowerBaseRule::AboveLowVoltage)
        } else if let Some(current) = branch_current {
            (voltage_base_v * current, McOpfPowerBaseRule::BranchAmpacity)
        } else if let Some(current) = transformer_current {
            (
                voltage_base_v * current,
                McOpfPowerBaseRule::TransformerRating,
            )
        } else {
            (
                parameters.fallback_power_base_va,
                McOpfPowerBaseRule::Fallback,
            )
        };
        for &bus_row in rows {
            table
                .zone_of_bus
                .insert(buses[bus_row].id.to_ascii_lowercase(), zone);
        }
        table.zones.push(McOpfZone {
            buses: rows.iter().map(|&r| buses[r].id.clone()).collect(),
            voltage_base_v,
            voltage_rule,
            ampacity_power_base_va,
            ampacity_rule,
            rated_branches: rated[zone],
            unrated_branches: unrated[zone],
        });
    }
    Ok(table)
}
