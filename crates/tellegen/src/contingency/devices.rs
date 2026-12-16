//! Fixed and regulating injections at the AC terminals of HVDC lines and shunt compensators.
//! A device is taken out of service once its terminal injections have been
//! assigned. These generators are excluded from machine dispatch and reporting.

use std::collections::{HashMap, HashSet};

use powerio::{BalancedNetwork, BusId, BusType, Generator, Hvdc as Line};
use powerio_tx::{
    HvdcConverter, HvdcConverterKind, StaticVarCompensator, StaticVarCompensatorRegulationMode,
    TerminalReference,
};
use serde_json::Value;

const DC: &str = "tellegen:hvdc:";
const FACTS: &str = "tellegen:svc:";
pub(crate) const DEFAULT_SHARE: f64 = 100.0;
const SHARE: &str = "psse_rmpct";

/// Return the original HVDC row for a projected terminal.
pub fn link(generator: &Generator) -> Option<usize> {
    let (row, end) = generator
        .uid
        .as_deref()?
        .strip_prefix(DC)?
        .split_once(':')?;
    matches!(end, "from" | "to")
        .then(|| row.parse().ok())
        .flatten()
}

/// Whether this generator represents a projected terminal.
pub fn is_synthetic(generator: &Generator) -> bool {
    link(generator).is_some()
        || generator
            .uid
            .as_deref()
            .and_then(|u| u.strip_prefix(FACTS))
            .is_some_and(|row| row.parse::<usize>().is_ok())
}

/// Voltage regulation shares by generator identifier.
pub fn shares(net: &BalancedNetwork) -> HashMap<&str, f64> {
    net.detailed_connectivity()
        .iter()
        .flat_map(|d| &d.component_metadata)
        .filter(|m| m.component.component_type() == "generator")
        .filter_map(|m| {
            let fraction = m.properties.get(SHARE)?.parse::<f64>().ok()?;
            fraction
                .is_finite()
                .then_some((m.component.local_id(), fraction))
        })
        .collect()
}

/// Source rows and injections represented in the working network.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProjectionReport {
    /// Each source HVDC row and the two terminal generator rows, in order.
    pub lines: Vec<(usize, [usize; 2])>,
    /// Number of LCC lines with an operating point from the bridge equations.
    pub lcc_lines: usize,
    /// Total reactive demand across both ends of those lines, in MVAr.
    pub lcc_mvar: f64,
    /// Number of static var compensators represented by generators.
    pub svcs: usize,
    /// Active links omitted by request.
    pub ignored: usize,
    /// In-service link rows omitted because a terminal was already inactive.
    pub inactive_hvdc: Vec<usize>,
}

/// A working network for the solver. Keep the original PowerIO module for export.
#[derive(Debug)]
pub struct Projection {
    /// Solver input with each active device counted once.
    pub network: BalancedNetwork,
    /// Mapping from devices to terminal injections.
    pub report: ProjectionReport,
}

/// Model shunt compensators and the scheduled AC injections of HVDC links.
/// Set `include_hvdc` to false to omit the transfers from this study.
/// The source stays intact even if one of the operating points is invalid.
pub fn project(source: &BalancedNetwork, include_hvdc: bool) -> Result<Projection, String> {
    source.validate().map_err(|e| e.to_string())?;
    if source.generators().iter().any(is_synthetic) {
        return Err("project devices only on an original network".into());
    }
    source
        .require_no_ac_dc_equivalent()
        .map_err(|e| e.to_string())?;
    if !source.base_mva().is_finite() || source.base_mva() <= 0.0 {
        return Err("the network needs a positive, finite power base".into());
    }
    let mut network = source.clone();
    let report = build(&mut network, include_hvdc)?;
    Ok(Projection { network, report })
}

/// A fixed or voltage-regulating terminal in the solver network.
struct Machine {
    bus: BusId,
    p: f64,
    /// `(qg, qmin, qmax)`.
    q: (f64, f64, f64),
    /// The bus it holds and the voltage it holds there, per unit.
    regulation: Option<(BusId, f64)>,
    rmpct: f64,
    uid: String,
    in_service: bool,
}

impl Machine {
    fn fixed(bus: BusId, p: f64, q: f64, uid: String) -> Self {
        Machine {
            bus,
            p,
            q: (q, q, q),
            regulation: None,
            rmpct: DEFAULT_SHARE,
            uid,
            in_service: true,
        }
    }

    fn into_generator(self) -> Generator {
        let mut g = Generator::new(self.bus);
        g.pg = self.p;
        g.pmax = self.p;
        g.pmin = self.p;
        (g.qg, g.qmin, g.qmax) = self.q;
        g.mbase = 100.0;
        g.in_service = self.in_service;
        g.voltage_regulation_on = self.regulation.is_some();
        if let Some((at, vg)) = self.regulation {
            g.vg = vg;
            g.regulated_bus = (at != self.bus).then_some(at);
        }
        g.uid = Some(self.uid);
        g
    }
}

/// Bus status, voltage and base kV for each converter and remote control point.
struct Buses(HashMap<BusId, (BusType, f64, f64)>);

impl Buses {
    fn new(net: &BalancedNetwork) -> Self {
        Buses(
            net.buses()
                .iter()
                .map(|b| (b.id, (b.kind, b.vm, b.base_kv)))
                .collect(),
        )
    }

    fn declared(&self, bus: BusId) -> bool {
        self.0.contains_key(&bus)
    }

    /// Declared and not isolated.
    fn live(&self, bus: BusId) -> bool {
        self.0.get(&bus).is_some_and(|b| b.0 != BusType::Isolated)
    }

    /// Voltage used by a converter at its terminal.
    fn vm(&self, bus: BusId) -> f64 {
        match self.0.get(&bus) {
            Some(&(kind, vm, _)) if kind != BusType::Isolated && vm > 0.0 => vm,
            _ => 1.0,
        }
    }

    /// A positive, finite base kV.
    fn kv(&self, bus: BusId) -> Option<f64> {
        self.0
            .get(&bus)
            .map(|b| b.2)
            .filter(|kv| kv.is_finite() && *kv > 0.0)
    }
}

/// Apply the selected projection to an owned working copy.
pub(crate) fn build(
    net: &mut BalancedNetwork,
    inject_hvdc: bool,
) -> Result<ProjectionReport, String> {
    let base = if net.is_normalized() {
        net.base_mva()
    } else {
        1.0
    };
    let buses = Buses::new(net);
    let mut built = ProjectionReport::default();
    let mut machines = Vec::new();
    if inject_hvdc {
        // Each injecting line has two ordered terminals. A link whose
        // source already isolates one end injects at neither end. A later
        // island cut can still retain one side of an active transfer.
        let injections = net.calc_hvdc_injections();
        built.inactive_hvdc = injections.inactive_terminal;
        for pair in injections.terminals.chunks_exact(2) {
            let row = pair[0].row;
            let line = &net.hvdc()[row];
            let ends = match kind(line, row)? {
                Kind::Lcc => lcc(line, row, &buses, base, &mut built)?,
                Kind::Vsc => vsc(net, line, row, &buses, base)?,
            };
            let first = net.generators().len() + machines.len();
            built.lines.push((row, [first, first + 1]));
            machines.extend(ends);
        }
    } else {
        built.ignored = net.hvdc().iter().filter(|line| line.in_service).count();
        for g in net
            .generators_mut()
            .iter_mut()
            .filter(|g| link(g).is_some())
        {
            g.in_service = false;
        }
    }
    for line in net.hvdc_mut().iter_mut() {
        line.in_service = false;
    }
    for (row, svc) in net.static_var_compensators().iter().enumerate() {
        if !svc.in_service || !buses.live(svc.bus) {
            continue;
        }
        machines.push(compensator(net, svc, row, &buses, base)?);
        built.svcs += 1;
    }
    for svc in net.static_var_compensators_mut().iter_mut() {
        svc.in_service = false;
    }
    for machine in &machines {
        let (q, min, max) = machine.q;
        if !machine.p.is_finite() || !q.is_finite() || min.is_nan() || max.is_nan() || min > max {
            return Err(format!(
                "{} has an invalid terminal injection or reactive range",
                machine.uid
            ));
        }
    }
    let regulating: HashSet<BusId> = machines
        .iter()
        .filter(|m| m.in_service && m.regulation.is_some())
        .map(|m| m.bus)
        .collect();
    for bus in net.buses_mut().iter_mut() {
        if bus.kind == BusType::Pq && regulating.contains(&bus.id) {
            bus.kind = BusType::Pv;
        }
    }
    let mut ids: HashSet<&str> = net
        .generators()
        .iter()
        .filter_map(|g| g.uid.as_deref())
        .collect();
    if let Some(collision) = machines.iter().find(|m| !ids.insert(&m.uid)) {
        return Err(format!(
            "the terminal generator identity {} is already in use",
            collision.uid
        ));
    }
    let rmpcts: Vec<(String, f64)> = machines
        .iter()
        .filter(|m| m.rmpct != DEFAULT_SHARE)
        .map(|m| (m.uid.clone(), m.rmpct))
        .collect();
    net.generators_mut()
        .extend(machines.into_iter().map(Machine::into_generator));
    if !rmpcts.is_empty() {
        let connectivity = std::sync::Arc::make_mut(
            net.detailed_connectivity_mut()
                .get_or_insert_with(Default::default),
        );
        for (uid, value) in rmpcts {
            let component =
                powerio::ComponentId::new("generator", &uid).map_err(|e| e.to_string())?;
            let metadata: powerio::network::ComponentMetadata =
                serde_json::from_value(serde_json::json!({
                    "component": component, "properties": { SHARE: value.to_string() }
                }))
                .map_err(|e| e.to_string())?;
            connectivity.component_metadata.push(metadata);
        }
    }
    Ok(built)
}

/// Identify a line even when its source name is missing.
fn line_name(line: &Line, row: usize) -> String {
    let name = ["psse_dc_name", "psse_vsc_name"]
        .iter()
        .find_map(|key| line.extras.get(*key).and_then(Value::as_str))
        .map(str::to_string)
        .or_else(|| line.uid.clone())
        .unwrap_or_else(|| format!("row {row}"));
    format!("{name} ({}-{})", line.from, line.to)
}

/// The converters of a line the contingency model represents.
enum Kind {
    Lcc,
    Vsc,
}

/// Treat links without an explicit technology at either end as line-commutated.
fn kind(line: &Line, row: usize) -> Result<Kind, String> {
    use HvdcConverterKind::{Lcc, Vsc};
    match [&line.converter1, &line.converter2].map(|c| c.as_ref().map(|c| c.kind)) {
        [None, None] | [Some(Lcc), Some(Lcc)] => Ok(Kind::Lcc),
        [Some(Vsc), Some(Vsc)] => Ok(Kind::Vsc),
        [a, b] => Err(format!(
            "HVDC line {} has incompatible converter types ({} and {}). Both ends must use the same technology",
            line_name(line, row),
            describe(a),
            describe(b)
        )),
    }
}

fn describe(kind: Option<HvdcConverterKind>) -> &'static str {
    match kind {
        None => "unstated",
        Some(HvdcConverterKind::Lcc) => "LCC",
        Some(HvdcConverterKind::Vsc) => "VSC",
        Some(_) => "of another kind",
    }
}

/// An LCC line's two fixed machines.
fn lcc(
    line: &Line,
    row: usize,
    buses: &Buses,
    base: f64,
    built: &mut ProjectionReport,
) -> Result<[Machine; 2], String> {
    let [(from, pf, qf), (to, pt, qt)] = line.calc_terminal_injections();
    let carries = line.pf != 0.0 || line.pt != 0.0;
    let (qf, qt) = if line.has_lcc_converter_record() && carries {
        // Convert per unit to MW before evaluating the bridge equations.
        let mut physical = line.clone();
        physical.pf *= base;
        physical.pt *= base;
        let (vf, vt) = (buses.vm(from), buses.vm(to));
        let point = physical.calc_lcc_operating_point(vf, vt).ok_or_else(|| {
            format!(
                "DC line {} has no operating point at {vf} and {vt} pu. Check its converter bases, angles and transfer",
                line_name(line, row)
            )
        })?;
        built.lcc_lines += 1;
        built.lcc_mvar += point.rectifier.q_mvar + point.inverter.q_mvar;
        // Each converter draws its reactive power from its bus.
        (
            -point.rectifier.q_mvar / base,
            -point.inverter.q_mvar / base,
        )
    } else {
        (qf, qt)
    };
    Ok([
        terminal(Machine::fixed(from, pf, qf, uid(row, "from")), buses),
        terminal(Machine::fixed(to, pt, qt, uid(row, "to")), buses),
    ])
}

fn uid(row: usize, end: &str) -> String {
    format!("{DC}{row}:{end}")
}

/// A machine at a bus that is isolated or not declared is out of service.
fn terminal(mut machine: Machine, buses: &Buses) -> Machine {
    machine.in_service = buses.live(machine.bus);
    machine
}

/// A VSC line's two machines.
fn vsc(
    net: &BalancedNetwork,
    line: &Line,
    row: usize,
    buses: &Buses,
    base: f64,
) -> Result<[Machine; 2], String> {
    let name = line_name(line, row);
    let records = [1, 2].map(|side| {
        line.extras
            .get(&format!("psse_vsc_converter{side}"))
            .and_then(Value::as_object)
    });
    if records.iter().any(Option::is_some)
        && !line
            .nominal_voltage_kv
            .is_some_and(|v| v.is_finite() && v > 0.0)
    {
        return Err(format!(
            "VSC DC line {name} has no feasible DC schedule at a positive voltage"
        ));
    }
    let [(from, pf, qf), (to, pt, qt)] = line.calc_terminal_injections();
    let end = |side: usize| -> Result<Machine, String> {
        let (converter, bus, p, q, limits, end) = if side == 1 {
            (
                &line.converter1,
                from,
                pf,
                qf,
                (line.qminf, line.qmaxf),
                "from",
            )
        } else {
            (&line.converter2, to, pt, qt, (line.qmint, line.qmaxt), "to")
        };
        let converter = converter
            .as_ref()
            .ok_or_else(|| format!("VSC DC line {name}: converter {side} is not stated"))?;
        let record = records[side - 1];
        let field = |key: &str| record.and_then(|r| r.get(key)).and_then(Value::as_f64);
        let what = format!("VSC DC line {name}: the converter at bus {bus}");
        let smax = field("smax").unwrap_or(0.0) / base;
        if smax > 0.0 && p.abs() > smax {
            return Err(format!(
                "{what} schedules {} MW above its {} MVA limit",
                p * base,
                smax * base
            ));
        }
        let machine = if converter.voltage_regulator_on == Some(true) {
            let remote = record
                .and_then(|r| r.get("vsreg"))
                .and_then(Value::as_u64)
                .filter(|&b| b != 0)
                .map(|b| BusId(b as usize));
            let at = resolve(
                net,
                converter.regulating_terminal.as_ref(),
                remote,
                bus,
                buses,
                &what,
            )?;
            let vg = setpoint(converter, at, buses)
                .or_else(|| record.map(|_| if side == 1 { line.vf } else { line.vt }))
                .filter(|vg| vg.is_finite() && *vg > 0.0)
                .ok_or_else(|| format!("{what} holds an AC voltage but states no setpoint"))?;
            let (mut qmin, mut qmax) = limits;
            if qmin.is_nan() || qmax.is_nan() {
                return Err(format!("{what} has an invalid reactive range"));
            }
            if smax > 0.0 {
                let cap = (smax * smax - p * p).max(0.0).sqrt();
                (qmin, qmax) = (qmin.max(-cap), qmax.min(cap));
            }
            if qmin > qmax {
                return Err(format!(
                    "{what} states MINQ {} and MAXQ {}, which leave no reactive range inside SMAX {} MVA at {} MW",
                    limits.0 * base,
                    limits.1 * base,
                    smax * base,
                    p * base
                ));
            }
            Machine {
                bus,
                p,
                q: (0f64.max(qmin).min(qmax), qmin, qmax),
                regulation: Some((at, vg)),
                rmpct: field("rmpct").unwrap_or(DEFAULT_SHARE),
                uid: uid(row, end),
                in_service: true,
            }
        } else {
            if record.is_some() && converter.power_factor.is_none() {
                return Err(format!("{what} specifies an unsupported AC control mode"));
            }
            // PowerIO retains the stated power factor even when the derived
            // reactive injection was clamped to zero during import.
            if let Some(pf) = converter.power_factor {
                if !pf.is_finite() || pf.abs() > 1.0 || (pf == 0.0 && p != 0.0) {
                    return Err(format!(
                        "{what} has infeasible power factor {pf} at {} MW",
                        p * base
                    ));
                }
            }
            if smax > 0.0 && p.hypot(q) > smax {
                return Err(format!(
                    "{what} exceeds its {} MVA limit at the stated power factor",
                    smax * base
                ));
            }
            Machine::fixed(bus, p, q, uid(row, end))
        };
        Ok(terminal(machine, buses))
    };
    Ok([end(1)?, end(2)?])
}

/// A converter's voltage setpoint in per unit of the bus it regulates.
fn setpoint(converter: &HvdcConverter, at: BusId, buses: &Buses) -> Option<f64> {
    Some(converter.voltage_setpoint_kv? / buses.kv(at)?)
}

fn resolve(
    net: &BalancedNetwork,
    terminal: Option<&TerminalReference>,
    stated: Option<BusId>,
    own: BusId,
    buses: &Buses,
    what: &str,
) -> Result<BusId, String> {
    let at = match terminal {
        Some(t) => terminal_bus(net, t).ok_or_else(|| {
            format!(
                "{what} regulates terminal {} of {}, which stands at no bus of the network",
                t.terminal, t.equipment
            )
        })?,
        None => stated.unwrap_or(own),
    };
    if !buses.declared(at) {
        return Err(format!(
            "{what} regulates bus {at}, which the network does not hold"
        ));
    }
    Ok(at)
}

/// Resolve a node or bus-breaker terminal to its electrical bus.
fn terminal_bus(net: &BalancedNetwork, reference: &TerminalReference) -> Option<BusId> {
    let detailed = net.detailed_connectivity().as_deref()?;
    let terminal = detailed
        .terminals
        .iter()
        .find(|t| t.equipment == reference.equipment && t.terminal == reference.terminal)?;
    if let Some(node) = &terminal.node {
        return detailed
            .connectivity_nodes
            .iter()
            .find(|n| &n.component == node)?
            .calculated_bus;
    }
    let bus = terminal
        .bus
        .as_ref()
        .or(terminal.connectable_bus.as_ref())?;
    detailed
        .bus_breaker_buses
        .iter()
        .find(|b| &b.component == bus)?
        .calculated_bus
}

/// A static var compensator's machine.
fn compensator(
    net: &BalancedNetwork,
    svc: &StaticVarCompensator,
    row: usize,
    buses: &Buses,
    base: f64,
) -> Result<Machine, String> {
    let name = svc
        .extras
        .get("psse_name")
        .and_then(Value::as_str)
        .map(str::to_string)
        .or_else(|| svc.uid.clone())
        .unwrap_or_else(|| row.to_string());
    let what = format!("FACTS device {name} at bus {}", svc.bus);
    if let Some(mode) = svc.extras.get("psse_mode") {
        return Err(format!("{what} uses unsupported control mode {mode}"));
    }
    let uid = format!("{FACTS}{row}");
    if !(svc.regulating && svc.regulation_mode == StaticVarCompensatorRegulationMode::Voltage) {
        // The stated terminal power, positive from the bus into the device.
        return Ok(Machine::fixed(svc.bus, -svc.p, -svc.q, uid));
    }
    let fcreg = svc
        .extras
        .get("psse_fcreg")
        .and_then(Value::as_u64)
        .filter(|&b| b > 0)
        .map(|b| BusId(b as usize));
    let at = resolve(
        net,
        svc.regulating_terminal.as_ref(),
        fcreg,
        svc.bus,
        buses,
        &what,
    )?;
    // powerio states the susceptance on the device bus's base and the
    // setpoint on the regulated bus's, each 1 kV when the bus states none
    // (the regulated bus falling back to the device's).
    let kv = buses.kv(svc.bus).unwrap_or(1.0);
    let vg = svc.voltage_setpoint_kv / buses.kv(at).unwrap_or(kv);
    if !vg.is_finite() || vg <= 0.0 {
        return Err(format!(
            "{what} holds a voltage but states no setpoint (VSET {vg})"
        ));
    }
    let (qmin, qmax) = (
        powerio::electrical::calc_rated_power(svc.b_min_siemens, kv) / base,
        powerio::electrical::calc_rated_power(svc.b_max_siemens, kv) / base,
    );
    if qmin.is_nan() || qmax.is_nan() || qmin > qmax {
        return Err(format!(
            "{what} states a susceptance range from {} to {} siemens, which holds no reactive output",
            svc.b_min_siemens, svc.b_max_siemens
        ));
    }
    Ok(Machine {
        bus: svc.bus,
        // Voltage regulation leaves the assigned active withdrawal unchanged.
        p: -svc.p,
        q: (0f64.max(qmin).min(qmax), qmin, qmax),
        regulation: Some((at, vg)),
        rmpct: svc
            .extras
            .get(SHARE)
            .and_then(Value::as_f64)
            .unwrap_or(DEFAULT_SHARE),
        uid,
        in_service: true,
    })
}

#[cfg(test)]
mod tests;
