//! Read only the Overpass fields this planner needs. Work in a continuous
//! longitude frame through projection, including across the antimeridian.
use std::collections::{btree_map::Entry, BTreeMap, BTreeSet};

use powerio::{geo::CoordinateSpace, BusType};
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::roads::{Graph, Streets};
use super::*;
use crate::geom::{region::RegionShape, ring_area_km2, wrap_lon};
use crate::osm::parse::{parse_voltages, read_elements, Element};
use crate::SynthError::{InvalidRequest, Osm};

const MAX_BYTES: usize = 8 * 1024 * 1024;
const MAX_ELEMENTS: usize = 50_000;

pub(super) fn validate(
    request: &Request,
    text: &str,
    upstream: Option<&BalancedNetwork>,
) -> Result<(), SynthError> {
    let settings = &request.settings;
    if !PRIMARY_KV.contains(&settings.primary_kv)
        || [settings.station_kw, settings.feeder_kw]
            .iter()
            .any(|&kw| !kw.is_finite() || kw <= 0.0)
    {
        return Err(InvalidRequest(
            "use a supported primary_kv and positive finite capacity limits".into(),
        ));
    }
    if text.len() > MAX_BYTES {
        return Err(Osm("distribution extract exceeds 8 MiB".into()));
    }
    // Bound the number of positions and empty rings before building latitude bands.
    fn check(value: &Value, depth: usize, remaining: &mut usize) -> bool {
        let Some(items) = value.as_array() else {
            return true;
        };
        if depth == 0 || items.len() > *remaining {
            return false;
        }
        *remaining -= items.len();
        items.iter().all(|item| check(item, depth - 1, remaining))
    }
    if !check(&request.region.geometry["coordinates"], 4, &mut 12_288) {
        return Err(InvalidRequest(
            "region exceeds the distribution geometry budget".into(),
        ));
    }
    if let Some(net) = upstream {
        if net.buses().len() > MAX_ELEMENTS {
            return Err(InvalidRequest("too many upstream buses".into()));
        }
        let space = net.geo().as_ref().map(|g| &g.space);
        if !matches!(space, Some(CoordinateSpace::Geographic { crs })
            if crs.as_ref().is_none_or(|s| s.eq_ignore_ascii_case("EPSG:4326")))
        {
            return Err(InvalidRequest(
                "upstream network needs WGS84 geographic coordinates".into(),
            ));
        }
    }
    Ok(())
}

pub(super) fn read(
    plan: &mut Plan,
    text: &str,
    upstream: Option<&BalancedNetwork>,
) -> Result<Graph, SynthError> {
    let shape =
        RegionShape::from_geometry(&plan.request.region.geometry).map_err(SynthError::Region)?;
    let middle = (shape.frame.west + shape.frame.east) * 0.5;
    let point = |(x, y): Point| {
        if !(-180.0..=180.0).contains(&x) || !(-90.0..=90.0).contains(&y) {
            return Err(InvalidRequest("invalid WGS84 coordinates".into()));
        }
        // A buffered way can start just west of a seam-crossing frame.
        let lon = x + ((middle - x) / 360.0).round() * 360.0;
        Ok((lon, y))
    };
    let primary_kv = plan.request.settings.primary_kv;
    if let Some(net) = upstream {
        let mut hash = Sha256::new();
        let mut buses = BTreeSet::new();
        for bus in net.buses() {
            if bus.kind == BusType::Isolated
                || !(30.0..crate::hierarchy::SUBTRANSMISSION_KV).contains(&bus.base_kv)
            {
                continue;
            }
            let Some(p) = bus.location.as_ref() else {
                continue;
            };
            let position = point((p.x, p.y))?;
            if shape.contains(position.0, position.1) {
                let id = bus.id.0;
                if !buses.insert(id) {
                    return Err(InvalidRequest(format!("duplicate upstream bus {id}")));
                }
                hash.update((id as u64).to_le_bytes());
                for value in [p.x, p.y, bus.base_kv] {
                    hash.update(value.to_le_bytes());
                }
                plan.stations.push(Station {
                    source: StationSource::Bus(id),
                    position,
                    vertex: 0,
                    high_kv: Some(bus.base_kv),
                    primary_kv,
                    primary_tagged: false,
                    peak_kw: 0.0,
                });
            }
        }
        plan.upstream_sites_sha256 =
            Some(hash.finalize().iter().map(|b| format!("{b:02x}")).collect());
    }
    let (provenance, elements) = read_elements::<Vec<i64>>(text, MAX_BYTES, MAX_ELEMENTS)?;
    plan.osm = provenance;
    let mut streets = Streets::default();
    let mut seen = BTreeMap::new();
    for el in elements {
        let id = el.id;
        let el = match seen.entry((el.kind.clone(), id)) {
            Entry::Vacant(slot) => slot.insert(el),
            Entry::Occupied(slot) if slot.get() == &el => continue,
            _ => return Err(Osm(format!("conflicting records for {} {id}", el.kind))),
        };
        plan.osm.elements += 1;
        let road = el.kind == "way"
            && !matches!(
                el.tag("highway"),
                "" | "proposed" | "construction" | "steps" | "path" | "footway" | "cycleway"
            );
        let building = el.tag("power") != "substation"
            && !matches!(el.tag("building"), "" | "no" | "substation");
        let station = el.tag("power") == "substation" && !el.tag("voltage").is_empty();
        if !(road || building || station) {
            continue;
        }
        if el.geometry.len() > MAX_ELEMENTS {
            return Err(Osm(format!("geometry on {} exceeds 50,000 points", el.id)));
        }
        let geometry = el
            .geometry
            .iter()
            .map(|p| {
                let p = p.ok_or_else(|| Osm(format!("incomplete geometry on {}", el.id)))?;
                point((p.lon, p.lat))
            })
            .collect::<Result<Vec<_>, _>>()?;
        if geometry.windows(2).any(|w| (w[1].0 - w[0].0).abs() > 180.0) {
            return Err(Osm(format!("longitude jump on {} {}", el.kind, el.id)));
        }
        if road {
            streets.add(el.id, el.tag("highway"), el.nodes.as_deref(), &geometry)?;
        }
        let center = || {
            if let Some(p) = el.point() {
                return point(p);
            }
            if geometry.is_empty() {
                return Err(Osm(format!("missing position on {}", el.id)));
            }
            let count = geometry.len()
                - usize::from(geometry.len() > 1 && geometry.first() == geometry.last());
            let mean =
                |f: fn(&Point) -> f64| geometry[..count].iter().map(f).sum::<f64>() / count as f64;
            Ok((mean(|p| p.0), mean(|p| p.1)))
        };
        if station {
            let kvs = parse_voltages(el.tag("voltage"));
            let low = kvs.iter().copied().find(|kv| PRIMARY_KV.contains(kv));
            let high_kv = kvs.iter().copied().find(|kv| (30.0..=765.0).contains(kv));
            if low.is_some() || high_kv.is_some() {
                let position = center()?;
                if shape.contains(position.0, position.1) {
                    plan.stations.push(Station {
                        source: StationSource::Osm {
                            kind: el.kind.clone(),
                            id: el.id,
                        },
                        position,
                        vertex: 0,
                        high_kv,
                        primary_kv: low.unwrap_or(primary_kv),
                        primary_tagged: low.is_some(),
                        peak_kw: 0.0,
                    });
                }
            }
        }
        if building {
            let position = center()?;
            if shape.contains(position.0, position.1) {
                plan.buildings.push(demand(el, position, &geometry)?);
            }
        }
    }
    if plan.buildings.is_empty() {
        return Err(SynthError::Region(
            "no building footprints in region".into(),
        ));
    }
    plan.buildings.sort_by_key(|b| b.way);
    let graph = streets.attach(plan)?;
    for point in plan
        .vertices
        .iter_mut()
        .chain(plan.buildings.iter_mut().map(|b| &mut b.position))
        .chain(plan.stations.iter_mut().map(|s| &mut s.position))
    {
        point.0 = wrap_lon(point.0);
    }
    Ok(graph)
}

fn demand(
    el: &Element<Vec<i64>>,
    position: Point,
    geometry: &[Point],
) -> Result<Building, SynthError> {
    if el.kind != "way"
        || geometry.len() < 4
        || geometry.first() != geometry.last()
        || el
            .nodes
            .as_ref()
            .is_some_and(|ids| ids.len() != geometry.len() || ids.first() != ids.last())
    {
        return Err(Osm(format!(
            "building {} requires a closed way with out geom",
            el.id
        )));
    }
    let levels = el
        .tag("building:levels")
        .parse::<f64>()
        .ok()
        .filter(|n| (1.0..=200.0).contains(n));
    let floor_m2 = ring_area_km2(geometry) * 1e6 * levels.unwrap_or(1.0);
    // A line in the local map can enclose spurious spherical area. Compare
    // translated shoelace area with coordinate roundoff times the perimeter.
    let (x, y) = geometry[0];
    let (mut twice_area, mut perimeter) = (0.0, 0.0);
    for w in geometry.windows(2) {
        let (dx, dy) = (w[1].0 - w[0].0, w[1].1 - w[0].1);
        twice_area += (w[0].0 - x) * dy - (w[0].1 - y) * dx;
        perimeter += dx.abs() + dy.abs();
    }
    let roundoff = 360.0 * f64::EPSILON * perimeter;
    if !(floor_m2.is_finite() && floor_m2 > 0.0 && twice_area.abs() > roundoff) {
        return Err(Osm(format!("building {} has zero or invalid area", el.id)));
    }
    // Explicit planning assumptions, in coincident W per square metre.
    let kind = el.tag("building");
    let intensity = match kind {
        "commercial" | "office" | "retail" => 50.0,
        "industrial" => 75.0,
        "garage" | "garages" | "shed" | "warehouse" => 8.0,
        _ => 25.0,
    };
    Ok(Building {
        way: el.id,
        position,
        vertex: 0,
        kind: kind.to_owned(),
        levels,
        floor_m2,
        watts_per_m2: intensity,
        peak_kw: floor_m2 * intensity / 1000.0,
    })
}
