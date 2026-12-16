//! Build one physical feeder from a routed street tree.
mod layout;
mod lines;

use std::collections::BTreeMap;
use std::f64::consts::TAU;

use powerio::dist::{
    electrical::{
        calc_line_current, calc_reactive_ratio, calc_wye_phase_voltage, ReactiveRatioForm, SQRT_3,
    },
    Configuration, CoordinateSpace, DistBus, DistCoordsKind, DistGeoMeta, DistLoad,
    DistLoadVoltageModel, DistLocation, DistTransformer, DistWinding, DistWindingConn, Extras,
    MulticonductorNetwork, VoltageSource,
};
use serde_json::{json, Value};

use super::{profiles, Building, Demand, Feeder, Plan, Point, Station, SynthError};
use crate::geom::haversine_km;
use layout::{Group, Tap};
use lines::Cable;

const ABCN: &[&str] = &["1", "2", "3", "4"];
const SPLIT: &[&str] = &["1", "2", "4"];
const SERVICE_V: f64 = 480.;
const PF: f64 = 0.95;
const HZ: f64 = 60.;
const HEADROOM: f64 = 1.2;
// Explicit OpenDSS continuation outside the native power flow's nominal band.
const DSS_BANDS: [(&str, f64); 3] = [("vlowpu", 0.5), ("vminpu", 0.85), ("vmaxpu", 1.15)];
const LEG1: f64 = 0.35;
const LEG2: f64 = 0.25;
const ACROSS: f64 = 0.4;

fn terminals(names: &[&str]) -> Vec<String> {
    names.iter().map(|&s| s.to_owned()).collect()
}

fn extras(data: Value) -> Extras {
    Extras::from([("synth".into(), data)])
}

fn distance(a: Point, b: Point) -> f64 {
    haversine_km(a.0, a.1, b.0, b.1) * 1000.
}

fn bus(net: &mut MulticonductorNetwork, id: &str, (x, y): Point, cable: Cable, data: Value) {
    let mut b = DistBus::new(id, cable.map());
    b.location = Some(DistLocation { x, y, kind: None });
    b.grounded = terminals(&["4"]);
    b.extras = extras(data);
    net.buses_mut().push(b);
}

#[derive(Default)]
pub(super) struct Upgrades {
    /// Number of doublings for each incoming line, by receiving bus.
    pub lines: BTreeMap<String, u8>,
    /// Number of steps up the catalogue, by service group.
    pub transformers: BTreeMap<usize, usize>,
}

impl Plan {
    /// Build just one typed network, with zero-based feeder index and
    /// constant-power demand scaled by `loading` in [0, 1]. Equipment,
    /// phasing and grouping always use the plan's coincident peak.
    ///
    /// # Errors
    /// Returns an error for an unknown feeder, invalid loading, malformed
    /// tree or equipment outside the supported range. The returned network
    /// has passed PowerIO's instance checks. Voltage and thermal performance
    /// still require a power flow.
    pub fn circuit(
        &self,
        feeder: usize,
        loading: f64,
    ) -> Result<MulticonductorNetwork, SynthError> {
        self.snapshot(feeder, Demand::Fraction(loading))
    }

    /// Build a feeder with uniform or hourly loads and the same peak design.
    ///
    /// # Errors
    /// Returns the errors of [Self::circuit] and rejects hours outside 0–23.
    pub fn snapshot(
        &self,
        feeder: usize,
        demand: Demand,
    ) -> Result<MulticonductorNetwork, SynthError> {
        self.build(feeder, demand, &Upgrades::default())
    }

    pub(super) fn build(
        &self,
        feeder: usize,
        demand: Demand,
        upgrades: &Upgrades,
    ) -> Result<MulticonductorNetwork, SynthError> {
        demand.validate()?;
        let f = self
            .feeders
            .get(feeder)
            .ok_or_else(|| SynthError::InvalidRequest(format!("unknown feeder {feeder}")))?;
        let station = self
            .stations
            .get(f.station)
            .ok_or_else(|| SynthError::InvalidRequest(format!("unknown station {}", f.station)))?;
        let (taps, groups) = layout::design(self, feeder, f, station)?;
        let mut net = MulticonductorNetwork::named(format!("feeder_{feeder}"));
        *net.base_frequency_mut() = HZ;
        *net.geo_mut() = Some(DistGeoMeta {
            space: CoordinateSpace::Geographic {
                crs: Some("EPSG:4326".into()),
            },
            kind: Some(DistCoordsKind::Derived),
        });
        *net.extras_mut() = extras(json!({
            "rule":"radial_street_feeder", "feeder":feeder, "station":f.station,
            "demand":demand, "profiles":profiles::attribution(), "peak_kw":f.peak_kw, "phase_kw":taps[0].phase_kw,
            "request":self.request, "osm":self.osm, "upstream_sites_sha256":self.upstream_sites_sha256,
            "synth_version":crate::VERSION, "powerio_version":powerio::VERSION,
            "max_split_kw":layout::MAX_SPLIT_KW, "max_street_m":layout::MAX_STREET_M,
            "max_customers":layout::MAX_CUSTOMERS
        }));
        net.extras_mut().insert(
            "bmopf_terminal_conventions".into(),
            json!({"phase":["1","2","3"],"neutral":["4"],"earth":["0"]}),
        );
        let tree = Tree {
            plan: self,
            f,
            station,
            taps,
            upgrades,
        };
        tree.primary(&mut net)?;
        for (g, group) in groups.iter().enumerate() {
            tree.service(&mut net, g, group, demand)?;
        }
        // PowerIO checks electrical readiness and source coverage of every island.
        powerio::McAcPfInstance::from_network(net.clone())
            .map_err(|e| SynthError::Build(e.to_string()))?;
        Ok(net)
    }

    /// Prepare the same feeder for multiconductor optimal power flow.
    /// Use [Self::circuit] to export the modeled case with its source and
    /// transformer settings. The OPF instance uses native electrical defaults
    /// and keeps each generation record under `provenance`.
    pub fn opf_instance(
        &self,
        feeder: usize,
        loading: f64,
    ) -> Result<powerio::McAcOpfInstance, SynthError> {
        let net = self.circuit(feeder, loading)?;
        opf(net, self.stations[self.feeders[feeder].station].primary_kv)
    }
}

fn opf(mut net: MulticonductorNetwork, kv: f64) -> Result<powerio::McAcOpfInstance, SynthError> {
    // Preserve provenance in the field recognized by the OPF builder.
    fn keep(data: &mut Extras) {
        if let Some(record) = data.remove("synth") {
            data.insert("provenance".into(), record);
        }
    }
    keep(net.extras_mut());
    for b in net.buses_mut() {
        keep(&mut b.extras);
    }
    for l in net.lines_mut() {
        keep(&mut l.extras);
    }
    for code in net.line_codes_mut() {
        keep(&mut code.extras);
    }
    for load in net.loads_mut() {
        keep(&mut load.extras);
        for (key, v) in DSS_BANDS {
            if load.extras.remove(key).and_then(|x| x.as_f64()) != Some(v) {
                return Err(SynthError::Build(format!(
                    "{} has inconsistent {key}",
                    load.name
                )));
            }
        }
    }
    for t in net.transformers_mut() {
        keep(&mut t.extras);
        // An explicit zero suppresses the OpenDSS shunt. Native networks
        // have no such shunt by default.
        if t.extras.remove("ppm_antifloat").and_then(|x| x.as_f64()) != Some(0.) {
            return Err(SynthError::Build(format!(
                "{} requires zero anti-float admittance for OPF",
                t.name
            )));
        }
    }
    for source in net.sources_mut() {
        if source.extras.remove("pu").and_then(|x| x.as_f64()) != Some(1.)
            || source.extras.remove("basekv").and_then(|x| x.as_f64()) != Some(kv)
            || source.v_magnitude != [calc_wye_phase_voltage(kv * 1000.); 3]
        {
            return Err(SynthError::Build(
                "inconsistent feeder source ratings".into(),
            ));
        }
    }
    powerio::McAcOpfInstance::from_network(net).map_err(|e| SynthError::Build(e.to_string()))
}

struct Tree<'a> {
    plan: &'a Plan,
    f: &'a Feeder,
    station: &'a Station,
    taps: Vec<Tap>,
    upgrades: &'a Upgrades,
}

impl Tree<'_> {
    fn primary(&self, net: &mut MulticonductorNetwork) -> Result<(), SynthError> {
        let s = self.station;
        let v = calc_wye_phase_voltage(s.primary_kv * 1000.);
        let amps = |tap: &Tap| {
            let kw = tap.phase_kw.into_iter().fold(0., f64::max);
            calc_line_current(kw * 1000. / PF, v, 1.)
        };
        let vertex = s.vertex;
        let point = self.plan.vertices[vertex];
        let lead = distance(s.position, point);
        let root = format!("p{vertex}");
        let id = if lead > 0. { "station" } else { &root };
        bus(
            net,
            id,
            s.position,
            Cable::Trunk,
            json!({"rule":"ideal_station","station":s}),
        );
        let mut source = VoltageSource::new(
            "grid",
            id,
            terminals(&ABCN[..3]),
            vec![v; 3],
            vec![0., -TAU / 3., TAU / 3.],
        );
        // MC Study mode accepts only electrical source metadata on this row.
        source.extras.insert("basekv".into(), json!(s.primary_kv));
        source.extras.insert("pu".into(), json!(1.));
        net.sources_mut().push(source);
        if lead > 0. {
            bus(
                net,
                &root,
                point,
                Cable::Trunk,
                json!({"rule":"station_tap","vertex":vertex}),
            );
            Cable::Trunk.connect(
                net,
                (id, &root),
                self.upgrades,
                lead,
                amps(&self.taps[0]),
                json!({"rule":"station_lead","vertex":vertex}),
            )?;
        }
        // Keep a three-phase exit. Elsewhere use a single hot only if
        // every primary load downstream calls for that same hot.
        let exit = self
            .taps
            .iter()
            .enumerate()
            .skip(1)
            .filter(|(_, tap)| tap.parent == 0)
            .max_by(|(_, a), (_, b)| amps(a).total_cmp(&amps(b)))
            .map(|(i, _)| i);
        for (i, tap) in self.taps.iter().enumerate().skip(1) {
            let span = self.f.spans[i - 1];
            let mut phases = (0..3).filter(|&p| tap.phase_kw[p] > 0.);
            let (cable, rule) = match (phases.next(), phases.next()) {
                (None, _) => continue, // served entirely by a street secondary
                (Some(p), None) if Some(i) != exit => (Cable::Lateral(p), "lateral"),
                _ => (Cable::Trunk, "trunk"),
            };
            let to = format!("p{}", span.to);
            bus(
                net,
                &to,
                self.plan.vertices[span.to],
                cable,
                json!({"rule":"primary_tap","vertex":span.to}),
            );
            cable.connect(
                net,
                (&format!("p{}", span.from), &to),
                self.upgrades,
                span.length_m,
                amps(tap),
                json!({"rule": rule, "span": span, "phase_kw": tap.phase_kw}),
            )?;
        }
        Ok(())
    }

    fn service(
        &self,
        net: &mut MulticonductorNetwork,
        g: usize,
        group: &Group,
        demand: Demand,
    ) -> Result<(), SynthError> {
        let first = group.members[0].0;
        let vertex = self.taps[first].vertex;
        let split = group.phase.is_some();
        let cable = if split {
            Cable::Triplex
        } else {
            Cable::FourWire
        };
        let secondary = |v: usize| format!("s{g}_{v}");
        let mut id = secondary(vertex);
        bus(
            net,
            &id,
            self.plan.vertices[vertex],
            cable,
            json!({"rule":"transformer_secondary","vertex":vertex,"group":g}),
        );
        let xf = transformer(
            g,
            group,
            self.station.primary_kv * 1000.,
            vertex,
            &id,
            self.upgrades,
        )?;
        net.transformers_mut().push(xf);
        let mut previous = first;

        let mut path = Vec::new();
        for (k, &(tap, i)) in group.members.iter().enumerate() {
            let b = &self.plan.buildings[i];
            let mut at = tap;
            while at != previous {
                path.push(self.f.spans[at - 1]);
                at = self.taps[at].parent;
            }
            // Sum at most six terms. Subtracting the served share from the
            // whole can erase the last customer's demand on a long street.
            let downstream = group.members[k..]
                .iter()
                .map(|&(_, member)| self.plan.buildings[member].peak_kw)
                .sum();
            while let Some(span) = path.pop() {
                let to = secondary(span.to);
                bus(
                    net,
                    &to,
                    self.plan.vertices[span.to],
                    cable,
                    json!({"rule":"secondary_tap","vertex":span.to,"group":g}),
                );
                cable.connect(
                    net,
                    (&id, &to),
                    self.upgrades,
                    span.length_m,
                    split_amps(downstream),
                    json!({"rule":"street_triplex","span":span,"group":g}),
                )?;
                id = to;
            }
            previous = tap;
            let meter = format!("meter_{i}");
            let data =
                json!({"rule":"service_drop","group":g,"building":i,"way":b.way,"vertex":b.vertex});
            bus(net, &meter, b.position, cable, data.clone());
            let amps = if split {
                split_amps(b.peak_kw)
            } else {
                calc_line_current(b.peak_kw * 1000. / PF, SERVICE_V, SQRT_3)
            };
            cable.connect(
                net,
                (&id, &meter),
                self.upgrades,
                distance(self.plan.vertices[b.vertex], b.position),
                amps,
                data,
            )?;
            customer(net, &meter, i, b, split, demand.factor(b));
        }
        Ok(())
    }
}

fn split_amps(kw: f64) -> f64 {
    // The heavier leg serves 35% at 120 V plus its share of 40% at 240 V.
    calc_line_current(kw * 1000. * (LEG1 + ACROSS / 2.) / PF, 120., 1.)
}

fn transformer(
    g: usize,
    group: &Group,
    line_v: f64,
    vertex: usize,
    secondary: &str,
    upgrades: &Upgrades,
) -> Result<DistTransformer, SynthError> {
    let sizes: &[f64] = if group.phase.is_some() {
        &[10., 15., 25., 37.5, 50.]
    } else {
        &[
            45., 75., 112.5, 150., 225., 300., 500., 750., 1000., 1500., 2000., 2500., 3750.,
            5000., 7500.,
        ]
    };
    // Conditional shipment mix prior: four units at the smallest
    // qualifying size per one at the next. This is a modeling assumption.
    const SMALLEST_SHARE: f64 = 0.8;
    let first = sizes
        .iter()
        .position(|&s| s >= HEADROOM * group.kw / PF)
        .ok_or_else(|| {
            SynthError::Build(format!("service {g} exceeds the transformer catalogue"))
        })?;
    let choice =
        first + usize::from(group.sizing_draw >= SMALLEST_SHARE && first + 1 < sizes.len());
    let steps = upgrades.transformers.get(&g).copied().unwrap_or(0);
    let selected = (choice + steps).min(sizes.len() - 1);
    let kva = sizes[selected];
    let coil = |bus: &str, map: Vec<String>, v: f64, r: f64| {
        let mut w = DistWinding::new(bus, map, DistWindingConn::Wye, v, 1000. * kva);
        w.r_pct = r;
        w
    };
    let primary = format!("p{vertex}");
    let name = format!("xf_{g}");
    let mut t = if let Some(p) = group.phase {
        // Use one electrical base for all three coils. A half-rated leg's
        // 0.6% on its own base is 1.2% on the full unit. Reverse the second
        // coil at the grounded midpoint to obtain 240 V between the legs.
        DistTransformer::new(
            name,
            vec![
                coil(
                    &primary,
                    Cable::Lateral(p).map(),
                    calc_wye_phase_voltage(line_v),
                    0.6,
                ),
                coil(secondary, terminals(&["1", "4"]), 120., 1.2),
                coil(secondary, terminals(&["4", "2"]), 120., 1.2),
            ],
            vec![2.04, 2.04, 1.36],
            1,
        )
    } else {
        // Grounded wye-wye leakage from PowerIO's transformer primitive case.
        DistTransformer::new(
            name,
            vec![
                coil(&primary, terminals(ABCN), line_v, 0.2),
                coil(secondary, terminals(ABCN), SERVICE_V, 0.3),
            ],
            vec![4.],
            3,
        )
    };
    t.extras = extras(json!({
        "rule": if group.phase.is_some() { "center_tap" } else { "three_phase" },
        "vertex":vertex, "buildings":group.members.iter().map(|m| m.1).collect::<Vec<_>>(),
        "peak_kw":group.kw,"unit_kva":kva, "leg_kva":group.phase.map(|_| kva / 2.),
        "primary_phase":group.phase.map(|p| p + 1),
        "balanced_phase":group.balanced.map(|p| p + 1),
        "phase_changed":group.phase != group.balanced,
        "noncoincident_kva": group.kw / PF, "headroom":HEADROOM,
        "smallest_kva":sizes[first], "next_kva":sizes.get(first+1),
        "assumed_smallest_share":SMALLEST_SHARE, "draw":group.sizing_draw,
        "selected_kva":sizes[choice], "upgrades":selected-choice,
        "upgrade_available":selected+1<sizes.len()
    }));
    // PowerIO places current limits on each coil and divides the winding
    // VA limit among the phases. Only the two 120 V legs share a rating.
    let mut limits = json!({});
    for (i, w) in t.windings.iter().enumerate() {
        let va = if group.phase.is_some() && i > 0 {
            w.s_rating / 2.
        } else {
            w.s_rating
        };
        let amps = calc_line_current(va, w.v_ref, if t.phases == 3 { SQRT_3 } else { 1. });
        limits[i.to_string()] = json!({"i_max": amps, "s_max": va});
    }
    t.extras.insert("bmopf_subtype".into(), json!("n_winding"));
    t.extras.insert("bmopf_winding_metadata".into(), limits);
    t.extras.insert("ppm_antifloat".into(), json!(0.));
    Ok(t)
}

fn customer(
    net: &mut MulticonductorNetwork,
    meter: &str,
    i: usize,
    b: &Building,
    split: bool,
    loading: f64,
) {
    let mut add = |rule: &str, map: &[&str], v: f64, fraction: f64| {
        let (n, config) = if split {
            (1, Configuration::SinglePhase)
        } else {
            (3, Configuration::Wye)
        };
        let w = b.peak_kw * 1000. * loading * fraction / n as f64;
        let q = w * calc_reactive_ratio(PF, ReactiveRatioForm::Sine);
        let mut load = DistLoad::new(
            format!("load_{i}_{rule}"),
            meter,
            terminals(map),
            config,
            vec![w; n],
            vec![q; n],
        );
        load.voltage_model = DistLoadVoltageModel::ConstantPower { v_nom: vec![v; n] };
        load.extras = extras(json!({
            "rule":rule,"building":i,"way":b.way,"kind":b.kind,"levels":b.levels,
            "floor_m2":b.floor_m2,"watts_per_m2":b.watts_per_m2,
            "peak_kw":b.peak_kw,"fraction":fraction,"pf":PF,"loading":loading,
            "shape_class":b.load_class()
        }));
        for (key, v) in DSS_BANDS {
            load.extras.insert(key.into(), v.into());
        }
        net.loads_mut().push(load);
    };
    if split {
        add("leg1", &["1", "4"], 120., LEG1);
        add("leg2", &["2", "4"], 120., LEG2);
        add("across", &["1", "2"], 240., ACROSS);
    } else {
        add("wye", ABCN, calc_wye_phase_voltage(SERVICE_V), 1.);
    }
}

#[cfg(test)]
mod tests;
