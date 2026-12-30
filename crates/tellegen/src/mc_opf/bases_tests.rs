use super::bases::*;
use powerio::{MulticonductorNetwork, PioValue};
use serde_json::{json, Value};

pub(super) fn parsed(document: &Value) -> MulticonductorNetwork {
    let module = powerio::parse_with_options(
        powerio::Source::from_memory("zones.bmopf.json", serde_json::to_vec(document).unwrap())
            .unwrap(),
        &powerio::ParseOptions::default()
            .format("bmopf-json")
            .unwrap(),
    )
    .unwrap();
    let PioValue::MulticonductorNetwork(net) = module.into_value() else {
        panic!("network")
    };
    net
}

fn four_wire(extra: &[&str]) -> Value {
    let mut bus = json!({"terminal_names": ["a", "b", "c", "n"],
        "perfectly_grounded_terminals": ["n"]});
    for key in extra {
        bus[*key] = json!([200.0, 200.0, 200.0]);
    }
    bus
}

/// An 11 kV source (6350 V to neutral), a 100 kVA delta-wye transformer to 400 V, and one low
/// voltage line rated `i_max` on each conductor.
pub(super) fn mv_lv(i_max: Option<f64>) -> Value {
    let phases = ["a", "b", "c", "n"];
    let mut code = json!({});
    for i in 1..=4 {
        code[format!("R_series_{i}_{i}")] = json!(0.1);
        code[format!("X_series_{i}_{i}")] = json!(0.05);
    }
    if let Some(i_max) = i_max {
        code["i_max"] = json!([i_max, i_max, i_max, i_max]);
    }
    let angle = 2.0 * std::f64::consts::PI / 3.0;
    json!({
        "meta": {"frequency": 50},
        "bus": {"s": four_wire(&[]), "t": four_wire(&[]), "b": four_wire(&["vpn_min"])},
        "voltage_source": {"grid": {"bus": "s", "terminal_map": phases,
            "v_magnitude": [6350.0, 6350.0, 6350.0, 0.0],
            "v_angle": [0.0, -angle, angle, 0.0], "cost": [0.2, 0.2, 0.2]}},
        "transformer": {"delta_wye": {"tx": {"bus_from": "s", "bus_to": "t",
            "terminal_map_from": ["a", "b", "c"], "terminal_map_to": phases,
            "v_nom_from": 6350.0, "v_nom_to": 230.0, "s_rating": 100_000.0,
            "r_series_from": 1.0, "r_series_to": 0.01,
            "x_series_from": 4.0, "x_series_to": 0.04}}},
        "linecode": {"c": code},
        "line": {"l": {"bus_from": "t", "bus_to": "b", "terminal_map_from": phases,
            "terminal_map_to": phases, "linecode": "c", "length": 1}},
        "load": {"d": {"bus": "b", "terminal_map": phases, "configuration": "WYE",
            "model": "CONSTANT_POWER", "p_nom": [1000.0, 1000.0, 1000.0],
            "q_nom": [0.0, 0.0, 0.0]}}
    })
}

fn table(document: &Value) -> McOpfZoneTable {
    calc_mc_opf_zone_table(&parsed(document), &McOpfAmpacityBases::default()).unwrap()
}

#[test]
fn an_isolating_transformer_separates_two_zones_and_carries_the_base() {
    let zones = table(&mv_lv(Some(200.0)));
    assert_eq!(zones.zones.len(), 2);
    let source = zones.zone("s").unwrap();
    assert_eq!(source.buses, ["s"]);
    assert_eq!(source.voltage_base_v, 6350.0);
    assert_eq!(source.voltage_rule, McOpfVoltageBaseRule::Source);
    assert_eq!(source.ampacity_rule, McOpfPowerBaseRule::SourceZone);
    assert_eq!(source.ampacity_power_base_va, 1e6);
    let low = zones.zone("B").unwrap();
    assert_eq!(low.buses, ["b", "t"]);
    assert_eq!(low.voltage_rule, McOpfVoltageBaseRule::Transformer);
    // BMOPF states both nominal voltages phase to neutral, so the delta
    // winding's coils are at √3 times 6350 V and the ratio is 230 / 6350.
    let expected = 230.0;
    assert!((low.voltage_base_v - expected).abs() < 1e-9, "{low:?}");
    assert_eq!(low.ampacity_rule, McOpfPowerBaseRule::BranchAmpacity);
    assert!((low.ampacity_power_base_va - expected * 200.0).abs() < 1e-6);
    assert_eq!((low.rated_branches, low.unrated_branches), (1, 0));
    assert_eq!(zones.weakly_based_zones().count(), 0);
}

#[test]
fn an_unrated_zone_falls_back_to_the_transformer_rating_and_is_reported() {
    let zones = table(&mv_lv(None));
    let low = zones.zone("b").unwrap();
    assert_eq!(low.ampacity_rule, McOpfPowerBaseRule::TransformerRating);
    // 100 kVA over three phases.
    assert!((low.ampacity_power_base_va - 100_000.0 / 3.0).abs() < 1e-6);
    assert_eq!((low.rated_branches, low.unrated_branches), (0, 1));
    assert_eq!(zones.weakly_based_zones().count(), 1);
}

#[test]
fn a_low_voltage_source_zone_and_an_unconnected_bus_keep_the_fixed_base() {
    let mut document = mv_lv(Some(200.0));
    document["bus"]["x"] = four_wire(&[]);
    let zones = table(&document);
    let island = zones.zone("x").unwrap();
    assert_eq!(island.voltage_rule, McOpfVoltageBaseRule::Unreached);
    assert_eq!(island.voltage_base_v, 6350.0);
    assert_eq!(
        island.ampacity_rule,
        McOpfPowerBaseRule::NoIsolatingTransformer
    );
    // A threshold below its 398 V line to line keeps the 400 V zone fixed.
    let parameters = McOpfAmpacityBases {
        low_voltage_threshold_v: 300.0,
        ..Default::default()
    };
    let zones = calc_mc_opf_zone_table(&parsed(&document), &parameters).unwrap();
    assert_eq!(
        zones.zone("b").unwrap().ampacity_rule,
        McOpfPowerBaseRule::AboveLowVoltage
    );
}

#[test]
fn a_closed_bypass_switch_joins_the_zones_and_an_open_one_does_not() {
    let phases = ["a", "b", "c", "n"];
    let mut document = mv_lv(Some(200.0));
    document["switch"] = json!({"bypass": {"bus_from": "s", "bus_to": "t",
        "terminal_map_from": phases, "terminal_map_to": phases, "open_switch": true}});
    assert_eq!(table(&document).zones.len(), 2);
    document["switch"]["bypass"]["open_switch"] = json!(false);
    let zones = table(&document);
    assert_eq!(zones.zones.len(), 1);
    assert_eq!(zones.zones[0].voltage_base_v, 6350.0);
    assert_eq!(zones.zones[0].ampacity_rule, McOpfPowerBaseRule::SourceZone);
}

#[test]
fn a_regulator_keeps_its_two_buses_in_one_zone() {
    let net = super::initial_tests::case("controls", "tap_regulator_b");
    let zones = calc_mc_opf_zone_table(&net, &McOpfAmpacityBases::default()).unwrap();
    assert_eq!(zones.zones.len(), 1);
    // Every bus, the regulated one included, is in the source's zone.
    assert_eq!(zones.zones[0].buses.len(), net.buses().len());
    assert!(zones.zones[0].buses.iter().any(|bus| bus == "b"));
    assert_eq!(zones.zones[0].voltage_base_v, 230.0);
}

#[test]
fn a_center_tap_secondary_takes_its_half_winding_voltage() {
    let net = super::initial_tests::case("components", "transformer_center_tap");
    let zones = calc_mc_opf_zone_table(&net, &McOpfAmpacityBases::default()).unwrap();
    assert_eq!(zones.zones.len(), 2);
    assert_eq!(zones.zone("b").unwrap().voltage_base_v, 115.0);
}

#[test]
fn parameters_must_be_finite_and_positive() {
    let net = parsed(&mv_lv(None));
    for parameters in [
        McOpfAmpacityBases {
            fixed_power_base_va: 0.0,
            ..Default::default()
        },
        McOpfAmpacityBases {
            fallback_power_base_va: f64::NAN,
            ..Default::default()
        },
        McOpfAmpacityBases {
            low_voltage_threshold_v: -1.0,
            ..Default::default()
        },
    ] {
        assert!(calc_mc_opf_zone_table(&net, &parameters).is_err());
    }
}

#[test]
fn an_undeclared_bus_is_refused() {
    let declared = || parsed(&mv_lv(Some(200.0)));
    let error = |net: &MulticonductorNetwork| {
        calc_mc_opf_zone_table(net, &McOpfAmpacityBases::default()).unwrap_err()
    };
    // Skipping such a winding would shift the ratings and the ratio of the
    // windings after it.
    for winding in 0..2 {
        let mut net = declared();
        net.transformers_mut()[0].windings[winding].bus = "gone".into();
        assert_eq!(
            error(&net),
            "transformer `tx` references unknown bus `gone`"
        );
    }
    let mut net = super::initial_tests::case("controls", "tap_regulator_b");
    net.transformers_mut()[0].windings[1].bus = "gone".into();
    assert!(error(&net).contains("references unknown bus `gone`"));
    let mut net = declared();
    net.sources_mut()[0].bus = "gone".into();
    assert_eq!(
        error(&net),
        "voltage source `grid` references unknown bus `gone`"
    );
    let mut net = declared();
    net.lines_mut()[0].bus_to = "gone".into();
    assert!(error(&net).contains("references unknown bus `gone`"));
}

#[test]
fn a_lookup_after_editing_the_zones_does_not_panic() {
    let mut zones = table(&mv_lv(Some(200.0)));
    zones.zones.clear();
    assert!(zones.zone("b").is_none());
    assert_eq!(zones.zone_of("b"), Some(0));
}

#[test]
fn an_apparent_power_rating_counts_as_a_current_at_the_zone_base() {
    // On the line code, then on the line itself, which goes first.
    let mut net = parsed(&mv_lv(None));
    net.line_codes_mut()[0].s_max = Some(vec![46_000.0, 23_000.0, 0.0, f64::NAN]);
    for expected in [46_000.0, 11_500.0] {
        let zones = calc_mc_opf_zone_table(&net, &McOpfAmpacityBases::default()).unwrap();
        let low = zones.zone("b").unwrap();
        assert_eq!(low.ampacity_rule, McOpfPowerBaseRule::BranchAmpacity);
        assert!((low.ampacity_power_base_va - expected).abs() < 1e-6);
        assert_eq!((low.rated_branches, low.unrated_branches), (1, 0));
        net.lines_mut()[0].s_max = Some(vec![11_500.0; 4]);
    }
    // A current rating goes before an apparent power rating.
    net.lines_mut()[0].i_max = Some(vec![10.0; 4]);
    let zones = calc_mc_opf_zone_table(&net, &McOpfAmpacityBases::default()).unwrap();
    let low = zones.zone("b").unwrap();
    assert!((low.ampacity_power_base_va - 2300.0).abs() < 1e-6);
}

#[test]
fn a_zone_without_any_rating_takes_the_fallback() {
    let mut net = parsed(&mv_lv(None));
    for winding in &mut net.transformers_mut()[0].windings {
        winding.s_rating = 0.0;
    }
    let parameters = McOpfAmpacityBases {
        fallback_power_base_va: 5e4,
        ..Default::default()
    };
    let zones = calc_mc_opf_zone_table(&net, &parameters).unwrap();
    let low = zones.zone("b").unwrap();
    assert_eq!(low.ampacity_rule, McOpfPowerBaseRule::Fallback);
    assert_eq!(low.ampacity_power_base_va, 5e4);
    assert_eq!(zones.weakly_based_zones().count(), 1);
}

#[test]
fn a_three_winding_unit_bases_each_zone_on_its_own_winding() {
    let mut net = super::initial_tests::case("components", "transformer_n_winding");
    for (winding, rating) in net.transformers_mut()[0]
        .windings
        .iter_mut()
        .zip([1000.0, 700.0, 300.0])
    {
        winding.s_rating = rating;
    }
    let zones = calc_mc_opf_zone_table(&net, &McOpfAmpacityBases::default()).unwrap();
    assert_eq!(zones.zones.len(), 3);
    assert_eq!(
        zones.zone("s").unwrap().ampacity_rule,
        McOpfPowerBaseRule::SourceZone
    );
    for (bus, voltage, power) in [("b", 115.0, 700.0), ("c", 57.5, 300.0)] {
        let zone = zones.zone(bus).unwrap();
        assert_eq!(zone.voltage_rule, McOpfVoltageBaseRule::Transformer);
        assert!((zone.voltage_base_v - voltage).abs() < 1e-9, "{zone:?}");
        assert_eq!(zone.ampacity_rule, McOpfPowerBaseRule::TransformerRating);
        assert!(
            (zone.ampacity_power_base_va - power).abs() < 1e-9,
            "{zone:?}"
        );
    }
}

#[test]
fn a_winding_tap_moves_the_base_it_carries() {
    let mut net = parsed(&mv_lv(Some(200.0)));
    net.transformers_mut()[0].windings[1].tap = 1.05;
    let zones = calc_mc_opf_zone_table(&net, &McOpfAmpacityBases::default()).unwrap();
    assert!((zones.zone("b").unwrap().voltage_base_v - 1.05 * 230.0).abs() < 1e-9);
}

#[test]
fn the_first_source_of_a_zone_sets_its_base() {
    let mut net = parsed(&mv_lv(Some(200.0)));
    let mut second = net.sources()[0].clone();
    second.name = "second".into();
    second.v_magnitude = vec![6600.0, 6600.0, 6600.0, 0.0];
    net.sources_mut().push(second);
    let base = |net: &MulticonductorNetwork, bus: &str| {
        let zones = calc_mc_opf_zone_table(net, &McOpfAmpacityBases::default()).unwrap();
        let zone = zones.zone(bus).unwrap();
        (zone.voltage_base_v, zone.voltage_rule)
    };
    assert_eq!(base(&net, "s"), (6350.0, McOpfVoltageBaseRule::Source));
    // A source without a positive magnitude sets no base.
    net.sources_mut()[0].v_magnitude = vec![0.0; 4];
    assert_eq!(base(&net, "s"), (6600.0, McOpfVoltageBaseRule::Source));
    // With none left, every zone is at one volt.
    net.sources_mut()[1].v_magnitude = vec![0.0; 4];
    for bus in ["s", "b"] {
        assert_eq!(base(&net, bus), (1.0, McOpfVoltageBaseRule::Unreached));
    }
}
