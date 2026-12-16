use std::sync::atomic::AtomicBool;
use std::time::Instant;

use powerio::{BalancedNetwork, PioModule};
use tellegen::contingency::{
    engine::{Screener, Susceptance},
    Basis, DcModel,
};
use tellegen::{EngineError, ErrorCode};

use super::{
    args::{Args, Selection},
    cancelled, elapsed, input, invalid,
    output::{Output, Timing},
    repeat, truncate, Result,
};

pub(super) fn run(
    args: &Args,
    stop: &AtomicBool,
    module: &PioModule<BalancedNetwork>,
    basis: Basis,
    timing: &mut Timing,
) -> Result<Output> {
    let start = Instant::now();
    let mut model = DcModel::from_module(module, &args.setup.prepare)?;
    if args.setup.susceptance == Susceptance::Stated {
        model.scale_to_stated_voltages()?;
    }
    super::notes("preparation", &model.preparation.notes);
    let mut screen = Screener::with_base(model, basis, args.setup.base)?;
    screen.restrict_outages(&args.outages)?;
    let study = input::study(
        &args.files,
        |mon, sub| screen.monitored(mon, sub),
        |mon, sub, exc| screen.tara_monitored(mon, sub, exc),
    )?;
    super::notes("monitor", &study.notes);
    let mut opts = args.options.clone();
    opts.monitored = study.monitored;
    let list = study.list.as_ref();
    let csv = args.files.csv.is_some();
    let parallel = args.threads > 1;
    timing.prepare_ms = elapsed(start);
    let serialize;
    let output = match (&args.selection, list) {
        (Selection::All, Some(list)) => {
            let mut report = repeat(args, stop, timing, |progress| {
                if parallel {
                    if args.progress {
                        let expanded = screen.expand(list);
                        let total = expanded.cases().len() + expanded.set.automatic.len();
                        if !progress(0, total) {
                            return Err(cancelled());
                        }
                    }
                    let report = screen.screen_list_parallel(list, &opts, args.chunk)?;
                    progress(report.total, report.total);
                    Ok(report)
                } else {
                    screen.screen_list_with(list, &opts, args.chunk, progress)
                }
            })?;
            serialize = Instant::now();
            truncate(&mut report.violations, args.cap, "violations");
            truncate(
                &mut report.interface_violations,
                args.cap,
                "interface_violations",
            );
            Output::batch(&report, csv.then_some(&report.monitored), 0)?
        }
        (Selection::All | Selection::Range(..), None) => {
            let mut report = repeat(args, stop, timing, |progress| {
                let total = screen.contingencies();
                if let Selection::Range(start, len) = args.selection {
                    let count = len.min(total.saturating_sub(start));
                    if !progress(0, count) {
                        return Err(cancelled());
                    }
                    let report = screen.screen_range(&opts, start, len)?;
                    progress(report.len, report.len);
                    Ok(report)
                } else if parallel {
                    if !progress(0, total) {
                        return Err(cancelled());
                    }
                    let report = screen.screen_all_parallel(&opts, args.chunk)?;
                    progress(report.total, report.total);
                    Ok(report)
                } else {
                    screen.screen_all_with(&opts, args.chunk, progress)
                }
            })?;
            serialize = Instant::now();
            truncate(&mut report.violations, args.cap, "violations");
            truncate(
                &mut report.interface_violations,
                args.cap,
                "interface_violations",
            );
            Output::batch(&report, csv.then_some(&report.monitored), report.start)?
        }
        (Selection::Point, _) => {
            let report = repeat(args, stop, timing, |_| screen.operating_point(&opts))?;
            serialize = Instant::now();
            Output::report(&report)?
        }
        (Selection::Branch(key), _) => {
            if args.brute {
                let flows = repeat(args, stop, timing, |_| {
                    screen.outage_brute_force(key, &opts)
                })?;
                serialize = Instant::now();
                Output::report(&flows)?
            } else {
                let report = repeat(args, stop, timing, |_| screen.outage_detail(key, &opts))?;
                serialize = Instant::now();
                Output::report(&report)?
            }
        }
        (Selection::Case(index), Some(list)) => {
            let expanded = screen.expand(list);
            let case = expanded.cases().get(*index).ok_or_else(|| {
                EngineError::new(
                    ErrorCode::OutOfRange,
                    format!("case index {index} is outside the expanded list"),
                )
            })?;
            if args.brute {
                let flows = repeat(args, stop, timing, |_| screen.case_brute_force(case, &opts))?;
                serialize = Instant::now();
                Output::report(&flows)?
            } else {
                let report = repeat(args, stop, timing, |_| screen.case_detail(case, &opts))?;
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
