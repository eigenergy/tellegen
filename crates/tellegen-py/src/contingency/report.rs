//! Keep the rectangular MW payload out of JSON on the Python boundary.
//! Read external report JSON through the same types as live study output.

use super::grid::{
    ac::{AcListReport, AcScreenReport, PowerFlowReport},
    list::ContingencyListReport,
    report::{MonitoredRow, ScreenReport, MAX_FLOW_TABLE},
};
use super::{detached, invalid, read, run::Output, write, Result};
use pyo3::prelude::*;
use serde::{de::IgnoredAny, Deserialize, Serialize};

#[derive(Serialize)]
struct Metadata<'a, R> {
    #[serde(flatten)]
    report: &'a R,
    flow_table: Vec<serde_json::Value>,
}

pub(super) fn pack(
    report: &impl Serialize,
    rows: Vec<MonitoredRow>,
    width: usize,
) -> Result<Output> {
    if rows.is_empty() {
        return Ok((write(report)?, Vec::new()));
    }
    if rows.len().saturating_mul(width) > MAX_FLOW_TABLE
        || rows.iter().any(|row| row.post_mw.len() != width)
    {
        return Err(invalid(
            "flow table has inconsistent dimensions or exceeds the size limit",
        ));
    }
    let mut table = Vec::with_capacity(rows.len());
    let mut buffer = Vec::with_capacity(rows.len() * width * 8);
    for mut row in rows {
        for mw in std::mem::take(&mut row.post_mw) {
            buffer.extend_from_slice(&mw.unwrap_or(f64::NAN).to_ne_bytes());
        }
        let mut meta = serde_json::to_value(row).map_err(invalid)?;
        if let Some(fields) = meta.as_object_mut() {
            fields.remove("post_mw");
            fields.remove("post_loading");
        }
        table.push(meta);
    }
    let data = write(&Metadata {
        report,
        flow_table: table,
    })?;
    Ok((data, buffer))
}

#[derive(Deserialize)]
struct Shape {
    basis: String,
    start: Option<usize>,
    len: Option<usize>,
    total: Option<usize>,
    cases: Option<IgnoredAny>,
    outages: Option<IgnoredAny>,
    buses: Option<IgnoredAny>,
    flow_table: Option<IgnoredAny>,
}

impl Shape {
    fn width(&self, rows: usize) -> Result<usize> {
        match (self.start, self.len, self.total) {
            (Some(start), Some(len), Some(total))
                if start <= total && len == rows && len <= total - start =>
            {
                Ok(len)
            }
            _ => Err(invalid("report rows disagree with start, len or total")),
        }
    }
}

/// Inspect the top-level layout without cloning or opening individual cells.
#[pyfunction]
pub(super) fn _contingency_report(py: Python<'_>, text: &str) -> PyResult<Output> {
    detached(py, || {
        let shape: Shape = read(text)?;
        let cases = shape.cases.is_some();
        let outages = shape.outages.is_some();
        let buses = shape.buses.is_some();
        if shape.basis == "ac" && shape.flow_table.is_some() {
            return Err(invalid("AC reports cannot include a DC flow table"));
        }
        match (shape.basis.as_str(), cases, outages, buses) {
            ("dc", true, false, false) => {
                let mut data: ContingencyListReport = read(text)?;
                let table = std::mem::take(&mut data.monitored);
                pack(&data, table, shape.width(data.cases.len())?)
            }
            ("dc", false, true, false) => {
                let mut data: ScreenReport = read(text)?;
                let table = std::mem::take(&mut data.monitored);
                pack(&data, table, shape.width(data.outages.len())?)
            }
            ("ac", true, false, false) => {
                let data: AcListReport = read(text)?;
                shape.width(data.cases.len())?;
                Ok((write(&data)?, Vec::new()))
            }
            ("ac", false, true, false) => {
                let data: AcScreenReport = read(text)?;
                shape.width(data.outages.len())?;
                Ok((write(&data)?, Vec::new()))
            }
            ("ac", false, false, true) => Ok((write(&read::<PowerFlowReport>(text)?)?, Vec::new())),
            _ => Err(invalid(
                "expected a power flow, outage or named case report",
            )),
        }
    })
}
