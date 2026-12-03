//! The water benchmark runner: times each stage of tellegen-water on a
//! corpus of EPANET networks, under named POUNCE configurations, and writes
//! one JSON line per (network, task, configuration).
//!
//! ```text
//! cargo run --release -p tellegen-water --example water_bench -- \
//!     --corpus validation/water-bench/corpus.txt --out results.jsonl \
//!     [--tasks read,gga,content,nc,ncd,simulate,schedule] \
//!     [--config NAME:option=value,option=value]... \
//!     [--deadline 120] [--threads 1] [--reference DIR] [--only LABEL]
//! ```
//!
//! The corpus lists one network per line, `label path`, `#` for comments.
//! A configuration names POUNCE options set on every solve
//! (`tellegen_water::tuning`); `default` (no options) always runs first.
//! `--deadline` stops a solve or simulation after that many seconds
//! through the progress sink, so one hard network cannot hang the run; the
//! record says it stopped. `--threads 1` pins FERAL and rayon to one thread,
//! as the browser runs. With `--reference DIR`, each network's EPANET heads
//! at t = 0 (`DIR/<label>.t0_heads.json`, from `reference.py`) are compared
//! with each solve's, and with the simulation's first instant.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Write;
use std::rc::Rc;
use std::time::Instant;

use serde_json::{json, Value};
use tellegen_water::powerio_water::hydraulics::{HydraulicSnapshot, ResistanceOptions};
use tellegen_water::powerio_water::inp::read_inp;
use tellegen_water::{
    optimize_pump_schedule_with, simulate_with, solve_water_flow, solve_water_flow_nlp_with, Flow,
    NlpFormulation, Progress, ProgressSink, PumpEnergyProblem, PumpScheduleProblem, PumpSpeedRange,
    SimulationOptions, StepSolver, WaterFlowOptions, WaterNlpOptions,
};

struct Args {
    corpus: Vec<(String, String)>,
    out: Option<String>,
    tasks: Vec<String>,
    configs: Vec<(String, Vec<(String, String)>)>,
    deadline: f64,
    reference: Option<String>,
    only: Option<String>,
}

/// A corpus path with a leading `$NAME/` taken from the environment;
/// `$POWERIO_WATER_DATA` defaults to the networks PowerIO ships with
/// `powerio-water` (EPANET's examples, WaterModels.jl's networks). An unset
/// variable leaves the path as written, so the read reports it.
fn expand(path: &str) -> String {
    let Some(rest) = path.strip_prefix('$') else {
        return path.to_owned();
    };
    let (name, tail) = rest.split_once('/').unwrap_or((rest, ""));
    let root = std::env::var(name).ok().or_else(|| {
        (name == "POWERIO_WATER_DATA").then(|| powerio_water::test_data_dir().display().to_string())
    });
    match root {
        Some(root) => format!("{root}/{tail}"),
        None => path.to_owned(),
    }
}

fn parse_args() -> Args {
    let mut a = Args {
        corpus: Vec::new(),
        out: None,
        tasks: [
            "read", "gga", "content", "nc", "ncd", "simulate", "schedule",
        ]
        .map(String::from)
        .to_vec(),
        configs: vec![("default".into(), Vec::new())],
        deadline: 120.0,
        reference: None,
        only: None,
    };
    let mut it = std::env::args().skip(1);
    while let Some(flag) = it.next() {
        let mut value = || it.next().unwrap_or_else(|| panic!("{flag} needs a value"));
        match flag.as_str() {
            "--corpus" => {
                let path = value();
                let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
                for line in text.lines() {
                    let line = line.trim();
                    if line.is_empty() || line.starts_with('#') {
                        continue;
                    }
                    let (label, file) = line.split_once(char::is_whitespace).expect("label path");
                    a.corpus.push((label.to_owned(), expand(file.trim())));
                }
            }
            "--out" => a.out = Some(value()),
            "--tasks" => a.tasks = value().split(',').map(str::to_owned).collect(),
            "--config" => {
                let spec = value();
                let (name, opts) = spec.split_once(':').unwrap_or((spec.as_str(), ""));
                let opts = opts
                    .split(',')
                    .filter(|s| !s.is_empty())
                    .map(|kv| {
                        let (k, v) = kv.split_once('=').expect("option=value");
                        (k.to_owned(), v.to_owned())
                    })
                    .collect();
                a.configs.push((name.to_owned(), opts));
            }
            "--deadline" => a.deadline = value().parse().expect("seconds"),
            "--threads" => {
                let n = value();
                // Before any rayon pool exists: FERAL reads these at first use.
                unsafe {
                    std::env::set_var("RAYON_NUM_THREADS", &n);
                    if n == "1" {
                        std::env::set_var("FERAL_PARALLEL", "0");
                    }
                }
            }
            "--reference" => a.reference = Some(value()),
            "--only" => a.only = Some(value()),
            other => panic!("unknown flag {other}"),
        }
    }
    a
}

/// What a deadline sink saw: iterations, whether it stopped the run, and
/// the first phases.
type SinkState = Rc<RefCell<(usize, bool, Vec<String>)>>;

/// A progress sink that counts iterations and stops at the deadline.
fn deadline_sink(seconds: f64) -> (ProgressSink, SinkState) {
    let state = Rc::new(RefCell::new((0usize, false, Vec::new())));
    let s = Rc::clone(&state);
    let start = Instant::now();
    let sink: ProgressSink = Rc::new(RefCell::new(move |p: &Progress| {
        let mut st = s.borrow_mut();
        let verbose = std::env::var("BENCH_VERBOSE").is_ok();
        match p {
            Progress::Iteration {
                iteration,
                primal_infeasibility,
                restoration,
                ..
            } => {
                st.0 += 1;
                if verbose && st.0 % 50 == 0 {
                    eprintln!("  [{:.0} s] iteration {} (in phase {iteration}) infeasibility {primal_infeasibility:.1e}{}", start.elapsed().as_secs_f64(), st.0, if *restoration { " restoration" } else { "" });
                }
            }
            Progress::Phase(name) => {
                if verbose {
                    eprintln!("  [{:.0} s] {name}", start.elapsed().as_secs_f64());
                }
                if st.2.len() < 12 {
                    st.2.push(name.chars().take(80).collect());
                }
            }
            _ => {}
        }
        if start.elapsed().as_secs_f64() > seconds {
            st.1 = true;
            Flow::Stop
        } else {
            Flow::Continue
        }
    }));
    (sink, state)
}

fn max_head_gap(ids: &[String], heads: &[f64], reference: &HashMap<String, f64>) -> Option<f64> {
    let mut worst: Option<f64> = None;
    for (id, h) in ids.iter().zip(heads) {
        if let Some(r) = reference.get(id) {
            let d = (h - r).abs();
            worst = Some(worst.map_or(d, |w: f64| w.max(d)));
        }
    }
    worst
}

fn main() {
    let args = parse_args();
    let mut out: Box<dyn Write> = match &args.out {
        Some(p) => Box::new(
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(p)
                .unwrap_or_else(|e| panic!("{p}: {e}")),
        ),
        None => Box::new(std::io::stdout()),
    };
    let threads = std::env::var("RAYON_NUM_THREADS").unwrap_or_else(|_| "auto".into());
    let mut emit = |record: Value| {
        writeln!(out, "{record}").unwrap();
        out.flush().unwrap();
        eprintln!("{record}");
    };
    let has = |t: &str| args.tasks.iter().any(|x| x == t);
    for (label, path) in &args.corpus {
        if args.only.as_deref().is_some_and(|o| o != label) {
            continue;
        }
        let base = json!({ "network": label, "threads": threads });
        let with = |mut v: Value, extra: Value| {
            for (k, x) in extra.as_object().unwrap() {
                v[k] = x.clone();
            }
            v
        };
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) => {
                emit(with(
                    base.clone(),
                    json!({ "task": "read", "ok": false, "error": e.to_string() }),
                ));
                continue;
            }
        };
        let t = Instant::now();
        let net = match read_inp(&text) {
            Ok(r) => r.network,
            Err(e) => {
                emit(with(
                    base.clone(),
                    json!({ "task": "read", "ok": false, "error": e.to_string() }),
                ));
                continue;
            }
        };
        let read_s = t.elapsed().as_secs_f64();
        let t = Instant::now();
        let snap = HydraulicSnapshot::build(&net, 0, ResistanceOptions::default());
        let snap_s = t.elapsed().as_secs_f64();
        let snap = match snap {
            Ok(s) => s,
            Err(e) => {
                emit(with(
                    base.clone(),
                    json!({ "task": "read", "ok": false, "error": format!("snapshot: {e}").chars().take(240).collect::<String>() }),
                ));
                continue;
            }
        };
        let size = json!({
            "nodes": snap.nodes.len(),
            "links": snap.links.len(),
            "pumps": net.pumps.len(),
            "valves": net.valves.len(),
            "tanks": net.tanks.len(),
        });
        if has("read") {
            emit(with(
                base.clone(),
                json!({ "task": "read", "ok": true, "seconds": read_s, "snapshot_seconds": snap_s, "size": size }),
            ));
        }
        let reference: Option<HashMap<String, f64>> = args.reference.as_ref().and_then(|dir| {
            let p = format!("{dir}/{label}.t0_heads.json");
            let v: Value = serde_json::from_str(&std::fs::read_to_string(p).ok()?).ok()?;
            Some(
                v.as_object()?
                    .iter()
                    .filter_map(|(k, x)| Some((k.clone(), x.as_f64()?)))
                    .collect(),
            )
        });
        let ids: Vec<String> = snap.nodes.iter().map(|n| n.id.clone()).collect();

        if has("gga") {
            let t = Instant::now();
            let r = tellegen_water::solve_gga(&snap, tellegen_water::GgaOptions::default(), None);
            let s = t.elapsed().as_secs_f64();
            emit(with(
                base.clone(),
                match r {
                    Ok(sol) => json!({
                        "task": "gga", "config": "default", "ok": true, "seconds": s,
                        "iterations": sol.iterations, "status_changes": sol.status_changes,
                        "max_head_residual": sol.residuals.max_head_residual,
                        "worst_link": sol.residuals.worst_link,
                        "max_balance_residual": sol.residuals.max_balance_residual,
                        "disconnected": sol.disconnected.len(),
                        // Disconnected junctions have no defined head.
                        "epanet_head_gap": reference.as_ref().and_then(|r| {
                            let mut r = r.clone();
                            for &i in &sol.disconnected {
                                r.remove(&ids[i]);
                            }
                            max_head_gap(&ids, &sol.heads, &r)
                        }),
                    }),
                    Err(e) => {
                        json!({ "task": "gga", "config": "default", "ok": false, "seconds": s, "error": e.to_string().chars().take(200).collect::<String>() })
                    }
                },
            ));
        }
        if has("content") {
            let t = Instant::now();
            let r = solve_water_flow(&snap, WaterFlowOptions::default());
            let s = t.elapsed().as_secs_f64();
            emit(with(
                base.clone(),
                match r {
                    Ok(sol) => json!({
                        "task": "content", "config": "default", "ok": true, "seconds": s,
                        "iterations": sol.iterations, "newton_iterations": sol.newton_iterations,
                        "max_head_residual": sol.residuals.max_head_residual,
                        "epanet_head_gap": reference.as_ref().and_then(|r| max_head_gap(&ids, &sol.heads, r)),
                    }),
                    Err(e) => {
                        json!({ "task": "content", "config": "default", "ok": false, "seconds": s, "error": e.to_string().chars().take(200).collect::<String>() })
                    }
                },
            ));
        }
        for (cname, copts) in &args.configs {
            tellegen_water::tuning::with_pounce_options(copts, || {
                for (task, f) in [("nc", NlpFormulation::Nc), ("ncd", NlpFormulation::Ncd)] {
                    if !has(task) {
                        continue;
                    }
                    let (sink, state) = deadline_sink(args.deadline);
                    let t = Instant::now();
                    let r = solve_water_flow_nlp_with(&snap, f, WaterNlpOptions::default(), &sink);
                    let s = t.elapsed().as_secs_f64();
                    let st = state.borrow();
                    emit(with(
                        base.clone(),
                        match r {
                            Ok(sol) => json!({
                                "task": task, "config": cname, "ok": true, "seconds": s,
                                "iterations": sol.iterations, "stage": sol.stage, "pairs": sol.pairs,
                                "max_head_residual": sol.residuals.max_head_residual,
                                "max_balance_residual": sol.residuals.max_balance_residual,
                                "epanet_head_gap": reference.as_ref().and_then(|r| max_head_gap(&ids, &sol.heads, r)),
                                "phases": st.2,
                            }),
                            Err(e) => json!({
                                "task": task, "config": cname, "ok": false, "seconds": s,
                                "stopped_at_deadline": st.1, "iterations_seen": st.0, "phases": st.2,
                                "error": e.to_string().chars().take(200).collect::<String>(),
                            }),
                        },
                    ));
                }
                if has("simulate") {
                    let (sink, state) = deadline_sink(args.deadline);
                    let t = Instant::now();
                    let r = simulate_with(&net, SimulationOptions::default(), &sink);
                    let s = t.elapsed().as_secs_f64();
                    let st = state.borrow();
                    emit(with(
                        base.clone(),
                        match r {
                            Ok(sim) => {
                                let nc = sim
                                    .steps
                                    .iter()
                                    .filter(|x| x.solver == StepSolver::Nc)
                                    .count();
                                let gga = sim
                                    .steps
                                    .iter()
                                    .filter(|x| x.solver == StepSolver::Gga)
                                    .count();
                                json!({
                                    "task": "simulate", "config": cname, "ok": true, "seconds": s,
                                    "instants": sim.steps.len(), "nc_instants": nc, "gga_instants": gga, "notes": sim.notes,
                                    "events": sim.events.len(), "stopped": sim.stopped,
                                    "stopped_at_deadline": st.1, "nlp_iterations": st.0,
                                    "duration_h": net.times.duration as f64 / 3600.0,
                                    // The first instant, controls applied, as EPANET's; the
                                    // count apart from 1 cm shows when a few disconnected
                                    // junctions (heads undefined) make the whole gap.
                                    "epanet_head_gap_t0": reference.as_ref().and_then(|r| {
                                        max_head_gap(&sim.nodes, &sim.steps.first()?.heads, r)
                                    }),
                                    "epanet_nodes_over_1cm_t0": reference.as_ref().and_then(|r| {
                                        let heads = &sim.steps.first()?.heads;
                                        Some(sim.nodes.iter().zip(heads).filter(|(id, h)| {
                                            r.get(*id).is_some_and(|x| (*h - x).abs() > 0.01)
                                        }).count())
                                    }),
                                })
                            }
                            Err(e) => {
                                json!({ "task": "simulate", "config": cname, "ok": false, "seconds": s, "stopped_at_deadline": st.1, "error": e.to_string().chars().take(200).collect::<String>() })
                            }
                        },
                    ));
                }
                if has("schedule") && !net.pumps.is_empty() {
                    let problem = PumpScheduleProblem {
                        energy: PumpEnergyProblem {
                            speeds: net
                                .pumps
                                .iter()
                                .map(|p| PumpSpeedRange {
                                    pump: p.id.clone(),
                                    min: 0.5,
                                    max: 1.2,
                                })
                                .collect(),
                            ..PumpEnergyProblem::default()
                        },
                        ..PumpScheduleProblem::default()
                    };
                    let (sink, state) = deadline_sink(args.deadline);
                    let t = Instant::now();
                    let r = optimize_pump_schedule_with(
                        &net,
                        NlpFormulation::Nc,
                        &problem,
                        WaterNlpOptions::default(),
                        &sink,
                    );
                    let s = t.elapsed().as_secs_f64();
                    let st = state.borrow();
                    emit(with(
                        base.clone(),
                        match r {
                            Ok(sol) => json!({
                                "task": "schedule", "config": cname, "ok": true, "seconds": s,
                                "periods": sol.periods.len(), "iterations": sol.iterations,
                                "refits": sol.refits, "energy_kwh": sol.energy_kwh, "stage": sol.stage,
                            }),
                            Err(e) => {
                                json!({ "task": "schedule", "config": cname, "ok": false, "seconds": s, "stopped_at_deadline": st.1, "iterations_seen": st.0, "error": e.to_string().chars().take(200).collect::<String>() })
                            }
                        },
                    ));
                }
            });
        }
    }
}
