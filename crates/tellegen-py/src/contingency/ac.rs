//! One-shot AC power flow and reusable outage studies share the prepared
//! equipment order, dispatch, controller settings and terminal units.
use super::{deck, detached, exception, grid, model, read, run, write, Result, Target};
use deck::MonitorCache;
use grid::ac::{self, AcModel, AcScreenOptions, AcScreener, AcSetup, BaseFailure, PowerFlowReport};
use pyo3::prelude::*;

fn input(text: &str, edits: &str, settings: &str) -> Result<(AcModel, AcSetup)> {
    let setup: AcSetup = read(settings)?;
    let dc = model(text, edits, &setup.prepare)?;
    Ok((AcModel::from_dc(dc.n_source_buses, dc)?, setup))
}

#[pyfunction]
pub(super) fn _contingency_power_flow(
    py: Python<'_>,
    text: &str,
    edits: &str,
    basis: &str,
    setup: &str,
    rating: &str,
) -> PyResult<(String, String)> {
    detached(py, || {
        let (model, opts) = input(text, edits, setup)?;
        let solved = ac::power_flow(&model, &read(basis)?, &opts.pf)?;
        let report = PowerFlowReport::new(&model, &solved, read(rating)?)?;
        Ok((write(&report)?, write(&super::info(&model.dc))?))
    })
}

#[pyclass(module = "tellegen._tellegen", name = "_AcScreener")]
pub(super) struct AcStudy {
    engine: AcScreener,
    monitors: MonitorCache,
    restricted: bool,
}

impl AcStudy {
    fn options(&self, settings: &str, files: &str) -> Result<AcScreenOptions> {
        let mut opts: AcScreenOptions = read(settings)?;
        opts.monitored = self.monitors.resolve(files, &self.engine.model().dc)?;
        Ok(opts)
    }
}

#[pymethods]
impl AcStudy {
    #[new]
    fn new(py: Python<'_>, text: &str, edits: &str, basis: &str, setup: &str) -> PyResult<Self> {
        let result = py.detach(|| {
            let (model, setup) = input(text, edits, setup)?;
            AcScreener::brought_up(model, read(basis)?, setup.base, &setup.pf)
        });
        let engine = match result {
            Ok(engine) => engine,
            Err(BaseFailure { error, bring_up }) => {
                let failure = exception(py, error);
                if let Some(report) = bring_up {
                    let json = write(&report).map_err(|e| exception(py, e))?;
                    let data = py.import("json")?.call_method1("loads", (json,))?;
                    failure.value(py).setattr("bring_up", data)?;
                }
                return Err(failure);
            }
        };
        Ok(Self {
            engine,
            monitors: MonitorCache::default(),
            restricted: false,
        })
    }

    fn info(&self, py: Python<'_>) -> PyResult<String> {
        detached(py, || {
            let mut info = super::info(&self.engine.model().dc);
            info["bring_up"] = serde_json::json!(self.engine.bring_up());
            write(&info)
        })
    }

    fn base(&self, py: Python<'_>, rating: &str) -> PyResult<String> {
        detached(py, || {
            write(&PowerFlowReport::new(
                self.engine.model(),
                self.engine.base(),
                read(rating)?,
            )?)
        })
    }

    #[getter]
    fn contingencies(&self) -> usize {
        self.engine.contingencies()
    }

    fn restrict_outages(&mut self, py: Python<'_>, filter: &str) -> PyResult<usize> {
        detached(py, || {
            let filter = read(filter)?;
            let count = self.engine.restrict_outages(&filter)?;
            self.restricted = !filter.is_empty();
            Ok(count)
        })
    }

    fn expand(&self, py: Python<'_>, list: &deck::List) -> PyResult<deck::List> {
        detached(py, || Ok(deck::List(self.engine.expand(&list.0))))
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
            let result = match (read(target)?, brute_force) {
                (Target::Branch(key), false) => engine.outage_detail(&key, &opts)?,
                (Target::Branch(key), true) => engine.outage_brute_force(&key, &opts)?,
                (Target::Named(case), false) => engine.case_detail(&case, &opts)?,
                (Target::Named(case), true) => engine.case_brute_force(&case, &opts)?,
            };
            write(&result)
        })
    }

    fn continuation(
        &self,
        py: Python<'_>,
        case: &str,
        cpf: &str,
        settings: &str,
        files: &str,
    ) -> PyResult<String> {
        detached(py, || {
            let options = self.options(settings, files)?;
            write(
                &self
                    .engine
                    .continuation(&read(case)?, &options, &read(cpf)?)?,
            )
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
            let json = if let Some(deck::List(list)) = list {
                if self.restricted {
                    return Err(super::invalid(
                        "clear restrict_outages() before a named study",
                    ));
                }
                write(&match mode {
                    Range(start, n) => engine.screen_list_range(list, opts, start, n)?,
                    Serial(chunk) => engine.screen_list_with(list, opts, chunk, tick)?,
                    Parallel(chunk) => engine.screen_list_parallel(list, opts, chunk)?,
                })?
            } else {
                write(&match mode {
                    Range(start, n) => engine.screen_range(opts, start, n)?,
                    Serial(chunk) => engine.screen_all_with(opts, chunk, tick)?,
                    Parallel(chunk) => engine.screen_all_parallel(opts, chunk)?,
                })?
            };
            Ok((json, Vec::new()))
        })
    }
}
