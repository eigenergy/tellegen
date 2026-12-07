//! Solve the synthetic Austin, Texas trunk network for its check report
//! (`node scripts/datasets/texas-water.mjs --check` runs this).
//!
//! ```text
//! cargo run --release -p tellegen-water --features pounce --example texas_water_check -- texas-water.inp [simulate|flat|two-level]...
//! ```
//!
//! With names after the file, only those parts run.
//!
//! Prints one JSON document: the 24 hour simulation with every step's
//! heads, flows and residuals, and pump schedules on NC under a flat tariff
//! and a two-level tariff, each with its time to solve or its error.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

use powerio_water::inp::read_inp;
use powerio_water::model::{LinkStatus, StatusOverride};
use serde_json::{json, Value};
use tellegen_water::{
    optimize_pump_schedule_with, simulate, EfficiencyModel, EnergyPrices, Flow, NlpFormulation,
    Progress, ProgressSink, PumpEnergyProblem, PumpScheduleProblem, PumpSpeedRange,
    SimulationOptions, WaterNlpOptions,
};

/// Relative speed range of every scheduled pump.
const SPEEDS: (f64, f64) = (0.7, 1.2);
/// Two-level tariff, per kWh: low from 22:00 to 08:00, high otherwise.
const LOW: f64 = 0.03;
const HIGH: f64 = 0.06;
/// Flat tariff, per kWh: the two-level tariff's mean over the day.
const FLAT: f64 = (10.0 * LOW + 14.0 * HIGH) / 24.0;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let path = args
        .first()
        .expect("usage: texas_water_check <file.inp> [part]...");
    let run = |part: &str| args.len() == 1 || args[1..].iter().any(|a| a == part);
    let text = std::fs::read_to_string(path).expect("read the network");
    let net = read_inp(&text).expect("parse the network").network;

    let simulation = if run("simulate") {
        let start = Instant::now();
        let sim = simulate(&net, SimulationOptions::default());
        let simulate_s = start.elapsed().as_secs_f64();
        match sim {
            Ok(s) => json!({ "ok": true, "seconds": simulate_s, "result": s }),
            Err(e) => json!({ "ok": false, "seconds": simulate_s, "error": e.to_string() }),
        }
    } else {
        Value::Null
    };

    // Every pump open at the start is scheduled; closed ones stay closed.
    let closed: Vec<&str> = net
        .status
        .iter()
        .filter(|(_, s)| matches!(s, StatusOverride::Status(LinkStatus::Closed)))
        .map(|(id, _)| id.as_str())
        .collect();
    let speeds: Vec<PumpSpeedRange> = net
        .pumps
        .iter()
        .filter(|p| !closed.contains(&p.id.as_str()))
        .map(|p| PumpSpeedRange {
            pump: p.id.clone(),
            min: SPEEDS.0,
            max: SPEEDS.1,
        })
        .collect();
    let two_level: Vec<f64> = (0..24)
        .map(|h| if (8..22).contains(&h) { HIGH } else { LOW })
        .collect();
    let mut schedules = Vec::new();
    let flat = EnergyPrices::PerPeriod(vec![FLAT; 24]);
    let default = WaterNlpOptions::default();
    let loose = WaterNlpOptions {
        tolerance: 1e-8,
        ..default
    };
    // The defaults under both tariffs, then both with a looser tolerance and
    // the flat tariff with the exact product alone (a measurement override,
    // `tuning`), which show where the default solves spend their time.
    let exact = [("complementarity_strategy".to_owned(), "exact".to_owned())];
    for (name, prices, options, overrides) in [
        ("flat", flat.clone(), default, &[][..]),
        (
            "two-level",
            EnergyPrices::PerPeriod(two_level.clone()),
            default,
            &[][..],
        ),
        ("flat, tolerance 1e-8", flat.clone(), loose, &[][..]),
        (
            "two-level, tolerance 1e-8",
            EnergyPrices::PerPeriod(two_level.clone()),
            loose,
            &[][..],
        ),
        ("flat, exact product", flat, default, &exact[..]),
    ] {
        if !run(name) {
            continue;
        }
        let problem = PumpScheduleProblem {
            energy: PumpEnergyProblem {
                efficiency: EfficiencyModel::Network,
                min_pressure: 0.0,
                pressure_overrides: Vec::new(),
                speeds: speeds.clone(),
            },
            prices,
            ..PumpScheduleProblem::default()
        };
        let start = Instant::now();
        // The phases POUNCE's driver went through, with the seconds and
        // iterations each took, so a slow or failed stage is visible.
        let phases: Rc<RefCell<Vec<Value>>> = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&phases);
        let sink: ProgressSink = Rc::new(RefCell::new(move |p: &Progress| {
            let mut log = log.borrow_mut();
            match p {
                Progress::Phase(name) => log.push(json!({
                    "phase": name, "at": start.elapsed().as_secs_f64(), "iterations": 0
                })),
                Progress::Iteration { .. } => {
                    if let Some(last) = log.last_mut() {
                        last["iterations"] = json!(last["iterations"].as_i64().unwrap_or(0) + 1);
                    }
                }
                _ => {}
            }
            Flow::Continue
        }));
        let solved = tellegen_water::tuning::with_pounce_options(overrides, || {
            optimize_pump_schedule_with(&net, NlpFormulation::Nc, &problem, options, &sink)
        });
        let seconds = start.elapsed().as_secs_f64();
        let phases = phases.borrow().clone();
        schedules.push(match solved {
            Ok(s) => json!({
                "tariff": name, "tolerance": options.tolerance, "ok": true, "seconds": seconds, "phases": phases,
                "energy_kwh": s.energy_kwh, "cost": s.cost,
                "iterations": s.iterations, "stage": s.stage,
                "max_tank_residual": s.max_tank_residual,
                "periods": s.periods.iter().map(|p| json!({
                    "time": p.time,
                    "speeds": p.speeds,
                    "pump_power": p.pump_power,
                    "residuals": p.residuals,
                })).collect::<Vec<Value>>(),
                "tanks": s.tanks,
            }),
            Err(e) => json!({ "tariff": name, "ok": false, "seconds": seconds, "phases": phases, "error": e.to_string() }),
        });
    }

    let report = json!({
        "speeds": SPEEDS,
        "tariffs": { "flat": FLAT, "two-level": { "low": LOW, "high": HIGH, "high_hours": "08:00 to 22:00", "prices": two_level } },
        "simulation": simulation,
        "schedules": schedules,
    });
    println!("{report}");
}
