//! A JSON interface over the crate, for adapters that cross a JSON boundary
//! (the browser's WASI water worker).
//!
//! [`call`] takes an operation name and its arguments as a JSON object and
//! returns the result as JSON:
//!
//! | op               | arguments                                         | result                 |
//! |------------------|---------------------------------------------------|------------------------|
//! | `parse`          | `text`                                            | [`WaterCase`]          |
//! | `simulate`       | `text`, `options?` (`SimulationOptions`)          | `Simulation`           |
//! | `energy`         | `text`, `time`, `formulation?`, `problem?`, `options?` | `PumpEnergySolution` |
//! | `schedule`       | `text`, `formulation?`, `problem?`, `options?`    | `PumpScheduleSolution` |
//! | `energy_bound`   | `text`, `time`, `problem?`                        | `EnergyBound`          |
//! | `schedule_bound` | `text`, `problem?`                                | `EnergyBound`          |
//!
//! `text` is an EPANET `.inp` file, `formulation` is `"nc"` (the default) or
//! `"ncd"`, and absent options and problems take their defaults.
//! Supplying `control` ([`WaterSolveControl`]) to `simulate`, `energy` or
//! `schedule` selects a [`crate::WaterOutcome`] and run-wide limits.

mod control;
use crate::control::{controlled, Observer};
pub use control::WaterSolveControl;

use crate::geo::{self, GeoReport, Ids, Space};
use powerio_core::crs::Crs;
use powerio_water::hydraulics::{HydraulicSnapshot, NodeKind, OperatingState, ResistanceOptions};
use powerio_water::inp::read_inp;
use powerio_water::map::{Backdrop, MapUnits};
use powerio_water::model::{LinkStatus, PumpCharacteristic, ValveSetting};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

use crate::{
    NlpFormulation, ProgressSink, PumpEnergyProblem, PumpScheduleProblem, SimulationOptions,
    WaterFlowOptions, WaterNlpOptions,
};

#[allow(clippy::needless_pass_by_value)] // used as a `map_err` argument
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn to_json<T: Serialize>(value: &T) -> Result<String, String> {
    serde_json::to_string(value).map_err(err)
}

#[derive(Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct WaterNode {
    pub id: String,
    #[cfg_attr(feature = "schema", schemars(extend("enum" = ["junction", "reservoir", "tank"])))]
    pub kind: &'static str,
    /// Map coordinates in the source's own units (EPANET's are planar and
    /// arbitrary, not longitude and latitude).
    pub x: Option<f64>,
    pub y: Option<f64>,
    /// Elevation, m.
    pub elevation: f64,
    /// Demand at the start, m³/s (patterns applied at t = 0).
    pub demand: f64,
    /// The head a reservoir or tank fixes at the start, m.
    pub fixed_head: Option<f64>,
}

#[derive(Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct WaterLink {
    pub id: String,
    #[cfg_attr(feature = "schema", schemars(extend("enum" = ["pipe", "pump", "valve"])))]
    pub kind: &'static str,
    pub from: String,
    pub to: String,
    /// Interior vertices, source units.
    pub vertices: Vec<[f64; 2]>,
    /// Closed at the start (`[PIPES]` or `[STATUS]`).
    pub closed: bool,
    pub check_valve: bool,
    /// Pipe length, m.
    pub length: Option<f64>,
    /// Pipe or valve diameter, m.
    pub diameter: Option<f64>,
    /// Pipe roughness in the headloss formula's own terms (Hazen-Williams C,
    /// Darcy-Weisbach ε in the source's units, or Manning n).
    pub roughness: Option<f64>,
    /// Minor loss coefficient.
    pub minor_loss: Option<f64>,
    /// A pump's head curve ID.
    pub curve: Option<String>,
    /// A constant-power pump's power, in the source's units (hp or kW).
    pub power: Option<f64>,
    /// A pump's stated relative speed.
    pub speed: Option<f64>,
    /// A valve's type keyword (`PRV`, `PSV`, `FCV`, `TCV`, `PBV`, `GPV`).
    #[cfg_attr(feature = "schema", schemars(extend("enum" = ["PRV", "PSV", "FCV", "TCV", "PBV", "GPV", null])))]
    pub valve: Option<&'static str>,
    /// A valve's stated setting: a number in the source's units, or a curve ID.
    pub setting: Option<String>,
}

#[derive(Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct WaterTank {
    pub id: String,
    /// Heads, m.
    pub initial_head: f64,
    pub min_head: f64,
    pub max_head: f64,
    /// Cross-section, m² (`None` with a volume curve).
    pub area: Option<f64>,
}

#[derive(Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct WaterDiagnostic {
    pub code: String,
    pub message: String,
}

/// What the browser shows of a network before any solve.
#[derive(Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct WaterCase {
    pub title: Vec<String>,
    #[cfg_attr(feature = "schema", schemars(extend("enum" = ["CFS", "GPM", "MGD", "IMGD", "AFD", "LPS", "LPM", "MLD", "CMH", "CMD", "CMS"])))]
    pub flow_units: &'static str,
    #[cfg_attr(feature = "schema", schemars(extend("enum" = ["H-W", "D-W", "C-M"])))]
    pub headloss: &'static str,
    /// Seconds.
    pub duration: u64,
    pub hydraulic_step: u64,
    pub pattern_step: u64,
    pub nodes: Vec<WaterNode>,
    pub links: Vec<WaterLink>,
    pub tanks: Vec<WaterTank>,
    pub pumps: Vec<String>,
    pub controls: usize,
    /// `[RULES]` are present (and not applied).
    pub rules: bool,
    pub diagnostics: Vec<WaterDiagnostic>,
    /// Why the network cannot be simulated, when it cannot.
    pub unsupported: Option<String>,
    /// `[BACKDROP]` units of the file's coordinates: `none`, `feet`,
    /// `meters`, or `degrees` (longitude and latitude).
    #[cfg_attr(feature = "schema", schemars(extend("enum" = ["none", "feet", "meters", "degrees"])))]
    pub map_units: &'static str,
    /// The coordinate system the coordinates were converted from (named by
    /// the caller, by the file, or a geographic layer's): node and vertex
    /// coordinates are then longitude and latitude.
    pub crs: Option<WaterCrs>,
    /// What the geographic layers matched, when any were given.
    pub geo: Option<GeoReport>,
}

/// A coordinate system by EPSG code and name.
#[derive(Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct WaterCrs {
    pub code: String,
    pub name: String,
    /// Who named it: the caller, a `[COORDINATES]` comment in the file, or
    /// a geographic layer.
    #[cfg_attr(feature = "schema", schemars(extend("enum" = ["caller", "file", "layer"])))]
    pub source: &'static str,
}

fn read_network(text: &str) -> Result<powerio_water::inp::InpRead, String> {
    let read = read_inp(text).map_err(err)?;
    let n = &read.network;
    if n.junctions.is_empty() && n.tanks.is_empty() && n.reservoirs.is_empty() {
        return Err("the water network has no nodes".into());
    }
    Ok(read)
}

/// Read an EPANET `.inp` file: elements, layout, tanks, controls, and the
/// reader's diagnostics.
#[allow(clippy::too_many_lines)] // elements, coordinates, and the layer join
fn parse(text: &str, crs: Option<&str>, layers: &[String]) -> Result<WaterCase, String> {
    let read = read_network(text)?;
    let net = &read.network;
    let mut diagnostics: Vec<WaterDiagnostic> = Vec::new();
    let backdrop = net.backdrop().unwrap_or_else(|e| {
        diagnostics.push(WaterDiagnostic {
            code: e.info().map_or("PIO-WATER", |i| i.code).to_owned(),
            message: e.to_string(),
        });
        Backdrop::default()
    });
    let lookup = |code: &str| {
        Crs::from_code(code).ok_or_else(|| {
            format!(
                "`{code}` is not a coordinate system this reader converts \
                 (UTM, MGA, NZTM2000, SWEREF99 TM, Web Mercator, or longitude and latitude, by EPSG code)"
            )
        })
    };
    let named = crs.map(lookup).transpose()?;
    // The system a `[COORDINATES]` comment names; one this reader cannot
    // convert is reported and the coordinates stay as they are.
    let declared = net.coordinate_system.as_deref().and_then(|code| {
        let c = Crs::from_code(code);
        if c.is_none() {
            diagnostics.push(WaterDiagnostic {
                code: "TELLEGEN-WATER-CRS".to_owned(),
                message: format!(
                    "the file names its coordinate system `{code}`, which this reader does not convert"
                ),
            });
        }
        c
    });
    let layer = if layers.is_empty() {
        None
    } else {
        Some(geo::read_layers(layers)?)
    };
    let mut report = layer.as_ref().map(|_| GeoReport::default());
    // The layer's own system, when it names one this reader converts.
    let layer_crs = layer.as_ref().and_then(|l| match &l.space {
        Space::Projected(Some(code)) | Space::Geographic(Some(code)) => {
            let c = Crs::from_code(code);
            if c.is_none() {
                if let Some(r) = report.as_mut() {
                    r.notes.push(format!(
                        "the geographic file's coordinate system `{code}` is not one this reader converts"
                    ));
                }
            }
            c
        }
        _ => None,
    });
    // The file's own coordinates: in the caller's system, else in the one
    // the file names, else in a projected layer's (files from one source
    // share their system).
    let source = if named.is_some() {
        "caller"
    } else if declared.is_some() {
        "file"
    } else {
        "layer"
    };
    let file_crs = named.clone().or_else(|| declared.clone()).or_else(|| {
        match layer.as_ref().map(|l| &l.space) {
            Some(Space::Projected(Some(_)))
                if net.coordinate_system.is_none() && backdrop.units != MapUnits::Degrees =>
            {
                layer_crs.clone().inspect(|c| {
                    if let Some(r) = report.as_mut() {
                        r.crs_adopted = Some(c.code.clone());
                    }
                })
            }
            _ => None,
        }
    });
    // A layer converts by its own system; an unnamed projected one by the
    // file's, when known; longitude and latitude stay as they are.
    let layer_conv: Option<Option<Crs>> = layer.as_ref().map(|l| match &l.space {
        Space::Geographic(None) => Some(wgs84()),
        Space::Projected(None) => file_crs.clone(),
        Space::Geographic(Some(_)) | Space::Projected(Some(_)) => layer_crs.clone(),
        Space::Diagram => None,
    });
    // Coordinates come out as longitude and latitude when either side
    // converts.
    let out_crs: Option<Crs> = file_crs.clone().or_else(|| layer_conv.clone().flatten());
    let geographic = out_crs.is_some();
    let degrees = backdrop.units == MapUnits::Degrees;
    // The file's coordinates: converted, kept, or (when the output is
    // longitude and latitude but their system is unknown) dropped.
    let place = |x: f64, y: f64| -> Option<(f64, f64)> {
        match (&file_crs, geographic) {
            (Some(c), _) => Some(c.to_lon_lat(x, y)),
            (None, false) => Some((x, y)),
            (None, true) => (degrees && net.coordinate_system.is_none()).then_some((x, y)),
        }
    };
    // By ID, last stated wins, as EPANET reads them.
    let mut coordinates: HashMap<String, (f64, f64)> = HashMap::new();
    for (n, x, y) in &net.coordinates {
        if let Some(p) = place(*x, *y) {
            coordinates.insert(n.clone(), p);
        }
    }
    let mut vertex_map: HashMap<String, Vec<[f64; 2]>> = HashMap::new();
    for (l, x, y) in &net.vertices {
        if let Some((px, py)) = place(*x, *y) {
            vertex_map.entry(l.clone()).or_default().push([px, py]);
        }
    }
    if let (Some(layer), Some(report)) = (&layer, report.as_mut()) {
        let conv = layer_conv.clone().flatten();
        let usable = conv.is_some()
            || !geographic
                && !matches!(
                    layer.space,
                    Space::Projected(Some(_)) | Space::Geographic(Some(_))
                );
        if !usable {
            report.notes.push(format!(
                "the geographic file is {} and its positions cannot be aligned with this network",
                geo::describe(&layer.space)
            ));
        }
        let to_out = |p: [f64; 2]| -> (f64, f64) {
            conv.as_ref()
                .map_or((p[0], p[1]), |c| c.to_lon_lat(p[0], p[1]))
        };
        join(
            net,
            layer,
            usable,
            &to_out,
            &mut coordinates,
            &mut vertex_map,
            report,
        );
    }
    let coord = |id: &str| coordinates.get(id).copied();
    let mut unsupported = None;
    let controls = match net.controls() {
        Ok(c) => c,
        Err(e) => {
            unsupported = Some(e.to_string());
            Vec::new()
        }
    };
    let snap = HydraulicSnapshot::build_with(
        net,
        0,
        powerio_water::hydraulics::ResistanceOptions::default(),
        &OperatingState::default(),
    )
    .map_err(err)?;
    let snapshot = &snap;
    diagnostics.extend(snapshot.diagnostics.iter().map(|d| WaterDiagnostic {
        code: d.code().to_owned(),
        message: d.message().to_owned(),
    }));
    if let Err(reason) = crate::simulation::validate_controls(snapshot, &controls)
        .and_then(|_| crate::simulation::validate_tank_areas(snapshot))
    {
        unsupported = Some(reason.to_string());
    }
    if let Err(reason) = crate::content::check_controls(snapshot, true) {
        unsupported = Some(reason.to_string());
    }
    let nodes = snapshot
        .nodes
        .iter()
        .map(|n| {
            let (x, y) = coord(&n.id).unzip();
            WaterNode {
                id: n.id.clone(),
                kind: match n.kind {
                    NodeKind::Junction => "junction",
                    NodeKind::Reservoir => "reservoir",
                    NodeKind::Tank => "tank",
                    // A kind a later PowerIO adds draws as a junction.
                    _ => "junction",
                },
                x,
                y,
                elevation: n.elevation,
                demand: n.demand,
                fixed_head: n.fixed_head,
            }
        })
        .collect();
    let vertices = |id: &str| vertex_map.get(id).cloned().unwrap_or_default();
    // The last `[STATUS]` entry of each link, as EPANET applies them.
    let mut status_of: HashMap<&str, &powerio_water::model::StatusOverride> = HashMap::new();
    for (l, st) in &net.status {
        status_of.insert(l.as_str(), st);
    }
    let initially_closed = |id: &str, own: bool| {
        status_of.get(id).map_or(own, |s| {
            matches!(
                s,
                powerio_water::model::StatusOverride::Status(LinkStatus::Closed)
            )
        })
    };
    let units = net.options.flow_units;
    let (lf, df) = (units.length_to_m(), units.diameter_to_m());
    let link = |id: &str, kind: &'static str, from: &str, to: &str, closed: bool| WaterLink {
        id: id.to_owned(),
        kind,
        from: from.to_owned(),
        to: to.to_owned(),
        vertices: vertices(id),
        closed,
        check_valve: false,
        length: None,
        diameter: None,
        roughness: None,
        minor_loss: None,
        curve: None,
        power: None,
        speed: None,
        valve: None,
        setting: None,
    };
    let mut links = Vec::new();
    for p in &net.pipes {
        links.push(WaterLink {
            check_valve: p.status == LinkStatus::CheckValve,
            length: Some(p.length * lf),
            diameter: Some(p.diameter * df),
            roughness: Some(p.roughness),
            minor_loss: Some(p.minor_loss),
            ..link(
                &p.id,
                "pipe",
                &p.node1,
                &p.node2,
                initially_closed(&p.id, p.status == LinkStatus::Closed),
            )
        });
    }
    for p in &net.pumps {
        let (curve, power) = match &p.characteristic {
            PumpCharacteristic::HeadCurve(c) => (Some(c.clone()), None),
            PumpCharacteristic::Power(w) => (None, Some(*w)),
            _ => (None, None),
        };
        links.push(WaterLink {
            curve,
            power,
            speed: p.speed,
            ..link(
                &p.id,
                "pump",
                &p.node1,
                &p.node2,
                initially_closed(&p.id, false),
            )
        });
    }
    for v in &net.valves {
        links.push(WaterLink {
            diameter: Some(v.diameter * df),
            minor_loss: Some(v.minor_loss),
            valve: Some(v.kind.keyword()),
            setting: Some(match &v.setting {
                ValveSetting::Value(x) => x.to_string(),
                ValveSetting::Curve(c) => c.clone(),
                _ => String::new(),
            }),
            ..link(
                &v.id,
                "valve",
                &v.node1,
                &v.node2,
                initially_closed(&v.id, false),
            )
        });
    }
    let tanks = snapshot
        .tanks
        .iter()
        .map(|t| WaterTank {
            id: snapshot.nodes[t.node].id.clone(),
            initial_head: t.initial_head,
            min_head: t.min_head,
            max_head: t.max_head,
            area: t.area,
        })
        .collect();
    let mut case = WaterCase {
        title: net.title.clone(),
        flow_units: net.options.flow_units.keyword(),
        headloss: net.options.headloss.keyword(),
        duration: net.times.duration,
        hydraulic_step: net.times.effective_hydraulic_timestep(),
        pattern_step: net.times.effective_pattern_timestep(),
        nodes,
        links,
        tanks,
        pumps: net.pumps.iter().map(|p| p.id.clone()).collect(),
        controls: controls.len(),
        rules: net
            .retained
            .iter()
            .any(|s| s.name == "RULES" && !s.lines.is_empty()),
        diagnostics: read
            .diagnostics
            .iter()
            .map(|d| WaterDiagnostic {
                code: d.code().to_owned(),
                message: d.message().to_owned(),
            })
            .chain(diagnostics)
            .collect(),
        unsupported,
        map_units: match backdrop.units {
            MapUnits::Feet => "feet",
            MapUnits::Meters => "meters",
            MapUnits::Degrees => "degrees",
            _ => "none",
        },
        crs: out_crs.map(|c| WaterCrs {
            code: c.code,
            name: c.name,
            source,
        }),
        geo: None,
    };
    if let Some(mut r) = report {
        if r.matched_nodes == 0 && r.matched_links == 0 {
            return Err(format!(
                "no water network elements matched the geographic file ({} feature(s) unmatched){}",
                r.unmatched_features,
                r.notes
                    .first()
                    .map(|n| format!("; {n}"))
                    .unwrap_or_default()
            ));
        }
        r.unlocated_nodes = case.nodes.iter().filter(|n| n.x.is_none()).count();
        case.geo = Some(r);
    }
    Ok(case)
}

fn wgs84() -> Crs {
    Crs::from_code("EPSG:4326").expect("WGS 84 is known")
}

/// Join `layer` onto the coordinate maps (see [`geo`]): matched points
/// replace node positions; matched routes give links their vertices and
/// locate end nodes that have none. `to_out` converts layer coordinates;
/// with `usable` false only the counts are kept.
#[allow(clippy::too_many_arguments)]
fn join(
    net: &powerio_water::WaterNetwork,
    layer: &geo::Layer,
    usable: bool,
    to_out: &dyn Fn([f64; 2]) -> (f64, f64),
    coordinates: &mut HashMap<String, (f64, f64)>,
    vertex_map: &mut HashMap<String, Vec<[f64; 2]>>,
    report: &mut GeoReport,
) {
    let node_ids: Vec<&str> = net
        .junctions
        .iter()
        .map(|n| n.id.as_str())
        .chain(net.reservoirs.iter().map(|n| n.id.as_str()))
        .chain(net.tanks.iter().map(|n| n.id.as_str()))
        .collect();
    // Links as (id, from, to).
    let links: Vec<(&str, &str, &str)> = net
        .pipes
        .iter()
        .map(|l| (l.id.as_str(), l.node1.as_str(), l.node2.as_str()))
        .chain(
            net.pumps
                .iter()
                .map(|l| (l.id.as_str(), l.node1.as_str(), l.node2.as_str())),
        )
        .chain(
            net.valves
                .iter()
                .map(|l| (l.id.as_str(), l.node1.as_str(), l.node2.as_str())),
        )
        .collect();
    let nodes = Ids::new(node_ids.iter().copied());
    let link_ids = Ids::new(links.iter().map(|l| l.0));
    // The links joining each unordered pair of nodes.
    let mut by_pair: HashMap<(usize, usize), Vec<usize>> = HashMap::new();
    for (k, (_, a, b)) in links.iter().enumerate() {
        if let (Some(i), Some(j)) = (nodes.find(a), nodes.find(b)) {
            by_pair.entry((i.min(j), i.max(j))).or_default().push(k);
        }
    }
    for (key, p) in &layer.points {
        match nodes.key(key) {
            Some(i) => {
                report.matched_nodes += 1;
                if usable {
                    coordinates.insert(node_ids[i].to_owned(), to_out(*p));
                }
            }
            None => report.unmatched_features += 1,
        }
    }
    for route in &layer.routes {
        let ends = (
            route.from.as_deref().and_then(|f| nodes.find(f)),
            route.to.as_deref().and_then(|t| nodes.find(t)),
        );
        let found = link_ids.key(&route.key).or_else(|| match ends {
            (Some(i), Some(j)) => match by_pair.get(&(i.min(j), i.max(j))).map(Vec::as_slice) {
                Some([only]) => Some(*only),
                _ => None,
            },
            _ => None,
        });
        let Some(k) = found else {
            report.unmatched_features += 1;
            continue;
        };
        report.matched_links += 1;
        if !usable {
            continue;
        }
        let (id, from, to) = links[k];
        let mut path: Vec<(f64, f64)> = route.path.iter().map(|p| to_out(*p)).collect();
        // Orient the route from → to: by its stated ends, else by which end
        // lies nearer the link's from node.
        let reversed = match ends {
            (Some(i), Some(j)) => nodes.find(from) == Some(j) && nodes.find(to) == Some(i),
            _ => coordinates.get(from).is_some_and(|&(x, y)| {
                let d = |p: (f64, f64)| (p.0 - x).hypot(p.1 - y);
                d(path[path.len() - 1]) < d(path[0])
            }),
        };
        if reversed {
            path.reverse();
        }
        for (node, end) in [(from, path[0]), (to, path[path.len() - 1])] {
            coordinates.entry(node.to_owned()).or_insert(end);
        }
        vertex_map.insert(
            id.to_owned(),
            path[1..path.len() - 1]
                .iter()
                .map(|&(x, y)| [x, y])
                .collect(),
        );
    }
}

/// The arguments every operation draws from.
#[derive(Deserialize)]
struct Args {
    text: String,
    #[serde(default, deserialize_with = "control::supplied")]
    control: Option<WaterSolveControl>,
    #[serde(default)]
    time: u64,
    #[serde(default)]
    formulation: Option<String>,
    #[serde(default)]
    options: Option<serde_json::Value>,
    #[serde(default)]
    problem: Option<serde_json::Value>,
    /// `parse`: the EPSG code of the file's projected coordinates, to
    /// return them as longitude and latitude.
    #[serde(default)]
    crs: Option<String>,
    /// `parse`: geographic layers (PowerIO's canonical `.geo.json`) to join
    /// onto the network.
    #[serde(default)]
    layers: Vec<String>,
    /// `simulate` with progress: the caller keeps the steps the `Instant`
    /// reports carry, so the result leaves them out (`steps` empty,
    /// `steps_streamed` their number) rather than sending each twice.
    #[serde(default)]
    omit_steps: bool,
}

fn take<T: DeserializeOwned + Default>(value: Option<serde_json::Value>) -> Result<T, String> {
    match value {
        None | Some(serde_json::Value::Null) => Ok(T::default()),
        Some(v) => serde_json::from_value(v).map_err(err),
    }
}

fn formulation(name: Option<&str>) -> Result<NlpFormulation, String> {
    match name.map(str::to_ascii_lowercase).as_deref() {
        None | Some("nc") => Ok(NlpFormulation::Nc),
        Some("ncd") => Ok(NlpFormulation::Ncd),
        Some(other) => Err(format!(
            "unknown water formulation {other:?} (expected \"nc\" or \"ncd\")"
        )),
    }
}

/// Run operation `op` on `args_json`; the result, or an error message.
///
/// # Errors
/// An unknown operation, arguments that do not parse, or the operation's own
/// error (including `stopped on request` when `progress` stops it).
pub fn call(op: &str, args_json: &str, progress: Option<&ProgressSink>) -> Result<String, String> {
    call_with_observer(op, args_json, progress, None)
}

/// [`call`] with a solve observer for controlled operations. The progress
/// sink continues to receive simulation states and refits alongside it.
///
/// # Errors
/// As [`call`]. Rejects controls on operations without stop support.
pub fn call_with_observer(
    op: &str,
    args_json: &str,
    progress: Option<&ProgressSink>,
    observer: Option<Observer>,
) -> Result<String, String> {
    let args: Args = serde_json::from_str(args_json).map_err(err)?;
    if args.control.is_some() && !matches!(op, "simulate" | "energy" | "schedule") {
        return Err(format!("water operation {op:?} does not accept control"));
    }
    let states = if args.control.is_some() && observer.is_some() {
        progress.map(|sink| {
            let sink = sink.clone();
            let filter: ProgressSink = std::rc::Rc::new(std::cell::RefCell::new(
                move |p: &crate::Progress| match p {
                    crate::Progress::Phase(_) | crate::Progress::Iteration { .. } => {
                        crate::Flow::Continue
                    }
                    _ => (sink.borrow_mut())(p),
                },
            ));
            filter
        })
    } else {
        None
    };
    let progress = states.as_ref().or(progress);
    let control = args
        .control
        .map(|control| control.build(observer))
        .transpose()?;
    let net = || read_network(&args.text).map(|r| r.network);
    let snapshot = |net: &powerio_water::WaterNetwork| {
        if net.options.specific_gravity != 1.0 {
            return Err("pump power requires water with specific gravity 1".to_string());
        }
        let controls = net.controls().map_err(err)?;
        let state = crate::simulation::timed_state(net, &controls, args.time);
        let snap =
            HydraulicSnapshot::build_with(net, args.time, ResistanceOptions::default(), &state)
                .map_err(err)?;
        crate::simulation::validate_controls(&snap, &controls).map_err(err)?;
        Ok::<_, String>(snap)
    };
    match op {
        "parse" => to_json(&parse(&args.text, args.crs.as_deref(), &args.layers)?),
        "simulate" => {
            let options: SimulationOptions = take(args.options)?;
            let net = net()?;
            if let Some(control) = control {
                #[derive(Serialize)]
                struct Report {
                    #[serde(flatten)]
                    simulation: crate::Simulation,
                    #[serde(skip_serializing_if = "Option::is_none")]
                    steps_streamed: Option<usize>,
                }
                let stream = args.omit_steps && progress.is_some();
                let outcome = crate::simulation::controlled_simulation(
                    &net, options, control, progress, !stream,
                )
                .map_err(err)?;
                return to_json(&outcome.map(|(simulation, count)| Report {
                    simulation,
                    steps_streamed: stream.then_some(count),
                }));
            }
            // With `omit_steps` the watcher keeps the steps it was sent, so
            // the run holds none of them.
            if let (true, Some(p)) = (args.omit_steps, progress) {
                let (sim, streamed) = crate::simulate_streamed(&net, options, p).map_err(err)?;
                let mut value = serde_json::to_value(&sim).map_err(err)?;
                value["steps_streamed"] = serde_json::json!(streamed);
                return to_json(&value);
            }
            let sim = match progress {
                Some(p) => crate::simulate_with(&net, options, p),
                None => crate::simulate(&net, options),
            }
            .map_err(err)?;
            to_json(&sim)
        }
        "energy" => {
            let problem: PumpEnergyProblem = take(args.problem)?;
            let options: WaterNlpOptions = take(args.options)?;
            let f = formulation(args.formulation.as_deref())?;
            let net = net()?;
            let snap = snapshot(&net)?;
            if let Some(control) = control {
                let outcome = controlled(control, progress, "Pump energy", false, |monitor| {
                    crate::nonconvex::pump_energy(&snap, f, &problem, options, Some(monitor))
                })
                .map_err(err)?;
                return to_json(&outcome);
            }
            let sol = match progress {
                Some(p) => crate::optimize_pump_energy_with(&snap, f, &problem, options, p),
                None => crate::optimize_pump_energy(&snap, f, &problem, options),
            }
            .map_err(err)?;
            to_json(&sol)
        }
        "schedule" => {
            let problem: PumpScheduleProblem = take(args.problem)?;
            let options: WaterNlpOptions = take(args.options)?;
            let f = formulation(args.formulation.as_deref())?;
            let net = net()?;
            if let Some(control) = control {
                let outcome = controlled(control, progress, "Pump schedule", false, |monitor| {
                    crate::nonconvex::pump_schedule(&net, f, &problem, options, Some(monitor))
                })
                .map_err(err)?;
                return to_json(&outcome);
            }
            let sol = match progress {
                Some(p) => crate::optimize_pump_schedule_with(&net, f, &problem, options, p),
                None => crate::optimize_pump_schedule(&net, f, &problem, options),
            }
            .map_err(err)?;
            to_json(&sol)
        }
        "energy_bound" => {
            let problem: PumpEnergyProblem = take(args.problem)?;
            let net = net()?;
            let snap = snapshot(&net)?;
            to_json(
                &crate::pump_energy_lower_bound(&snap, &problem, WaterFlowOptions::default())
                    .map_err(err)?,
            )
        }
        "schedule_bound" => {
            let problem: PumpScheduleProblem = take(args.problem)?;
            let net = net()?;
            to_json(
                &crate::pump_schedule_lower_bound(&net, &problem, WaterFlowOptions::default())
                    .map_err(err)?,
            )
        }
        other => Err(format!("unknown water operation {other:?}")),
    }
}
