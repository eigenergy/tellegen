//! Python bindings for the tellegen engine.
//!
//! Requests and results follow the browser JSON protocol. A Python `Case`
//! retains a parsed module and converts its large tables directly into
//! Python lists of dicts. Parsing and solving run with the GIL released.

#[cfg(feature = "contingency")]
mod contingency;
mod response;

#[cfg(feature = "ots")]
mod switching;

use std::sync::OnceLock;

use powerio::Source;
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyString};

pyo3::create_exception!(
    tellegen,
    TellegenError,
    PyValueError,
    "Base error raised by the tellegen engine. Carries a `.code` string naming \
     the failure class, so a caller can branch without matching on message text."
);
pyo3::create_exception!(
    tellegen,
    TellegenInputError,
    TellegenError,
    "A malformed request, an unknown bus or branch, or an edit outside the \
     engine's invariants."
);
pyo3::create_exception!(
    tellegen,
    IslandReferenceError,
    TellegenInputError,
    "The AC power flow's `stated` reference policy refused the case: an \
     energized island states no in-service reference bus or is made only of \
     reference buses, or a reference bus hosts no in-service generator. \
     `.island_references` lists each island as a dict with `reason` \
     (`\"none\"`, `\"all_reference\"` or `\"out_of_service\"`), `island` \
     (its buses) and `buses` (the references concerned)."
);
pyo3::create_exception!(
    tellegen,
    TellegenSolveError,
    TellegenError,
    "The solver ran and did not produce an answer: infeasible, unbounded, \
     non-convergent, or cancelled."
);

/// The `.code` of an [`IslandReferenceError`].
const ISLAND_REFERENCE_CODE: &str = "ISLAND.REFERENCE";

/// The code attached to a panic that crossed the boundary. PyO3 raises
/// `PanicException`, a `BaseException` that escapes `except Exception`, so the
/// Python layer converts it to a `TellegenError` carrying this code.
const PANIC_CODE: &str = "BIND.PY.PANIC";

/// Recent experiments carried in a Study summary. Matches the CLI's `summary(8)`
/// so both hosts return the same shape.
const STUDY_SUMMARY_LIMIT: usize = 8;

/// One failure on its way to Python: the `.code` the exception carries and
/// the message, which is the engine's text unchanged.
struct Failure {
    code: &'static str,
    message: String,
    /// The islands a `stated` reference policy refusal names.
    island_references: Vec<tellegen::IslandReferenceViolation>,
}

impl Failure {
    /// A failure this binding raises itself, with the `.code` stated where it
    /// is created.
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            island_references: Vec::new(),
        }
    }
}

// Compatibility for the Python codes published before typed engine errors.
// Keep this table until a major release: the engine's broader categories cannot
// distinguish SENS.UNSUPPORTED from FORMULATION.UNAVAILABLE, for example.
fn legacy_python_code(message: &str) -> &'static str {
    // Order matters: the solve-status arms are checked before the generic
    // "bad request" arm because a cancelled solve also mentions its request.
    if message.contains("solve infeasible") {
        "SOLVE.INFEASIBLE"
    } else if message.contains("solve unbounded") {
        "SOLVE.UNBOUNDED"
    } else if message.contains("did not converge") {
        "SOLVE.NOT_CONVERGED"
    } else if message.contains("cancelled") {
        "SOLVE.CANCELLED"
    } else if tellegen::ErrorCode::from_message(message)
        == Some(tellegen::ErrorCode::IslandReference)
    {
        ISLAND_REFERENCE_CODE
    } else if message.contains("bad request JSON") || message.contains("unknown field") {
        "REQUEST.MALFORMED"
    } else if message.contains("unknown demand delta bus")
        || message.contains("unknown rating delta branch")
    {
        "EDIT.UNKNOWN_ELEMENT"
    } else if message.contains("would make demand negative")
        || message.contains("would make the line limit non-positive")
        || message.contains("rating edits are not supported")
    {
        "EDIT.OUT_OF_RANGE"
    } else if message.contains("does not support d(") {
        "SENS.UNSUPPORTED"
    } else if message.contains("is not available in this build")
        || message.contains("requires the `conic` feature")
        || message.contains("requires the `sensitivity` feature")
    {
        "FORMULATION.UNAVAILABLE"
    } else if message.contains("which this solve entry does not support")
        || message.contains("duplicate bus uid")
        || message.contains("ambiguous with a numeric element id")
    {
        "MODULE.UNSUPPORTED"
    } else if message.contains("unknown PowerIO format") {
        "FORMAT.UNKNOWN"
    } else {
        "ENGINE.FAILED"
    }
}

/// The Python `.code` for an engine error code.
///
/// The engine classifies each error where it creates or returns it; this is
/// only the table from its codes to the names this package has always used.
/// `None` is an engine message that carries no code, and `ENGINE.FAILED` is
/// what such a failure has always been called here.
fn python_code(code: Option<tellegen::ErrorCode>) -> &'static str {
    use tellegen::ErrorCode;
    match code {
        Some(ErrorCode::Infeasible) => "SOLVE.INFEASIBLE",
        Some(ErrorCode::Unbounded) => "SOLVE.UNBOUNDED",
        Some(ErrorCode::NotConverged) => "SOLVE.NOT_CONVERGED",
        Some(ErrorCode::Cancelled) => "SOLVE.CANCELLED",
        Some(ErrorCode::IslandReference) => ISLAND_REFERENCE_CODE,
        Some(ErrorCode::InvalidRequest) => "REQUEST.MALFORMED",
        Some(ErrorCode::UnknownElement) => "EDIT.UNKNOWN_ELEMENT",
        Some(ErrorCode::OutOfRange) => "EDIT.OUT_OF_RANGE",
        Some(ErrorCode::Unsupported) => "REQUEST.UNSUPPORTED",
        Some(ErrorCode::InvalidInput) => "ENGINE.FAILED",
        _ => "ENGINE.FAILED",
    }
}

/// An engine error that carries its code.
impl From<tellegen::EngineError> for Failure {
    fn from(error: tellegen::EngineError) -> Self {
        Self {
            code: match legacy_python_code(&error.message) {
                "ENGINE.FAILED" => python_code(Some(error.code)),
                legacy => legacy,
            },
            message: error.message,
            island_references: error.island_references,
        }
    }
}

/// A plain message from an engine entry point that does not return a coded
/// error yet. Preserve the published Python classification for these messages.
impl From<String> for Failure {
    fn from(message: String) -> Self {
        Self {
            code: legacy_python_code(&message),
            message,
            island_references: Vec::new(),
        }
    }
}

/// Turn a failure into the matching Python exception, with `.code` set on the
/// instance. The exception class follows from the code alone.
fn engine_error(py: Python<'_>, failure: impl Into<Failure>) -> PyErr {
    let Failure {
        code,
        message,
        island_references,
    } = failure.into();
    let err = match code {
        "SOLVE.INFEASIBLE" | "SOLVE.UNBOUNDED" | "SOLVE.NOT_CONVERGED" | "SOLVE.CANCELLED" => {
            TellegenSolveError::new_err(message)
        }
        "ENGINE.FAILED" => TellegenError::new_err(message),
        ISLAND_REFERENCE_CODE => IslandReferenceError::new_err(message),
        _ => TellegenInputError::new_err(message),
    };
    // `.code` and `.island_references` are instance attributes, set at raise
    // time. A failure to set one must not mask the original error.
    let value = err.value(py);
    let mut attributes = value.setattr("code", code);
    if code == ISLAND_REFERENCE_CODE {
        attributes = attributes.and_then(|()| {
            let islands = pyo3::types::PyList::empty(py);
            for violation in &island_references {
                let island = PyDict::new(py);
                island.set_item("reason", violation.reason.as_str())?;
                island.set_item("island", &violation.island)?;
                island.set_item("buses", &violation.buses)?;
                islands.append(island)?;
            }
            value.setattr("island_references", islands)
        });
    }
    if let Err(problem) = attributes {
        problem.restore(py);
        PyErr::fetch(py);
    }
    err
}

/// Solve one stored PowerIO module.
///
/// `module_json` is a PowerIO IR (`pio-ir`) document; bare network JSON
/// is refused by the engine. An empty `request_json` is a base-case DC OPF.
#[pyfunction]
#[pyo3(signature = (module_json, request_json = ""))]
fn solve_module(py: Python<'_>, module_json: &str, request_json: &str) -> PyResult<String> {
    let module = module_json.to_owned();
    let request = request_json.to_owned();
    py.detach(move || tellegen::solve_module_output_json(&module, &request))
        .map_err(|error| engine_error(py, error))
}

fn observe_solve(
    py: Python<'_>,
    callback: Option<&Py<PyAny>>,
    event: &tellegen::SolveEvent,
) -> PyResult<tellegen::Flow> {
    py.check_signals()?;
    let Some(callback) = callback else {
        return Ok(tellegen::Flow::Continue);
    };
    let json = serde_json::to_string(event)
        .map_err(|error| PyValueError::new_err(format!("cannot encode solve event: {error}")))?;
    let event = py.import("json")?.call_method1("loads", (json,))?;
    match callback.call1(py, (event,)) {
        // Only the singleton False requests a stop. None and 0 both continue.
        Ok(answer) if answer.bind(py).is(pyo3::types::PyBool::new(py, false)) => {
            Ok(tellegen::Flow::Stop)
        }
        Ok(_) => Ok(tellegen::Flow::Continue),
        Err(error) if error.is_instance_of::<pyo3::exceptions::PyStopIteration>(py) => {
            Ok(tellegen::Flow::Stop)
        }
        Err(error) => Err(error),
    }
}

/// Solve one stored PowerIO module under a progress `callback`, with Ctrl-C.
///
/// Returns `(outcome_json, interrupted)`: the JSON of the engine's
/// `SolveOutcome` (`{"outcome": "solved", ...}` or `{"outcome": "stopped",
/// ...}` with the last point of an AC OPF solve stopped before it converged)
/// and whether Ctrl-C stopped it. The Python layer turns a stop into the
/// exception it raises.
///
/// At each progress event the solve takes the GIL back briefly to run
/// pending signal handlers and the callback: every iteration with a
/// callback, about ten times a second without one. The callback receives
/// the event as a dict. Returning `False` or
/// raising `StopIteration` stops the solve at that iteration. Any other
/// exception it raises stops the solve and is raised again here.
#[pyfunction]
#[pyo3(signature = (module_json, request_json = "", callback = None))]
fn solve_module_controlled(
    py: Python<'_>,
    module_json: &str,
    request_json: &str,
    callback: Option<Py<PyAny>>,
) -> PyResult<(String, bool)> {
    controlled(py, callback, |control| {
        tellegen::solve_module_controlled_json(module_json, request_json, control)
    })
}

/// One immutable Python string and its lazy native representation. Loading IR
/// historically defers validation to solve time. Even concurrent first solves
/// share the parse, and invalid IR never enters the solver.
#[pyclass(frozen, module = "tellegen._tellegen", name = "_ParsedCase")]
struct ParsedCase {
    #[pyo3(get)]
    module_json: Py<PyString>,
    parsed: OnceLock<Result<tellegen::PreparedModule, tellegen::EngineError>>,
}

#[pymethods]
impl ParsedCase {
    #[new]
    fn new(module_json: Py<PyString>) -> Self {
        Self {
            module_json,
            parsed: OnceLock::new(),
        }
    }

    #[pyo3(signature = (request_json = "", callback = None))]
    fn solve(
        &self,
        py: Python<'_>,
        request_json: &str,
        callback: Option<Py<PyAny>>,
    ) -> PyResult<(Py<PyDict>, bool)> {
        let text = self.module_json.to_str(py)?;
        let (outcome, interrupted) = controlled(py, callback, |control| {
            let module = self
                .parsed
                .get_or_init(|| tellegen::PreparedModule::from_json(text))
                .as_ref()
                .map_err(Clone::clone)?;
            module.solve_controlled(request_json, control)
        })?;
        Ok((response::as_dict(py, outcome)?, interrupted))
    }
}

// Every call owns its observer, interrupt state, and limits, including nested
// solves initiated by a callback. Neither entry holds the GIL while solving.
fn controlled<T: Send>(
    py: Python<'_>,
    callback: Option<Py<PyAny>>,
    solve: impl FnOnce(tellegen::SolveControl) -> Result<T, tellegen::EngineError> + Send,
) -> PyResult<(T, bool)> {
    let watch = Watch::new();
    let control = watch.control(callback);
    let result = py.detach(move || solve(control));
    watch.finish(py, result)
}

/// Preserve callback failures and signal exceptions across the detached solve.
#[derive(Default)]
pub(crate) struct Watch {
    raised: std::sync::Arc<std::sync::Mutex<Option<PyErr>>>,
}

impl Watch {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn control(&self, callback: Option<Py<PyAny>>) -> tellegen::SolveControl {
        let every_iteration = callback.is_some();
        let raised = self.raised.clone();
        let observer = move |event: &tellegen::SolveEvent| -> tellegen::Flow {
            if raised.lock().unwrap().is_some() {
                return tellegen::Flow::Stop;
            }
            Python::attach(|py| observe_solve(py, callback.as_ref(), event)).unwrap_or_else(
                |error| {
                    raised.lock().unwrap().get_or_insert(error);
                    tellegen::Flow::Stop
                },
            )
        };
        let control = tellegen::SolveControl::new().with_observer(observer);
        if every_iteration {
            control.with_min_interval(std::time::Duration::ZERO)
        } else {
            control
        }
    }

    fn finish<T, E: Into<Failure>>(
        self,
        py: Python<'_>,
        result: Result<T, E>,
    ) -> PyResult<(T, bool)> {
        if let Some(error) = self.raised.lock().unwrap().take() {
            if error.is_instance_of::<pyo3::exceptions::PyKeyboardInterrupt>(py) {
                return result.map(|payload| (payload, true)).map_err(|_| error);
            }
            return Err(error);
        }
        result
            .map(|payload| (payload, false))
            .map_err(|error| engine_error(py, error))
    }
}

/// The formulation, operand and parameter support matrix of this build, as JSON.
///
/// Reports the enabled formulations for this build, including AC OPF in the wheel.
#[pyfunction]
fn capabilities_json() -> String {
    tellegen::capabilities_json()
}

/// Use the anonymous source name to keep local paths out of saved cases.
/// PowerIO chooses the reader unless the caller requests a specific format.
#[pyfunction]
#[pyo3(signature = (bytes, format=None, *, suffix=""))]
fn parse_case(
    py: Python<'_>,
    bytes: &[u8],
    format: Option<&str>,
    suffix: &str,
) -> PyResult<String> {
    let owned = bytes.to_vec();
    let token = format.map(str::to_owned);
    let name = format!("<case>{suffix}");
    py.detach(move || -> Result<String, Failure> {
        // A saved module is already solver input. Preserve the typed
        // instance, diagnostics and original numerical representation.
        if token.is_none() && powerio::classify_json_bytes(&owned) == powerio::JsonClass::Module {
            return String::from_utf8(owned).map_err(|error| Failure::from(error.to_string()));
        }
        let mut source = Source::from_memory(name, owned).map_err(|e| e.to_string())?;
        if let Some(token) = token {
            let info = powerio::resolve_format(&token).ok_or_else(|| {
                Failure::new(
                    "FORMAT.UNKNOWN",
                    format!("unknown PowerIO format {token:?}"),
                )
            })?;
            source =
                source.with_format(powerio::FormatId::new(info.token).map_err(|e| e.to_string())?);
        }
        let module = powerio::parse(source).map_err(|error| {
            if error
                .info()
                .is_some_and(|info| info.code == "REQUEST.FORMAT.UNKNOWN")
            {
                Failure::new("FORMAT.UNKNOWN", error.to_string())
            } else {
                Failure::from(error.to_string())
            }
        })?;
        Ok(tellegen::ir::serialize_module(
            &tellegen::ir::balanced_module(module)?,
        )?)
    })
    .map_err(|message| engine_error(py, message))
}

/// Resolve a PowerIO format token, returning its canonical spelling or `None`.
#[pyfunction]
fn resolve_format(token: &str) -> Option<String> {
    powerio::resolve_format(token).map(|info| info.token.to_owned())
}

// ---------------------------------------------------------------------------
// Stored-module solving, planning, and Studies.
//
// These mirror `crates/tellegen-cli/src/main.rs` rather than inventing a second
// interface: the CLI is the reference implementation of the headless surface and
// PowerMCP #67 already speaks it. The glue below — narrowing a module to a DC
// OPF instance, and re-emitting the solution as a stored module — is copied
// from there, because both hosts must produce byte-identical artifacts.
// ---------------------------------------------------------------------------

/// The producer identity every emitted artifact carries.
///
/// Deliberately the engine's version rather than this binding's: the artifact
/// records which solver produced it, and a wheel rebuild that changes no engine
/// code should not change the provenance of its output.
fn producer_string() -> String {
    format!("tellegen {} (b-theta, kkt-implicit)", tellegen::VERSION)
}

/// Narrow a stored module to a DC OPF instance, materializing the default
/// instance for a bare network. Mirrors the CLI's `instance_from_module_json`.
fn instance_from_module_json(
    text: &str,
) -> Result<powerio::PioModule<powerio::DcOpfInstance>, Failure> {
    use powerio::{DcOpfInstance, PioValue};
    let module = tellegen::ir::deserialize_module(text)?;
    match module.value() {
        PioValue::DcOpfInstance(_) => Ok(module.try_map_value(|value| match value {
            PioValue::DcOpfInstance(instance) => Ok(instance),
            other => Err(other.type_name().to_owned()),
        })?),
        PioValue::BalancedNetwork(_) => Ok(tellegen::ir::balanced_module(module)?
            .try_map_value(DcOpfInstance::from_network)
            .map_err(|error| error.to_string())?),
        other => Err(Failure::new(
            "MODULE.UNSUPPORTED",
            format!(
                "the module holds a {} value; solve_module and plan accept \
                 powerio.DcOpfInstance or powerio.BalancedNetwork",
                other.type_name()
            ),
        )),
    }
}

/// Re-emit a solved instance as a stored solution module.
fn solution_module_json(
    source_module: powerio::PioModule<powerio::DcOpfInstance>,
    solution: powerio::DcOpfSolution,
) -> Result<String, String> {
    let mut module = source_module
        .map_value(|_| powerio::PioValue::DcOpfSolution(solution))
        .sever_source()
        .with_producer(
            powerio::Producer::new("tellegen", tellegen::VERSION)
                .map_err(|error| error.to_string())?,
        );
    module.sever_value_targets();
    tellegen::ir::serialize_module(&module)
}

/// Solve a stored module's DC OPF instance and return the solution module.
#[pyfunction]
fn solve_module_to_solution(py: Python<'_>, module_json: &str) -> PyResult<String> {
    let text = module_json.to_owned();
    py.detach(move || -> Result<String, Failure> {
        let source = instance_from_module_json(&text)?;
        let instance = std::sync::Arc::new(source.value().clone());
        let solution = tellegen::solve_dc_opf_instance(instance, producer_string())?;
        Ok(solution_module_json(source, solution)?)
    })
    .map_err(|message| engine_error(py, message))
}

/// Run the bounded capacity-planning search.
///
/// Returns `{"plan": CapacityPlanOutcome, "solution_module": <IR>}`, the same
/// envelope the CLI's `plan` writes.
#[pyfunction]
fn plan_capacity(py: Python<'_>, module_json: &str, spec_json: &str) -> PyResult<String> {
    let text = module_json.to_owned();
    let spec_text = spec_json.to_owned();
    py.detach(move || -> Result<String, Failure> {
        let spec: tellegen::CapacityPlanSpec =
            serde_json::from_str(&spec_text).map_err(|error| {
                Failure::new(
                    "REQUEST.MALFORMED",
                    format!("unreadable planning spec: {error}"),
                )
            })?;
        let source = instance_from_module_json(&text)?;
        let instance = std::sync::Arc::new(source.value().clone());
        let execution = tellegen::plan::plan_capacity(instance, &spec)?;
        let (outcome, solution) = execution.into_solution(producer_string())?;
        let solution_module = solution_module_json(source, solution)?;
        let response = serde_json::json!({
            "plan": outcome,
            "solution_module": serde_json::from_str::<serde_json::Value>(&solution_module)
                .map_err(|error| error.to_string())?,
        });
        Ok(serde_json::to_string(&response).map_err(|error| error.to_string())?)
    })
    .map_err(|message| engine_error(py, message))
}

/// Create a durable Study at `path` from a `CreateStudy` request.
#[pyfunction]
fn study_create(py: Python<'_>, path: &str, request_json: &str) -> PyResult<String> {
    let destination = path.to_owned();
    let text = request_json.to_owned();
    py.detach(move || -> Result<String, Failure> {
        let request: tellegen::study_ops::CreateStudy = serde_json::from_str(&text)
            .map_err(|error| Failure::new("REQUEST.MALFORMED", error.to_string()))?;
        // A reference policy refusal keeps its islands; other errors keep
        // the codes their messages carried before.
        let bundle = tellegen::study_ops::try_create_study(request).map_err(|e| match e.code {
            tellegen::ErrorCode::IslandReference => Failure::from(e),
            _ => Failure::from(e.message),
        })?;
        tellegen::study_storage::FileStudyStore::new(&destination).create(&bundle)?;
        Ok(serde_json::to_string(&bundle.summary(STUDY_SUMMARY_LIMIT))
            .map_err(|error| error.to_string())?)
    })
    .map_err(|message| engine_error(py, message))
}

/// The saved Study's summary.
#[pyfunction]
fn study_inspect(py: Python<'_>, path: &str) -> PyResult<String> {
    let source = path.to_owned();
    py.detach(move || {
        let bundle = tellegen::study_storage::FileStudyStore::new(&source).load()?;
        serde_json::to_string(&bundle.summary(STUDY_SUMMARY_LIMIT))
            .map_err(|error| error.to_string())
    })
    .map_err(|message| engine_error(py, message))
}

/// The saved Study as a portable bundle.
#[pyfunction]
fn study_export(py: Python<'_>, path: &str) -> PyResult<String> {
    let source = path.to_owned();
    py.detach(move || {
        tellegen::study_storage::FileStudyStore::new(&source)
            .load()?
            .export()
    })
    .map_err(|message| engine_error(py, message))
}

/// Validate a portable bundle and write it to a new Study at `path`.
///
/// Import restores no approvals; that is the engine's rule, not this layer's.
#[pyfunction]
fn study_import(py: Python<'_>, path: &str, bundle_json: &str) -> PyResult<String> {
    let destination = path.to_owned();
    let text = bundle_json.to_owned();
    py.detach(move || -> Result<String, Failure> {
        let bundle = tellegen::document::StudyBundle::import(&text)?;
        tellegen::study_storage::FileStudyStore::new(&destination).create(&bundle)?;
        Ok(serde_json::to_string(&bundle.summary(STUDY_SUMMARY_LIMIT))
            .map_err(|error| error.to_string())?)
    })
    .map_err(|message| engine_error(py, message))
}

/// Execute one Study operation and commit it under its expected revision.
///
/// Returns `{"result": StudyOperationResult, "progress": [...]}`. The progress
/// entries carry the same `{"event": "study_checkpoint", "index": n}` shape the
/// CLI prints on stderr under `--progress`, so a caller reading either host
/// sees one format.
///
/// `timeout_seconds` is how cancellation works here. The CLI cancels on SIGTERM
/// through `ctrlc::set_handler`, which this binding must not reuse: it would
/// hijack the interpreter's own SIGINT handling and errors when called twice in
/// one process. A deadline read at each exact-trial checkpoint gives the same
/// graceful stop — the trial in flight finishes and its evidence is committed —
/// without touching signal disposition.
#[pyfunction]
#[pyo3(signature = (path, request_json, timeout_seconds = None))]
fn study_run(
    py: Python<'_>,
    path: &str,
    request_json: &str,
    timeout_seconds: Option<f64>,
) -> PyResult<String> {
    let source = path.to_owned();
    let text = request_json.to_owned();
    // Checked before releasing the GIL: `Duration::from_secs_f64` panics on a
    // negative, NaN, or overflowing value, and a panic here would surface as a
    // `PanicException` that the MCP tool wrapper cannot catch.
    let timeout = match timeout_seconds {
        None => None,
        Some(seconds) if seconds.is_finite() && seconds >= 0.0 => Some(
            std::time::Duration::try_from_secs_f64(seconds).map_err(|_| {
                engine_error(
                    py,
                    Failure::new(
                        "REQUEST.MALFORMED",
                        format!("bad request JSON: timeout_seconds {seconds} is out of range"),
                    ),
                )
            })?,
        ),
        Some(seconds) => {
            return Err(engine_error(
                py,
                Failure::new(
                    "REQUEST.MALFORMED",
                    format!("bad request JSON: timeout_seconds must be a finite, nonnegative number, not {seconds}"),
                ),
            ));
        }
    };
    py.detach(move || -> Result<String, Failure> {
        let request: tellegen::study_ops::StudyRequest = serde_json::from_str(&text)
            .map_err(|error| Failure::new("REQUEST.MALFORMED", error.to_string()))?;
        let expected = request.expected_revision;
        let store = tellegen::study_storage::FileStudyStore::new(&source);
        let mut bundle = store.load()?;

        let deadline = timeout.map(|limit| std::time::Instant::now() + limit);
        let mut checkpoints: Vec<serde_json::Value> = Vec::new();
        let result = tellegen::study_ops::execute_study(&mut bundle, request, || {
            checkpoints.push(serde_json::json!({
                "event": "study_checkpoint",
                "index": checkpoints.len() + 1,
            }));
            deadline.is_some_and(|limit| std::time::Instant::now() >= limit)
        })?;
        // Committed even on a cancelled run: the engine records the trials that
        // did finish, and dropping them would lose completed exact solves.
        store.commit(expected, &bundle)?;
        let response =
            serde_json::json!({ "result": result.output(&bundle)?, "progress": checkpoints });
        Ok(serde_json::to_string(&response).map_err(|error| error.to_string())?)
    })
    .map_err(|message| engine_error(py, message))
}

/// The `.code` an engine message without a coded error would carry.
///
/// Exported so the table can be asserted from the Python test suite. A cdylib-only pyo3 crate cannot host a portable `cargo test` harness:
/// without `extension-module` the test binary links libpython and aborts, and
/// with it the binary has undefined Python symbols that fail to link on Linux.
/// Testing through the loaded extension is both portable and closer to how the
/// code actually runs.
#[pyfunction]
fn _classify(message: &str) -> &'static str {
    legacy_python_code(message)
}

#[pymodule]
fn _tellegen(m: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = m.py();
    m.add("__version__", env!("CARGO_PKG_VERSION"))?;
    m.add("ENGINE_VERSION", tellegen::VERSION)?;
    m.add("POWERIO_IR_VERSION", powerio::IR_VERSION)?;
    let extensions: std::collections::BTreeSet<_> = powerio::grid_formats()
        .filter(|grid| grid.can_read)
        .filter_map(|grid| grid.format.extension)
        .collect();
    m.add(
        "_grid_extensions",
        extensions.into_iter().collect::<Vec<_>>(),
    )?;
    m.add("PANIC_CODE", PANIC_CODE)?;
    m.add(
        "_PanicException",
        py.get_type::<pyo3::panic::PanicException>(),
    )?;
    m.add("TellegenError", py.get_type::<TellegenError>())?;
    m.add("TellegenInputError", py.get_type::<TellegenInputError>())?;
    m.add(
        "IslandReferenceError",
        py.get_type::<IslandReferenceError>(),
    )?;
    m.add("TellegenSolveError", py.get_type::<TellegenSolveError>())?;
    #[cfg(feature = "ots")]
    m.add_function(wrap_pyfunction!(switching::solve_ots_module, m)?)?;
    #[cfg(feature = "ots")]
    m.add_function(wrap_pyfunction!(switching::lacots_perspective_data, m)?)?;
    #[cfg(feature = "contingency")]
    contingency::register(m)?;
    m.add_class::<ParsedCase>()?;
    m.add_function(wrap_pyfunction!(solve_module, m)?)?;
    m.add_function(wrap_pyfunction!(solve_module_controlled, m)?)?;
    m.add_function(wrap_pyfunction!(capabilities_json, m)?)?;
    m.add_function(wrap_pyfunction!(parse_case, m)?)?;
    m.add_function(wrap_pyfunction!(resolve_format, m)?)?;
    m.add_function(wrap_pyfunction!(solve_module_to_solution, m)?)?;
    m.add_function(wrap_pyfunction!(plan_capacity, m)?)?;
    m.add_function(wrap_pyfunction!(study_create, m)?)?;
    m.add_function(wrap_pyfunction!(study_inspect, m)?)?;
    m.add_function(wrap_pyfunction!(study_export, m)?)?;
    m.add_function(wrap_pyfunction!(study_import, m)?)?;
    m.add_function(wrap_pyfunction!(study_run, m)?)?;
    m.add_function(wrap_pyfunction!(_classify, m)?)?;
    Ok(())
}
