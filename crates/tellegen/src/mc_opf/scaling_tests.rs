use super::initial_tests::case;
use super::*;
use powerio::MulticonductorNetwork;

fn solve(
    network: &MulticonductorNetwork,
    scaling: McOpfScaling,
    collect_duals: bool,
) -> Result<McOpfResult, McOpfError> {
    solve_mc_ac_opf_instance(
        Arc::new(McAcOpfInstance::from_network(network.clone()).unwrap()),
        &McOpfOptions {
            scaling,
            collect_duals,
            ..Default::default()
        },
    )
}

fn modes() -> [McOpfScaling; 2] {
    [
        McOpfScaling::PerUnit { power_base_va: 1e6 },
        McOpfScaling::ZonalAmpacity(McOpfAmpacityBases::default()),
    ]
}

fn bundle(name: &str) -> Vec<String> {
    let text = match name {
        "components" => include_str!("../../tests/data/mc_opf/components.json"),
        "controls" => include_str!("../../tests/data/mc_opf/controls.json"),
        "bounds" => include_str!("../../tests/data/mc_opf/bounds.json"),
        _ => unreachable!(),
    };
    let cases: serde_json::Value = serde_json::from_str(text).unwrap();
    cases.as_object().unwrap().keys().cloned().collect()
}

/// A change of solver coordinates is not a change of problem: every fixture
/// the working coordinates solve is solved to the same point in each mode.
#[test]
fn every_fixture_reaches_the_same_point_in_each_mode() {
    let mut compared = 0;
    for bundle_name in ["components", "controls", "bounds"] {
        for name in bundle(bundle_name) {
            let network = case(bundle_name, &name);
            let Ok(reference) = solve(&network, McOpfScaling::Global, false) else {
                continue;
            };
            // Two fixtures stop within the solver's acceptable tolerance in one
            // mode and agree to 1e-4 only; the rest agree to 1e-9.
            for mode in modes() {
                let label = format!("{bundle_name}/{name} {mode:?}");
                let result = solve(&network, mode.clone(), false)
                    .unwrap_or_else(|e| panic!("{label}: {e:?}"));
                let scale = reference.solution.objective().abs().max(1e-3);
                assert!(
                    (result.solution.objective() - reference.solution.objective()).abs()
                        <= 2e-4 * scale,
                    "{label}: objective {} != {}",
                    result.solution.objective(),
                    reference.solution.objective()
                );
                assert!(result.residuals.maximum() <= 1e-6, "{label}");
            }
            compared += 1;
        }
    }
    assert!(compared >= 40, "{compared} fixtures compared");
}

#[test]
fn voltages_currents_and_marginals_agree_across_modes() {
    let network = super::tests::rich_network();
    let reference = solve(&network, McOpfScaling::Global, true).unwrap();
    for mode in modes() {
        let result = solve(&network, mode.clone(), true).unwrap();
        for (a, b) in result.terminals.iter().zip(&reference.terminals) {
            for k in 0..2 {
                assert!((a.voltage_v[k] - b.voltage_v[k]).abs() < 1e-5, "{mode:?}");
            }
        }
        for (a, b) in result.branches.iter().zip(&reference.branches) {
            for (x, y) in a.current_from_a.iter().zip(&b.current_from_a) {
                for k in 0..2 {
                    assert!((x[k] - y[k]).abs() < 1e-6, "{mode:?}");
                }
            }
        }
        let (a, b) = (result.duals.unwrap(), reference.duals.clone().unwrap());
        assert_eq!(a.status, b.status, "{mode:?}");
        assert_eq!(a.marginals.len(), b.marginals.len());
        for (x, y) in a.marginals.iter().zip(&b.marginals) {
            assert_eq!(x.parameter, y.parameter);
            match (x.derivative, y.derivative) {
                (Some(x), Some(y)) => {
                    assert!(
                        (x - y).abs() <= 1e-5 * y.abs().max(1e-3),
                        "{mode:?}: {x} != {y}"
                    );
                }
                (x, y) => assert_eq!(x, y, "{mode:?}"),
            }
        }
        for (x, y) in a.constraints.iter().zip(&b.constraints) {
            assert!(
                (x.multiplier - y.multiplier).abs() <= 1e-5 * y.multiplier.abs().max(1e-3),
                "{mode:?}: {x:?} != {y:?}"
            );
        }
    }
}

#[test]
fn the_default_mode_hands_the_solver_no_factors() {
    let instance = McAcOpfInstance::from_network(super::tests::rich_network()).unwrap();
    let prep = build_mc_ac_opf_preparation(&instance, &Default::default()).unwrap();
    let model = model::compile(prep).unwrap();
    assert!(
        scaling::resolve(&model, instance.network(), &McOpfScaling::Global)
            .unwrap()
            .is_none()
    );
    // At a 1 VA power base a current column's factor is the working current
    // base; the zone's own voltage base leaves a voltage column alone.
    let unit_power = scaling::resolve(
        &model,
        instance.network(),
        &McOpfScaling::PerUnit { power_base_va: 1.0 },
    )
    .unwrap()
    .unwrap();
    let column = |name: &str| {
        unit_power.factors.columns[model
            .problem
            .var_names
            .iter()
            .position(|n| n == name)
            .unwrap()]
    };
    assert_eq!(column("voltage:b:a:r"), 1.0);
    assert!((column("line:l:0:series:r") - 1000.0).abs() < 1e-9);
    assert_eq!(unit_power.factors.rows.len(), model.problem.m);
    assert!(unit_power
        .factors
        .rows
        .iter()
        .all(|f| f.is_finite() && *f > 0.0));
    // The zone's own voltage base and the working power base change nothing.
    let same = scaling::resolve(
        &model,
        instance.network(),
        &McOpfScaling::PerUnit {
            power_base_va: 1000.0,
        },
    )
    .unwrap()
    .unwrap();
    assert!(same
        .factors
        .columns
        .iter()
        .all(|f| (*f - 1.0).abs() < 1e-12));
}

#[test]
fn a_per_unit_power_base_must_be_positive() {
    let options = McOpfOptions {
        scaling: McOpfScaling::PerUnit { power_base_va: 0.0 },
        ..Default::default()
    };
    let error = solve_mc_ac_opf_instance(
        Arc::new(McAcOpfInstance::from_network(super::tests::rich_network()).unwrap()),
        &options,
    )
    .unwrap_err();
    assert_eq!(error.kind, McOpfErrorKind::InvalidInput);
}

#[test]
fn the_option_reads_and_writes_as_snake_case() {
    let options: McOpfOptions =
        serde_json::from_str(r#"{"scaling": {"per_unit": {"power_base_va": 1e6}}}"#).unwrap();
    assert_eq!(
        options.scaling,
        McOpfScaling::PerUnit { power_base_va: 1e6 }
    );
    assert!(serde_json::from_str::<McOpfOptions>(r#"{"scaling": "si"}"#).is_err());
    assert_eq!(
        serde_json::from_str::<McOpfOptions>("{}").unwrap().scaling,
        McOpfScaling::Global
    );
}

/// The MV/LV network of the zone tests, with a cost on the source.
fn two_zone() -> MulticonductorNetwork {
    super::bases_tests::parsed(&super::bases_tests::mv_lv(Some(200.0)))
}

#[test]
fn a_two_zone_network_reaches_the_same_point_in_each_mode() {
    let network = two_zone();
    let reference = solve(&network, McOpfScaling::Global, false).unwrap();
    assert!(reference.scaling_zones.is_empty());
    for mode in modes() {
        let result = solve(&network, mode.clone(), false).unwrap();
        let scale = reference.solution.objective().abs();
        assert!(
            (result.solution.objective() - reference.solution.objective()).abs() <= 1e-7 * scale,
            "{mode:?}"
        );
        for (a, b) in result.terminals.iter().zip(&reference.terminals) {
            for k in 0..2 {
                assert!((a.voltage_v[k] - b.voltage_v[k]).abs() < 1e-4, "{mode:?}");
            }
        }
        assert_eq!(result.scaling_zones.len(), 2, "{mode:?}");
        // The zone table survives the saved report.
        let saved = result.to_module_json().unwrap();
        let read = McOpfResult::from_module_json(&saved).unwrap();
        assert_eq!(read.scaling_zones, result.scaling_zones);
        assert_eq!(read.options.scaling, mode);
    }
    let ampacity = solve(
        &network,
        McOpfScaling::ZonalAmpacity(McOpfAmpacityBases::default()),
        false,
    )
    .unwrap();
    let low = &ampacity.scaling_zones[0];
    assert_eq!(low.buses, ["b", "t"]);
    assert_eq!(low.power_rule, Some(McOpfPowerBaseRule::BranchAmpacity));
    assert!((low.power_base_va - 230.0 * 200.0).abs() < 1e-6);
    assert!(!ampacity
        .diagnostics
        .iter()
        .any(|d| d.code == "MC_OPF.SCALING_WEAK_ZONE_BASE"));
}

#[test]
fn an_unrated_zone_is_reported_on_the_run() {
    let network = super::bases_tests::parsed(&super::bases_tests::mv_lv(None));
    let result = solve(
        &network,
        McOpfScaling::ZonalAmpacity(McOpfAmpacityBases::default()),
        false,
    )
    .unwrap();
    assert!(result
        .diagnostics
        .iter()
        .any(|d| d.code == "MC_OPF.SCALING_WEAK_ZONE_BASE"));
}

/// The MV/LV network with two MV lines, so that 11 kV buses have free voltages.
/// It carries an angle limit on a line, voltage limits and, at the source bus where
/// every voltage is a constant, a sequence limit. Bus `b` is first in the
/// table, at 230 V.
fn limited_mv() -> MulticonductorNetwork {
    let phases = ["a", "b", "c", "n"];
    let mut document = super::bases_tests::mv_lv(Some(200.0));
    document["bus"]["m"] = document["bus"]["s"].clone();
    document["bus"]["m"]["v_max"] = serde_json::json!([7000.0, 7000.0, 7000.0]);
    document["bus"]["s"]["vpos_max"] = serde_json::json!(7000.0);
    document["bus"]["m2"] = document["bus"]["m"].clone();
    for (line, from, to) in [("mv", "s", "m"), ("mv2", "m", "m2")] {
        document["line"][line] = serde_json::json!({"bus_from": from, "bus_to": to,
            "terminal_map_from": phases, "terminal_map_to": phases, "linecode": "c", "length": 1});
    }
    document["line"]["mv2"]["va_diff_min"] = serde_json::json!(-0.1);
    document["line"]["mv2"]["va_diff_max"] = serde_json::json!(0.1);
    document["transformer"]["delta_wye"]["tx"]["bus_from"] = "m2".into();
    super::bases_tests::parsed(&document)
}
fn limited_model() -> (McAcOpfInstance, model::Model) {
    let instance = McAcOpfInstance::from_network(limited_mv()).unwrap();
    let prep = build_mc_ac_opf_preparation(&instance, &Default::default()).unwrap();
    assert_eq!(prep.terminals[0].bus, "b");
    let model = model::compile(prep).unwrap();
    (instance, model)
}

#[test]
fn each_row_family_gets_its_documented_factor() {
    let (instance, model) = limited_model();
    // The working bases are 230 V and 1 kVA.
    let columns = scaling::resolve(
        &model,
        instance.network(),
        &McOpfScaling::PerUnit {
            power_base_va: 1000.0,
        },
    )
    .unwrap()
    .unwrap()
    .factors
    .columns;
    let rows = scaling::calc_row_factors(&model, &columns);
    let factors = |part: &str| -> Vec<f64> {
        let found: Vec<_> = model
            .problem
            .con_names
            .iter()
            .zip(&rows)
            .filter(|(name, _)| name.contains(part))
            .map(|(_, factor)| *factor)
            .collect();
        assert!(!found.is_empty(), "no row {part}");
        found
    };
    // An angle row is a product of two voltages with no divisor. In the
    // solver's coordinates its coefficients are (zone base / working base)²,
    // about 760 here, times a rotation's cosine or sine.
    let square = (6350.0_f64 / 230.0).powi(2);
    for factor in factors("angle:") {
        assert!(
            (1.0..1.5).contains(&(factor * square)),
            "{factor} at {square}"
        );
    }
    // A normalised limit keeps factor one, whatever its zone.
    let mut normalised = 0;
    for (row, factor) in rows.iter().enumerate() {
        if model.dual_map.origins[model.dual_map.rows[row]]
            .norm_divisor_pu
            .is_some()
        {
            assert_eq!(*factor, 1.0, "{}", model.problem.con_names[row]);
            normalised += 1;
        }
    }
    assert!(normalised >= 3);
    // A current balance at an MV bus is in that zone's current.
    for factor in factors("kcl:m:") {
        assert!((factor - 6350.0 / 230.0).abs() < 1e-9, "{factor}");
    }
    for factor in factors("kcl:b:") {
        assert!((factor - 1.0).abs() < 1e-9, "{factor}");
    }
}

#[test]
fn a_quantity_of_constants_takes_the_base_of_its_own_bus() {
    let (instance, model) = limited_model();
    let resolved = scaling::resolve(
        &model,
        instance.network(),
        &McOpfScaling::PerUnit { power_base_va: 1e6 },
    )
    .unwrap()
    .unwrap();
    let mut found = 0;
    for (name, factor) in model
        .problem
        .var_names
        .iter()
        .zip(&resolved.factors.columns)
    {
        if name.starts_with("sequence:") {
            assert!((factor - 230.0 / 6350.0).abs() < 1e-12, "{name}: {factor}");
            found += 1;
        }
    }
    assert!(found >= 2);
}

#[test]
fn a_column_without_a_terminal_is_an_error() {
    let (instance, mut model) = limited_model();
    model.units[0].terminal = model.prep.terminals.len();
    let error = scaling::resolve(
        &model,
        instance.network(),
        &McOpfScaling::PerUnit { power_base_va: 1e6 },
    )
    .unwrap_err();
    assert!(error.contains(&model.problem.var_names[0]), "{error}");
}

#[test]
fn an_mv_network_with_limits_reaches_the_same_point_in_each_mode() {
    let network = limited_mv();
    let reference = solve(&network, McOpfScaling::Global, false).unwrap();
    for mode in modes() {
        let result = solve(&network, mode.clone(), false).unwrap();
        let scale = reference.solution.objective().abs();
        assert!(
            (result.solution.objective() - reference.solution.objective()).abs() <= 1e-7 * scale,
            "{mode:?}"
        );
    }
}

/// Versions 9 and 10 had neither the option nor the zone list.
#[test]
fn a_report_before_version_11_reads_as_global_and_cannot_claim_scaling() {
    use super::acceptance_tests::{reimport, saved_version, set_version};
    let global = solve(&two_zone(), McOpfScaling::Global, true)
        .unwrap()
        .to_module_json()
        .unwrap();
    for (version, saved_again) in [(9, 9), (10, 11)] {
        let read = reimport(&global, |report| {
            set_version(report, version);
            assert!(report.get("scaling_zones").is_none());
            assert!(report["options"].get("scaling").is_none());
        })
        .unwrap();
        assert_eq!(read.options.scaling, McOpfScaling::Global);
        assert!(read.scaling_zones.is_empty());
        let again = read.to_module_json().unwrap();
        assert_eq!(saved_version(&again), serde_json::json!(saved_again));
        McOpfResult::from_module_json(&again).unwrap();
    }
    let scaled = solve(&two_zone(), modes()[1].clone(), false)
        .unwrap()
        .to_module_json()
        .unwrap();
    McOpfResult::from_module_json(&scaled).unwrap();
    let current: serde_json::Value = crate::ir::deserialize_module(&scaled).unwrap().extensions()
        [MC_OPF_RESULT_EXTENSION]
        .clone();
    for version in [1, 9, 10] {
        for field in ["scaling", "scaling_zones"] {
            let error = reimport(&global, |report| {
                set_version(report, version);
                report["duals"] = serde_json::Value::Null;
                report["options"]["collect_duals"] = false.into();
                if field == "scaling" {
                    report["options"][field] = current["options"][field].clone();
                } else {
                    report[field] = current[field].clone();
                }
            })
            .unwrap_err();
            assert!(
                error.message.contains("before version 11"),
                "{version} {field}: {}",
                error.message
            );
        }
    }
}
