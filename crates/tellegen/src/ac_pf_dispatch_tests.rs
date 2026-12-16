//! Dispatch and PV switching through the public solve and Study entry points.

use super::*;
use crate::model::{parse_matpower, CASE3, CASE3QLIM, CASE9, CASE_ISLANDS};
use crate::{NetworkEdit, Study};
use powerio::{AcBusSpecification, BusId, BusType, PioModule, PioValue};
use serde_json::{json, Value};

fn close(a: f64, b: f64) {
    assert!((a - b).abs() < 2e-6, "expected {b}, got {a}");
}

fn request() -> ControlledRequest {
    let mut req = ControlledRequest::from(SolveRequest {
        formulation: Problem::AcPf,
        ..Default::default()
    });
    req.report_q_limits = true;
    req
}

fn solve(n: &BalancedNetwork) -> SolveOutput {
    let instance = AcPfInstance::from_network(n.clone()).unwrap();
    solve_ac_pf_with_settings(&instance, &request()).unwrap()
}

fn module(value: PioValue) -> String {
    crate::ir::serialize_module(&PioModule::new(value)).unwrap()
}

fn unit(s: &SolveResponse, id: usize) -> GenDispatch {
    *s.dispatch.iter().flatten().find(|g| g.gen == id).unwrap()
}

fn injection(s: &SolveResponse, bus: usize) -> &BusInjection {
    s.injections
        .iter()
        .flatten()
        .find(|i| i.bus == bus)
        .unwrap()
}

fn append(n: &mut BalancedNetwork, row: usize, p: f64, q: f64, lo: f64, hi: f64) {
    let mut g = n.generators()[row].clone();
    g.uid = None;
    (g.pg, g.qg, g.qmin, g.qmax) = (p, q, lo, hi);
    n.generators_mut().push(g);
}

#[test]
fn public_case9_dispatch_balances_terminal_flows_loads_and_bus_shunts() {
    let caps = formulation_caps()
        .into_iter()
        .find(|entry| entry.formulation == Problem::AcPf)
        .unwrap();
    assert!(caps.available && caps.blocks.iter().any(|block| block == "dispatch"));
    let mut n = parse_matpower(CASE9).unwrap();
    n.shunts_mut().push(powerio::Shunt::new(BusId(1), 3., 7.));
    n.loads_mut().push(powerio::Load::new(BusId(3), 5., 9.));
    // A normalized copy has per-unit input powers but the same units on output.
    for net in [&n, &n.to_normalized().unwrap()] {
        let out = solve(net);
        let s = &out.response;
        assert_eq!(out.q_limits, Some(vec![]));
        assert_eq!(s.dispatch.as_ref().unwrap().len(), 3);
        close(unit(s, 2).pg, 163.);
        close(unit(s, 3).pg, 85.);
        for v in s.vm.iter().flatten() {
            let mut p = 0.;
            let mut q = 0.;
            for g in s.dispatch.iter().flatten().filter(|g| g.bus == Some(v.bus)) {
                p += g.pg;
                q += g.qg.unwrap();
            }
            for load in n.loads().iter().filter(|l| l.bus.0 == v.bus) {
                p -= load.p;
                q -= load.q;
            }
            close(p, injection(s, v.bus).p);
            close(q, injection(s, v.bus).q);
            for shunt in n.shunts().iter().filter(|sh| sh.bus.0 == v.bus) {
                p -= shunt.g * v.value.powi(2);
                q += shunt.b * v.value.powi(2);
            }
            for f in s.flows.iter().flatten() {
                let line = &n.branches()[f.branch - 1];
                if line.from.0 == v.bus {
                    p -= f.pf;
                    q -= f.qf.unwrap();
                } else if line.to.0 == v.bus {
                    p -= f.pt.unwrap();
                    q -= f.qt.unwrap();
                }
            }
            close(p, 0.);
            close(q, 0.);
        }
    }
}

#[test]
fn each_slack_covers_its_island_and_only_the_first_unit_adjusts_p() {
    let mut n = parse_matpower(CASE_ISLANDS).unwrap();
    append(&mut n, 0, 11., 0., -300., 300.);
    append(&mut n, 1, 17., 0., -300., 300.);
    let mut idle = n.generators()[0].clone();
    idle.in_service = false;
    idle.pg = 1000.;
    idle.uid = None;
    n.generators_mut().insert(0, idle);
    let s = solve(&n).response;
    let ids: Vec<_> = s
        .dispatch
        .iter()
        .flatten()
        .map(|g| (g.gen, g.bus.unwrap()))
        .collect();
    assert_eq!(ids, [(2, 1), (3, 6), (4, 1), (5, 6)]);
    for (bus, first, other, scheduled) in [(1, 2, 4, 11.), (6, 3, 5, 17.)] {
        let i = injection(&s, bus);
        close(unit(&s, first).pg, i.p - scheduled);
        close(unit(&s, other).pg, scheduled);
        close(unit(&s, first).qg.unwrap(), i.q / 2.);
        close(unit(&s, other).qg.unwrap(), i.q / 2.);
    }
}

#[test]
fn inferred_slack_needs_online_supply_and_survives_saving() {
    let mut n = parse_matpower(CASE3).unwrap();
    n.generators_mut()[0].in_service = false;
    n.buses_mut()[2].va = 17.;
    let mut specs = AcPfInstance::from_network(n.clone())
        .unwrap()
        .specifications()
        .to_vec();
    specs[0] = AcBusSpecification::Reference { vm: 1.023, va: 2. };
    let typed = AcPfInstance::new(n.clone(), specs).unwrap();
    let external = solve_ac_pf_with_settings(&typed, &request())
        .unwrap()
        .response;
    close(external.vm.as_ref().unwrap()[0].value, 1.023);
    close(external.va.as_ref().unwrap()[0].value, 2.0_f64.to_radians());
    close(unit(&external, 2).pg, 60.);
    assert_eq!(external.dispatch.unwrap().len(), 1);
    assert!(external.diagnostics.is_empty());

    for kind in [BusType::Ref, BusType::Pq] {
        n.buses_mut()[0].kind = kind;
        let input = module(PioValue::BalancedNetwork(n.clone()));
        let out: SolveOutput =
            serde_json::from_str(&solve_module_json(&input, r#"{"formulation":"acpf"}"#).unwrap())
                .unwrap();
        let study = Study::new(&input, Problem::AcPf).unwrap();
        let saved = Study::new(&study.save_instance_module().unwrap(), Problem::AcPf).unwrap();
        saved.save_instance_module().unwrap();
        for s in [&out.response, study.solution(), saved.solution()] {
            let [d] = s.diagnostics.as_slice() else {
                panic!("{:?}", s.diagnostics)
            };
            assert_eq!(d.code, "island_reference_designated");
            assert_eq!(d.buses, [3]);
            close(injection(s, 1).p, 0.);
            close(injection(s, 1).q, 0.);
            close(s.va.as_ref().unwrap()[2].value, 0.);
            assert_eq!(s.dispatch.as_ref().unwrap().len(), 1);
            let g = unit(s, 2);
            assert_eq!(g.bus, Some(3));
            assert!(g.pg > 90.);
            let flows = &s.flows.as_ref().unwrap()[1..];
            close(g.pg, flows.iter().map(|f| f.pt.unwrap()).sum());
            close(g.qg.unwrap(), flows.iter().map(|f| f.qt.unwrap()).sum());
        }
    }
}

#[test]
fn uneven_ranges_share_the_same_fraction_and_fixed_units_keep_q() {
    let mut n = parse_matpower(CASE3).unwrap();
    let pv = &mut n.generators_mut()[1];
    (pv.pg, pv.qmin, pv.qmax) = (40., -20., 40.);
    append(&mut n, 1, 10., 0., -25., 95.);
    append(&mut n, 1, 7., 0., 3., 3.);
    append(&mut n, 1, 3., -4., -300., 300.);
    n.generators_mut()[4].voltage_regulation_on = false;
    let out = solve(&n);
    assert_eq!(out.q_limits, Some(vec![]));
    let s = out.response;
    let q = injection(&s, 3).q;
    let t = (q + 46.) / 180.;
    for (id, p, expected) in [
        (2, 40., -20. + 60. * t),
        (3, 10., -25. + 120. * t),
        (4, 7., 3.),
        (5, 3., -4.),
    ] {
        let g = unit(&s, id);
        close(g.pg, p);
        close(g.qg.unwrap(), expected);
    }
}

#[test]
fn switched_bus_uses_the_same_bounds_for_dispatch_and_the_limit_test() {
    let mut n = parse_matpower(CASE3QLIM).unwrap();
    append(&mut n, 1, 0., 0., -50., 5.);
    append(&mut n, 1, 0., -3., -1000., 1000.);
    n.generators_mut()[3].voltage_regulation_on = false;
    let out = solve(&n);
    let limits = out.q_limits.unwrap();
    assert_eq!(limits.len(), 1);
    let limit = limits[0];
    assert_eq!(limit.side, AcPfQLimitSide::Upper);
    assert_eq!(limit.bus, 2);
    close(limit.qg_mvar, 3.);
    close(limit.vm_set_pu, 1.05);
    assert!(limit.vm_pu < limit.vm_set_pu);
    let s = out.response;
    close(limit.vm_pu, s.vm.as_ref().unwrap()[1].value);
    close(injection(&s, 2).q + 10., 3.);
    for (id, q) in [(2, 1.), (3, 5.), (4, -3.)] {
        close(unit(&s, id).qg.unwrap(), q);
    }
}

#[test]
fn equal_limits_retain_the_direction_of_the_switch() {
    for (vg, direction) in [(0.90, AcPfQLimitSide::Lower), (1.05, AcPfQLimitSide::Upper)] {
        let mut n = parse_matpower(CASE3QLIM).unwrap();
        let g = &mut n.generators_mut()[1];
        (g.vg, g.qmin, g.qmax) = (vg, 5., 5.);
        append(&mut n, 1, 0., 0., -2., -2.);
        let out = solve(&n);
        let limits = out.q_limits.unwrap();
        assert_eq!(limits.len(), 1);
        assert_eq!(limits[0].side, direction);
        close(limits[0].qg_mvar, 3.);
        close(unit(&out.response, 2).qg.unwrap(), 5.);
        close(unit(&out.response, 3).qg.unwrap(), -2.);
    }
}

#[test]
fn a_reverted_pv_bus_disappears_or_reports_its_new_side() {
    // Bus 2 starts high enough that bus 3 would have to absorb more than
    // 15 MVAr. Releasing bus 2 lets bus 3 return to PV in the next round.
    let mut n = parse_matpower(CASE3).unwrap();
    n.buses_mut()[1].kind = BusType::Pv;
    append(&mut n, 1, 0., 0., -100., 1.);
    n.generators_mut()[2].bus = BusId(2);
    n.generators_mut()[2].vg = 1.08;
    n.generators_mut()[1].qmin = -15.;
    let instance = AcPfInstance::from_network(n.clone()).unwrap();
    let mut req = request();
    let opts = req.ac_options.get_or_insert_default();
    opts.max_q_rounds = 2;
    opts.restarts = 0;
    assert_eq!(
        solve_ac_pf_with_settings(&instance, &req).unwrap_err().code,
        ErrorCode::NotConverged
    );
    let out = solve(&n);
    let limits = out.q_limits.unwrap();
    assert_eq!(limits.len(), 1, "{limits:?}");
    assert_eq!(limits[0].bus, 2);
    assert!(unit(&out.response, 2).qg.unwrap() > 1.);
    n.generators_mut()[1].qmax = 1.;
    let limits = solve(&n).q_limits.unwrap();
    assert_eq!(limits.len(), 2);
    assert!(limits.iter().all(|r| r.side == AcPfQLimitSide::Upper));
}

#[test]
fn pq_buses_keep_schedules_and_explicit_specifications_override_totals() {
    let mut n = parse_matpower(CASE3).unwrap();
    n.buses_mut()[2].kind = BusType::Pq;
    n.generators_mut()[1].qg = 12.;
    append(&mut n, 1, 10., -4., -40., 40.);
    let out = solve(&n);
    assert_eq!(out.q_limits, Some(vec![]));
    close(unit(&out.response, 2).qg.unwrap(), 12.);
    close(unit(&out.response, 3).qg.unwrap(), -4.);

    let mut specs = AcPfInstance::from_network(n.clone())
        .unwrap()
        .specifications()
        .to_vec();
    specs[2] = AcBusSpecification::Pq { p: 55., q: 15. };
    let instance = AcPfInstance::new(n, specs).unwrap();
    let s = solve_ac_pf_instance(&instance, &request().request).unwrap();
    close(unit(&s, 2).pg, 45.);
    close(unit(&s, 3).pg, 10.);
    close(unit(&s, 2).qg.unwrap(), 19.);
    close(unit(&s, 3).qg.unwrap(), -4.);
    close(injection(&s, 3).p, 55.);
    close(injection(&s, 3).q, 15.);
}

#[test]
fn explicit_boundaries_do_not_create_units_and_fixed_slack_units_share_the_residual() {
    let mut n = parse_matpower(CASE3).unwrap();
    let specs = AcPfInstance::from_network(n.clone())
        .unwrap()
        .specifications()
        .to_vec();
    n.generators_mut()[1].in_service = false;
    n.generators_mut()[0].qg = 8.;
    n.generators_mut()[0].voltage_regulation_on = false;
    append(&mut n, 0, 0., -2., -300., 300.);
    let instance = AcPfInstance::new(n, specs).unwrap();
    let out = solve_ac_pf_with_settings(&instance, &request()).unwrap();
    assert_eq!(out.q_limits, Some(vec![]));
    let s = out.response;
    assert_eq!(s.dispatch.as_ref().unwrap().len(), 2);
    let extra = (injection(&s, 1).q - 6.) / 2.;
    close(unit(&s, 1).qg.unwrap(), 8. + extra);
    close(unit(&s, 3).qg.unwrap(), -2. + extra);
    close(injection(&s, 3).p, 60.);
}

#[test]
fn dispatch_uses_solved_zip_demand_and_excludes_fixed_hvdc_transfers() {
    let mut n = parse_matpower(CASE3QLIM).unwrap();
    n.generators_mut()[0].vg = 1.03;
    let mut load = powerio::Load::new(BusId(1), 10., 5.);
    load.voltage_model = Some(crate::model::load_voltage::zip(
        [2., 3., 5.],
        [1., 2., 2.],
        None,
    ));
    n.loads_mut().push(load);
    let mut line = powerio::Hvdc::new(BusId(1), BusId(2));
    (line.pf, line.pt, line.qf, line.qt, line.loss0) = (5., 4.5, -3., 2., 0.5);
    n.hvdc_mut().push(line);
    for treatment in [
        powerio_tx::HvdcTreatment::FixedInjection,
        powerio_tx::HvdcTreatment::Ignore,
    ] {
        let instance = AcPfInstance::from_network_with_hvdc(n.clone(), treatment).unwrap();
        let out = solve_ac_pf_with_settings(&instance, &request()).unwrap();
        let s = out.response;
        let (factor, code) = if treatment == powerio_tx::HvdcTreatment::FixedInjection {
            (1., "BUILD.HVDC.FIXED_INJECTION")
        } else {
            (0., "BUILD.HVDC.IGNORED")
        };
        assert!(s.diagnostics.iter().any(|d| d.code == code));
        let v = 1.03;
        let i = injection(&s, 1);
        close(unit(&s, 1).pg, i.p + 2. + 3. * v + 5. * v * v + 5. * factor);
        close(
            unit(&s, 1).qg.unwrap(),
            i.q + 1. + 2. * v + 2. * v * v + 3. * factor,
        );
        close(unit(&s, 2).pg, 50.);
        close(unit(&s, 2).qg.unwrap(), 1.);
        close(injection(&s, 2).q, 1. - 10. + 2. * factor);
        close(out.q_limits.unwrap()[0].qg_mvar, 1.);
    }
}

#[test]
fn disconnected_hvdc_preserves_typed_pq_pv_reference_and_initial_point() {
    use powerio_tx::HvdcTreatment::{FixedInjection, Ignore};
    let mut raw = parse_matpower(CASE3).unwrap();
    let mut line = powerio::Hvdc::new(BusId(3), BusId(2));
    (line.pf, line.pt, line.qf, line.qt, line.loss0) = (9., 8.5, 4., 3., 0.5);
    raw.hvdc_mut().push(line);
    for mut n in [raw.clone(), raw.to_normalized().unwrap()] {
        for line in n.branches_mut() {
            line.in_service = line.from.0 != 2 && line.to.0 != 2;
        }
        let k = n.per_unit_base() / n.base_mva();
        for (treatment, pg, qg) in [(FixedInjection, 50., 7.), (Ignore, 41., 11.)] {
            let base = AcPfInstance::from_network_with_hvdc(n.clone(), treatment).unwrap();
            for boundary in [
                AcBusSpecification::Pv {
                    p: 41. * k,
                    vm: 1.021,
                },
                AcBusSpecification::Pq {
                    p: 41. * k,
                    q: 11. * k,
                },
            ] {
                let mut specs = base.specifications().to_vec();
                specs[0] = AcBusSpecification::Reference { vm: 1.012, va: 0. };
                specs[2] = boundary;
                let point = powerio_prob::BalancedOperatingPointBuilder::for_point(n.clone())
                    .bus_voltage_magnitudes(vec![1., 1., 0.97])
                    .bus_voltage_angles(vec![0., 0., 0.012])
                    .build_point()
                    .unwrap();
                let pf = AcPfInstance::new_with_hvdc(n.clone(), specs, treatment)
                    .unwrap()
                    .with_initial_point(point);
                let model = crate::model::AcNetwork::from_pf_instance(&pf).unwrap();
                close(model.vm_case[1], 0.97);
                close(model.va_case[1], 0.012);
                let study = Study::new(&module(PioValue::AcPfInstance(pf)), Problem::AcPf).unwrap();
                let saved =
                    Study::new(&study.save_instance_module().unwrap(), Problem::AcPf).unwrap();
                for s in [study.solution(), saved.solution()] {
                    let [d] = s.diagnostics.as_slice() else {
                        panic!("{:?}", s.diagnostics)
                    };
                    assert_eq!(d.code, "island_deenergized");
                    assert_eq!(d.buses, [2]);
                    close(d.unserved_mw.unwrap(), 90.);
                    let vm = s.vm.as_ref().unwrap();
                    close(vm[0].value, 1.012);
                    let g = unit(s, 2);
                    close(g.pg, pg);
                    close(injection(s, 3).p, pg);
                    close(injection(s, 3).q, g.qg.unwrap());
                    if matches!(boundary, AcBusSpecification::Pv { .. }) {
                        close(vm[1].value, 1.021);
                    } else {
                        close(g.qg.unwrap(), qg);
                    }
                }
            }
        }
    }
}

#[test]
fn slack_and_unenforced_pv_outputs_can_exceed_their_ranges_without_switching() {
    let mut n = parse_matpower(CASE3QLIM).unwrap();
    let first = &mut n.generators_mut()[0];
    (first.qmin, first.qmax) = (-2., -2.);
    append(&mut n, 0, 10., 0., 3., 3.);
    let instance = AcPfInstance::from_network(n).unwrap();
    for (enforce, tolerance) in [(false, 0.), (true, 1000.)] {
        let mut req = request();
        let opts = req.ac_options.get_or_insert_default();
        opts.enforce_q_limits = enforce;
        opts.q_limit_tolerance = tolerance;
        let out = solve_ac_pf_with_settings(&instance, &req).unwrap();
        assert_eq!(out.q_limits, Some(vec![]));
        let s = out.response;
        let extra = (injection(&s, 1).q - 1.) / 2.;
        close(unit(&s, 1).qg.unwrap(), -2. + extra);
        close(unit(&s, 3).qg.unwrap(), 3. + extra);
        let q = unit(&s, 2).qg.unwrap();
        close(q, injection(&s, 2).q + 10.);
        assert!(q > 1.);
    }
}

#[test]
fn unbounded_and_very_wide_ranges_produce_finite_outputs_and_invalid_bounds_fail() {
    for (lo, hi) in [
        (-1e30, 1e30),
        (-1e30, 2e30),
        (-f64::MAX, f64::MAX * 0.75),
        (0., 1e30),
        (-1e30, 100.),
        (f64::NEG_INFINITY, f64::INFINITY),
        (0., f64::INFINITY),
    ] {
        let mut n = parse_matpower(CASE3).unwrap();
        let first = &mut n.generators_mut()[1];
        (first.qmin, first.qmax) = (lo, hi);
        append(&mut n, 1, 0., 0., lo, hi);
        let s = solve(&n).response;
        for id in [2, 3] {
            close(unit(&s, id).qg.unwrap(), injection(&s, 3).q / 2.);
        }
    }
    let mut n = parse_matpower(CASE3).unwrap();
    n.generators_mut()[1].qmin = 400.;
    let instance = AcPfInstance::from_network(n).unwrap();
    let err = solve_ac_pf_with_settings(&instance, &request()).unwrap_err();
    assert_eq!(err.code, ErrorCode::InvalidInput);
    assert!(err.message.contains("generator 2"));
}

#[test]
fn opposing_ranges_keep_fixed_outputs_and_balance_in_reported_units() {
    for (a, b, c, d) in [
        (-1e30, 2e30, -40., 20.),
        (-1e30, 1e30, 0., 1e30),
        (-1e30, 2e30, 0., f64::INFINITY),
        (-f64::MAX, f64::MAX, 0., f64::INFINITY),
    ] {
        let mut n = parse_matpower(CASE3).unwrap();
        let first = &mut n.generators_mut()[1];
        (first.qmin, first.qmax) = (a, b);
        append(&mut n, 1, 0., 0., c, d);
        append(&mut n, 1, 0., 4., -90., 90.);
        n.generators_mut()[3].voltage_regulation_on = false;
        for vg in [1., 0.94] {
            for g in &mut n.generators_mut()[1..] {
                g.vg = vg;
            }
            let s = solve(&n).response;
            let (x, y) = (unit(&s, 2).qg.unwrap(), unit(&s, 3).qg.unwrap());
            assert!((a..=b).contains(&x) && (c..=d).contains(&y));
            close(unit(&s, 4).qg.unwrap(), 4.);
            close(x + y + 4., injection(&s, 3).q);
            if c == -40. {
                close(y, -20.);
            }
        }
    }
}

#[test]
fn an_unrepresentable_slack_total_fails_explicitly() {
    let mut n = parse_matpower(CASE3).unwrap();
    let first = &mut n.generators_mut()[0];
    (first.qmin, first.qmax) = (1e30, 1e30);
    append(&mut n, 0, 0., 0., -1e30, -1e30);
    let instance = AcPfInstance::from_network(n).unwrap();
    let error = solve_ac_pf_with_settings(&instance, &request()).unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidInput);
    assert!(error.message.contains("dispatch at bus 1"));
}

#[test]
fn identical_slack_ranges_can_extrapolate_far_past_an_endpoint() {
    for (lo, hi) in [(1e30, 2e30), (-2e30, -1e30)] {
        let mut n = parse_matpower(CASE3).unwrap();
        let first = &mut n.generators_mut()[0];
        (first.qmin, first.qmax) = (lo, hi);
        append(&mut n, 0, 0., 0., lo, hi);
        append(&mut n, 0, 0., 4., -100., 100.);
        n.generators_mut()[3].voltage_regulation_on = false;
        let s = solve(&n).response;
        for id in [1, 3] {
            close(unit(&s, id).qg.unwrap(), (injection(&s, 1).q - 4.) / 2.);
        }
        close(unit(&s, 4).qg.unwrap(), 4.);
    }
}

#[test]
fn reporting_is_optional_on_both_module_types_and_old_solutions_still_load() {
    let mut n = parse_matpower(CASE3QLIM).unwrap();
    n.buses_mut()[1].id = BusId(302);
    n.buses_mut()[1].uid = None;
    n.generators_mut()[1].bus = BusId(302);
    n.loads_mut().iter_mut().find(|l| l.bus.0 == 2).unwrap().bus = BusId(302);
    n.branches_mut()[0].to = BusId(302);
    n.branches_mut()[1].from = BusId(302);
    let instance = AcPfInstance::from_network(n.clone()).unwrap();
    for value in [
        PioValue::BalancedNetwork(n),
        PioValue::AcPfInstance(instance),
    ] {
        let input = module(value);
        let run = |req: Value| -> Value {
            serde_json::from_str(&solve_module_json(&input, &req.to_string()).unwrap()).unwrap()
        };
        let mut plain = run(json!({"formulation":"acpf"}));
        assert!(plain.get("q_limits").is_none());
        assert_eq!(
            plain,
            run(json!({"formulation":"acpf","report_q_limits":false}))
        );
        let mut reported = run(json!({"formulation":"acpf","report_q_limits":true}));
        let limits = reported
            .as_object_mut()
            .unwrap()
            .remove("q_limits")
            .unwrap();
        assert_eq!(limits[0]["side"], "upper");
        assert_eq!(limits[0]["bus"], 302);
        assert_eq!(limits[0]["qg_mvar"], 1.);
        assert_eq!(reported["dispatch"][1]["bus"], 302);
        assert_eq!(reported["dispatch"][1]["gen"], 2);
        assert_eq!(reported, plain);
        let disabled = run(json!({"formulation":"acpf","report_q_limits":true,
            "ac_options":{"enforce_q_limits":false}}));
        assert_eq!(disabled["q_limits"], json!([]));
        plain.as_object_mut().unwrap().remove("dispatch");
        let legacy: SolveOutput = serde_json::from_value(plain).unwrap();
        assert!(legacy.q_limits.is_none() && legacy.response.dispatch.is_none());
    }
}

#[test]
fn q_limit_request_is_a_strict_top_level_boolean_for_acpf_only() {
    let input = module(PioValue::BalancedNetwork(parse_matpower(CASE3).unwrap()));
    let err = |request: &str| solve_module_output_json(&input, request).unwrap_err().code;
    for extra in [
        r#""report_q_limits":"true""#,
        r#""report_q_limits":1"#,
        r#""report_q_limits":null"#,
        r#""report_q_limits":[]"#,
        r#""report_q_limits":{}"#,
        r#""report_q_limit":true"#,
        r#""report_q_limits":false,"report_q_limits":true"#,
        r#""ac_options":{"report_q_limits":true}"#,
    ] {
        let req = format!(r#"{{"formulation":"acpf",{extra}}}"#);
        assert_eq!(err(&req), ErrorCode::InvalidRequest, "{extra}");
    }
    for formulation in ["dcopf", "dcpf", "acopf", "socwr"] {
        let req = json!({"formulation":formulation,"report_q_limits":true});
        assert_eq!(err(&req.to_string()), ErrorCode::Unsupported);
    }
    let plain = ControlledRequest::from(request().request);
    assert!(serde_json::to_value(&plain)
        .unwrap()
        .get("report_q_limits")
        .is_none());
    assert_eq!(
        serde_json::to_value(request()).unwrap()["report_q_limits"],
        true
    );
}

#[test]
fn retained_study_dispatch_and_diagnostics_follow_committed_edits() {
    let n = parse_matpower(CASE3QLIM).unwrap();
    let input = module(PioValue::BalancedNetwork(n.clone()));
    let mut study = Study::new(&input, Problem::AcPf).unwrap();
    let p = unit(study.solution(), 1).pg;
    let committed = study
        .commit(&[NetworkEdit::AddLoad {
            bus: ElementKey::Id(1),
            p_mw: 12.,
        }])
        .unwrap();
    close(unit(&committed, 1).pg, p + 12.);
    assert!(study.solution_output().q_limits.is_none());
    assert_eq!(study.ac_pf_q_limits(), solve(&n).q_limits);
    assert!(Study::new(&input, Problem::DcOpf)
        .unwrap()
        .ac_pf_q_limits()
        .is_none());

    let mut n = parse_matpower(CASE3).unwrap();
    n.generators_mut()[1].qmax = 17.;
    let input = module(PioValue::BalancedNetwork(n));
    let mut study = Study::new(&input, Problem::AcPf).unwrap();
    assert_eq!(study.ac_pf_q_limits(), Some(vec![]));
    study
        .commit(&[NetworkEdit::AddLoad {
            bus: ElementKey::Id(2),
            p_mw: 100.,
        }])
        .unwrap();
    let limits = study.ac_pf_q_limits().unwrap();
    assert_eq!(limits.len(), 1);
    assert_eq!(limits[0].side, AcPfQLimitSide::Upper);
    close(limits[0].qg_mvar, 17.);
    study.replace_edits(&[]).unwrap();
    assert_eq!(study.ac_pf_q_limits(), Some(vec![]));
}
