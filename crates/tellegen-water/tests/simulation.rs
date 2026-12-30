//! Extended period simulation with EPANET's stepping and simple controls.

use powerio_water::inp::read_inp;
use powerio_water::model::{LinkStatus, StatusOverride};
use powerio_water::WaterNetwork;
use tellegen_water::{
    optimize_pump_schedule, simulate, NlpFormulation, PumpScheduleProblem, Simulation,
    SimulationEvent, SimulationOptions, StepSolver, WaterNlpOptions,
};

fn network(path: &str) -> WaterNetwork {
    let path = format!("{}/{path}", powerio_water::test_data_dir().display());
    read_inp(&std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}")))
        .unwrap()
        .network
}

fn run(net: &WaterNetwork) -> Simulation {
    let start = std::time::Instant::now();
    let sim = simulate(net, SimulationOptions::default()).unwrap();
    eprintln!(
        "{} instants, {} events, {:?} solvers, in {:.3} s",
        sim.steps.len(),
        sim.events.len(),
        sim.steps.iter().fold([0, 0], |mut n, s| {
            n[usize::from(s.solver == StepSolver::Nc)] += 1;
            n
        }),
        start.elapsed().as_secs_f64()
    );
    for s in &sim.steps {
        assert!(
            s.residuals.max_head_residual < 1e-7,
            "t={}: {:?}",
            s.time,
            s.residuals
        );
        // GGA's balance floor is head rounding times the conductance of a
        // pipe in its linear region (1/G_MIN): a few ulp of an 800 m head
        // at J10, a dead end while PU9 is off, reach 1e-7 m³/s.
        assert!(
            s.residuals.max_balance_residual < 1e-6,
            "t={}: {:?}",
            s.time,
            s.residuals
        );
    }
    sim
}

fn node(sim: &Simulation, id: &str) -> usize {
    sim.nodes.iter().position(|n| n == id).unwrap()
}

fn link(sim: &Simulation, id: &str) -> usize {
    sim.links.iter().position(|l| l == id).unwrap()
}

/// WaterModels' draining tank: 60 m, then 0.5 and 0.25 m³/s out of a
/// 10 m diameter tank for an hour each.
#[test]
fn a_draining_tank_follows_the_explicit_step() {
    let sim = run(&network("watermodels/multinetwork/tank-hw-lps.inp"));
    let times: Vec<u64> = sim.steps.iter().map(|s| s.time).collect();
    assert_eq!(times, [0, 3_600, 7_200, 10_800]);
    let area = std::f64::consts::FRAC_PI_4 * 100.0;
    let t = node(&sim, "1");
    let mut h = 60.0;
    for (s, q) in sim.steps.iter().zip([0.5, 0.25, 0.25]) {
        assert!(
            (s.heads[t] - h).abs() < 1e-9,
            "t={}: {} vs {h}",
            s.time,
            s.heads[t]
        );
        h -= 3_600.0 * q / area;
    }
    assert!((sim.steps[2].heads[t] - 25.62).abs() < 5e-3);
}

/// Net2 has no controls and one tank that stays within its levels: the
/// simulation and the multi-period program are the same explicit scheme,
/// so their tank trajectories agree.
#[test]
#[cfg_attr(
    not(feature = "pounce"),
    ignore = "NC and NCD need the `pounce` feature"
)]
fn net2_matches_the_multi_period_program() {
    let net = network("epanet-examples/Net2.inp");
    let sim = run(&net);
    let program = optimize_pump_schedule(
        &net,
        NlpFormulation::Nc,
        &PumpScheduleProblem {
            tanks_recover: false,
            ..PumpScheduleProblem::default()
        },
        WaterNlpOptions::default(),
    )
    .unwrap();
    let tank = node(&sim, "26");
    let hourly: Vec<f64> = sim
        .steps
        .iter()
        .filter(|s| s.time % 3_600 == 0)
        .map(|s| s.heads[tank])
        .collect();
    assert_eq!(hourly.len(), program.tanks[0].heads.len());
    for (k, (a, b)) in hourly.iter().zip(&program.tanks[0].heads).enumerate() {
        assert!((a - b).abs() < 1e-6, "hour {k}: {a} vs {b}");
    }
}

/// The events of a level-controlled pump: each acts with its tank at the
/// control level, and the pump carries flow exactly while open.
fn check_level_controls(sim: &Simulation, net: &WaterNetwork, pump: &str) {
    let lf = net.options.flow_units.length_to_m();
    let controls = net.controls().unwrap();
    let patterned = net
        .pumps
        .iter()
        .any(|p| p.id == pump && p.speed_pattern.is_some());
    let mut open = true;
    let mut last_event = 0;
    for e in &sim.events {
        let SimulationEvent::Control {
            time,
            index,
            link: id,
            action,
        } = e
        else {
            continue;
        };
        if id != pump {
            continue;
        }
        let step = sim.steps.iter().find(|s| s.time == *time).unwrap();
        if let powerio_water::controls::ControlCondition::Above { node: n, value }
        | powerio_water::controls::ControlCondition::Below { node: n, value } =
            &controls[*index].condition
        {
            let tank = net.tanks.iter().find(|t| t.id == *n).unwrap();
            let level = (step.heads[node(sim, n)] - tank.elevation * lf) / lf;
            eprintln!("t={time}: {id} {action:?} at level {level:.4} (control {value})");
            // The condition holds; after the start, a level control acts as
            // its tank crosses the level.
            let above = matches!(
                controls[*index].condition,
                powerio_water::controls::ControlCondition::Above { .. }
            );
            let holds = if above {
                level >= value - 1e-3
            } else {
                level <= value + 1e-3
            };
            assert!(holds, "t={time}: level {level} vs {value}");
            if *time > 0 {
                assert!(
                    (level - value).abs() < 0.01,
                    "t={time}: level {level} vs {value}"
                );
            }
        }
        // Between events the pump's flow matches its status.
        for s in sim
            .steps
            .iter()
            .filter(|s| s.time >= last_event && s.time < *time)
        {
            let q = s.flows[link(sim, pump)];
            // The two test pumps start open. The positive speed pattern
            // in the feature tour resets the previous status one step later.
            let expected = open || (patterned && s.time > last_event);
            assert_eq!(
                q > 1e-9,
                expected,
                "t={}: flow {q} with pump open={expected}",
                s.time
            );
        }
        open = *action != StatusOverride::Status(LinkStatus::Closed);
        last_event = *time;
    }
}

/// Net1: pump 9 switches on tank 2's level, closing at 140 ft and opening
/// at 110 ft, through the day.
#[test]
fn net1_pump_follows_its_tank_level_controls() {
    let net = network("epanet-examples/Net1.inp");
    let sim = run(&net);
    let switches = sim
        .events
        .iter()
        .filter(|e| matches!(e, SimulationEvent::Control { link, .. } if link == "9"))
        .count();
    assert!(switches >= 2, "{:?}", sim.events);
    check_level_controls(&sim, &net, "9");
    // Tank 2 stays within its levels (100 to 150 ft).
    let ft = net.options.flow_units.length_to_m();
    let t = node(&sim, "2");
    for s in &sim.steps {
        let level = s.heads[t] / ft - 850.0;
        assert!(
            (100.0 - 1e-6..=150.0 + 1e-6).contains(&level),
            "t={}: {level}",
            s.time
        );
    }
}

/// Net3: pump 10 runs from 1:00 to 15:00 by time controls; pump 335 and
/// bypass pipe 330 switch on tank 1's level.
#[test]
fn net3_time_and_level_controls() {
    let net = network("epanet-examples/Net3.inp");
    let sim = run(&net);
    let p10 = link(&sim, "10");
    for s in &sim.steps {
        let running = (3_600..15 * 3_600).contains(&s.time);
        assert_eq!(
            s.flows[p10] > 1e-9,
            running,
            "t={}: pump 10 flow {}",
            s.time,
            s.flows[p10]
        );
    }
    check_level_controls(&sim, &net, "335");
    for e in &sim.events {
        eprintln!("{e:?}");
    }
}

/// A reservoir above a tank fills it; at its maximum level the inlet
/// closes and the level holds (`epanet_reference.rs` checks the same
/// network against EPANET).
#[test]
fn a_full_tank_closes_its_inlet() {
    let net = read_inp(FULL_TANK).unwrap().network;
    let sim = run(&net);
    assert!(
        sim.events
            .iter()
            .any(|e| matches!(e, SimulationEvent::TankLimit { full: true, .. })),
        "{:?}",
        sim.events
    );
    let t = node(&sim, "T");
    let p2 = link(&sim, "P2");
    let htol = 1.5e-4;
    let reached = sim
        .steps
        .iter()
        .position(|s| s.heads[t] >= 10.0 - htol)
        .unwrap();
    for s in &sim.steps[reached..] {
        assert!(
            (s.heads[t] - 10.0).abs() < htol,
            "t={}: {}",
            s.time,
            s.heads[t]
        );
        assert!(s.flows[p2] <= 1e-12, "t={}: {}", s.time, s.flows[p2]);
        assert_eq!(s.tank_closed, ["P2"]);
    }
    // It fills at an instant of its own, and the level set at the limit
    // is within a second of inflow of the tank's own balance.
    assert_ne!(sim.steps[reached].time % 3_600, 0);
    let area = std::f64::consts::FRAC_PI_4 * 100.0;
    #[allow(clippy::cast_precision_loss)]
    let inflow: f64 = sim.steps[..=reached]
        .windows(2)
        .map(|w| w[0].flows[p2] * (w[1].time - w[0].time) as f64)
        .sum();
    let stored = area * (sim.steps[reached].heads[t] - 5.0);
    let second = sim.steps[reached - 1].flows[p2];
    assert!((stored - inflow).abs() <= sim.max_tank_residual + 1e-9);
    assert!(
        sim.max_tank_residual <= second,
        "{} vs {second}",
        sim.max_tank_residual
    );
}

/// The full-tank network (also an EPANET reference).
pub const FULL_TANK: &str = "[JUNCTIONS]\nJ 0 10\n\n[RESERVOIRS]\nR 60\n\n[TANKS]\nT 0 5 1 10 10 0 *\n\n\
    [PIPES]\nP1 R J 100 300 130 0 Open\nP2 J T 100 300 130 0 Open\n\n\
    [OPTIONS]\nUnits LPS\nHeadloss H-W\n\n[TIMES]\nDuration 6:00\nHydraulic Timestep 1:00\n\n[END]\n";

/// The feature tour: its PRV takes every instant to NC, its tank level
/// controls switch the pump, and its rules are noted as not applied.
#[test]
fn feature_tour_solves_its_prv_and_notes_its_rules() {
    let net = network("feature_tour.inp");
    let sim = run(&net);
    // GGA handles the PRV's status logic, so no instant needs NC.
    assert!(sim.steps.iter().all(|s| s.solver == StepSolver::Gga));
    assert_eq!(sim.notes, ["[RULES] are not applied; only [CONTROLS] act"]);
    // EPANET 2.2 closes the pump at t=16527, then applies its speed
    // pattern again at 05:00. Convert US gpm to m³/s.
    let flow = |t| sim.steps.iter().find(|s| s.time == t).unwrap().flows[link(&sim, "PU9")];
    assert!(flow(16527).abs() < 1e-9);
    assert!((flow(18000) - 3113.58848 * 0.003785411784 / 60.0).abs() < 3.1e-5);
    check_level_controls(&sim, &net, "PU9");
}

/// Where GGA does not converge, the instant falls back to the content
/// model, says so on the progress sink, and the notes count the fallbacks;
/// the states match GGA's own.
#[test]
fn a_gga_failure_falls_back_and_is_reported() {
    use std::{cell::RefCell, rc::Rc};
    use tellegen_water::{simulate_with, Flow, GgaOptions, Progress, ProgressSink};
    let mut net = network("epanet-examples/Net1.inp");
    let reference = simulate(&net, SimulationOptions::default()).unwrap();
    // GGA must run out: one iteration, the file's TRIALS no higher, and
    // UNBALANCED STOP rather than Net1's CONTINUE 10, which would accept it.
    net.options.trials = 1;
    net.options.unbalanced = powerio_water::model::Unbalanced::Stop;
    let phases = Rc::new(RefCell::new(Vec::<String>::new()));
    let seen = phases.clone();
    let sink: ProgressSink = Rc::new(RefCell::new(move |p: &Progress| {
        if let Progress::Phase(m) = p {
            seen.borrow_mut().push(m.clone());
        }
        Flow::Continue
    }));
    let options = SimulationOptions {
        gga: GgaOptions {
            max_iterations: 1,
            ..GgaOptions::default()
        },
        ..SimulationOptions::default()
    };
    let sim = simulate_with(&net, options, &sink).unwrap();
    assert!(sim.steps.iter().all(|s| s.solver == StepSolver::Content));
    assert!(phases.borrow().iter().any(|m| m.starts_with("GGA: ")));
    assert_eq!(sim.notes.len(), 1, "{:?}", sim.notes);
    assert!(
        sim.notes[0].starts_with("GGA did not solve"),
        "{:?}",
        sim.notes
    );
    assert_eq!(sim.steps.len(), reference.steps.len());
    for (a, b) in sim.steps.iter().zip(&reference.steps) {
        assert_eq!(a.time, b.time);
        for (x, y) in a.heads.iter().zip(&b.heads) {
            assert!((x - y).abs() < 1e-5, "t={}: {x} vs {y}", a.time);
        }
    }
}

/// Each instant method alone reproduces the automatic simulation of Net1,
/// and every step names the method that solved it.
#[test]
#[cfg_attr(
    not(feature = "pounce"),
    ignore = "NC and NCD need the `pounce` feature"
)]
fn every_instant_method_reaches_the_same_simulation() {
    use tellegen_water::InstantMethod;
    let net = network("epanet-examples/Net1.inp");
    let auto = simulate(&net, SimulationOptions::default()).unwrap();
    for (method, solver) in [
        (InstantMethod::Gga, StepSolver::Gga),
        (InstantMethod::Content, StepSolver::Content),
        (InstantMethod::Nc, StepSolver::Nc),
    ] {
        let sim = simulate(
            &net,
            SimulationOptions {
                method,
                ..SimulationOptions::default()
            },
        )
        .unwrap();
        assert!(sim.steps.iter().all(|s| s.solver == solver), "{method:?}");
        assert_eq!(sim.steps.len(), auto.steps.len(), "{method:?}");
        for (a, b) in sim.steps.iter().zip(&auto.steps) {
            assert_eq!(a.time, b.time, "{method:?}");
            for (x, y) in a.heads.iter().zip(&b.heads) {
                assert!((x - y).abs() < 1e-5, "{method:?} t={}: {x} vs {y}", a.time);
            }
        }
    }
}

/// A junction pressure control whose action is already the link's status
/// (here its file status, never stated by a control) changes nothing, so it
/// is no event and forces no re-solve, at an instant's start or after it.
#[test]
fn a_control_matching_the_initial_status_is_no_event() {
    let text = std::fs::read_to_string(powerio_water::test_data_dir().join("feature_tour.inp"))
        .unwrap()
        .replace(
            " LINK PU9 CLOSED IF NODE T1 ABOVE 140\n",
            " LINK PU9 CLOSED IF NODE T1 ABOVE 140\n LINK P10 OPEN IF NODE J11 ABOVE -1000\n",
        );
    let net = read_inp(&text).unwrap().network;
    let sim = simulate(&net, SimulationOptions::default()).unwrap();
    assert!(
        !sim.events.iter().any(|e| matches!(
            e,
            SimulationEvent::Control { link, .. } if link == "P10"
        )),
        "{:?}",
        sim.events
    );
}

/// The file's UNBALANCED CONTINUE reaches the simulation: instants whose
/// iterations run out are kept, solved by GGA, and noted, instead of
/// falling back to the other methods.
#[test]
fn the_files_unbalanced_option_is_honoured() {
    use tellegen_water::GgaOptions;
    let net = network("epanet-examples/Net1.inp");
    assert_eq!(
        net.options.unbalanced,
        powerio_water::model::Unbalanced::Continue(10)
    );
    let mut options = SimulationOptions::default();
    // One iteration below the file's TRIALS would be raised to them; cut the
    // file's TRIALS too so the instants run out.
    let mut net = net;
    net.options.trials = 3;
    // With Net1's own CONTINUE 10, the frozen iterations converge; with
    // none, instants run out a little short of balance (a state still near
    // enough to accept; a diverged one would fail).
    net.options.unbalanced = powerio_water::model::Unbalanced::Continue(0);
    options.gga = GgaOptions {
        max_iterations: 3,
        ..GgaOptions::default()
    };
    let sim = simulate(&net, options).unwrap();
    // Most instants end unbalanced on GGA and are kept; one cut off right
    // after a pump switches is too far from balance to accept, fails, and
    // falls back, and the notes say so.
    assert!(
        sim.notes.iter().any(|n| n.contains("UNBALANCED CONTINUE")),
        "{:?}",
        sim.notes
    );
    let others = sim
        .steps
        .iter()
        .filter(|s| s.solver != StepSolver::Gga)
        .count();
    assert!(others == 0 || sim.notes.iter().any(|n| n.contains("GGA did not solve")));
    assert!(
        others < sim.steps.len() / 2,
        "{others} of {}",
        sim.steps.len()
    );
}

#[test]
fn pressure_controls_wait_for_a_hydraulic_reference() {
    let input = "[JUNCTIONS]
J1 10 5
J2 12 2
[RESERVOIRS]
R 100
[PIPES]
P1 R J1 300 200 100 0 Open
P2 J1 J2 300 150 100 0 Open
[CONTROLS]
LINK P2 CLOSED AT TIME 0:30
LINK P2 OPEN AT TIME 1:30
LINK P2 OPEN IF NODE J2 BELOW 100
[TIMES]
DURATION 2:00
HYDRAULIC TIMESTEP 1:00
[OPTIONS]
UNITS LPS
[END]";
    let sim = simulate(
        &read_inp(input).unwrap().network,
        SimulationOptions::default(),
    )
    .unwrap();
    let i = sim.nodes.iter().position(|id| id == "J2").unwrap();
    let pipe = sim.links.iter().position(|id| id == "P2").unwrap();
    assert!(sim.steps.iter().any(|step| step.time == 1800));
    assert!(sim.steps.iter().any(|step| step.time == 5400));
    for step in &sim.steps {
        let record = serde_json::to_value(step).unwrap();
        if (1800..5400).contains(&step.time) {
            assert_eq!(step.undefined_heads, [i]);
            // The isolated junction's 2 L/s is still counted as unmet.
            assert!((step.residuals.max_balance_residual - 0.002).abs() < 1e-9);
            assert_eq!(record["undefined_heads"][0], i);
            assert!(step.flows[pipe].abs() < 1e-10);
        } else {
            assert!(step.undefined_heads.is_empty());
            assert!(step.residuals.max_balance_residual < 1e-7);
            assert!(record.get("undefined_heads").is_none());
            assert!(step.flows[pipe] > 0.0019);
        }
    }
    assert!(sim
        .notes
        .iter()
        .any(|n| n.contains("J2") && n.contains("unmet")));
}

/// A pump from a reservoir straight into a tank, switched by the tank's
/// level: between two fixed heads, only its curve sets its flow.
fn fill_pump(pump: &str, curve: &str) -> String {
    format!(
        "[JUNCTIONS]\nJ 0 10\n\n[RESERVOIRS]\nR 0\n\n[TANKS]\nT 40 3.2 0 5 10 0 *\n\n\
         [PIPES]\nP T J 100 300 130 0 Open\n\n[PUMPS]\nPU R T {pump}\n\n[CURVES]\n{curve}\n\n\
         [STATUS]\nPU Closed\n\n\
         [CONTROLS]\nLINK PU OPEN IF NODE T BELOW 3\nLINK PU CLOSED IF NODE T ABOVE 4.5\n\n\
         [OPTIONS]\nUnits LPS\nHeadloss H-W\n\n\
         [TIMES]\nDuration 12:00\nHydraulic Timestep 1:00\n\n[END]\n"
    )
}

/// A pump a control opens comes from its closed state's zero flow, where its
/// curve may be flat, and constant power never leaves. It fills the tank all
/// the same, solved by the global gradient algorithm.
#[test]
fn a_pump_opened_between_fixed_heads_fills_its_tank() {
    for (pump, curve) in [
        ("HEAD C", "C 0 62.2\nC 200 48\nC 400 0"),
        ("HEAD C", "C 0 62\nC 100 58\nC 200 48\nC 300 30\nC 400 1"),
        // Exponent 0.58: steepest at zero flow.
        ("HEAD C", "C 0 60\nC 100 50\nC 200 45"),
        ("POWER 90", ""),
    ] {
        let net = read_inp(&fill_pump(pump, curve)).unwrap().network;
        let sim = run(&net);
        let (link, tank) = (link(&sim, "PU"), node(&sim, "T"));
        assert!(sim.notes.is_empty(), "{pump}: {:?}", sim.notes);
        assert!(sim.steps.iter().all(|s| s.solver == StepSolver::Gga));
        assert!(sim.steps[0].flows[link].abs() < 1e-12);
        // Each gives 200 to 250 L/s at a lift of 43 to 44.5 m.
        assert!(
            sim.steps
                .iter()
                .any(|s| (0.2..0.25).contains(&s.flows[link])),
            "{pump}"
        );
        // Off at 4.5 m, on again at 3 m.
        assert!(
            sim.steps.iter().all(|s| s.heads[tank] > 42.9),
            "{pump}: the tank runs down"
        );
    }
}
