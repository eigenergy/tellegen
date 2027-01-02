//! `tellegen` provides JSON commands for
//! reproducible solves, capacity proposals, parity checks, and scripting.
//!
//! ```text
//! tellegen capabilities                       # the support matrix
//! tellegen describe                           # commands and JSON schemas
//! tellegen < case.pio.json                    # base-case DC OPF response
//! tellegen '{"formulation":"socwr"}' < case.pio.json
//! tellegen solve-module < case.pio.json       # stored module in, solution module out
//! tellegen simulate-mc Master.dss --csv steps.csv   # an OpenDSS time simulation
//! tellegen plan < plan-request.json          # capacity planning proposal
//! tellegen generate --request req.json --out DIR   # a synthetic grid and its report
//! tellegen stats < case.pio.json              # structural statistics of a case
//! ```
//!
//! `solve-module` and `plan` accept a stored
//! PowerIO IR (`pio-ir`) document on stdin, and a stored
//! DC OPF solution module with LMPs and thermal multipliers
//! or a capacity proposal and its exact proposed solution on stdout. A module holding a
//! typed `dc_opf_instance` is consumed natively; a balanced network becomes
//! the default instance first. Any other value kind is refused by name.
//!
//! This is the stateless face of the engine; interactive, build-once
//! workflows use the `Study` API in the `tellegen` crate.

use std::io::Read;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use powerio::DcOpfInstance;
use powerio::{PioModule, PioValue};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tellegen::ir::{balanced_module, deserialize_module, serialize_module};

use tellegen::plan::CapacityPlanSpec;

#[cfg(feature = "ots")]
mod ots;
#[cfg(feature = "contingency")]
mod screen;
mod simulate_mc;
mod synth;

const USAGE: &str =
    "usage: tellegen [REQUEST_JSON [--progress] | capabilities | --help]   (PowerIO module on stdin)\n\
     \n\
     REQUEST_JSON  a solve request; default '{}' is a base-case DC OPF. A dcopf\n\
                   request may carry linear constraints (`describe`: solve_request).\n\
                   '@PATH' reads the request from a file, for requests larger\n\
                   than the operating system's argument limit. An acopf request\n\
                   may carry \"solver\" settings (limits, tolerances, accuracy,\n\
                   recovery, threads, print_level, pounce_options), an\n\
                   \"opf_start\", \"soft_limits\", \"limits\" and an \"objective\"\n\
                   (`describe`: solve_request). --progress writes\n\
                   AC OPF progress events to stderr as JSON lines. Ctrl-C stops\n\
                   AC OPF and reports its last point if available. A second\n\
                   Ctrl-C quits immediately.\n\
     settings [describe|resolve]  describe settings or resolve JSON from stdin.\n\
     calculate     calculate with settings; CalculationRequest JSON on stdin.\n\
     capabilities  print the formulation/operand/parameter capability matrix.\n\
     describe      print supported commands and generated JSON schemas.\n\
     prepare-model\n\
                   fit convex quadratic or linear costs, retaining an error report.\n\
     solve-module\n\
                   read a stored PowerIO module on stdin and\n\
                   print the solved dc_opf_solution stored module.\n\
     solve-mc [OPTIONS_JSON]\n\
                   solve multiconductor PowerIO IR, returning terminal V, A and VA.\n\
                   OPTIONS_JSON may add \"output\": \"full\"|\"summary\"|\"tables\"\n\
                   and \"profile\": true (phase timings in the result).\n\
     solve-mc-bmopf [OPTIONS_JSON]\n\
                   solve a BMOPF JSON case with the same AC power flow solver.\n\
     import-opendss PATH [--written-equipment-settings] [--energized-network]\n\
                    [--max-include-bytes N] [--max-properties N]\n\
                   read an OpenDSS master file and print the PowerIO module\n\
                   for solve-mc. The first flag holds written taps and\n\
                   capacitor states and closed fuses; the second leaves out\n\
                   sections with no source; the limits admit larger cases.\n\
     simulate-mc PATH [--csv FILE] [--voltages all|BUS,...]\n\
                 [--flows line.NAME,load.NAME,...] [--include-root DIR]\n\
                 [--controls-off] [--steps N] [--options JSON]\n\
                 [--max-include-bytes N] [--max-properties N]\n\
                   run an OpenDSS daily, yearly, duty-cycle or time simulation\n\
                   with scheduled loads and controls off. Prints energy totals\n\
                   and voltage extremes as JSON. --csv writes a row per step;\n\
                   --voltages and --flows add columns to it.\n\
     study create|inspect|run|export|import PATH\n\
                   create, inspect, continue or move a durable Study.\n\
     plan\n\
                   read {\"module\": POWERIO_MODULE, \"spec\": CAPACITY_PLAN_SPEC}\n\
                   from stdin and print the proposal and exact proposed solution.\n\
     generate --request PATH --out DIR [--places PATH] [--osm PATH]\n\
              [--export FORMAT[,FORMAT...]] [--gridfm]\n\
                   generate a synthetic grid for a region; write the module,\n\
                   its report, a GeoJSON layer and the requested exports.\n\
     generate --layer distribution --request PATH --osm PATH --out DIR\n\
              [--upstream NETWORK.pio.json]\n\
                   check street feeders and write a report and a PowerIO\n\
                   module for each qualified feeder at peak load.\n\
     stats [--case PATH] [--targets PATH]\n\
                   print the structural statistics of a case file, or of the\n\
                   module on stdin.\n\
     synth-overpass-queries --request PATH\n\
                   print, as a JSON array, the Overpass QL queries the\n\
                   generator's OpenStreetMap mode asks for the request.";

fn main() -> ExitCode {
    let arg = std::env::args().nth(1).unwrap_or_default();

    match arg.as_str() {
        #[cfg(feature = "contingency")]
        "screen" | "pf" => return screen::command(std::env::args().skip(2).collect(), arg == "pf"),
        #[cfg(feature = "ots")]
        "ots-compare" => return run(|| ots::compare(std::env::args().skip(2))),
        "settings" => {
            return run(|| match std::env::args().nth(2).as_deref() {
                None | Some("describe") => Ok(tellegen::settings::describe().to_string()),
                Some("resolve") => {
                    let request =
                        serde_json::from_str(&read_stdin()?).map_err(|e| e.to_string())?;
                    serde_json::to_string(&tellegen::settings::resolve(&request)?)
                        .map_err(|e| e.to_string())
                }
                _ => Err("usage: tellegen settings [describe|resolve]".into()),
            })
        }
        "calculate" => {
            return run(|| {
                let request = serde_json::from_str(&read_stdin()?).map_err(|e| e.to_string())?;
                serde_json::to_string(&tellegen::settings::calculate(&request, None)?)
                    .map_err(|e| e.to_string())
            })
        }
        "capabilities" => {
            println!("{}", tellegen::capabilities_json());
            return ExitCode::SUCCESS;
        }
        "prepare-model" => {
            return run(|| {
                let source = balanced_module(deserialize_module(&read_stdin()?)?)?.into_value();
                let (model, details) = tellegen::preparation::prepare_costs(
                    &source,
                    tellegen::preparation::CostPreparation::ConvexQuadraticFit,
                )?;
                serde_json::to_string(&serde_json::json!({"input": serialize_module(&PioModule::new(PioValue::BalancedNetwork(model)))?, "model_details": details})).map_err(|e| e.to_string())
            })
        }
        // `contract` is the command's earlier name, kept for existing callers.
        "describe" | "contract" => return run(describe_json),
        "study" => return run(study_command),
        "-h" | "--help" => {
            println!("{USAGE}");
            #[cfg(feature = "contingency")]
            println!("tellegen screen CASE [OPTIONS]  Screen branch outages or named cases.\ntellegen pf CASE [OPTIONS]      Solve one AC operating point.");
            #[cfg(feature = "ots")]
            println!("{}", ots::USAGE);
            return ExitCode::SUCCESS;
        }
        "solve-module" => {
            if std::env::args().nth(2).is_some() {
                eprintln!(
                    "tellegen solve-module: this command accepts no request argument\n\n{USAGE}"
                );
                return ExitCode::FAILURE;
            }
            return run(solve_module);
        }
        "solve-mc" | "solve-mc-bmopf" => {
            return run(|| {
                if std::env::args().nth(3).is_some() {
                    return Err(
                        "usage: tellegen solve-mc|solve-mc-bmopf [OPTIONS_JSON] (case on stdin)"
                            .to_owned(),
                    );
                }
                let overrides = json_overrides(std::env::args().nth(2).as_deref())?;
                let (overrides, view) = McOutputView::split(overrides)?;
                let options = mc_pf_options(overrides)?;
                let input = read_stdin()?;
                solve_mc_command(arg == "solve-mc-bmopf", &input, options, view)
            });
        }
        "import-opendss" => {
            let args: Vec<String> = std::env::args().skip(2).collect();
            return run(|| import_opendss(&args));
        }
        "simulate-mc" => {
            let args: Vec<String> = std::env::args().skip(2).collect();
            return simulate_mc::command(&args, cancel_on_termination).unwrap_or_else(|error| {
                eprintln!("tellegen: {error}");
                ExitCode::FAILURE
            });
        }
        "generate" => {
            let args: Vec<String> = std::env::args().skip(2).collect();
            return run(|| {
                let parsed = synth::parse_generate_args(&args)?;
                synth::generate_command(&parsed, Some(cancel_on_termination))
            });
        }
        "synth-overpass-queries" => {
            let args: Vec<String> = std::env::args().skip(2).collect();
            return run(|| synth::overpass_queries_command(&args));
        }
        "stats" => {
            let args: Vec<String> = std::env::args().skip(2).collect();
            return run(|| {
                let (case, targets) = synth::parse_stats_args(&args)?;
                let targets = targets
                    .map(|path| {
                        std::fs::read_to_string(&path)
                            .map_err(|e| format!("cannot read {}: {e}", path.display()))
                    })
                    .transpose()?;
                match case {
                    Some(path) => synth::stats_case(&path, targets.as_deref()),
                    None => synth::stats_text(&read_stdin()?, targets.as_deref()),
                }
            });
        }
        "plan" => {
            if std::env::args().nth(2).is_some() {
                eprintln!("tellegen plan: the planning request belongs on stdin\n\n{USAGE}");
                return ExitCode::FAILURE;
            }
            return run(plan_from_stdin);
        }
        _ => {}
    }

    let progress = match std::env::args().nth(2).as_deref() {
        None => false,
        Some("--progress") if std::env::args().nth(3).is_none() => true,
        Some(_) => {
            eprintln!(
                "tellegen: a solve takes one REQUEST_JSON and an optional --progress\n\n{USAGE}"
            );
            return ExitCode::FAILURE;
        }
    };
    match solve_request(&arg, progress) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("tellegen: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Study and generate also use SIGTERM and SIGHUP for cooperative cancellation.
fn cancel_on_termination(stop: Arc<AtomicBool>) -> Result<(), String> {
    #[cfg(unix)]
    {
        use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
        for signal in [SIGINT, SIGTERM, SIGHUP] {
            signal_hook::flag::register(signal, stop.clone())
                .map_err(|error| format!("cannot install cancellation handler: {error}"))?;
        }
    }
    #[cfg(not(unix))]
    ctrlc::set_handler(move || stop.store(true, Ordering::Relaxed))
        .map_err(|error| format!("cannot install cancellation handler: {error}"))?;
    Ok(())
}

fn announce_interrupt() {
    // A fast solve may return before the notification thread runs.
    static ANNOUNCED: std::sync::Once = std::sync::Once::new();
    ANNOUNCED.call_once(|| {
        eprintln!("tellegen: stopping after this iteration (Ctrl-C again to quit now)");
    });
}

#[cfg(unix)]
fn interrupt_ac_opf(stop: Arc<AtomicBool>) -> std::io::Result<()> {
    use signal_hook::{consts::SIGINT, flag, iterator::Signals};
    // Order matters. A second SIGINT exits even if the solver or stderr
    // blocks. The first sets the flag before scheduling any thread.
    flag::register_conditional_shutdown(SIGINT, 130, stop.clone())?;
    flag::register(SIGINT, stop)?;
    let mut signals = Signals::new([SIGINT])?;
    std::thread::Builder::new().spawn(move || {
        if signals.forever().next().is_some() {
            announce_interrupt();
        }
    })?;
    Ok(())
}

#[cfg(not(unix))]
fn interrupt_ac_opf(stop: Arc<AtomicBool>) -> Result<(), ctrlc::Error> {
    ctrlc::set_handler(move || {
        if stop.swap(true, Ordering::Relaxed) {
            std::process::exit(130);
        }
        announce_interrupt();
    })
}

fn solve_request(arg: &str, progress: bool) -> Result<ExitCode, String> {
    // Keep the default signal behavior while waiting for input, and for
    // solvers that cannot return an interrupted iterate.
    let request = request_text(arg)?;
    let module = read_stdin()?;
    if !cfg!(any(feature = "acopf", feature = "ots"))
        || !serde_json::from_str::<tellegen::ControlledRequest>(&request)
            .is_ok_and(|r| r.request.formulation == tellegen::Problem::Acopf)
    {
        return Ok(run(|| tellegen::solve_module_json(&module, &request)));
    }
    let stop = Arc::new(AtomicBool::new(false));
    interrupt_ac_opf(stop.clone())
        .map_err(|error| format!("cannot install AC OPF interrupt handler: {error}"))?;
    let mut control = tellegen::SolveControl::new().with_stop(stop.clone());
    if progress {
        control = control.with_observer(|event| {
            eprintln!("{}", serde_json::json!(event));
            tellegen::Flow::Continue
        });
    }
    let result = tellegen::solve_module_controlled(&module, &request, control);
    // After the solve there is no next iteration to poll. A Ctrl-C while
    // serializing or writing a large result must exit immediately.
    let interrupted = stop.swap(true, Ordering::SeqCst);
    if interrupted {
        announce_interrupt();
    }
    match result {
        Ok(tellegen::SolveOutcome::Solved(_)) if interrupted => {
            eprintln!("tellegen: interrupted before writing the solution");
            Ok(ExitCode::from(130))
        }
        Ok(tellegen::SolveOutcome::Solved(output)) => Ok(run(|| {
            serde_json::to_string(&output).map_err(|e| e.to_string())
        })),
        Ok(ref outcome @ tellegen::SolveOutcome::Stopped(ref stopped)) => {
            eprintln!("tellegen: {}", stopped.to_error());
            let json = serde_json::to_string(outcome).map_err(|e| e.to_string())?;
            println!("{json}");
            Ok(
                if interrupted || stopped.reason == tellegen::StopReason::Requested {
                    ExitCode::from(130)
                } else {
                    ExitCode::FAILURE
                },
            )
        }
        Ok(_) => Err("the engine returned an outcome this CLI does not know".into()),
        Err(error) if interrupted => {
            eprintln!("tellegen: {error}");
            Ok(ExitCode::from(130))
        }
        Err(error) => Err(error.into()),
    }
}

/// The JSON object in an optional argument, or in the file it names as `@PATH`.
fn json_overrides(
    argument: Option<&str>,
) -> Result<serde_json::Map<String, serde_json::Value>, String> {
    argument
        .map(|text| serde_json::from_str(&request_text(text)?).map_err(|e| e.to_string()))
        .transpose()
        .map(Option::unwrap_or_default)
}

/// Multiconductor power-flow options with `overrides` over the defaults.
fn mc_pf_options(
    overrides: serde_json::Map<String, serde_json::Value>,
) -> Result<tellegen::McPfOptions, String> {
    let resolved = tellegen::settings::resolve(
        &tellegen::settings::SettingsRequest::new(tellegen::settings::Calculation::McAcPf)
            .with_overrides(overrides),
    )?;
    serde_json::from_value(serde_json::Value::Object(resolved.effective)).map_err(|e| e.to_string())
}

/// The output a `solve-mc` call asks for, taken from its OPTIONS_JSON
/// before the remaining keys are resolved as solver settings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct McOutputView {
    output: McOutput,
    profile: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum McOutput {
    #[default]
    Full,
    Summary,
    Tables,
}

impl McOutputView {
    /// Remove the CLI-only `output` and `profile` keys from the overrides.
    fn split(
        mut overrides: serde_json::Map<String, serde_json::Value>,
    ) -> Result<(serde_json::Map<String, serde_json::Value>, Self), String> {
        let mut view = Self::default();
        if let Some(output) = overrides.remove("output") {
            view.output = serde_json::from_value(output)
                .map_err(|_| "`output` must be \"full\", \"summary\" or \"tables\"".to_owned())?;
        }
        if let Some(profile) = overrides.remove("profile") {
            view.profile = profile
                .as_bool()
                .ok_or_else(|| "`profile` must be true or false".to_owned())?;
        }
        Ok((overrides, view))
    }
}

/// Solve a multiconductor case and print the view `view` asks for.
///
/// The default view returns the complete result from the JSON solver. For profiling,
/// a summary, or tables, [`tellegen::McPfSession`] measures each phase and builds
/// the requested output.
fn solve_mc_command(
    bmopf: bool,
    input: &str,
    options: tellegen::McPfOptions,
    view: McOutputView,
) -> Result<String, String> {
    if view == McOutputView::default() {
        return if bmopf {
            tellegen::solve_bmopf_json(input, &options)
        } else {
            tellegen::solve_mc_module_json(input, &options)
        };
    }
    let (session, profile) = if bmopf {
        let started = std::time::Instant::now();
        let instance = tellegen::parse_bmopf_instance(input)?;
        let parse_ms = started.elapsed().as_secs_f64() * 1_000.0;
        let session = tellegen::McPfSession::new(instance, options)?;
        let mut profile = session.profile();
        profile.parse_ms = parse_ms;
        profile.total_ms += parse_ms;
        (session, profile)
    } else {
        let session = tellegen::McPfSession::from_module_json(input, options)?;
        let profile = session.profile();
        (session, profile)
    };
    let profile = view.profile.then(|| (profile, std::time::Instant::now()));
    match view.output {
        McOutput::Full => with_profile(&session.build_result()?, profile),
        McOutput::Summary => with_profile(session.summary(), profile),
        McOutput::Tables => with_profile(
            &McTablesView {
                summary: session.summary(),
                tables: session.result_tables()?,
            },
            profile,
        ),
    }
}

const IMPORT_OPENDSS_USAGE: &str = "usage: tellegen import-opendss PATH [--written-equipment-settings] [--energized-network] [--max-include-bytes N] [--max-properties N]";

/// Read an OpenDSS master file from disk, with its includes, and return the
/// stored module `solve-mc` accepts. Diagnostics stay in the module.
fn import_opendss(args: &[String]) -> Result<String, String> {
    let mut path = None;
    let mut written_settings = false;
    let mut energized = false;
    let mut limits = powerio::dist::DssReadLimits::default();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let mut count = || {
            it.next()
                .and_then(|value| value.parse::<usize>().ok())
                .ok_or_else(|| IMPORT_OPENDSS_USAGE.to_owned())
        };
        match arg.as_str() {
            "--written-equipment-settings" => written_settings = true,
            "--energized-network" => energized = true,
            "--max-include-bytes" => limits = limits.max_include_bytes(count()?),
            "--max-properties" => limits = limits.max_properties(count()?),
            other if path.is_none() && !other.starts_with("--") => path = Some(other),
            _ => return Err(IMPORT_OPENDSS_USAGE.to_owned()),
        }
    }
    let path = path.ok_or_else(|| IMPORT_OPENDSS_USAGE.to_owned())?;
    let source = powerio::Source::open(path).map_err(|e| e.to_string())?;
    let options = powerio::ParseOptions::default()
        .format("dss")
        .map_err(|e| e.to_string())?
        .dss_limits(limits);
    let mut module = powerio::parse_with_options(source, &options).map_err(|e| e.to_string())?;
    module = match (written_settings, energized) {
        (true, true) => tellegen::prepare_mc_fixed_controls_energized_network(&module)?.0,
        (true, false) => tellegen::prepare_mc_fixed_controls(&module)?,
        (false, true) => tellegen::prepare_mc_energized_network(&module)?.0,
        (false, false) => module,
    };
    serialize_module(&module)
}

/// The `"tables"` view: the summary and the columnar result tables.
#[derive(Serialize, JsonSchema)]
struct McTablesView<'a> {
    summary: &'a tellegen::McPfSummary,
    tables: tellegen::McPfResultTables,
}

/// The `profile` object a profiled view carries: the session's solve phases
/// plus the two output phases the CLI times itself.
#[derive(Serialize, Deserialize, JsonSchema)]
struct McSolveProfile {
    #[serde(flatten)]
    solve: tellegen::McPfProfile,
    /// Milliseconds building the printed view (the full result, the summary
    /// or the tables) from the solved session.
    output_ms: f64,
    /// Milliseconds writing that view as JSON text.
    serialize_ms: f64,
}

/// Serialize `view`, adding the solve profile as a `profile` field when one
/// was requested. `output_ms` is the time from `profile` being taken to the
/// start of serialization, which is building `view`; `serialize_ms` is the
/// time spent writing `view` as JSON text. The view's bytes are the same with
/// or without the profile.
fn with_profile<T: Serialize>(
    view: &T,
    profile: Option<(tellegen::McPfProfile, std::time::Instant)>,
) -> Result<String, String> {
    let Some((solve, started)) = profile else {
        return serde_json::to_string(view).map_err(|e| e.to_string());
    };
    let output_ms = started.elapsed().as_secs_f64() * 1_000.0;
    let serializing = std::time::Instant::now();
    let mut text = serde_json::to_string(view).map_err(|e| e.to_string())?;
    let serialize_ms = serializing.elapsed().as_secs_f64() * 1_000.0;
    let profile = serde_json::to_string(&McSolveProfile {
        solve,
        output_ms,
        serialize_ms,
    })
    .map_err(|e| e.to_string())?;
    // Every view is a JSON object: add `profile` as its last field.
    if text.len() < 2 || !text.starts_with('{') || text.pop() != Some('}') {
        return Err("solve-mc view is not a JSON object".to_owned());
    }
    if text.len() > 1 {
        text.push(',');
    }
    text.push_str("\"profile\":");
    text.push_str(&profile);
    text.push('}');
    Ok(text)
}

/// The solve request named by the first argument: `{}` when empty, the
/// contents of the file when it is `@PATH`, otherwise the argument itself.
fn request_text(arg: &str) -> Result<String, String> {
    if arg.is_empty() {
        return Ok("{}".to_owned());
    }
    match arg.strip_prefix('@') {
        Some(path) => std::fs::read_to_string(path)
            .map_err(|e| format!("failed to read request file {path}: {e}")),
        None => Ok(arg.to_owned()),
    }
}

fn study_command() -> Result<String, String> {
    use tellegen::document::StudyBundle;
    use tellegen::study_ops::{create_study, execute_study, CreateStudy, StudyRequest};
    use tellegen::study_storage::FileStudyStore;
    let args = std::env::args().skip(2).collect::<Vec<_>>();
    let progress = args.len() == 3 && args[0] == "run" && args[2] == "--progress";
    if args.len() != 2 && !progress {
        return Err("usage: tellegen study create|inspect|run|export|import PATH [--progress for run] (JSON request on stdin for create/run/import)".into());
    }
    let store = FileStudyStore::new(&args[1]);
    match args[0].as_str() {
        "create" => {
            let request: CreateStudy =
                serde_json::from_str(&read_stdin()?).map_err(|e| e.to_string())?;
            let bundle = create_study(request)?;
            store.create(&bundle)?;
            serde_json::to_string(&bundle.summary(8)).map_err(|e| e.to_string())
        }
        "inspect" => serde_json::to_string(&store.load()?.summary(8)).map_err(|e| e.to_string()),
        "export" => store.load()?.export(),
        "import" => {
            let bundle = StudyBundle::import(&read_stdin()?)?;
            store.create(&bundle)?;
            serde_json::to_string(&bundle.summary(8)).map_err(|e| e.to_string())
        }
        "run" => {
            let request: StudyRequest =
                serde_json::from_str(&read_stdin()?).map_err(|e| e.to_string())?;
            let expected = request.expected_revision;
            let mut bundle = store.load()?;
            let cancelled = Arc::new(AtomicBool::new(false));
            cancel_on_termination(cancelled.clone())?;
            let mut checkpoint = 0usize;
            let result = execute_study(&mut bundle, request, || {
                checkpoint += 1;
                if progress {
                    eprintln!(
                        "{}",
                        serde_json::json!({ "event": "study_checkpoint", "index": checkpoint })
                    );
                }
                cancelled.load(Ordering::Relaxed)
            })?;
            store.commit(expected, &bundle)?;
            serde_json::to_string(&result.output(&bundle)?).map_err(|e| e.to_string())
        }
        _ => Err("unknown Study command; use create, inspect, run, export or import".into()),
    }
}

fn run(operation: impl FnOnce() -> Result<String, String>) -> ExitCode {
    match operation() {
        Ok(out) => {
            println!("{out}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("tellegen: {e}");
            ExitCode::FAILURE
        }
    }
}

fn read_stdin() -> Result<String, String> {
    let mut text = String::new();
    std::io::stdin()
        .read_to_string(&mut text)
        .map_err(|e| format!("failed to read stdin: {e}"))?;
    if text.trim().is_empty() {
        return Err(format!("no input on stdin\n\n{USAGE}"));
    }
    Ok(text)
}

/// The producer identity every emitted artifact carries.
fn producer_string() -> String {
    format!(
        "tellegen {} (b-theta, kkt-implicit)",
        env!("CARGO_PKG_VERSION")
    )
}

fn instance_from_module_json(text: &str) -> Result<PioModule<DcOpfInstance>, String> {
    let module = deserialize_module(text)?;
    match module.value() {
        PioValue::DcOpfInstance(_) => module.try_map_value(|value| match value {
            PioValue::DcOpfInstance(instance) => Ok(instance),
            other => Err(other.type_name().to_owned()),
        }),
        PioValue::BalancedNetwork(_) => balanced_module(module)?
            .try_map_value(DcOpfInstance::from_network)
            .map_err(|e| e.to_string()),
        other => Err(format!(
            "the module holds a {} value; solve-module and plan accept \
             powerio.DcOpfInstance or powerio.BalancedNetwork",
            other.type_name()
        )),
    }
}

fn solution_module_json(
    source_module: PioModule<DcOpfInstance>,
    solution: powerio::DcOpfSolution,
) -> Result<String, String> {
    let mut module = source_module
        .map_value(|_| PioValue::DcOpfSolution(solution))
        .sever_source()
        .with_producer(
            powerio::Producer::new("tellegen", env!("CARGO_PKG_VERSION"))
                .map_err(|e| e.to_string())?,
        );
    module.sever_value_targets();
    serialize_module(&module)
}

fn solve_module() -> Result<String, String> {
    solve_module_text(&read_stdin()?)
}

/// Read one stored PowerIO document through the universal reader, then solve
/// its DC OPF instance or materialize the default instance for a network.
fn solve_module_text(text: &str) -> Result<String, String> {
    let source_module = instance_from_module_json(text)?;
    let instance = Arc::new(source_module.value().clone());
    let solution = tellegen::solve_dc_opf_instance(instance, producer_string())?;
    solution_module_json(source_module, solution)
}

/// A PowerIO IR document, carried as JSON and described by PowerIO's own
/// schema in the `describe` output.
type PowerIoModule = serde_json::Value;
type CapabilitiesResponse = Vec<tellegen::ProblemCaps>;

/// The JSON Schema of a PowerIO IR document.
fn ir_schema() -> Result<serde_json::Value, String> {
    serde_json::to_value(powerio::generate_ir_schema()).map_err(|error| error.to_string())
}

fn ir_field_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    powerio::generate_ir_schema()
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PlanRequest {
    #[schemars(schema_with = "ir_field_schema")]
    module: PowerIoModule,
    spec: CapacityPlanSpec,
}

fn parse_plan_request(text: &str) -> Result<(String, CapacityPlanSpec), String> {
    let request: PlanRequest =
        serde_json::from_str(text).map_err(|e| format!("unreadable planning request: {e}"))?;
    let module_json =
        serde_json::to_string(&request.module).map_err(|e| format!("unreadable module: {e}"))?;
    Ok((module_json, request.spec))
}

fn plan_from_stdin() -> Result<String, String> {
    plan_from_text(&read_stdin()?)
}

fn plan_from_text(text: &str) -> Result<String, String> {
    let (module_json, spec) = parse_plan_request(text)?;
    let source_module = instance_from_module_json(&module_json)?;
    let instance = Arc::new(source_module.value().clone());
    let execution = tellegen::plan::plan_capacity(instance, &spec)?;
    let (outcome, solution) = execution.into_solution(producer_string())?;
    let solution_module = solution_module_json(source_module, solution)?;

    let out = PlanResponse {
        plan: outcome,
        solution_module: serde_json::from_str(&solution_module).map_err(|e| e.to_string())?,
    };
    serde_json::to_string(&out).map_err(|e| e.to_string())
}

const DESCRIBE_FORMAT: &str = "tellegen.cli/1";

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PlanResponse {
    plan: tellegen::plan::CapacityPlanOutcome,
    #[schemars(schema_with = "ir_field_schema")]
    solution_module: PowerIoModule,
}

fn describe_value() -> Result<serde_json::Value, String> {
    Ok(serde_json::json!({
        "format": DESCRIBE_FORMAT,
        "tellegen_version": tellegen::VERSION,
        "powerio_version": env!("TELLEGEN_POWERIO_VERSION"),
        "settings": tellegen::settings::describe(),
        "calculation_request": schemars::schema_for!(tellegen::settings::CalculationRequest),
        "schemas": {
            "mc_pf_options": schemars::schema_for!(tellegen::McPfOptions),
            "mc_pf_result": schemars::schema_for!(tellegen::McPfResult),
            "mc_pf_summary": schemars::schema_for!(tellegen::McPfSummary),
            "mc_pf_result_tables": schemars::schema_for!(tellegen::McPfResultTables),
            "mc_pf_profile": schemars::schema_for!(tellegen::McPfProfile),
            "mc_pf_tables_view": schemars::schema_for!(McTablesView<'static>),
            "mc_simulation_report": schemars::schema_for!(simulate_mc::SimulationReport),
            "mc_pf_solve_profile": schemars::schema_for!(McSolveProfile),
            "study_bundle": schemars::schema_for!(tellegen::document::StudyBundle),
            "study_create": schemars::schema_for!(tellegen::study_ops::CreateStudy),
            "study_request": schemars::schema_for!(tellegen::study_ops::StudyRequest),
            "study_result": schemars::schema_for!(tellegen::study_ops::StudyOperationOutput),

            "powerio_module": ir_schema()?,
            "capacity_plan_spec": serde_json::to_value(schemars::schema_for!(CapacityPlanSpec))
                .map_err(|error| error.to_string())?,
            "plan_request": serde_json::to_value(schemars::schema_for!(PlanRequest))
                .map_err(|error| error.to_string())?,
            "plan_response": serde_json::to_value(schemars::schema_for!(PlanResponse))
                .map_err(|error| error.to_string())?,
            "solve_response": ir_schema()?,
            "solve_request": schemars::schema_for!(tellegen::ControlledRequest),
            "solve_outcome": schemars::schema_for!(tellegen::SolveOutcome),
            "solve_result": serde_json::to_value(schemars::schema_for!(tellegen::SolveOutput))
                .map_err(|error| error.to_string())?,
            "capabilities_response":
                serde_json::to_value(schemars::schema_for!(CapabilitiesResponse))
                    .map_err(|error| error.to_string())?,
        }
    }))
}

fn describe_json() -> Result<String, String> {
    serde_json::to_string(&describe_value()?).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEST_CASE: &str = r#"function mpc = case2_cli
mpc.version = '2';
mpc.baseMVA = 100;
mpc.bus = [
  1 3  0 0 0 0 1 1 0 230 1 1.1 0.9;
  2 1 50 0 0 0 1 1 0 230 1 1.1 0.9;
];
mpc.gen = [
  1 50 0 100 -100 1 100 1 200 0;
];
mpc.branch = [
  1 2 0 0.1 0 100 100 100 0 0 1 -360 360;
];
mpc.gencost = [
  2 0 0 3 0.01 10 0;
];
"#;

    fn test_module_json() -> String {
        let source = powerio::Source::from_memory("case2_cli.m", TEST_CASE.as_bytes().to_vec())
            .expect("case source");
        let options = powerio::ParseOptions::default()
            .format("matpower")
            .expect("MATPOWER format");
        let module = powerio::parse_with_options(source, &options).expect("parse case");
        serialize_module(&module).expect("emit test module")
    }

    fn test_plan_spec() -> CapacityPlanSpec {
        serde_json::from_value(serde_json::json!({
            "objective": {
                "kind": "weighted_lmp",
                "weights": [{"bus": 2, "weight": 1.0}]
            },
            "candidates": ["1-2"],
            "max_increase_per_branch_mw": 5.0,
            "budget_mw": 5.0,
            "increment_mw": 5.0,
            "max_changed_lines": 1,
            "exact_solve_budget": 1
        }))
        .expect("plan spec")
    }

    fn test_plan_request(candidates: Vec<String>) -> serde_json::Value {
        serde_json::json!({
            "module": serde_json::from_str::<PowerIoModule>(&test_module_json())
                .expect("stored test module"),
            "spec": {
                "objective": {
                    "kind": "weighted_lmp",
                    "weights": [{"bus": 1, "weight": 1.0}]
                },
                "candidates": candidates,
                "max_increase_per_branch_mw": 10.0,
                "budget_mw": 10.0,
                "increment_mw": 5.0,
                "max_changed_lines": 1,
                "exact_solve_budget": 2
            }
        })
    }

    #[test]
    fn import_opendss_reads_includes_and_applies_the_requested_preparation() {
        let dir = std::env::temp_dir().join(format!("tellegen-import-dss-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("Master.dss"),
            "clear\nnew circuit.c basekv=12.47\nredirect Lines.dss\nredirect Loads.dss\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("Loads.dss"),
            "new load.ld bus1=lb phases=3 kv=12.47 kw=90 kvar=30\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("Lines.dss"),
            "new line.a phases=3 bus1=sourcebus bus2=lb r1=.3 x1=.6 r0=.6 x0=1.2 c1=0 c0=0 length=1 units=km\n\
             new line.dead phases=3 bus1=island1 bus2=island2 r1=.3 x1=.6 r0=.6 x0=1.2 c1=0 c0=0 length=1 units=km\n\
             new fuse.f monitoredobj=line.a ratedcurrent=100\n",
        )
        .unwrap();
        let master = dir.join("Master.dss").to_string_lossy().into_owned();
        let args = |extra: &[&str]| -> Vec<String> {
            std::iter::once(master.as_str())
                .chain(extra.iter().copied())
                .map(str::to_owned)
                .collect()
        };
        // As written, the fuse blocks a calculation; the module still imports.
        let plain = import_opendss(&args(&[])).unwrap();
        assert!(tellegen::solve_mc_module_json(&plain, &Default::default()).is_err());
        let prepared = import_opendss(&args(&[
            "--written-equipment-settings",
            "--energized-network",
            "--max-include-bytes",
            "1048576",
            "--max-properties",
            "100000",
        ]))
        .unwrap();
        let solved: serde_json::Value = serde_json::from_str(
            &tellegen::solve_mc_module_json(&prepared, &Default::default()).unwrap(),
        )
        .unwrap();
        assert_eq!(solved["converged"], true);
        assert_eq!(solved["network_scope"]["excluded_bus_count"], 2);
        // Past the limit the next include is refused and the read fails.
        assert!(import_opendss(&args(&["--max-include-bytes", "1"])).is_err());
        assert!(import_opendss(&args(&["--max-properties"])).is_err());
        assert!(import_opendss(&[]).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn request_text_reads_a_file_when_prefixed_with_at() {
        assert_eq!(request_text("").unwrap(), "{}");
        assert_eq!(
            request_text("{\"formulation\":\"dcopf\"}").unwrap(),
            "{\"formulation\":\"dcopf\"}"
        );
        let path =
            std::env::temp_dir().join(format!("tellegen-request-{}.json", std::process::id()));
        std::fs::write(&path, "{\"formulation\":\"dcopf\"}").unwrap();
        let text = request_text(&format!("@{}", path.display())).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(text, "{\"formulation\":\"dcopf\"}");
        assert!(request_text("@/nonexistent/request.json").is_err());
    }

    #[test]
    fn planning_request_accepts_a_candidate_list_larger_than_windows_argv() {
        let candidates: Vec<String> = (0..5_000)
            .map(|index| format!("branches:{index}"))
            .collect();
        let request = test_plan_request(candidates);
        let text = serde_json::to_string(&request).expect("request JSON");
        assert!(
            text.len() > 32_767,
            "fixture must exceed the Windows argv limit"
        );

        let (_, spec) = parse_plan_request(&text).expect("stdin planning request");
        assert_eq!(spec.candidates.len(), 5_000);
        assert_eq!(spec.candidates[4_999], "branches:4999");
    }

    #[test]
    fn runtime_outputs_match_each_named_schema() {
        let module_json = test_module_json();
        let module: PowerIoModule =
            serde_json::from_str(&module_json).expect("powerio_module runtime value");

        let capabilities_json = tellegen::capabilities_json();
        let capabilities: CapabilitiesResponse =
            serde_json::from_str(&capabilities_json).expect("capabilities_response runtime value");
        assert!(!capabilities.is_empty());

        let request = PlanRequest {
            module,
            spec: test_plan_spec(),
        };
        let request_json = serde_json::to_string(&request).expect("plan_request runtime value");
        let _: PlanRequest =
            serde_json::from_str(&request_json).expect("typed plan_request runtime value");

        let plan_json = plan_from_text(&request_json).expect("plan response");
        let plan: PlanResponse =
            serde_json::from_str(&plan_json).expect("plan_response runtime value");
        assert_eq!(plan.plan.exact_solves, 1);
        let plan_module_json =
            serde_json::to_string(&plan.solution_module).expect("plan solution module");
        assert_eq!(
            deserialize_module(&plan_module_json)
                .expect("read plan solution")
                .value()
                .type_name(),
            "powerio.DcOpfSolution"
        );

        let solve_json = solve_module_text(&module_json).expect("solve response");
        let solve: PowerIoModule =
            serde_json::from_str(&solve_json).expect("solve_response runtime value");
        let solve_module_json = serde_json::to_string(&solve).expect("solve solution module");
        assert_eq!(
            deserialize_module(&solve_module_json)
                .expect("read solve solution")
                .value()
                .type_name(),
            "powerio.DcOpfSolution"
        );
    }

    /// Every key of `value` is a property its schema lists, and every
    /// property the schema requires is present.
    fn assert_object_matches_schema(value: &serde_json::Value, schema: &serde_json::Value) {
        let keys = value.as_object().expect("object");
        let properties = schema["properties"].as_object().expect("schema properties");
        for key in keys.keys() {
            assert!(properties.contains_key(key), "{key} is not in the schema");
        }
        for required in schema["required"].as_array().expect("required list") {
            let required = required.as_str().unwrap();
            assert!(keys.contains_key(required), "missing required {required}");
        }
    }

    #[test]
    fn mc_views_match_their_named_schemas() {
        const MODULE: &str = include_str!(
            "../../../apps/web/tests/fixtures/mc-pf-browser/public/mc-pf-three-phase.pio.json"
        );
        let schemas = describe_value().expect("describe output")["schemas"].clone();
        let solve = |output: McOutput| -> serde_json::Value {
            let text = solve_mc_command(
                false,
                MODULE,
                tellegen::McPfOptions::default(),
                McOutputView {
                    output,
                    profile: true,
                },
            )
            .expect("solve-mc view");
            serde_json::from_str(&text).expect("view JSON")
        };

        let mut tables = solve(McOutput::Tables);
        let profile = tables.as_object_mut().unwrap().remove("profile").unwrap();
        assert_object_matches_schema(&profile, &schemas["mc_pf_solve_profile"]);
        assert_eq!(
            profile.as_object().unwrap().len(),
            schemas["mc_pf_solve_profile"]["properties"]
                .as_object()
                .unwrap()
                .len()
        );
        let _: McSolveProfile = serde_json::from_value(profile).expect("typed profile");
        assert_object_matches_schema(&tables, &schemas["mc_pf_tables_view"]);
        assert_object_matches_schema(&tables["tables"], &schemas["mc_pf_result_tables"]);
        assert_object_matches_schema(&tables["summary"], &schemas["mc_pf_summary"]);

        let mut summary = solve(McOutput::Summary);
        summary.as_object_mut().unwrap().remove("profile").unwrap();
        let _: tellegen::McPfSummary = serde_json::from_value(summary).expect("typed summary");
    }

    #[test]
    fn describe_schemas_match_the_runtime_plan_envelope() {
        let description = describe_value().expect("describe output");
        assert_eq!(description["format"], DESCRIBE_FORMAT);
        assert_eq!(description["tellegen_version"], tellegen::VERSION);
        assert_eq!(
            description["powerio_version"],
            env!("TELLEGEN_POWERIO_VERSION")
        );

        let spec_properties = description["schemas"]["capacity_plan_spec"]["properties"]
            .as_object()
            .expect("CapacityPlanSpec properties");
        let expected_spec = [
            "objective",
            "candidates",
            "max_increase_per_branch_mw",
            "budget_mw",
            "increment_mw",
            "max_changed_lines",
            "exact_solve_budget",
        ];
        assert_eq!(spec_properties.len(), expected_spec.len());
        for field in expected_spec {
            assert!(spec_properties.contains_key(field), "missing {field}");
        }

        let module_properties = description["schemas"]["powerio_module"]["properties"]
            .as_object()
            .expect("IR document properties");
        for field in ["schema", "version", "producer", "value"] {
            assert!(module_properties.contains_key(field), "missing {field}");
        }

        let request_properties = description["schemas"]["plan_request"]["properties"]
            .as_object()
            .expect("PlanRequest properties");
        assert_eq!(request_properties.len(), 2);
        assert!(request_properties.contains_key("module"));
        assert!(request_properties.contains_key("spec"));

        let response_properties = description["schemas"]["plan_response"]["properties"]
            .as_object()
            .expect("PlanResponse properties");
        assert_eq!(response_properties.len(), 2);
        assert!(response_properties.contains_key("plan"));
        assert!(response_properties.contains_key("solution_module"));

        assert_eq!(
            description["schemas"]["solve_response"],
            description["schemas"]["powerio_module"]
        );
        assert_eq!(
            description["schemas"]["capabilities_response"]["type"],
            "array"
        );
    }

    #[test]
    fn describe_and_capabilities_advertise_linear_constraints() {
        let description = describe_value().expect("describe output");
        let request = &description["schemas"]["solve_request"];
        assert!(request["properties"]["constraints"].is_object());
        for control in ["solver", "soft_limits", "opf_start"] {
            assert!(request["properties"][control].is_object(), "{control}");
        }
        assert!(description["schemas"]["solve_outcome"].is_object());
        let term = &request["$defs"]["ConstraintTermKind"];
        let kinds: Vec<&str> = term["oneOf"]
            .as_array()
            .expect("documented term kinds")
            .iter()
            .map(|kind| kind["const"].as_str().expect("tag"))
            .collect();
        assert_eq!(kinds, ["branch_flow", "bus_injection", "generator"]);
        assert!(description["schemas"]["solve_result"]["properties"]["constraints"].is_object());

        let capabilities: CapabilitiesResponse =
            serde_json::from_str(&tellegen::capabilities_json()).expect("capabilities");
        let dc_opf = capabilities
            .iter()
            .find(|caps| caps.formulation == tellegen::Problem::DcOpf)
            .expect("dcopf");
        assert_eq!(dc_opf.constraints.len(), 3);

        // The default command solves a request carrying a constraint. The test
        // case's one line carries the whole 50 MW load.
        let request = serde_json::json!({
            "constraints": [{
                "id": "line",
                "terms": [{ "kind": "branch_flow", "element": 1, "coefficient": 1.0 }],
                "upper": 60.0
            }]
        });
        let response: serde_json::Value = serde_json::from_str(
            &tellegen::solve_module_json(&test_module_json(), &request.to_string())
                .expect("constrained solve"),
        )
        .expect("response");
        let row = &response["constraints"][0];
        assert_eq!(row["id"], "line");
        assert!((row["value"].as_f64().unwrap() - 50.0).abs() < 1e-5);
        assert_eq!(row["binding"], false);
        assert!(row["shadow_price"].as_f64().unwrap().abs() < 1e-6);
    }
}
