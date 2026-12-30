//! Acceptance of saved points: which rule a report version is judged by, and
//! that a verdict does not move with the working bases.
use super::sensitivity_tests::solve_options;
use super::*;
use powerio_matrix::McOpfDeviceKind;
use serde_json::json;

const PHYSICAL_RESIDUALS: [&str; 5] = [
    "reference_voltage_v",
    "reference_power_va",
    "kcl_a",
    "kvl_v",
    "power_link_va",
];

/// Change one saved report and read it back.
pub(super) fn reimport(
    saved: &str,
    edit: impl FnOnce(&mut serde_json::Value),
) -> Result<McOpfResult, McOpfError> {
    let mut module = crate::ir::deserialize_module(saved).unwrap();
    let mut report = module.extensions()[MC_OPF_RESULT_EXTENSION].clone();
    edit(&mut report);
    module
        .insert_extension(MC_OPF_RESULT_EXTENSION, report)
        .unwrap();
    McOpfResult::from_module_json(&crate::ir::serialize_module(&module).unwrap())
}
/// Make a report one that `version` could have written: before version 11 it
/// had no solver scaling, and before version 10 no physical residual fields.
pub(super) fn set_version(report: &mut serde_json::Value, version: u32) {
    report["version"] = json!(version);
    if version < 11 {
        report.as_object_mut().unwrap().remove("scaling_zones");
        report["options"].as_object_mut().unwrap().remove("scaling");
    }
    if version < 10 {
        let residuals = report["residuals"].as_object_mut().unwrap();
        for name in PHYSICAL_RESIDUALS {
            residuals.remove(name);
        }
    }
}
pub(super) fn saved_version(saved: &str) -> serde_json::Value {
    crate::ir::deserialize_module(saved).unwrap().extensions()[MC_OPF_RESULT_EXTENSION]["version"]
        .clone()
}
fn at_bases(voltage_base_v: f64, power_base_va: f64) -> McOpfOptions {
    McOpfOptions {
        voltage_base_v,
        power_base_va,
        collect_duals: true,
        ..Default::default()
    }
}
fn dual_model(r: &McOpfResult) -> model::Model {
    let prep = initial::prepare(
        r.solution.instance(),
        &McAcOpfAssemblyOptions::new(r.options.voltage_base_v, r.options.power_base_va),
    )
    .unwrap();
    model::compile_with_parameters(prep, r.solution.instance().network()).unwrap()
}
#[derive(Clone, Copy, Debug)]
enum Moved {
    Branch,
    Load,
}
/// The saved module of a solve whose stored point has one current moved by
/// `amperes`, with ledgers and dual diagnostics that agree with that point.
fn save_moved(r: &McOpfResult, moved: Moved, amperes: f64) -> String {
    let m = dual_model(r);
    let d = r.duals.as_ref().unwrap();
    let mut x = d.primal.clone();
    let expression = match moved {
        Moved::Branch => &m.branch_current[0][0][0],
        Moved::Load => {
            let load = m
                .prep
                .devices
                .iter()
                .position(|d| d.kind == McOpfDeviceKind::Load)
                .unwrap();
            &m.devices[load].current[0][0]
        }
    };
    let (&index, &coefficient) = expression.terms.first_key_value().unwrap();
    x[index] += amperes / (r.options.power_base_va / r.options.voltage_base_v) / coefficient;
    let lambda: Vec<_> = d.constraints.iter().map(|r| r.multiplier).collect();
    let duals = duals::analyze(
        &m,
        &x,
        &lambda,
        &d.lower_bound_multipliers,
        &d.upper_bound_multipliers,
    )
    .unwrap();
    let ledgers = validate::check_stopped(&m, &x).unwrap();
    let mut module = crate::ir::deserialize_module(&r.to_module_json().unwrap()).unwrap();
    let mut report = module.extensions()[MC_OPF_RESULT_EXTENSION].clone();
    report["duals"] = serde_json::to_value(duals).unwrap();
    report["branches"] = serde_json::to_value(&ledgers.branches).unwrap();
    report["devices"] = serde_json::to_value(&ledgers.devices).unwrap();
    // The summary stays the accepted one, on the moved ledger's scale.
    let residuals = &mut report["residuals"];
    let power = validate::calc_reference_power_va(&ledgers.devices);
    let voltage = r.residuals.reference_voltage_v;
    residuals["reference_power_va"] = json!(power);
    residuals["power_link_va"] = json!(r.residuals.power_link_pu * power);
    residuals["kcl_a"] = json!(r.residuals.kcl_pu * power / voltage);
    module
        .insert_extension(MC_OPF_RESULT_EXTENSION, report)
        .unwrap();
    crate::ir::serialize_module(&module).unwrap()
}

#[test]
fn saved_residuals_default_only_the_physical_fields() {
    let r = solve_options(tests::network(), Default::default());
    let saved = r.to_module_json().unwrap();
    assert_eq!(saved_version(&saved), json!(11));
    let read = reimport(&saved, |report| set_version(report, 9)).unwrap();
    assert_eq!(read.residuals.reference_power_va, 0.);
    assert!(read.residuals.maximum() > 0.);
    // A legacy report has no references to save, so it stays version 9 and
    // stays readable.
    let again = read.to_module_json().unwrap();
    assert_eq!(saved_version(&again), json!(9));
    McOpfResult::from_module_json(&again).unwrap();
    for name in [
        "kcl_pu",
        "kvl_pu",
        "power_link_pu",
        "prescribed_power_pu",
        "relative_limit_violation",
        "objective_relative_error",
    ] {
        for version in [9, 10, 11] {
            let error = reimport(&saved, |report| {
                set_version(report, version);
                report["residuals"].as_object_mut().unwrap().remove(name);
            })
            .unwrap_err();
            assert!(error.message.contains(name), "{}", error.message);
        }
    }
    assert!(reimport(&saved, |report| report["residuals"] = json!({})).is_err());
}

#[test]
fn a_current_report_needs_consistent_physical_residuals() {
    let r = solve_options(tests::network(), Default::default());
    let saved = r.to_module_json().unwrap();
    for name in PHYSICAL_RESIDUALS {
        let error = reimport(&saved, |report| {
            report["residuals"].as_object_mut().unwrap().remove(name);
        })
        .unwrap_err();
        assert!(error.message.contains(name), "{}", error.message);
        // Each field agrees with the ledgers or with its dimensionless twin.
        for wrong in [json!(1e9), json!(-1.)] {
            let error =
                reimport(&saved, |report| report["residuals"][name] = wrong.clone()).unwrap_err();
            assert!(
                error.message.contains("residual"),
                "{name} = {wrong}: {}",
                error.message
            );
        }
    }
    // An older version never wrote these fields.
    let error = reimport(&saved, |report| report["version"] = json!(9)).unwrap_err();
    assert!(error.message.contains("before version 10"));
    let error = reimport(&saved, |report| report["version"] = json!(12)).unwrap_err();
    assert!(error.message.contains("unsupported"));
}

/// A report saved before version 10 was accepted against its working bases. It
/// stays readable when the present rule would refuse its point.
#[test]
fn an_old_report_accepted_by_its_working_bases_stays_readable() {
    for (voltage_base_v, power_base_va) in [
        // Bases far above the 100 W network, so every unit is large.
        (230., 1e5),
        // A small voltage base: one working current is 50 A, although the
        // exchanged power and the source voltage are above their bases.
        (1., 50.),
    ] {
        let r = solve_options(tests::network(), at_bases(voltage_base_v, power_base_va));
        for moved in [Moved::Branch, Moved::Load] {
            let case = format!("{voltage_base_v} V, {power_base_va} VA, {moved:?}");
            // Two tenths of the tolerance in the old working units. The load
            // power it moves is 230 V times this current.
            let working = power_base_va / voltage_base_v;
            let amperes = match moved {
                Moved::Branch => 2e-7 * working,
                Moved::Load => 2e-7 * working.min(power_base_va / 230.),
            };
            let saved = save_moved(&r, moved, amperes);
            let read = reimport(&saved, |report| set_version(report, 9))
                .unwrap_or_else(|e| panic!("{case}: {}", e.message));
            // What sensitivities and a second save verify is the old rule too.
            assert!(read.verified_dual_model().unwrap().is_some(), "{case}");
            McOpfResult::from_module_json(&read.to_module_json().unwrap()).unwrap();
            if matches!(moved, Moved::Branch) {
                let error = McOpfResult::from_module_json(&saved).unwrap_err();
                assert!(error.message.contains("validation failed"), "{case}");
            }
            // Beyond the old tolerance too, it is refused as before.
            let saved = save_moved(&r, moved, 2e-5 * working);
            assert!(
                reimport(&saved, |report| set_version(report, 9)).is_err(),
                "{case}"
            );
        }
    }
}

/// The older rule measured a power bound against at least one working unit.
#[test]
fn an_old_report_keeps_the_older_measure_of_a_small_bound() {
    let r = solve_options(tests::rich_network(), at_bases(230., 1e5));
    let m = dual_model(&r);
    let mut x = r.duals.as_ref().unwrap().primal.clone();
    let k = m
        .prep
        .devices
        .iter()
        .position(|d| d.kind == McOpfDeviceKind::Generator)
        .unwrap();
    // 0.02 W above the generator's 50 W bound.
    let (&index, &coefficient) = m.devices[k].current[0][0].terms.first_key_value().unwrap();
    x[index] *= 1.0 + 4e-4;
    assert!(coefficient != 0.0);
    let objective = validate::check_stopped(&m, &x).unwrap().objective;
    let check = |rule| validate::check_saved(&m, &x, objective, rule, 1e-6);
    check(validate::Rule::AtLeastWorkingUnits).unwrap();
    let error = check(validate::Rule::Physical).err().unwrap();
    assert!(error
        .violations
        .iter()
        .any(|v| v.quantity == "relative_limit_violation"));
}

/// Reading dual data runs the physical check again: the same error in amperes
/// gets the same verdict at every working base.
#[test]
fn a_dual_import_reaches_one_verdict_at_every_working_base() {
    for (voltage_base_v, power_base_va) in [(230., 1000.), (11_000., 1e5)] {
        let r = solve_options(tests::network(), at_bases(voltage_base_v, power_base_va));
        // The reference current is 100 VA over 230 V, about 0.43 A.
        for (amperes, accepted) in [(1e-7, true), (1e-6, false)] {
            let read = McOpfResult::from_module_json(&save_moved(&r, Moved::Branch, amperes));
            assert_eq!(
                read.is_ok(),
                accepted,
                "{voltage_base_v} V, {power_base_va} VA, {amperes} A"
            );
        }
    }
}

#[test]
fn load_service_does_not_move_with_the_working_base() {
    let mut net = tests::network();
    net.line_codes_mut()[0].i_max = Some(vec![0.2, 0.2]);
    let instance = McAcOpfInstance::from_network(net).unwrap();
    let run = |voltage_base_v, power_base_va| {
        optimize_mc_load_service(
            &instance,
            &McOpfOptions {
                voltage_base_v,
                power_base_va,
                ..Default::default()
            },
            crate::load_service::LoadServicePolicy::MinimumUnserved,
            None,
        )
        .unwrap()
    };
    let [a, b] = [run(230., 1000.), run(11_000., 1e5)];
    assert!(a.unserved_mw > 0.00005, "{a:?}");
    assert!((a.unserved_mw - b.unserved_mw).abs() < 1e-9, "{a:?} {b:?}");
    for (x, y) in [
        (
            a.residuals.reference_voltage_v,
            b.residuals.reference_voltage_v,
        ),
        (
            a.residuals.reference_power_va,
            b.residuals.reference_power_va,
        ),
    ] {
        assert!((x / y - 1.).abs() < 1e-4, "{x} {y}");
    }
}

/// Measuring a small device against its own bound does not make its solved
/// point fail on a network that exchanges far more power.
#[test]
fn a_small_generator_is_accepted_on_a_large_network() {
    for watts in [1., 0.1, 0.01] {
        let mut n = tests::rich_network();
        n.loads_mut()[0].p_nom = vec![4000.];
        n.line_codes_mut()[0].i_max = None;
        n.line_codes_mut()[0].s_max = None;
        let g = &mut n.generators_mut()[0];
        g.p_min = Some(vec![0.5 * watts]);
        g.p_max = Some(vec![watts]);
        let r = solve_options(n, Default::default());
        assert!(r.residuals.reference_power_va > 3000.);
        let generator = r
            .devices
            .iter()
            .find(|d| d.kind == McOpfDeviceKind::Generator)
            .unwrap();
        // It is the cheaper unit, so it runs at its upper bound.
        // The solver stops less than a microwatt inside it.
        assert!((generator.coil_power_va[0][0] / watts - 1.).abs() < 1e-4);
    }
}
