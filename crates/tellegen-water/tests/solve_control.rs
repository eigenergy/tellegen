//! One stop and one budget over a run, with and without POUNCE.

use powerio_water::inp::read_inp;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;
use tellegen_water::{
    simulate, simulate_controlled, Flow, SimulationOptions, SolveControl, SolveEvent, StopReason,
    WaterOutcome,
};

const NETWORK: &str = "\
[JUNCTIONS]
J 5 15
K 8 12
[RESERVOIRS]
R 10
[PUMPS]
PU R J HEAD C
[PIPES]
P J K 500 250 130 0 OPEN
[CURVES]
C 40 55
[OPTIONS]
Units LPS
Headloss H-W
[TIMES]
Duration 3:00
Hydraulic Timestep 1:00
[END]
";

#[test]
fn a_set_flag_wins_and_an_expired_deadline_stops_before_starting() {
    let net = read_inp(NETWORK).unwrap().network;
    for (requested, reason) in [
        (false, StopReason::TimeLimit),
        (true, StopReason::Requested),
    ] {
        let control = SolveControl::new()
            .with_stop(Arc::new(AtomicBool::new(requested)))
            .with_time_limit(Duration::ZERO)
            .with_observer(|_| panic!("observer called after stop"));
        let WaterOutcome::Stopped { stopped, partial } =
            simulate_controlled(&net, SimulationOptions::default(), control).unwrap()
        else {
            panic!("expected an early stop")
        };
        assert_eq!(stopped.reason, reason);
        assert_eq!(stopped.iterations, 0);
        assert_eq!(stopped.max_violation, None);
        assert_eq!(stopped.feasible, None);
        assert!(partial.is_none());
    }
}

#[test]
fn an_instant_stop_preserves_only_completed_states() {
    let net = read_inp(NETWORK).unwrap().network;
    let options = SimulationOptions::default();
    let full = simulate(&net, options).unwrap();
    let control = SolveControl::new().with_observer(|event| {
        if matches!(event, SolveEvent::Phase { label } if label.ends_with("7200 s")) {
            Flow::Stop
        } else {
            Flow::Continue
        }
    });
    let WaterOutcome::Stopped {
        stopped,
        partial: Some(sim),
    } = simulate_controlled(&net, options, control).unwrap()
    else {
        panic!("expected a partial run")
    };
    assert_eq!(stopped.reason, StopReason::Requested);
    assert_eq!(stopped.max_violation, None);
    assert_eq!(stopped.feasible, None);
    assert!(sim.stopped);
    assert_eq!(sim.steps, full.steps[..2]);
    let retry = simulate_controlled(&net, options, SolveControl::new()).unwrap();
    assert_eq!(retry, WaterOutcome::Solved { result: full });
}

#[cfg(feature = "pounce")]
mod nonlinear {
    use super::*;
    use powerio_water::hydraulics::{HydraulicSnapshot, ResistanceOptions};
    use std::sync::Mutex;
    use tellegen_water::{
        optimize_pump_energy_controlled, optimize_pump_schedule, optimize_pump_schedule_controlled,
        solve_water_flow_nlp_controlled, InstantMethod, NlpFormulation, PumpEnergyProblem,
        PumpScheduleProblem, PumpSpeedRange, WaterNlpOptions,
    };

    fn problem() -> PumpScheduleProblem {
        PumpScheduleProblem {
            energy: PumpEnergyProblem {
                min_pressure: 20.0,
                speeds: vec![PumpSpeedRange {
                    pump: "PU".into(),
                    min: 0.5,
                    max: 1.2,
                }],
                ..PumpEnergyProblem::default()
            },
            ..PumpScheduleProblem::default()
        }
    }

    #[test]
    fn checkpoints_preserve_scaled_diagnostics_without_claiming_physical_feasibility() {
        let net = read_inp(NETWORK).unwrap().network;
        let options = WaterNlpOptions::default();
        for f in [NlpFormulation::Nc, NlpFormulation::Ncd] {
            let log = Arc::new(Mutex::new(Vec::new()));
            let observed = log.clone();
            let control = SolveControl::new()
                .with_min_interval(Duration::ZERO)
                .with_checkpoints(Duration::ZERO)
                .with_observer(move |event| {
                    observed.lock().unwrap().push(event.clone());
                    if matches!(event, SolveEvent::Checkpoint { point } if point.iterations >= 2) {
                        Flow::Stop
                    } else {
                        Flow::Continue
                    }
                });
            let WaterOutcome::Stopped {
                stopped,
                partial: None,
            } = optimize_pump_schedule_controlled(&net, f, &problem(), options, control).unwrap()
            else {
                panic!("no checkpoint stop")
            };
            assert_eq!(stopped.reason, StopReason::Requested);
            assert_eq!(stopped.iterations, 2);
            assert!(stopped.max_violation.is_some_and(f64::is_finite));
            assert_eq!(stopped.feasible, None);
            let log = log.lock().unwrap();
            assert!(matches!(log.last(), Some(SolveEvent::Checkpoint {point}) if
                point.max_violation == stopped.max_violation && point.elapsed_s <= stopped.elapsed_s));
            assert!(log
                .iter()
                .any(|e| matches!(e, SolveEvent::Iteration { iteration: 2, .. })));
            let data = serde_json::to_value(&stopped).unwrap();
            assert_eq!(data["reason"], "requested");
            assert!(data.get("feasible").unwrap().is_null());
            assert!(data.get("response").unwrap().is_null());
        }
    }

    #[test]
    fn the_same_limit_works_for_energy_flow_and_an_instant() {
        let net = read_inp(NETWORK).unwrap().network;
        let snap = HydraulicSnapshot::build(&net, 0, ResistanceOptions::default()).unwrap();
        let options = WaterNlpOptions::default();
        let f = NlpFormulation::Nc;
        let limit = || SolveControl::new().with_max_iterations(1);
        let WaterOutcome::Stopped {
            stopped,
            partial: None,
        } = solve_water_flow_nlp_controlled(&snap, f, options, limit()).unwrap()
        else {
            panic!("flow ignored the cap")
        };
        assert_eq!(stopped.reason, StopReason::IterationLimit);
        assert_eq!(stopped.iterations, 1);
        let WaterOutcome::Stopped {
            stopped,
            partial: None,
        } = optimize_pump_energy_controlled(&snap, f, &problem().energy, options, limit()).unwrap()
        else {
            panic!("energy ignored the cap")
        };
        assert_eq!(stopped.reason, StopReason::IterationLimit);
        assert_eq!(stopped.iterations, 1);
        let sim = SimulationOptions {
            method: InstantMethod::Nc,
            ..SimulationOptions::default()
        };
        let WaterOutcome::Stopped { stopped, partial } =
            simulate_controlled(&net, sim, limit()).unwrap()
        else {
            panic!("instant ignored the cap")
        };
        assert_eq!(stopped.reason, StopReason::IterationLimit);
        assert_eq!(stopped.iterations, 1);
        assert!(partial.is_none());
    }

    #[test]
    fn budgets_are_cumulative_and_an_unlimited_schedule_keeps_its_cost() {
        let net = read_inp(NETWORK).unwrap().network;
        let f = NlpFormulation::Nc;
        let options = WaterNlpOptions::default();
        let plain = optimize_pump_schedule(&net, f, &problem(), options).unwrap();
        let control = SolveControl::new().with_time_limit(Duration::from_secs(60));
        let WaterOutcome::Solved { result } =
            optimize_pump_schedule_controlled(&net, f, &problem(), options, control).unwrap()
        else {
            panic!("unexpected stop")
        };
        assert!((result.cost - plain.cost).abs() < 1e-8);
        let events = Arc::new(Mutex::new(Vec::new()));
        let observed = events.clone();
        let watch = SolveControl::new()
            .with_min_interval(Duration::ZERO)
            .with_observer(move |event| {
                if let SolveEvent::Iteration { iteration, .. } = event {
                    observed.lock().unwrap().push(*iteration);
                }
                Flow::Continue
            });
        let sim = SimulationOptions {
            method: InstantMethod::Nc,
            ..SimulationOptions::default()
        };
        let WaterOutcome::Solved { result } = simulate_controlled(&net, sim, watch).unwrap() else {
            panic!("unexpected stop")
        };
        let events = events.lock().unwrap();
        assert!(events.windows(2).all(|w| w[1] >= w[0] && w[1] <= w[0] + 1));
        let budget = *events.last().unwrap() - 1;
        let limit = SolveControl::new().with_max_iterations(budget);
        let WaterOutcome::Stopped {
            stopped,
            partial: Some(partial),
        } = simulate_controlled(&net, sim, limit).unwrap()
        else {
            panic!("budget was reset")
        };
        assert_eq!(stopped.iterations, budget);
        assert_eq!(stopped.reason, StopReason::IterationLimit);
        assert_eq!(partial.steps, result.steps[..result.steps.len() - 1]);
    }
}
