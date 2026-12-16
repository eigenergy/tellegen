//! Gate a generated radial circuit with the original constant-power law.
use std::collections::{BTreeMap, BTreeSet};

use powerio::{McAcPfInstance, MulticonductorNetwork};
use serde::{Deserialize, Serialize};
use tellegen::{solve_mc_ac_pf_instance, McLoadModelStatus, McPfOptions, McPfResult};

use super::{Demand, Feeder, Plan, SynthError};
use crate::geom::delaunay::UnionFind;
use SynthError::{Build, Engine};

/// ANSI C84.1 Range A service voltage screen for the modeled service classes.
pub const SERVICE_RANGE: [f64; 2] = [0.95, 1.05];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "schema", schemars(rename = "DistributionVoltage"))]
pub struct Voltage {
    pub bus: String,
    pub pair: [String; 2],
    pub volts: f64,
    pub nominal_v: f64,
    pub pu: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "schema", schemars(rename = "DistributionQuantity"))]
pub enum Quantity {
    CurrentA,
    ApparentVa,
}

/// The most heavily loaded conductor end or winding coil, including location.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "schema", schemars(rename = "DistributionLimit"))]
pub struct Limit {
    pub element: String,
    pub bus: String,
    pub terminal: String,
    pub quantity: Quantity,
    pub actual: f64,
    pub rating: f64,
    pub ratio: f64,
}

/// One checked snapshot. Voltage and rating observations alone cannot
/// qualify an unconverged solution or a modified load law.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "schema", schemars(rename = "DistributionCheck"))]
pub struct Check {
    pub demand: Demand,
    pub converged: bool,
    pub original_loads: bool,
    pub iterations: usize,
    pub kcl_residual_a: f64,
    pub min_service: Voltage,
    pub max_service: Voltage,
    pub line: Limit,
    pub winding: Limit,
    pub head_a: [f64; 3],
    /// Maximum deviation of phase current magnitudes from their mean, in percent.
    /// Undefined when there is no phase current.
    pub head_unbalance_pct: Option<f64>,
    /// Lines represented by more than six equivalent parallel runs.
    pub large_bundles: usize,
}

impl Check {
    /// All gates at this operating point. Head imbalance is a target only.
    pub fn passed(&self) -> bool {
        self.converged
            && self.original_loads
            && self.min_service.pu >= SERVICE_RANGE[0]
            && self.max_service.pu <= SERVICE_RANGE[1]
            && self.line.ratio <= 1.
            && self.winding.ratio <= 1.
    }
}

impl Plan {
    /// Solve a snapshot of the initial feeder design and check its service
    /// voltages, conductor ampacities and coil current and VA limits.
    ///
    /// # Errors
    /// Returns an error for a malformed design, failed assembly or missing
    /// measurement. Inspect [Check::passed] for numerical and physical failures.
    pub fn check(&self, feeder: usize, demand: Demand) -> Result<Check, SynthError> {
        let net = self.snapshot(feeder, demand)?;
        let (checks, _) = run(&self.feeders[feeder], net, demand)?;
        Ok(checks)
    }
}

// Check the built network, independently of the street tree. Both legs of
// a split transformer end on the same secondary bus and count as one edge.
fn radial(f: &Feeder, n: &MulticonductorNetwork) -> Result<(), SynthError> {
    let ids: BTreeMap<_, _> = n
        .buses()
        .iter()
        .enumerate()
        .map(|(i, b)| (b.id.as_str(), i))
        .collect();
    if n.sources().len() != 1
        || n.buses().len() != ids.len()
        || n.lines().len() + n.transformers().len() + 1 != ids.len()
    {
        return Err(Build("feeder must be a single-source tree".into()));
    }
    let mut sets = UnionFind::new(ids.len());
    let mut edge = |a: &str, b: &str| match (ids.get(a), ids.get(b)) {
        (Some(&i), Some(&j)) if sets.union(i, j) => Ok(()),
        _ => Err(Build(format!("invalid or cyclic feeder edge {a} to {b}"))),
    };
    for line in n.lines() {
        edge(&line.bus_from, &line.bus_to)?;
    }
    for xf in n.transformers() {
        let [primary, secondary, rest @ ..] = xf.windings.as_slice() else {
            return Err(Build(format!("incomplete transformer {}", xf.name)));
        };
        if rest.iter().any(|w| w.bus != secondary.bus) {
            return Err(Build(format!("unexpected third bus on {}", xf.name)));
        }
        edge(&primary.bus, &secondary.bus)?;
    }
    let meters: BTreeSet<_> = n.loads().iter().map(|l| l.bus.as_str()).collect();
    if meters.len() != f.buildings.len()
        || !f.buildings.iter().all(|i| {
            let id = format!("meter_{i}");
            ids.contains_key(id.as_str()) && meters.contains(id.as_str())
        })
    {
        return Err(Build(
            "customer coverage differs from feeder territory".into(),
        ));
    }
    Ok(())
}

fn service_voltages(
    n: &MulticonductorNetwork,
    r: &McPfResult,
) -> Result<(Voltage, Voltage), SynthError> {
    let terminals: BTreeMap<_, _> = r
        .terminals
        .iter()
        .map(|t| ((t.bus.as_str(), t.terminal.as_str()), t.voltage))
        .collect();
    let mut min: Option<Voltage> = None;
    let mut max: Option<Voltage> = None;
    for b in n.buses().iter().filter(|b| b.id.starts_with("meter_")) {
        let split = match b.terminals.len() {
            3 => true,
            4 => false,
            _ => return Err(Build(format!("unknown service at {}", b.id))),
        };
        let voltage = |t: &str| {
            terminals
                .get(&(b.id.as_str(), t))
                .copied()
                .ok_or_else(|| Engine(format!("missing voltage at {}.{t}", b.id)))
        };
        for (i, a) in b.terminals.iter().enumerate() {
            let from = voltage(a)?;
            for z in &b.terminals[i + 1..] {
                let to = voltage(z)?;
                let volts = (from.re - to.re).hypot(from.im - to.im);
                let nominal_v = match (split, a == "4" || z == "4") {
                    (true, true) => 120.,
                    (true, false) => 240.,
                    (false, true) => powerio::dist::electrical::calc_wye_phase_voltage(480.),
                    (false, false) => 480.,
                };
                let pu = volts / nominal_v;
                if !pu.is_finite() {
                    return Err(Engine(format!("invalid voltage at {}", b.id)));
                }
                let point = || Voltage {
                    bus: b.id.clone(),
                    pair: [a.clone(), z.clone()],
                    volts,
                    nominal_v,
                    pu,
                };
                if min.as_ref().is_none_or(|t| pu < t.pu) {
                    min = Some(point());
                }
                if max.as_ref().is_none_or(|t| pu > t.pu) {
                    max = Some(point());
                }
            }
        }
    }
    min.zip(max)
        .ok_or_else(|| Build("no service voltages".into()))
}

// Lossless through-current and adjacent uncharged spans can tie to solver
// precision. Keep the first in equipment order. Never hide an overload.
fn heavier(ratio: f64, prior: f64) -> bool {
    (ratio > 1. && prior <= 1.) || ratio > prior + 1e-10
}

fn thermal(n: &MulticonductorNetwork, r: &McPfResult) -> Result<(Limit, Limit), SynthError> {
    let mut ports = BTreeMap::new();
    for port in &r.element_ports {
        if port.kind != "line" && port.kind != "transformer" {
            continue;
        }
        let key = (
            port.element.as_str(),
            port.bus.as_str(),
            port.terminal.as_str(),
        );
        if ports.insert(key, port).is_some() {
            return Err(Engine(format!("duplicate equipment port {key:?}")));
        }
    }
    let measure = |worst: &mut Option<Limit>,
                   name: &str,
                   bus: &str,
                   terminal: &str,
                   quantity: Quantity,
                   rating: f64|
     -> Result<(), SynthError> {
        let port = ports
            .get(&(name, bus, terminal))
            .ok_or_else(|| Engine(format!("missing {name} port {bus}.{terminal}")))?;
        let value = match quantity {
            Quantity::CurrentA => port.current_into_element,
            Quantity::ApparentVa => port.power_into_element,
        };
        let actual = value.re.hypot(value.im);
        let ratio = actual / rating;
        if !rating.is_finite() || rating <= 0. || !ratio.is_finite() {
            return Err(Engine(format!("invalid measurement or rating for {name}")));
        }
        if worst.as_ref().is_none_or(|w| heavier(ratio, w.ratio)) {
            *worst = Some(Limit {
                element: name.into(),
                bus: bus.into(),
                terminal: terminal.into(),
                quantity,
                actual,
                rating,
                ratio,
            });
        }
        Ok(())
    };
    let mut line = None;
    for l in n.lines() {
        for (bus, map) in [
            (&l.bus_from, &l.terminal_map_from),
            (&l.bus_to, &l.terminal_map_to),
        ] {
            let ratings = l
                .i_max
                .as_ref()
                .filter(|v| v.len() == map.len())
                .ok_or_else(|| Build(format!("missing conductor ratings on {}", l.name)))?;
            for (t, &rating) in map.iter().zip(ratings) {
                measure(&mut line, &l.name, bus, t, Quantity::CurrentA, rating)?;
            }
        }
    }
    let mut winding = None;
    for xf in n.transformers() {
        let ratings = xf
            .extras
            .get("bmopf_winding_metadata")
            .ok_or_else(|| Build(format!("missing winding ratings on {}", xf.name)))?;
        for (i, w) in xf.windings.iter().enumerate() {
            let rating = |field: &str| {
                ratings[i.to_string()][field]
                    .as_f64()
                    .ok_or_else(|| Build(format!("missing {field} on {} winding {i}", xf.name)))
            };
            // Each hot terminal belongs to one coil. Midpoint current is
            // the *sum* of the two leg returns and is not a coil current.
            for t in w.terminal_map.iter().filter(|t| *t != "4") {
                measure(
                    &mut winding,
                    &xf.name,
                    &w.bus,
                    t,
                    Quantity::CurrentA,
                    rating("i_max")?,
                )?;
                measure(
                    &mut winding,
                    &xf.name,
                    &w.bus,
                    t,
                    Quantity::ApparentVa,
                    rating("s_max")? / xf.phases as f64,
                )?;
            }
        }
    }
    line.zip(winding)
        .ok_or_else(|| Build("missing service equipment".into()))
}

fn head(r: &McPfResult) -> Result<([f64; 3], Option<f64>), SynthError> {
    let mut amps = [0.; 3];
    for (i, value) in amps.iter_mut().enumerate() {
        let terminal = (i + 1).to_string();
        let source = r
            .source_reactions
            .iter()
            .find(|s| s.terminal == terminal)
            .ok_or_else(|| Engine(format!("missing source phase {terminal}")))?;
        *value = source
            .current_into_network
            .re
            .hypot(source.current_into_network.im);
    }
    let mean = amps.iter().sum::<f64>() / 3.;
    if !mean.is_finite() {
        return Err(Engine("invalid head current".into()));
    }
    let deviation = amps
        .into_iter()
        .map(|a| (a - mean).abs())
        .fold(0., f64::max);
    Ok((amps, (mean > 0.).then(|| deviation / mean * 100.)))
}

pub(super) fn run(
    f: &Feeder,
    net: MulticonductorNetwork,
    demand: Demand,
) -> Result<(Check, McAcPfInstance), SynthError> {
    radial(f, &net)?;
    let case = McAcPfInstance::from_network(net).map_err(|e| Build(e.to_string()))?;
    let options = McPfOptions {
        tolerance: 1e-8,
        voltage_envelope: false,
        ..Default::default()
    };
    let r = solve_mc_ac_pf_instance(&case, &options).map_err(Engine)?;
    let (min_service, max_service) = service_voltages(case.network(), &r)?;
    let (line, winding) = thermal(case.network(), &r)?;
    let (head_a, head_unbalance_pct) = head(&r)?;
    let original_loads = r
        .load_model
        .is_some_and(|l| l.status == McLoadModelStatus::Original);
    let large_bundles = case
        .network()
        .lines()
        .iter()
        .filter(|l| l.extras["synth"]["warning"].is_string())
        .count();
    let report = Check {
        demand,
        converged: r.converged,
        original_loads,
        iterations: r.iterations,
        kcl_residual_a: r.physical_kcl_residual,
        min_service,
        max_service,
        line,
        winding,
        head_a,
        head_unbalance_pct,
        large_bundles,
    };
    Ok((report, case))
}

#[cfg(test)]
mod tests;
