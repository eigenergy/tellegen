//! Command-line adapter for the typed contingency engines.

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

use args::Args;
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
        let report = run(&mut |done, total| {
            if args.progress {
                eprintln!(
                    "{}",
                    json!({"event":"screen","repeat":pass,"done":done,"total":total})
                );
            }
            !stop.load(Ordering::Relaxed)
        })?;
        timing.solve_ms.push(elapsed(start));
        check(stop)?;
        if pass == args.repeats {
            return Ok(report);
        }
    }
    Err(invalid("expected a positive repeat count"))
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
        read_ms: elapsed(start),
        threads: args.threads,
        block: args.options.block,
        chunk: args.chunk,
        ..Default::default()
    };
    check(stop)?;
    let output = dc::run(args, stop, &module, basis, &mut timing)?;
    check(stop)?;
    let matpower = args
        .files
        .matpower
        .as_ref()
        .map(|_| output::matpower(&module))
        .transpose()?;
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

pub(super) fn command(words: Vec<String>) -> ExitCode {
    if words.iter().any(|s| matches!(s.as_str(), "--help" | "-h")) {
        println!("{}", args::HELP);
        return ExitCode::SUCCESS;
    }
    if matches!(words.as_slice(),[s] if s=="--version" || s=="-V") {
        println!("tellegen {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    let parsed = args::parse(&words).map_err(|e| EngineError::new(ErrorCode::InvalidRequest, e));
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
