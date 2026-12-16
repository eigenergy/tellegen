use std::io::{self, Write};
use std::path::Path;

use powerio::{BalancedNetwork, Destination, DiagnosticSeverity, EmittedOutput, PioModule};
use serde::Serialize;
use tellegen::contingency::{
    engine::Susceptance,
    report::{IslandPolicy, MonitoredRow},
    screener::FactorStats,
    BaseFlows, BusNumbering, DcModel, Prepare, PrepareReport,
};

use super::args::Files;
use super::{invalid, Result};

const MAX_OUTPUT: usize = 128 * 1024 * 1024;

#[derive(Default)]
struct Buffer(Vec<u8>);

impl Write for Buffer {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if data.len() > MAX_OUTPUT - self.0.len() {
            return Err(io::Error::other(
                "output exceeds 128 MiB. Select fewer records or suppress the flow table",
            ));
        }
        self.0.extend_from_slice(data);
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn json(value: &impl Serialize) -> Result<Vec<u8>> {
    let mut buf = Buffer::default();
    serde_json::to_writer(&mut buf, value).map_err(invalid)?;
    buf.write_all(b"\n").map_err(invalid)?;
    Ok(buf.0)
}

// Only numbers and missing fields go into the table. A source-supplied name
// cannot become a formula when a spreadsheet opens the CSV.
fn table(rows: &[MonitoredRow], start: usize) -> io::Result<Vec<u8>> {
    let mut buf = Buffer::default();
    writeln!(
        buf,
        "record,branch,from_bus,to_bus,rate_mw,pre_mw,post_mw,post_loading"
    )?;
    for row in rows {
        for (i, mw) in row.post_mw.iter().enumerate() {
            write!(
                buf,
                "{},{},{},{},",
                start + i,
                row.branch,
                row.identity.from_bus,
                row.identity.to_bus
            )?;
            if let Some(v) = row.rate_mw {
                write!(buf, "{v}")?;
            }
            write!(buf, ",{},", row.pre_mw)?;
            if let Some(v) = mw {
                write!(buf, "{v}")?;
            }
            write!(buf, ",")?;
            if let Some(v) = row.post_loading(i) {
                write!(buf, "{v}")?;
            }
            writeln!(buf)?;
        }
    }
    Ok(buf.0)
}

pub(super) fn matpower(module: &PioModule<BalancedNetwork>) -> Result<Vec<u8>> {
    let dest = Destination::memory("case.m").map_err(invalid)?;
    let emitted = powerio::emit(module, "matpower", dest).map_err(invalid)?;
    if let Some(d) = emitted
        .diagnostics()
        .iter()
        .find(|d| d.severity() >= DiagnosticSeverity::Warning)
    {
        return Err(invalid(format!(
            "MATPOWER export would lose information. {} {}",
            d.code(),
            d.message()
        )));
    }
    let EmittedOutput::Memory { mut artifacts } = emitted.into_output() else {
        return Err(invalid("expected an in-memory PowerIO export"));
    };
    if artifacts.len() != 1 {
        return Err(invalid("expected one MATPOWER file"));
    }
    let bytes = artifacts.remove(0).into_bytes();
    if bytes.len() > MAX_OUTPUT {
        return Err(invalid("MATPOWER output exceeds 128 MiB"));
    }
    Ok(bytes)
}

#[derive(Default, Serialize)]
pub(super) struct Timing {
    pub tool: &'static str,
    pub version: &'static str,
    pub formulation: &'static str,
    pub workload: &'static str,
    pub threshold: Option<f64>,
    pub islands: Option<IslandPolicy>,
    pub base: Option<BaseFlows>,
    pub prepare: Prepare,
    pub dc_susceptance: Option<Susceptance>,
    pub preparation: Option<PrepareReport>,
    pub buses: usize,
    pub branches: usize,
    pub reference_bus: usize,
    pub bus_numbering: BusNumbering,
    pub base_mva: f64,
    pub contingencies: usize,
    pub violations: Option<usize>,
    pub thermal_violations: Option<usize>,
    pub interface_violations: Option<usize>,
    pub voltage_violations: Option<usize>,
    pub base_iterations: Option<u32>,
    pub factor: Option<FactorStats>,
    pub parse_ms: f64,
    pub setup_ms: f64,
    pub screen_ms: Vec<f64>,
    pub serialize_ms: f64,
    pub threads: usize,
    pub block: usize,
    pub chunk: usize,
    pub peak_rss_bytes: Option<u64>,
}

impl Timing {
    pub fn model(&mut self, model: &DcModel, enabled: bool) {
        if enabled {
            self.buses = model.n;
            self.branches = model.m;
            self.base_mva = model.base_mva;
            self.bus_numbering = model.bus_numbering();
            self.reference_bus = model.report_bus(model.ref_bus);
            self.preparation = Some(model.preparation.clone());
        }
    }

    pub fn batch(&mut self, count: usize, thermal: usize, interfaces: usize, voltage: usize) {
        self.contingencies = count;
        self.thermal_violations = Some(thermal);
        self.interface_violations = Some(interfaces);
        self.voltage_violations = Some(voltage);
        self.violations = Some(thermal + interfaces + voltage);
    }
}

// Linux reports the process high-water mark in KiB. Keep a missing sample
// distinct from a measured zero on hosts without procfs.
pub(super) fn peak_rss_bytes() -> Option<u64> {
    let data = std::fs::read_to_string("/proc/self/status").ok()?;
    let sample = data.lines().find_map(|s| s.strip_prefix("VmHWM:"))?;
    sample
        .split_whitespace()
        .next()?
        .parse::<u64>()
        .ok()?
        .checked_mul(1024)
}

pub(super) struct Output {
    report: Vec<u8>,
    csv: Option<Vec<u8>>,
}

impl Output {
    pub fn report(data: &impl Serialize) -> Result<Self> {
        Ok(Self {
            report: json(data)?,
            csv: None,
        })
    }

    pub fn batch(
        data: &impl Serialize,
        flow: Option<&[MonitoredRow]>,
        start: usize,
    ) -> Result<Self> {
        let csv = flow
            .map(|rows| table(rows, start))
            .transpose()
            .map_err(invalid)?;
        Ok(Self {
            report: json(data)?,
            csv,
        })
    }

    pub fn write(self, files: &Files, timing: &Timing, matpower: Option<Vec<u8>>) -> Result<()> {
        let mut pending = Vec::new();
        if let Some(p) = &files.timing {
            pending.push((p.as_path(), json(timing)?));
        }
        if let Some((path, data)) = files.matpower.as_deref().zip(matpower) {
            pending.push((path, data));
        }
        if let Some((path, data)) = files.csv.as_deref().zip(self.csv) {
            pending.push((path, data));
        }
        let mut stdout = Some(self.report);
        if let Some(path) = files.output.as_deref() {
            pending.push((path, stdout.take().expect("one report")));
        }
        for (i, (path, _)) in pending.iter().enumerate() {
            if path.try_exists().map_err(invalid)? || pending[..i].iter().any(|(p, _)| p == path) {
                return Err(invalid(format!(
                    "output path is already in use: {}",
                    path.display()
                )));
            }
        }
        for (path, bytes) in pending {
            create(path, &bytes)?;
        }
        if let Some(bytes) = stdout {
            io::stdout().lock().write_all(&bytes).map_err(invalid)?;
        }
        Ok(())
    }
}

fn create(path: &Path, data: &[u8]) -> Result<()> {
    let mut file =
        std::fs::File::create_new(path).map_err(|e| invalid(format!("{}: {e}", path.display())))?;
    file.write_all(data)
        .map_err(|e| invalid(format!("{}: {e}", path.display())))
}
