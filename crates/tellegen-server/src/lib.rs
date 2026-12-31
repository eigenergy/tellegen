use std::{
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    convert::Infallible,
    env, fs,
    net::{IpAddr, SocketAddr},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

mod distribution;
mod routes;
mod settings;
mod snapshot;

use axum::{
    extract::{ConnectInfo, Path as AxumPath, Query, Request, State},
    http::{self, header::CONTENT_TYPE, HeaderMap, HeaderName, HeaderValue, StatusCode},
    middleware::{self, Next},
    response::{
        sse::{Event, Sse},
        IntoResponse, Response,
    },
    routing::{any, get, post},
    Json, Router,
};
use powerio::{BalancedNetwork, DcOpfInstance, PioModule};
use powerio_tx::IndexedNetwork;
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, Semaphore};
use tokio_stream::wrappers::ReceiverStream;
use tower_http::{
    services::{ServeDir, ServeFile},
    set_header::SetResponseHeaderLayer,
    trace::TraceLayer,
};

use tellegen::geo::{
    complete_source_coords, lowered_coords, spread_stacks, synthetic_layout, Coords,
};
use tellegen::substations::{group_for_display, Substation};
use tellegen::{solve_instance_cancellable, Iterations, SolveRequest, SolveResponse};
#[cfg(feature = "sensitivity")]
use tellegen::{ElementId, Mode, Operand, Parameter, Power, SensRequest, SensitivityMatrix};

const DEFAULT_PORT: u16 = 8000;
const DEFAULT_SOLVER_CONCURRENCY: usize = 2;
const DEFAULT_SOLVER_TIMEOUT_SECS: u64 = 30;
/// The longest an AC OPF solve on the stream may run, and its time limit when
/// a request names none; `TELLEGEN_SOLVER_MAX_TIME_LIMIT_SECS` overrides it.
const DEFAULT_SOLVER_MAX_TIME_LIMIT_SECS: u64 = 30;
/// How long past its time limit an AC OPF solve may take to stop before the
/// stream gives up on it.
#[cfg(feature = "acopf")]
const ACOPF_STOP_GRACE: Duration = Duration::from_secs(10);
const DEFAULT_RATE_LIMIT_WINDOW_SECS: u64 = 10;
const DEFAULT_SOLVE_RATE_LIMIT_EVENTS: usize = 5;
const DEFAULT_SENSITIVITY_RATE_LIMIT_EVENTS: usize = 25;
const RATE_LIMIT_BUCKET_CAP: usize = 8192;

const CASE_SPECS: &[CaseSpec] = &[
    CaseSpec::aux(
        "case200",
        "ACTIVSg200 (Illinois)",
        "ACTIVSg200/case_ACTIVSg200.m",
        "ACTIVSg200/ACTIVSg200.aux",
    ),
    CaseSpec::aux(
        "case500",
        "ACTIVSg500 (South Carolina)",
        "ACTIVSg500/case_ACTIVSg500.m",
        "ACTIVSg500/ACTIVSg500.aux",
    ),
    CaseSpec::bus_csv(
        "case7000",
        "Texas7k (Texas)",
        "ACTIVSg7000/Texas7k_20210804.m",
        "ACTIVSg7000/Texas7k_lat_long.csv",
    )
    .with_cost_fit(),
    CaseSpec::bus_csv_with_branch_geo(
        "cats",
        "CATS (California)",
        "CATS/CaliforniaTestSystem.m",
        "CATS/CATS_buses.csv",
        "CATS/CATS_lines.json",
    ),
];

const FALLBACK_SPECS: &[FallbackSpec] = &[
    FallbackSpec {
        id: "case200",
        name: "ACTIVSg200 (Illinois)",
        text: include_str!("../fixtures/pglib/pglib_opf_case200_activ.m"),
        bbox: (-91.4, 37.1, -87.6, 42.4),
    },
    FallbackSpec {
        id: "case500",
        name: "ACTIVSg500 (South Carolina)",
        text: include_str!("../fixtures/pglib/pglib_opf_case500_goc.m"),
        bbox: (-82.9, 33.3, -79.9, 35.0),
    },
];

#[derive(Clone, Copy)]
struct CaseSpec {
    id: &'static str,
    name: &'static str,
    casefile: &'static str,
    coords: CoordSpec,
    branch_geo: Option<&'static str>,
    cost_preparation: tellegen::preparation::CostPreparation,
}

#[derive(Clone, Copy)]
enum CoordSpec {
    Aux(&'static str),
    BusCsv(&'static str),
}

impl CaseSpec {
    const fn with_cost_fit(mut self) -> Self {
        self.cost_preparation = tellegen::preparation::CostPreparation::ConvexQuadraticFit;
        self
    }
    const fn aux(
        id: &'static str,
        name: &'static str,
        casefile: &'static str,
        auxfile: &'static str,
    ) -> Self {
        Self {
            id,
            name,
            casefile,
            coords: CoordSpec::Aux(auxfile),
            branch_geo: None,
            cost_preparation: tellegen::preparation::CostPreparation::Exact,
        }
    }

    const fn bus_csv(
        id: &'static str,
        name: &'static str,
        casefile: &'static str,
        csvfile: &'static str,
    ) -> Self {
        Self {
            id,
            name,
            casefile,
            coords: CoordSpec::BusCsv(csvfile),
            branch_geo: None,
            cost_preparation: tellegen::preparation::CostPreparation::Exact,
        }
    }

    const fn bus_csv_with_branch_geo(
        id: &'static str,
        name: &'static str,
        casefile: &'static str,
        csvfile: &'static str,
        branch_geo: &'static str,
    ) -> Self {
        Self {
            id,
            name,
            casefile,
            coords: CoordSpec::BusCsv(csvfile),
            branch_geo: Some(branch_geo),
            cost_preparation: tellegen::preparation::CostPreparation::Exact,
        }
    }

    fn coord_file(self) -> &'static str {
        match self.coords {
            CoordSpec::Aux(path) | CoordSpec::BusCsv(path) => path,
        }
    }
}

#[derive(Clone, Copy)]
struct FallbackSpec {
    id: &'static str,
    name: &'static str,
    text: &'static str,
    bbox: (f64, f64, f64, f64),
}

#[derive(Clone)]
pub struct AppState {
    cases: Arc<BTreeMap<String, Arc<CaseEntry>>>,
    distribution_cases: Arc<BTreeMap<String, distribution::DistributionCase>>,
    unavailable: Arc<Vec<UnavailableCase>>,
    solver_permits: Arc<Semaphore>,
    solver_timeout: Duration,
    /// The cap on an AC OPF stream's `solver.time_limit_s`, and its limit when
    /// a request names none.
    max_time_limit: Duration,
    expensive_rate_limits: RateLimitConfig,
    expensive_requests: Arc<Mutex<HashMap<String, VecDeque<Instant>>>>,
    /// Whether clients can run the solver on demand. Enable with `TELLEGEN_SERVER_COMPUTE`.
    /// By default, the server provides case data and cached results.
    compute_enabled: bool,
}

#[derive(Clone, Copy)]
struct RateLimit {
    events: usize,
    window: Duration,
}

#[derive(Clone, Copy)]
struct RateLimitConfig {
    solve: RateLimit,
    sensitivity: RateLimit,
}

#[derive(Clone, Copy)]
enum ExpensiveEndpoint {
    Solve,
    Sensitivity,
}

impl ExpensiveEndpoint {
    fn name(self) -> &'static str {
        match self {
            ExpensiveEndpoint::Solve => "solve",
            ExpensiveEndpoint::Sensitivity => "sensitivity",
        }
    }

    fn limit(self, config: RateLimitConfig) -> RateLimit {
        match self {
            ExpensiveEndpoint::Solve => config.solve,
            ExpensiveEndpoint::Sensitivity => config.sensitivity,
        }
    }
}

/// A case's PowerIO module text with a gzip copy made once at load, so serving
/// `/api/cases/{id}/case` neither copies nor recompresses a large module (the
/// Texas7k distribution module is about 37 MB).
#[derive(Clone)]
pub(crate) struct ModulePayload {
    json: axum::body::Bytes,
    gzip: axum::body::Bytes,
}

impl ModulePayload {
    pub(crate) fn new(json: String) -> Result<Self, String> {
        use std::io::Write;
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
        encoder
            .write_all(json.as_bytes())
            .and_then(|()| encoder.finish())
            .map(|gzip| Self {
                json: json.into(),
                gzip: gzip.into(),
            })
            .map_err(|e| format!("could not compress case module: {e}"))
    }
}

/// Whether the request's `Accept-Encoding` admits gzip. An explicit `gzip`
/// (or `x-gzip`) entry decides; otherwise `*` does; `q=0` refuses.
fn accepts_gzip(headers: &HeaderMap) -> bool {
    let mut gzip = None;
    let mut any = None;
    let items = headers
        .get_all(http::header::ACCEPT_ENCODING)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','));
    for item in items {
        let mut parts = item.split(';');
        let coding = parts.next().unwrap_or_default().trim();
        let quality = parts
            .find_map(|param| {
                let (name, value) = param.split_once('=')?;
                name.trim()
                    .eq_ignore_ascii_case("q")
                    .then(|| value.trim().parse::<f32>().unwrap_or(0.0))
            })
            .unwrap_or(1.0);
        if coding.eq_ignore_ascii_case("gzip") || coding.eq_ignore_ascii_case("x-gzip") {
            gzip = Some(quality > 0.0);
        } else if coding == "*" {
            any = Some(quality > 0.0);
        }
    }
    gzip.or(any).unwrap_or(false)
}

/// Immutable display JSON. Each content coding has its own strong validator.
struct DisplayJson {
    body: ModulePayload,
    identity_tag: HeaderValue,
    gzip_tag: HeaderValue,
}

impl DisplayJson {
    fn new(value: &impl Serialize) -> Result<Self, String> {
        let body = ModulePayload::new(serde_json::to_string(value).map_err(|e| e.to_string())?)?;
        let tag = |bytes: &[u8]| {
            HeaderValue::from_str(&format!("\"{}\"", tellegen::document::content_id(bytes)))
                .expect("quoted SHA-256 is a valid entity tag")
        };
        Ok(Self {
            identity_tag: tag(&body.json),
            gzip_tag: tag(&body.gzip),
            body,
        })
    }

    fn response(&self, headers: &HeaderMap) -> Response {
        use http::header::{CACHE_CONTROL, CONTENT_ENCODING, ETAG, IF_NONE_MATCH, VARY};

        let gzip = accepts_gzip(headers);
        let (tag, bytes) = if gzip {
            (&self.gzip_tag, &self.body.gzip)
        } else {
            (&self.identity_tag, &self.body.json)
        };
        // GET and HEAD use weak comparison. Our quoted digests never contain a comma.
        let matched = headers.get_all(IF_NONE_MATCH).iter().any(|field| {
            let value = field.as_bytes().trim_ascii();
            value == b"*"
                || value.split(|&c| c == b',').any(|item| {
                    let item = item.trim_ascii();
                    item.strip_prefix(b"W/").unwrap_or(item) == tag.as_bytes()
                })
        });
        let mut response = if matched {
            // An empty stream avoids an automatic Content-Length: 0 on a 304.
            let empty = tokio_stream::empty::<Result<axum::body::Bytes, Infallible>>();
            (
                StatusCode::NOT_MODIFIED,
                axum::body::Body::from_stream(empty),
            )
                .into_response()
        } else {
            let mut response =
                ([(CONTENT_TYPE, "application/json")], bytes.clone()).into_response();
            if gzip {
                response
                    .headers_mut()
                    .insert(CONTENT_ENCODING, HeaderValue::from_static("gzip"));
            }
            response
        };
        let headers = response.headers_mut();
        headers.insert(ETAG, tag.clone());
        headers.insert(CACHE_CONTROL, HeaderValue::from_static("private, no-cache"));
        headers.insert(VARY, HeaderValue::from_static("accept-encoding"));
        response
    }
}

struct CaseEntry {
    id: String,
    name: String,
    network: BalancedNetwork,
    module: ModulePayload,
    routes_gzip: Option<(&'static str, axum::body::Bytes)>,
    /// The declared problem supplied to Tellegen. Dense solver workspaces stay
    /// behind the engine boundary.
    dc_instance: Arc<DcOpfInstance>,
    /// Tellegen's exact base result maps the public identities used by the HTTP
    /// API to its dense sensitivity axes. The server does not interpret the
    /// network a second time.
    dc_bus_ids: Vec<usize>,
    dc_branch_ids: Vec<usize>,
    // Retain only the display rows needed for demand checks and analysis counts.
    demand_mw: Vec<(usize, f64)>,
    n_analysis_branch: usize,
    network_json: DisplayJson,
    solution_json: DisplayJson,
    saved_case: SavedCase,
}

#[derive(Clone, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
struct SavedCase {
    base_input: String,
    input: String,
    solution: String,
    view: tellegen::SolveOutput,
    display_solution: SolutionPayload,
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct CaseSummary {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub distribution: Option<distribution::Metadata>,
    pub model: CaseModel,
    pub unavailable_reason: Option<String>,
    pub id: String,
    pub name: String,
    /// Canonical typed PowerIO row counts.
    pub n_bus: usize,
    pub n_branch: usize,
    /// Rendered analysis counts after three-winding star lowering.
    pub n_analysis_bus: usize,
    pub n_analysis_branch: usize,
    pub n_gen: usize,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum CaseModel {
    Balanced,
    Multiconductor,
}

#[derive(Clone, Debug, Serialize)]
pub struct UnavailableCase {
    pub model: CaseModel,
    pub id: String,
    pub name: String,
    pub reason: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct HealthPayload {
    pub unavailable: Vec<UnavailableCase>,
    pub status: &'static str,
    pub cases: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct NetworkPayload {
    pub equipment: tellegen::equipment::Equipment,
    pub model_details: Option<tellegen::preparation::ModelDetails>,
    pub id: String,
    pub name: String,
    pub base_mva: f64,
    pub synthetic_coords: bool,
    pub buses: Vec<NetworkBus>,
    pub branches: Vec<NetworkBranch>,
    /// Substations for transmission diagrams; `NetworkBus::substation` indexes this list.
    pub substations: Vec<Substation>,
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct NetworkBus {
    pub id: usize,
    /// UID returned by the source network for this bus.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uid: Option<String>,
    pub name: Option<String>,
    pub area: usize,
    pub zone: usize,
    pub lon: f64,
    pub lat: f64,
    /// Geographic position before colocated map markers are separated.
    pub source_position: Option<[f64; 2]>,
    pub demand_mw: f64,
    pub gen_mw: f64,
    /// Nominal voltage in kV (0 when the source gives none).
    pub base_kv: f64,
    /// Source operating voltage bounds, per unit; absent for lowered display rows.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vmin_pu: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vmax_pu: Option<f64>,
    /// Index into `NetworkPayload::substations`.
    pub substation: u32,
    /// False for a display-only bus synthesized by analysis lowering.
    pub editable: bool,
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct NetworkBranch {
    pub id: usize,
    /// UID returned by the source network for this branch.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uid: Option<String>,
    pub from: usize,
    pub to: usize,
    pub rate_mw: f64,
    pub status: u8,
    /// Joins two voltage levels (see `tellegen::substations::is_transformer`).
    pub transformer: bool,
    /// False for a display-only branch synthesized by analysis lowering.
    pub editable: bool,
    pub path: Vec<[f64; 2]>,
}

/// The served DC value shapes (the HTTP JSON format). The engine returns the
/// common `BusScalar` / `BranchFlow` / `GenDispatch`; the server maps
/// those to the DC-specific field names the frontend reads.
#[derive(Clone, Copy, Debug, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct PriceValue {
    pub bus: usize,
    pub value: f64,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct FlowValue {
    pub branch: usize,
    pub mw: f64,
    pub loading: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub loading_info: Option<tellegen::BranchLoading>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub qf: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pt: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub qt: Option<f64>,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct DispatchValue {
    pub gen: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bus: Option<usize>,
    pub mw: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mvar: Option<f64>,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ScalarValue {
    pub bus: usize,
    pub value: f64,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct SensitivityValue {
    pub bus: usize,
    pub value: f64,
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct SolutionPayload {
    pub formulation: tellegen::Problem,
    pub status: tellegen::SolveStatus,
    pub objective: f64,
    /// `cost` when the solved OPF minimized the case's generator cost,
    /// `feasibility` when the case declares none (`objective` is then zero
    /// and `prices` is empty).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub objective_kind: Option<tellegen::ObjectiveKind>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub initialization: Option<tellegen::AcPfInitialization>,
    pub prices: Vec<PriceValue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vm: Option<Vec<ScalarValue>>,
    pub va: Vec<ScalarValue>,
    pub w: Vec<ScalarValue>,
    pub flows: Vec<FlowValue>,
    pub dispatch: Vec<DispatchValue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub constraints: Option<Vec<tellegen::ConstraintResult>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub branch_constraints: Option<Vec<tellegen::BranchConstraintResult>>,
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct SensitivityPayload {
    pub case: String,
    pub operand: &'static str,
    pub parameter: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bus: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub branch: Option<usize>,
    pub units: String,
    pub values: Vec<SensitivityValue>,
}

#[derive(Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
struct StreamSolution<'a> {
    case: &'a str,
    solve_ms: f64,
    #[serde(flatten)]
    solution: &'a SolutionPayload,
    iterations: &'a [tellegen::SolveIteration],
}

/// A stopped AC OPF stream includes the last iterate when one was available.
#[derive(Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(not(feature = "acopf"), allow(dead_code))]
struct StreamStopped<'a> {
    case: &'a str,
    solve_ms: f64,
    reason: tellegen::StopReason,
    /// Interior point iterations across every attempt.
    iterations: usize,
    /// Largest physical residual. Powers use per unit and angles use radians.
    max_violation: Option<f64>,
    /// Independent primal checks on the last point, when available.
    feasible: Option<bool>,
    /// The stop in words.
    message: String,
    point: Option<tellegen::StoppedPoint>,
}

/// The serialized HTTP result records, also consumed by browser validation.
#[cfg(feature = "schema")]
pub fn http_result_schema() -> serde_json::Value {
    #[derive(schemars::JsonSchema)]
    #[allow(dead_code)]
    struct HttpResults {
        http_cases: Vec<CaseSummary>,
        http_network: NetworkOutput<'static>,
        http_compute: ComputeStatus,
        http_solution: SolutionPayload,
        http_stream_solution: StreamSolution<'static>,
        http_stream_progress: tellegen::SolveEvent,
        http_stream_stopped: StreamStopped<'static>,
        http_sensitivity: SensitivityPayload,
        http_saved_case: SavedCase,
    }
    serde_json::to_value(
        schemars::generate::SchemaSettings::default()
            .for_serialize()
            .into_generator()
            .into_root_schema_for::<HttpResults>(),
    )
    .expect("HTTP result schema")
}

#[derive(Debug, Deserialize)]
struct DemandQuery {
    d: Option<String>,
}

/// The solve stream's query: the demand edits and sensitivity column of
/// [`DemandQuery`], the formulation (`dcopf` by default, or `acopf` in a build
/// with the `acopf` feature) and, for AC OPF, a time limit in seconds that the
/// server caps at its maximum.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SolveQuery {
    d: Option<String>,
    sens: Option<usize>,
    formulation: Option<tellegen::Problem>,
    #[serde(rename = "solver.time_limit_s")]
    time_limit_s: Option<f64>,
}

#[derive(Debug, Serialize)]
struct ErrorPayload {
    error: String,
}

#[derive(Debug)]
struct ApiError {
    status: StatusCode,
    message: String,
}

impl ApiError {
    fn not_found(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::NOT_FOUND,
            message: message.into(),
        }
    }

    fn internal(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            message: message.into(),
        }
    }

    fn bad_request(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            message: message.into(),
        }
    }

    fn service_unavailable(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::SERVICE_UNAVAILABLE,
            message: message.into(),
        }
    }

    fn too_many_requests(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::TOO_MANY_REQUESTS,
            message: message.into(),
        }
    }

    fn forbidden(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::FORBIDDEN,
            message: message.into(),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (
            self.status,
            Json(ErrorPayload {
                error: self.message,
            }),
        )
            .into_response()
    }
}

type ApiResult<T> = Result<T, ApiError>;

impl AppState {
    pub fn load_from_env() -> Result<Self, String> {
        Ok(Self::load(data_dir(), allow_fallback())?.with_compute(server_compute_enabled()))
    }

    pub fn load(data_dir: PathBuf, allow_fallback: bool) -> Result<Self, String> {
        let (distribution_cases, distribution_unavailable) = distribution::load(&data_dir)?;
        let staged_specs: Vec<_> = CASE_SPECS
            .iter()
            .copied()
            .filter(|spec| staged(&data_dir, spec))
            .collect();
        let mut cases = BTreeMap::new();

        let mut unavailable = Vec::new();
        if !staged_specs.is_empty() {
            for spec in CASE_SPECS {
                let result = if staged(&data_dir, spec) {
                    build_staged_entry(&data_dir, *spec)
                } else {
                    Err("Case data is not staged on the server".into())
                };
                match result {
                    Ok(entry) => {
                        cases.insert(entry.id.clone(), Arc::new(entry));
                    }
                    Err(reason) => {
                        tracing::error!(case = spec.id, %reason, "case unavailable");
                        unavailable.push(UnavailableCase {
                            model: CaseModel::Balanced,
                            id: spec.id.into(),
                            name: spec.name.into(),
                            reason,
                        });
                    }
                }
            }
        } else if distribution_cases.is_empty()
            && distribution_unavailable.is_empty()
            && allow_fallback
        {
            tracing::warn!(
                data_dir = %data_dir.display(),
                "no staged case data; serving embedded pglib fallback cases"
            );
            for spec in FALLBACK_SPECS {
                let entry = build_fallback_entry(spec)?;
                cases.insert(entry.id.clone(), Arc::new(entry));
            }
        } else if distribution_cases.is_empty() && distribution_unavailable.is_empty() {
            return Err(format!(
                "no staged case data under {}. Run scripts/stage-data.sh or set TELLEGEN_ALLOW_FALLBACK=1 for the pglib dev fallback.",
                data_dir.display()
            ));
        }

        unavailable.extend(distribution_unavailable);
        if cases.is_empty() && distribution_cases.is_empty() {
            return Err(format!("no cases loaded from {}", data_dir.display()));
        }
        Ok(Self {
            cases: Arc::new(cases),
            distribution_cases: Arc::new(distribution_cases),
            unavailable: Arc::new(unavailable),
            solver_permits: Arc::new(Semaphore::new(solver_concurrency())),
            solver_timeout: solver_timeout(),
            max_time_limit: max_time_limit(),
            expensive_rate_limits: rate_limit_config(),
            expensive_requests: Arc::new(Mutex::new(HashMap::new())),
            compute_enabled: false,
        })
    }

    /// Enable or disable the compute endpoints; `load` defaults to disabled.
    pub fn with_compute(mut self, enabled: bool) -> Self {
        self.compute_enabled = enabled;
        self
    }

    fn case(&self, id: &str) -> ApiResult<Arc<CaseEntry>> {
        if self.distribution_cases.contains_key(id) {
            return Err(ApiError::bad_request("distribution cases expose /case; use the browser distribution viewer and AC power flow"));
        }
        self.cases
            .get(id)
            .cloned()
            .ok_or_else(|| ApiError::not_found(format!("unknown case {id}")))
    }

    fn case_ids(&self) -> Vec<String> {
        let mut ids: Vec<_> = self
            .cases
            .keys()
            .chain(self.distribution_cases.keys())
            .cloned()
            .collect();
        ids.sort();
        ids
    }

    fn check_expensive_rate_limit(
        &self,
        endpoint: ExpensiveEndpoint,
        client: &str,
    ) -> ApiResult<()> {
        let limit = endpoint.limit(self.expensive_rate_limits);
        if limit.events == 0 {
            return Ok(());
        }

        let now = Instant::now();
        let key = format!("{}:{client}", endpoint.name());
        let mut buckets = self
            .expensive_requests
            .lock()
            .map_err(|_| ApiError::internal("rate limiter unavailable"))?;
        {
            let bucket = buckets.entry(key).or_default();
            prune_rate_bucket(bucket, now, limit.window);
            if bucket.len() >= limit.events {
                return Err(ApiError::too_many_requests(format!(
                    "{} rate limit exceeded",
                    endpoint.name()
                )));
            }
            bucket.push_back(now);
        }

        if buckets.len() > RATE_LIMIT_BUCKET_CAP {
            buckets.retain(|_, bucket| {
                prune_rate_bucket(bucket, now, limit.window);
                !bucket.is_empty()
            });
        }
        Ok(())
    }
}

pub async fn run_from_env() -> Result<(), Box<dyn std::error::Error>> {
    init_tracing();
    let state = Arc::new(AppState::load_from_env()?);
    let frontend = frontend_build_dir();
    let app = router(state, frontend);
    let addr: SocketAddr = format!(
        "{}:{}",
        env::var("TELLEGEN_HOST").unwrap_or_else(|_| "0.0.0.0".into()),
        env::var("TELLEGEN_PORT")
            .ok()
            .and_then(|s| s.parse::<u16>().ok())
            .unwrap_or(DEFAULT_PORT)
    )
    .parse()?;
    let listener = tokio::net::TcpListener::bind(addr).await?;
    tracing::info!(%addr, "tellegen Rust server listening");
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await?;
    Ok(())
}

pub fn router(state: Arc<AppState>, frontend_build: Option<PathBuf>) -> Router {
    // Register every endpoint that runs the solver on this router so
    // require_compute checks the server setting for all of them.
    let compute_routes = Router::new()
        .route(
            "/api/cases/{id}/sensitivity/lmp/d/{bus}",
            get(sensitivity_demand),
        )
        .route(
            "/api/cases/{id}/sensitivity/lmp/fmax/{branch}",
            get(sensitivity_line_limit),
        )
        .route("/api/cases/{id}/solve", get(solve_stream))
        .route(
            "/api/calculate",
            post(settings::calculate).layer(axum::extract::DefaultBodyLimit::max(
                settings::CALCULATE_BODY_LIMIT,
            )),
        )
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            require_compute,
        ));

    let app = Router::new()
        .route("/api/health", get(health))
        .route("/api/settings", get(settings::describe))
        .route("/api/settings/resolve", post(settings::resolve))
        .route("/api/compute", get(compute_status))
        .route("/api/cases", get(cases))
        .route("/api/cases/{id}/case", get(case_module_json))
        .route("/api/cases/{id}/network", get(network))
        .route("/api/cases/{id}/solution", get(solution))
        .route("/api/cases/{id}/snapshot", get(saved_case))
        .merge(compute_routes)
        .route("/api/{*path}", any(api_not_found))
        .layer(TraceLayer::new_for_http())
        .with_state(state);

    let app = if let Some(dir) = frontend_build.filter(|dir| dir.is_dir()) {
        let index = dir.join("index.html");
        let fallback = if dir.join("200.html").is_file() {
            dir.join("200.html")
        } else {
            index
        };
        app.fallback_service(
            ServeDir::new(dir)
                .append_index_html_on_directories(true)
                .precompressed_br()
                .precompressed_gzip()
                .fallback(
                    ServeFile::new(fallback)
                        .precompressed_br()
                        .precompressed_gzip(),
                ),
        )
    } else {
        app
    };

    // Response headers the built page cannot set for itself. SvelteKit puts the
    // Content-Security-Policy in a `<meta>` tag, and a browser ignores
    // `frame-ancestors` there, so X-Frame-Options carries the clickjacking
    // defence. HSTS belongs to whatever terminates TLS, not here.
    //
    // These come last: `Router::layer` wraps only what is registered before it,
    // so a fallback attached afterwards would answer without them.
    app.layer(SetResponseHeaderLayer::overriding(
        http::header::X_FRAME_OPTIONS,
        HeaderValue::from_static("DENY"),
    ))
    .layer(SetResponseHeaderLayer::overriding(
        http::header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    ))
    .layer(SetResponseHeaderLayer::overriding(
        http::header::REFERRER_POLICY,
        HeaderValue::from_static("strict-origin-when-cross-origin"),
    ))
    .layer(SetResponseHeaderLayer::overriding(
        HeaderName::from_static("permissions-policy"),
        HeaderValue::from_static("geolocation=(), camera=(), microphone=(), payment=()"),
    ))
}

/// Return HTTP 403 if `TELLEGEN_SERVER_COMPUTE` disables on-demand calculations.
async fn require_compute(State(state): State<Arc<AppState>>, req: Request, next: Next) -> Response {
    if state.compute_enabled {
        next.run(req).await
    } else {
        ApiError::forbidden("server compute is disabled").into_response()
    }
}

/// Whether the compute endpoints are enabled, so the frontend can pick honest
/// copy (and skip doomed requests) instead of inferring it from a 403.
#[derive(Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
struct ComputeStatus {
    enabled: bool,
}

async fn compute_status(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    Json(ComputeStatus {
        enabled: state.compute_enabled,
    })
}

async fn health(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let ids = state.case_ids();
    let degraded = ids.is_empty() || !state.unavailable.is_empty();
    let status = if degraded {
        StatusCode::SERVICE_UNAVAILABLE
    } else {
        StatusCode::OK
    };
    (
        status,
        Json(HealthPayload {
            status: if degraded { "degraded" } else { "ok" },
            unavailable: state.unavailable.as_ref().clone(),
            cases: ids,
        }),
    )
}

async fn cases(State(state): State<Arc<AppState>>) -> Json<Vec<CaseSummary>> {
    Json(
        state
            .cases
            .values()
            .map(|entry| CaseSummary {
                distribution: None,
                model: CaseModel::Balanced,
                unavailable_reason: None,
                id: entry.id.clone(),
                name: entry.name.clone(),
                n_bus: entry.network.buses().len(),
                n_branch: entry.network.branches().len(),
                n_analysis_bus: entry.demand_mw.len(),
                n_analysis_branch: entry.n_analysis_branch,
                n_gen: entry
                    .network
                    .generators()
                    .iter()
                    .filter(|gen| gen.in_service)
                    .count(),
            })
            .chain(
                state
                    .distribution_cases
                    .values()
                    .map(|case| case.summary.clone()),
            )
            .chain(state.unavailable.iter().map(|case| CaseSummary {
                distribution: None,
                model: case.model,
                id: case.id.clone(),
                name: case.name.clone(),
                unavailable_reason: Some(case.reason.clone()),
                n_bus: 0,
                n_branch: 0,
                n_analysis_bus: 0,
                n_analysis_branch: 0,
                n_gen: 0,
            }))
            .collect(),
    )
}

async fn saved_case(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    Ok(snapshot::response(&state.case(&id)?.saved_case, &headers))
}

async fn case_module_json(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let (module, routes_gzip) = if let Some(entry) = state.distribution_cases.get(&id) {
        (entry.module.clone(), None)
    } else {
        let entry = state.case(&id)?;
        (entry.module.clone(), entry.routes_gzip.clone())
    };
    let json = "application/json";
    let vary = if routes_gzip.is_some() {
        "accept, accept-encoding"
    } else {
        "accept-encoding"
    };
    Ok(if accepts_gzip(&headers) {
        let (kind, body) = match routes_gzip {
            Some((profile, compact)) if routes::accepted(&headers, profile) => (profile, compact),
            _ => (json, module.gzip),
        };
        (
            [
                (CONTENT_TYPE, kind),
                (http::header::CONTENT_ENCODING, "gzip"),
                (http::header::VARY, vary),
            ],
            body,
        )
            .into_response()
    } else {
        (
            [(CONTENT_TYPE, json), (http::header::VARY, vary)],
            module.json,
        )
            .into_response()
    })
}

async fn network(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    Ok(state.case(&id)?.network_json.response(&headers))
}

// Keep the public NetworkPayload constructor compatible while extending its JSON equipment.
#[derive(Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
struct NetworkOutput<'a> {
    equipment: &'a tellegen::equipment::EquipmentOutput,
    model_details: &'a Option<tellegen::preparation::ModelDetails>,
    id: &'a str,
    name: &'a str,
    base_mva: f64,
    synthetic_coords: bool,
    buses: &'a [NetworkBus],
    branches: &'a [NetworkBranch],
    substations: &'a [Substation],
}

fn network_output(
    view: &NetworkPayload,
    network: &BalancedNetwork,
) -> Result<serde_json::Value, serde_json::Error> {
    let equipment = tellegen::equipment::EquipmentOutput {
        equipment: view.equipment.clone(),
        node_breaker: tellegen::equipment::node_breaker::project(network),
    };
    serde_json::to_value(NetworkOutput {
        equipment: &equipment,
        model_details: &view.model_details,
        id: &view.id,
        name: &view.name,
        base_mva: view.base_mva,
        synthetic_coords: view.synthetic_coords,
        buses: &view.buses,
        branches: &view.branches,
        substations: &view.substations,
    })
}

async fn solution(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    Ok(state.case(&id)?.solution_json.response(&headers))
}

async fn api_not_found() -> ApiError {
    ApiError::not_found("unknown API route")
}

#[derive(Clone, Copy)]
enum SensitivityTarget {
    Demand { bus: usize },
    LineLimit { branch: usize },
}

async fn sensitivity_demand(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    connect_info: ConnectInfo<SocketAddr>,
    AxumPath((id, bus)): AxumPath<(String, usize)>,
    Query(query): Query<DemandQuery>,
) -> ApiResult<Json<SensitivityPayload>> {
    sensitivity(
        state,
        headers,
        connect_info,
        id,
        SensitivityTarget::Demand { bus },
        query,
    )
    .await
}

async fn sensitivity_line_limit(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    connect_info: ConnectInfo<SocketAddr>,
    AxumPath((id, branch)): AxumPath<(String, usize)>,
    Query(query): Query<DemandQuery>,
) -> ApiResult<Json<SensitivityPayload>> {
    sensitivity(
        state,
        headers,
        connect_info,
        id,
        SensitivityTarget::LineLimit { branch },
        query,
    )
    .await
}

async fn sensitivity(
    state: Arc<AppState>,
    headers: HeaderMap,
    connect_info: ConnectInfo<SocketAddr>,
    id: String,
    target: SensitivityTarget,
    query: DemandQuery,
) -> ApiResult<Json<SensitivityPayload>> {
    let client = expensive_client_key(&headers, &connect_info);
    state.check_expensive_rate_limit(ExpensiveEndpoint::Sensitivity, &client)?;
    let entry = state.case(&id)?;
    match target {
        SensitivityTarget::Demand { bus } => {
            if !entry.network.buses().iter().any(|b| b.id.0 == bus) {
                return Err(ApiError::not_found(format!("unknown bus {bus}")));
            }
        }
        SensitivityTarget::LineLimit { branch } => {
            if !entry.dc_branch_ids.contains(&branch) {
                return Err(ApiError::not_found(format!("unknown branch {branch}")));
            }
        }
    }
    #[cfg(not(feature = "sensitivity"))]
    {
        let _ = query;
        return Err(ApiError::service_unavailable("sensitivity disabled"));
    }
    #[cfg(feature = "sensitivity")]
    {
        let deltas = parse_deltas(query.d.as_deref())?;
        validate_deltas(&entry, &deltas)?;
        let request = build_request(&entry, deltas, Some(target));
        let id_for_task = entry.id.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let output = run_solve_limited(state, entry, request, cancel).await?;
        let Some(m) = output.sensitivities.first() else {
            return Err(ApiError::not_found("unknown sensitivity target"));
        };
        Ok(Json(sensitivity_payload(&id_for_task, m)))
    }
}

async fn solve_stream(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    connect_info: ConnectInfo<SocketAddr>,
    AxumPath(id): AxumPath<String>,
    query: Result<Query<SolveQuery>, axum::extract::rejection::QueryRejection>,
) -> ApiResult<Sse<ReceiverStream<Result<Event, Infallible>>>> {
    let client = expensive_client_key(&headers, &connect_info);
    state.check_expensive_rate_limit(ExpensiveEndpoint::Solve, &client)?;
    let Query(query) = query.map_err(|error| ApiError::bad_request(error.body_text()))?;
    let entry = state.case(&id)?;
    match query.formulation.unwrap_or_default() {
        tellegen::Problem::DcOpf => {}
        tellegen::Problem::Acopf => {
            if query.sens.is_some() {
                return Err(ApiError::bad_request(
                    "the AC OPF stream computes no sensitivities",
                ));
            }
            if query.d.is_some() {
                return Err(ApiError::bad_request(
                    "the AC OPF stream requires an unedited case without d",
                ));
            }
            let time_limit = stream_time_limit(query.time_limit_s, state.max_time_limit)?;
            return ac_opf_stream(state, entry, time_limit);
        }
        other => {
            return Err(ApiError::bad_request(format!(
                "the solve stream runs dcopf or acopf, not {}",
                problem_name(other)
            )));
        }
    }
    if query.time_limit_s.is_some() {
        return Err(ApiError::bad_request(
            "solver.time_limit_s applies to formulation=acopf",
        ));
    }
    if let Some(bus) = query.sens {
        if !entry.network.buses().iter().any(|b| b.id.0 == bus) {
            return Err(ApiError::not_found(format!("unknown bus {bus}")));
        }
    }
    #[cfg(not(feature = "sensitivity"))]
    if query.sens.is_some() {
        return Err(ApiError::service_unavailable("sensitivity disabled"));
    }

    let deltas = parse_deltas(query.d.as_deref())?;
    validate_deltas(&entry, &deltas)?;
    let request = build_request(
        &entry,
        deltas,
        query.sens.map(|bus| SensitivityTarget::Demand { bus }),
    );
    let (tx, rx) = mpsc::channel(8);
    let id_for_task = entry.id.clone();
    tokio::spawn(async move {
        send_event(
            &tx,
            "status",
            &serde_json::json!({ "phase": "solving", "case": id_for_task.as_str() }),
        )
        .await;
        let start = Instant::now();
        let cancel = Arc::new(AtomicBool::new(false));
        let objective_kind = tellegen::ObjectiveKind::declared(entry.dc_instance.objective());
        let result = tokio::select! {
            biased;
            // Client hung up: cancel the in-flight solve and drop the stream so
            // its solver permit is released instead of pinned to convergence.
            _ = tx.closed() => {
                cancel.store(true, Ordering::Relaxed);
                return;
            }
            r = run_solve_limited(state, entry, request, cancel.clone()) => r,
        };
        match result {
            Ok(output) => {
                send_solution(&tx, &id_for_task, start, &output, objective_kind).await;
                #[cfg(feature = "sensitivity")]
                if let Some(m) = output.sensitivities.first() {
                    send_event(&tx, "sensitivity", &sensitivity_payload(&id_for_task, m)).await;
                }
                send_event(&tx, "done", &serde_json::json!({ "ok": true })).await;
            }
            Err(error) => {
                send_event(&tx, "fail", &serde_json::json!({ "error": error.message })).await;
            }
        }
    });
    Ok(Sse::new(ReceiverStream::new(rx)))
}

/// The formulation's wire name.
fn problem_name(problem: tellegen::Problem) -> String {
    serde_json::to_value(problem)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_else(|| format!("{problem:?}"))
}

/// An AC OPF stream's time limit: the request's, capped at the server's
/// maximum, or the maximum when the request names none.
fn stream_time_limit(requested: Option<f64>, max: Duration) -> ApiResult<Duration> {
    let settings = tellegen::SolverSettings {
        time_limit_s: requested,
        ..Default::default()
    };
    settings.validate().map_err(ApiError::bad_request)?;
    if requested.is_some_and(|seconds| seconds < 1e-9) {
        return Err(ApiError::bad_request(
            "time_limit_s must be at least one nanosecond",
        ));
    }
    Ok(match requested {
        Some(seconds) if seconds < max.as_secs_f64() => Duration::from_secs_f64(seconds),
        _ => max,
    })
}

async fn send_solution(
    tx: &mpsc::Sender<Result<Event, Infallible>>,
    case: &str,
    start: Instant,
    output: &SolveResponse,
    objective_kind: Option<tellegen::ObjectiveKind>,
) {
    let solution = solution_payload(output, objective_kind);
    let iterations = match &output.iterations {
        Some(Iterations::Ipm(trace)) => trace.as_slice(),
        _ => &[][..],
    };
    send_event(
        tx,
        "solution",
        &StreamSolution {
            case,
            solve_ms: elapsed_ms(start),
            solution: &solution,
            iterations,
        },
    )
    .await;
}

/// Milliseconds since `start`, to a tenth.
fn elapsed_ms(start: Instant) -> f64 {
    (start.elapsed().as_secs_f64() * 10_000.0).round() / 10.0
}

#[cfg(not(feature = "acopf"))]
fn ac_opf_stream(
    _state: Arc<AppState>,
    _entry: Arc<CaseEntry>,
    _time_limit: Duration,
) -> ApiResult<Sse<ReceiverStream<Result<Event, Infallible>>>> {
    Err(ApiError::service_unavailable(
        "AC OPF is not built into this server (the acopf feature)",
    ))
}

/// Stream an AC OPF solve: `status`, a `progress` event per solver event
/// (phase changes, and iterations at most ten times a second), then either
/// `solution` or `stopped`, and `done`; `fail` on an error. The solve stops at
/// `time_limit` (reported as `stopped`) or when the client hangs up.
#[cfg(feature = "acopf")]
fn ac_opf_stream(
    state: Arc<AppState>,
    entry: Arc<CaseEntry>,
    time_limit: Duration,
) -> ApiResult<Sse<ReceiverStream<Result<Event, Infallible>>>> {
    let mut request = build_request(&entry, HashMap::new(), None);
    request.formulation = tellegen::Problem::Acopf;
    let mut request = tellegen::ControlledRequest::from(request);
    request.solver = Some(tellegen::SolverSettings {
        time_limit_s: Some(time_limit.as_secs_f64()),
        ..Default::default()
    });
    // Progress is lossy: an event that finds the channel full is dropped
    // rather than holding up the solver thread.
    let (tx, rx) = mpsc::channel(32);
    tokio::spawn(async move {
        let case = entry.id.clone();
        send_event(
            &tx,
            "status",
            &serde_json::json!({
                "phase": "solving",
                "case": case.as_str(),
                "formulation": "acopf",
                "time_limit_s": time_limit.as_secs_f64(),
            }),
        )
        .await;
        let start = Instant::now();
        let cancel = Arc::new(AtomicBool::new(false));
        let result = tokio::select! {
            biased;
            _ = tx.closed() => {
                cancel.store(true, Ordering::Relaxed);
                return;
            }
            r = run_ac_opf_limited(state, entry, request, time_limit, cancel.clone(), tx.clone()) => r,
        };
        send_ac_opf_outcome(&tx, &case, start, result).await;
    });
    Ok(Sse::new(ReceiverStream::new(rx)))
}

/// Send the events that end an AC OPF stream: `solution` or `stopped`, then
/// `done`; or `fail`.
#[cfg(feature = "acopf")]
async fn send_ac_opf_outcome(
    tx: &mpsc::Sender<Result<Event, Infallible>>,
    case: &str,
    start: Instant,
    result: ApiResult<tellegen::SolveOutcome>,
) {
    match result {
        Ok(tellegen::SolveOutcome::Solved(output)) => {
            send_solution(tx, case, start, &output.response, output.objective_kind).await;
            send_event(tx, "done", &serde_json::json!({ "ok": true })).await;
        }
        Ok(tellegen::SolveOutcome::Stopped(stopped)) => {
            send_event(
                tx,
                "stopped",
                &StreamStopped {
                    case,
                    solve_ms: elapsed_ms(start),
                    reason: stopped.reason,
                    iterations: stopped.iterations,
                    max_violation: stopped.max_violation,
                    feasible: stopped.feasible,
                    message: stopped.to_error().message,
                    point: stopped.response,
                },
            )
            .await;
            send_event(tx, "done", &serde_json::json!({ "ok": false })).await;
        }
        Ok(_) => {
            send_event(
                tx,
                "fail",
                &serde_json::json!({ "error": "the engine returned an unknown outcome" }),
            )
            .await;
        }
        Err(error) => {
            send_event(tx, "fail", &serde_json::json!({ "error": error.message })).await;
        }
    }
}

/// Run one AC OPF solve under the solver permits: the wait for a permit is
/// bounded by the solver timeout, the solve by its own time limit (which it
/// reports as a stop), and a solve that has not stopped `ACOPF_STOP_GRACE`
/// after that limit is abandoned with its cancel flag set.
#[cfg(feature = "acopf")]
async fn run_ac_opf_limited(
    state: Arc<AppState>,
    entry: Arc<CaseEntry>,
    request: tellegen::ControlledRequest,
    time_limit: Duration,
    cancel: Arc<AtomicBool>,
    progress: mpsc::Sender<Result<Event, Infallible>>,
) -> ApiResult<tellegen::SolveOutcome> {
    let permit = tokio::time::timeout(
        state.solver_timeout,
        state.solver_permits.clone().acquire_owned(),
    )
    .await
    .map_err(|_| ApiError::service_unavailable("solve timed out waiting for a solver"))?
    .map_err(|_| ApiError::service_unavailable("solver unavailable"))?;
    let control = tellegen::SolveControl::new()
        .with_stop(cancel.clone())
        .with_observer(move |event| progress_flow(&progress, event));
    let solve = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let instance = powerio::AcOpfInstance::from_network(entry.network.clone())
            .map_err(|e| format!("AC OPF instance: {e}"))?;
        tellegen::solve_ac_opf_instance_controlled(&instance, &request, control)
            .map_err(String::from)
    });
    match tokio::time::timeout(time_limit + ACOPF_STOP_GRACE, solve).await {
        Ok(joined) => joined
            .map_err(|e| ApiError::internal(format!("solve task failed: {e}")))?
            .map_err(ApiError::internal),
        Err(_) => {
            cancel.store(true, Ordering::Relaxed);
            Err(ApiError::service_unavailable("solve timed out"))
        }
    }
}

/// Forward a solver event as an SSE `progress` event; stop the solve once
/// the client has gone.
#[cfg(feature = "acopf")]
fn progress_flow(
    tx: &mpsc::Sender<Result<Event, Infallible>>,
    event: &tellegen::SolveEvent,
) -> tellegen::Flow {
    let Ok(data) = serde_json::to_string(event) else {
        return tellegen::Flow::Continue;
    };
    match tx.try_send(Ok(Event::default().event("progress").data(data))) {
        Err(mpsc::error::TrySendError::Closed(_)) => tellegen::Flow::Stop,
        _ => tellegen::Flow::Continue,
    }
}

/// Build a DC OPF [`SolveRequest`] for the cached case: the operating-point demand
/// deltas, plus a single Price sensitivity column when a target is given.
fn build_request(
    entry: &CaseEntry,
    deltas: HashMap<usize, f64>,
    target: Option<SensitivityTarget>,
) -> SolveRequest {
    let mut request = SolveRequest::default();
    request.edits.deltas = deltas
        .into_iter()
        .map(|(bus, mw)| ((bus as i64).into(), mw))
        .collect();
    #[cfg(feature = "sensitivity")]
    if let Some((parameter, idx)) = target.and_then(|target| match target {
        SensitivityTarget::Demand { bus } => entry
            .dc_bus_ids
            .iter()
            .position(|&id| id == bus)
            .map(|idx| (Parameter::Demand(Power::Active), idx)),
        SensitivityTarget::LineLimit { branch } => entry
            .dc_branch_ids
            .iter()
            .position(|id| *id == branch)
            .map(|idx| (Parameter::LineLimit, idx)),
    }) {
        request.sensitivities = vec![SensRequest {
            operand: Operand::Price(Power::Active),
            parameter,
            indices: Some(vec![idx]),
            mode: Mode::Auto,
        }];
    }
    #[cfg(not(feature = "sensitivity"))]
    let _ = (entry, target);
    request
}

async fn run_solve_limited(
    state: Arc<AppState>,
    entry: Arc<CaseEntry>,
    request: SolveRequest,
    cancel: Arc<AtomicBool>,
) -> ApiResult<SolveResponse> {
    let timeout = state.solver_timeout;
    let task_cancel = cancel.clone();
    // One deadline bounds the whole operation: the wait for a solver permit and
    // the solve itself. Acquiring inside the timeout means a saturated pool
    // returns "solve timed out" instead of queueing unbounded. On timeout we
    // flip the cancel flag so an in-flight solve stops at its next interior-point
    // iteration and releases its permit, instead of running to convergence for a
    // request that already gave up (the cancel is observed within one iteration,
    // sub-millisecond for the served cases).
    let result = tokio::time::timeout(timeout, async move {
        let permit = state
            .solver_permits
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| ApiError::service_unavailable("solver unavailable"))?;
        let instance = entry.dc_instance.clone();
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            solve_instance_cancellable(&instance, &request, Some(task_cancel))
        })
        .await
        .map_err(|e| ApiError::internal(format!("solve task failed: {e}")))?
        .map_err(ApiError::internal)
    })
    .await;
    match result {
        Ok(r) => r,
        Err(_) => {
            cancel.store(true, Ordering::Relaxed);
            Err(ApiError::service_unavailable("solve timed out"))
        }
    }
}

/// Parse case text in memory as a typed PowerIO module, forcing `format`.
/// Module records remain attached so `/case` can serve the same portable
/// source unit that supplied the runtime case.
fn parse_balanced(
    text: &str,
    name: &str,
    format: &str,
) -> Result<PioModule<BalancedNetwork>, String> {
    let source =
        powerio::Source::from_memory(name, text.as_bytes().to_vec()).map_err(|e| e.to_string())?;
    let options = powerio::ParseOptions::default()
        .format(format)
        .map_err(|e| e.to_string())?;
    let module = powerio::parse_with_options(source, &options).map_err(|e| e.to_string())?;
    tellegen::ir::balanced_module(module)
}

/// Read and parse one staged case file. Returns the network and the file's
/// text, which callers keep when the format retains data in source text
/// (PowerWorld aux substation coordinates).
fn parse_balanced_file(
    path: &Path,
    format: &str,
) -> Result<(PioModule<BalancedNetwork>, String), String> {
    let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let net = parse_balanced(&text, &path.to_string_lossy(), format)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    Ok((net, text))
}

fn build_staged_entry(data_dir: &Path, spec: CaseSpec) -> Result<CaseEntry, String> {
    let case_path = data_dir.join(spec.casefile);
    let (case_module, _) = parse_balanced_file(&case_path, "m")?;
    let case = case_module.value();
    let coords = match spec.coords {
        CoordSpec::Aux(auxfile) => {
            let aux_path = data_dir.join(auxfile);
            let (aux_module, aux_text) = parse_balanced_file(&aux_path, "aux")?;
            // The substation table rides in the aux text itself. PowerIO retains
            // the source on the module rather than the network value.
            complete_source_coords(case, aux_module.value(), Some(&aux_text), auxfile)?
        }
        CoordSpec::BusCsv(csvfile) => load_bus_csv_coords(&data_dir.join(csvfile), case)?,
    };
    let branch_paths = spec
        .branch_geo
        .and_then(|file| {
            let path = data_dir.join(file);
            path.is_file().then(|| load_branch_paths(&path))
        })
        .transpose()?;
    let mut located = case_module.into_value();
    retain_geometry(&mut located, &coords, branch_paths.as_ref(), false);
    let (prepared, details) =
        tellegen::preparation::prepare_costs(&located, spec.cost_preparation)?;
    build_entry(
        spec.id,
        spec.name,
        PioModule::new(prepared),
        coords,
        branch_paths,
        false,
        details,
    )
}

fn load_bus_csv_coords(path: &Path, case: &BalancedNetwork) -> Result<Coords, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut lines = text.lines();
    let header = lines
        .next()
        .ok_or_else(|| format!("{}: empty coordinate CSV", path.display()))?;
    let headers: Vec<_> = header.split(',').map(str::trim).collect();
    let col = |names: &[&str]| {
        names
            .iter()
            .find_map(|name| headers.iter().position(|h| h.eq_ignore_ascii_case(name)))
            .ok_or_else(|| {
                format!(
                    "{}: missing one of {} columns",
                    path.display(),
                    names.join(", ")
                )
            })
    };
    let bus_i = col(&["bus_i", "Bus_ID", "bus"])?;
    let lat_i = col(&["Lat", "lat", "latitude"])?;
    let lon_i = col(&["Lon", "lng", "lon", "longitude"])?;
    let needed = bus_i.max(lat_i).max(lon_i);
    let mut coords = Coords::new();
    for (idx, line) in lines.enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let row: Vec<_> = line.split(',').map(str::trim).collect();
        if row.len() <= needed {
            return Err(format!(
                "{}:{}: expected at least {} columns",
                path.display(),
                idx + 2,
                needed + 1
            ));
        }
        let bus = row[bus_i]
            .parse::<usize>()
            .map_err(|e| format!("{}:{}: bad bus_i: {e}", path.display(), idx + 2))?;
        let lat = row[lat_i]
            .parse::<f64>()
            .map_err(|e| format!("{}:{}: bad Lat: {e}", path.display(), idx + 2))?;
        let lon = row[lon_i]
            .parse::<f64>()
            .map_err(|e| format!("{}:{}: bad Lon: {e}", path.display(), idx + 2))?;
        if lat.is_finite() && lon.is_finite() {
            coords.insert(bus, (lon, lat));
        }
    }
    for bus in case.buses() {
        if !coords.contains_key(&bus.id.0) {
            return Err(format!(
                "{}: missing coordinates for bus {}",
                path.display(),
                bus.id.0
            ));
        }
    }
    Ok(coords)
}

/// Branch geometry with one stored copy per feature: `index` maps every id or
/// endpoint key onto the shared path, so a 10k-feature GeoJSON is held once
/// instead of once per key.
#[derive(Default)]
struct BranchPaths {
    paths: Vec<Vec<[f64; 2]>>,
    index: HashMap<BranchPathKey, usize>,
}

impl BranchPaths {
    fn insert(&mut self, keys: Vec<BranchPathKey>, path: Vec<[f64; 2]>) {
        if keys.is_empty() {
            return;
        }
        let slot = self.paths.len();
        for key in keys {
            self.index.insert(key, slot);
        }
        self.paths.push(path);
    }

    fn get(&self, key: &BranchPathKey) -> Option<&Vec<[f64; 2]>> {
        self.index.get(key).map(|&i| &self.paths[i])
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum BranchPathKey {
    Id(usize),
    Edge(usize, usize),
}

fn load_branch_paths(path: &Path) -> Result<BranchPaths, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    load_branch_paths_from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
}

fn load_branch_paths_from_str(text: &str) -> Result<BranchPaths, String> {
    let data: serde_json::Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let features = data
        .get("features")
        .and_then(|v| v.as_array())
        .ok_or_else(|| "expected GeoJSON FeatureCollection with features".to_string())?;
    let mut paths = BranchPaths::default();
    for feature in features {
        add_branch_feature_paths(feature, &mut paths);
    }
    Ok(paths)
}

fn add_branch_feature_paths(feature: &serde_json::Value, paths: &mut BranchPaths) {
    let Some(geometry) = feature.get("geometry").and_then(|v| v.as_object()) else {
        return;
    };
    if geometry.get("type").and_then(|v| v.as_str()) != Some("LineString") {
        return;
    }
    let path = coord_path(geometry.get("coordinates"));
    if path.len() < 2 {
        return;
    }
    let props = feature
        .get("properties")
        .and_then(|v| v.as_object())
        .or_else(|| feature.as_object());
    let Some(props) = props else {
        return;
    };
    // A bare `id` is not accepted as a branch number: RFC 7946 allows a
    // feature counter under that name, and matching it would silently assign
    // another line's geometry whenever the counter order differs from the
    // branch row order.
    let mut keys = Vec::new();
    if let Some(id) = find_json_number(props, &["branch", "branch_id", "branch number", "cats_id"])
    {
        keys.push(BranchPathKey::Id(id));
    }
    if let (Some(from), Some(to)) = (
        find_json_number(props, &["f_bus", "from", "from_bus"]),
        find_json_number(props, &["t_bus", "to", "to_bus"]),
    ) {
        keys.push(BranchPathKey::Edge(from, to));
    }
    paths.insert(keys, path);
}

fn coord_path(value: Option<&serde_json::Value>) -> Vec<[f64; 2]> {
    value
        .and_then(|v| v.as_array())
        .map(|coords| {
            coords
                .iter()
                .filter_map(|coord| {
                    let pair = coord.as_array()?;
                    let lon = pair.first()?.as_f64()?;
                    let lat = pair.get(1)?.as_f64()?;
                    valid_coord(lon, lat).then_some([lon, lat])
                })
                .collect()
        })
        .unwrap_or_default()
}

fn find_json_number(
    props: &serde_json::Map<String, serde_json::Value>,
    names: &[&str],
) -> Option<usize> {
    let wanted: HashSet<String> = names.iter().map(|name| normalize_key(name)).collect();
    props.iter().find_map(|(key, value)| {
        if !wanted.contains(&normalize_key(key)) {
            return None;
        }
        json_number(value)
    })
}

fn json_number(value: &serde_json::Value) -> Option<usize> {
    if let Some(n) = value.as_u64() {
        return usize::try_from(n).ok();
    }
    if let Some(n) = value.as_i64() {
        return usize::try_from(n).ok();
    }
    if let Some(s) = value.as_str() {
        let clean = s.trim().trim_matches(['"', '\'']);
        return clean.parse::<usize>().ok();
    }
    None
}

fn normalize_key(key: &str) -> String {
    key.chars()
        .filter(|ch| ch.is_ascii_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn valid_coord(lon: f64, lat: f64) -> bool {
    lon.is_finite() && lat.is_finite() && lon.abs() <= 180.0 && lat.abs() <= 90.0
}

fn build_fallback_entry(spec: &FallbackSpec) -> Result<CaseEntry, String> {
    let case_module = parse_balanced(spec.text, "<fallback>", "m")
        .map_err(|e| format!("{} fallback parse failed: {e}", spec.id))?;
    let coords = synthetic_layout(case_module.value(), spec.bbox);
    build_entry(spec.id, spec.name, case_module, coords, None, true, None)
}

fn retain_geometry(
    network: &mut BalancedNetwork,
    coords: &Coords,
    paths: Option<&BranchPaths>,
    synthetic: bool,
) {
    for bus in network.buses_mut() {
        if let Some(&(lon, lat)) = coords.get(&bus.id.0) {
            bus.location = Some(powerio::Location {
                x: lon,
                y: lat,
                kind: None,
            });
        }
    }
    if let Some(paths) = paths {
        for (i, branch) in network.branches_mut().iter_mut().enumerate() {
            if let Some(path) = paths
                .get(&BranchPathKey::Id(i + 1))
                .or_else(|| paths.get(&BranchPathKey::Edge(branch.from.0, branch.to.0)))
                .or_else(|| paths.get(&BranchPathKey::Edge(branch.to.0, branch.from.0)))
            {
                branch.route = Some(
                    path.iter()
                        .map(|&[x, y]| powerio::Location { x, y, kind: None })
                        .collect(),
                );
            }
        }
    }
    *network.geo_mut() = Some(powerio::GeoMeta {
        space: powerio::CoordinateSpace::Geographic { crs: None },
        kind: Some(if synthetic {
            powerio::CoordsKind::Synthetic
        } else {
            powerio::CoordsKind::Source
        }),
    });
}

/// Borrow the serialized payload without rounding numbers, reordering keys
/// or depending on the whitespace used by a particular PowerIO writer.
fn module_data<'a, T: Deserialize<'a>>(text: &'a str) -> Option<T> {
    #[derive(Deserialize)]
    struct Module<T> {
        value: Value<T>,
    }
    #[derive(Deserialize)]
    struct Value<T> {
        data: T,
    }
    Some(serde_json::from_str::<Module<T>>(text).ok()?.value.data)
}

fn build_entry(
    id: &str,
    name: &str,
    module: PioModule<BalancedNetwork>,
    coords: Coords,
    branch_paths: Option<BranchPaths>,
    synthetic_coords: bool,
    model_details: Option<tellegen::preparation::ModelDetails>,
) -> Result<CaseEntry, String> {
    let mut module = module;
    let network = module.value_mut();
    retain_geometry(network, &coords, branch_paths.as_ref(), synthetic_coords);
    let network = network.clone();
    let module_json =
        tellegen::ir::serialize_module(&module.map_value(powerio::PioValue::BalancedNetwork))?;
    let dc_instance =
        Arc::new(DcOpfInstance::from_network(network.clone()).map_err(|e| e.to_string())?);
    let study = tellegen::Study::new(&module_json, tellegen::Problem::DcOpf)?;
    let base = study.solution().clone();
    let objective_kind = study.objective_kind();
    let saved_case = SavedCase {
        base_input: module_json.clone(),
        input: study.save_instance_module()?,
        solution: study.save_solution_module()?,
        view: study.solution_output(),
        display_solution: solution_payload(&base, objective_kind),
    };
    let dc_bus_ids = base
        .va
        .as_deref()
        .unwrap_or_default()
        .iter()
        .map(|value| value.bus)
        .collect();
    let dc_branch_ids = base
        .flows
        .as_deref()
        .unwrap_or_default()
        .iter()
        .map(|value| value.branch)
        .collect();
    let mut view = network_payload(
        id,
        name,
        &network,
        &coords,
        branch_paths.as_ref(),
        synthetic_coords,
    )?;
    view.model_details = model_details;
    let network_json =
        DisplayJson::new(&network_output(&view, &network).map_err(|e| e.to_string())?)?;
    let module = ModulePayload::new(module_json)?;
    let routes_gzip = routes::gzip(&saved_case.base_input, &view.branches)
        .filter(|(_, body)| body.len() < module.gzip.len());
    Ok(CaseEntry {
        id: id.into(),
        name: name.into(),
        network,
        module,
        routes_gzip,
        dc_instance,
        dc_bus_ids,
        dc_branch_ids,
        demand_mw: view.buses.iter().map(|b| (b.id, b.demand_mw)).collect(),
        n_analysis_branch: view.branches.len(),
        network_json,
        solution_json: DisplayJson::new(&saved_case.display_solution)?,
        saved_case,
    })
}

fn network_payload(
    id: &str,
    name: &str,
    net: &BalancedNetwork,
    coords: &Coords,
    branch_paths: Option<&BranchPaths>,
    synthetic_coords: bool,
) -> Result<NetworkPayload, String> {
    let power_scale = if net.is_normalized() {
        net.check_base_mva().map_err(|error| error.to_string())?;
        net.base_mva()
    } else {
        1.0
    };
    let indexed = IndexedNetwork::new(net);
    let analysis = indexed.network();
    let editable_bus_ids: HashSet<usize> = net
        .buses()
        .iter()
        .filter(|bus| bus.kind != powerio::BusType::Isolated)
        .map(|bus| bus.id.0)
        .collect();
    // PowerIO's analysis predicate over the view's source branch rows: the
    // branches the preparation keeps are the editable ones.
    let editable_branch_rows: HashSet<usize> = (0..net.branches().len())
        .filter(|&row| indexed.is_analysis_branch(row))
        .collect();
    let mut display_coords = coords.clone();
    let stacks = if synthetic_coords {
        Vec::new()
    } else {
        spread_stacks(&mut display_coords)
    };
    let display_coords = lowered_coords(net, &display_coords);
    let grouping = group_for_display(analysis, &stacks, Some(&display_coords), synthetic_coords);
    let mut demand = BTreeMap::<usize, f64>::new();
    for load in analysis.loads().iter().filter(|load| load.in_service) {
        *demand.entry(load.bus.0).or_default() += load.p * power_scale;
    }
    let mut generation = BTreeMap::<usize, f64>::new();
    for gen in analysis.generators().iter().filter(|gen| gen.in_service) {
        *generation.entry(gen.bus.0).or_default() += gen.pmax * power_scale;
    }
    let buses = analysis
        .buses()
        .iter()
        .enumerate()
        .map(|(i, bus)| {
            let &(lon, lat) = display_coords
                .get(&bus.id.0)
                .ok_or_else(|| format!("{}: missing coordinates for bus {}", id, bus.id.0))?;
            Ok(NetworkBus {
                id: bus.id.0,
                uid: net.buses().get(i).and_then(|source| source.uid.clone()),
                name: bus.name.clone(),
                area: bus.area,
                zone: bus.zone,
                lon,
                lat,
                source_position: coords
                    .get(&bus.id.0)
                    .filter(|_| !synthetic_coords)
                    .map(|&(x, y)| [x, y]),
                demand_mw: demand.get(&bus.id.0).copied().unwrap_or(0.0),
                gen_mw: generation.get(&bus.id.0).copied().unwrap_or(0.0),
                base_kv: bus.base_kv,
                vmin_pu: (i < net.buses().len() && bus.vmin.is_finite()).then_some(bus.vmin),
                vmax_pu: (i < net.buses().len() && bus.vmax.is_finite()).then_some(bus.vmax),
                substation: grouping.bus_substation[i],
                editable: i < net.buses().len() && editable_bus_ids.contains(&bus.id.0),
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    let branches = analysis
        .branches()
        .iter()
        .enumerate()
        .map(|(i, br)| {
            let source_paths = branch_paths.filter(|_| i < net.branches().len());
            let &(from_lon, from_lat) = display_coords.get(&br.from.0).ok_or_else(|| {
                format!(
                    "{}: missing coordinates for branch from bus {}",
                    id, br.from.0
                )
            })?;
            let &(to_lon, to_lat) = display_coords.get(&br.to.0).ok_or_else(|| {
                format!("{}: missing coordinates for branch to bus {}", id, br.to.0)
            })?;
            Ok(NetworkBranch {
                id: i + 1,
                uid: net.branches().get(i).and_then(|source| source.uid.clone()),
                from: br.from.0,
                to: br.to.0,
                rate_mw: tellegen::ratings::rate_mw(br.rate_a, power_scale),
                status: br.in_service as u8,
                transformer: grouping.transformer[i],
                editable: editable_branch_rows.contains(&i),
                path: source_paths
                    .and_then(|paths| {
                        paths
                            .get(&BranchPathKey::Id(i + 1))
                            .or_else(|| paths.get(&BranchPathKey::Edge(br.from.0, br.to.0)))
                            .or_else(|| paths.get(&BranchPathKey::Edge(br.to.0, br.from.0)))
                    })
                    .cloned()
                    .unwrap_or_else(|| vec![[from_lon, from_lat], [to_lon, to_lat]]),
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(NetworkPayload {
        equipment: tellegen::equipment::project_with_analysis(net, analysis)?,
        model_details: None,
        id: id.into(),
        name: name.into(),
        base_mva: net.base_mva(),
        synthetic_coords,
        buses,
        branches,
        substations: grouping.substations,
    })
}

fn solution_payload(
    resp: &SolveResponse,
    objective_kind: Option<tellegen::ObjectiveKind>,
) -> SolutionPayload {
    SolutionPayload {
        formulation: resp.formulation,
        objective_kind,
        constraints: resp.constraints.clone(),
        branch_constraints: resp.branch_constraints.clone(),
        status: resp.status,
        initialization: resp.initialization,
        objective: resp.objective.unwrap_or(0.0),
        prices: resp
            .lmp
            .as_deref()
            .unwrap_or_default()
            .iter()
            .map(|s| PriceValue {
                bus: s.bus,
                value: s.value,
            })
            .collect(),
        vm: resp.vm.as_deref().map(|values| scalar_values(Some(values))),
        va: scalar_values(resp.va.as_deref()),
        w: scalar_values(resp.w.as_deref()),
        flows: resp
            .flows
            .as_deref()
            .unwrap_or_default()
            .iter()
            .map(|f| FlowValue {
                branch: f.branch,
                mw: f.pf,
                loading: f.loading,
                loading_info: f.loading_info,
                qf: f.qf,
                pt: f.pt,
                qt: f.qt,
            })
            .collect(),
        dispatch: resp
            .dispatch
            .as_deref()
            .unwrap_or_default()
            .iter()
            .map(|g| DispatchValue {
                gen: g.gen,
                bus: g.bus,
                mw: g.pg,
                mvar: g.qg,
            })
            .collect(),
    }
}

fn scalar_values(values: Option<&[tellegen::BusScalar]>) -> Vec<ScalarValue> {
    values
        .unwrap_or_default()
        .iter()
        .map(|s| ScalarValue {
            bus: s.bus,
            value: s.value,
        })
        .collect()
}

/// The dLMP/dparameter column from the requested Price cell. Rows are buses, and
/// the single column names the bus or branch parameter through matrix metadata.
#[cfg(feature = "sensitivity")]
fn sensitivity_payload(case: &str, m: &SensitivityMatrix) -> SensitivityPayload {
    let (parameter, bus, branch) =
        m.cols
            .first()
            .map_or(("unknown", None, None), |c| match c.element {
                ElementId::Bus(b) => ("d", Some(b), None),
                ElementId::Branch(b) => ("fmax", None, Some(b)),
                _ => ("unknown", None, None),
            });
    let values = m
        .rows
        .iter()
        .zip(&m.values)
        .map(|(row, vals)| SensitivityValue {
            bus: match row.element {
                ElementId::Bus(b) => b,
                _ => 0,
            },
            value: vals.first().copied().unwrap_or(0.0),
        })
        .collect();
    SensitivityPayload {
        case: case.into(),
        operand: "lmp",
        parameter,
        bus,
        branch,
        units: m.units.clone(),
        values,
    }
}

fn parse_deltas(input: Option<&str>) -> ApiResult<HashMap<usize, f64>> {
    let mut deltas = HashMap::new();
    let mut seen = HashSet::new();
    for raw in input.unwrap_or("").split(',') {
        let part = raw.trim();
        if part.is_empty() {
            continue;
        }
        let (bus, mw) = part
            .split_once(':')
            .ok_or_else(|| ApiError::bad_request(format!("invalid demand delta {part:?}")))?;
        let bus = bus
            .trim()
            .parse::<usize>()
            .map_err(|_| ApiError::bad_request(format!("invalid demand delta bus {bus:?}")))?;
        if bus == 0 {
            return Err(ApiError::bad_request("demand delta bus must be positive"));
        }
        if !seen.insert(bus) {
            return Err(ApiError::bad_request(format!(
                "duplicate demand delta for bus {bus}"
            )));
        }
        let mw = mw
            .trim()
            .parse::<f64>()
            .map_err(|_| ApiError::bad_request(format!("invalid demand delta MW {mw:?}")))?;
        if !mw.is_finite() {
            return Err(ApiError::bad_request(format!(
                "demand delta for bus {bus} must be finite"
            )));
        }
        deltas.insert(bus, mw);
    }
    Ok(deltas)
}

fn validate_deltas(entry: &CaseEntry, deltas: &HashMap<usize, f64>) -> ApiResult<()> {
    for (&bus, &delta) in deltas {
        let base = entry
            .demand_mw
            .iter()
            .find_map(|&(id, mw)| (id == bus).then_some(mw))
            .ok_or_else(|| ApiError::bad_request(format!("unknown demand delta bus {bus}")))?;
        // A bus in the full network but excluded from the DC model (an isolated
        // MATPOWER type 4 bus) would fail deep inside the engine as "unknown" and
        // surface as a 500; reject it here with an accurate message instead.
        if !entry.dc_bus_ids.contains(&bus) {
            return Err(ApiError::bad_request(format!(
                "demand delta bus {bus} is isolated and excluded from the model"
            )));
        }
        if delta < 0.0 && base + delta < -1e-9 {
            return Err(ApiError::bad_request(format!(
                "demand delta for bus {bus} would make demand negative"
            )));
        }
    }
    Ok(())
}

async fn send_event<T: Serialize>(
    tx: &mpsc::Sender<Result<Event, Infallible>>,
    event: &str,
    payload: &T,
) {
    if let Ok(data) = serde_json::to_string(payload) {
        let _ = tx.send(Ok(Event::default().event(event).data(data))).await;
    }
}

fn staged(data_dir: &Path, spec: &CaseSpec) -> bool {
    data_dir.join(spec.casefile).is_file() && data_dir.join(spec.coord_file()).is_file()
}

fn data_dir() -> PathBuf {
    env::var_os("TELLEGEN_DATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            first_existing(default_data_dirs()).unwrap_or_else(|| PathBuf::from("data"))
        })
}

fn frontend_build_dir() -> Option<PathBuf> {
    env::var_os("TELLEGEN_FRONTEND_BUILD")
        .map(PathBuf::from)
        .or_else(|| first_existing(default_frontend_dirs()))
}

fn first_existing(candidates: Vec<PathBuf>) -> Option<PathBuf> {
    candidates.into_iter().find(|path| path.exists())
}

fn default_data_dirs() -> Vec<PathBuf> {
    let cwd = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    vec![
        cwd.join("data"),
        cwd.join("../data"),
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data"),
    ]
}

fn default_frontend_dirs() -> Vec<PathBuf> {
    let cwd = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    vec![
        cwd.join("apps/web/build"),
        cwd.join("../apps/web/build"),
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../apps/web/build"),
    ]
}

/// A boolean env var: `1`/`true`/`yes`/`on` (case insensitive) enables.
fn env_flag(name: &str) -> bool {
    matches!(
        env::var(name)
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str(),
        "1" | "true" | "yes" | "on"
    )
}

fn allow_fallback() -> bool {
    env_flag("TELLEGEN_ALLOW_FALLBACK")
}

fn server_compute_enabled() -> bool {
    env_flag("TELLEGEN_SERVER_COMPUTE")
}

fn solver_concurrency() -> usize {
    env::var("TELLEGEN_SOLVER_CONCURRENCY")
        .ok()
        .and_then(|s| s.parse::<usize>().ok())
        .filter(|&n| n > 0)
        .unwrap_or(DEFAULT_SOLVER_CONCURRENCY)
}

fn solver_timeout() -> Duration {
    Duration::from_secs(
        env::var("TELLEGEN_SOLVER_TIMEOUT_SECS")
            .ok()
            .and_then(|s| s.parse::<u64>().ok())
            .filter(|&n| n > 0)
            .unwrap_or(DEFAULT_SOLVER_TIMEOUT_SECS),
    )
}

fn max_time_limit() -> Duration {
    Duration::from_secs(
        env::var("TELLEGEN_SOLVER_MAX_TIME_LIMIT_SECS")
            .ok()
            .and_then(|s| s.parse::<u64>().ok())
            .filter(|&n| n > 0)
            .unwrap_or(DEFAULT_SOLVER_MAX_TIME_LIMIT_SECS),
    )
}

fn rate_limit_config() -> RateLimitConfig {
    let window = Duration::from_secs(
        env::var("TELLEGEN_RATE_LIMIT_WINDOW_SECS")
            .ok()
            .and_then(|s| s.parse::<u64>().ok())
            .filter(|&n| n > 0)
            .unwrap_or(DEFAULT_RATE_LIMIT_WINDOW_SECS),
    );
    RateLimitConfig {
        solve: RateLimit {
            events: env_rate_limit_events(
                "TELLEGEN_SOLVE_RATE_LIMIT_EVENTS",
                DEFAULT_SOLVE_RATE_LIMIT_EVENTS,
            ),
            window,
        },
        sensitivity: RateLimit {
            events: env_rate_limit_events(
                "TELLEGEN_SENSITIVITY_RATE_LIMIT_EVENTS",
                DEFAULT_SENSITIVITY_RATE_LIMIT_EVENTS,
            ),
            window,
        },
    }
}

fn env_rate_limit_events(name: &str, default: usize) -> usize {
    env::var(name)
        .ok()
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(default)
}

fn expensive_client_key(headers: &HeaderMap, connect_info: &ConnectInfo<SocketAddr>) -> String {
    let peer = connect_info.0.ip();
    if trusted_proxy_peer(peer) {
        // Take the rightmost x-forwarded-for entry: it is the one appended by the
        // nearest proxy. The leftmost entries are client-supplied under proxies that
        // append rather than replace, which would let a client mint a fresh rate
        // limit key per request.
        if let Some(key) = headers
            .get("x-forwarded-for")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split(',').rev().find_map(clean_client_key))
        {
            return key;
        }
        if let Some(key) = headers
            .get("x-real-ip")
            .and_then(|v| v.to_str().ok())
            .and_then(clean_client_key)
        {
            return key;
        }
    }
    peer.to_string()
}

fn trusted_proxy_peer(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => ip.is_loopback() || ip.is_private(),
        IpAddr::V6(ip) => {
            let first = ip.segments()[0];
            ip.is_loopback() || (first & 0xfe00) == 0xfc00
        }
    }
}

fn clean_client_key(candidate: &str) -> Option<String> {
    let trimmed = candidate.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.chars().take(128).collect())
    }
}

fn prune_rate_bucket(bucket: &mut VecDeque<Instant>, now: Instant, window: Duration) {
    while bucket
        .front()
        .and_then(|seen| now.checked_duration_since(*seen))
        .is_some_and(|age| age >= window)
    {
        bucket.pop_front();
    }
}

fn init_tracing() {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| "tellegen_server=info,tower_http=warn".into());
    let _ = tracing_subscriber::fmt().with_env_filter(filter).try_init();
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::{to_bytes, Body};
    use axum::http::HeaderMap;
    use std::fs;
    use std::sync::{
        atomic::{AtomicUsize, Ordering as AtomicOrdering},
        OnceLock,
    };
    use std::time::{SystemTime, UNIX_EPOCH};
    use tower::ServiceExt;

    fn fallback_state() -> Arc<AppState> {
        static STATE: OnceLock<Arc<AppState>> = OnceLock::new();
        Arc::clone(STATE.get_or_init(|| {
            Arc::new(
                AppState::load(PathBuf::from("/definitely/no/tellegen/data"), true)
                    .unwrap()
                    .with_compute(true),
            )
        }))
    }

    struct DistributionFixture(PathBuf);

    impl DistributionFixture {
        fn new() -> Self {
            static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let path = env::temp_dir().join(format!(
                "tellegen-distribution-{}-{}-{}",
                std::process::id(),
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_nanos(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&path).unwrap();
            let source = powerio::Source::from_memory("feeder.dss", b"New Circuit.feeder basekv=12.47 pu=1 phases=3 bus1=source\nNew Line.branch bus1=source.1.2.3 bus2=load.1.2.3 phases=3 r1=0.1 x1=0.2 length=1\nNew Load.customer bus1=load.1.2.3 phases=3 kv=12.47 kw=10 kvar=2\n".to_vec()).unwrap();
            let module = powerio::parse(source).unwrap();
            fs::write(
                path.join("feeder.pio.json"),
                tellegen::ir::serialize_module(&module).unwrap(),
            )
            .unwrap();
            let fixture = Self(path);
            fixture.manifest(serde_json::json!([{"id":"feeder", "name":"Hosted feeder", "file":"feeder.pio.json"}]));
            fixture
        }

        fn manifest(&self, value: serde_json::Value) {
            fs::write(self.0.join("distribution-cases.json"), value.to_string()).unwrap();
        }
    }

    impl Drop for DistributionFixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[tokio::test]
    async fn hosted_distribution_catalogue_and_module_without_balanced_fallback() {
        let fixture = DistributionFixture::new();
        let state = Arc::new(
            AppState::load(fixture.0.clone(), true)
                .unwrap()
                .with_compute(true),
        );
        let (status, _, text) =
            get_raw_with_state(Arc::clone(&state), "/api/health", &next_client()).await;
        assert_eq!(status, StatusCode::OK);
        let health: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(health["cases"], serde_json::json!(["feeder"]));
        let (_, _, text) =
            get_raw_with_state(Arc::clone(&state), "/api/cases", &next_client()).await;
        let catalogue: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(catalogue[0]["model"], "multiconductor");
        assert_eq!(catalogue[0]["name"], "Hosted feeder");
        // PowerIO 0.11.7 adds an internal EMF bus for the finite source impedance.
        assert_eq!(catalogue[0]["n_bus"], 3);
        let (status, _, text) =
            get_raw_with_state(Arc::clone(&state), "/api/cases/feeder/case", &next_client()).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            text,
            fs::read_to_string(fixture.0.join("feeder.pio.json")).unwrap()
        );
        for endpoint in ["network", "solution", "snapshot", "solve"] {
            let (status, _, _) = get_raw_with_state(
                Arc::clone(&state),
                &format!("/api/cases/feeder/{endpoint}"),
                &next_client(),
            )
            .await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{endpoint}");
        }
    }

    #[tokio::test]
    async fn invalid_distribution_files_remain_listed_and_degrade_health() {
        let fixture = DistributionFixture::new();
        let balanced = parse_balanced(FALLBACK_SPECS[0].text, "case.m", "m").unwrap();
        fs::write(
            fixture.0.join("balanced.pio.json"),
            tellegen::ir::serialize_module(&balanced).unwrap(),
        )
        .unwrap();
        fixture.manifest(serde_json::json!([
            {"id":"feeder", "name":"Hosted feeder", "file":"feeder.pio.json"},
            {"id":"missing", "name":"Missing", "file":"missing.pio.json"},
            {"id":"escape", "name":"Escape", "file":"../feeder.pio.json"},
            {"id":"balanced", "name":"Wrong family", "file":"balanced.pio.json"}
        ]));
        let state = Arc::new(AppState::load(fixture.0.clone(), false).unwrap());
        let (status, _, _) =
            get_raw_with_state(Arc::clone(&state), "/api/health", &next_client()).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        let (_, _, text) = get_raw_with_state(state, "/api/cases", &next_client()).await;
        let cases: Vec<serde_json::Value> = serde_json::from_str(&text).unwrap();
        assert_eq!(cases.len(), 4);
        assert!(cases.iter().all(|c| c["model"] == "multiconductor"));
        assert_eq!(
            cases
                .iter()
                .filter(|c| c["unavailable_reason"].is_string())
                .count(),
            3
        );
    }

    #[tokio::test]
    async fn hosted_module_negotiates_gzip() {
        let fixture = DistributionFixture::new();
        let state = Arc::new(AppState::load(fixture.0.clone(), false).unwrap());
        let response = router(state, None)
            .oneshot(
                axum::http::Request::builder()
                    .uri("/api/cases/feeder/case")
                    .header("accept-encoding", "gzip")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()["content-encoding"], "gzip");
        assert_eq!(response.headers()["vary"], "accept-encoding");
        let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        assert_eq!(&bytes[..2], &[0x1f, 0x8b]);
        let original = fs::read_to_string(fixture.0.join("feeder.pio.json")).unwrap();
        assert!(bytes.len() < original.len());
        let mut inflated = String::new();
        std::io::Read::read_to_string(&mut flate2::read::GzDecoder::new(&bytes[..]), &mut inflated)
            .unwrap();
        assert_eq!(inflated, original);
    }

    #[tokio::test]
    async fn hosted_module_is_plain_json_unless_gzip_is_accepted() {
        let fixture = DistributionFixture::new();
        let state = Arc::new(AppState::load(fixture.0.clone(), false).unwrap());
        let original = fs::read_to_string(fixture.0.join("feeder.pio.json")).unwrap();
        for accept in [None, Some("gzip;q=0, br"), Some("identity"), Some("*;q=0")] {
            let mut request = axum::http::Request::builder().uri("/api/cases/feeder/case");
            if let Some(accept) = accept {
                request = request.header("accept-encoding", accept);
            }
            let response = router(state.clone(), None)
                .oneshot(request.body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            assert!(
                response.headers().get("content-encoding").is_none(),
                "{accept:?}"
            );
            assert_eq!(response.headers()["vary"], "accept-encoding");
            let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
            assert_eq!(bytes, original.as_bytes(), "{accept:?}");
        }
    }

    #[tokio::test]
    async fn display_routes_revalidate_the_selected_representation() {
        async fn request(path: &str, encoding: &str, validators: &[&str]) -> Response {
            let mut request = http::Request::get(path).header("accept-encoding", encoding);
            for &validator in validators {
                request = request.header("if-none-match", validator);
            }
            router(fallback_state(), None)
                .oneshot(request.body(Body::empty()).unwrap())
                .await
                .unwrap()
        }

        for endpoint in ["network", "solution"] {
            let path = format!("/api/cases/case200/{endpoint}");
            let plain = request(&path, "gzip;q=0, *", &["\"other,*,tag\""]).await;
            assert_eq!(plain.status(), StatusCode::OK);
            assert!(!plain.headers().contains_key("content-encoding"));
            let identity = plain.headers()["etag"].to_str().unwrap().to_owned();
            let bytes = to_bytes(plain.into_body(), usize::MAX).await.unwrap();
            assert_eq!(
                identity,
                format!("\"{}\"", tellegen::document::content_id(&bytes))
            );

            let gzip = request(&path, "gzip", &[&identity]).await;
            assert_eq!(gzip.status(), StatusCode::OK);
            assert_eq!(gzip.headers()["content-encoding"], "gzip");
            assert_eq!(gzip.headers()["cache-control"], "private, no-cache");
            assert_eq!(gzip.headers()["vary"], "accept-encoding");
            let compressed = gzip.headers()["etag"].to_str().unwrap().to_owned();
            let wire = to_bytes(gzip.into_body(), usize::MAX).await.unwrap();
            assert_eq!(
                compressed,
                format!("\"{}\"", tellegen::document::content_id(&wire))
            );
            let mut inflated = Vec::new();
            std::io::Read::read_to_end(&mut flate2::read::GzDecoder::new(&wire[..]), &mut inflated)
                .unwrap();
            assert_eq!(bytes, inflated);

            for (encoding, tag) in [("gzip", compressed), ("identity", identity)] {
                let list = format!("\"another\", W/{tag}");
                for validators in [&[tag.as_str()][..], &["\"old\"", &list], &["*"]] {
                    let res = request(&path, encoding, validators).await;
                    assert_eq!(res.status(), StatusCode::NOT_MODIFIED);
                    assert_eq!(res.headers()["etag"], tag);
                    assert_eq!(res.headers()["cache-control"], "private, no-cache");
                    assert_eq!(res.headers()["vary"], "accept-encoding");
                    assert!(!res.headers().contains_key("content-length"));
                    assert!(to_bytes(res.into_body(), 0).await.unwrap().is_empty());
                }
            }
        }
        for endpoint in ["case", "snapshot"] {
            let path = format!("/api/cases/case200/{endpoint}");
            let res = request(&path, "identity", &["*"]).await;
            assert_eq!(res.status(), StatusCode::OK);
            assert!(!res.headers().contains_key("etag"));
        }
        let missing = request("/api/cases/unknown/network", "gzip", &["*"]).await;
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);
    }

    #[test]
    fn network_validator_includes_cost_preparation_details() {
        let spec = &FALLBACK_SPECS[0];
        let module = parse_balanced(spec.text, "case.m", "m").unwrap();
        let coords = synthetic_layout(module.value(), spec.bbox);
        let (prepared, details) = tellegen::preparation::prepare_costs(
            module.value(),
            tellegen::preparation::CostPreparation::ConvexQuadraticFit,
        )
        .unwrap();
        let entry = build_entry(
            spec.id,
            spec.name,
            PioModule::new(prepared),
            coords,
            None,
            true,
            details.clone(),
        )
        .unwrap();
        let cached = &entry.network_json;
        let mut view: serde_json::Value = serde_json::from_slice(&cached.body.json).unwrap();
        assert_eq!(
            view["model_details"],
            serde_json::to_value(details.unwrap()).unwrap()
        );
        view["model_details"] = serde_json::Value::Null;
        let stale = DisplayJson::new(&view).unwrap();
        assert_ne!(cached.identity_tag, stale.identity_tag);
        assert_ne!(cached.gzip_tag, stale.gzip_tag);
    }

    #[test]
    fn gzip_negotiation_follows_quality_values() {
        let accepts = |value: &str| {
            let mut headers = HeaderMap::new();
            headers.insert(http::header::ACCEPT_ENCODING, value.parse().unwrap());
            accepts_gzip(&headers)
        };
        assert!(accepts("gzip, deflate, br, zstd"));
        assert!(accepts("br;q=1.0, GZIP;q=0.5"));
        assert!(accepts("*"));
        assert!(accepts("x-gzip"));
        assert!(!accepts("gzip;q=0"));
        assert!(!accepts("gzip; q=0.000, *"));
        assert!(!accepts("br, zstd"));
        assert!(!accepts(""));
        assert!(!accepts_gzip(&HeaderMap::new()));
    }

    #[tokio::test]
    async fn distribution_metadata_is_validated_and_exposed() {
        let fixture = DistributionFixture::new();
        let metadata = serde_json::json!({
            "description": "Nominal snapshot", "source_url": "https://example.org/source",
            "related_case_id": "case7000",
            "pf_options": {"voltage_envelope": false, "max_iterations": 500, "tolerance": 1e-7}
        });
        fixture.manifest(serde_json::json!([{"id":"feeder", "name":"Feeder", "file":"feeder.pio.json", "metadata":metadata}]));
        let state = Arc::new(AppState::load(fixture.0.clone(), false).unwrap());
        let (_, _, body) = get_raw_with_state(state, "/api/cases", &next_client()).await;
        let cases: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(
            cases[0]["distribution"]["pf_options"],
            metadata["pf_options"]
        );
        assert_eq!(cases[0]["distribution"]["related_case_id"], "case7000");
        for invalid in [
            serde_json::json!({"pf_options":{"tolerance":0}}),
            serde_json::json!({"pf_options":{"max_iterations":0}}),
            serde_json::json!({"pf_options":{"absolute_kcl_tolerance":-1}}),
            serde_json::json!({"pf_options":{"typo":1}}),
            serde_json::json!({"source_url":"javascript:alert(1)"}),
            serde_json::json!({"related_case_id":"unknown"}),
        ] {
            fixture.manifest(serde_json::json!([{"id":"feeder", "name":"Feeder", "file":"feeder.pio.json", "metadata":invalid}]));
            assert!(
                AppState::load(fixture.0.clone(), false).is_err(),
                "{invalid}"
            );
        }
    }

    #[test]
    fn distribution_manifest_rejects_ambiguous_ids_and_malformed_json() {
        let fixture = DistributionFixture::new();
        for id in ["case200", "local-1", "dist-1", "a/b", ""] {
            fixture.manifest(
                serde_json::json!([{"id":id, "name":"Feeder", "file":"feeder.pio.json"}]),
            );
            assert!(AppState::load(fixture.0.clone(), false).is_err(), "{id}");
        }
        fixture.manifest(serde_json::json!([
            {"id":"feeder", "name":"One", "file":"feeder.pio.json"},
            {"id":"feeder", "name":"Two", "file":"feeder.pio.json"}
        ]));
        assert!(AppState::load(fixture.0.clone(), false).is_err());
        fs::write(fixture.0.join("distribution-cases.json"), "{").unwrap();
        assert!(AppState::load(fixture.0.clone(), false).is_err());
    }

    /// The default state: compute disabled, as a public deploy ships it.
    fn compute_disabled_state() -> Arc<AppState> {
        static STATE: OnceLock<Arc<AppState>> = OnceLock::new();
        Arc::clone(STATE.get_or_init(|| {
            Arc::new(AppState::load(PathBuf::from("/definitely/no/tellegen/data"), true).unwrap())
        }))
    }

    static NEXT_CLIENT: AtomicUsize = AtomicUsize::new(1);

    fn next_client() -> String {
        format!(
            "203.0.113.{}",
            NEXT_CLIENT.fetch_add(1, AtomicOrdering::Relaxed)
        )
    }

    async fn get_raw(path: &str) -> (StatusCode, HeaderMap, String) {
        get_raw_with_state(fallback_state(), path, &next_client()).await
    }

    async fn get_raw_from(path: &str, client: &str) -> (StatusCode, HeaderMap, String) {
        get_raw_with_state(fallback_state(), path, client).await
    }

    async fn get_raw_with_state(
        state: Arc<AppState>,
        path: &str,
        client: &str,
    ) -> (StatusCode, HeaderMap, String) {
        let res = router(state, None)
            .oneshot(
                axum::http::Request::builder()
                    .uri(path)
                    .header("x-forwarded-for", client)
                    .extension(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 0))))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = res.status();
        let headers = res.headers().clone();
        let body = to_bytes(res.into_body(), usize::MAX).await.unwrap();
        (status, headers, String::from_utf8(body.to_vec()).unwrap())
    }

    async fn get(path: &str) -> (StatusCode, serde_json::Value) {
        let (status, _headers, body) = get_raw(path).await;
        (status, serde_json::from_str(&body).unwrap())
    }

    async fn get_from(path: &str, client: &str) -> (StatusCode, serde_json::Value) {
        let (status, _headers, body) = get_raw_from(path, client).await;
        (status, serde_json::from_str(&body).unwrap())
    }

    async fn static_get(path: &str, dir: PathBuf) -> (StatusCode, HeaderMap, String) {
        let res = router(fallback_state(), Some(dir))
            .oneshot(
                axum::http::Request::builder()
                    .uri(path)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = res.status();
        let headers = res.headers().clone();
        let body = to_bytes(res.into_body(), usize::MAX).await.unwrap();
        (status, headers, String::from_utf8(body.to_vec()).unwrap())
    }

    /// The built page carries its Content-Security-Policy in a `<meta>` tag,
    /// where a browser ignores `frame-ancestors`. These headers are the part
    /// only a response can carry, so the container is safe on its own and does
    /// not depend on a proxy config this repository does not deploy.
    #[tokio::test]
    async fn responses_carry_the_security_headers() {
        let response = router(fallback_state(), None)
            .oneshot(
                Request::builder()
                    .uri("/api/health")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let headers = response.headers();
        assert_eq!(headers["x-frame-options"], "DENY");
        assert_eq!(headers["x-content-type-options"], "nosniff");
        assert_eq!(
            headers["referrer-policy"],
            "strict-origin-when-cross-origin"
        );
        assert!(headers.contains_key("permissions-policy"));
    }

    #[tokio::test]
    async fn health_lists_fallback_cases() {
        let (status, body) = get("/api/health").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["status"], "ok");
        assert_eq!(body["cases"].as_array().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn unavailable_cases_remain_listed_and_fail_health() {
        let mut state = (*fallback_state()).clone();
        state.unavailable = Arc::new(vec![UnavailableCase {
            model: CaseModel::Balanced,
            id: "case7000".into(),
            name: "Texas7k".into(),
            reason: "Case data is not staged on the server".into(),
        }]);
        let state = Arc::new(state);
        let (status, _, body) =
            get_raw_with_state(Arc::clone(&state), "/api/health", &next_client()).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        let body: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(body["status"], "degraded");
        assert_eq!(body["unavailable"][0]["id"], "case7000");
        let (status, _, body) = get_raw_with_state(state, "/api/cases", &next_client()).await;
        assert_eq!(status, StatusCode::OK);
        let body: serde_json::Value = serde_json::from_str(&body).unwrap();
        let missing = body
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["id"] == "case7000")
            .unwrap();
        assert_eq!(missing["name"], "Texas7k");
        assert!(missing["unavailable_reason"]
            .as_str()
            .unwrap()
            .contains("not staged"));
    }

    #[tokio::test]
    async fn compact_snapshot_needs_an_explicit_offer_and_preserves_every_module() {
        let state = fallback_state();
        let saved = &state.case("case200").unwrap().saved_case;
        let full = serde_json::to_vec(saved).unwrap();
        let offer = "application/json; profile=tellegen-snapshot-v1, application/json";
        for accept in [
            "*/*",
            "application/json",
            "application/json; profile=tellegen-snapshot-v1;q=0, application/json",
            offer,
        ] {
            let response = router(Arc::clone(&state), None)
                .oneshot(
                    http::Request::get("/api/cases/case200/snapshot")
                        .header("accept", accept)
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            assert_eq!(response.headers()["vary"], "accept");
            let kind = response.headers()[CONTENT_TYPE].clone();
            let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
            if accept != offer {
                assert_eq!(kind, "application/json");
                assert_eq!(bytes, full);
                continue;
            }
            assert_eq!(kind, "application/json; profile=tellegen-snapshot-v1");
            assert!(bytes.len() < full.len());
            let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
            assert!(body.get("base_input").is_none());
            let id = |text: &str| tellegen::document::content_id(text.as_bytes());
            assert_eq!(body["base_id"], id(&saved.base_input));
            for (name, source, target) in [
                ("input", &saved.base_input, &saved.input),
                ("solution", &saved.input, &saved.solution),
            ] {
                let part = &body[name];
                let start = part["start"].as_u64().unwrap() as usize;
                let end = part["end"].as_u64().unwrap() as usize;
                let head = part["head"].as_str().unwrap();
                let tail = part["tail"].as_str().unwrap();
                assert_eq!(
                    format!("{head}{}{tail}", source[start..end].replace('\n', "\n  ")),
                    *target
                );
                assert_eq!(part["id"], id(target));
            }
            let original: serde_json::Value = serde_json::from_slice(&full).unwrap();
            for field in ["view", "display_solution"] {
                assert_eq!(body[field], original[field]);
            }
        }
    }

    #[tokio::test]
    async fn cached_snapshot_saves_result_without_another_solve() {
        let (status, body) = get("/api/cases/case200/snapshot").await;
        assert_eq!(status, StatusCode::OK);
        let request = serde_json::from_value(serde_json::json!({
            "id": "cached", "title": "Saved case", "formulation": "dcopf",
            "input": body["input"], "base_input": body["base_input"],
            "solution": body["solution"], "view": body["view"]
        }))
        .unwrap();
        let bundle = tellegen::study_ops::create_study(request).unwrap();
        assert_eq!(bundle.document.states.len(), 1);
        assert!(bundle.document.goals.is_empty());
        assert!(bundle
            .document
            .states
            .values()
            .next()
            .unwrap()
            .solution
            .is_some());
        assert!(bundle
            .document
            .experiments
            .values()
            .all(|entry| entry.solve_count == 0));
    }

    #[test]
    fn saved_inputs_keep_bus_locations_and_branch_paths() {
        let mut network = parse_balanced(FALLBACK_SPECS[0].text, "<fallback>", "m")
            .unwrap()
            .into_value();
        let branch = &network.branches()[0];
        let from = branch.from.0;
        let to = branch.to.0;
        let coords = Coords::from([(from, (-85.0, 34.0)), (to, (-84.0, 35.0))]);
        let path = vec![[-85.0, 34.0], [-84.7, 34.8], [-84.0, 35.0]];
        let mut paths = BranchPaths::default();
        paths.insert(vec![BranchPathKey::Edge(from, to)], path.clone());
        retain_geometry(&mut network, &coords, Some(&paths), false);
        let json = tellegen::ir::serialize_module(&PioModule::new(
            powerio::PioValue::BalancedNetwork(network),
        ))
        .unwrap();
        let restored = tellegen::ir::deserialize_module(&json).unwrap();
        let powerio::PioValue::BalancedNetwork(network) = restored.into_value() else {
            panic!("expected a balanced network");
        };
        assert_eq!(
            network
                .buses()
                .iter()
                .find(|bus| bus.id.0 == from)
                .unwrap()
                .location
                .unwrap()
                .x,
            -85.0
        );
        let route = network.branches()[0].route.as_ref().unwrap();
        assert_eq!(
            route
                .iter()
                .map(|point| [point.x, point.y])
                .collect::<Vec<_>>(),
            path
        );
        assert!(matches!(
            network.geo().as_ref().unwrap().space,
            powerio::CoordinateSpace::Geographic { .. }
        ));
    }

    #[tokio::test]
    async fn case_endpoints_have_expected_shapes() {
        let (status, cases) = get("/api/cases").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(cases.as_array().unwrap().len(), 2);
        assert_eq!(cases[0]["n_gen"], 38);

        let (status, network) = get("/api/cases/case200/network").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(network["id"], "case200");
        assert!(network["synthetic_coords"].as_bool().unwrap());
        assert!(network["buses"].as_array().unwrap().len() >= 200);

        let (status, case) = get("/api/cases/case200/case").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(case["schema"], "pio-ir");
        assert_eq!(case["version"], serde_json::json!(powerio::IR_VERSION));
        assert_eq!(case["value"]["type"], "powerio.BalancedNetwork");

        let (status, solution) = get("/api/cases/case200/solution").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(solution["formulation"], "dcopf");
        assert_eq!(solution["status"], "optimal");
        assert!(solution["objective"].as_f64().unwrap().is_finite());
        assert!(solution["prices"].as_array().unwrap().len() >= 200);
        assert!(solution["prices"][0]["value"].as_f64().unwrap().is_finite());
        assert!(solution["prices"][0].get("usd_per_mwh").is_none());
        assert!(solution.get("lmp").is_none());
        let constraints = solution["branch_constraints"].as_array().unwrap();
        let flows = solution["flows"].as_array().unwrap();
        assert_eq!(constraints.len(), flows.len());
        assert!(constraints.iter().zip(flows).all(|(row, flow)| {
            row["branch"] == flow["branch"]
                && row["enforced"].as_bool().is_some()
                && row["binding"].as_bool().is_some()
        }));
        let dispatch = solution["dispatch"].as_array().unwrap();
        assert!(!dispatch.is_empty());
        let buses = network["buses"].as_array().unwrap();
        assert!(dispatch
            .iter()
            .all(|gen| buses.iter().any(|bus| bus["id"] == gen["bus"])));
    }

    #[test]
    fn branch_geojson_paths_match_by_cats_id_and_endpoint_buses() {
        let paths = load_branch_paths_from_str(
            r#"{
              "type": "FeatureCollection",
              "features": [
                {
                  "type": "Feature",
                  "properties": { "CATS_ID": "7", "f_bus": 101, "t_bus": 202 },
                  "geometry": {
                    "type": "LineString",
                    "coordinates": [[-122.0, 37.0], [-121.5, 37.2], [-121.0, 37.4]]
                  }
                }
              ]
            }"#,
        )
        .unwrap();
        let expected = vec![[-122.0, 37.0], [-121.5, 37.2], [-121.0, 37.4]];
        assert_eq!(paths.get(&BranchPathKey::Id(7)), Some(&expected));
        assert_eq!(paths.get(&BranchPathKey::Edge(101, 202)), Some(&expected));
    }

    #[test]
    fn network_json_retains_node_breaker_detail_without_changing_existing_fields() {
        let module = powerio::parse(
            powerio::Source::open(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../tests/data/node-breaker"
            ))
            .unwrap(),
        )
        .unwrap();
        let powerio::PioValue::BalancedNetwork(net) = module.value() else {
            panic!("balanced fixture");
        };
        let coords = synthetic_layout(net, FALLBACK_SPECS[0].bbox);
        let view = network_payload("station", "Station", net, &coords, None, true).unwrap();
        let output = network_output(&view, net).unwrap();
        let mut legacy = output.clone();
        legacy["equipment"]
            .as_object_mut()
            .unwrap()
            .remove("node_breaker");
        assert_eq!(legacy, serde_json::to_value(&view).unwrap());
        assert_eq!(output["buses"], serde_json::to_value(&view.buses).unwrap());
        assert_eq!(
            output["equipment"]["node_breaker"]["nodes"]
                .as_array()
                .unwrap()
                .len(),
            5
        );
        assert_eq!(
            output["equipment"]["node_breaker"]["switches"]
                .as_array()
                .unwrap()
                .len(),
            3
        );
        assert_eq!(
            output["equipment"]["transformers"],
            serde_json::to_value(&view.equipment.transformers).unwrap()
        );
    }

    #[test]
    fn network_payload_keeps_native_units_for_normalized_models() {
        let raw = parse_balanced(FALLBACK_SPECS[0].text, "<fallback>", "m")
            .expect("parse fallback")
            .into_value();
        let coords = synthetic_layout(&raw, FALLBACK_SPECS[0].bbox);
        let normalized = raw.to_normalized().expect("normalize fallback");
        let source =
            network_payload("raw", "raw", &raw, &coords, None, true).expect("raw network payload");
        let derived = network_payload("normalized", "normalized", &normalized, &coords, None, true)
            .expect("normalized network payload");

        assert_eq!(
            source.equipment.shunts.len(),
            derived.equipment.shunts.len()
        );
        for (left, right) in source
            .equipment
            .shunts
            .iter()
            .zip(&derived.equipment.shunts)
        {
            assert!((left.b_mvar - right.b_mvar).abs() < 1e-9);
        }
        assert_eq!(source.buses.len(), derived.buses.len());
        for (left, right) in source.buses.iter().zip(&derived.buses) {
            assert!((left.demand_mw - right.demand_mw).abs() < 1e-9);
            assert!((left.gen_mw - right.gen_mw).abs() < 1e-9);
            assert_eq!(left.vmin_pu, right.vmin_pu);
            assert_eq!(left.vmax_pu, right.vmax_pu);
        }
        assert_eq!(source.buses[0].vmin_pu, Some(raw.buses()[0].vmin));
        assert_eq!(source.buses[0].vmax_pu, Some(raw.buses()[0].vmax));
        assert_eq!(source.branches.len(), derived.branches.len());
        for (left, right) in source.branches.iter().zip(&derived.branches) {
            assert!((left.rate_mw - right.rate_mw).abs() < 1e-9);
        }
    }

    #[test]
    fn network_payload_includes_noneditable_three_winding_star_rows() {
        let mut net = parse_balanced(FALLBACK_SPECS[0].text, "<fallback>", "m")
            .expect("parse fallback")
            .into_value();
        net.buses_mut()[0].uid = Some("bus:2".into());
        net.branches_mut()[0].uid = Some("branch:2".into());
        let terminals = [net.buses()[0].id, net.buses()[1].id, net.buses()[2].id];
        let windings = terminals.map(powerio::Winding::new);
        let impedance = powerio::Impedance::new(0.02, 0.2, net.base_mva());
        net.transformers_3w_mut()
            .push(powerio::Transformer3W::new(windings, [impedance; 3]));
        let coords = net
            .buses()
            .iter()
            .enumerate()
            .map(|(i, bus)| (bus.id.0, (-90.0 + i as f64 * 0.001, 40.0)))
            .collect();

        let payload =
            network_payload("3w", "3w", &net, &coords, None, false).expect("3W network payload");
        assert_eq!(payload.buses.len(), net.buses().len() + 1);
        assert_eq!(payload.branches.len(), net.branches().len() + 3);
        let output = network_output(&payload, &net).unwrap();
        assert_eq!(output["buses"][0]["uid"], "bus:2");
        assert_eq!(output["buses"][0]["id"], net.buses()[0].id.0);
        assert_eq!(output["branches"][0]["uid"], "branch:2");
        assert_eq!(output["branches"][0]["id"], 1);
        assert!(output["buses"][net.buses().len()].get("uid").is_none());
        assert!(output["branches"][net.branches().len()]
            .get("uid")
            .is_none());
        assert!(!payload.buses.last().unwrap().editable);
        assert!(payload.buses.last().unwrap().vmin_pu.is_none());
        assert!(payload.buses.last().unwrap().vmax_pu.is_none());
        assert!(payload.branches[net.branches().len()..]
            .iter()
            .all(|branch| !branch.editable));
        // The star bus and its three windings are transformers, so the star point and the three
        // terminal buses (0.1 km apart) are drawn as one substation.
        assert!(payload.branches[net.branches().len()..]
            .iter()
            .all(|branch| branch.transformer));
        let star = payload.buses.last().unwrap().substation;
        assert!(payload.buses[..3].iter().all(|bus| bus.substation == star));
        assert_eq!(payload.substations.len(), {
            let mut seen: Vec<u32> = payload.buses.iter().map(|b| b.substation).collect();
            seen.sort_unstable();
            seen.dedup();
            seen.len()
        });
    }

    #[test]
    fn network_payload_groups_colocated_buses() {
        let net = parse_balanced(FALLBACK_SPECS[0].text, "<fallback>", "m")
            .expect("parse fallback")
            .into_value();
        let mut coords: Coords = net
            .buses()
            .iter()
            .enumerate()
            .map(|(i, bus)| (bus.id.0, (-90.0 + i as f64, 40.0)))
            .collect();
        let (a, b) = (net.buses()[0].id.0, net.buses()[1].id.0);
        coords.insert(b, coords[&a]);
        let payload = network_payload("co", "co", &net, &coords, None, false)
            .expect("co-located network payload");
        assert_eq!(payload.buses[0].source_position, Some([-90.0, 40.0]));
        assert_eq!(
            payload.buses[0].source_position,
            payload.buses[1].source_position
        );
        assert_ne!(payload.buses[0].lon, payload.buses[1].lon);
        assert_eq!(payload.buses[0].substation, payload.buses[1].substation);
        assert!(payload.buses[0].base_kv > 0.0);
    }

    #[test]
    fn network_payload_marks_filtered_canonical_rows_noneditable() {
        let mut net = parse_balanced(FALLBACK_SPECS[0].text, "<fallback>", "m")
            .expect("parse fallback")
            .into_value();
        net.buses_mut()[0].kind = powerio::BusType::Isolated;
        net.branches_mut()[0].in_service = false;
        let self_loop_from = net.branches()[1].from;
        net.branches_mut()[1].to = self_loop_from;
        let coords = synthetic_layout(&net, FALLBACK_SPECS[0].bbox);
        let payload = network_payload("filtered", "filtered", &net, &coords, None, true)
            .expect("filtered payload");
        assert!(!payload.buses[0].editable);
        assert!(!payload.branches[0].editable);
        assert!(!payload.branches[1].editable);
    }

    #[tokio::test]
    async fn static_fallback_serves_200_html_without_index() {
        let suffix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = env::temp_dir().join(format!("tellegen-static-{suffix}"));
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("200.html"),
            "<!doctype html><title>tellegen</title>",
        )
        .unwrap();

        for path in ["/", "/map/path"] {
            let (status, headers, body) = static_get(path, dir.clone()).await;
            assert_eq!(status, StatusCode::OK);
            assert!(body.contains("tellegen"));
            // The static tree is the demo page itself. It is served by the
            // fallback, which the header layers only reach when they wrap the
            // assembled router rather than the api routes alone.
            assert_eq!(headers["x-frame-options"], "DENY", "{path}");
        }

        fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(feature = "sensitivity")]
    #[tokio::test]
    async fn sensitivity_returns_payload() {
        let (status, body) = get("/api/cases/case200/sensitivity/lmp/d/1?d=1:5").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["case"], "case200");
        assert_eq!(body["bus"], 1);
        assert_eq!(body["parameter"], "d");
        assert!(body["values"].as_array().unwrap().len() >= 200);
    }

    #[cfg(feature = "sensitivity")]
    #[tokio::test]
    async fn line_limit_sensitivity_returns_payload() {
        let (status, body) = get("/api/cases/case200/sensitivity/lmp/fmax/1").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["case"], "case200");
        assert_eq!(body["parameter"], "fmax");
        assert_eq!(body["branch"], 1);
        assert!(body.get("bus").is_none());
        assert!(body["values"].as_array().unwrap().len() >= 200);
    }

    async fn get_with_state(state: Arc<AppState>, path: &str) -> (StatusCode, serde_json::Value) {
        let (status, _headers, body) = get_raw_with_state(state, path, &next_client()).await;
        (status, serde_json::from_str(&body).unwrap())
    }

    #[tokio::test]
    async fn compute_endpoints_are_disabled_by_default() {
        for path in [
            "/api/cases/case200/sensitivity/lmp/d/1",
            "/api/cases/case200/sensitivity/lmp/fmax/1",
            "/api/cases/case200/solve",
        ] {
            let (status, body) = get_with_state(compute_disabled_state(), path).await;
            assert_eq!(status, StatusCode::FORBIDDEN, "{path}");
            assert_eq!(body["error"], "server compute is disabled", "{path}");
        }
        // Data endpoints stay served, including the cached base solution, and
        // /api/compute tells the frontend whether it can request calculations.
        let (status, _) =
            get_with_state(compute_disabled_state(), "/api/cases/case200/solution").await;
        assert_eq!(status, StatusCode::OK);
        let (status, body) = get_with_state(compute_disabled_state(), "/api/compute").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["enabled"], false);
        let (status, body) = get_with_state(fallback_state(), "/api/compute").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["enabled"], true);
    }

    #[cfg(not(feature = "sensitivity"))]
    #[tokio::test]
    async fn sensitivity_returns_unavailable_without_feature() {
        let (status, body) = get("/api/cases/case200/sensitivity/lmp/d/1").await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert!(body["error"]
            .as_str()
            .unwrap()
            .contains("sensitivity disabled"));
    }

    #[tokio::test]
    async fn demand_delta_validation_rejects_bad_requests() {
        for path in [
            "/api/cases/case200/solve?d=junk",
            "/api/cases/case200/solve?d=1:notnum",
            "/api/cases/case200/solve?d=1:NaN",
            "/api/cases/case200/solve?d=1:5,1:6",
            "/api/cases/case200/solve?d=999999:1",
            "/api/cases/case200/solve?d=1:-999999",
        ] {
            let (status, body) = get(path).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{path}: {body}");
            assert!(body["error"].as_str().unwrap().len() > 5);
        }
    }

    #[tokio::test]
    async fn missing_case_and_bus_return_json_404() {
        let (status, body) = get("/api/cases/nope/network").await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert!(body["error"].as_str().unwrap().contains("unknown case"));

        let (status, body) = get("/api/cases/case200/sensitivity/lmp/d/999999").await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert!(body["error"].as_str().unwrap().contains("unknown bus"));

        let (status, body) = get("/api/unknown").await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert!(body["error"]
            .as_str()
            .unwrap()
            .contains("unknown API route"));
    }

    #[tokio::test]
    async fn solve_route_rate_limits_same_client_before_case_lookup() {
        let client = "198.51.100.10";
        for _ in 0..DEFAULT_SOLVE_RATE_LIMIT_EVENTS {
            let (status, body) = get_from("/api/cases/nope/solve", client).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
            assert!(body["error"].as_str().unwrap().contains("unknown case"));
        }

        let (status, body) = get_from("/api/cases/nope/solve", client).await;
        assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
        assert!(body["error"].as_str().unwrap().contains("rate limit"));
    }

    #[tokio::test]
    async fn rate_limit_keys_on_rightmost_forwarded_entry() {
        // Proxies that append leave client-supplied entries on the left of
        // x-forwarded-for; only the rightmost entry comes from the proxy itself.
        // Varying left entries must not mint fresh rate limit keys.
        for i in 0..DEFAULT_SOLVE_RATE_LIMIT_EVENTS {
            let spoofed = format!("203.0.113.{i}, 198.51.100.77");
            let (status, _) = get_from("/api/cases/nope/solve", &spoofed).await;
            assert_eq!(status, StatusCode::NOT_FOUND);
        }
        let (status, body) =
            get_from("/api/cases/nope/solve", "203.0.113.250, 198.51.100.77").await;
        assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
        assert!(body["error"].as_str().unwrap().contains("rate limit"));
    }

    #[test]
    fn validate_deltas_checks_isolated_and_net_exporting_buses() {
        // Patch an isolated (type 4) bus onto the case200 fixture: it exists in
        // the full network view but PowerIO's DC preparation excludes it from
        // the analysis axis, so a delta there must return 400 instead of failing
        // in the engine as a 500.
        let spec = &FALLBACK_SPECS[0];
        let start = spec.text.find("mpc.bus = [").unwrap();
        let end = start + spec.text[start..].find("\n];").unwrap();
        let mut patched = String::with_capacity(spec.text.len() + 64);
        patched.push_str(&spec.text[..end]);
        patched.push_str(
            "\n\t201\t 4\t 0.0\t 0.0\t 0.0\t 0.0\t 1\t 1.0\t 0.0\t 115.0\t 4\t 1.1\t 0.9;",
        );
        patched.push_str(&spec.text[end..]);

        let mut case = parse_balanced(&patched, "<fallback>", "m").unwrap();
        let exporter = 1;
        case.value_mut()
            .loads_mut()
            .retain(|load| load.bus.0 != exporter);
        case.value_mut()
            .loads_mut()
            .push(powerio::Load::new(powerio::BusId(exporter), -4.0, 0.0));
        let coords: Coords = case
            .value()
            .buses()
            .iter()
            .enumerate()
            .map(|(i, b)| (b.id.0, (i as f64, 0.0)))
            .collect();
        let entry = build_entry("iso", "iso", case, coords, None, true, None).unwrap();

        let err = validate_deltas(&entry, &HashMap::from([(201usize, 1.0)])).unwrap_err();
        assert_eq!(err.status, StatusCode::BAD_REQUEST);
        assert!(err.message.contains("isolated"), "got: {}", err.message);

        validate_deltas(&entry, &HashMap::from([(exporter, 1.0)])).unwrap();
        assert!(validate_deltas(&entry, &HashMap::from([(exporter, -1.0)])).is_err());
    }

    #[tokio::test]
    async fn solve_stream_emits_solution_events() {
        let (status, headers, body) = get_raw("/api/cases/case200/solve?d=1:5").await;
        assert_eq!(status, StatusCode::OK);
        assert!(headers[CONTENT_TYPE]
            .to_str()
            .unwrap()
            .starts_with("text/event-stream"));
        let events: Vec<_> = body
            .lines()
            .filter_map(|line| line.strip_prefix("event:"))
            .map(str::trim)
            .collect();
        assert_eq!(events, ["status", "solution", "done"]);
        assert!(body.contains(r#""case":"case200""#));
        assert!(body.contains(r#""solve_ms":"#));
        assert!(body.contains(r#""prices":["#));
        assert!(!body.contains(r#""lmp":["#));
    }

    #[cfg(feature = "sensitivity")]
    #[tokio::test]
    async fn solve_stream_emits_sensitivity_when_requested() {
        let (status, headers, body) = get_raw("/api/cases/case200/solve?sens=1&d=1:5").await;
        assert_eq!(status, StatusCode::OK);
        assert!(headers[CONTENT_TYPE]
            .to_str()
            .unwrap()
            .starts_with("text/event-stream"));
        let events: Vec<_> = body
            .lines()
            .filter_map(|line| line.strip_prefix("event:"))
            .map(str::trim)
            .collect();
        assert_eq!(events, ["status", "solution", "sensitivity", "done"]);
        assert!(body.contains(r#""case":"case200""#));
        assert!(body.contains(r#""solve_ms":"#));
    }

    #[cfg(not(feature = "sensitivity"))]
    #[tokio::test]
    async fn solve_stream_rejects_sensitivity_without_feature() {
        let (status, body) = get("/api/cases/case200/solve?sens=1").await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert!(body["error"]
            .as_str()
            .unwrap()
            .contains("sensitivity disabled"));
    }

    #[cfg(feature = "acopf")]
    fn stream_events(body: &str) -> Vec<&str> {
        body.lines()
            .filter_map(|line| line.strip_prefix("event:"))
            .map(str::trim)
            .collect()
    }

    #[cfg(feature = "acopf")]
    /// The JSON data of every event named `name`.
    fn stream_data(body: &str, name: &str) -> Vec<serde_json::Value> {
        let mut current = None;
        let mut out = Vec::new();
        for line in body.lines() {
            if let Some(event) = line.strip_prefix("event:") {
                current = Some(event.trim().to_owned());
            } else if let Some(data) = line.strip_prefix("data:") {
                if current.as_deref() == Some(name) {
                    out.push(serde_json::from_str(data.trim()).unwrap());
                }
            }
        }
        out
    }

    #[test]
    fn stream_time_limit_is_capped_at_the_server_maximum() {
        let max = Duration::from_secs(30);
        assert_eq!(stream_time_limit(None, max).unwrap(), max);
        assert_eq!(stream_time_limit(Some(600.0), max).unwrap(), max);
        assert_eq!(
            stream_time_limit(Some(2.5), max).unwrap(),
            Duration::from_secs_f64(2.5)
        );
        assert_eq!(
            stream_time_limit(Some(1e-9), max).unwrap(),
            Duration::from_nanos(1)
        );
        for bad in [0.0, 1e-12, -1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(
                stream_time_limit(Some(bad), max).unwrap_err().status,
                StatusCode::BAD_REQUEST,
                "{bad}"
            );
        }
    }

    #[tokio::test]
    async fn solve_stream_refuses_options_outside_its_formulation() {
        for (path, expect) in [
            (
                "/api/cases/case200/solve?solver.time_limit_s=5",
                "applies to formulation=acopf",
            ),
            (
                "/api/cases/case200/solve?formulation=acopf&d=",
                "unedited case",
            ),
            (
                "/api/cases/case200/solve?formulation=acopf&solver.max_iterations=1",
                "unknown field",
            ),
            (
                "/api/cases/case200/solve?formulation=acopf&soft_limits=true",
                "unknown field",
            ),
            (
                "/api/cases/case200/solve?formulation=socwr",
                "runs dcopf or acopf, not socwr",
            ),
            (
                "/api/cases/case200/solve?formulation=acopf&solver.time_limit_s=0",
                "time_limit_s must be a positive number",
            ),
            (
                "/api/cases/case200/solve?formulation=acopf&solver.time_limit_s=1e-12",
                "time_limit_s must be at least one nanosecond",
            ),
        ] {
            let (status, body) = get(path).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{path}");
            assert!(
                body["error"].as_str().unwrap().contains(expect),
                "{path}: {body}"
            );
        }
    }

    #[cfg(not(feature = "acopf"))]
    #[tokio::test]
    async fn solve_stream_reports_ac_opf_missing_from_the_build() {
        let (status, body) = get("/api/cases/case200/solve?formulation=acopf").await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert!(body["error"].as_str().unwrap().contains("acopf feature"));
    }

    #[cfg(feature = "acopf")]
    #[tokio::test]
    async fn ac_opf_stream_sends_progress_then_the_solution() {
        let (status, _headers, body) = get_raw("/api/cases/case200/solve?formulation=acopf").await;
        assert_eq!(status, StatusCode::OK);
        let events = stream_events(&body);
        assert_eq!(events.first(), Some(&"status"), "{events:?}");
        assert_eq!(&events[events.len() - 2..], ["solution", "done"], "{body}");
        assert!(events[1..events.len() - 2].iter().all(|e| *e == "progress"));
        let progress = stream_data(&body, "progress");
        assert_eq!(progress[0]["event"], "phase", "{progress:?}");
        assert!(progress
            .iter()
            .all(|p| p["event"] == "phase" || p["event"] == "iteration"));
        let status = &stream_data(&body, "status")[0];
        assert_eq!(status["formulation"], "acopf");
        assert_eq!(status["time_limit_s"], 30.0);
        let solution = &stream_data(&body, "solution")[0];
        assert_eq!(solution["formulation"], "acopf");
        let vm = solution["vm"].as_array().unwrap();
        assert!(!vm.is_empty());
        assert_eq!(vm.len(), solution["va"].as_array().unwrap().len());
        assert!(vm.iter().all(|v| v["value"].as_f64().unwrap() > 0.0));
        let dispatch = solution["dispatch"].as_array().unwrap();
        assert!(!dispatch.is_empty());
        assert!(dispatch.iter().all(|g| g["mvar"].is_number()));
        assert_eq!(solution["case"], "case200");
    }

    #[cfg(feature = "acopf")]
    #[tokio::test]
    async fn ac_opf_stream_refuses_edits_and_sensitivities() {
        for path in [
            "/api/cases/case200/solve?formulation=acopf&d=1:5",
            "/api/cases/case200/solve?formulation=acopf&sens=1",
        ] {
            let (status, _) = get(path).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{path}");
        }
    }

    /// A stop is reported as its own event with the point, never as a
    /// solution. The observer stops the solve at its first iteration, so the
    /// stop does not depend on the runner's speed (a time limit too short to
    /// reach an iteration leaves no point).
    #[cfg(feature = "acopf")]
    #[tokio::test]
    async fn a_stopped_ac_opf_solve_is_its_own_event() {
        let entry = fallback_state().case("case200").unwrap();
        let instance = powerio::AcOpfInstance::from_network(entry.network.clone()).unwrap();
        let request = SolveRequest {
            formulation: tellegen::Problem::Acopf,
            ..Default::default()
        };
        let control = tellegen::SolveControl::new()
            .with_min_interval(Duration::ZERO)
            .with_observer(|event| match event {
                tellegen::SolveEvent::Iteration { .. } => tellegen::Flow::Stop,
                _ => tellegen::Flow::Continue,
            });
        let outcome = tokio::task::spawn_blocking(move || {
            tellegen::solve_ac_opf_instance_controlled(&instance, &request.into(), control)
        })
        .await
        .unwrap()
        .unwrap();
        let stopped = stopped_event(outcome).await;
        assert_eq!(stopped["reason"], "requested");
        assert!(stopped["iterations"].is_u64());
        assert!(stopped["max_violation"].as_f64().unwrap() >= 0.0);
        assert!(stopped["message"].as_str().unwrap().contains("cancelled"));
        assert_eq!(stopped["point"]["formulation"], "acopf");
        assert_eq!(stopped["point"]["status"], "stopped");
        assert!(stopped["feasible"].is_boolean());
        assert!(stopped["point"].get("lmp").is_none());
    }

    #[cfg(feature = "acopf")]
    #[tokio::test]
    async fn a_stop_before_the_first_iterate_leaves_the_point_unavailable() {
        let entry = fallback_state().case("case200").unwrap();
        let instance = powerio::AcOpfInstance::from_network(entry.network.clone()).unwrap();
        let request = SolveRequest {
            formulation: tellegen::Problem::Acopf,
            ..Default::default()
        };
        let control = tellegen::SolveControl::new().with_stop(Arc::new(AtomicBool::new(true)));
        let outcome =
            tellegen::solve_ac_opf_instance_controlled(&instance, &request.into(), control)
                .unwrap();
        let stopped = stopped_event(outcome).await;
        assert_eq!(stopped["reason"], "requested");
        for key in ["point", "max_violation", "feasible"] {
            assert_eq!(stopped.get(key), Some(&serde_json::Value::Null));
        }
    }

    #[cfg(feature = "acopf")]
    async fn stopped_event(outcome: tellegen::SolveOutcome) -> serde_json::Value {
        let (tx, mut rx) = mpsc::channel(8);
        send_ac_opf_outcome(&tx, "case200", Instant::now(), Ok(outcome)).await;
        drop(tx);
        let mut body = String::new();
        while let Some(Ok(event)) = rx.recv().await {
            let sse = Sse::new(tokio_stream::iter([Ok::<_, Infallible>(event)]));
            let bytes = to_bytes(sse.into_response().into_body(), usize::MAX)
                .await
                .unwrap();
            body.push_str(std::str::from_utf8(&bytes).unwrap());
        }
        assert_eq!(stream_events(&body), ["stopped", "done"], "{body}");
        assert_eq!(stream_data(&body, "done")[0]["ok"], false);
        stream_data(&body, "stopped").remove(0)
    }

    #[cfg(feature = "acopf")]
    #[test]
    fn progress_stops_the_solve_once_the_client_has_gone() {
        let (tx, rx) = mpsc::channel(1);
        let event = tellegen::SolveEvent::Phase {
            label: "base solve".into(),
        };
        assert_eq!(progress_flow(&tx, &event), tellegen::Flow::Continue);
        // A full channel drops the event and carries on.
        assert_eq!(progress_flow(&tx, &event), tellegen::Flow::Continue);
        drop(rx);
        assert_eq!(progress_flow(&tx, &event), tellegen::Flow::Stop);
    }

    #[tokio::test]
    async fn solve_stream_rejects_missing_bus() {
        let (status, body) = get("/api/cases/case200/solve?sens=999999").await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert!(body["error"].as_str().unwrap().contains("unknown bus"));
    }

    #[tokio::test]
    async fn fallback_requires_explicit_flag() {
        let err = match AppState::load(PathBuf::from("/definitely/no/tellegen/data"), false) {
            Ok(_) => panic!("fallback load should require TELLEGEN_ALLOW_FALLBACK=1"),
            Err(err) => err,
        };
        assert!(err.contains("TELLEGEN_ALLOW_FALLBACK=1"));
    }
    #[tokio::test]
    async fn calculate_rate_limits_before_reading_the_body() {
        let state = fallback_state();
        let post = |state: Arc<AppState>| async move {
            let response = router(state, None)
                .oneshot(
                    axum::http::Request::builder()
                        .method("POST")
                        .uri("/api/calculate")
                        .header("content-type", "application/json")
                        .header("x-forwarded-for", "198.51.100.20")
                        .extension(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 0))))
                        .body(Body::from("not json"))
                        .unwrap(),
                )
                .await
                .unwrap();
            let status = response.status();
            let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
            (
                status,
                serde_json::from_slice::<serde_json::Value>(&body).unwrap(),
            )
        };
        for _ in 0..DEFAULT_SOLVE_RATE_LIMIT_EVENTS {
            let (status, body) = post(state.clone()).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        }
        // The malformed body is never parsed once the client is over its limit.
        let (status, body) = post(state).await;
        assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{body}");
    }

    /// POST `body` to `/api/calculate`, optionally declaring a `Content-Length`.
    async fn post_calculate(
        state: Arc<AppState>,
        body: Body,
        declared_length: Option<u64>,
    ) -> (StatusCode, serde_json::Value) {
        let mut request = axum::http::Request::builder()
            .method("POST")
            .uri("/api/calculate")
            .header("content-type", "application/json")
            .header("x-forwarded-for", next_client())
            .extension(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 0))));
        if let Some(length) = declared_length {
            request = request.header("content-length", length);
        }
        let response = router(state, None)
            .oneshot(request.body(body).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        (status, serde_json::from_slice(&body).unwrap())
    }

    #[tokio::test]
    async fn calculate_refuses_a_declared_oversized_body_before_waiting_for_a_permit() {
        // Every permit is taken, so any request that waited for one would time out.
        let mut state = AppState::load(PathBuf::from("/definitely/no/tellegen/data"), true)
            .unwrap()
            .with_compute(true);
        state.solver_permits = Arc::new(Semaphore::new(0));
        state.solver_timeout = Duration::from_millis(50);
        let state = Arc::new(state);
        let (status, body) = post_calculate(
            state.clone(),
            Body::from("{}"),
            Some(settings::CALCULATE_BODY_LIMIT as u64 + 1),
        )
        .await;
        assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE, "{body}");
        // A body within the limit is read only once a permit is held: on the
        // saturated pool even a malformed one times out instead of being parsed.
        let (status, body) = post_calculate(state, Body::from("not json"), None).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
        assert!(body["error"].as_str().unwrap().contains("timed out"));
    }

    #[tokio::test]
    async fn calculate_refuses_an_undeclared_oversized_body() {
        const CHUNK: usize = 1024 * 1024;
        let chunks = settings::CALCULATE_BODY_LIMIT / CHUNK + 1;
        let stream = tokio_stream::iter(
            (0..chunks)
                .map(|_| Ok::<_, std::io::Error>(axum::body::Bytes::from(vec![b' '; CHUNK]))),
        );
        let (status, body) =
            post_calculate(fallback_state(), Body::from_stream(stream), None).await;
        assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE, "{body}");
    }

    async fn post_settings(
        state: Arc<AppState>,
        path: &str,
        value: serde_json::Value,
    ) -> (StatusCode, serde_json::Value) {
        let response = router(state, None)
            .oneshot(
                axum::http::Request::builder()
                    .method("POST")
                    .uri(path)
                    .header("content-type", "application/json")
                    .header("x-forwarded-for", next_client())
                    .extension(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 0))))
                    .body(Body::from(value.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status();
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        (status, serde_json::from_slice(&body).unwrap())
    }

    #[tokio::test]
    async fn common_settings_resolve_and_calculate_match_native_and_obey_compute_gate() {
        let request = serde_json::json!({"calculation":"mc_ac_pf","baseline":{"max_iterations":150},"overrides":{"damping":0.8}});
        let (status, resolved) = post_settings(
            compute_disabled_state(),
            "/api/settings/resolve",
            request.clone(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let native =
            tellegen::settings::resolve(&serde_json::from_value(request.clone()).unwrap()).unwrap();
        assert_eq!(resolved, serde_json::to_value(native).unwrap());
        let payload = serde_json::json!({"settings":request,"module_json":include_str!("../../../apps/web/tests/fixtures/mc-pf-browser/public/mc-pf-three-phase.pio.json")});
        let (status, _) =
            post_settings(compute_disabled_state(), "/api/calculate", payload.clone()).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        let (status, result) =
            post_settings(fallback_state(), "/api/calculate", payload.clone()).await;
        assert_eq!(status, StatusCode::OK, "{result}");
        let native =
            tellegen::settings::calculate(&serde_json::from_value(payload).unwrap(), None).unwrap();
        assert_eq!(result, serde_json::to_value(native).unwrap());
        let (status, error) = post_settings(
            fallback_state(),
            "/api/settings/resolve",
            serde_json::json!({"calculation":"dcopf","overrides":{"not_a_setting":1}}),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(error["error"]
            .as_str()
            .unwrap()
            .contains("unsupported setting"));
    }
}
