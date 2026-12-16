use std::collections::BTreeSet;

use powerio::geo::{CoordinateSpace, GeoMeta, Location};
use powerio::{Bus, BusId, BusType};
use serde_json::{json, Value};

use super::*;

fn request() -> Request {
    serde_json::from_value(json!({
        "region": Region::bbox(-0.1,-0.1,0.1,0.1,"streets"), "seed":73
    }))
    .unwrap()
}

fn doc(elements: Vec<Value>) -> String {
    json!({"osm3s":{"copyright":"OpenStreetMap under ODbL."}, "elements":elements}).to_string()
}

fn road(id: i64, points: &[Point]) -> Value {
    let geometry: Vec<_> = points
        .iter()
        .map(|p| json!({"lon":p.0,"lat":p.1}))
        .collect();
    json!({"type":"way","id":id,"tags":{"highway":"residential"},"geometry":geometry})
}

fn station(id: i64, x: f64, y: f64) -> Value {
    json!({"type":"node","id":id,"lon":x,"lat":y,"tags":{"power":"substation","voltage":"69000;13200"}})
}

fn house(id: i64, x: f64, y: f64) -> Value {
    square(id, x, y, 0.00005)
}

fn square(id: i64, x: f64, y: f64, h: f64) -> Value {
    let (l, r, s, n) = (x - h, x + h, y - h, y + h);
    let mut b = road(id, &[(l, s), (r, s), (r, n), (l, n), (l, s)]);
    b["tags"] = json!({"building":"house"});
    b
}

fn verify(plan: &Plan) {
    let mut served = BTreeSet::new();
    let mut stations = vec![0.0; plan.stations.len()];
    for f in &plan.feeders {
        let mut reached = BTreeSet::from([plan.stations[f.station].vertex]);
        for s in &f.spans {
            assert!(reached.contains(&s.from) && reached.insert(s.to));
            assert!(s.length_m > 0.0);
        }
        let mut peak = 0.0;
        for &i in &f.buildings {
            assert!(served.insert(i));
            assert!(reached.contains(&plan.buildings[i].vertex));
            peak += plan.buildings[i].peak_kw;
        }
        assert!(f.peak_kw > 0.0 && f.peak_kw <= plan.request.settings.feeder_kw);
        assert!((peak - f.peak_kw).abs() <= peak * f64::EPSILON * f.buildings.len() as f64);
        stations[f.station] += peak;
    }
    let mut sites = BTreeSet::new();
    for (s, total) in plan.stations.iter().zip(stations) {
        assert!(sites.insert(s.vertex));
        assert!(s.peak_kw <= plan.request.settings.station_kw);
        assert!((s.peak_kw - total).abs() < 1e-8);
    }
    assert_eq!(served.len(), plan.buildings.len());
}

#[test]
fn staged_and_batch_agree_on_a_meshed_region() {
    let mut elements = Vec::new();
    for i in 0..8 {
        let a = i as f64 * 0.001;
        let row: Vec<_> = (0..8).map(|j| (a, j as f64 * 0.001)).collect();
        let col: Vec<_> = row.iter().map(|p| (p.1, p.0)).collect();
        elements.push(road(i, &row));
        elements.push(road(i + 8, &col));
        for j in 0..7 {
            let y = 0.001 * j as f64 + 0.00025;
            elements.push(house(100 + i * 7 + j, a + 0.00012, y));
        }
    }
    let text = doc(elements);
    let mut req = request();
    req.settings.station_kw = 65.0;
    req.settings.feeder_kw = 18.0;
    let mut session = Planner::new(req.clone(), &text, None).unwrap();
    assert_eq!(session.stage(), Stage::Inputs);
    assert_eq!(session.step().unwrap(), Stage::Territories);
    assert_eq!(session.step().unwrap(), Stage::Route { feeder: 0 });
    let mut steps = 0;
    while session.stage() != Stage::Done {
        session.step().unwrap();
        steps += 1;
    }
    assert!(matches!(session.step(), Err(SynthError::State(_))));
    let result = session.finish().unwrap();
    verify(&result);
    assert_eq!(steps, result.feeders.len());
    assert_eq!(result.stations.len(), 3);
    assert_eq!(result.buildings.len(), 56);
    assert_eq!(result.osm.licence.as_deref(), Some("ODbL-1.0"));
    assert_eq!(result.osm.document_sha256.len(), 64);
    let repeat = plan(req.clone(), &text, None).unwrap();
    assert_eq!(
        serde_json::to_vec(&result).unwrap(),
        serde_json::to_vec(&repeat).unwrap()
    );
    req.seed += 1;
    let changed = plan(req, &text, None).unwrap();
    verify(&changed);
    assert_ne!(changed.stations[0].vertex, result.stations[0].vertex);
}

#[test]
fn the_nearer_station_by_road_wins_over_a_shorter_air_gap() {
    let (a, b, c) = (0.001, 0.005, 0.01);
    let text = doc(vec![
        road(1, &[(0., 0.), (0., c), (a, c), (a, 0.), (b, 0.)]),
        station(2, 0., 0.),
        station(3, b, 0.),
        house(4, a, 0.0001),
    ]);
    let result = plan(request(), &text, None).unwrap();
    verify(&result);
    assert_eq!(result.feeders[0].station, 1);
    assert_eq!(result.stations[1].high_kv, Some(69.0));
    assert_eq!(result.stations[1].primary_kv, 13.2);
    assert!(result.stations[1].primary_tagged);
    assert_eq!(result.stations[0].peak_kw, 0.0);
}

#[test]
fn arterial_detour_is_cheaper_and_taps_are_shared() {
    let mut arterial = road(1, &[(0., 0.), (0.002, 0.001), (0.004, 0.)]);
    arterial["tags"]["highway"] = json!("primary");
    let mut shop = house(4, 0.0041, 0.);
    shop["tags"] = json!({"building":"retail","building:levels":"2"});
    let text = doc(vec![
        arterial,
        road(2, &[(0., 0.), (0.004, 0.)]),
        station(3, 0., 0.),
        shop,
        house(5, 0.0043, 0.),
    ]);
    let result = plan(request(), &format!("[{text},{text}]"), None).unwrap();
    verify(&result);
    assert_eq!(result.osm.elements, 5);
    assert_eq!(result.buildings[0].vertex, result.buildings[1].vertex);
    assert!((result.buildings[0].peak_kw / result.buildings[1].peak_kw - 4.0).abs() < 1e-7);
    let spans = &result.feeders[0].spans;
    assert_eq!(spans.len(), 2);
    assert!(spans.iter().all(|s| s.arterial && s.way == 1));
    let bare = doc(vec![json!({"type":"way","id":4})]);
    assert!(plan(request(), &format!("[{bare},{text}]"), None).is_err());
}

#[test]
fn grade_separated_roads_get_independent_stations() {
    let mut east = road(1, &[(-0.005, 0.), (0., 0.), (0.005, 0.)]);
    let mut north = road(2, &[(0., -0.005), (0., 0.), (0., 0.005)]);
    east["nodes"] = json!([10, 11, 12]);
    north["nodes"] = json!([20, 21, 22]);
    let text = doc(vec![
        east,
        north,
        station(3, -0.005, 0.),
        house(4, 0.004, 0.),
        house(5, 0., 0.004),
    ]);
    let result = plan(request(), &text, None).unwrap();
    verify(&result);
    assert_eq!(result.stations.len(), 2);
    assert_eq!(result.stations[1].source, StationSource::Synthetic);
    assert_eq!(result.feeders.len(), 2);
}

#[test]
fn upstream_bus_and_short_antimeridian_path() {
    let mut net = BalancedNetwork::new("upstream", 100.);
    let mut bus = Bus::new(BusId(17), BusType::Ref, 69.0);
    bus.location = Some(Location {
        x: 179.999,
        y: 0.,
        kind: None,
    });
    net.buses_mut().push(bus.clone());
    let mut req = request();
    req.region = Region::bbox(179.99, -0.01, 180.01, 0.01, "seam");
    req.settings.primary_kv = 4.16;
    let text = doc(vec![
        road(1, &[(179.999, 0.), (-179.998, 0.)]),
        house(2, -179.999, 0.0001),
    ]);
    assert!(plan(req.clone(), &text, Some(&net)).is_err());
    *net.geo_mut() = Some(GeoMeta {
        space: CoordinateSpace::Geographic { crs: None },
        kind: None,
    });
    let result = plan(req.clone(), &text, Some(&net)).unwrap();
    net.buses_mut().push(bus);
    assert!(plan(req, &text, Some(&net)).is_err());
    verify(&result);
    assert_eq!(result.stations[0].source, StationSource::Bus(17));
    assert_eq!(result.stations[0].primary_kv, 4.16);
    assert!(!result.stations[0].primary_tagged);
    assert_eq!(result.upstream_sites_sha256.unwrap().len(), 64);
    assert!((result.feeders[0].spans[0].length_m - 222.4).abs() < 0.1);
    assert!(result.vertices.iter().all(|p| p.0.abs() <= 180.0));
}

#[test]
fn indivisible_load_adds_capacity_or_returns_a_terminal_error() {
    let text = doc(vec![
        road(1, &[(0., 0.), (0.004, 0.)]),
        station(5, 0., 0.),
        station(6, 0.004, 0.),
        house(2, 0., 0.),
        house(3, 0.002, 0.),
        house(4, 0.004, 0.),
    ]);
    let mut req = request();
    req.settings.station_kw = 5.0;
    let result = plan(req.clone(), &text, None).unwrap();
    verify(&result);
    assert_eq!(result.stations.len(), 3);
    assert_eq!(result.stations[2].vertex, result.buildings[1].vertex);
    let mut shared = vec![road(1, &[(0., 0.), (0.004, 0.)])];
    shared.extend((2..5).map(|i| house(i, 0., 0.)));
    let error = plan(req.clone(), &doc(shared), None).unwrap_err();
    assert!(error.to_string().contains("no free station"));
    req.settings.feeder_kw = 2.5;
    let mut session = Planner::new(req, &text, None).unwrap();
    session.step().unwrap();
    assert!(session.step().unwrap_err().to_string().contains("capacity"));
    assert_eq!(session.stage(), Stage::Failed);
    assert!(session.step().is_err());
}

#[test]
fn exact_capacity_adds_no_sites_or_circuits() {
    for (n, sites) in [(32, 1), (57, 57)] {
        let mut elements = vec![road(1, &[(0., 0.), (0.04, 0.)])];
        elements.extend((1..=n).map(|i| square(i + 1, i as f64 / 2048., 0., 1. / 4096.)));
        let text = doc(elements);
        let mut req = request();
        let one = plan(req.clone(), &text, None).unwrap().buildings[0].peak_kw;
        let peak = one * (n / sites) as f64;
        req.settings.station_kw = peak;
        req.settings.feeder_kw = peak;
        let result = plan(req, &text, None).unwrap();
        verify(&result);
        assert_eq!(result.stations.len(), sites as usize);
        assert_eq!(result.feeders.len(), sites as usize);
        assert_eq!(result.feeders[0].peak_kw, peak);
    }
}

#[test]
fn signed_zero_joins_but_invalid_street_segments_fail() {
    let left = road(1, &[(-0.004, 0.), (0., 0.)]);
    let right = road(2, &[(0., -0.), (0.004, 0.)]);
    let source = station(3, -0.004, 0.);
    let text = doc(vec![left, right, source, house(4, 0.004, 0.)]);
    let p = plan(request(), &text, None).unwrap();
    assert_eq!((p.stations.len(), p.feeders[0].spans.len()), (1, 2));
    let mut broken = road(1, &[(0., 0.), (0., 0.), (0.004, 0.)]);
    broken["nodes"] = json!([1, 2, 3]);
    for street in [
        broken,
        road(1, &[(0., 0.), (1e-200, 0.)]),
        road(1, &[(179.99, 0.), (-179.99, 0.)]),
    ] {
        assert!(plan(request(), &doc(vec![street, house(2, 0.004, 0.)]), None).is_err());
    }
}

#[test]
fn only_closed_customer_footprints_contribute_demand() {
    let mut line = road(2, &[(0., 0.), (0.001, 0.001), (0.002, 0.002), (0., 0.)]);
    line["tags"] = json!({"building":"house"});
    let mut open = house(2, 0., 0.);
    open["nodes"] = json!([1, 2, 3, 4, 5]);
    let mut short = open.clone();
    short["nodes"] = json!([1, 2, 1]);
    let mut site = house(2, 0., 0.);
    site["tags"] = json!({"building":"yes","power":"substation","voltage":"69000"});
    for b in [line, open, short, site] {
        let text = doc(vec![road(1, &[(0., 0.), (0.004, 0.)]), b]);
        assert!(plan(request(), &text, None).is_err());
    }
}

#[test]
fn incomplete_or_out_of_budget_inputs_cannot_lose_a_building() {
    let road = road(1, &[(0., 0.), (0.004, 0.)]);
    let text = doc(vec![road.clone(), house(2, 0.02, 0.)]);
    assert!(plan(request(), &text, None)
        .unwrap_err()
        .to_string()
        .contains("250 m"));
    let mut broken = road;
    broken["geometry"][0] = Value::Null;
    assert!(plan(request(), &doc(vec![broken, house(2, 0., 0.)]), None).is_err());
    let mut req = request();
    req.settings.primary_kv = f64::NAN;
    assert!(Planner::new(req, &text, None).is_err());
    let mut req = request();
    req.region.geometry["coordinates"] = json!(vec![0; 12_289]);
    assert!(Planner::new(req, &text, None).is_err());
    assert!(Planner::new(request(), &" ".repeat(8 * 1024 * 1024 + 1), None).is_err());
}

#[test]
fn steiner_cost_is_bounded_by_exhaustive_search_on_a_wheel() {
    use crate::geom::{delaunay::UnionFind, region::frame_distance_km};
    let (a, b) = (0.001, 0.002);
    let points = [(0., 0.), (b, 0.), (b, b), (0., b), (a, a)];
    let edges: Vec<_> = (0..4).flat_map(|i| [(i, (i + 1) % 4), (i, 4)]).collect();
    for mask in 1..16 {
        let mut elements = vec![station(100, 0., 0.)];
        for (k, &(a, b)) in edges.iter().enumerate() {
            elements.push(road(k as i64, &[points[a], points[b]]));
        }
        let taps: Vec<_> = (1..5).filter(|i| mask & (1 << (i - 1)) != 0).collect();
        for &i in &taps {
            elements.push(house(200 + i as i64, points[i].0, points[i].1));
        }
        let result = plan(request(), &doc(elements), None).unwrap();
        verify(&result);
        let cost: f64 = result.feeders[0].spans.iter().map(|s| s.length_m).sum();
        let mut best = f64::INFINITY;
        for subset in 0..256 {
            let mut sets = UnionFind::new(5);
            let mut total = 0.0;
            for (k, &(a, b)) in edges.iter().enumerate() {
                if subset & (1 << k) != 0 {
                    sets.union(a, b);
                    total += 1000.0 * frame_distance_km(points[a], points[b]);
                }
            }
            if taps.iter().all(|&i| sets.find(i) == sets.find(0)) {
                best = best.min(total);
            }
        }
        assert!(best.is_finite() && cost >= best - 0.01 && cost <= 2.0 * best + 0.01);
    }
}

#[test]
fn too_many_feeders_are_rejected_before_routing() {
    let mut elements = vec![road(1, &[(0., 0.), (0.01, 0.)])];
    elements.extend((0..513).map(|i| house(i + 2, 0.00001 * i as f64, 0.)));
    let mut req = request();
    req.settings.feeder_kw = 4.0;
    let error = plan(req, &doc(elements), None).unwrap_err();
    assert!(error.to_string().contains("routing budget"));
}
