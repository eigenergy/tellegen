//! OpenDSS time simulations, advanced in short batches so that a worker can
//! report progress and take a stop request between them.

use powerio::{ArtifactPath, DssSimulationImportOptions};
use serde::{Deserialize, Serialize};
use tellegen::{
    McChannel, McRecording, McSimulationOptions, McSimulationSession, McSimulationStatus,
    McSimulationStep, McSimulationTotals, McStepStatus,
};
use wasm_bindgen::prelude::*;

use crate::{ensure_input_bytes, ensure_input_text, install_panic_hook, jserr};

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Request {
    solver: McSimulationOptions,
    record: McRecording,
    /// Run a case whose script leaves controls on, without them.
    controls_off: bool,
}

/// The fixed description of a prepared simulation.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub(crate) struct SimulationInfo {
    step_count: u64,
    step_s: f64,
    /// What the first numbers of each row hold.
    step_columns: Vec<String>,
    /// What the numbers after them hold.
    channels: Vec<McChannel>,
    /// What the import changed or left out.
    warnings: Vec<String>,
}

/// Where a simulation stands after a batch.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub(crate) struct SimulationProgress {
    completed_steps: u64,
    status: McSimulationStatus,
    totals: McSimulationTotals,
}

const STEP_COLUMNS: [&str; 14] = [
    "time_s",
    "retried",
    "damping",
    "iterations",
    "min_load_voltage_pu",
    "max_load_voltage_pu",
    "source_p_w",
    "source_q_var",
    "load_p_w",
    "load_q_var",
    "loss_p_w",
    "loss_q_var",
    "source_impedance_loss_p_w",
    "source_impedance_loss_q_var",
];

/// The [`STEP_COLUMNS`] of one step. A network without loads has no load
/// voltage, which is NaN here.
fn step_values(step: &McSimulationStep) -> [f64; STEP_COLUMNS.len()] {
    [
        step.schedule.sample_time.as_seconds_f64(),
        f64::from(u8::from(step.status != McStepStatus::Converged)),
        step.damping,
        step.iterations as f64,
        step.summary.min_voltage_pu.unwrap_or(f64::NAN),
        step.summary.max_voltage_pu.unwrap_or(f64::NAN),
        step.source_power.re,
        step.source_power.im,
        step.load_power.re,
        step.load_power.im,
        step.loss_power.re,
        step.loss_power.im,
        step.source_impedance_loss.re,
        step.source_impedance_loss.im,
    ]
}

/// One OpenDSS time simulation and its retained factorization.
#[wasm_bindgen]
pub struct McSimulation {
    run: McSimulationSession,
    warnings: Vec<String>,
}

/// The steps one [`McSimulation::advance`] call completed.
#[wasm_bindgen]
pub struct McSimulationBatch {
    rows: Vec<f64>,
    progress: String,
}

#[wasm_bindgen]
impl McSimulationBatch {
    /// One row after another (a `Float64Array`). The next call returns none.
    pub fn take_rows(&mut self) -> Vec<f64> {
        std::mem::take(&mut self.rows)
    }

    pub fn progress(&self) -> String {
        self.progress.clone()
    }
}

#[wasm_bindgen]
impl McSimulation {
    /// Import the script `main` from a set of files, factor the network and
    /// solve the first step. `names_json` holds N paths and `offsets` N+1
    /// positions in `bytes`.
    #[wasm_bindgen(constructor)]
    pub fn new(
        names_json: &str,
        offsets: &[u32],
        bytes: &[u8],
        main: &str,
        request_json: &str,
    ) -> Result<McSimulation, JsValue> {
        ensure_input_text(names_json)?;
        ensure_input_bytes(bytes)?;
        ensure_input_text(request_json)?;
        install_panic_hook();
        Self::open(names_json, offsets, bytes, main, request_json).map_err(jserr)
    }

    pub fn info(&self) -> Result<String, JsValue> {
        serde_json::to_string(&self.describe()).map_err(jserr)
    }

    /// Solve steps until `budget_ms` has passed, and at least one. Stops early
    /// at `max_steps`, at the end and at a step that fails.
    pub fn advance(
        &mut self,
        max_steps: u32,
        budget_ms: f64,
    ) -> Result<McSimulationBatch, JsValue> {
        let (rows, progress) = self.batch(max_steps, budget_ms);
        Ok(McSimulationBatch {
            rows,
            progress: serde_json::to_string(&progress).map_err(jserr)?,
        })
    }
}

impl McSimulation {
    fn open(
        names_json: &str,
        offsets: &[u32],
        bytes: &[u8],
        main: &str,
        request_json: &str,
    ) -> Result<Self, String> {
        let request: Request = serde_json::from_str(request_json)
            .map_err(|e| format!("bad simulation request JSON: {e}"))?;
        let files = crate::files::unpack(names_json, offsets, bytes)?;
        let main = ArtifactPath::new(main).map_err(|e| e.to_string())?;
        let source = powerio::Source::from_memory_tree("<case>", files, Some(main))
            .map_err(|e| e.to_string())?
            .with_format(powerio::FormatId::new("dss").map_err(|e| e.to_string())?);
        let import =
            DssSimulationImportOptions::default().with_controls_off_override(request.controls_off);
        let module = powerio::import_dss_sequential_simulation_with_options(source, &import)
            .map_err(|e| e.to_string())?;
        let warnings = module
            .diagnostics()
            .iter()
            .filter(|d| d.severity() == powerio::DiagnosticSeverity::Warning)
            .map(|d| format!("{}: {}", d.code(), d.message()))
            .collect();
        let record = request.record.requests(module.value())?;
        let mut run = McSimulationSession::from_module(&module, request.solver)?;
        run.observe(&record)?;
        Ok(Self { run, warnings })
    }

    fn describe(&self) -> SimulationInfo {
        let settings = self.run.simulation().settings();
        SimulationInfo {
            step_count: settings.step_count,
            step_s: settings.step.as_seconds_f64(),
            step_columns: STEP_COLUMNS.map(str::to_owned).to_vec(),
            channels: self.run.channels().to_vec(),
            warnings: self.warnings.clone(),
        }
    }

    fn batch(&mut self, max_steps: u32, budget_ms: f64) -> (Vec<f64>, SimulationProgress) {
        let started = now_ms();
        let mut rows = Vec::new();
        for _ in 0..max_steps {
            // A failure is in the status below.
            let Ok(Some(step)) = self.run.step() else {
                break;
            };
            rows.extend(step_values(&step));
            rows.extend(&step.values);
            if now_ms() - started >= budget_ms {
                break;
            }
        }
        let progress = SimulationProgress {
            completed_steps: self.run.completed_steps(),
            status: self.run.status(),
            totals: self.run.totals().clone(),
        };
        (rows, progress)
    }
}

/// A monotonic clock, in milliseconds.
fn now_ms() -> f64 {
    #[cfg(target_arch = "wasm32")]
    {
        crate::performance_now()
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
        let start = START.get_or_init(std::time::Instant::now);
        start.elapsed().as_secs_f64() * 1e3
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAIN: &str = "clear
new circuit.c basekv=0.4 pu=1 phases=3 bus1=sourcebus
redirect ../shared/shape.dss
new linecode.z nphases=4 r1=0.3 x1=0.1 r0=0.9 x0=0.3 c1=0 c0=0 units=km
new line.Main bus1=sourcebus.1.2.3.0 bus2=b1.1.2.3.4 phases=4 linecode=z length=0.2 units=km
new load.house bus1=b1.1.4 phases=1 kv=0.23094 kw=6 kvar=1 daily=day model=1
set mode=daily stepsize=1h number=4
set controlmode=off
solve
";
    const SHAPE: &str = "new loadshape.day npts=4 interval=1 mult=(0.2 1.0 0.5 0.1)\n";

    fn open(request: &str) -> Result<McSimulation, String> {
        open_with(SHAPE, request)
    }

    fn open_with(shape: &str, request: &str) -> Result<McSimulation, String> {
        let bytes = [MAIN, shape].concat();
        let offsets = [0, MAIN.len() as u32, bytes.len() as u32];
        let names = r#"["feeder/Master.dss","shared/shape.dss"]"#;
        let main = "feeder/Master.dss";
        McSimulation::open(names, &offsets, bytes.as_bytes(), main, request)
    }

    #[test]
    fn batches_hold_the_rows_of_one_run() {
        let request = r#"{"record":{"voltages":["B1"],"flows":["load.house"]}}"#;
        let mut whole = open(request).unwrap();
        let info = whole.describe();
        assert_eq!((info.step_count, info.step_s), (4, 3600.0));
        // Four terminals of two numbers, and two load terminals of four.
        assert_eq!(info.channels.len(), 4 * 2 + 2 * 4);
        let width = STEP_COLUMNS.len() + info.channels.len();
        let (rows, progress) = whole.batch(u32::MAX, f64::INFINITY);
        assert_eq!(rows.len(), 4 * width);
        assert_eq!(progress.status, McSimulationStatus::Finished);
        assert_eq!(rows[width], 7200.0);
        let load: f64 = (0..4).map(|k| rows[k * width + 8]).sum();
        assert!((load - 10_800.0).abs() < 1.0, "{load}");
        assert!((progress.totals.load_energy_wh.re - load).abs() < 1e-6);

        // No time at all still completes one step per batch.
        let mut single = open(request).unwrap();
        let mut joined = Vec::new();
        for completed in 1..=4 {
            let (rows, progress) = single.batch(u32::MAX, 0.0);
            assert_eq!(progress.completed_steps, completed);
            joined.extend(rows);
        }
        assert_eq!(joined, rows);
        assert!(single.batch(u32::MAX, 0.0).0.is_empty());
    }

    #[test]
    fn a_failed_step_ends_the_batch_and_keeps_its_rows() {
        // Almost no load converges in three iterations; the overload does not.
        let shape = SHAPE.replace("0.2 1.0", "0.0001 100");
        let request = r#"{"solver":{"power_flow":{"max_iterations":3}}}"#;
        let mut run = open_with(&shape, request).unwrap();
        let (rows, progress) = run.batch(u32::MAX, f64::INFINITY);
        assert!(matches!(progress.status, McSimulationStatus::Failed(_)));
        assert_eq!(progress.completed_steps, 1);
        assert_eq!(rows.len(), STEP_COLUMNS.len());
    }

    #[test]
    fn a_missing_file_or_an_unknown_name_is_refused() {
        for (request, reason) in [
            (r#"{"record":{"flows":["line.z"]}}"#, "no line `z`"),
            (r#"{"steps":3}"#, "unknown field"),
        ] {
            let error = open(request).err().unwrap();
            assert!(error.contains(reason), "{error}");
        }
        let offsets = [0, MAIN.len() as u32];
        let names = r#"["feeder/Master.dss"]"#;
        let missing =
            McSimulation::open(names, &offsets, MAIN.as_bytes(), "feeder/Master.dss", "{}");
        let error = missing.err().unwrap();
        assert!(error.contains("missing LoadShape `day`"), "{error}");
    }
}
