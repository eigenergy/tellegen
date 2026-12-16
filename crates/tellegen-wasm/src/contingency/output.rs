use super::{request_error, Mode, Result, Runner, Study};
use serde::Serialize;
use std::io::{self, Write};
use tellegen::contingency::{
    ac::{AcResult, VoltageBand},
    report::{MonitoredRow, OutageStatus},
};
use tellegen::{EngineError, ErrorCode};

pub(super) const MAX_BYTES: usize = 32 * 1024 * 1024;

struct Output(Vec<u8>);

impl Write for Output {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > MAX_BYTES - self.0.len() {
            return Err(io::Error::other(
                "result exceeds 32 MiB, select a shorter range or fewer monitors",
            ));
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub(super) fn encode<T: Serialize>(value: &T) -> Result<Vec<u8>> {
    let mut output = Output(Vec::new());
    serde_json::to_writer(&mut output, value).map_err(|e| {
        EngineError::new(
            if e.is_io() {
                ErrorCode::OutOfRange
            } else {
                ErrorCode::Internal
            },
            e.to_string(),
        )
    })?;
    Ok(output.0)
}

pub(super) struct Packet {
    pub json: Vec<u8>,
    pub values: Vec<f64>,
}

#[derive(Default, Serialize)]
struct Coverage {
    start: usize,
    length: usize,
    total: usize,
    excluded: usize,
    attempted: usize,
    solved: usize,
    skipped: usize,
    invalid: usize,
    island_dropped: usize,
    splits_network: usize,
    system_loss: usize,
    unsettled: usize,
    failed: usize,
    incomplete: usize,
    thermal_limits: usize,
    rated_interfaces: usize,
    voltage_buses: usize,
    unmonitored: usize,
    base_settled: bool,
    trimmed_buses: usize,
    complete: bool,
}

impl Coverage {
    fn limits(
        &mut self,
        thermal: usize,
        unmonitored: usize,
        rates: impl Iterator<Item = Option<f64>>,
    ) {
        self.thermal_limits = thermal;
        self.unmonitored = unmonitored;
        self.rated_interfaces = rates.flatten().count();
    }

    fn ac(&mut self, row: Option<&AcResult>) {
        self.record(
            row.map(|r| r.status),
            row.is_some_and(|r| r.controls_settled),
        );
    }

    fn record(&mut self, status: Option<OutageStatus>, settled: bool) {
        use OutageStatus::*;
        self.length += 1;
        if matches!(status, Some(Screened | IslandDropped)) {
            self.solved += 1;
            self.unsettled += usize::from(!settled);
        }
        match status {
            None => self.invalid += 1,
            Some(Prefiltered) => self.skipped += 1,
            Some(IslandDropped) => self.island_dropped += 1,
            Some(SplitsNetwork) => self.splits_network += 1,
            Some(SystemLoss) => self.system_loss += 1,
            Some(Screened) if settled => self.incomplete = self.incomplete.saturating_sub(1),
            Some(Screened) => {}
            Some(_) => self.failed += 1,
        }
    }
}

#[derive(Serialize)]
struct Report<T> {
    mode: Mode,
    scope: &'static str,
    coverage: Coverage,
    report: T,
    flow_branches: Vec<usize>,
}

fn matrix(rows: &mut Vec<MonitoredRow>, width: usize) -> Result<(Vec<usize>, Vec<f64>)> {
    let cells = rows.len().saturating_mul(width);
    if cells > 1_000_000 {
        return Err(EngineError::new(
            ErrorCode::OutOfRange,
            "flow table exceeds one million cells",
        ));
    }
    let mut ids = Vec::with_capacity(rows.len());
    let mut values = Vec::with_capacity(cells);
    for row in rows.drain(..) {
        if row.post_mw.len() != width {
            return Err(EngineError::new(
                ErrorCode::Internal,
                "wrong contingency flow table width",
            ));
        }
        ids.push(row.branch);
        values.extend(
            row.post_mw
                .into_iter()
                .map(|value| value.unwrap_or(f64::NAN)),
        );
    }
    Ok((ids, values))
}

impl Study {
    pub(super) fn run(
        &self,
        start: usize,
        length: usize,
        mut progress: impl FnMut(usize, usize) -> bool,
    ) -> Result<Packet> {
        if start > self.total {
            return Err(request_error("range starts past the study"));
        }
        let len = length.min(self.total - start);
        if len > self.max_length() {
            return Err(EngineError::new(
                ErrorCode::OutOfRange,
                format!("request at most {} cases per range", self.max_length()),
            ));
        }
        let full = start == 0 && len == self.total;
        let mut coverage = Coverage {
            start,
            total: self.total,
            excluded: self.excluded,
            incomplete: self.total,
            trimmed_buses: self.model().preparation.trimmed_buses,
            base_settled: true,
            ..Coverage::default()
        };
        let mut flows = (Vec::new(), Vec::new());
        let cancelled = || EngineError::new(ErrorCode::Cancelled, "contingency screen cancelled");
        if !full && !progress(0, len) {
            return Err(cancelled());
        }
        let packet = match (&self.runner, &self.list) {
            (Runner::Dc(s, opts), None) => {
                let mut report = if full {
                    s.screen_all_with(opts, 128, &mut progress)?
                } else {
                    s.screen_range(opts, start, len)?
                };
                for row in &report.outages {
                    coverage.record(Some(row.status), true);
                }
                flows = matrix(&mut report.monitored, len)?;

                coverage.limits(
                    report.lines.len(),
                    report.unmonitored.len(),
                    report.interfaces.iter().map(|r| r.rate_mw),
                );
                self.pack(coverage, report, flows, len)?
            }
            (Runner::Dc(s, opts), Some(list)) => {
                let mut report = if full {
                    s.screen_list_with(list, opts, 128, &mut progress)?
                } else {
                    s.screen_list_range(list, opts, start, len)?
                };
                for row in &report.cases {
                    coverage.record(row.status, true);
                }
                flows = matrix(&mut report.monitored, len)?;

                coverage.limits(
                    report.lines.len(),
                    report.unmonitored.len(),
                    report.interfaces.iter().map(|r| r.rate_mw),
                );
                self.pack(coverage, report, flows, len)?
            }
            (Runner::Ac(s, opts), None) => {
                let report = if full {
                    s.screen_all_with(opts, 8, &mut progress)?
                } else {
                    s.screen_range(opts, start, len)?
                };
                for row in &report.outages {
                    coverage.ac(Some(&row.result));
                }
                coverage.base_settled = report.base.controls_settled;
                coverage.limits(
                    report.lines.len(),
                    report.unmonitored.len(),
                    report.interfaces.iter().map(|r| r.rate_mw),
                );
                self.pack(coverage, report, flows, len)?
            }
            (Runner::Ac(s, opts), Some(list)) => {
                let report = if full {
                    s.screen_list_with(list, opts, 8, &mut progress)?
                } else {
                    s.screen_list_range(list, opts, start, len)?
                };
                for row in &report.cases {
                    coverage.ac(row.result.as_ref());
                }
                coverage.base_settled = report.base.controls_settled;
                coverage.limits(
                    report.lines.len(),
                    report.unmonitored.len(),
                    report.interfaces.iter().map(|r| r.rate_mw),
                );
                self.pack(coverage, report, flows, len)?
            }
        };
        if !full && !progress(len, len) {
            return Err(cancelled());
        }
        Ok(packet)
    }

    fn pack<T: Serialize>(
        &self,
        mut coverage: Coverage,
        report: T,
        flows: (Vec<usize>, Vec<f64>),
        len: usize,
    ) -> Result<Packet> {
        if coverage.length != len {
            return Err(EngineError::new(
                ErrorCode::Internal,
                "unexpected number of contingency rows",
            ));
        }
        if let Runner::Ac(s, opts) = &self.runner {
            if opts.monitored.is_some()
                || !matches!(opts.voltage, VoltageBand::Off)
                || opts.max_voltage_change.is_some()
            {
                coverage.voltage_buses = (0..s.model().dc.n)
                    .filter(|&k| opts.monitors_bus(s.model(), k))
                    .count();
            }
        }
        let checked =
            (coverage.thermal_limits + coverage.rated_interfaces + coverage.voltage_buses > 0)
                && coverage.unmonitored == 0
                && coverage.base_settled;
        coverage.attempted = coverage.length - coverage.invalid - coverage.skipped;
        coverage.complete = checked
            && coverage.incomplete == 0
            && coverage.total != 0
            && coverage.excluded == 0
            && coverage.trimmed_buses == 0;
        let (flow_branches, values) = flows;
        let json = encode(&Report {
            mode: self.mode(),
            scope: self.scope(),
            coverage,
            report,
            flow_branches,
        })?;
        Ok(Packet { json, values })
    }
}
