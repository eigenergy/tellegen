use super::*;
use powerio::{BalancedNetwork, BranchCharging, Source};
use powerio_prob::{
    AcOtsOptions, BranchCurrentLimit, BranchSelection, BranchSwitchingCost, CurrentLimitPolicy,
};

fn network() -> BalancedNetwork {
    let raw = include_bytes!("../../tests/data/dc_variants/case3_variants.m");
    let module = powerio::parse(Source::from_memory("case3.m", raw.as_slice()).unwrap()).unwrap();
    crate::ir::balanced_module(module).unwrap().value().clone()
}

fn instance(net: BalancedNetwork, options: AcOtsOptions) -> Arc<AcOtsInstance> {
    let base = AcOpfInstance::from_network(net).unwrap();
    Arc::new(
        AcOtsInstance::new(base, options)
            .unwrap()
            .with_switching_objective(),
    )
}

#[test]
fn line_ends_match_directional_derivatives_of_the_nonlinear_pi_model() {
    let mut net = network();
    net.shunts_mut()
        .push(powerio::Shunt::new(powerio::BusId(2), 1.3, -2.1));
    net.branches_mut()[0].charging = Some(BranchCharging::new(0.002, 0.013, 0.003, 0.024));
    let mut options = AcOtsOptions::default();
    options.max_switched = Some(0);
    let ots = instance(net, options);
    let plan = solve_ots(ots.clone(), OtsModel::Lacots, 1)
        .unwrap()
        .best
        .unwrap();
    let d = plan.dispatch;
    let (fixed, _) = ots.fix_topology(&plan.closed).unwrap();
    let p = build_ac_opf_preparation(&fixed, &Default::default()).unwrap();
    let n = p.n_buses;
    let at = |step: f64| {
        let v: Vec<_> = d
            .vm_pu
            .as_ref()
            .unwrap()
            .iter()
            .map(|vm| 1.0 + step * (vm - 1.0))
            .collect();
        let a: Vec<_> = d.va_rad.iter().map(|a| step * a).collect();
        p.branches.calc_branch_flows(&v, &a)
    };
    let h = 1e-4;
    let (base, plus, minus) = (at(0.0), at(h), at(-h));
    assert!(base.pf[0].abs() > 0.01 && base.qf[0].abs() > 0.01);
    for (affine, flat, plus, minus) in [
        (&d.p_from_pu, base.pf, plus.pf, minus.pf),
        (d.q_from_pu.as_ref().unwrap(), base.qf, plus.qf, minus.qf),
        (&d.p_to_pu, base.pt, plus.pt, minus.pt),
        (d.q_to_pu.as_ref().unwrap(), base.qt, plus.qt, minus.qt),
    ] {
        for e in 0..p.n_branches() {
            assert!((affine[e] - flat[e] - (plus[e] - minus[e]) / (2.0 * h)).abs() < 1e-8);
        }
    }
    let vm = d.vm_pu.unwrap();
    let mut active = powerio_matrix::calc_bus_totals(n, &p.generators.bus_of_gen, &d.pg_pu);
    let mut reactive =
        powerio_matrix::calc_bus_totals(n, &p.generators.bus_of_gen, &d.qg_pu.unwrap());
    let (qf, qt) = (d.q_from_pu.unwrap(), d.q_to_pu.unwrap());
    for e in 0..p.n_branches() {
        let (f, t) = (p.branches.from_bus[e], p.branches.to_bus[e]);
        active[f] -= d.p_from_pu[e];
        active[t] -= d.p_to_pu[e];
        reactive[f] -= qf[e];
        reactive[t] -= qt[e];
        assert!(d.p_from_pu[e].hypot(qf[e]) <= p.branches.s_max[e] + 1e-7);
        assert!(d.p_to_pu[e].hypot(qt[e]) <= p.branches.s_max[e] + 1e-7);
    }
    for b in 0..n {
        let squared = 2.0 * vm[b] - 1.0;
        assert!((active[b] - p.buses.p_d[b] - p.buses.g_s[b] * squared).abs() < 1e-7);
        assert!((reactive[b] - p.buses.q_d[b] + p.buses.b_s[b] * squared).abs() < 1e-7);
    }
}

#[test]
fn switched_plans_restore_to_the_same_ac_problem_as_the_reference() {
    let mut options = AcOtsOptions::default();
    options.max_switched = Some(1);
    let ots = instance(network(), options);
    let ac = solve_ots(ots.clone(), OtsModel::Acots, 4).unwrap();
    assert!(ac.exhausted);
    let reference = ac.best.unwrap();
    assert_eq!(reference.closed, [false, true, true]);
    assert!((reference.objective - 641.00212).abs() < 1e-3);
    for model in [OtsModel::Dcots, OtsModel::Lacots] {
        let search = solve_ots(ots.clone(), model, 4).unwrap();
        assert!(search.exhausted);
        assert_eq!(search.solved + search.infeasible, 4);
        let plan = search.best.unwrap();
        assert_eq!(plan.closed, reference.closed);
        assert!((plan.objective - 622.0).abs() < 1e-4);
        let r = restore_ac(ots.clone(), &plan).unwrap();
        assert_eq!(r.solution.branch_closed(), plan.closed);
        assert_eq!(r.solution.branches_switched(), 1);
        assert!((r.solution.objective() - reference.objective).abs() < 1e-4);
        assert!(r.initial_p_mismatch_mw > 1.0);
        assert!(r.redispatch_l1_mw > 1.0);
        assert!(r.solution.residuals().max_active_power_mismatch.unwrap() < 1e-5);
        assert!(r.solution.residuals().max_reactive_power_mismatch.unwrap() < 1e-5);
    }
    let capped = solve_ots(ots, OtsModel::Lacots, 1).unwrap();
    assert!(!capped.exhausted && capped.best.unwrap().closed.iter().all(|s| *s));
}

#[test]
fn initial_open_lines_can_close_and_switching_cost_is_counted_once() {
    let mut net = network();
    net.branches_mut()[1].in_service = false;
    let id = AcOtsInstance::from_network(net.clone()).unwrap().branches()[1]
        .id
        .clone();
    let mut opts = AcOtsOptions::default();
    opts.switchable = BranchSelection::Only(vec![id.clone()]);
    opts.max_open = Some(0);
    opts.switching_costs
        .push(BranchSwitchingCost::new(id, 17.0, 43.0));
    let ots = instance(net, opts);
    let base = solve_ots(
        instance(network(), AcOtsOptions::default()),
        OtsModel::Lacots,
        1,
    )
    .unwrap()
    .best
    .unwrap();
    let search = solve_ots(ots.clone(), OtsModel::Lacots, 2).unwrap();
    assert!(search.exhausted);
    assert_eq!(search.policy_rejected, 1);
    let plan = search.best.unwrap();
    assert_eq!(plan.closed, [true; 3]);
    assert!((plan.objective - base.objective - 43.0).abs() < 1e-6);
    let r = restore_ac(ots, &plan).unwrap();
    assert!((r.solution.objective() - r.solution.ac_solution().objective() - 43.0).abs() < 1e-8);
}

#[test]
fn reactive_inadequacy_survives_dc_planning_and_fails_ac_restoration() {
    let mut net = network();
    for g in net.generators_mut() {
        g.qmax = 0.0;
        g.qmin = 0.0;
    }
    let mut opts = AcOtsOptions::default();
    opts.switchable = BranchSelection::None;
    let ots = instance(net, opts);
    let dc = solve_ots(ots.clone(), OtsModel::Dcots, 1)
        .unwrap()
        .best
        .unwrap();
    let lac = solve_ots(ots.clone(), OtsModel::Lacots, 1).unwrap();
    assert!(lac.best.is_none());
    assert_eq!(lac.infeasible, 1);
    assert!(restore_ac(ots, &dc)
        .unwrap_err()
        .contains("AC restoration failed"));
}

#[test]
fn a_zero_mva_limit_applies_to_ac_search_and_restoration() {
    let mut net = crate::model::parse_matpower(crate::model::CASE3).unwrap();
    net.branches_mut()[1].rate_a = 0.0;
    let mut options = AcOtsOptions::default();
    options.switchable = BranchSelection::None;
    let ots = instance(net, options);
    let plan = solve_ots(ots.clone(), OtsModel::Dcots, 1)
        .unwrap()
        .best
        .unwrap();
    let restored = restore_ac(ots.clone(), &plan).unwrap();
    let direct = solve_ots(ots, OtsModel::Acots, 1).unwrap().best.unwrap();
    for d in [restored.dispatch, direct.dispatch] {
        assert!(d.p_from_pu[1].hypot(d.q_from_pu.unwrap()[1]) < 1e-6);
        assert!(d.p_to_pu[1].hypot(d.q_to_pu.unwrap()[1]) < 1e-6);
    }
}

fn current_limited(limit: f64) -> Arc<AcOtsInstance> {
    let net = network();
    let id = AcOtsInstance::from_network(net.clone()).unwrap().branches()[1]
        .id
        .clone();
    let mut opts = AcOtsOptions::default();
    opts.current_limits = CurrentLimitPolicy::Stated;
    opts.stated_current_limits
        .push(BranchCurrentLimit::new(id, None, Some(limit)));
    opts.switchable = BranchSelection::None;
    instance(net, opts)
}

#[test]
fn current_rating_remains_active_during_ac_redispatch() {
    let ots = current_limited(0.12);
    let lac = solve_ots(ots.clone(), OtsModel::Lacots, 1)
        .unwrap()
        .best
        .unwrap();
    let r = restore_ac(ots, &lac).unwrap();
    let ac = r.solution.ac_solution();
    let s = ac.branch_to_active_flows()[1].hypot(ac.branch_to_reactive_flows()[1]);
    assert!((s / (100.0 * ac.bus_voltage_magnitudes()[2]) - 0.12).abs() < 1e-5);
}

#[test]
fn loose_solver_tolerances_cannot_relax_terminal_limits() {
    let ots = current_limited(1e-6);
    let settings = SolverSettings {
        constraint_tolerance: Some(1e-3),
        ..SolverSettings::default()
    };
    let ac = solve_ots_controlled(
        ots.clone(),
        OtsModel::Acots,
        1,
        SolveControl::new(),
        &settings,
    )
    .unwrap()
    .search;
    assert!(ac.best.is_none());
    assert_eq!(ac.failed, 1);
    assert!(ac.first_failure.unwrap().contains("terminal power"));
    let plan = solve_ots(ots.clone(), OtsModel::Dcots, 1)
        .unwrap()
        .best
        .unwrap();
    let error = restore_ac_controlled(ots, &plan, SolveControl::new(), &settings).unwrap_err();
    assert!(error.contains("terminal power"), "{error}");
}

fn one_switch() -> Arc<AcOtsInstance> {
    let mut options = AcOtsOptions::default();
    options.max_switched = Some(1);
    instance(network(), options)
}

fn recording() -> (SolveControl, Arc<std::sync::Mutex<Vec<SolveEvent>>>) {
    let events = Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = Arc::clone(&events);
    let control = SolveControl::new()
        .with_min_interval(std::time::Duration::ZERO)
        .with_observer(move |event| {
            seen.lock().unwrap().push(event.clone());
            crate::Flow::Continue
        });
    (control, events)
}

fn search(
    model: OtsModel,
    control: SolveControl,
    settings: &SolverSettings,
) -> ControlledOtsSearch {
    let result = solve_ots_controlled(one_switch(), model, 4, control, settings).unwrap();
    let search = &result.search;
    let classified = search.solved + search.failed + search.infeasible + search.policy_rejected;
    assert_eq!(search.visited, classified);
    let mut report = serde_json::to_value(search).unwrap();
    if let Some(reason) = result.stopped {
        report["stopped"] = serde_json::json!(reason);
    }
    assert_eq!(serde_json::to_value(&result).unwrap(), report);
    result
}

#[test]
fn a_controlled_search_reports_each_topology_and_its_ac_iterations() {
    for model in [OtsModel::Acots, OtsModel::Lacots] {
        let (control, events) = recording();
        let result = search(model, control, &SolverSettings::default());
        let old: OtsSearch = solve_ots(one_switch(), model, 4).unwrap();
        assert!(result.search.exhausted && result.stopped.is_none());
        assert_eq!(result.search.best.unwrap().closed, old.best.unwrap().closed);
        let events = events.lock().unwrap();
        let mut phases = Vec::new();
        let mut elapsed = Vec::new();
        for event in events.iter() {
            match event {
                SolveEvent::Phase { label } => phases.push(label.as_str()),
                SolveEvent::Iteration { elapsed_s, .. } => elapsed.push(*elapsed_s),
                _ => panic!("unexpected event {event:?}"),
            }
        }
        for k in 1..=4 {
            assert!(phases.contains(&format!("topology {k}").as_str()));
            if model == OtsModel::Acots {
                assert!(phases.contains(&format!("topology {k}: base solve").as_str()));
            }
        }
        assert_eq!(elapsed.is_empty(), model == OtsModel::Lacots);
        assert!(elapsed.is_sorted());
    }
}

#[test]
fn a_requested_stop_returns_the_incumbent() {
    for (model, phase) in [
        (OtsModel::Acots, "topology 2: base solve"),
        (OtsModel::Acots, "topology 2"),
        (OtsModel::Lacots, "topology 2"),
        (OtsModel::Dcots, "topology 2"),
    ] {
        let control = SolveControl::new().with_observer(move |event| match event {
            SolveEvent::Phase { label } if label == phase => crate::Flow::Stop,
            _ => crate::Flow::Continue,
        });
        let result = search(model, control, &SolverSettings::default());
        assert_eq!(result.stopped, Some(StopReason::Requested));
        assert!(!result.search.exhausted);
        assert_eq!((result.search.visited, result.search.solved), (1, 1));
        assert!(result.search.best.unwrap().closed.iter().all(|c| *c));
    }
}

#[test]
fn a_flag_set_before_or_at_the_only_linear_topology_prevents_dispatch() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let ots = current_limited(0.12);
    let settings = SolverSettings::default();
    for already_set in [true, false] {
        let flag = Arc::new(AtomicBool::new(already_set));
        let control = SolveControl::new()
            .with_stop(flag.clone())
            .with_observer(move |_| {
                assert!(!already_set);
                flag.store(true, Ordering::Relaxed);
                crate::Flow::Continue
            });
        let result =
            solve_ots_controlled(ots.clone(), OtsModel::Dcots, 1, control, &settings).unwrap();
        assert_eq!(result.stopped, Some(StopReason::Requested));
        assert_eq!(result.search.visited, 0);
        assert!(!result.search.exhausted && result.search.best.is_none());
    }
}

#[test]
fn a_deadline_during_a_phase_skips_that_dispatch() {
    let settings = SolverSettings {
        time_limit_s: Some(0.3),
        ..Default::default()
    };
    let control = SolveControl::new().with_observer(|event| {
        if matches!(event, SolveEvent::Phase { label } if label == "topology 1") {
            std::thread::sleep(std::time::Duration::from_millis(400));
        }
        crate::Flow::Continue
    });
    let result = search(OtsModel::Acots, control, &settings);
    assert_eq!(result.stopped, Some(StopReason::TimeLimit));
    assert!(!result.search.exhausted);
    assert_eq!(result.search.visited, 0);
    assert!(result.search.first_failure.is_none());
}

#[test]
fn the_deadline_stops_the_search_and_iterations_limit_each_dispatch() {
    let settings = SolverSettings {
        time_limit_s: Some(1e-12),
        ..Default::default()
    };
    let result = search(OtsModel::Acots, SolveControl::new(), &settings);
    assert_eq!(result.stopped, Some(StopReason::TimeLimit));
    assert!(!result.search.exhausted && result.search.visited == 0);
    let mut settings = SolverSettings {
        max_iterations: Some(1),
        ..Default::default()
    };
    let result = search(OtsModel::Acots, SolveControl::new(), &settings);
    assert!(result.search.exhausted && result.stopped.is_none());
    assert_eq!((result.search.visited, result.search.failed), (4, 4));
    assert!(result.search.best.is_none());
    assert!(result
        .search
        .first_failure
        .unwrap()
        .contains("budget of 1 iterations"));
    settings.max_iterations = Some(0);
    let control = SolveControl::new();
    assert!(solve_ots_controlled(one_switch(), OtsModel::Acots, 4, control, &settings).is_err());
}

#[test]
fn a_stopped_restoration_skips_the_cold_retry() {
    let ots = one_switch();
    let plan = solve_ots(ots.clone(), OtsModel::Lacots, 4)
        .unwrap()
        .best
        .unwrap();
    let old = restore_ac(ots.clone(), &plan).unwrap();
    let settings = SolverSettings::default();
    let (control, events) = recording();
    let RestoreOutcome::Restored(restored) =
        restore_ac_controlled(ots.clone(), &plan, control, &settings).unwrap()
    else {
        panic!("the plan restores")
    };
    assert!((restored.solution.objective() - old.solution.objective()).abs() < 1e-8);
    assert!(events.lock().unwrap().iter().any(|event| matches!(
        event, SolveEvent::Phase { label } if label == "restoration from the candidate: base solve"
    )));
    let stop = SolveControl::new().with_observer(|event| match event {
        SolveEvent::Phase { label } if label.starts_with("restoration from the case") => {
            panic!("cold retry after cancellation")
        }
        SolveEvent::Iteration { .. } => crate::Flow::Stop,
        _ => crate::Flow::Continue,
    });
    let outcome = restore_ac_controlled(ots.clone(), &plan, stop, &settings).unwrap();
    assert!(matches!(
        outcome,
        RestoreOutcome::Stopped {
            reason: StopReason::Requested
        }
    ));
    let limited = SolverSettings {
        max_iterations: Some(1),
        ..settings
    };
    let error = restore_ac_controlled(ots, &plan, SolveControl::new(), &limited).unwrap_err();
    assert!(error.contains("AC restoration failed"), "{error}");
}

#[test]
fn switching_refuses_standalone_ac_opf_options_before_dispatch() {
    let ots = one_switch();
    let plan = solve_ots(ots.clone(), OtsModel::Dcots, 1)
        .unwrap()
        .best
        .unwrap();
    let settings = SolverSettings {
        recovery: Some(true),
        ..Default::default()
    };
    for model in [OtsModel::Dcots, OtsModel::Lacots, OtsModel::Acots] {
        let error = solve_ots_controlled(ots.clone(), model, 1, SolveControl::new(), &settings)
            .unwrap_err();
        assert!(error.contains("solver.recovery"), "{error}");
    }
    let error = restore_ac_controlled(ots, &plan, SolveControl::new(), &settings).unwrap_err();
    assert!(error.contains("solver.recovery"), "{error}");
}
