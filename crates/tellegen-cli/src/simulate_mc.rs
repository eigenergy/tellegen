//! `tellegen simulate-mc`: run an OpenDSS time simulation and write its steps
//! as CSV.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use powerio::{DssSimulationImportOptions, McObservationRequest, McSequentialSimulation};
use schemars::JsonSchema;
use serde::Serialize;
use tellegen::{
    McComplex, McSimulationOptions, McSimulationSession, McSimulationStatus, McSimulationStep,
    McSimulationTotals, McStepFailure, McStepStatus,
};

const USAGE: &str = "usage: tellegen simulate-mc PATH [--csv FILE] [--voltages all|BUS[,BUS...]] \
[--flows KIND.NAME[,KIND.NAME...]] [--include-root DIR] [--controls-off] [--steps N] \
[--options JSON] [--max-include-bytes N] [--max-properties N]";

#[derive(Debug, Default)]
struct Args {
    path: PathBuf,
    csv: Option<PathBuf>,
    voltages: Vec<String>,
    flows: Vec<String>,
    include_root: Option<PathBuf>,
    controls_off: bool,
    steps: Option<u64>,
    options: Option<String>,
    limits: powerio::dist::DssReadLimits,
}

impl Args {
    fn parse(args: &[String]) -> Result<Self, String> {
        let mut parsed = Self::default();
        let mut path = None;
        let mut it = args.iter();
        while let Some(arg) = it.next() {
            let mut value = || {
                it.next()
                    .filter(|value| !value.is_empty())
                    .ok_or_else(|| format!("{arg} needs a value\n{USAGE}"))
            };
            let count = |text: &String| {
                text.parse::<usize>()
                    .map_err(|_| format!("{arg} needs a whole number, not `{text}`"))
            };
            match arg.as_str() {
                "--csv" => parsed.csv = Some(value()?.into()),
                "--voltages" => parsed.voltages.extend(list(value()?)),
                "--flows" => parsed.flows.extend(list(value()?)),
                "--include-root" => parsed.include_root = Some(value()?.into()),
                "--controls-off" => parsed.controls_off = true,
                "--steps" => parsed.steps = Some(count(value()?)? as u64),
                "--options" => parsed.options = Some(value()?.clone()),
                "--max-include-bytes" => {
                    parsed.limits = parsed.limits.max_include_bytes(count(value()?)?);
                }
                "--max-properties" => {
                    parsed.limits = parsed.limits.max_properties(count(value()?)?);
                }
                other if path.is_none() && !other.starts_with("--") => path = Some(other),
                other => return Err(format!("unexpected argument `{other}`\n{USAGE}")),
            }
        }
        parsed.path = path.ok_or_else(|| USAGE.to_owned())?.into();
        if parsed.csv.is_none() && !(parsed.voltages.is_empty() && parsed.flows.is_empty()) {
            return Err("--voltages and --flows add columns to the file --csv names".to_owned());
        }
        Ok(parsed)
    }
}

fn list(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(',')
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(str::to_owned)
}

/// How a run ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum RunStatus {
    /// Every step of the simulation is complete.
    Finished,
    /// Stopped early by `--steps` or an interrupt.
    Stopped,
    /// A step did not converge. The steps before it stand.
    Failed,
}

/// The JSON object `simulate-mc` prints.
#[derive(Debug, Serialize, JsonSchema)]
pub(crate) struct SimulationReport {
    status: RunStatus,
    /// Steps the simulation asks for.
    step_count: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    failure: Option<McStepFailure>,
    /// Totals over the completed steps.
    totals: McSimulationTotals,
    /// What the import changed or left out.
    warnings: Vec<String>,
}

pub(crate) fn command(
    args: &[String],
    install_cancel: fn(Arc<AtomicBool>) -> Result<(), String>,
) -> Result<ExitCode, String> {
    let args = Args::parse(args)?;
    let mut source = powerio::Source::open(&args.path)
        .map_err(|e| e.to_string())?
        .with_format(powerio::FormatId::new("dss").map_err(|e| e.to_string())?);
    if let Some(root) = &args.include_root {
        source = source
            .with_acquisition_root(root)
            .map_err(|e| e.to_string())?;
    }
    let import = DssSimulationImportOptions::default()
        .with_read_limits(args.limits)
        .with_controls_off_override(args.controls_off);
    let module = powerio::import_dss_sequential_simulation_with_options(source, &import)
        .map_err(|e| e.to_string())?;
    let warnings = module
        .diagnostics()
        .iter()
        .filter(|d| d.severity() == powerio::DiagnosticSeverity::Warning)
        .map(|d| format!("{}: {}", d.code(), d.message()))
        .collect();
    let requests = requests(module.value(), &args)?;
    let options = McSimulationOptions {
        power_flow: super::mc_pf_options(super::json_overrides(args.options.as_deref())?)?,
        ..Default::default()
    };
    let mut run = McSimulationSession::from_module(&module, options)?;
    run.observe(&requests)?;

    let stop = Arc::new(AtomicBool::new(false));
    install_cancel(stop.clone())?;
    let mut csv = args.csv.as_ref().map(CsvFile::create).transpose()?;
    if let Some(csv) = &mut csv {
        csv.header(&run)?;
    }
    let limit = args.steps.unwrap_or(u64::MAX);
    while run.completed_steps() < limit && !stop.load(Ordering::Relaxed) {
        // A failure is read from the status below.
        let Ok(Some(step)) = run.step() else { break };
        if let Some(csv) = &mut csv {
            csv.row(&step)?;
        }
    }
    if let Some(csv) = csv {
        csv.finish()?;
    }

    let (status, failure) = match run.status() {
        McSimulationStatus::Finished => (RunStatus::Finished, None),
        McSimulationStatus::Failed(failure) => (RunStatus::Failed, Some(failure)),
        _ => (RunStatus::Stopped, None),
    };
    let report = SimulationReport {
        status,
        step_count: run.simulation().settings().step_count,
        failure,
        totals: run.totals().clone(),
        warnings,
    };
    println!(
        "{}",
        serde_json::to_string(&report).map_err(|e| e.to_string())?
    );
    if let Some(failure) = &report.failure {
        eprintln!("tellegen: {failure}");
        return Ok(ExitCode::FAILURE);
    }
    if status == RunStatus::Stopped && stop.load(Ordering::Relaxed) {
        eprintln!("tellegen: interrupted; the completed steps were written");
        return Ok(ExitCode::from(130));
    }
    Ok(ExitCode::SUCCESS)
}

/// The observation requests `--voltages` and `--flows` name. OpenDSS names do
/// not depend on case, so neither do these.
fn requests(
    simulation: &McSequentialSimulation,
    args: &Args,
) -> Result<Vec<McObservationRequest>, String> {
    let network = simulation.network();
    let mut requests = Vec::new();
    if args.voltages.iter().any(|v| v.eq_ignore_ascii_case("all")) {
        requests.push(McObservationRequest::AllTerminalVoltages);
    } else if !args.voltages.is_empty() {
        let mut terminals = Vec::new();
        for name in &args.voltages {
            let bus = network
                .buses()
                .iter()
                .find(|bus| bus.id.eq_ignore_ascii_case(name))
                .ok_or_else(|| format!("the network has no bus `{name}`"))?;
            terminals.extend(bus.terminals.iter().map(|t| (bus.id.clone(), t.clone())));
        }
        requests.push(McObservationRequest::TerminalVoltages { terminals });
    }
    for flow in &args.flows {
        let (kind, name) = flow
            .split_once('.')
            .ok_or_else(|| format!("`{flow}` is not KIND.NAME, such as line.l1"))?;
        requests.push(match kind.to_ascii_lowercase().as_str() {
            "line" => McObservationRequest::LineFlows {
                lines: named(kind, name, network.lines().iter().map(|l| &l.name))?,
            },
            "transformer" => McObservationRequest::TransformerFlows {
                transformers: named(kind, name, network.transformers().iter().map(|t| &t.name))?,
            },
            "load" => McObservationRequest::LoadPowers {
                loads: named(kind, name, network.loads().iter().map(|l| &l.name))?,
            },
            "source" | "vsource" => McObservationRequest::SourcePowers {
                sources: named(kind, name, network.sources().iter().map(|s| &s.name))?,
            },
            _ => {
                return Err(format!(
                    "`{flow}`: --flows takes line, transformer, load or source"
                ))
            }
        });
    }
    Ok(requests)
}

/// The network's spelling of `name`, as the one-item list a request takes.
fn named<'a>(
    kind: &str,
    name: &str,
    mut names: impl Iterator<Item = &'a String>,
) -> Result<Vec<String>, String> {
    names
        .find(|candidate| candidate.eq_ignore_ascii_case(name))
        .map(|found| vec![found.clone()])
        .ok_or_else(|| format!("the network has no {kind} `{name}`"))
}

const STEP_COLUMNS: &str = "step,time_s,status,damping,iterations,min_load_voltage_pu,\
max_load_voltage_pu,source_p_w,source_q_var,load_p_w,load_q_var,loss_p_w,loss_q_var,\
source_impedance_loss_p_w,source_impedance_loss_q_var";

/// One row per completed step, written as the run goes on.
struct CsvFile {
    path: PathBuf,
    out: BufWriter<File>,
}

impl CsvFile {
    fn create(path: &PathBuf) -> Result<Self, String> {
        let file =
            File::create(path).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        Ok(Self {
            path: path.clone(),
            out: BufWriter::new(file),
        })
    }

    fn header(&mut self, run: &McSimulationSession) -> Result<(), String> {
        let mut line = STEP_COLUMNS.to_owned();
        for channel in run.channels() {
            line.push(',');
            line.push_str(&field(&channel.to_string()));
        }
        self.line(&line)
    }

    fn row(&mut self, step: &McSimulationStep) -> Result<(), String> {
        let status = match step.status {
            McStepStatus::Converged => "converged",
            McStepStatus::ConvergedWithLowerDamping => "converged_with_lower_damping",
            _ => "unknown",
        };
        let optional = |value: Option<f64>| value.map_or(String::new(), |v| v.to_string());
        let mut line = format!(
            "{},{},{status},{},{},{},{}",
            step.schedule.step_index,
            step.schedule.sample_time.as_seconds_f64(),
            step.damping,
            step.iterations,
            optional(step.summary.min_voltage_pu),
            optional(step.summary.max_voltage_pu),
        );
        let powers: [McComplex; 4] = [
            step.source_power,
            step.load_power,
            step.loss_power,
            step.source_impedance_loss,
        ];
        let powers = powers.iter().flat_map(|p| [p.re, p.im]);
        for value in powers.chain(step.values.iter().copied()) {
            line.push(',');
            line.push_str(&value.to_string());
        }
        self.line(&line)
    }

    fn line(&mut self, line: &str) -> Result<(), String> {
        writeln!(self.out, "{line}")
            .map_err(|e| format!("cannot write {}: {e}", self.path.display()))
    }

    fn finish(mut self) -> Result<(), String> {
        self.out
            .flush()
            .map_err(|e| format!("cannot write {}: {e}", self.path.display()))
    }
}

/// A CSV field, quoted if a name in it needs that.
fn field(text: &str) -> String {
    if text.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text.to_owned()
    }
}
