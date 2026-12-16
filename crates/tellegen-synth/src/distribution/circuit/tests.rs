use std::collections::{BTreeMap, BTreeSet};

use powerio::dist::transformer::{calc_transformer_leakage_impedances, TransformerLeakageBase};

use super::*;
use crate::distribution::{plan, Request, PRIMARY_KV};
use crate::geom::{delaunay::UnionFind, KM_PER_DEGREE};
use crate::Region;

fn sample() -> Plan {
    let request = Request {
        region: Region::bbox(-0.1, -0.1, 0.1, 0.1, "streets"),
        seed: 73,
        settings: Default::default(),
    };
    plan(request, include_str!("synthetic-streets.json"), None).unwrap()
}

#[test]
fn radial_street_paths_reach_every_customer_once() {
    let p = sample();
    let net = p.circuit(0, 1.).unwrap();
    assert_eq!(net.sources().len(), 1);
    assert_eq!(net.base_frequency(), 60.);
    assert_eq!(
        net.buses().len(),
        net.lines().len() + net.transformers().len() + 1
    );
    let mut seen = BTreeMap::new();
    let mut sets = UnionFind::new(net.buses().len());
    for (i, b) in net.buses().iter().enumerate() {
        assert!(seen.insert(&b.id, i).is_none());
        assert_eq!(b.grounded, ["4"]);
        assert!(b.location.is_some());
        assert_eq!(
            b.neutral_indices(net.terminal_conventions()),
            [b.terminals.len() - 1]
        );
    }
    let mut routes = BTreeSet::new();
    let mut drops = BTreeSet::new();
    let mut kinds = BTreeSet::new();
    for line in net.lines() {
        assert!(sets.union(seen[&line.bus_from], seen[&line.bus_to]));
        assert_eq!(line.terminal_map_from, line.terminal_map_to);
        assert_eq!(
            net.bus(&line.bus_to).unwrap().terminals,
            line.terminal_map_to
        );
        let code = net.linecode(&line.linecode).unwrap();
        assert_eq!(code.n_conductors, line.terminal_map_to.len());
        assert_eq!(code.i_max, line.i_max);
        assert!(line.i_max.as_ref().unwrap().iter().all(|&a| a > 0.));
        let data = &line.extras["synth"];
        let rule = data["rule"].as_str().unwrap();
        kinds.insert(rule);
        if let Some(span) = data.get("span") {
            routes.insert(span["to"].as_u64().unwrap() as usize);
            assert_eq!(line.length, span["length_m"]);
        }
        if rule == "service_drop" {
            let i = data["building"].as_u64().unwrap() as usize;
            assert!(drops.insert(i));
            let loc = net.bus(&line.bus_to).unwrap().location.unwrap();
            assert_eq!((loc.x, loc.y), p.buildings[i].position);
        }
    }
    assert_eq!(drops, p.feeders[0].buildings.iter().copied().collect());
    assert_eq!(routes, p.feeders[0].spans.iter().map(|s| s.to).collect());
    assert_eq!(
        kinds,
        BTreeSet::from([
            "station_lead",
            "trunk",
            "lateral",
            "street_triplex",
            "service_drop"
        ])
    );
    let mut phase_kw = [0.0_f64; 3];
    for xf in net.transformers() {
        let w = &xf.windings;
        assert!(sets.union(seen[&w[0].bus], seen[&w[1].bus]));
        let kw = xf.extras["synth"]["peak_kw"].as_f64().unwrap();
        assert!(w[0].s_rating >= kw * 1000. / PF);
        if xf.phases == 1 {
            let p = xf.extras["synth"]["balanced_phase"].as_u64().unwrap() as usize - 1;
            let actual = w[0].terminal_map[0].parse::<usize>().unwrap() - 1;
            assert_eq!(xf.extras["synth"]["primary_phase"], actual + 1);
            assert_eq!(xf.extras["synth"]["phase_changed"], actual != p);
            assert_eq!(
                phase_kw[p],
                phase_kw.into_iter().fold(f64::INFINITY, f64::min)
            );
            phase_kw[p] += kw;
            assert_eq!(w[0].v_ref, calc_wye_phase_voltage(13200.));
            assert_eq!(w[1].bus, w[2].bus);
            assert_eq!(w[1].terminal_map, ["1", "4"]);
            assert_eq!(w[2].terminal_map, ["4", "2"]);
            for leg in &w[1..] {
                assert_eq!(leg.s_rating, w[0].s_rating);
                assert_eq!(xf.extras["synth"]["leg_kva"], leg.s_rating / 2000.);
                assert_eq!(leg.r_pct, 1.2);
            }
            let z = calc_transformer_leakage_impedances(xf, &TransformerLeakageBase::Nameplate)
                .unwrap();
            assert!((z[0][1].re - 0.018).abs() < 1e-12);
            assert!((z[1][2].re - 0.024).abs() < 1e-12);
        } else {
            assert_eq!(w[0].v_ref, 13200.);
            assert_eq!(w[1].v_ref, 480.);
            assert_eq!(w[0].s_rating, w[1].s_rating);
        }
    }
    assert!(phase_kw.into_iter().all(|kw| kw > 0.));
    assert!(net
        .transformers()
        .iter()
        .any(|t| t.extras["synth"]["buildings"] == json!([2, 3, 4])));
}

#[test]
fn opf_keeps_physical_limits_and_the_same_operating_point() {
    let p = sample();
    for loading in [1., 0.3, 0.] {
        let n = p.circuit(0, loading).unwrap();
        let instance = p.opf_instance(0, loading).unwrap();
        let grid = instance.network();
        assert_eq!(grid.extras()["provenance"], n.extras()["synth"]);
        assert_eq!(grid.buses().len(), n.buses().len());
        assert_eq!(grid.lines().len(), n.lines().len());
        assert_eq!(grid.loads().len(), n.loads().len());
        for (line, original) in grid.lines().iter().zip(n.lines()) {
            assert_eq!(
                (&line.bus_from, &line.bus_to, &line.linecode),
                (&original.bus_from, &original.bus_to, &original.linecode)
            );
            assert_eq!(line.extras["provenance"], original.extras["synth"]);
        }
        let bases = powerio_matrix::McAcOpfAssemblyOptions::new(120., 10000.);
        let built = powerio_matrix::build_mc_ac_opf_preparation(&instance, &bases).unwrap();
        assert_eq!(built.transformers.len(), n.transformers().len());
        for tx in &built.transformers {
            let original = n
                .transformers()
                .iter()
                .find(|t| t.name == tx.identity)
                .unwrap();
            assert_eq!(tx.ports.len(), original.windings.len() * original.phases);
            for (i, port) in tx.ports.iter().enumerate() {
                let w = &original.windings[i / original.phases];
                let split_leg = original.phases == 1 && i > 0;
                let va = w.s_rating
                    / if split_leg {
                        2.
                    } else {
                        original.phases as f64
                    };
                let v = if original.phases == 3 {
                    w.v_ref / SQRT_3
                } else {
                    w.v_ref
                };
                assert!((port.apparent_max.unwrap() * 10000. - va).abs() < 1e-8);
                assert!((port.current_max.unwrap() * 10000. / 120. - va / v).abs() < 1e-8);
            }
        }
        #[cfg(feature = "distribution-pf")]
        assert!(json!(solve(&n)) == json!(solve(grid)));
    }
    let mut changed = p.circuit(0, 1.).unwrap();
    changed.transformers_mut()[0]
        .extras
        .insert("ppm_antifloat".into(), json!(1.));
    assert!(opf(changed, p.stations[0].primary_kv).is_err());
    let mut changed = p.circuit(0, 1.).unwrap();
    changed.sources_mut()[0]
        .extras
        .insert("pu".into(), json!(0.97));
    assert!(opf(changed, p.stations[0].primary_kv).is_err());
}

#[test]
fn peak_design_and_customer_totals_survive_loading_changes() {
    let mut p = sample();
    let peak = p.circuit(0, 1.).unwrap();
    assert_eq!(
        serde_json::to_vec(&peak).unwrap(),
        serde_json::to_vec(&p.circuit(0, 1.).unwrap()).unwrap()
    );
    for loading in [1., 0.3, 0.] {
        let net = p.circuit(0, loading).unwrap();
        assert_eq!(net.transformers(), peak.transformers());
        assert_eq!(net.lines(), peak.lines());
        assert_eq!(net.line_codes(), peak.line_codes());
        assert_eq!(net.buses(), peak.buses());
        let mut totals = vec![0.; p.buildings.len()];
        for load in net.loads() {
            let i = load.extras["synth"]["building"].as_u64().unwrap() as usize;
            assert_eq!(load.bus, format!("meter_{i}"));
            for (&w, &q) in load.p_nom.iter().zip(&load.q_nom) {
                assert!((w.hypot(q) * PF - w).abs() < 1e-8);
                totals[i] += w;
            }
        }
        for (i, b) in p.buildings.iter().enumerate() {
            assert!((totals[i] - b.peak_kw * 1000. * loading).abs() < 1e-8);
        }
    }
    assert!((1..12).any(|seed| {
        p.request.seed = seed;
        p.circuit(0, 1.).unwrap().transformers() != peak.transformers()
    }));
}

#[test]
fn feeder_at_the_station_tap_keeps_both_off_road_connections() {
    let mut p = sample();
    let station = &mut p.stations[0];
    station.vertex = p.buildings[0].vertex;
    let f = &mut p.feeders[0];
    f.spans.clear();
    f.buildings = vec![0];
    f.peak_kw = p.buildings[0].peak_kw;
    for kv in PRIMARY_KV {
        p.stations[0].primary_kv = kv;
        let n = p.circuit(0, 1.).unwrap();
        assert_eq!(
            (n.lines().len(), n.transformers().len(), n.loads().len()),
            (2, 1, 3)
        );
        assert_eq!(n.lines()[0].extras["synth"]["rule"], "station_lead");
        assert_eq!(n.lines()[1].extras["synth"]["rule"], "service_drop");
        assert_eq!(
            n.sources()[0].v_magnitude,
            vec![calc_wye_phase_voltage(kv * 1000.); 3]
        );
        #[cfg(feature = "distribution-pf")]
        solve(&n);
    }
    p.stations[0].position = p.vertices[p.stations[0].vertex];
    p.buildings[0].position = p.stations[0].position;
    let n = p.circuit(0, 1.).unwrap();
    assert_eq!(n.lines().len(), 1);
    assert_eq!(n.lines()[0].length, 1.);
    assert_eq!(n.lines()[0].extras["synth"]["route_m"], 0.);
    #[cfg(feature = "distribution-pf")]
    solve(&n);
}

#[test]
fn geometry_checks_allow_wrapped_longitudes_and_snapped_taps() {
    let mut p = sample();
    let f = &mut p.feeders[0];
    f.buildings = vec![0];
    f.peak_kw = p.buildings[0].peak_kw;
    f.spans.truncate(1);
    let span = &mut f.spans[0];
    let metre = 0.001 / KM_PER_DEGREE;
    p.vertices[span.from] = (179.999, 0.);
    p.vertices[span.to] = (-179.999, 0.);
    span.length_m = 0.002 / metre;
    p.stations[0].position = (179.999, 1000.05 * metre);
    p.buildings[0].vertex = span.to;
    p.buildings[0].position = (180.001 - 250.05 * metre, 0.);
    p.circuit(0, 1.).unwrap();
    p.buildings[0].position.0 -= metre;
    assert!(p.circuit(0, 1.).is_err());
}

#[test]
fn malformed_plans_and_out_of_range_loadings_fail() {
    let p = sample();
    for factor in [f64::NAN, -0.01, 1.001, f64::INFINITY] {
        assert!(p.circuit(0, factor).is_err());
    }
    assert!(p.circuit(1, 1.).is_err());
    let corruptions: &[fn(&mut Plan)] = &[
        |p| p.feeders[0].station = 999,
        |p| p.feeders[0].spans[0].to = p.stations[0].vertex,
        |p| p.feeders[0].spans.reverse(),
        |p| p.feeders[0].spans[0].length_m = 0.,
        |p| p.feeders[0].spans[0].length_m = 1e300,
        |p| p.feeders[0].spans[0].length_m *= 0.5,
        |p| p.feeders[0].spans[0].to = usize::MAX,
        |p| p.feeders[0].buildings.push(0),
        |p| p.feeders[0].buildings.push(usize::MAX),
        |p| p.buildings[0].vertex = usize::MAX,
        |p| p.buildings[0].peak_kw = f64::NAN,
        |p| p.buildings[0].position = (0., 0.003),
        |p| p.feeders[0].peak_kw += 1.,
        |p| p.stations[0].position.0 = 181.,
        |p| p.stations[0].position = (0., 0.01),
        |p| p.stations[0].peak_kw = f64::NAN,
        |p| p.stations[0].high_kv = Some(f64::INFINITY),
    ];
    for corrupt in corruptions {
        let mut modified = p.clone();
        corrupt(&mut modified);
        assert!(modified.circuit(0, 1.).is_err());
    }
}

#[test]
fn trunk_matches_the_powerio_dss_geometry_kernel() {
    let input = b"New Circuit.c phases=3 basekv=13.2 bus1=src
New WireData.a diam=.927 gmrac=.37320 rdc=.035227273 runits=kft radunits=in gmrunits=in
New WireData.n diam=.563 gmrac=.09768 rdc=.112121212 runits=kft radunits=in gmrunits=in
New LineSpacing.s nconds=4 nphases=3 units=ft x=[-4 -1 3 0] h=[28 28 28 24]
New LineGeometry.g nconds=4 nphases=3 reduce=no spacing=s wires=[a a a n]
New Line.l phases=4 bus1=src.1.2.3.0 bus2=b.1.2.3.0 geometry=g length=1 units=m earthmodel=carson
";
    let src = powerio::Source::from_memory("geometry.dss", input.to_vec()).unwrap();
    let expected = powerio::dist::parse(src).unwrap().into_value();
    let actual = sample().circuit(0, 1.).unwrap();
    let a = actual.linecode(&actual.lines()[0].linecode).unwrap();
    let b = expected.linecode(&expected.lines()[0].linecode).unwrap();
    assert_eq!(b.n_conductors, 4);
    for (m, n) in [
        (&a.r_series, &b.r_series),
        (&a.x_series, &b.x_series),
        (&a.b_from, &b.b_from),
    ] {
        for (&x, &y) in m.iter().flatten().zip(n.iter().flatten()) {
            assert!((x - y).abs() <= y.abs() * 1e-8, "{x} vs {y}");
        }
    }
}

#[cfg(feature = "distribution-pf")]
fn solve(net: &MulticonductorNetwork) -> tellegen::McPfResult {
    let module = powerio::PioModule::new(powerio::PioValue::MulticonductorNetwork(net.clone()));
    let text = tellegen::ir::serialize_module(&module).unwrap();
    tellegen::validate_mc_module_json(&text).unwrap();
    let options = tellegen::McPfOptions {
        tolerance: 1e-10,
        voltage_envelope: false,
        ..Default::default()
    };
    let result: tellegen::McPfResult =
        serde_json::from_str(&tellegen::solve_mc_module_json(&text, &options).unwrap()).unwrap();
    assert!(result.converged && result.load_model_changes.is_empty());
    assert!(result.physical_kcl_residual < 1e-5);
    assert!(result.min_voltage_pu.unwrap() > 0.95 && result.max_voltage_pu.unwrap() < 1.05);
    result
}

#[cfg(feature = "distribution-pf")]
#[test]
fn native_mc_study_keeps_split_leg_polarity_and_supplies_losses() {
    let p = sample();
    for loading in [1., 0.3, 0.] {
        let n = p.circuit(0, loading).unwrap();
        let result = solve(&n);
        let voltage = |t: &str| {
            let v = result
                .terminals
                .iter()
                .find(|row| row.bus == "meter_0" && row.terminal == t)
                .unwrap()
                .voltage;
            num_complex::Complex64::new(v.re, v.im)
        };
        assert!((voltage("1") - voltage("2")).norm() > 235.);
        assert_eq!(voltage("4").norm(), 0.);
        let source_w = result
            .source_reactions
            .iter()
            .map(|s| s.power_into_network.re)
            .sum::<f64>();
        let demand_w = p.feeders[0].peak_kw * 1000. * loading;
        assert!(source_w >= demand_w && source_w <= 1.03 * demand_w + 1e-3);
    }
}

#[test]
fn feeders_can_be_requested_in_any_order_and_share_only_the_plan() {
    let mut request = sample().request;
    request.settings.feeder_kw = 100.;
    let mut p = plan(request, include_str!("synthetic-streets.json"), None).unwrap();
    assert!(p.feeders.len() > 1);
    let mut served = BTreeSet::new();
    for i in (0..p.feeders.len()).rev() {
        let n = p.circuit(i, 1.).unwrap();
        for line in n.lines() {
            if let Some(b) = line.extras["synth"]["building"].as_u64() {
                assert!(p.feeders[i].buildings.contains(&(b as usize)));
                assert!(served.insert(b as usize));
            }
        }
        #[cfg(feature = "distribution-pf")]
        solve(&n);
    }
    assert_eq!(served.len(), p.buildings.len());
    // A different circuit is never built, indexed or validated eagerly.
    let first = p.circuit(0, 1.).unwrap();
    p.feeders[1].station = usize::MAX;
    assert_eq!(
        first.transformers(),
        p.circuit(0, 1.).unwrap().transformers()
    );
}

#[test]
fn heavy_service_uses_parallel_conductors_and_checks_nameplate_limits() {
    let mut p = sample();
    let i = p.buildings.len() - 1;
    let v = p.buildings[i].vertex;
    p.stations[0].vertex = v;
    p.stations[0].position = p.vertices[v];
    p.feeders[0].spans.clear();
    p.feeders[0].buildings = vec![i];
    for (kw, metres, runs) in [
        (30., 250., 6.),
        (500., 14., 3.),
        (4875., 249., 105.),
        (6000., 14., 0.),
    ] {
        p.buildings[i].position.1 = p.vertices[v].1 + metres / (KM_PER_DEGREE * 1000.);
        p.buildings[i].peak_kw = kw;
        p.feeders[0].peak_kw = kw;
        p.stations[0].peak_kw = kw;
        if runs == 0. {
            assert!(matches!(p.circuit(0, 1.), Err(SynthError::Build(_))));
            continue;
        }
        let n = p.circuit(0, 1.).unwrap();
        let drop = &n.lines()[0];
        let amps = drop.extras["synth"]["peak_a"].as_f64().unwrap();
        assert!(drop.i_max.as_ref().unwrap()[0] >= HEADROOM * amps);
        let code = n.linecode(&drop.linecode).unwrap();
        assert_eq!(code.extras["synth"]["runs"], runs);
        assert_eq!(drop.extras["synth"]["warning"].is_string(), runs > 6.);
        assert_eq!(n.transformers()[0].phases, if kw == 30. { 1 } else { 3 });
        #[cfg(feature = "distribution-pf")]
        solve(&n);
    }
}

#[test]
fn sharing_at_one_tap_stops_at_the_customer_and_peak_limits() {
    let mut p = sample();
    let vertex = p.buildings[0].vertex;
    p.stations[0].vertex = vertex;
    p.feeders[0].spans.clear();
    for (loads, expected) in [(vec![1.; 7], [4, 3]), (vec![15., 15., 1.], [2, 1])] {
        p.feeders[0].buildings = (0..loads.len()).collect();
        p.feeders[0].peak_kw = loads.iter().sum();
        for (b, kw) in p.buildings.iter_mut().zip(loads) {
            b.vertex = vertex;
            b.position = p.vertices[vertex];
            b.peak_kw = kw;
        }
        let n = p.circuit(0, 1.).unwrap();
        assert_eq!(n.transformers().len(), 2);
        let members = |i: usize| {
            n.transformers()[i].extras["synth"]["buildings"]
                .as_array()
                .unwrap()
                .len()
        };
        assert_eq!([members(0), members(1)], expected);
        assert!(n
            .lines()
            .iter()
            .all(|l| l.extras["synth"]["rule"] != "street_triplex"));
    }
}

#[test]
fn class_profiles_use_building_use_before_area() {
    use crate::distribution::LoadClass::{Industrial, Office, Residential};
    let mut b = sample().buildings[0].clone();
    b.floor_m2 = 1000.;
    for (kind, class) in [
        ("house", Residential),
        ("apartments", Residential),
        ("retail", Office),
        ("INDUSTRIAL", Industrial),
        ("warehouse", Industrial),
        ("yes", Office),
    ] {
        b.kind = kind.to_string();
        assert_eq!(b.load_class(), class);
    }
    b.floor_m2 = 999.;
    assert_eq!(b.load_class(), Residential);
    for (class, hour, midnight) in [
        (Residential, 17, 0.454732),
        (Office, 11, 0.302077),
        (Industrial, 13, 0.640087),
    ] {
        let values = class.profile();
        assert!(values.into_iter().all(|v| v > 0. && v <= 1.));
        assert_eq!(values[hour], 1.);
        assert_eq!(values[0], midnight);
    }
}

#[test]
fn hourly_demand_changes_only_power_and_its_provenance() {
    let mut plan = sample();
    plan.buildings[0].kind = "industrial".into();
    plan.buildings[1].kind = "office".into();
    let peak = plan.circuit(0, 1.).unwrap();
    assert!(plan.snapshot(0, Demand::Hour(24)).is_err());
    for hour in 0..24 {
        let net = plan.snapshot(0, Demand::Hour(hour)).unwrap();
        assert_eq!(
            serde_json::to_vec(&net).unwrap(),
            serde_json::to_vec(&plan.snapshot(0, Demand::Hour(hour)).unwrap()).unwrap()
        );
        assert_eq!(net.lines(), peak.lines());
        assert_eq!(net.transformers(), peak.transformers());
        let meta = &net.extras()["synth"];
        assert_eq!(meta["demand"]["hour"], hour);
        assert_eq!(
            meta["profiles"]["license"],
            "https://creativecommons.org/licenses/by/4.0/"
        );
        for (load, rated) in net.loads().iter().zip(peak.loads()) {
            let data = &load.extras["synth"];
            let i = data["building"].as_u64().unwrap() as usize;
            let class = plan.buildings[i].load_class();
            let k = class.profile()[usize::from(hour)];
            assert_eq!(data["shape_class"], json!(class));
            assert_eq!(data["loading"], k);
            for j in 0..load.p_nom.len() {
                assert!((load.p_nom[j] - rated.p_nom[j] * k).abs() < 1e-8);
                assert!((load.q_nom[j] - rated.q_nom[j] * k).abs() < 1e-8);
            }
        }
    }
}

#[test]
fn shipment_mix_never_undersizes_or_rebases_split_coils() {
    let mut p = sample();
    let mut choices = BTreeSet::new();
    for seed in 0..12 {
        p.request.seed = seed;
        let n = p.circuit(0, 1.).unwrap();
        for t in n.transformers() {
            let info = &t.extras["synth"];
            let large = info["draw"].as_f64().unwrap() >= 0.8 && !info["next_kva"].is_null();
            let kva = info[if large { "next_kva" } else { "smallest_kva" }]
                .as_f64()
                .unwrap();
            choices.insert(large);
            assert!(kva >= HEADROOM * info["noncoincident_kva"].as_f64().unwrap());
            for w in &t.windings {
                assert_eq!(w.s_rating, kva * 1000.);
            }
        }
    }
    assert_eq!(choices.len(), 2);
}
