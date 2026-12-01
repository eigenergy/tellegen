//! Progress reports, and stopping on the caller's request.

use std::cell::RefCell;
use std::rc::Rc;

use powerio_water::inp::read_inp;
use powerio_water::WaterNetwork;
use tellegen_water::{
    optimize_pump_schedule, optimize_pump_schedule_with, simulate, simulate_streamed,
    simulate_with, Flow, GgaOptions, NlpFormulation, Progress, ProgressSink, PumpEnergyProblem,
    PumpScheduleProblem, PumpSpeedRange, SimulationOptions, WaterFlowError, WaterNlpOptions,
};

fn network(path: &str) -> WaterNetwork {
    let path = format!("{}/{path}", powerio_water::test_data_dir().display());
    read_inp(&std::fs::read_to_string(&path).unwrap())
        .unwrap()
        .network
}

/// A sink that records every report and stops once `stop` says so.
fn recorder(
    stop: impl Fn(&[Progress]) -> bool + 'static,
) -> (ProgressSink, Rc<RefCell<Vec<Progress>>>) {
    let log = Rc::new(RefCell::new(Vec::new()));
    let seen = Rc::clone(&log);
    let sink: ProgressSink = Rc::new(RefCell::new(move |p: &Progress| {
        seen.borrow_mut().push(p.clone());
        if stop(&seen.borrow()) {
            Flow::Stop
        } else {
            Flow::Continue
        }
    }));
    (sink, log)
}

fn net1_problem() -> PumpScheduleProblem {
    PumpScheduleProblem {
        energy: PumpEnergyProblem {
            speeds: vec![PumpSpeedRange {
                pump: "9".into(),
                min: 0.5,
                max: 1.2,
            }],
            ..PumpEnergyProblem::default()
        },
        ..PumpScheduleProblem::default()
    }
}

fn iterations(log: &[Progress]) -> usize {
    log.iter()
        .filter(|p| matches!(p, Progress::Iteration { .. }))
        .count()
}

/// A schedule reports its phases (the program's size, the MPCC stages) and
/// every iteration, and the sink does not change the answer.
#[test]
#[cfg_attr(
    not(feature = "pounce"),
    ignore = "NC and NCD need the `pounce` feature"
)]
fn a_schedule_reports_phases_and_iterations() {
    let net = network("epanet-examples/Net1.inp");
    let (sink, log) = recorder(|_| false);
    let watched = optimize_pump_schedule_with(
        &net,
        NlpFormulation::Nc,
        &net1_problem(),
        WaterNlpOptions::default(),
        &sink,
    )
    .unwrap();
    let plain = optimize_pump_schedule(
        &net,
        NlpFormulation::Nc,
        &net1_problem(),
        WaterNlpOptions::default(),
    )
    .unwrap();
    assert!((watched.cost - plain.cost).abs() < 1e-9 * plain.cost);
    let log = log.borrow();
    let phases: Vec<&String> = log
        .iter()
        .filter_map(|p| match p {
            Progress::Phase(s) => Some(s),
            _ => None,
        })
        .collect();
    eprintln!("{} reports, phases {phases:#?}", log.len());
    assert!(phases[0].starts_with("POUNCE MPCC:"), "{phases:?}");
    assert!(phases.len() > 1, "the MPCC driver reports its stages");
    assert!(
        iterations(&log) >= watched.iterations / 2,
        "{} reports for {} iterations",
        iterations(&log),
        watched.iterations
    );
    let Some(Progress::Iteration {
        primal_infeasibility,
        ..
    }) = log
        .iter()
        .rev()
        .find(|p| matches!(p, Progress::Iteration { .. }))
    else {
        unreachable!()
    };
    assert!(*primal_infeasibility < 1e-6, "{primal_infeasibility}");
}

/// Stopping ends the schedule with `Stopped`, at the iteration asked.
#[test]
#[cfg_attr(
    not(feature = "pounce"),
    ignore = "NC and NCD need the `pounce` feature"
)]
fn a_stopped_schedule_says_so() {
    let net = network("epanet-examples/Net1.inp");
    let (sink, log) = recorder(|log| iterations(log) >= 5);
    let err = optimize_pump_schedule_with(
        &net,
        NlpFormulation::Nc,
        &net1_problem(),
        WaterNlpOptions::default(),
        &sink,
    )
    .unwrap_err();
    assert_eq!(err, WaterFlowError::Stopped);
    assert_eq!(iterations(&log.borrow()), 5);
}

/// A simulation reports each instant; stopped after five, it returns those
/// five, marked stopped.
#[test]
fn a_stopped_simulation_keeps_its_instants() {
    let net = network("epanet-examples/Net1.inp");
    let full = simulate(&net, SimulationOptions::default()).unwrap();
    let (sink, log) = recorder(|_| false);
    let watched = simulate_with(&net, SimulationOptions::default(), &sink).unwrap();
    let instants = log
        .borrow()
        .iter()
        .filter(|p| matches!(p, Progress::Instant { .. }))
        .count();
    assert_eq!(instants, full.steps.len());
    assert!(!watched.stopped);

    let (sink, _) = recorder(|log| {
        log.iter()
            .filter(|p| matches!(p, Progress::Instant { .. }))
            .count()
            >= 5
    });
    let partial = simulate_with(&net, SimulationOptions::default(), &sink).unwrap();
    assert!(partial.stopped);
    assert_eq!(partial.steps.len(), 5);
    assert_eq!(partial.steps, full.steps[..5]);
}

/// A stop inside an instant's NC solve also ends the simulation with what
/// it has. The global gradient algorithm is switched off, so the feature
/// tour (whose active PRV the content model refuses) solves every instant
/// with NC.
#[test]
#[cfg_attr(
    not(feature = "pounce"),
    ignore = "NC and NCD need the `pounce` feature"
)]
fn a_stop_inside_an_instant_keeps_the_finished_ones() {
    let net = network("feature_tour.inp");
    let (sink, _) = recorder(|log| {
        let instants = log
            .iter()
            .filter(|p| matches!(p, Progress::Instant { .. }))
            .count();
        // Two instants done, then stop at the third one's tenth iteration.
        instants >= 2
            && log
                .iter()
                .rev()
                .take_while(|p| !matches!(p, Progress::Instant { .. }))
                .filter(|p| matches!(p, Progress::Iteration { .. }))
                .count()
                >= 10
    });
    let options = SimulationOptions {
        gga: GgaOptions {
            max_iterations: 0,
            ..GgaOptions::default()
        },
        ..SimulationOptions::default()
    };
    let partial = simulate_with(&net, options, &sink).unwrap();
    assert!(partial.stopped);
    assert_eq!(partial.steps.len(), 2);
}

/// The layout and the steps a simulation reports are the result's own, so a
/// watcher that loses the result (a terminated worker) keeps what it saw.
#[test]
fn reported_instants_carry_the_results_steps() {
    let net = network("epanet-examples/Net1.inp");
    let (sink, log) = recorder(|_| false);
    let sim = simulate_with(&net, SimulationOptions::default(), &sink).unwrap();
    let log = log.borrow();
    let layouts: Vec<_> = log
        .iter()
        .filter_map(|p| match p {
            Progress::Layout { nodes, links } => Some((nodes.clone(), links.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(layouts, vec![(sim.nodes.clone(), sim.links.clone())]);
    let steps: Vec<_> = log
        .iter()
        .filter_map(|p| match p {
            Progress::Instant { step, .. } => Some((**step).clone()),
            _ => None,
        })
        .collect();
    assert_eq!(steps, sim.steps);
}

/// A streamed simulation keeps no steps: its reports carry the same steps a
/// kept run returns, and the count says how many there were.
#[test]
fn a_streamed_simulation_reports_every_step_and_keeps_none() {
    let net = network("epanet-examples/Net1.inp");
    let full = simulate(&net, SimulationOptions::default()).unwrap();
    let (sink, log) = recorder(|_| false);
    let (streamed, count) = simulate_streamed(&net, SimulationOptions::default(), &sink).unwrap();
    let reported: Vec<_> = log
        .borrow()
        .iter()
        .filter_map(|p| match p {
            Progress::Instant { step, .. } => Some((**step).clone()),
            _ => None,
        })
        .collect();
    assert!(streamed.steps.is_empty());
    assert_eq!(count, full.steps.len());
    assert_eq!(reported, full.steps);
    assert_eq!(streamed.events, full.events);
    assert!(!streamed.stopped);
}
