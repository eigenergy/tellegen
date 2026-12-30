use super::*;
use powerio::PioModule;
use powerio_dist::{
    Configuration, DistBus, DistGenerator, DistIbr, DistLine, DistLineCode, DistLoad,
    IbrPrimeMover, IbrTopology, MulticonductorNetwork, VoltageSource,
};

fn phase() -> Vec<String> {
    vec!["a".into()]
}

fn feeder() -> MulticonductorNetwork {
    let mut net = MulticonductorNetwork::named("harbor");
    net.buses_mut().push(DistBus::new("quay", phase()));
    let mut inland = DistBus::new("inland", phase());
    inland.v_min = Some(205.0);
    inland.v_max = Some(248.0);
    net.buses_mut().push(inland);
    net.sources_mut().push(VoltageSource::new(
        "shore",
        "quay",
        phase(),
        vec![230.0],
        vec![0.0],
    ));
    net.line_codes_mut().push(DistLineCode::new(
        "wire",
        vec![vec![0.48]],
        vec![vec![0.12]],
    ));
    let mut line = DistLine::new("pier", "quay", "inland", phase(), phase(), "wire", 1.0);
    line.i_max = Some(vec![14.0]);
    line.s_max = Some(vec![3000.0]);
    net.lines_mut().push(line);
    net.loads_mut().push(DistLoad::new(
        "pump",
        "inland",
        phase(),
        Configuration::Wye,
        vec![2200.0],
        vec![450.0],
    ));
    let mut local = DistGenerator::new(
        "roof",
        "inland",
        phase(),
        Configuration::Wye,
        vec![340.0],
        vec![0.0],
    );
    local.p_min = Some(vec![0.0]);
    local.p_max = Some(vec![1450.0]);
    local.q_min = Some(vec![-350.0]);
    local.q_max = Some(vec![350.0]);
    local.s_max = Some(vec![1500.0]);
    net.generators_mut().push(local);
    net
}

fn instance() -> McAcOpfInstance {
    McAcOpfInstance::from_network(feeder()).unwrap()
}

fn request() -> Dispatch {
    Dispatch {
        controls: vec![DispatchBounds {
            target: ChannelId {
                kind: DeviceKind::Generator,
                device: "roof".into(),
                channel: 0,
            },
            active_w: [75.0, 1100.0],
            reactive_var: [0.0, 0.0],
        }],
        ..Dispatch::default()
    }
}

#[test]
fn controls_are_opt_in_and_explicit_zero_stays_fixed() {
    let source = instance();
    let fixed = DispatchPlan::new(&source, &Dispatch::default()).unwrap();
    let g = &fixed.instance.network().generators()[0];
    assert_eq!(g.p_min, Some(vec![340.0]));
    assert_eq!(g.p_max, Some(vec![340.0]));
    let active = DispatchPlan::new(&source, &request()).unwrap();
    assert_eq!(active.objective, Objective::SourceImport);
    let g = &active.instance.network().generators()[0];
    assert_eq!(g.p_min, Some(vec![75.0]));
    assert_eq!(g.p_max, Some(vec![1100.0]));
    assert_eq!(g.q_min, Some(vec![0.0]));
    assert_eq!(g.q_max, Some(vec![0.0]));
    assert_eq!(g.s_max, Some(vec![1500.0]));
    assert_eq!(source.network().generators(), feeder().generators());
    assert_eq!(source.network().sources(), feeder().sources());
}

#[test]
fn bad_controls_cannot_expand_physical_capability() {
    let source = instance();
    for active in [[0.0, 1451.0], [100.0, 0.0], [f64::NAN, 0.0], [-1.0, 0.0]] {
        let mut edits = request();
        edits.controls[0].active_w = active;
        assert!(DispatchPlan::new(&source, &edits).is_err());
    }
    let mut repeated = request();
    repeated.controls.push(repeated.controls[0].clone());
    assert!(DispatchPlan::new(&source, &repeated).is_err());
    let mut stale = request();
    stale.controls[0].target.channel = 1;
    assert!(DispatchPlan::new(&source, &stale).is_err());
    let mut constraints = source.constraints().clone();
    constraints.generator_capability = powerio_prob::ConstraintSelection::None;
    assert!(DispatchPlan::new(&source.with_constraints(constraints), &request()).is_err());
}

#[test]
fn costs_and_typed_modules_round_trip() {
    let mut network = feeder();
    network.sources_mut()[0].energy_cost_rate = Some(vec![0.22]);
    let pf = powerio_prob::McAcPfInstance::from_network(network.clone()).unwrap();
    let opf = McAcOpfInstance::from_network(network.clone()).unwrap();
    for value in [
        PioValue::MulticonductorNetwork(network.clone()),
        PioValue::McAcPfInstance(pf),
        PioValue::McAcOpfInstance(opf),
    ] {
        let input = crate::ir::serialize_module(&PioModule::new(value)).unwrap();
        let model = instance_from_module(&input).unwrap();
        let plan = DispatchPlan::new(&model, &request()).unwrap();
        assert_eq!(plan.objective, Objective::DispatchCost);
        assert_eq!(
            plan.instance.network().sources()[0].energy_cost_rate,
            Some(vec![0.22])
        );
        let mut import = request();
        import.objective = Objective::SourceImport;
        let plan = DispatchPlan::new(&model, &import).unwrap();
        assert_eq!(
            plan.instance.network().sources()[0].energy_cost_rate,
            Some(vec![1.0])
        );
        assert_eq!(model.network().sources(), network.sources());
        assert_eq!(model.network().generators(), network.generators());
    }
    let mut cost = request();
    cost.objective = Objective::DispatchCost;
    assert!(DispatchPlan::new(&instance(), &cost).is_err());
}

#[test]
fn identical_names_across_device_kinds_keep_separate_limits() {
    let mut net = feeder();
    let mut inverter = DistIbr::new(
        "roof",
        "inland",
        phase(),
        IbrTopology::SinglePhase,
        IbrPrimeMover::Pv,
        vec![800.0],
    );
    inverter.p_avail = Some(610.0);
    net.ibrs_mut().push(inverter);
    let instance = McAcOpfInstance::from_network(net).unwrap();
    let mut edits = request();
    let mut pv = edits.controls[0].clone();
    pv.target.kind = DeviceKind::Inverter;
    pv.active_w = [0.0, 590.0];
    edits.controls.push(pv);
    let plan = DispatchPlan::new(&instance, &edits).unwrap();
    assert_eq!(plan.channels[1].baseline_w, 610.0);
    assert_eq!(plan.instance.network().ibrs()[0].p_max, Some(vec![590.0]));
    assert_eq!(
        plan.instance.network().generators()[0].p_max,
        Some(vec![1100.0])
    );
    edits.controls[1].active_w = [0.0, 620.0];
    assert!(DispatchPlan::new(&instance, &edits).is_err());
}

#[test]
fn fixed_setpoints_match_the_high_voltage_two_bus_root() {
    let source = instance();
    let model = DispatchPlan::new(&source, &request()).unwrap();
    let mut dispatch = model.baseline();
    for (p, q) in [(340., 0.), (875., 120.), (925., -40.)] {
        dispatch[0].active_w = p;
        dispatch[0].reactive_var = q;
        let point = model
            .ac_check(&dispatch, crate::SolveControl::new())
            .unwrap();
        assert_eq!(point.method, Method::PowerFlow);
        let (w, var) = (2200. - p, 450. - q);
        // Sending |E|² = |V|² + 2(RP+XQ) + |Z|²|S|²/|V|².
        let a = 230_f64.powi(2) - 2. * (0.48 * w + 0.12 * var);
        let b = (0.48_f64.powi(2) + 0.12_f64.powi(2)) * (w * w + var * var);
        let v = ((a + (a * a - 4. * b).sqrt()) / 2.).sqrt();
        let i = w.hypot(var) / v;
        let measured = point
            .nodes
            .iter()
            .find(|n| n.bus == "inland")
            .unwrap()
            .voltage_v;
        assert!((measured - v).abs() < 1e-6);
        let line = &point.conductors[0];
        assert!((line.from.current_a - i).abs() < 1e-6);
        assert!((line.to.p_w + w).abs() < 1e-5);
        assert!((line.to.q_var + var).abs() < 1e-5);
        assert!((point.source_kw * 1000. - w - 0.48 * i * i).abs() < 1e-5);
        assert!((point.line_losses_w.unwrap() - 0.48 * i * i).abs() < 1e-5);
        assert!(point.as_start(&source).unwrap().initial_point().is_some());
    }
}

#[test]
fn replay_rejects_incomplete_or_ambiguous_channels_and_pre_cancel() {
    let plan = DispatchPlan::new(&instance(), &request()).unwrap();
    let run = |rows: &[Injection]| plan.ac_check(rows, crate::SolveControl::new());
    assert!(run(&[]).is_err());
    let rows = plan.baseline();
    assert!(run(&[rows[0].clone(), rows[0].clone()]).is_err());
    let mut stale = rows.clone();
    stale[0].target.channel = 9;
    assert!(run(&stale).is_err());
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let error = plan
        .ac_check(&rows, crate::SolveControl::new().with_stop(stop))
        .unwrap_err();
    assert_eq!(error.code, crate::ErrorCode::Cancelled);
}

fn switched_plan() -> DispatchPlan {
    let mut net = feeder();
    net.buses_mut().push(DistBus::new("meter", phase()));
    net.loads_mut()[0].bus = "meter".into();
    net.switches_mut().push(powerio_dist::DistSwitch::new(
        "relay",
        "inland",
        "meter",
        phase(),
        phase(),
        false,
    ));
    let source = McAcOpfInstance::from_network(net).unwrap();
    DispatchPlan::new(&source, &request()).unwrap()
}

#[test]
fn closed_switch_replay_preserves_ideal_voltage_and_current() {
    let plan = switched_plan();
    let point = plan
        .ac_check(&plan.baseline(), crate::SolveControl::new())
        .unwrap();
    assert_eq!(point.method, Method::FixedIvr);
    let tie = point
        .conductors
        .iter()
        .find(|r| r.kind == Edge::Switch)
        .unwrap();
    assert!((tie.from.p_w - 2200.).abs() < 1e-3);
    assert!((tie.to.p_w + 2200.).abs() < 1e-3);
    assert!((tie.from.current_a - tie.to.current_a).abs() < 1e-6);
    let terminal = |name: &str| point.nodes.iter().find(|r| r.bus == name).unwrap();
    assert!((terminal("inland").voltage_v - terminal("meter").voltage_v).abs() < 1e-6);
}

fn split_feeder() -> MulticonductorNetwork {
    let mut net = feeder();
    let phases = vec!["a".into(), "b".into()];
    for b in net.buses_mut() {
        b.terminals = phases.clone();
    }
    let source = &mut net.sources_mut()[0];
    source.terminal_map = phases.clone();
    source.v_magnitude = vec![230., 230.];
    source.v_angle = vec![0., -std::f64::consts::TAU / 3.];
    net.line_codes_mut()[0] = DistLineCode::new(
        "wire",
        vec![vec![0.48, 0.08], vec![0.08, 0.57]],
        vec![vec![0.12, 0.04], vec![0.04, 0.18]],
    );
    let line = &mut net.lines_mut()[0];
    line.terminal_map_from = phases.clone();
    line.terminal_map_to = phases.clone();
    line.i_max = Some(vec![14., 14.]);
    line.s_max = Some(vec![3000., 3000.]);
    let g = &mut net.generators_mut()[0];
    g.terminal_map = phases;
    g.configuration = Configuration::Delta;
    let mut inv = DistIbr::new(
        "awning",
        "inland",
        vec!["b".into()],
        IbrTopology::SinglePhase,
        IbrPrimeMover::Pv,
        vec![500.],
    );
    inv.p_avail = Some(250.);
    net.ibrs_mut().push(inv);
    net
}

#[test]
fn delta_channel_and_grounded_inverter_preserve_signed_power() {
    let source = McAcOpfInstance::from_network(split_feeder()).unwrap();
    let plan = DispatchPlan::new(&source, &request()).unwrap();
    assert_eq!(plan.channels()[0].terminals, ["a", "b"]);
    assert_eq!(plan.channels()[1].terminals, ["b"]);
    let mut values = plan.baseline();
    values[1].reactive_var = -70.0;
    values.reverse();
    let point = plan.ac_check(&values, crate::SolveControl::new()).unwrap();
    let p = point.conductors.iter().map(|l| l.to.p_w).sum::<f64>();
    let q = point.conductors.iter().map(|l| l.to.q_var).sum::<f64>();
    assert!((p + 2200. - 340. - 250.).abs() < 1e-5);
    assert!((q + 450. + 70.).abs() < 1e-5);
}

#[test]
fn linear_import_flow_and_squared_voltage_have_a_closed_form() {
    use powerio_prob::LinDist3FlowReferenceProvenance;
    let model = DispatchPlan::new(&instance(), &request()).unwrap();
    let run = model
        .linear(&LinearOptions::default(), crate::SolveControl::new())
        .unwrap();
    assert_eq!(
        run.solution.instance().reference().provenance,
        LinDist3FlowReferenceProvenance::InitialPoint
    );
    assert!(run.baseline.is_ok());
    assert!(run.scaled_violation < 1e-8);
    assert!(run.row_multipliers().iter().all(|v| v.is_finite()));
    assert!((run.dispatch[0].active_w - 1100.).abs() < 1e-4);
    assert!(run.dispatch[0].reactive_var.abs() < 1e-4);
    assert!((run.estimate.source_kw - 1.1).abs() < 1e-6);
    assert!((run.solution.objective() - 1.1).abs() < 1e-6);
    let voltage = run
        .estimate
        .nodes
        .iter()
        .find(|n| n.bus == "inland")
        .unwrap();
    let expected = 230_f64.powi(2) - 2. * (0.48 * 1100. + 0.12 * 450.);
    assert!((voltage.voltage_v.powi(2) - expected).abs() < 1e-3);
    assert_eq!(voltage.angle_rad, None);
    let line = &run.estimate.conductors[0];
    assert!((line.from.p_w - 1100.).abs() < 1e-4);
    assert!((line.to.p_w + 1100.).abs() < 1e-4);
    let actual = run.checked.unwrap();
    assert!(actual.source_kw > 1.1);
    assert!(actual.source_kw < run.baseline.unwrap().source_kw);
    assert!(
        actual
            .nodes
            .iter()
            .find(|n| n.bus == "inland")
            .unwrap()
            .voltage_v
            < voltage.voltage_v
    );
}

#[test]
fn reference_and_direction_follow_the_request_and_original_line_order() {
    let mut net = feeder();
    let line = &mut net.lines_mut()[0];
    std::mem::swap(&mut line.bus_from, &mut line.bus_to);
    let source = McAcOpfInstance::from_network(net).unwrap();
    let model = DispatchPlan::new(&source, &request()).unwrap();
    let options = LinearOptions {
        preparation: powerio_prob::LinDist3FlowUnsupported::Reject,
        reference: LinearReference::SourcePropagated,
        ..Default::default()
    };
    let run = model.linear(&options, crate::SolveControl::new()).unwrap();
    assert_eq!(
        run.solution.instance().reference().provenance,
        powerio_prob::LinDist3FlowReferenceProvenance::SourcePropagated
    );
    let line = &run.estimate.conductors[0];
    assert_eq!(line.from.bus, "inland");
    assert!((line.from.p_w + 1100.).abs() < 1e-4);
    assert!((line.to.p_w - 1100.).abs() < 1e-4);
    assert_eq!(run.checked.unwrap().conductors[0].to.bus, "quay");
}

#[test]
fn transient_stops_and_bad_settings_never_become_accepted_points() {
    let model = DispatchPlan::new(&instance(), &request()).unwrap();
    let stop = crate::SolveControl::new().with_observer(|event| {
        if matches!(event, crate::SolveEvent::Iteration { .. }) {
            crate::Flow::Stop
        } else {
            crate::Flow::Continue
        }
    });
    assert_eq!(
        model
            .linear(&LinearOptions::default(), stop)
            .unwrap_err()
            .code,
        ErrorCode::Cancelled
    );
    for (options, code) in [
        (
            LinearOptions {
                tolerance: f64::NAN,
                ..Default::default()
            },
            ErrorCode::OutOfRange,
        ),
        (
            LinearOptions {
                max_iterations: 0,
                ..Default::default()
            },
            ErrorCode::OutOfRange,
        ),
        (
            LinearOptions {
                max_iterations: 1,
                ..Default::default()
            },
            ErrorCode::NotConverged,
        ),
        (
            LinearOptions {
                require_neutral_provenance: true,
                ..Default::default()
            },
            ErrorCode::Unsupported,
        ),
    ] {
        assert_eq!(
            model
                .linear(&options, crate::SolveControl::new())
                .unwrap_err()
                .code,
            code
        );
    }
}

#[test]
fn inverter_approximation_is_opt_in_and_preserves_source_identity() {
    let source = McAcOpfInstance::from_network(split_feeder()).unwrap();
    let model = DispatchPlan::new(&source, &request()).unwrap();
    assert!(model
        .linear(&LinearOptions::default(), crate::SolveControl::new())
        .is_err());
    let options = LinearOptions {
        preparation: powerio_prob::LinDist3FlowUnsupported::Approximate,
        ..Default::default()
    };
    let run = model.linear(&options, crate::SolveControl::new()).unwrap();
    let pv = run
        .dispatch
        .iter()
        .find(|r| r.target.kind == DeviceKind::Inverter)
        .unwrap();
    assert_eq!(pv.target.device, "awning");
    assert!((pv.active_w - 250.).abs() < 1e-4);
    assert!(run.checked.is_ok());
    assert!(!run.solution.instance().preparation().actions.is_empty());
}

#[test]
fn cost_and_import_choose_opposite_ends_of_the_allowed_range() {
    let mut net = feeder();
    net.generators_mut()[0].cost = Some(vec![0.27]);
    net.sources_mut()[0].energy_cost_rate = Some(vec![0.12]);
    let source = McAcOpfInstance::from_network(net).unwrap();
    let solve = |objective| {
        let request = Dispatch {
            objective,
            ..request()
        };
        let model = DispatchPlan::new(&source, &request).unwrap();
        model
            .linear(&LinearOptions::default(), crate::SolveControl::new())
            .unwrap()
    };
    let cost = solve(Objective::DispatchCost);
    assert!((cost.dispatch[0].active_w - 75.).abs() < 1e-4);
    assert!((cost.solution.objective() - (0.12 * 2.125 + 0.27 * 0.075)).abs() < 1e-6);
    assert!((solve(Objective::SourceImport).dispatch[0].active_w - 1100.).abs() < 1e-4);
}

#[test]
fn a_closed_switch_preserves_the_contact_identity_in_both_models() {
    let mut net = feeder();
    net.buses_mut().push(DistBus::new("meter", phase()));
    net.loads_mut()[0].bus = "meter".into();
    net.switches_mut().push(powerio_dist::DistSwitch::new(
        "relay.1",
        "inland",
        "meter",
        phase(),
        phase(),
        false,
    ));
    let source = McAcOpfInstance::from_network(net).unwrap();
    let plan = DispatchPlan::new(&source, &request()).unwrap();
    let study = plan
        .linear(&LinearOptions::default(), crate::SolveControl::new())
        .unwrap();
    for point in [&study.estimate, study.checked.as_ref().unwrap()] {
        let tie = point
            .conductors
            .iter()
            .find(|c| c.kind == Edge::Switch)
            .unwrap();
        assert_eq!(tie.device, "relay.1");
        assert!((tie.from.p_w - 2200.).abs() < 1e-3);
    }
}

#[test]
fn thermal_infeasibility_preserves_the_input_and_a_retry_can_solve() {
    let mut net = feeder();
    net.lines_mut()[0].s_max = Some(vec![250.0]);
    let limited = McAcOpfInstance::from_network(net).unwrap();
    let plan = DispatchPlan::new(&limited, &request()).unwrap();
    let answer = plan.linear(&LinearOptions::default(), crate::SolveControl::new());
    assert_eq!(answer.unwrap_err().code, ErrorCode::Infeasible);
    let mut constraints = limited.constraints().clone();
    constraints.conductor_limits = powerio_prob::ConstraintSelection::None;
    let relaxed = limited.clone().with_constraints(constraints);
    let retry = DispatchPlan::new(&relaxed, &request())
        .unwrap()
        .linear(&LinearOptions::default(), crate::SolveControl::new())
        .unwrap();
    assert!(retry.estimate.conductors[0].from.p_w > 250.0);
    assert_eq!(limited.network().lines()[0].s_max, Some(vec![250.0]));
}

#[test]
fn linear_bound_prices_match_symmetric_perturbations_and_fixed_sides_have_no_price() {
    let solve = |upper| {
        let mut input = request();
        input.controls[0].active_w[1] = upper;
        let plan = DispatchPlan::new(&instance(), &input).unwrap();
        plan.linear(&LinearOptions::default(), crate::SolveControl::new())
            .unwrap()
    };
    let a = solve(1100.).analyze().unwrap();
    let d = (solve(1100.5).solution.objective() - solve(1099.5).solution.objective()) / 1.;
    let active = a
        .device_bounds
        .iter()
        .find(|r| r.quantity == Quantity::ActiveW && r.side == Side::Upper)
        .unwrap();
    assert_eq!(active.state, LimitState::AtLimit);
    assert!((active.marginal.unwrap() - d).abs() < 1e-7);
    assert!((active.marginal.unwrap() + 0.001).abs() < 1e-7);
    assert!(a
        .device_bounds
        .iter()
        .filter(|r| r.quantity == Quantity::ReactiveVar)
        .all(|r| r.marginal.is_none()));
}

#[test]
fn a_lossless_estimate_can_hide_an_apparent_power_overload() {
    let mut net = feeder();
    net.lines_mut()[0].s_max = Some(vec![1100_f64.hypot(450.) + 1.]);
    net.buses_mut()[1].vn_max = Some(2.0);
    let source = McAcOpfInstance::from_network(net).unwrap();
    let solve = |model: &McAcOpfInstance| {
        let plan = DispatchPlan::new(model, &request()).unwrap();
        plan.linear(&LinearOptions::default(), crate::SolveControl::new())
            .unwrap()
            .analyze()
            .unwrap()
    };
    let analysis = solve(&source);
    assert_eq!(analysis.hidden_violations, 1);
    let line = analysis
        .network_limits
        .iter()
        .find(|l| l.hidden_violation)
        .unwrap();
    assert_eq!(line.quantity, Quantity::ApparentVa);
    assert_eq!(line.target.element, "pier");
    assert!(line.value < line.limit && line.checked.unwrap() > line.limit);
    assert_eq!(analysis.voltage_errors.len(), 2);
    assert_eq!(analysis.line_errors.len(), 1);
    assert!(analysis.max_voltage_error_v.unwrap() > 0.);
    assert!(analysis.max_current_error_a.unwrap() > 0.);
    assert!(analysis
        .findings
        .iter()
        .any(|f| f.group == FindingGroup::Unmodeled && f.code == "neutral_voltage"));
    let mut selection = source.constraints().clone();
    selection.conductor_limits = powerio_prob::ConstraintSelection::None;
    let monitored = solve(&source.with_constraints(selection));
    assert_eq!(monitored.hidden_violations, 0);
    assert!(monitored
        .network_limits
        .iter()
        .any(|l| l.state == LimitState::NotEnforced
            && l.checked_violation
            && l.marginal.is_none()));
}

#[test]
fn physical_current_price_accounts_for_both_rotated_cone_rows() {
    let solve = |amps| {
        let mut net = feeder();
        net.lines_mut()[0].i_max = Some(vec![amps]);
        net.generators_mut()[0].cost = Some(vec![0.30]);
        net.sources_mut()[0].energy_cost_rate = Some(vec![0.15]);
        let source = McAcOpfInstance::from_network(net).unwrap();
        DispatchPlan::new(&source, &request())
            .unwrap()
            .linear(&LinearOptions::default(), crate::SolveControl::new())
            .unwrap()
    };
    let a = solve(6.5).analyze().unwrap();
    let d = (solve(6.501).solution.objective() - solve(6.499).solution.objective()) / 0.002;
    let to = a
        .network_limits
        .iter()
        .find(|r| r.quantity == Quantity::CurrentA && r.target.location == Location::To)
        .unwrap();
    assert_eq!(to.state, LimitState::AtLimit);
    assert!(d < 0.);
    assert!((d - to.marginal.unwrap()).abs() < 2e-5);
}

#[test]
fn each_nonlinear_start_respects_dispatch_limits_and_replays_the_measured_ac_point() {
    let plan = DispatchPlan::new(&instance(), &request()).unwrap();
    for start in [
        NonlinearStart::Case,
        NonlinearStart::Baseline,
        NonlinearStart::Refine,
    ] {
        let options = NonlinearOptions {
            start,
            options: crate::McOpfOptions {
                collect_duals: true,
                ..Default::default()
            },
            ..Default::default()
        };
        let study = plan
            .nonlinear(&options, crate::SolveControl::new())
            .unwrap();
        assert_eq!(study.stopped, None);
        assert!((study.dispatch[0].active_w - 1100.).abs() < 1e-4);
        assert!((study.point.source_kw - 1.113106688).abs() < 1e-6);
        assert!((study.point.source_kw - study.result.solution.objective()).abs() < 1e-6);
        assert_eq!(
            study.result.solution.instance().initial_point().is_some(),
            start != NonlinearStart::Case
        );
        let pf = study.checked.unwrap();
        assert!((pf.source_kw - study.point.source_kw).abs() < 1e-6);
        assert!(study.result.duals.is_some());
    }
}

#[test]
fn a_stop_during_fixed_ivr_replay_ends_the_dispatch() {
    use crate::{Flow, SolveControl, SolveEvent, StopReason};
    let plan = switched_plan();
    for (phase, start) in [
        ("Baseline:", NonlinearStart::Case),
        ("AC check:", NonlinearStart::Case),
        ("Refine: AC check:", NonlinearStart::Refine),
        ("IVR:", NonlinearStart::Case),
    ] {
        let mut requested = false;
        let control = SolveControl::new().with_observer(move |event| {
            if !requested
                && matches!(event, SolveEvent::Phase { label } if label.starts_with(phase))
            {
                requested = true;
                return Flow::Stop;
            }
            Flow::Continue
        });
        let result = plan.nonlinear(
            &NonlinearOptions {
                start,
                ..Default::default()
            },
            control,
        );
        if phase == "IVR:" {
            let last = result.unwrap();
            assert_eq!(last.stopped, Some(StopReason::Requested));
            assert!(last.checked.is_err());
        } else {
            assert_eq!(result.unwrap_err().code, ErrorCode::Cancelled, "{phase}");
        }
    }
}

#[test]
fn solver_limits_leave_an_unpriced_nonlinear_iterate() {
    let plan = DispatchPlan::new(&instance(), &request()).unwrap();
    let options = NonlinearOptions {
        options: crate::McOpfOptions {
            collect_duals: true,
            ..Default::default()
        },
        solver: crate::SolverSettings {
            max_iterations: Some(1),
            ..Default::default()
        },
        ..Default::default()
    };
    let stopped = plan
        .nonlinear(&options, crate::SolveControl::new())
        .unwrap();
    assert_eq!(stopped.stopped, Some(crate::StopReason::IterationLimit));
    assert!(!stopped.point.nodes.is_empty());
    assert!(stopped.result.duals.is_none());
    assert!(stopped.checked.is_err());
    let unpriced = stopped.analyze().unwrap();
    assert!(unpriced
        .device_bounds
        .iter()
        .chain(&unpriced.network_limits)
        .all(|row| row.marginal.is_none() && row.checked.is_none()));
    let early = crate::SolveControl::new().with_time_limit(std::time::Duration::ZERO);
    assert_eq!(
        plan.nonlinear(&options, early).unwrap_err().code,
        ErrorCode::NotConverged
    );
    let cancelled = crate::SolveControl::new().with_stop(std::sync::Arc::new(
        std::sync::atomic::AtomicBool::new(true),
    ));
    assert_eq!(
        plan.nonlinear(&options, cancelled).unwrap_err().code,
        ErrorCode::Cancelled
    );
}

#[test]
fn return_current_uses_the_mapped_neutral_and_the_phasor_sum() {
    let mut net = split_feeder();
    net.ibrs_mut().clear();
    let bus = &mut net.buses_mut()[1];
    bus.terminals.insert(0, "n".into());
    bus.grounded.push("n".into());
    let mut g = DistGenerator::new(
        "roof",
        "inland",
        vec!["n".into(), "a".into(), "b".into()],
        Configuration::Wye,
        vec![250., 750.],
        vec![0., 0.],
    );
    g.i_max = Some(vec![3., 10., 12.]);
    net.generators_mut()[0] = g;
    let source = McAcOpfInstance::from_network(net).unwrap();
    let plan = DispatchPlan::new(&source, &Dispatch::default()).unwrap();
    let study = plan
        .nonlinear(&NonlinearOptions::default(), crate::SolveControl::new())
        .unwrap();
    let device = study
        .result
        .devices
        .iter()
        .find(|d| d.identity == "roof")
        .unwrap();
    let [x, y] = device.coil_current_a[0];
    let [u, v] = device.coil_current_a[1];
    let expected = (x + u).hypot(y + v);
    assert!(expected < 3. && u.hypot(v) > 3.);
    let analysis = study.analyze().unwrap();
    let neutral = analysis
        .device_bounds
        .iter()
        .find(|b| b.target.location == Location::Terminal)
        .unwrap();
    assert_eq!(neutral.target.terminals, ["n"]);
    assert_eq!(neutral.target.channel, 0);
    assert!((neutral.value - expected).abs() < 1e-7);
    assert!((neutral.checked.unwrap() - expected).abs() < 1e-5);
    assert!(!neutral.checked_violation);
    assert_eq!(plan.channels()[0].rating_a, Some(10.));
    assert_eq!(plan.channels()[1].rating_a, Some(12.));
}

#[test]
fn return_current_price_tracks_the_tighter_two_wire_limit() {
    let solve = |cap| {
        let mut net = feeder();
        net.generators_mut().clear();
        let bus = &mut net.buses_mut()[1];
        bus.terminals.push("n".into());
        bus.grounded.push("n".into());
        let mut inv = DistIbr::new(
            "roof",
            "inland",
            vec!["a".into(), "n".into()],
            IbrTopology::SinglePhase,
            IbrPrimeMover::Pv,
            vec![1500.],
        );
        inv.p_avail = Some(1400.);
        inv.i_max = Some(vec![6., cap]);
        net.ibrs_mut().push(inv);
        let source = McAcOpfInstance::from_network(net).unwrap();
        let mut input = request();
        input.controls[0].target.kind = DeviceKind::Inverter;
        input.controls[0].active_w = [0., 1400.];
        let plan = DispatchPlan::new(&source, &input).unwrap();
        let mut options = NonlinearOptions::default();
        options.options.collect_duals = true;
        let study = plan
            .nonlinear(&options, crate::SolveControl::new())
            .unwrap();
        (study, plan.channels()[0].rating_a)
    };
    let (study, rating) = solve(3.);
    let analysis = study.analyze().unwrap();
    let row = analysis
        .device_bounds
        .iter()
        .find(|b| b.quantity == Quantity::CurrentA)
        .unwrap();
    let cost = |cap| solve(cap).0.result.solution.objective();
    let slope = (cost(3.001) - cost(2.999)) / 0.002;
    assert!(slope < -0.2);
    assert!((row.marginal.unwrap() - slope).abs() < 1e-5);
    assert_eq!(row.state, LimitState::AtLimit);
    assert_eq!(rating, Some(3.));
}

#[test]
fn ivr_bound_price_is_a_conditional_physical_derivative() {
    let solve = |upper| {
        let mut input = request();
        input.controls[0].active_w[1] = upper;
        let plan = DispatchPlan::new(&instance(), &input).unwrap();
        let mut options = NonlinearOptions::default();
        options.options.collect_duals = true;
        plan.nonlinear(&options, crate::SolveControl::new())
            .unwrap()
    };
    let study = solve(1100.);
    let analysis = study.analyze().unwrap();
    let d = solve(1100.5).result.solution.objective() - solve(1099.5).result.solution.objective();
    let active = analysis
        .device_bounds
        .iter()
        .find(|r| r.quantity == Quantity::ActiveW && r.side == Side::Upper)
        .unwrap();
    assert_eq!(active.state, LimitState::AtLimit);
    assert!((active.marginal.unwrap() - d).abs() < 1e-7);
    assert!(active.marginal.unwrap() < -0.001);
    assert!(analysis
        .device_bounds
        .iter()
        .filter(|r| r.quantity == Quantity::ReactiveVar)
        .all(|r| r.marginal.is_none()));
    assert!(analysis.max_voltage_error_v.unwrap() < 1e-5);
    assert!(analysis.max_current_error_a.unwrap() < 1e-5);
}

#[test]
fn both_solvers_understand_typed_conductor_selectors() {
    use powerio_prob::ConstraintSelection;
    let mut net = feeder();
    net.lines_mut()[0].s_max = Some(vec![250.]);
    let mut source = McAcOpfInstance::from_network(net).unwrap();
    let mut selected = source.constraints().clone();
    selected.conductor_limits = ConstraintSelection::Only(vec!["line:pier".into()]);
    source = source.with_constraints(selected.clone());
    let limited = DispatchPlan::new(&source, &request()).unwrap();
    assert_eq!(
        limited
            .linear(&LinearOptions::default(), crate::SolveControl::new())
            .unwrap_err()
            .code,
        ErrorCode::Infeasible
    );
    let attempt = limited.nonlinear(&NonlinearOptions::default(), crate::SolveControl::new());
    assert!(attempt.map_or(true, |s| s.stopped.is_some()));
    selected.conductor_limits = ConstraintSelection::None;
    let relaxed = DispatchPlan::new(&source.with_constraints(selected), &request()).unwrap();
    let solved = relaxed
        .nonlinear(&NonlinearOptions::default(), crate::SolveControl::new())
        .unwrap();
    assert_eq!(solved.stopped, None);
    let analysis = solved.analyze().unwrap();
    let overload = analysis
        .network_limits
        .iter()
        .find(|r| r.quantity == Quantity::ApparentVa)
        .unwrap();
    assert_eq!(overload.state, LimitState::NotEnforced);
    assert!(
        overload.checked_violation && !overload.hidden_violation && overload.marginal.is_none()
    );
}

fn module_json() -> String {
    crate::ir::serialize_module(&PioModule::new(PioValue::MulticonductorNetwork(feeder()))).unwrap()
}

fn report(request: serde_json::Value) -> serde_json::Value {
    let wire = run_module_json(
        &module_json(),
        &request.to_string(),
        crate::SolveControl::new(),
    )
    .unwrap();
    serde_json::from_str(&wire).unwrap()
}

#[test]
fn inspection_and_both_dispatch_reports_have_the_same_channel_keys() {
    use serde_json::json;
    let inventory = report(json!({"calculation":"inspect"}));
    assert_eq!(inventory["default_objective"], "source_import");
    assert_eq!(inventory["channels"][0]["active_w"], json!([0., 1450.]));
    for (calc, options) in [
        ("mc_linear_opf", json!({})),
        (
            "mc_ac_opf",
            json!({"start":"refine","options":{"collect_duals":true}}),
        ),
    ] {
        let result = report(json!({"calculation":calc,"dispatch":request(),"options":options}));
        assert_eq!(result["calculation"], calc);
        assert_eq!(
            result["setpoints"][0]["target"],
            inventory["channels"][0]["target"]
        );
        assert_eq!(result["setpoints"][0]["bounds_w"], json!([75., 1100.]));
        assert_eq!(result["setpoints"][0]["baseline_w"], 340.);
        assert_eq!(result["checked"]["method"], "power_flow");
        assert_eq!(result["baseline"]["method"], "power_flow");
        assert!(result["analysis"]["max_current_error_a"].is_number());
        assert_eq!(result["analysis"]["hidden_violations"], 0);
        assert!(result["max_residual"].as_f64().unwrap() < 1e-6);
        assert!(result["stop_reason"].is_null());
        assert!(result["objective_value"].is_number());
        if calc == "mc_linear_opf" {
            assert_eq!(result["reference"], "baseline");
            assert_eq!(result["status"], "linear_estimate");
            assert_eq!(result["point"]["method"], "lin_dist3_flow");
            assert!(result["point"]["line_losses_w"].is_null());
        } else {
            assert_eq!(result["start"], "refine");
            assert_eq!(result["marginal_status"], "conditional");
            assert_eq!(result["status"], "nonlinear_solution");
            assert_eq!(result["point"]["method"], "ivr");
        }
    }
}

#[test]
fn the_nonlinear_report_lists_the_zone_bases_of_its_coordinates() {
    use serde_json::json;
    let solve = |options: serde_json::Value| {
        report(
            json!({"calculation":"mc_ac_opf","dispatch":request(),"options":{"options":options}}),
        )
    };
    let global = solve(json!({}));
    assert_eq!(global["scaling_zones"], json!([]));
    let zonal = solve(json!({"scaling":{"zonal_ampacity":{}}}));
    let zones = zonal["scaling_zones"].as_array().unwrap();
    assert!(!zones.is_empty());
    assert!(zones[0]["voltage_base_v"].as_f64().unwrap() > 0.0);
    assert!(zones[0]["power_rule"].is_string());
    assert_eq!(zones[0]["weakly_based"], json!(false));
    let (a, b) = (
        zonal["objective_value"].as_f64().unwrap(),
        global["objective_value"].as_f64().unwrap(),
    );
    assert!((a - b).abs() <= 1e-6 * b.abs().max(1.0), "{a} != {b}");
    let linear = report(json!({"calculation":"mc_linear_opf","dispatch":request()}));
    assert_eq!(linear["scaling_zones"], json!([]));
}

#[test]
fn a_dispatch_request_can_switch_off_the_inner_refinement() {
    use serde_json::json;
    let body = |options: serde_json::Value| json!({"calculation":"mc_ac_opf","dispatch":request(),"options":{"options":options}});
    let solve = |options: serde_json::Value| {
        let super::report::Request::McAcOpf {
            dispatch, options, ..
        } = serde_json::from_value(body(options)).unwrap()
        else {
            panic!("nonlinear request")
        };
        DispatchPlan::new(&instance(), &dispatch)
            .unwrap()
            .nonlinear(&options, crate::SolveControl::new())
            .unwrap()
            .result
    };
    // The options the solve ran with, not only the ones that were read.
    assert!(solve(json!({})).options.inner_refinement);
    assert!(
        !solve(json!({"inner_refinement":false}))
            .options
            .inner_refinement
    );

    let on = report(body(json!({})));
    let off = report(body(json!({"inner_refinement":false})));
    assert_eq!(off["status"], "nonlinear_solution");
    let (a, b) = (
        off["objective_value"].as_f64().unwrap(),
        on["objective_value"].as_f64().unwrap(),
    );
    assert!((a - b).abs() <= 1e-9 * b.abs().max(1.0), "{a} != {b}");
    let error = run_module_json(
        &module_json(),
        &body(json!({"inner_refinment":false})).to_string(),
        crate::SolveControl::new(),
    )
    .unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidRequest);
}

#[test]
fn report_distinguishes_a_stopped_iterate_and_rejects_unknown_settings() {
    use serde_json::json;
    let result = report(
        json!({"calculation":"mc_ac_opf","dispatch":request(),"options":{"solver":{"max_iterations":1}}}),
    );
    assert_eq!(result["status"], "stopped");
    assert_eq!(result["stop_reason"], "iteration_limit");
    assert!(result["marginal_status"].is_null());
    assert!(result["objective_value"].is_null());
    assert!(result["checked"].is_null());
    assert!(result["check_error"]["message"].is_string());
    assert!(result["point"]["nodes"].as_array().unwrap().len() >= 2);
    for request in [
        json!({"calculation":"inspect","dispatch":{}}),
        json!({"calculation":"mc_ac_opf","options":{"reference":"auto"}}),
        json!({"calculation":"mc_linear_opf","options":{"solver":{"max_iterations":1}}}),
        json!({"calculation":"mc_linear_opf","dispatch":{"control":[]}}),
        json!({"calculation":"acopf"}),
    ] {
        let error = run_module_json(
            &module_json(),
            &request.to_string(),
            crate::SolveControl::new(),
        )
        .unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidRequest);
    }
    let refused = json!({"calculation":"mc_ac_opf","options":{"solver":{"threads":1}}});
    let error = run_module_json(
        &module_json(),
        &refused.to_string(),
        crate::SolveControl::new(),
    )
    .unwrap_err();
    assert_eq!(error.code, ErrorCode::Unsupported);
}

#[test]
fn cancelled_before_parsing_or_during_preparation() {
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let control = crate::SolveControl::new().with_stop(stop);
    assert_eq!(
        run_module_json("", "", control).unwrap_err().code,
        ErrorCode::Cancelled
    );
    let control = crate::SolveControl::new().with_observer(|_| crate::Flow::Stop);
    let error = run_module_json(
        &module_json(),
        r#"{"calculation":"mc_linear_opf"}"#,
        control,
    )
    .unwrap_err();
    assert_eq!(error.code, ErrorCode::Cancelled);
}

#[test]
fn scope_is_explicit_and_recorded_exclusions_are_revalidated() {
    use crate::mc_pf::energized;
    use serde_json::json;
    let mut net = feeder();
    net.buses_mut().push(DistBus::new("islet", phase()));
    let mut local = net.generators()[0].clone();
    local.name = "offshore".into();
    local.bus = "islet".into();
    net.generators_mut().push(local);
    let module = PioModule::new(PioValue::MulticonductorNetwork(net.clone()));
    let raw = crate::ir::serialize_module(&module).unwrap();
    let call = |text: &str, body: serde_json::Value| {
        let wire = run_module_json(text, &body.to_string(), crate::SolveControl::new())?;
        Ok::<_, EngineError>(serde_json::from_str::<serde_json::Value>(&wire).unwrap())
    };
    let inspection = call(&raw, json!({"calculation":"inspect"})).unwrap();
    assert_eq!(inspection["channels"].as_array().unwrap().len(), 1);
    assert_eq!(inspection["selection_required"], true);
    assert_eq!(inspection["scope"]["excluded_bus_count"], 1);
    assert_eq!(inspection["scope"]["excluded_equipment_count"], 1);
    assert!(instance_from_module(&raw).is_err());
    for name in ["mc_linear_opf", "mc_ac_opf"] {
        let mut body = json!({"calculation":name,"dispatch":request()});
        assert!(call(&raw, body.clone())
            .unwrap_err()
            .message
            .contains("energized_only"));
        body["energized_only"] = true.into();
        let solved = call(&raw, body).unwrap();
        assert_eq!(solved["scope"], inspection["scope"]);
        assert_eq!(solved["point"]["nodes"].as_array().unwrap().len(), 2);
    }
    let mut saved = module.clone();
    let islands = energized::mc_unpowered_islands(&net).unwrap();
    saved
        .insert_extension(energized::EXTENSION, json!(islands))
        .unwrap();
    let selected = crate::ir::serialize_module(&saved).unwrap();
    assert_eq!(
        instance_from_module(&selected)
            .unwrap()
            .network()
            .buses()
            .len(),
        2
    );
    net.buses_mut().push(DistBus::new("breakwater", phase()));
    let mut stale = PioModule::new(PioValue::MulticonductorNetwork(net));
    stale
        .insert_extension(energized::EXTENSION, json!(islands))
        .unwrap();
    let wire = crate::ir::serialize_module(&stale).unwrap();
    assert!(instance_from_module(&wire)
        .unwrap_err()
        .message
        .contains("topology"));
}
