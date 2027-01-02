//! Sequential load simulation on small synthetic feeders.
#![cfg(feature = "mc-pf")]
use powerio::McObservationRequest as Request;
use tellegen::{
    McPfOptions, McPfSession, McSimulationChunk, McSimulationOptions, McSimulationSession,
    McSimulationStatus, McStepStatus,
};

fn import(text: &str) -> Result<powerio::PioModule<powerio::McSequentialSimulation>, String> {
    let source = powerio::Source::from_memory("feeder.dss", text.as_bytes().to_vec())
        .unwrap()
        .with_format(powerio::FormatId::new("dss").unwrap());
    powerio::import_dss_sequential_simulation(source).map_err(|e| e.to_string())
}
/// A four-wire feeder with a delta, a wye and a single-phase load on two shapes.
fn feeder(kw: f64, shape: &str) -> String {
    let n = shape.split_whitespace().count();
    format!(
        "clear
new circuit.c basekv=0.4 pu=1 phases=3 bus1=sourcebus
new loadshape.a npts={n} interval=1 mult=({shape})
new loadshape.b npts=3 interval=1 mult=(0.5 0.9 0.2)
new linecode.z nphases=4 r1=0.3 x1=0.1 r0=0.9 x0=0.3 c1=0 c0=0 units=km
new line.l1 bus1=sourcebus.1.2.3.0 bus2=b1.1.2.3.4 phases=4 linecode=z length=0.2 units=km
new line.l2 bus1=b1.1.2.3.4 bus2=b2.1.2.3.4 phases=4 linecode=z length=0.1 units=km
new load.wye bus1=b2.1.2.3.4 phases=3 conn=wye kv=0.4 kw={kw} kvar=4 daily=a model=1
new load.delta bus1=b1.1.2.3 phases=3 conn=delta kv=0.4 kw=9 kvar=3 daily=b model=1
new load.one bus1=b2.2.4 phases=1 kv=0.23094 kw=2 kvar=0.5 daily=a model=2
set mode=daily stepsize=1h number={n}
set controlmode=off
solve
"
    )
}
fn options(edit: impl FnOnce(&mut McSimulationOptions)) -> McSimulationOptions {
    let mut options = McSimulationOptions::default();
    options.power_flow.tolerance = 1e-9;
    edit(&mut options);
    options
}
fn tight() -> McSimulationOptions {
    options(|_| {})
}
const DAY: &str = "0.2 0.6 1.0 0.7 1.4 0.1 0.4";
/// The middle step overloads the feeder; the steps around it are light.
const OVERLOAD: (f64, &str) = (600.0, "0.1 1.0 0.1");

fn session(text: &str, options: McSimulationOptions) -> McSimulationSession {
    McSimulationSession::from_module(&import(text).unwrap(), options).unwrap()
}

fn largest_difference(a: &[f64], b: &[f64]) -> f64 {
    assert_eq!(a.len(), b.len());
    a.iter()
        .zip(b)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0, f64::max)
}

#[test]
fn chunks_equal_single_steps_with_one_factorization() {
    let text = feeder(12.0, DAY);
    let (mut single, mut chunked) = (session(&text, tight()), session(&text, tight()));
    assert_eq!(single.completed_steps(), 0);
    let mut steps = Vec::new();
    while let Some(step) = single.step().unwrap() {
        steps.push(step);
    }
    assert_eq!(chunked.run(0).steps, []);
    let first = chunked.run(3);
    assert_eq!(first.status, McSimulationStatus::Running);
    assert_eq!(chunked.completed_steps(), 3);
    let rest = chunked.run(usize::MAX);
    assert_eq!(rest.status, McSimulationStatus::Finished);
    assert_eq!([first.steps, rest.steps].concat(), steps);
    assert_eq!(steps.len(), 7);
    assert_eq!(single.totals(), chunked.totals());
    assert_eq!(
        single.power_flow().terminal_voltages(),
        chunked.power_flow().terminal_voltages()
    );
    assert_eq!(single.step(), Ok(None));
    for (k, step) in steps.iter().enumerate() {
        assert_eq!(step.schedule.step_index, k as u64);
        assert_eq!(
            step.schedule.sample_time.as_seconds_f64(),
            3600.0 * (k + 1) as f64
        );
        assert_eq!((step.status, step.attempts), (McStepStatus::Converged, 1));
        assert_eq!(step.damping, 1.0);
        assert_eq!(step.iterations, step.summary.iterations);
        assert_eq!(step.summary.factorization_count, 1);
        assert_eq!(step.summary.solve_count, k + 1);
    }
    assert_eq!(single.power_flow().materialization_count(), 0);
}

#[test]
fn every_step_matches_a_fresh_power_flow() {
    let mut run = session(&feeder(12.0, DAY), tight());
    let mut seen = Vec::new();
    while let Some(step) = run.step().unwrap() {
        let (instance, _) = run
            .simulation()
            .to_mc_ac_pf_at(step.schedule.sample_time)
            .unwrap();
        let fresh = McPfSession::new(instance, tight().power_flow).unwrap();
        assert_eq!(fresh.terminal_ids(), run.power_flow().terminal_ids());
        let voltages = run.power_flow().terminal_voltages();
        let difference = largest_difference(&voltages, &fresh.terminal_voltages());
        assert!(difference < 1e-7, "step {step:?}: {difference} V");
        // Each load branch carries its own scheduled power.
        for (now, expected) in run
            .power_flow()
            .load_branches()
            .iter()
            .zip(fresh.load_branches())
        {
            assert_eq!((&now.load, now.branch), (&expected.load, expected.branch));
            assert!((now.p_w - expected.p_w).abs() < 1e-9);
            assert!((now.q_var - expected.q_var).abs() < 1e-9);
        }
        seen.push(voltages);
    }
    assert!(largest_difference(&seen[4], &seen[5]) > 1.0);
}

/// The compensation matrix comes from the first step's loads, which are zero.
#[test]
fn a_study_can_start_without_load() {
    let mut run = session(&feeder(12.0, "0 0.5 1.4 0 1.0"), tight());
    while let Some(step) = run.step().unwrap() {
        assert_eq!(step.status, McStepStatus::Converged, "{step:?}");
        let (instance, _) = run
            .simulation()
            .to_mc_ac_pf_at(step.schedule.sample_time)
            .unwrap();
        let fresh = McPfSession::new(instance, tight().power_flow).unwrap();
        let difference = largest_difference(
            &run.power_flow().terminal_voltages(),
            &fresh.terminal_voltages(),
        );
        assert!(difference < 1e-7, "{difference} V");
    }
}

#[test]
fn a_step_that_needs_lower_damping_says_so_and_the_next_returns_to_normal() {
    let mut run = session(&feeder(OVERLOAD.0, OVERLOAD.1), tight());
    let chunk = run.run(3);
    assert_eq!(chunk.status, McSimulationStatus::Finished);
    let used: Vec<_> = chunk
        .steps
        .iter()
        .map(|s| (s.status, s.attempts, s.damping))
        .collect();
    assert_eq!(
        used,
        [
            (McStepStatus::Converged, 1, 1.0),
            (McStepStatus::ConvergedWithLowerDamping, 2, 0.5),
            (McStepStatus::Converged, 1, 1.0),
        ]
    );
    assert_eq!(run.power_flow().options(), tight().power_flow);
    assert_eq!(run.power_flow().factorization_count(), 1);

    // The damped step solves the same equations as a damped fresh power flow.
    let mut run = session(&feeder(OVERLOAD.0, OVERLOAD.1), tight());
    let step = run.run(2).steps.pop().unwrap();
    let (instance, _) = run
        .simulation()
        .to_mc_ac_pf_at(step.schedule.sample_time)
        .unwrap();
    let options = McPfOptions {
        damping: 0.5,
        max_iterations: 200,
        ..tight().power_flow
    };
    let fresh = McPfSession::new(instance, options).unwrap();
    let difference = largest_difference(
        &run.power_flow().terminal_voltages(),
        &fresh.terminal_voltages(),
    );
    assert!(difference < 1e-7, "{difference} V");
    // The session and its summary state the options that produced the point.
    assert_eq!(run.power_flow().options(), options);
    let result = run.power_flow().build_result().unwrap();
    assert_eq!(step.summary.load_model, result.load_model);
}

#[test]
fn a_first_step_that_does_not_converge_is_reported() {
    let options = options(|o| {
        o.power_flow.max_iterations = 2;
        o.max_retries = 1;
    });
    let module = import(&feeder(12.0, DAY)).unwrap();
    let error = McSimulationSession::from_module(&module, options).unwrap_err();
    assert!(error.contains("step 0"), "{error}");
    assert!(error.contains("after 4 iterations"), "{error}");
}

#[test]
fn a_failed_step_keeps_the_completed_steps_and_the_last_good_state() {
    let options = options(|o| o.max_retries = 0);
    let text = feeder(OVERLOAD.0, OVERLOAD.1);
    let mut expected = session(&text, options);
    expected.run(1);
    let mut run = session(&text, options);
    let chunk = run.run(3);
    assert_eq!(chunk.steps.len(), 1);
    let McSimulationStatus::Failed(failure) = chunk.status else {
        panic!("{:?}", chunk.status)
    };
    assert_eq!(failure.step_index, 1);
    assert_eq!(failure.sample_time_s, 7200.0);
    assert_eq!(failure.damping, [1.0]);
    assert!(failure.message.contains("did not converge"), "{failure}");
    assert_eq!(run.completed_steps(), 1);
    let (kept, good) = (run.power_flow(), expected.power_flow());
    assert_eq!(kept.terminal_voltages(), good.terminal_voltages());
    assert_eq!(kept.summary(), good.summary());
    assert_eq!(kept.load_branches(), good.load_branches());
    // The run stays stopped and repeats the same failure.
    assert_eq!(run.step(), Err(failure.clone()));
    assert_eq!(run.run(5).steps, []);
    assert_eq!(run.status(), McSimulationStatus::Failed(failure));
}

#[test]
fn unsupported_inputs_and_settings_are_refused() {
    let base = feeder(12.0, DAY);
    for (device, reason) in [
        (
            "new generator.g bus1=b1 phases=3 kv=0.4 kw=3 model=1",
            "generator",
        ),
        (
            "new storage.s bus1=b1 phases=3 kv=0.4 kwrated=3",
            "capability",
        ),
    ] {
        let text = base.replace("set mode=daily", &format!("{device}\nset mode=daily"));
        let error = import(&text).unwrap_err().to_lowercase();
        assert!(error.contains(reason), "{error}");
    }
    let error = import(&base.replace("controlmode=off", "controlmode=static")).unwrap_err();
    assert!(error.to_lowercase().contains("control"), "{error}");

    let module = import(&base).unwrap();
    for (options, reason) in [
        (options(|o| o.max_retries = 11), "retries"),
        (options(|o| o.power_flow.damping = 0.0), "invalid"),
    ] {
        let error = McSimulationSession::from_module(&module, options).unwrap_err();
        assert!(error.contains(reason), "{error}");
    }
    let valid = module.value();
    let mut settings = valid.settings().clone();
    settings.step_count = 0;
    let empty = powerio::McSequentialSimulation::new(
        valid.network().clone(),
        valid.load_profiles().to_vec(),
        valid.growth_profiles().to_vec(),
        valid.bindings().to_vec(),
        settings,
        Vec::new(),
    )
    .unwrap();
    let error = McSimulationSession::new(empty, tight()).unwrap_err();
    assert!(error.contains("no steps"), "{error}");
}

#[test]
fn steps_round_trip_as_json() {
    let chunk = session(&feeder(OVERLOAD.0, OVERLOAD.1), tight()).run(3);
    let text = serde_json::to_string(&chunk).unwrap();
    assert_eq!(
        serde_json::from_str::<McSimulationChunk>(&text).unwrap(),
        chunk
    );
}

/// Every kind of recorded value, on the feeder's own equipment.
fn all_requests() -> Vec<Request> {
    vec![
        Request::AllTerminalVoltages,
        Request::SummaryEnergyAndLosses,
        Request::SourcePowers {
            sources: vec!["source".into()],
        },
        Request::LineFlows {
            lines: vec!["l1".into(), "l2".into()],
        },
        Request::LoadPowers {
            loads: vec!["wye".into(), "delta".into(), "one".into()],
        },
    ]
}

#[test]
fn recorded_values_are_those_of_the_full_result() {
    let mut run = session(&feeder(12.0, DAY), tight());
    run.observe(&all_requests()).unwrap();
    let labels: Vec<String> = run.channels().iter().map(ToString::to_string).collect();
    let mut unique = labels.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), labels.len());
    assert!(labels.contains(&"voltage_v[b2.4]".to_owned()), "{labels:?}");
    assert!(labels.contains(&"p_w[line.l1:b1.2]".to_owned()));
    while let Some(step) = run.step().unwrap() {
        assert_eq!(step.values.len(), labels.len());
        let result = run.power_flow().build_result().unwrap();
        // Sum the detailed result's ports into the same columns.
        let mut expected = std::collections::BTreeMap::new();
        for t in &result.terminals {
            let v = t.voltage;
            expected.insert(
                format!("voltage_v[{}.{}]", t.bus, t.terminal),
                v.re.hypot(v.im),
            );
        }
        let mut currents = std::collections::BTreeMap::<String, (f64, f64)>::new();
        let mut add = |site: String, power: tellegen::McComplex, current: tellegen::McComplex| {
            *expected.entry(format!("p_w[{site}]")).or_insert(0.0) += power.re;
            *expected.entry(format!("q_var[{site}]")).or_insert(0.0) += power.im;
            let sum = currents.entry(format!("current_a[{site}]")).or_default();
            *sum = (sum.0 + current.re, sum.1 + current.im);
        };
        for p in &result.element_ports {
            let site = format!("{}.{}:{}.{}", p.kind, p.element, p.bus, p.terminal);
            add(site, p.power_into_element, p.current_into_element);
        }
        for s in &result.source_reactions {
            // An OpenDSS source is an ideal voltage behind its impedance.
            let bus = "_pio_vsource_source_emf";
            let site = format!("source.{}:{bus}.{}", s.source, s.terminal);
            add(site, s.power_into_network, s.current_into_network);
        }
        expected.extend(currents.into_iter().map(|(k, (re, im))| (k, re.hypot(im))));
        let mut compared = 0;
        for (label, value) in labels.iter().zip(&step.values) {
            if label.contains("_deg[") {
                assert!((-180.0..=180.0).contains(value), "{label} {value}");
                continue;
            }
            let other = *expected
                .get(label)
                .unwrap_or_else(|| panic!("{label} not in {:?}", expected.keys()));
            assert!((value - other).abs() < 1e-6, "{label}: {value} {other}");
            compared += 1;
        }
        assert!(compared > 60, "{compared}");
    }
}

#[test]
fn totals_add_up_the_steps() {
    // Half-hour steps tell energy apart from summed power.
    let text = feeder(12.0, DAY).replace("stepsize=1h number=7", "stepsize=30m number=14");
    let mut run = session(&text, tight());
    let chunk = run.run(usize::MAX);
    let totals = run.totals();
    assert_eq!((totals.steps, totals.retried_steps), (14, 0));
    assert_eq!(totals.duration_s, 7.0 * 3600.0);
    let energy = |power: &dyn Fn(&tellegen::McSimulationStep) -> f64| -> f64 {
        chunk.steps.iter().map(|s| power(s) * 0.5).sum()
    };
    let source = energy(&|s| s.source_power.re);
    let load = energy(&|s| s.load_power.re);
    assert!(load > 1000.0 && totals.loss_energy_wh.re > 0.0);
    assert!((totals.source_energy_wh.re - source).abs() < 1e-6);
    assert!((totals.load_energy_wh.re - load).abs() < 1e-6);
    for (source, used) in [
        (
            totals.source_energy_wh.re,
            totals.load_energy_wh.re + totals.loss_energy_wh.re,
        ),
        (
            totals.source_energy_wh.im,
            totals.load_energy_wh.im + totals.loss_energy_wh.im,
        ),
    ] {
        assert!(
            (source - used).abs() < 1e-4 * source.abs(),
            "{source} {used}"
        );
    }

    let by = |value: &dyn Fn(&tellegen::McSimulationStep) -> f64| {
        let mut best = &chunk.steps[0];
        for step in &chunk.steps {
            if value(step) > value(best) {
                best = step;
            }
        }
        (value(best), best.schedule.step_index)
    };
    let peak = totals.peak_source_power.unwrap();
    assert_eq!((peak.p_w, peak.step_index), by(&|s| s.source_power.re));
    let low = totals.lowest_load_voltage.as_ref().unwrap();
    let (value, step) = by(&|s| -s.summary.min_voltage_pu.unwrap());
    assert_eq!((-low.voltage_pu, low.step_index), (value, step));
    assert_eq!(low.sample_time_s, 1800.0 * (step + 1) as f64);
    assert_eq!(low.bus, "b2");
    let high = totals.highest_load_voltage.as_ref().unwrap();
    assert_eq!(
        high.voltage_pu,
        by(&|s| s.summary.max_voltage_pu.unwrap()).0
    );
}

#[test]
fn feeder_losses_leave_out_the_source_impedance() {
    let mut run = session(&feeder(12.0, DAY), tight());
    while let Some(step) = run.step().unwrap() {
        let result = run.power_flow().build_result().unwrap();
        let sum = |wanted: &dyn Fn(&str) -> bool| -> (f64, f64) {
            let ports = result.element_ports.iter();
            ports
                .filter(|p| p.kind != "load" && wanted(&p.element))
                .fold((0.0, 0.0), |(p, q), port| {
                    (
                        p + port.power_into_element.re,
                        q + port.power_into_element.im,
                    )
                })
        };
        let impedance = "_pio_vsource_source_impedance";
        let close = |a: tellegen::McComplex, b: (f64, f64)| {
            assert!((a.re - b.0).abs() < 1e-6 && (a.im - b.1).abs() < 1e-6);
        };
        let behind = sum(&|name| name == impedance);
        assert!(behind.0 > 0.0);
        close(step.source_impedance_loss, behind);
        close(step.loss_power, sum(&|name| name != impedance));
        // What leaves the source bus is what the feeder's first line takes.
        let into_l1 = result
            .element_ports
            .iter()
            .filter(|p| p.element == "l1" && p.bus == "sourcebus");
        let p: f64 = into_l1.map(|p| p.power_into_element.re).sum();
        assert!((step.source_power.re - p).abs() < 1e-3, "{p}");
    }
}

#[test]
fn totals_cover_the_completed_steps_of_a_failed_run() {
    let options = McSimulationOptions {
        max_retries: 0,
        ..tight()
    };
    let text = feeder(OVERLOAD.0, OVERLOAD.1);
    let mut run = session(&text, options);
    run.run(3);
    let mut first = session(&text, options);
    first.run(1);
    assert_eq!(run.totals(), first.totals());
    assert_eq!(run.totals().steps, 1);

    let mut retried = session(&text, tight());
    retried.run(3);
    assert_eq!(retried.totals().retried_steps, 1);
    assert_eq!(retried.totals().outside_voltage_band_s, 3600.0);
}

#[test]
fn recording_is_chosen_before_the_first_step_and_names_must_exist() {
    let mut run = session(&feeder(12.0, DAY), tight());
    for (request, reason) in [
        (
            Request::LineFlows {
                lines: vec!["none".into()],
            },
            "no line `none`",
        ),
        (
            Request::TransformerFlows {
                transformers: vec!["l1".into()],
            },
            "no transformer `l1`",
        ),
        (
            Request::TerminalVoltages {
                terminals: vec![("b1".into(), "9".into())],
            },
            "b1:9",
        ),
    ] {
        let error = run.observe(&[request]).unwrap_err();
        assert!(error.contains(reason), "{error}");
    }
    let step = run.step().unwrap().unwrap();
    assert!(step.values.is_empty() && run.channels().is_empty());
    let error = run.observe(&all_requests()).unwrap_err();
    assert!(error.contains("before the first step"), "{error}");
}
