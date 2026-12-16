//! Independent edge cases for the hydraulic models and the schedule relaxation.
use powerio_water::hydraulics::{HydraulicSnapshot, ResistanceOptions};
use powerio_water::inp::read_inp;
use powerio_water::WaterNetwork;
use serde_json::json;
use tellegen_water::{
    api, optimize_pump_energy, optimize_pump_schedule, pump_energy_lower_bound,
    pump_schedule_lower_bound, solve_gga, solve_water_flow, NlpFormulation, PumpEnergyProblem,
    PumpScheduleProblem, PumpSpeedRange, WaterFlowError, WaterFlowOptions,
};

const PUMP: &str = "[JUNCTIONS]
J 0 10
[RESERVOIRS]
R 100
[PUMPS]
P R J HEAD C
[CURVES]
C 0 40
C 10 30
C 20 0
[OPTIONS]
UNITS LPS
[END]";

fn network(text: &str) -> WaterNetwork {
    read_inp(text).unwrap().network
}

fn snapshot(text: &str) -> HydraulicSnapshot {
    HydraulicSnapshot::build(&network(text), 0, ResistanceOptions::default()).unwrap()
}

fn problem() -> PumpEnergyProblem {
    PumpEnergyProblem {
        speeds: vec![PumpSpeedRange {
            pump: "P".into(),
            min: 0.3,
            max: 1.2,
        }],
        ..Default::default()
    }
}

#[test]
fn pump_work_is_nonnegative_even_when_the_source_can_meet_the_pressure_floor() {
    let snap = snapshot(PUMP);
    let request = problem();
    let bound = pump_energy_lower_bound(&snap, &request, Default::default()).unwrap();
    for f in [NlpFormulation::Nc, NlpFormulation::Ncd] {
        let sol = optimize_pump_energy(&snap, f, &request, Default::default()).unwrap();
        // H = 40s² - 10. First nonnegative gain is at speed 0.5.
        assert!((sol.speeds[0].1 - 0.5).abs() < 1e-6);
        assert!((0.0..1e-3).contains(&sol.total_power));
        assert!(bound.lower_bound <= sol.total_power + 1e-3);
        let schedule = PumpScheduleProblem {
            energy: request.clone(),
            periods: Some(1),
            ..Default::default()
        };
        let day = optimize_pump_schedule(&network(PUMP), f, &schedule, Default::default()).unwrap();
        assert!((0.0..1e-6).contains(&day.energy_kwh));
    }
}

#[test]
fn control_valves_can_open_or_reverse_without_a_false_infeasibility() {
    let reverse = PUMP
        .replace("J 0 10", "A 0 10\nB 0 0")
        .replace("R J HEAD", "R B HEAD")
        .replace("[OPTIONS]", "[VALVES]\nV A B 150 FCV 15 0\n[OPTIONS]");
    let snap = snapshot(&reverse);
    let request = PumpEnergyProblem::default();
    let sol =
        optimize_pump_energy(&snap, NlpFormulation::Nc, &request, Default::default()).unwrap();
    assert!((sol.state.flows[1] + 0.010).abs() < 1e-9);
    let bound = pump_energy_lower_bound(&snap, &request, Default::default()).unwrap();
    assert!(bound.lower_bound <= sol.total_power + 1e-3);
    let horizon = PumpScheduleProblem {
        periods: Some(1),
        ..Default::default()
    };
    let bound =
        pump_schedule_lower_bound(&network(&reverse), &horizon, Default::default()).unwrap();
    assert!(bound.lower_bound <= sol.total_power / 1e3 + 1e-6);

    for valve in ["PRV 97", "PSV 98"] {
        let text = format!(
            "[JUNCTIONS]
A 0 0
B 0 0
[RESERVOIRS]
R 100
S 95
[PIPES]
L R A 500 150 120 0 OPEN
M B S 500 150 120 0 OPEN
[VALVES]
V A B 100 {valve} 50
[OPTIONS]
UNITS LPS
HEADLOSS H-W
[END]"
        );
        let state = solve_gga(&snapshot(&text), Default::default(), None).unwrap();
        // EPANET 2.2 opens the valve at this set point. Reference in L/s.
        assert!(
            (1e3 * state.flows[2] - 8.2863).abs() < 0.004,
            "{valve}: {:?}",
            state.flows
        );
        assert!(state.residuals.max_head_residual < 1e-6);
    }
}

#[test]
fn zero_minor_loss_uses_the_same_si_gradient_in_the_bound() {
    let snap = snapshot(
        "[JUNCTIONS]
J 0 1
[RESERVOIRS]
R 100
S 99.99999
[PIPES]
L R J 50 150 120 0 OPEN
[VALVES]
V R S 1000 TCV 0 0
[OPTIONS]
UNITS LPS
[END]",
    );
    let state = solve_gga(&snap, Default::default(), None).unwrap();
    assert!((state.flows[1] - 0.9290304).abs() < 1e-6);
    let result = pump_energy_lower_bound(&snap, &Default::default(), Default::default()).unwrap();
    assert!(result.lower_bound.abs() < 1e-6);
}

#[test]
fn both_formulations_reject_ambiguous_controls_and_unknown_equipment() {
    let snap = snapshot(PUMP);
    for i in 0..6 {
        let mut e = problem();
        match i {
            0 => e.speeds.push(e.speeds[0].clone()),
            1 => e.speeds[0].pump = "missing".into(),
            2 => e.pressure_overrides = vec![("R".into(), 1.0)],
            3 => e.pressure_overrides = vec![("J".into(), 1.0), ("J".into(), 2.0)],
            4 => e.speeds[0].max = f64::INFINITY,
            _ => e.min_pressure = f64::NAN,
        }
        let horizon = PumpScheduleProblem {
            energy: e.clone(),
            periods: Some(1),
            ..Default::default()
        };
        let net = network(PUMP);
        let f = NlpFormulation::Nc;
        let expected = pump_energy_lower_bound(&snap, &e, Default::default())
            .unwrap_err()
            .to_string();
        assert_eq!(
            expected,
            optimize_pump_energy(&snap, f, &e, Default::default())
                .unwrap_err()
                .to_string()
        );
        assert_eq!(
            expected,
            optimize_pump_schedule(&net, f, &horizon, Default::default())
                .unwrap_err()
                .to_string()
        );
        assert_eq!(
            expected,
            pump_schedule_lower_bound(&net, &horizon, Default::default())
                .unwrap_err()
                .to_string()
        );
    }
}

#[test]
fn unbounded_head_assumptions_are_not_infeasibility_certificates() {
    let snap = snapshot("[JUNCTIONS]\nJ 0 -10\n[RESERVOIRS]\nR 100\n[PIPES]\nL R J 500 150 120 0 OPEN\n[OPTIONS]\nUNITS LPS\n[END]");
    let state = solve_gga(&snap, Default::default(), None).unwrap();
    assert!((state.heads[0] - 101.53326).abs() < 1e-4);
    assert!(matches!(
        pump_energy_lower_bound(&snap, &Default::default(), Default::default()),
        Err(WaterFlowError::Solver(_))
    ));
}

#[test]
fn invalid_solver_parameters_and_empty_horizons_cannot_loop_or_panic() {
    for tol in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        let options = WaterFlowOptions {
            tolerance: tol,
            max_iter: 1,
        };
        assert!(solve_water_flow(&snapshot(PUMP), options).is_err());
        assert!(pump_energy_lower_bound(&snapshot(PUMP), &problem(), options).is_err());
    }
    for n in [0, usize::MAX] {
        let request = PumpScheduleProblem {
            periods: Some(n),
            ..Default::default()
        };
        assert!(pump_schedule_lower_bound(&network(PUMP), &request, Default::default()).is_err());
    }
}

#[test]
fn energy_and_bounds_obey_timed_closures() {
    for control in ["TIME 1", "CLOCKTIME 1:00 AM"] {
        let text = PUMP.replace("[OPTIONS]", &format!("[PIPES]\nL R J 500 150 120 0 CV\n[CONTROLS]\nLINK P CLOSED AT {control}\n[OPTIONS]"));
        let args = json!({"text":text,"time":3600}).to_string();
        for (op, key) in [("energy", "total_power"), ("energy_bound", "lower_bound")] {
            let output = api::call(op, &args, None).unwrap();
            let response: serde_json::Value = serde_json::from_str(&output).unwrap();
            assert!(
                response[key].as_f64().unwrap().abs() < 1e-6,
                "{op} {control}: {response}"
            );
        }
    }
}

#[test]
fn unsupported_demands_and_efficiencies_do_not_report_success() {
    let text = PUMP.replace(
        "UNITS LPS",
        "UNITS LPS\nDEMAND MODEL PDA\nREQUIRED PRESSURE 20\n[TIMES]\nDURATION 1:00",
    );
    let args = json!({"text":text}).to_string();
    let case = api::call("parse", &args, None).unwrap();
    assert!(case.contains("Demand Model PDA"), "{case}");
    for op in [
        "energy",
        "schedule",
        "simulate",
        "energy_bound",
        "schedule_bound",
    ] {
        assert!(api::call(op, &args, None).is_err(), "{op}");
    }
    let zero = PUMP.replace(
        "[OPTIONS]",
        "E 0 60\nE 9 40\nE 10 0\n[ENERGY]\nPUMP P EFFICIENCY E\n[OPTIONS]",
    );
    let e = json!({"efficiency":"Network"});
    for (op, problem) in [
        ("energy", e.clone()),
        ("schedule", json!({"energy":e, "periods":1})),
    ] {
        let args = json!({"text":zero,"problem":problem}).to_string();
        let error = api::call(op, &args, None).unwrap_err();
        assert!(error.contains("efficiency"), "{error}");
    }
}

#[test]
fn pattern_resumes_after_one_hydraulic_instant_even_between_pattern_changes() {
    for (action, head) in [("1.1", 138.4), ("CLOSED", 98.46672)] {
        let text = PUMP.replace("HEAD C", "HEAD C PATTERN sp").replace(
            "[OPTIONS]",
            &format!(
                "[PIPES]
L R J 500 150 120 0 CV
[TIMES]
DURATION 2:00
HYDRAULIC TIMESTEP 0:30
PATTERN TIMESTEP 2:00
REPORT TIMESTEP 0:30
[PATTERNS]
sp 1.0 0.95 0.9
[CONTROLS]
LINK P {action} AT TIME 1
[OPTIONS]"
            ),
        );
        let net = network(&text);
        let simulation = tellegen_water::simulate(&net, Default::default()).unwrap();
        for (t, h) in [(0, 130.0), (3600, head), (5400, 130.0), (7200, 126.1)] {
            let step = simulation.steps.iter().find(|s| s.time == t).unwrap();
            assert!(
                (step.heads[0] - h).abs() < 1e-4,
                "{action} {t} {:?}",
                step.heads
            );
        }
        let plan = optimize_pump_schedule(
            &net,
            NlpFormulation::Nc,
            &Default::default(),
            Default::default(),
        )
        .unwrap();
        for (index, h) in [(2, head), (3, 130.0)] {
            assert!((plan.periods[index].heads[0] - h).abs() < 1e-4);
        }
    }
}

#[test]
fn an_empty_tank_cannot_supply_a_link_simply_because_another_link_fills_it() {
    let net = network(
        "[JUNCTIONS]
J 0 10
[RESERVOIRS]
R 0
[TANKS]
T 15 0 0 10 20 0 *
[PIPES]
L T J 500 150 120 0 OPEN
[PUMPS]
P R T HEAD C
[CURVES]
C 0 40
C 10 30
C 20 0
[OPTIONS]
UNITS LPS
[TIMES]
DURATION 1:00
[END]",
    );
    let err = optimize_pump_schedule(
        &net,
        NlpFormulation::Nc,
        &Default::default(),
        Default::default(),
    )
    .unwrap_err();
    assert!(err.to_string().contains("tank limit"), "{err}");
}

#[test]
fn an_idle_pump_cannot_conjure_pressure_above_its_shutoff_head() {
    let snap = snapshot(&PUMP.replace("J 0 10", "J 0 0"));
    let p = PumpEnergyProblem {
        min_pressure: 150.0,
        ..Default::default()
    };
    assert!(matches!(
        optimize_pump_energy(&snap, NlpFormulation::Nc, &p, Default::default()),
        Err(WaterFlowError::Infeasible(_))
    ));
}

#[test]
fn a_fixed_tank_cannot_supply_its_future_maximum_head() {
    let text = "[JUNCTIONS]
J 0 0
[TANKS]
T 100 5 0 20 20 0 *
[PIPES]
L T J 500 150 120 0 CV
[OPTIONS]
UNITS LPS
[END]";
    let energy = PumpEnergyProblem {
        min_pressure: 110.0,
        ..Default::default()
    };
    let schedule = PumpScheduleProblem {
        energy: energy.clone(),
        periods: Some(1),
        ..Default::default()
    };
    let snap = snapshot(text);
    for f in [NlpFormulation::Nc, NlpFormulation::Ncd] {
        assert!(optimize_pump_energy(&snap, f, &energy, Default::default()).is_err());
        assert!(optimize_pump_schedule(&network(text), f, &schedule, Default::default()).is_err());
    }
    assert!(pump_energy_lower_bound(&snap, &energy, Default::default()).is_err());
    assert!(pump_schedule_lower_bound(&network(text), &schedule, Default::default()).is_err());
}

#[test]
fn unknown_control_targets_reach_all_callers() {
    for line in [
        "LINK MISSING CLOSED AT TIME 1",
        "LINK P OPEN IF NODE MISSING BELOW 7",
    ] {
        let text = PUMP.replace(
            "[OPTIONS]",
            &format!("[CONTROLS]\n{line}\n[TIMES]\nDURATION 1:00\n[OPTIONS]"),
        );
        let args = json!({"text":text}).to_string();
        let parsed = api::call("parse", &args, None).unwrap();
        assert!(parsed.contains("does not define"), "{parsed}");
        for op in [
            "energy",
            "energy_bound",
            "schedule",
            "schedule_bound",
            "simulate",
        ] {
            let error = api::call(op, &args, None).unwrap_err();
            assert!(
                error.contains("does not define") && error.contains("MISSING"),
                "{op}: {error}"
            );
        }
    }
}

#[test]
fn an_idle_parallel_pump_has_zero_flow_and_power_on_a_curve_through_zero() {
    let net = network(
        "[JUNCTIONS]
J 0 10
[RESERVOIRS]
A 100
B 100
[PUMPS]
P A J HEAD C
Q B J HEAD C
[CURVES]
C 0 40
C 10 30
C 20 0
E 0 0
E 10 75
E 20 50
[OPTIONS]
UNITS LPS
[ENERGY]
PUMP P EFFICIENCY E
PUMP Q EFFICIENCY E
GLOBAL EFFICIENCY 75
GLOBAL PATTERN price
PUMP P PRICE 0.7
PUMP Q PRICE 0.5
[PATTERNS]
price 2 0.5 5
[TIMES]
DURATION 0:45
HYDRAULIC TIMESTEP 0:15
PATTERN TIMESTEP 0:15
REPORT TIMESTEP 0:15
[END]",
    );
    let request: PumpScheduleProblem = serde_json::from_value(json!({
        "energy": { "min_pressure": 120, "efficiency": "Network", "speeds": [
            {"pump":"P","min":0.5,"max":1.2},
            {"pump":"Q","min":0.5,"max":1.2}
        ]},
        "prices": "Network",
        "water_costs": [["A", 0.06], ["B", 0.10]]
    }))
    .unwrap();
    for f in [NlpFormulation::Nc, NlpFormulation::Ncd] {
        let day = optimize_pump_schedule(&net, f, &request, Default::default()).unwrap();
        assert_eq!(day.periods.len(), 3);
        let mut idle = 0;
        for state in day.periods {
            assert!(state.residuals.max_balance_residual < 1e-9);
            for (id, watts) in state.pump_power {
                let i = day.links.iter().position(|link| *link == id).unwrap();
                if state.flows[i].abs() <= 1e-9 {
                    assert_eq!(state.flows[i], 0.0);
                    assert_eq!(watts, 0.0);
                    idle += 1;
                }
            }
        }
        assert!(idle > 0);
    }
}

#[test]
fn empty_networks_never_reach_a_numeric_solver() {
    for text in ["", "[END]"] {
        let args = json!({"text":text}).to_string();
        for op in [
            "parse",
            "simulate",
            "energy",
            "energy_bound",
            "schedule",
            "schedule_bound",
        ] {
            let error = api::call(op, &args, None).unwrap_err();
            assert!(error.contains("no nodes"), "{op}: {error}");
        }
    }
    for text in [
        "[RESERVOIRS]\nR 10\n[END]",
        "[TANKS]\nT 0 2 1 10 10 0\n[END]",
        "[RESERVOIRS]\nR 10\nS 20\n[PIPES]\nP R S 100 150 120 0 CLOSED\n[END]",
    ] {
        let args = json!({"text":text,"options":{"method":"Content"}}).to_string();
        assert!(api::call("simulate", &args, None)
            .unwrap_err()
            .contains("open link"));
        for op in ["energy", "energy_bound", "schedule", "schedule_bound"] {
            let _result = api::call(op, &json!({"text":text}).to_string(), None);
        }
    }
}

#[test]
fn preview_identifies_a_volume_curve_before_simulation() {
    let text = "[TANKS]\nT 0 2 1 10 10 0 VC\n[CURVES]\nVC 1 10\nVC 10 100\n[END]";
    let args = json!({"text":text}).to_string();
    let preview = api::call("parse", &args, None).unwrap();
    let value: serde_json::Value = serde_json::from_str(&preview).unwrap();
    assert!(value["unsupported"]
        .as_str()
        .unwrap()
        .contains("volume curve"));
    assert!(api::call("simulate", &args, None)
        .unwrap_err()
        .contains("volume curve"));
}

#[test]
fn a_failed_snapshot_cannot_return_links_without_nodes() {
    let text = "[JUNCTIONS]\nJ 10 5\n[RESERVOIRS]\nR 20\n[VALVES]\nV R J 150 GPV drop 0\n[CURVES]\ndrop 0 0\ndrop 20 15\n[OPTIONS]\nUNITS LPS\n[END]";
    let error = api::call("parse", &json!({"text":text}).to_string(), None).unwrap_err();
    assert!(
        error.contains("general purpose valve") && error.contains("V"),
        "{error}"
    );
}
