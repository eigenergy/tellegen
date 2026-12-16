//! Resolve named monitoring instructions once per study and exact input.
//! Release the cache before a screen or a Python callback can run.

use super::{detached, grid, invalid, read, write, DcModel, EngineError, ErrorCode, Result};
use grid::{ContingencyList, Monitored};
use pyo3::prelude::*;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::sync::Mutex;

#[pyclass(frozen, module = "tellegen._tellegen", name = "_ContingencyList")]
pub(super) struct List(pub ContingencyList);

#[pymethods]
impl List {
    #[new]
    fn new(py: Python<'_>, text: &str, dialect: &str, sub: &str) -> PyResult<Self> {
        detached(py, || {
            let mut list = match dialect {
                "psse" => ContingencyList::parse_con(text).map_err(invalid)?,
                "tara" => grid::tara::read_con(text).map_err(invalid)?,
                "cases" => ContingencyList::new(read(text)?),
                _ => return Err(invalid("expected psse or tara contingency syntax")),
            };
            if !sub.is_empty() {
                let (sub, notes) = grid::parse_sub(sub).map_err(invalid)?;
                list = list.with_subsystems(sub);
                list.notes.extend(notes);
            }
            Ok(Self(list))
        })
    }

    fn data(&self, py: Python<'_>) -> PyResult<String> {
        detached(py, || write(&self.0))
    }

    fn __len__(&self) -> usize {
        self.0.cases().len()
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Deck<'a> {
    #[serde(borrow)]
    dialect: &'a str,
    mon: String,
    sub: String,
    exc: Option<String>,
    name: String,
    includes: BTreeMap<String, String>,
}

impl Deck<'_> {
    fn resolve(&self, model: &DcModel) -> Result<Monitored> {
        let (sub, mut notes) = if self.sub.is_empty() {
            (grid::SubsystemSet::default(), Vec::new())
        } else {
            grid::parse_sub(&self.sub).map_err(invalid)?
        };
        let mut selection = match self.dialect {
            "psse" => {
                if self.exc.is_some() || !self.includes.is_empty() {
                    return Err(invalid("EXC files require TARA monitoring"));
                }
                let (mon, warnings) = grid::parse_mon(&self.mon).map_err(invalid)?;
                notes.extend(warnings);
                Monitored::resolve_dc(model, &mon, &sub).map_err(invalid)?
            }
            "tara" => {
                if self.exc.is_none() && !self.includes.is_empty() {
                    return Err(invalid("include files require an exclusion file"));
                }
                let exc = self
                    .exc
                    .as_deref()
                    .map(|text| {
                        grid::tara::Exclusions::with_includes(&self.name, text, &self.includes)
                    })
                    .transpose()
                    .map_err(|message| EngineError::new(ErrorCode::InvalidInput, message))?;
                grid::tara::monitored(model, &self.mon, &sub, exc.as_ref()).map_err(invalid)?
            }
            _ => return Err(invalid("expected psse or tara monitor syntax")),
        };
        selection.notes.extend(notes);
        Ok(selection)
    }
}

#[derive(Default)]
pub(super) struct MonitorCache(Mutex<Option<(String, Monitored)>>);

impl MonitorCache {
    pub(super) fn resolve(&self, files: &str, model: &DcModel) -> Result<Option<Monitored>> {
        if files.is_empty() {
            return Ok(None);
        }
        let mut slot = self.0.lock().unwrap_or_else(|err| err.into_inner());
        if let Some((cached, selection)) = slot.as_ref() {
            if cached == files {
                return Ok(Some(selection.clone()));
            }
        }
        let selection = serde_json::from_str::<Deck>(files)
            .map_err(invalid)?
            .resolve(model)?;
        *slot = Some((files.to_owned(), selection.clone()));
        Ok(Some(selection))
    }
}
