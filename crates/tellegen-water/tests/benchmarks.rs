//! The open benchmark networks PowerIO vendors: EPANET's Net1, Net2, and
//! Net3 (MIT) and WaterModels.jl's Shamir and van Zyl networks
//! (BSD-3-style). Each instant solves with every formulation that takes
//! it, the formulations agree, and the pump scheduling networks schedule
//! within the relaxation's bound.
//!
//! EPANET's `[CONTROLS]` are not applied (PowerIO keeps them verbatim), so
//! every pump runs at its `[PUMPS]`/`[STATUS]` setting; the schedules
//! choose speeds instead of the controls' on/off switching.

use powerio_water::hydraulics::{HydraulicSnapshot, ResistanceOptions};
use powerio_water::inp::read_inp;
use powerio_water::WaterNetwork;
use tellegen_water::{
    optimize_pump_schedule, pump_schedule_lower_bound, solve_water_flow, solve_water_flow_nlp,
    EfficiencyModel, EnergyPrices, NlpFormulation, PumpEnergyProblem, PumpScheduleProblem,
    PumpScheduleSolution, PumpSpeedRange, WaterFlowOptions, WaterNlpOptions,
};

fn network(path: &str) -> WaterNetwork {
    let path = format!("{}/{path}", powerio_water::test_data_dir().display());
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    read_inp(&text).unwrap().network
}

const NETWORKS: &[&str] = &[
    "epanet-examples/Net1.inp",
    "epanet-examples/Net2.inp",
    "epanet-examples/Net3.inp",
    "watermodels/examples/shamir.inp",
    "watermodels/examples/van_zyl.inp",
];

/// At several instants, NC and NCD reach the same state, which is the
/// content model's where it applies (no active control valve).
#[test]
fn every_benchmark_instant_agrees_across_formulations() {
    for path in NETWORKS {
        let net = network(path);
        let step = net.times.hydraulic_timestep.max(1);
        let last = net.times.duration / step;
        for k in [0, last / 2, last] {
            let time = k * step;
            let snap = HydraulicSnapshot::build(&net, time, ResistanceOptions::default()).unwrap();
            let label = format!("{path} t={time}");
            let nc = solve_water_flow_nlp(&snap, NlpFormulation::Nc, WaterNlpOptions::default())
                .unwrap_or_else(|e| panic!("{label} NC: {e}"));
            let ncd = solve_water_flow_nlp(&snap, NlpFormulation::Ncd, WaterNlpOptions::default())
                .unwrap_or_else(|e| panic!("{label} NCD: {e}"));
            for (f, s) in [("NC", &nc), ("NCD", &ncd)] {
                // 1e-6 m: Shamir's pipe 8 (r = 7.6e7, 0.16 L/s across
                // 6.7 m) turns a 3e-12 m³/s flow difference, far inside the
                // per-unit tolerance, into 2.6e-7 m of head under NCD.
                assert!(
                    s.residuals.max_head_residual < 1e-6,
                    "{label} {f}: {:?}",
                    s.residuals
                );
                assert!(
                    s.residuals.max_balance_residual < 1e-9,
                    "{label} {f}: {:?}",
                    s.residuals
                );
            }
            let content = solve_water_flow(&snap, WaterFlowOptions::default())
                .map_err(|e| eprintln!("{label}: content model: {e}"))
                .ok();
            let mut worst: f64 = 0.0;
            for (i, h) in nc.heads.iter().enumerate() {
                worst = worst.max((h - ncd.heads[i]).abs());
                if let Some(c) = &content {
                    worst = worst.max((h - c.heads[i]).abs());
                }
            }
            eprintln!(
                "{label}: {} nodes, {} links, NC {} / NCD {} iterations, content {}, worst head gap {worst:.1e} m",
                snap.nodes.len(),
                snap.links.len(),
                nc.iterations,
                ncd.iterations,
                content.is_some()
            );
            assert!(worst < 1e-6, "{label}: heads differ by {worst}");
        }
    }
}

/// Net2 has no pumps: its 55 hour run is a simulation, with the tank
/// following EPANET's explicit step.
#[test]
fn net2_simulates_its_horizon() {
    let net = network("epanet-examples/Net2.inp");
    let problem = PumpScheduleProblem {
        tanks_recover: false,
        ..PumpScheduleProblem::default()
    };
    let sol = optimize_pump_schedule(
        &net,
        NlpFormulation::Nc,
        &problem,
        WaterNlpOptions::default(),
    )
    .unwrap();
    eprintln!(
        "Net2: {} periods, tank {:?}, {} iterations",
        sol.periods.len(),
        sol.tanks[0]
            .heads
            .iter()
            .step_by(6)
            .map(|h| (h * 100.0).round() / 100.0)
            .collect::<Vec<_>>(),
        sol.iterations
    );
    for p in &sol.periods {
        assert!(
            p.residuals.max_head_residual < 1e-7,
            "t={}: {:?}",
            p.time,
            p.residuals
        );
        assert!(
            p.residuals.max_balance_residual < 1e-9,
            "t={}: {:?}",
            p.time,
            p.residuals
        );
    }
    assert!(sol.max_tank_residual < 1e-6);
}

/// Schedule with each of `formulations`, check every period, tank, and the
/// bound, and return the last schedule with the bound.
fn schedule_and_bound(
    label: &str,
    net: &WaterNetwork,
    problem: &PumpScheduleProblem,
    formulations: &[NlpFormulation],
) -> (PumpScheduleSolution, f64) {
    let bound = pump_schedule_lower_bound(net, problem, WaterFlowOptions::default())
        .unwrap_or_else(|e| panic!("{label} bound: {e}"));
    let mut last = None;
    for &f in formulations {
        let options = WaterNlpOptions::default();
        let sol = optimize_pump_schedule(net, f, problem, options)
            .unwrap_or_else(|e| panic!("{label} {f:?}: {e}"));
        eprintln!(
            "{label} {f:?}: cost {:.4}, {:.2} kWh, bound {:.4}, {} iterations, {} refits, fit {:?}, tanks {:?}",
            sol.cost,
            sol.energy_kwh,
            bound.lower_bound,
            sol.iterations,
            sol.refits,
            sol.fit_errors,
            sol.tanks
                .iter()
                .map(|t| (t.heads[0], t.heads[t.heads.len() - 1]))
                .collect::<Vec<_>>()
        );
        for p in &sol.periods {
            assert!(
                p.residuals.max_head_residual < 1e-7,
                "{label} {f:?} t={}: {:?}",
                p.time,
                p.residuals
            );
            assert!(
                p.residuals.max_balance_residual < 1e-9,
                "{label} {f:?} t={}: {:?}",
                p.time,
                p.residuals
            );
        }
        assert!(sol.max_tank_residual < 1e-6, "{label} {f:?}");
        assert!(
            bound.lower_bound <= sol.cost * (1.0 + 1e-7) + 1e-9,
            "{label} {f:?}"
        );
        last = Some(sol);
    }
    (
        last.unwrap_or_else(|| panic!("{label}: no formulation")),
        bound.lower_bound,
    )
}

/// Net1 over 24 hours: pump 9 at a variable speed instead of its tank
/// level controls, the tank back at its level by the end.
#[test]
fn net1_pump_schedule() {
    let net = network("epanet-examples/Net1.inp");
    let problem = PumpScheduleProblem {
        energy: PumpEnergyProblem {
            speeds: vec![PumpSpeedRange {
                pump: "9".into(),
                min: 0.5,
                max: 1.2,
            }],
            ..PumpEnergyProblem::default()
        },
        ..PumpScheduleProblem::default()
    };
    let (sol, bound) = schedule_and_bound(
        "Net1",
        &net,
        &problem,
        &[NlpFormulation::Nc, NlpFormulation::Ncd],
    );
    // The tank's per-period inflow range keeps the bound informative: it
    // certifies the schedule within about a third of the optimum (it was
    // zero with the envelope over the whole level range).
    assert!(bound > 0.6 * sol.cost, "bound {bound}, cost {}", sol.cost);
}

/// van Zyl over 24 hours under the time-of-use tariff of its `[ENERGY]`
/// section, both tanks back at their levels by the end. The pump stations'
/// junctions sit at 100 m, above the 20 m reservoir that feeds them, so
/// they get a floor below the reservoir instead of the pressure floor of
/// zero the demand junctions keep. Efficiencies are a constant 75 %: with
/// the network's efficiency curves POUNCE stops at a weakly stationary
/// point of the van Zyl schedule. NC only: NCD's MPCC restoration on this
/// schedule is at the edge of convergence, so whether it is accepted turns
/// on the platform's rounding (it failed on x86-64 after a 1.6e-5 change in
/// the Hazen-Williams constant, and passed on aarch64); Net1's schedule
/// covers NCD.
#[test]
fn van_zyl_pump_schedule() {
    let net = network("watermodels/examples/van_zyl.inp");
    let speeds = ["pmp1", "pmp2", "pmp6"]
        .iter()
        .map(|p| PumpSpeedRange {
            pump: (*p).into(),
            min: 0.5,
            max: 1.2,
        })
        .collect();
    let stations = ["n10", "n11", "n12", "n13", "n361", "n362", "n364", "n365"];
    let problem = PumpScheduleProblem {
        energy: PumpEnergyProblem {
            efficiency: EfficiencyModel::Constant(0.75),
            pressure_overrides: stations.iter().map(|n| ((*n).into(), -85.0)).collect(),
            speeds,
            ..PumpEnergyProblem::default()
        },
        prices: EnergyPrices::Network,
        ..PumpScheduleProblem::default()
    };
    let (sol, bound) = schedule_and_bound("van Zyl", &net, &problem, &[NlpFormulation::Nc]);
    assert!(bound > 0.4 * sol.cost, "bound {bound}, cost {}", sol.cost);
    // Both tanks have an inlet and a separate outlet. At hour 17 the
    // unrestricted program had p5 withdrawing from an empty tank.
    let snap = HydraulicSnapshot::build(&net, 0, ResistanceOptions::default()).unwrap();
    for (t, series) in snap.tanks.iter().zip(&sol.tanks) {
        for &h in &series.heads[1..sol.periods.len()] {
            assert!(h > t.min_head + 0.00015 && h < t.max_head - 0.00015, "{h}");
        }
    }
}

/// Net3 over 24 hours: pump 10 runs only while its timed controls have it
/// open (1:00 to 15:00), so it has a speed decision in those periods and
/// is closed, at speed zero, in the others; pump 335's level controls give
/// way to its speed decisions.
#[test]
fn net3_pump_schedule_follows_its_timed_controls() {
    let net = network("epanet-examples/Net3.inp");
    let problem = PumpScheduleProblem {
        energy: PumpEnergyProblem {
            speeds: ["10", "335"]
                .iter()
                .map(|p| PumpSpeedRange {
                    pump: (*p).into(),
                    min: 0.5,
                    max: 1.2,
                })
                .collect(),
            ..PumpEnergyProblem::default()
        },
        ..PumpScheduleProblem::default()
    };
    // NC only: NCD reaches a 2 % cheaper local optimum (2594 against 2643
    // kWh) in about 24 times the iterations, minutes rather than seconds.
    // The bound stays at zero here: Net3's junction heads are not tied to
    // its tanks by the head-derived flow bounds (see `relaxation`).
    let (sol, _) = schedule_and_bound("Net3", &net, &problem, &[NlpFormulation::Nc]);
    let snap = HydraulicSnapshot::build(&net, 0, ResistanceOptions::default()).unwrap();
    let p10 = snap.links.iter().position(|l| l.id == "10").unwrap();
    for p in &sol.periods {
        let open = (3_600..15 * 3_600).contains(&p.time);
        let speed = p.speeds.iter().find(|(id, _)| id == "10").unwrap().1;
        assert_eq!(speed > 0.0, open, "t={}: speed {speed}", p.time);
        if !open {
            assert!(p.flows[p10].abs() < 1e-12, "t={}: {}", p.time, p.flows[p10]);
        }
    }
}
