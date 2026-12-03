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
    let cases: Value = serde_json::from_str(include_str!("data/mc_opf/components.json")).unwrap();
    let mut case = cases["ibr_four_leg"].clone();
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

fn solved(outcome: McOpfOutcome) -> McOpfResult {
    match outcome {
        McOpfOutcome::Solved(result) => *result,
        other => panic!("expected a solved outcome: {other:?}"),
    }
}

fn stop_of(outcome: McOpfOutcome) -> McOpfStopped {
    match outcome {
        McOpfOutcome::Stopped(stopped) => *stopped,
        other => panic!("expected a stopped outcome: {other:?}"),
    }
}

#[test]
fn a_controlled_solve_reports_phases_and_iterations_and_matches_the_old_one() {
    let events = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&events);
    let control = SolveControl::new()
        .with_min_interval(Duration::ZERO)
        .with_observer(move |event| {
            seen.lock().unwrap().push(event.clone());
            Flow::Continue
        });
    let result = solved(
        solve_mc_ac_opf_instance_controlled(
            instance(),
            &McOpfOptions::default(),
            control,
            &SolverSettings::default(),
        )
        .unwrap(),
    );
    let old = solve_mc_ac_opf_instance(instance(), &McOpfOptions::default()).unwrap();
    assert_eq!(result.iterations, old.iterations);
    assert_eq!(result.solution.objective(), old.solution.objective());
    let events = events.lock().unwrap();
    assert!(matches!(&events[0], SolveEvent::Phase { label } if label == "base solve"));
    let iterations: Vec<usize> = events
        .iter()
        .filter_map(|event| match event {
            SolveEvent::Iteration { iteration, .. } => Some(*iteration),
            _ => None,
        })
        .collect();
    assert!(iterations.len() > 2, "{events:?}");
    assert!(iterations.windows(2).all(|pair| pair[1] > pair[0]));
}

#[test]
fn an_observer_stop_keeps_the_last_point_and_the_old_entry_point_reports_a_cancel() {
    let control = SolveControl::new()
        .with_min_interval(Duration::ZERO)
        .with_observer(|event| match event {
            SolveEvent::Iteration { iteration, .. } if *iteration >= 2 => Flow::Stop,
            _ => Flow::Continue,
        });
    let stopped = stop_of(
        solve_mc_ac_opf_instance_controlled(
            instance(),
            &McOpfOptions::default(),
            control,
            &SolverSettings::default(),
        )
        .unwrap(),
    );
    assert_eq!(stopped.reason, StopReason::Requested);
    assert_eq!(stopped.iterations, 2);
    assert!(stopped.max_violation.is_finite());
    assert_eq!(stopped.max_violation, stopped.result.residuals.maximum());
    assert!(!stopped.result.terminals.is_empty());
    assert!(stopped.result.duals.is_none());
    assert_eq!(stopped.result.solution.termination(), &Termination::Failed);
    assert!(stopped
        .result
        .diagnostics
        .iter()
        .any(|d| d.code == "MC_OPF.STOPPED"));
    let error = stopped.to_error();
    assert_eq!(error.kind, McOpfErrorKind::Cancelled);
    assert!(
        error
            .message
            .starts_with("multiconductor OPF cancelled after 2 iterations"),
        "{error}"
    );

    // The old entry point keeps its error for a set flag.
    let error = solve_mc_ac_opf_instance_cancellable(
        instance(),
        &McOpfOptions::default(),
        Some(Arc::new(AtomicBool::new(true))),
    )
    .unwrap_err();
    assert_eq!(error.kind, McOpfErrorKind::Cancelled);
    assert_eq!(error.message, "multiconductor OPF cancelled");
}

#[test]
fn a_time_limit_stops_a_solve_that_outlives_it() {
    let settings = SolverSettings {
        time_limit_s: Some(0.5),
        ..SolverSettings::default()
    };
    // The observer holds the first iteration past the limit.
    let control = SolveControl::new().with_observer(|event| {
        if matches!(event, SolveEvent::Iteration { .. }) {
            std::thread::sleep(Duration::from_millis(600));
        }
        Flow::Continue
    });
    let stopped = stop_of(
        solve_mc_ac_opf_instance_controlled(
            instance(),
            &McOpfOptions::default(),
            control,
            &settings,
        )
        .unwrap(),
    );
    assert_eq!(stopped.reason, StopReason::TimeLimit);
    assert_eq!(stopped.to_error().kind, McOpfErrorKind::NumericalFailure);
}

#[test]
fn the_iteration_limit_stops_a_solve_and_the_old_entry_point_still_fails() {
    let settings = SolverSettings {
        max_iterations: Some(2),
        ..SolverSettings::default()
    };
    let stopped = stop_of(
        solve_mc_ac_opf_instance_controlled(
            instance(),
            &McOpfOptions::default(),
            SolveControl::new(),
            &settings,
        )
        .unwrap(),
    );
    assert_eq!(stopped.reason, StopReason::IterationLimit);
    // POUNCE's limit counts its main iterations; the report also counts
    // those of its restoration phase.
    assert!(stopped.iterations >= 2, "{}", stopped.iterations);
    assert_eq!(
        stopped.result.solution.termination(),
        &Termination::IterationLimit
    );

    // The options' own limit is the same stop for a controlled caller.
    let options = McOpfOptions {
        max_iterations: 2,
        ..McOpfOptions::default()
    };
    let by_options = stop_of(
        solve_mc_ac_opf_instance_controlled(
            instance(),
            &options,
            SolveControl::new(),
            &SolverSettings::default(),
        )
        .unwrap(),
    );
    assert_eq!(by_options.reason, StopReason::IterationLimit);

    // The old entry point keeps its numerical failure and solver status.
    let error = solve_mc_ac_opf_instance(instance(), &options).unwrap_err();
    assert_eq!(error.kind, McOpfErrorKind::NumericalFailure);
    assert_eq!(
        error.solver_status.as_deref(),
        Some("MaximumIterationsExceeded")
    );
}

#[test]
fn settings_are_checked_and_tolerances_reach_the_solver() {
    let error = solve_mc_ac_opf_instance_controlled(
        instance(),
        &McOpfOptions::default(),
        SolveControl::new(),
        &SolverSettings {
            tolerance: Some(-1.0),
            ..SolverSettings::default()
        },
    )
    .unwrap_err();
    assert_eq!(error.kind, McOpfErrorKind::InvalidInput);
    assert_eq!(error.diagnostics[0].target.as_deref(), Some("/solver"));

    let loose = SolverSettings {
        tolerance: Some(1e-5),
        constraint_tolerance: Some(1e-5),
        acceptable_tolerance: Some(1e-4),
        ..SolverSettings::default()
    };
    let tight = solve_mc_ac_opf_instance(instance(), &McOpfOptions::default()).unwrap();
    let result = solved(
        solve_mc_ac_opf_instance_controlled(
            instance(),
            &McOpfOptions::default(),
            SolveControl::new(),
            &loose,
        )
        .unwrap(),
    );
    assert!(result.iterations <= tight.iterations);
}

#[test]
fn a_session_keeps_its_accepted_result_when_a_controlled_solve_stops() {
    let mut session = McOpfSession::new((*instance()).clone(), McOpfOptions::default()).unwrap();
    let accepted = session.solve().unwrap().result.iterations;
    let outcome = session
        .solve_controlled(
            McOpfStart::Declared,
            SolveControl::new(),
            &SolverSettings {
                max_iterations: Some(1),
                ..SolverSettings::default()
            },
        )
        .unwrap();
    let McOpfSessionOutcome::Stopped(stopped) = outcome else {
        panic!("expected a stopped solve");
    };
    assert_eq!(stopped.reason, StopReason::IterationLimit);
    assert_eq!(session.last_accepted().unwrap().result.iterations, accepted);
    let outcome = session
        .solve_controlled(
            McOpfStart::LastAccepted,
            SolveControl::new(),
            &SolverSettings::default(),
        )
        .unwrap();
    assert!(matches!(outcome, McOpfSessionOutcome::Solved(_)));
}
