//! Adapt the shared contingency engine to the installed Python package.
//! A study owns its prepared grid. The Python case can change afterwards.

mod ac;
mod deck;
mod report;
mod run;

use crate::{engine_error, Failure};
use deck::MonitorCache;
use powerio::PioValue;
use pyo3::prelude::*;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use tellegen::contingency::{
    self as grid,
    engine::{BranchKey, DcSetup, Screener, Susceptance},
    report::ScreenOptions,
    Basis, DcModel, Prepare,
};
use tellegen::{EngineError, ErrorCode, NetworkEdit};

type Result<T> = std::result::Result<T, EngineError>;

fn invalid(reason: impl ToString) -> EngineError {
    EngineError::new(ErrorCode::InvalidRequest, reason.to_string())
}

fn read<T: DeserializeOwned>(text: &str) -> Result<T> {
    serde_json::from_str(text).map_err(invalid)
}

fn write(data: &impl Serialize) -> Result<String> {
    serde_json::to_string(data).map_err(|e| EngineError::new(ErrorCode::Internal, e.to_string()))
}

fn exception(py: Python<'_>, e: EngineError) -> PyErr {
    let native = e.code.as_str();
    let err = match e.code {
        ErrorCode::InvalidInput | ErrorCode::InvalidRequest => {
            engine_error(py, Failure::new("REQUEST.MALFORMED", e.message))
        }
        code => engine_error(py, Failure::new(crate::python_code(Some(code)), e.message)),
    };
    match err.value(py).setattr("engine_code", native) {
        Ok(()) => err,
        Err(problem) => problem,
    }
}

fn detached<T: Send>(py: Python<'_>, task: impl FnOnce() -> Result<T> + Send) -> PyResult<T> {
    py.detach(task).map_err(|e| exception(py, e))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Edits {
    changes: Vec<NetworkEdit>,
    formula: Option<String>,
}

fn model(text: &str, edits: &str, prepare: &Prepare) -> Result<DcModel> {
    let Edits { changes, formula } = read(edits)?;
    let grid = prepare_model(text, changes, prepare)?;
    if let Some(name) = formula {
        if name != grid.formula.formula_name() {
            return Err(invalid(format!(
                "the study uses {} but the case requests {name}",
                grid.formula.formula_name()
            )));
        }
    }
    Ok(grid)
}

fn prepare_model(text: &str, changes: Vec<NetworkEdit>, prepare: &Prepare) -> Result<DcModel> {
    let module = tellegen::ir::deserialize_module(text).map_err(invalid)?;
    if let PioValue::DcPfInstance(instance) = module.value() {
        if !changes.is_empty() || prepare != &Prepare::default() {
            return Err(invalid(
                "a prepared DC instance already fixes the grid and preparation options",
            ));
        }
        if let Some(error) = module
            .diagnostics()
            .iter()
            .find(|d| d.severity() >= powerio::DiagnosticSeverity::Error)
        {
            return Err(invalid(format!("{} {}", error.code(), error.message())));
        }
        return DcModel::from_instance(instance);
    }
    let module = tellegen::ir::balanced_module(module)
        .map_err(invalid)?
        .try_map_value(|mut net| {
            tellegen::validate_canonical_identity(&net).map_err(invalid)?;
            if !changes.is_empty() {
                tellegen::apply_network_edits(&mut net, &changes).map_err(invalid)?;
            }
            Ok::<_, EngineError>(net)
        })?;
    DcModel::from_module(&module, prepare)
}

fn info(dc: &DcModel) -> serde_json::Value {
    use grid::ac::{report::unrated_warning, Rating};
    serde_json::json!({
        "n_buses": dc.n,
        "n_branches": dc.m,
        "n_generators": dc.k,
        "base_mva": dc.base_mva,
        "preparation": dc.preparation,
        "formula": dc.formula.formula_name(),
        "diagnostics": dc.diagnostics(),
        "rating_warnings": {
            "b": unrated_warning(dc, Rating::B),
            "c": unrated_warning(dc, Rating::C),
        }
    })
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Target {
    Branch(BranchKey),
    Named(grid::ContingencyCase),
}

#[pyclass(module = "tellegen._tellegen", name = "_DcScreener")]
struct DcStudy {
    engine: Screener,
    restricted: bool,
    monitors: MonitorCache,
}

impl DcStudy {
    fn options(&self, settings: &str, files: &str) -> Result<ScreenOptions> {
        let mut opts: ScreenOptions = read(settings)?;
        opts.monitored = self.monitors.resolve(files, self.engine.model())?;
        Ok(opts)
    }
}

#[pymethods]
impl DcStudy {
    #[new]
    fn new(py: Python<'_>, text: &str, edits: &str, basis: &str, setup: &str) -> PyResult<Self> {
        detached(py, || {
            let setup: DcSetup = read(setup)?;
            let mut network = model(text, edits, &setup.prepare)?;
            if setup.susceptance == Susceptance::Stated {
                network.scale_to_stated_voltages()?;
            }
            Ok(Self {
                engine: Screener::with_base(network, read(basis)?, setup.base)?,
                monitors: MonitorCache::default(),
                restricted: false,
            })
        })
    }

    fn info(&self, py: Python<'_>) -> PyResult<String> {
        detached(py, || {
            let dc = self.engine.model();
            let mut data = info(dc);
            data["factor"] = serde_json::json!(self.engine.factor());
            data["factor_stats"] = serde_json::json!(self.engine.factor_stats());
            if let Some(check) = self.engine.stated_check() {
                data["stated_check"] = serde_json::json!({
                    "ties": check.ties,
                    "loop_branches": check.loop_ties.iter().map(|&e| dc.branch_ids[e]).collect::<Vec<_>>(),
                    "star_points": check.star_points,
                    "worst": check.worst.map(|(k,p)| serde_json::json!({
                        "bus": dc.report_bus(k),
                        "mismatch_mw": p * dc.base_mva,
                    })),
                });
            } else {
                data["stated_check"] = serde_json::Value::Null;
            }
            write(&data)
        })
    }

    #[getter]
    fn contingencies(&self) -> usize {
        self.engine.contingencies()
    }

    fn set_dispatch(&mut self, py: Python<'_>, basis: &str) -> PyResult<()> {
        detached(py, || self.engine.set_basis(read::<Basis>(basis)?))
    }

    fn restrict_outages(&mut self, py: Python<'_>, filter: &str) -> PyResult<usize> {
        detached(py, || {
            let filter = read(filter)?;
            let count = self.engine.restrict_outages(&filter)?;
            self.restricted = !filter.is_empty();
            Ok(count)
        })
    }

    fn screen(
        &self,
        py: Python<'_>,
        settings: &str,
        files: &str,
        schedule: &str,
        list: Option<&deck::List>,
        progress: Option<Py<PyAny>>,
    ) -> PyResult<run::Output> {
        use run::Run::*;
        run::execute(py, schedule, progress, |mode, tick| {
            let opts = &self.options(settings, files)?;
            let engine = &self.engine;
            if let Some(deck::List(list)) = list {
                if self.restricted {
                    return Err(invalid("clear restrict_outages() before a named study"));
                }
                let mut result = match mode {
                    Range(start, n) => engine.screen_list_range(list, opts, start, n)?,
                    Serial(chunk) => engine.screen_list_with(list, opts, chunk, tick)?,
                    Parallel(chunk) => engine.screen_list_parallel(list, opts, chunk)?,
                };
                let table = std::mem::take(&mut result.monitored);
                report::pack(&result, table, result.len)
            } else {
                let mut result = match mode {
                    Range(start, n) => engine.screen_range(opts, start, n)?,
                    Serial(chunk) => engine.screen_all_with(opts, chunk, tick)?,
                    Parallel(chunk) => engine.screen_all_parallel(opts, chunk)?,
                };
                let table = std::mem::take(&mut result.monitored);
                report::pack(&result, table, result.len)
            }
        })
    }

    fn operating_point(&self, py: Python<'_>, settings: &str, files: &str) -> PyResult<String> {
        detached(py, || {
            let opts = self.options(settings, files)?;
            write(&self.engine.operating_point(&opts)?)
        })
    }

    fn detail(
        &self,
        py: Python<'_>,
        target: &str,
        brute_force: bool,
        settings: &str,
        files: &str,
    ) -> PyResult<String> {
        detached(py, || {
            let opts = self.options(settings, files)?;
            let engine = &self.engine;
            match (read(target)?, brute_force) {
                (Target::Branch(key), false) => write(&engine.outage_detail(&key, &opts)?),
                (Target::Branch(key), true) => write(&engine.outage_brute_force(&key, &opts)?),
                (Target::Named(case), false) => write(&engine.case_detail(&case, &opts)?),
                (Target::Named(case), true) => write(&engine.case_brute_force(&case, &opts)?),
            }
        })
    }

    fn expand(&self, py: Python<'_>, list: &deck::List) -> PyResult<deck::List> {
        detached(py, || Ok(deck::List(self.engine.expand(&list.0))))
    }
}

pub(super) fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(report::_contingency_report, m)?)?;
    m.add_class::<DcStudy>()?;
    m.add_class::<ac::AcStudy>()?;
    m.add_function(wrap_pyfunction!(ac::_contingency_power_flow, m)?)?;
    m.add_class::<deck::List>()?;
    Ok(())
}
