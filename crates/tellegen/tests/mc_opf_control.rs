//! Progress, stopping and solver settings on the multiconductor OPF.
#![cfg(feature = "mc-opf")]

use powerio::{McAcOpfInstance, PioValue, Termination};
use serde_json::Value;
use std::sync::{atomic::AtomicBool, Arc, Mutex};
use std::time::Duration;
use tellegen::{
    mc_opf::*, solve_mc_ac_opf_instance, solve_mc_ac_opf_instance_cancellable,
    solve_mc_ac_opf_instance_controlled, Flow, McOpfOptions, SolveControl, SolveEvent,
    SolverSettings, StopReason,
};

#[path = "support/legacy_bmopf.rs"]
mod legacy_bmopf;

fn instance() -> Arc<McAcOpfInstance> {
    fixture(include_str!("data/mc_opf/components.json"), "ibr_four_leg")
}

fn fixture(bundle: &str, name: &str) -> Arc<McAcOpfInstance> {
    let cases: Value = serde_json::from_str(bundle).unwrap();
    let mut case = cases[name].clone();
    legacy_bmopf::current_load_tokens(&mut case);
    let module = powerio::parse_with_options(
        powerio::Source::from_memory("case.bmopf.json", serde_json::to_vec(&case).unwrap())
            .unwrap(),
        &powerio::ParseOptions::default()
            .format("bmopf-json")
            .unwrap(),
    )
    .unwrap();
    let PioValue::MulticonductorNetwork(net) = module.into_value() else {
        panic!("network")
    };
    Arc::new(McAcOpfInstance::from_network(net).unwrap())
}

fn controlled(
    control: SolveControl,
    settings: &SolverSettings,
) -> Result<McOpfOutcome, McOpfError> {
    solve_mc_ac_opf_instance_controlled(instance(), &McOpfOptions::default(), control, settings)
}

#[test]
fn all_attempts_share_one_iteration_count_and_budget() {
    let reference = solve_mc_ac_opf_instance(instance(), &McOpfOptions::default()).unwrap();
    assert!(reference.iterations > 2);
    // POUNCE can retry with another barrier strategy after reaching max_iter.
    for limit in [
        None,
        Some(1),
        Some(2),
        Some(14),
        Some(reference.iterations as u32 - 1),
        Some(reference.iterations as u32),
        Some(reference.iterations as u32 + 1),
    ] {
        let settings = SolverSettings {
            max_iterations: limit,
            ..Default::default()
        };
        let events = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&events);
        let control = SolveControl::new()
            .with_min_interval(Duration::ZERO)
            .with_observer(move |event| {
                seen.lock().unwrap().push(event.clone());
                Flow::Continue
            });
        let result = match controlled(control, &settings).unwrap() {
            McOpfOutcome::Solved(result) => {
                assert_eq!(result.iterations, reference.iterations);
                assert_eq!(result.solution.objective(), reference.solution.objective());
                *result
            }
            McOpfOutcome::Stopped(stop) => {
                assert_eq!(stop.reason, StopReason::IterationLimit);
                assert_eq!(stop.iterations, limit.unwrap() as usize);
                assert_eq!(stop.result.iterations, stop.iterations as i32);
                assert_eq!(
                    stop.result.solution.termination(),
                    &Termination::IterationLimit
                );
                // At the cap POUNCE can stop before re-anchoring its inequality
                // slacks. The last primal point must still match the reference.
                assert!(stop.result.iterations <= reference.iterations);
                if stop.result.iterations == reference.iterations {
                    assert_eq!(stop.result.terminals, reference.terminals);
                    assert_eq!(
                        stop.result.solution.objective(),
                        reference.solution.objective()
                    );
                    assert_eq!(stop.max_violation, reference.residuals.maximum());
                    assert!(stop.result.duals.is_none());
                }
                stop.result
            }
            _ => unreachable!(),
        };
        let budget = limit.unwrap_or(McOpfOptions::default().max_iterations);
        assert_eq!(result.options.max_iterations, budget);
        assert!(result.iterations as u32 <= budget);
        let events = events.lock().unwrap();
        assert!(matches!(&events[0], SolveEvent::Phase { label } if label == "base solve"));
        let iterations = events.iter().filter_map(|event| match event {
            SolveEvent::Iteration { iteration, .. } => Some(*iteration),
            _ => None,
        });
        assert!(iterations.eq(1..=result.iterations as usize), "{events:?}");
    }
}

#[test]
fn convergence_on_the_last_permitted_step_is_a_solved_outcome() {
    let case = fixture(include_str!("data/mc_opf/components.json"), "load_zip");
    let options = McOpfOptions::default();
    let reference = solve_mc_ac_opf_instance(Arc::clone(&case), &options).unwrap();
    let settings = SolverSettings {
        max_iterations: Some(reference.iterations as u32),
        ..Default::default()
    };
    let McOpfOutcome::Solved(result) =
        solve_mc_ac_opf_instance_controlled(case, &options, SolveControl::new(), &settings)
            .unwrap()
    else {
        panic!("expected convergence at the iteration limit")
    };
    assert_eq!(result.iterations, reference.iterations);
    assert_eq!(result.solution.termination(), &Termination::Converged);
    assert_eq!(result.solution.objective(), reference.solution.objective());
    assert_eq!(result.terminals, reference.terminals);
}

#[test]
fn an_observer_stop_keeps_the_last_point_without_duals() {
    let control = SolveControl::new()
        .with_min_interval(Duration::ZERO)
        .with_observer(|event| match event {
            SolveEvent::Iteration { iteration: 2, .. } => Flow::Stop,
            _ => Flow::Continue,
        });
    let McOpfOutcome::Stopped(stop) = controlled(control, &SolverSettings::default()).unwrap()
    else {
        panic!("expected an observer stop")
    };
    assert_eq!(stop.reason, StopReason::Requested);
    assert_eq!(stop.iterations, 2);
    assert!(stop.max_violation.is_finite());
    assert_eq!(stop.max_violation, stop.result.residuals.maximum());
    assert!(!stop.result.terminals.is_empty());
    assert!(stop.result.duals.is_none());
    assert_eq!(stop.result.solution.termination(), &Termination::Failed);
    assert!(stop
        .result
        .diagnostics
        .iter()
        .any(|d| d.code == "MC_OPF.STOPPED"));
    assert_eq!(stop.to_error().kind, McOpfErrorKind::Cancelled);
    assert!(stop.to_error().message.contains("after 2 iterations"));
}

#[test]
fn the_deadline_reports_the_last_point_when_available() {
    let settings = SolverSettings {
        time_limit_s: Some(0.5),
        ..Default::default()
    };
    let control = SolveControl::new().with_observer(|event| {
        if matches!(event, SolveEvent::Iteration { .. }) {
            std::thread::sleep(Duration::from_millis(600));
        }
        Flow::Continue
    });
    let McOpfOutcome::Stopped(stop) = controlled(control, &settings).unwrap() else {
        panic!("expected a timeout")
    };
    assert_eq!(stop.reason, StopReason::TimeLimit);
    assert_eq!(stop.to_error().kind, McOpfErrorKind::NumericalFailure);
    let expired = SolveControl::new().with_time_limit(Duration::ZERO);
    let error = controlled(expired, &settings).unwrap_err();
    assert_eq!(error.kind, McOpfErrorKind::NumericalFailure);
    assert!(error.message.contains("time limit after 0 iterations"));
}

#[test]
fn cancellation_before_a_point_and_uncontrolled_limits_remain_errors() {
    let options = {
        let mut options = McOpfOptions::default();
        options.max_iterations = 2;
        options
    };
    let flag = Arc::new(AtomicBool::new(true));
    let control = SolveControl::new().with_stop(flag.clone());
    let error = controlled(control, &SolverSettings::default()).unwrap_err();
    assert_eq!(error.kind, McOpfErrorKind::Cancelled);
    let error = solve_mc_ac_opf_instance_cancellable(instance(), &options, Some(flag)).unwrap_err();
    assert_eq!(error.kind, McOpfErrorKind::Cancelled);
    assert_eq!(error.message, "multiconductor OPF cancelled");
    let by_options = solve_mc_ac_opf_instance_controlled(
        instance(),
        &options,
        SolveControl::new(),
        &SolverSettings::default(),
    )
    .unwrap();
    let McOpfOutcome::Stopped(stop) = by_options else {
        panic!("expected the options' iteration limit")
    };
    assert_eq!(stop.reason, StopReason::IterationLimit);
    assert_eq!(stop.iterations, 2);
    let error = solve_mc_ac_opf_instance(instance(), &options).unwrap_err();
    assert_eq!(error.kind, McOpfErrorKind::NumericalFailure);
    assert_eq!(
        error.solver_status.as_deref(),
        Some("MaximumIterationsExceeded")
    );
}

#[test]
fn a_loose_voltage_bound_solve_requires_explicit_physical_acceptance() {
    let instance = fixture(include_str!("data/mc_opf/bounds.json"), "S1_vpos_max");
    let settings = SolverSettings {
        max_iterations: Some(75),
        tolerance: Some(1e-3),
        constraint_tolerance: Some(1e-3),
        acceptable_tolerance: Some(1e-3),
        ..Default::default()
    };
    let solve = |options| {
        solve_mc_ac_opf_instance_controlled(
            instance.clone(),
            options,
            SolveControl::new(),
            &settings,
        )
    };
    let defaults = McOpfOptions::default();
    let error = solve(&defaults).unwrap_err();
    assert_eq!(error.kind, McOpfErrorKind::PhysicalValidationFailure);
    assert!(error.residuals.unwrap().maximum() > defaults.acceptance_tolerance);

    let explicit = {
        let mut options = defaults.clone();
        options.acceptance_tolerance = 1e-3;
        options.collect_duals = true;
        options
    };
    let McOpfOutcome::Solved(result) = solve(&explicit).unwrap() else {
        panic!("expected the explicitly accepted point")
    };
    let copy = McOpfResult::from_module_json(&result.to_module_json().unwrap()).unwrap();
    assert_eq!(copy.options.max_iterations, 75);
    assert_eq!(
        copy.options.acceptance_tolerance,
        explicit.acceptance_tolerance
    );
    assert!(copy.residuals.maximum() <= copy.options.acceptance_tolerance);
    assert!(copy.duals.is_some());
}

#[test]
fn solver_tolerances_cannot_relax_physical_validation() {
    let loose = SolverSettings {
        tolerance: Some(1e-5),
        constraint_tolerance: Some(1e-5),
        acceptable_tolerance: Some(1e-4),
        ..Default::default()
    };
    let tight = solve_mc_ac_opf_instance(instance(), &McOpfOptions::default()).unwrap();
    let McOpfOutcome::Solved(result) = controlled(SolveControl::new(), &loose).unwrap() else {
        panic!("expected a solution")
    };
    assert!(result.iterations <= tight.iterations);
    assert!(result.residuals.maximum() <= result.options.acceptance_tolerance);
    let strict = {
        let mut options = McOpfOptions::default();
        options.acceptance_tolerance = 1e-30;
        options
    };
    let error =
        solve_mc_ac_opf_instance_controlled(instance(), &strict, SolveControl::new(), &loose)
            .unwrap_err();
    assert_eq!(error.kind, McOpfErrorKind::PhysicalValidationFailure);
}

#[test]
fn a_session_records_overrides_and_preserves_its_defaults_and_warm_start() {
    let defaults = {
        let mut options = McOpfOptions::default();
        options.max_iterations = 1;
        options.collect_duals = true;
        options
    };
    let mut session = McOpfSession::new((*instance()).clone(), defaults.clone()).unwrap();
    let settings = SolverSettings {
        max_iterations: Some(35),
        constraint_tolerance: Some(1e-5),
        ..Default::default()
    };
    let start = McOpfStart::Declared;
    let McOpfSessionOutcome::Solved(solved) = session
        .solve_controlled(start, SolveControl::new(), &settings)
        .unwrap()
    else {
        panic!("expected a solved point")
    };
    let result = &solved.result;
    assert!(result.iterations > 1 && result.iterations <= 35);
    let copy = McOpfResult::from_module_json(&result.to_module_json().unwrap()).unwrap();
    assert_eq!(copy.options, result.options);
    assert_eq!(copy.options.max_iterations, 35);
    assert_eq!(
        copy.options.acceptance_tolerance,
        defaults.acceptance_tolerance
    );
    assert!(copy.duals.is_some());
    assert_eq!(session.options(), &defaults);

    let invalid = SolverSettings {
        tolerance: Some(-1.0),
        ..settings.clone()
    };
    let error = controlled(SolveControl::new(), &invalid).unwrap_err();
    assert_eq!(error.kind, McOpfErrorKind::InvalidInput);
    assert_eq!(error.diagnostics[0].target.as_deref(), Some("/solver"));
    let error = session
        .solve_controlled(start, SolveControl::new(), &invalid)
        .unwrap_err();
    assert_eq!(error.kind, McOpfErrorKind::InvalidInput);
    assert_eq!(error.diagnostics[0].target.as_deref(), Some("/solver"));
    assert_eq!(session.solve_count(), 2);
    assert!(session.current_result().is_none());
    assert_eq!(session.last_accepted().unwrap().attempt, 1);

    let McOpfSessionOutcome::Stopped(stop) = session
        .solve_controlled(start, SolveControl::new(), &SolverSettings::default())
        .unwrap()
    else {
        panic!("expected a stop at the session's own limit")
    };
    assert_eq!(stop.reason, StopReason::IterationLimit);
    assert_eq!(stop.iterations, 1);
    assert_eq!(stop.result.options, defaults);
    assert!(stop.result.duals.is_none());
    assert!(session.current_result().is_none());
    assert_eq!(session.last_accepted().unwrap().attempt, 1);
    let warm = McOpfStart::LastAccepted;
    session
        .solve_controlled(warm, SolveControl::new(), &settings)
        .unwrap();
    assert_eq!(
        session.current_result().unwrap().start,
        McOpfStartUsed::PreviousPrimal
    );
}

#[test]
fn mc_opf_refuses_standalone_ac_opf_options() {
    for raw in [
        serde_json::json!({"accuracy": "standard"}),
        serde_json::json!({"accuracy": "tight"}),
        serde_json::json!({"recovery": true}),
        serde_json::json!({"recovery": false}),
        serde_json::json!({"print_level": 0}),
        serde_json::json!({"print_level": 5}),
        serde_json::json!({"threads": 1}),
        serde_json::json!({"pounce_options": {"bound_push": 0.01}}),
    ] {
        let settings: SolverSettings = serde_json::from_value(raw).unwrap();
        let error = controlled(SolveControl::new(), &settings).unwrap_err();
        assert_eq!(error.kind, McOpfErrorKind::InvalidInput);
        assert_eq!(error.diagnostics[0].target.as_deref(), Some("/solver"));
        assert!(error.diagnostics[0].message.contains("standalone AC OPF"));
    }
}
