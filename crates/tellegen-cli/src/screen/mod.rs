//! Command-line adapter for the typed contingency engines.

mod ac;
mod args;
mod dc;
mod input;
mod output;

use std::process::ExitCode;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc,
};
use std::time::{Duration, Instant};

use powerio::{BalancedNetwork, PioModule};
use serde_json::json;
use tellegen::{EngineError, ErrorCode};

use args::{Args, Mode, Selection};
use output::{Output, Timing};

type Result<T> = std::result::Result<T, EngineError>;

fn invalid(message: impl std::fmt::Display) -> EngineError {
    EngineError::new(ErrorCode::InvalidInput, message.to_string())
}

fn cancelled() -> EngineError {
    EngineError::new(ErrorCode::Cancelled, "screen cancelled")
}

fn check(stop: &AtomicBool) -> Result<()> {
    if stop.load(Ordering::Relaxed) {
        Err(cancelled())
    } else {
        Ok(())
    }
}

fn elapsed(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.
}

fn repeat<T>(
    args: &Args,
    stop: &AtomicBool,
    timing: &mut Timing,
    mut run: impl FnMut(&mut dyn FnMut(usize, usize) -> bool) -> Result<T>,
) -> Result<T> {
    for pass in 1..=args.repeats {
        check(stop)?;
        let start = Instant::now();
        let single = args.mode == Mode::Pf
            || !matches!(args.selection, Selection::All | Selection::Range(..));
        let mut progress = |done: usize, total: usize| {
            if args.progress {
                eprintln!(
                    "{}",
                    json!({"event":"screen","repeat":pass,"done":done,"total":total})
                );
            }
            !stop.load(Ordering::Relaxed)
        };
        if single && !progress(0, 1) {
            return Err(cancelled());
        }
        let report = run(&mut progress)?;
        if single {
            progress(1, 1);
        }
        timing.screen_ms.push(elapsed(start));
        check(stop)?;
        if pass == args.repeats {
            return Ok(report);
        }
    }
    Err(invalid("expected a positive repeat count"))
}

fn case_at(
    expanded: &tellegen::contingency::ContingencyList,
    index: usize,
) -> Result<&tellegen::contingency::ContingencyCase> {
    let cases = expanded.cases();
    cases.get(index).ok_or_else(|| {
        if index < cases.len() + expanded.set.automatic.len() {
            invalid(format!(
                "case {index} needs a resolved subsystem selection. Check --sub"
            ))
        } else {
            EngineError::new(
                ErrorCode::OutOfRange,
                format!("case index {index} is outside the expanded list"),
            )
        }
    })
}

fn notes(title: &str, messages: &[impl serde::Serialize]) {
    const LIMIT: usize = 64;
    for message in messages.iter().take(LIMIT) {
        eprintln!("{}", json!({"event":title,"note":message}));
    }
    if messages.len() > LIMIT {
        eprintln!(
            "{}",
            json!({"event":title,"suppressed":messages.len()-LIMIT})
        );
    }
}

fn preparation(r: &tellegen::contingency::PrepareReport) {
    notes("preparation", &r.notes);
    if r.islands.len() > 1
        || r.merge_rule.is_some()
        || r.trimmed_buses > 0
        || r.hvdc_inside + r.hvdc_boundary + r.lcc_lines + r.svcs > 0
        || r.switch_branches + r.partial_transformers + r.shorted_branches > 0
    {
        eprintln!(
            "{}",
            json!({
                "event":"network_preparation", "islands":r.islands.len(), "reference_bus": r.reference_bus,
                "merged_buses": r.merged_buses, "merged_branches": r.merged_branches,
                "merged_switches": r.merged_switches, "shorted_branches": r.shorted_branches,
                "switch_branches": r.switch_branches, "partial_transformers": r.partial_transformers,
                "charging_shunts": r.charging_shunts, "charging_mvar":r.charging_mvar,
                "trimmed_buses": r.trimmed_buses, "trimmed_load_mw":r.trimmed_load_mw,
                "trimmed_generation_mw":r.trimmed_generation_mw, "hvdc_inside":r.hvdc_inside,
                "hvdc_boundary":r.hvdc_boundary, "hvdc_boundary_mw":r.hvdc_boundary_mw,
                "lcc_lines":r.lcc_lines, "lcc_mvar":r.lcc_mvar, "svcs": r.svcs
            })
        );
    }
}

fn coverage(model: &tellegen::contingency::DcModel, rating: tellegen::contingency::Rating) {
    if let Some(note) = tellegen::contingency::ac::report::unrated_warning(model, rating) {
        eprintln!(
            "{}",
            json!({"event":"rating_coverage","rating":rating,"note":note})
        );
    }
}

fn truncate<T>(items: &mut Vec<T>, limit: Option<usize>, name: &str) {
    if let Some(limit) = limit.filter(|&limit| items.len() > limit) {
        eprintln!(
            "{}",
            json!({"event":"truncated","rows":name,"kept":limit,"total":items.len()})
        );
        items.truncate(limit);
    }
}

struct Artifacts {
    output: Output,
    timing: Timing,
    matpower: Option<Vec<u8>>,
}

fn calculate(args: &Args, stop: &AtomicBool) -> Result<Artifacts> {
    check(stop)?;
    let start = Instant::now();
    let module: PioModule<BalancedNetwork> = input::network(&args.files.case)?;
    let basis = input::basis(&args.files)?;
    let mut timing = Timing {
        tool: "tellegen",
        version: env!("CARGO_PKG_VERSION"),
        formulation: if args.mode == Mode::Dc { "dc" } else { "ac" },
        workload: match args.selection {
            Selection::All if args.mode == Mode::Pf => "pf",
            Selection::All if args.files.con.is_some() => "list",
            Selection::All => "n1",
            Selection::Range(..) if args.files.con.is_some() => "list_range",
            Selection::Range(..) => "range",
            Selection::Branch(_) => "outage",
            Selection::Case(_) => "case",
            Selection::Point => "operating_point",
        },
        threshold: (args.mode != Mode::Pf).then_some(args.options.threshold),
        islands: (args.mode != Mode::Pf).then_some(args.options.islands),
        base: (args.mode == Mode::Dc).then_some(args.setup.base),
        prepare: args.setup.prepare,
        dc_susceptance: (args.mode == Mode::Dc).then_some(args.setup.susceptance),
        contingencies: usize::from(matches!(
            args.selection,
            Selection::Branch(_) | Selection::Case(_)
        )),
        parse_ms: elapsed(start),
        threads: args.threads,
        block: args.options.block,
        chunk: args.chunk,
        ..Default::default()
    };
    check(stop)?;
    let output = match args.mode {
        Mode::Dc => dc::run(args, stop, &module, basis, &mut timing)?,
        Mode::Ac | Mode::Pf => ac::run(args, stop, &module, basis, &mut timing)?,
    };
    check(stop)?;
    let matpower = args
        .files
        .matpower
        .as_ref()
        .map(|_| output::matpower(&module))
        .transpose()?;
    if args.files.timing.is_some() {
        timing.peak_rss_bytes = output::peak_rss_bytes();
    }
    Ok(Artifacts {
        output,
        timing,
        matpower,
    })
}

fn execute(args: Args) -> Result<()> {
    let stop = Arc::new(AtomicBool::new(false));
    super::cancel_on_termination(stop.clone()).map_err(invalid)?;
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(args.threads)
        .build()
        .map_err(|e| EngineError::new(ErrorCode::Internal, e.to_string()))?;

    // Keep file creation on the receiving thread. A signal can interrupt
    // even a parallel sweep or factorization before it emits any results.
    let (tx, rx) = mpsc::sync_channel(1);
    let args = Arc::new(args);
    let work = Arc::clone(&args);
    let flag = Arc::clone(&stop);
    pool.spawn(move || {
        let _ = tx.send(calculate(&work, &flag));
    });
    loop {
        check(&stop)?;
        match rx.recv_timeout(Duration::from_millis(40)) {
            Ok(result) => {
                let result = result?;
                check(&stop)?;
                return result
                    .output
                    .write(&args.files, &result.timing, result.matpower);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err(EngineError::new(
                    ErrorCode::Internal,
                    "screen worker stopped",
                ))
            }
        }
    }
}

pub(super) fn command(words: Vec<String>, power_flow: bool) -> ExitCode {
    if words.iter().any(|s| matches!(s.as_str(), "--help" | "-h")) {
        if !power_flow {
            println!("{}", args::HELP);
        }
        println!("{}", args::AC_HELP);
        return ExitCode::SUCCESS;
    }
    if matches!(words.as_slice(),[s] if s=="--version" || s=="-V") {
        println!("tellegen {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    let parsed =
        args::parse(&words, power_flow).map_err(|e| EngineError::new(ErrorCode::InvalidRequest, e));
    let usage = parsed.is_err();
    match parsed.and_then(execute) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("{}", json!(err));
            if usage {
                ExitCode::from(2)
            } else if err.code == ErrorCode::Cancelled {
                ExitCode::from(130)
            } else {
                ExitCode::FAILURE
            }
        }
    }
}
