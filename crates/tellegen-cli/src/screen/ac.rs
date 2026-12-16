//! Report the solver's physical results and convergence diagnostics without
//! converting an unsettled or prefiltered case into a successful solve.

use std::sync::atomic::AtomicBool;
use std::time::Instant;

use powerio::{BalancedNetwork, PioModule};
use serde_json::json;
use tellegen::contingency::{
    ac::{power_flow, AcModel, AcScreener, CpfOptions, PowerFlowReport},
    Basis,
};

use super::{
    args::{Args, Mode, Selection},
    cancelled, elapsed, input, invalid, notes,
    output::{Output, Timing},
    repeat, truncate, Result,
};

fn base_stages(info: &tellegen::contingency::ac::BringUp) {
    let c = &info.closure;
    eprintln!(
        "{}",
        json!({
            "event":"ac_base", "completed_stages": info.stages.len(), "stages":info.stages,
            "held_buses": c.held(), "closure_min_mva": c.min_mva,
            "absolute_injection_mw": c.mw(), "absolute_injection_mvar": c.mvar(),
        })
    );
}

pub(super) fn run(
    args: &Args,
    stop: &AtomicBool,
    module: &PioModule<BalancedNetwork>,
    basis: Basis,
    timing: &mut Timing,
) -> Result<Output> {
    let start = Instant::now();
    let model = AcModel::from_module(module, &args.setup.prepare)?;
    super::preparation(&model.dc.preparation);
    let mut opts = args.ac.clone();
    if args.mode == Mode::Pf {
        timing.model(&model.dc, args.files.timing.is_some());
        timing.setup_ms = elapsed(start);
        super::coverage(&model.dc, args.options.rating);
        let solution = repeat(args, stop, timing, |_| power_flow(&model, &basis, &opts.pf))?;
        timing.base_iterations = Some(solution.iterations);
        let start = Instant::now();
        let output = Output::report(&PowerFlowReport::new(
            &model,
            &solution,
            args.options.rating,
        )?)?;
        timing.serialize_ms = elapsed(start);
        return Ok(output);
    }
    super::coverage(&model.dc, opts.base_rating);
    if opts.rating != opts.base_rating && !matches!(args.selection, Selection::Point) {
        super::coverage(&model.dc, opts.rating);
    }
    let screen =
        AcScreener::brought_up(model, basis, args.ac_base, &opts.pf).map_err(|failure| {
            if let Some(info) = failure.bring_up {
                base_stages(&info);
            }
            failure.error
        })?;
    if let Some(info) = screen.bring_up() {
        base_stages(info);
    }
    timing.base_iterations = Some(screen.base().iterations);
    timing.model(&screen.model().dc, args.files.timing.is_some());
    let study = input::study(
        &args.files,
        |mon, sub| screen.monitored(mon, sub),
        |mon, sub, exc| screen.tara_monitored(mon, sub, exc),
    )?;
    notes("monitor", &study.notes);
    opts.monitored = study.monitored;
    timing.setup_ms = elapsed(start);
    let serialize;
    let output = match (&args.selection, study.list.as_ref()) {
        (Selection::All | Selection::Range(..), Some(list)) => {
            let mut report = repeat(args, stop, timing, |progress| {
                let slice = matches!(args.selection, Selection::Range(..));
                if args.progress && (args.threads > 1 || slice) {
                    let expanded = screen.expand(list);
                    let total = expanded.cases().len() + expanded.set.automatic.len();
                    let count = match args.selection {
                        Selection::Range(start, len) => len.min(total.saturating_sub(start)),
                        _ => total,
                    };
                    if !progress(0, count) {
                        return Err(cancelled());
                    }
                }
                let report = if let Selection::Range(start, len) = args.selection {
                    screen.screen_list_range(list, &opts, start, len)?
                } else if args.threads > 1 {
                    screen.screen_list_parallel(list, &opts, args.chunk)?
                } else {
                    return screen.screen_list_with(list, &opts, args.chunk, progress);
                };
                progress(report.len, report.len);
                Ok(report)
            })?;
            serialize = Instant::now();
            timing.batch(
                report.len,
                report.violations.len(),
                report.interface_violations.len(),
                report.voltage_violations.len() + report.base_voltage_violations.len(),
            );
            truncate(&mut report.violations, args.cap, "violations");
            truncate(
                &mut report.voltage_violations,
                args.cap,
                "voltage_violations",
            );
            truncate(
                &mut report.base_voltage_violations,
                args.cap,
                "base_voltage_violations",
            );
            truncate(
                &mut report.interface_violations,
                args.cap,
                "interface_violations",
            );
            Output::report(&report)?
        }
        (Selection::All | Selection::Range(..), None) => {
            let mut report = repeat(args, stop, timing, |progress| {
                let total = screen.contingencies();
                if let Selection::Range(start, len) = args.selection {
                    let count = len.min(total.saturating_sub(start));
                    if !progress(0, count) {
                        return Err(cancelled());
                    }
                    let r = screen.screen_range(&opts, start, len)?;
                    progress(r.len, r.len);
                    Ok(r)
                } else if args.threads > 1 {
                    if !progress(0, total) {
                        return Err(cancelled());
                    }
                    let r = screen.screen_all_parallel(&opts, args.chunk)?;
                    progress(r.total, r.total);
                    Ok(r)
                } else {
                    screen.screen_all_with(&opts, args.chunk, progress)
                }
            })?;
            serialize = Instant::now();
            timing.batch(
                report.len,
                report.violations.len(),
                report.interface_violations.len(),
                report.voltage_violations.len() + report.base_voltage_violations.len(),
            );
            truncate(&mut report.violations, args.cap, "violations");
            truncate(
                &mut report.voltage_violations,
                args.cap,
                "voltage_violations",
            );
            truncate(
                &mut report.base_voltage_violations,
                args.cap,
                "base_voltage_violations",
            );
            truncate(
                &mut report.interface_violations,
                args.cap,
                "interface_violations",
            );
            Output::report(&report)?
        }
        (Selection::Point, _) => {
            let report = repeat(args, stop, timing, |_| {
                PowerFlowReport::new(screen.model(), screen.base(), opts.base_rating)
            })?;
            serialize = Instant::now();
            Output::report(&report)?
        }
        (Selection::Branch(key), _) => {
            let report = repeat(args, stop, timing, |_| {
                if args.brute {
                    screen.outage_brute_force(key, &opts)
                } else {
                    screen.outage_detail(key, &opts)
                }
            })?;
            serialize = Instant::now();
            Output::report(&report)?
        }
        (Selection::Case(index), Some(list)) => {
            let expanded = screen.expand(list);
            let case = super::case_at(&expanded, *index)?;
            if args.continuation {
                let trace = repeat(args, stop, timing, |_| {
                    screen.continuation(case, &opts, &CpfOptions::default())
                })?;
                serialize = Instant::now();
                Output::report(&trace)?
            } else {
                let report = repeat(args, stop, timing, |_| {
                    if args.brute {
                        screen.case_brute_force(case, &opts)
                    } else {
                        screen.case_detail(case, &opts)
                    }
                })?;
                serialize = Instant::now();
                Output::report(&report)?
            }
        }
        _ => {
            return Err(invalid(
                "selection does not match the supplied contingency list",
            ))
        }
    };
    timing.serialize_ms = elapsed(serialize);
    Ok(output)
}
