//! Cancel at kernel batch boundaries. Never hold a monitor lock or a mutable
//! screen borrow while invoking Python. A parallel call owns its worker pool.
use super::{exception, invalid, read, EngineError, Result};
use pyo3::exceptions::PyStopIteration;
use pyo3::prelude::*;
use pyo3::types::PyBool;
use serde::Deserialize;
use tellegen::contingency::report::MonitoredRow;

pub(super) type Output = (String, Vec<u8>);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Schedule {
    start: usize,
    count: Option<usize>,
    chunk: usize,
    threads: usize,
}

pub(super) enum Run {
    Range(usize, usize),
    Serial(usize),
    Parallel(usize),
}

impl Schedule {
    fn mode(&self, callback: bool) -> Result<Run> {
        if self.chunk == 0 || self.threads > 256 {
            return Err(invalid("chunk must be positive and threads at most 256"));
        }
        if self.start != 0 || self.count.is_some() {
            if callback || self.threads != 1 {
                return Err(invalid("a range needs threads=1 and no progress callback"));
            }
            return Ok(Run::Range(self.start, self.count.unwrap_or(usize::MAX)));
        }
        if self.threads == 1 {
            Ok(Run::Serial(self.chunk))
        } else if callback {
            Err(invalid("progress callbacks require threads=1"))
        } else {
            Ok(Run::Parallel(self.chunk))
        }
    }
}

fn tick(callback: Option<&Py<PyAny>>, done: usize, total: usize) -> PyResult<bool> {
    Python::attach(|py| {
        py.check_signals()?;
        let Some(callback) = callback else {
            return Ok(true);
        };
        match callback.call1(py, (done, total)) {
            Ok(value) => Ok(!value.bind(py).is(PyBool::new(py, false))),
            Err(error) if error.is_instance_of::<PyStopIteration>(py) => Ok(false),
            Err(error) => Err(error),
        }
    })
}

pub(super) fn execute(
    py: Python<'_>,
    schedule: &str,
    callback: Option<Py<PyAny>>,
    task: impl FnOnce(Run, &mut dyn FnMut(usize, usize) -> bool) -> Result<Output> + Send,
) -> PyResult<Output> {
    let schedule: Schedule = read(schedule).map_err(|e| exception(py, e))?;
    let mode = schedule
        .mode(callback.is_some())
        .map_err(|e| exception(py, e))?;
    py.check_signals()?;
    let mut failure = None;
    let answer = py.detach(|| {
        if let Run::Parallel(_) = mode {
            let threads = if schedule.threads == 0 {
                std::thread::available_parallelism()
                    .map_or(1, usize::from)
                    .min(256)
            } else {
                schedule.threads
            };
            return rayon::ThreadPoolBuilder::new()
                .num_threads(threads)
                .build()
                .map_err(|e| EngineError::new(tellegen::ErrorCode::Internal, e.to_string()))?
                .install(|| task(mode, &mut |_, _| true));
        }
        task(mode, &mut |done, total| {
            tick(callback.as_ref(), done, total).unwrap_or_else(|error| {
                failure = Some(error);
                false
            })
        })
    });
    if let Some(error) = failure {
        return Err(error);
    }
    py.check_signals()?;
    answer.map_err(|e| exception(py, e))
}

/// Move post-outage MW out of the report before serializing the metadata.
/// PyO3 transfers Vec<u8> as an owned Python bytes object.
pub(super) fn flows(table: &mut [MonitoredRow]) -> Vec<u8> {
    let mut buffer = Vec::with_capacity(table.iter().map(|r| r.post_mw.len()).sum::<usize>() * 8);
    for row in table {
        for mw in std::mem::take(&mut row.post_mw) {
            buffer.extend_from_slice(&mw.unwrap_or(f64::NAN).to_ne_bytes());
        }
    }
    buffer
}
