//! The browser adapter: it exports the tellegen engine to JavaScript.
//!
//! Every export here is a thin wrapper. The OPF math, sensitivities, edit semantics,
//! and display-coordinate helpers live in the [`tellegen`] engine crate; this crate
//! only crosses the wasm boundary — `JsValue`/string conversion, `JsError` mapping,
//! and the case file drop payload shapes the frontend reads. Case files never leave
//! the machine: parsing and solving happen here, in the browser.

use std::collections::{BTreeMap, HashSet};

use powerio::{Detection, JsonClass, PioValue, Source};
use serde::Serialize;
use tellegen::ir::{deserialize_module, serialize_module};
use tellegen::ErrorCode;
use wasm_bindgen::prelude::*;

use tellegen::geo::{
    apply_aux_substation_locations, lowered_coords, network_coords, spread_stacks,
};
use tellegen::substations::{group_for_display, Substation};

mod alloc_stats;
#[cfg(feature = "contingency")]
mod contingency;
#[cfg(feature = "contingency")]
pub use contingency::{parse_contingency_list, ContingencyStudy};

/// The contingency worker checks its wire version before accepting a case.
#[wasm_bindgen]
pub fn contingency_protocol() -> u32 {
    if cfg!(feature = "contingency") {
        1
    } else {
        0
    }
}

#[cfg(feature = "sensitivity")]
#[cfg_attr(
    not(feature = "powerio-collections"),
    path = "collection_unavailable.rs"
)]
mod collection;
#[cfg(feature = "sensitivity")]
pub use collection::CaseCollection;

/// Whether this build includes the bounded ZIP/folder acquisition backend.
#[wasm_bindgen]
pub fn collection_supported() -> bool {
    cfg!(feature = "powerio-collections")
}
mod dist;
mod dist_export;
pub use dist_export::DistExport;
mod geo;
mod outputs;

/// JSON schemas for the browser adapter's serialized responses.
#[cfg(all(feature = "schema", feature = "conic", feature = "synth"))]
pub fn output_schema() -> serde_json::Value {
    outputs::schema()
}

#[cfg(any(feature = "mc-pf", feature = "powerio-collections"))]
mod files;
#[cfg(feature = "rms")]
pub mod rms;
#[cfg(feature = "mc-pf")]
mod simulation;
#[cfg(feature = "synth")]
mod synth;

/// Whether this build carries the RMS dynamic simulation.
#[wasm_bindgen]
pub fn rms_supported() -> bool {
    cfg!(feature = "rms")
}

/// Whether this build carries the experimental RMS tools (small-signal
/// analysis, default dynamics, DYR parameters).
#[wasm_bindgen]
pub fn rms_experimental_supported() -> bool {
    cfg!(feature = "rms-experimental")
}

const MAX_INPUT_BYTES: usize = 128 * 1024 * 1024;
const INPUT_TOO_LARGE: &str = "input exceeds 128 MiB limit";

/// The JS `Error` an export throws: `message` unchanged, plus a `code`
/// property holding one of [`ErrorCode`]'s wire names when the class of the
/// failure is known. Callers branch on `error.code`, not on the message text.
fn thrown(code: Option<ErrorCode>, message: &str) -> JsValue {
    let error = js_sys::Error::new(message);
    if let Some(code) = code {
        // Setting a property on a fresh Error cannot fail; if it ever did,
        // the error would still be thrown with its message.
        let _ = js_sys::Reflect::set(
            &error,
            &JsValue::from_str("code"),
            &JsValue::from_str(code.as_str()),
        );
    }
    error.into()
}

/// An error from an engine call that reports a plain message. The code comes
/// from the engine's own reading of its fixed phrases, and is left off when
/// the message matches none.
fn jserr(e: impl std::fmt::Display) -> JsValue {
    let message = e.to_string();
    thrown(ErrorCode::from_message(&message), &message)
}

/// An error whose class is known where it is raised.
fn jserr_code(code: ErrorCode, e: impl std::fmt::Display) -> JsValue {
    thrown(Some(code), &e.to_string())
}

/// An engine error that already carries its code.
fn engine_err(e: tellegen::EngineError) -> JsValue {
    thrown(Some(e.code), &e.message)
}

fn ensure_input_len(byte_len: usize) -> Result<(), &'static str> {
    if byte_len > MAX_INPUT_BYTES {
        Err(INPUT_TOO_LARGE)
    } else {
        Ok(())
    }
}

/// Reject an oversized payload. Note where this runs: wasm-bindgen has already
/// malloc'd and copied the argument into linear memory by the time the export
/// body is entered, so on the browser path the caller-side check in
/// `packages/engine/src/input-limit.ts` is what actually bounds the allocation.
/// This one bounds native and non-JS callers, and keeps the limit in one place
/// if the JS check is ever bypassed.
fn ensure_input_bytes(bytes: &[u8]) -> Result<(), JsValue> {
    ensure_input_len(bytes.len()).map_err(|e| jserr_code(ErrorCode::InvalidInput, e))
}

/// Text counterpart of [`ensure_input_bytes`]. The string entry points sit
/// beside byte ones that were already bounded; an embedder handing us a huge
/// document as text should hit the same wall.
fn ensure_input_text(text: &str) -> Result<(), JsValue> {
    ensure_input_len(text.len()).map_err(|e| jserr_code(ErrorCode::InvalidInput, e))
}

fn source_format_id(format: &str) -> Result<powerio::FormatId, String> {
    let info = powerio::resolve_format(format)
        .ok_or_else(|| format!("unknown PowerIO format {format:?}"))?;
    powerio::FormatId::new(info.token).map_err(|error| error.to_string())
}

#[derive(Debug)]
struct JsonDropClassification {
    kind: outputs::JsonKind,
    format: Option<&'static str>,
}

#[derive(Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "kind", rename_all = "lowercase")]
enum JsonClassificationOutput<'a> {
    Module { format: () },
    Transmission { format: &'a str },
    Distribution { format: &'a str },
    Ambiguous { format: () },
    Unknown { format: () },
}

impl Serialize for JsonDropClassification {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use outputs::JsonKind;
        let output = match (&self.kind, self.format) {
            (JsonKind::Module, None) => JsonClassificationOutput::Module { format: () },
            (JsonKind::Transmission, Some(format)) => {
                JsonClassificationOutput::Transmission { format }
            }
            (JsonKind::Distribution, Some(format)) => {
                JsonClassificationOutput::Distribution { format }
            }
            (JsonKind::Ambiguous, None) => JsonClassificationOutput::Ambiguous { format: () },
            (JsonKind::Unknown, None) => JsonClassificationOutput::Unknown { format: () },
            _ => {
                return Err(serde::ser::Error::custom(
                    "JSON classification format disagrees with kind",
                ))
            }
        };
        output.serialize(serializer)
    }
}

#[cfg(feature = "sensitivity")]
#[derive(Debug)]
struct IngestedJsonDrop {
    kind: outputs::JsonKind,
    format: Option<&'static str>,
    payload: serde_json::Value,
}

#[cfg(feature = "sensitivity")]
#[derive(Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "kind", rename_all = "lowercase")]
enum JsonDropOutput<'a> {
    Module {
        format: (),
        #[cfg_attr(feature = "schema", schemars(with = "outputs::IngestShape<'static>"))]
        payload: &'a serde_json::Value,
    },
    Transmission {
        format: &'a str,
        #[cfg_attr(
            feature = "schema",
            schemars(with = "outputs::WithModuleText<outputs::BalancedIngest<'static>>")
        )]
        payload: &'a serde_json::Value,
    },
    Distribution {
        format: &'a str,
        #[cfg_attr(feature = "schema", schemars(with = "outputs::DistributionIngest"))]
        payload: &'a serde_json::Value,
    },
    Ambiguous {
        format: (),
        payload: (),
    },
    Unknown {
        format: (),
        payload: (),
    },
}

#[cfg(feature = "sensitivity")]
impl Serialize for IngestedJsonDrop {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use outputs::JsonKind;
        let output = match (&self.kind, self.format) {
            (JsonKind::Module, None) => JsonDropOutput::Module {
                format: (),
                payload: &self.payload,
            },
            (JsonKind::Transmission, Some(format)) => JsonDropOutput::Transmission {
                format,
                payload: &self.payload,
            },
            (JsonKind::Distribution, Some(format)) => JsonDropOutput::Distribution {
                format,
                payload: &self.payload,
            },
            (JsonKind::Ambiguous, None) if self.payload.is_null() => JsonDropOutput::Ambiguous {
                format: (),
                payload: (),
            },
            (JsonKind::Unknown, None) if self.payload.is_null() => JsonDropOutput::Unknown {
                format: (),
                payload: (),
            },
            _ => {
                return Err(serde::ser::Error::custom(
                    "JSON drop fields disagree with kind",
                ))
            }
        };
        output.serialize(serializer)
    }
}

/// Read a `.pio.json` stored module from dropped bytes. powerio names the
/// document in its own errors, so no prefix here.
fn read_module_bytes(bytes: &[u8]) -> Result<powerio::PioModule<powerio::PioValue>, String> {
    let text = std::str::from_utf8(bytes)
        .map_err(|_| "stored module document is not valid UTF-8".to_owned())?;
    deserialize_module(text)
}

fn with_module_json(
    payload: serde_json::Value,
    module: powerio::PioModule<PioValue>,
) -> Result<serde_json::Value, String> {
    outputs::WithModuleText {
        payload: with_module_metadata(payload, &module),
        module_json: serialize_module(&module)?,
    }
    .into_value()
}

/// The payload fields a module decides besides its serialized text.
fn with_module_metadata(
    mut payload: serde_json::Value,
    module: &powerio::PioModule<PioValue>,
) -> serde_json::Value {
    mark_generated_coords(&mut payload, module);
    set_declared_formulation(&mut payload, module.value());
    payload
}

fn set_declared_formulation(payload: &mut serde_json::Value, value: &PioValue) {
    let formulation = match value {
        PioValue::AcPfInstance(_) => "acpf",
        // Ingestion does not enable the optional solver. The host must probe
        // the separate AC OPF worker before solving this retained instance.
        PioValue::AcOpfInstance(_) => "acopf",
        _ => return,
    };
    payload["formulation"] = serde_json::json!(formulation);
}

/// History entry a tellegen-synth module records (`tellegen_synth::HISTORY_NAME`).
const SYNTH_HISTORY_NAME: &str = "tellegen-synth.generate";

/// Add `coords_method: "generated"` to a payload whose `synthetic`
/// coordinates a generator sited on real geography, as the module's history
/// records, so the panel does not call them a topology layout. Tellegen's own
/// stamped layouts record no such step.
fn mark_generated_coords<T>(payload: &mut serde_json::Value, module: &powerio::PioModule<T>) {
    if payload["coords_kind"] == "synthetic"
        && module
            .history()
            .iter()
            .any(|entry| entry.name() == SYNTH_HISTORY_NAME)
    {
        payload["coords_method"] = serde_json::json!("generated");
    }
}

/// The balanced network owned by a stored value that can start a browser
/// Study in this build. The original dynamic module remains the Study input;
/// this borrow supplies only the render payload.
fn balanced_study_network(value: &PioValue) -> Option<&powerio::BalancedNetwork> {
    match value {
        PioValue::BalancedNetwork(network) => Some(network),
        PioValue::DcOpfInstance(instance) => Some(instance.network()),
        PioValue::AcPfInstance(instance) => Some(instance.network()),
        PioValue::AcOpfInstance(instance) => Some(instance.network()),
        _ => None,
    }
}

/// Classify a dropped JSON byte buffer through powerio's one routing table —
/// classification copies powerio's rule and invents nothing. A stored module
/// is followed by the strict module reader so the caller learns whether the
/// payload is viewable without decoding in JS. The TS drop-classify layer must
/// mirror these kinds: `module` beside powerio's families.
fn classify_json_drop_value(bytes: &[u8]) -> Result<JsonDropClassification, String> {
    let classification = powerio::classify_json_bytes(bytes);
    if classification == JsonClass::Module {
        let module = read_module_bytes(bytes)?;
        return if balanced_study_network(module.value()).is_some()
            || dist::is_viewable_module_value(module.value())
        {
            Ok(JsonDropClassification {
                kind: outputs::JsonKind::Module,
                format: None,
            })
        } else {
            Err(format!(
                "stored module holds {}, which tellegen cannot view",
                module.value().type_name()
            ))
        };
    }

    let format = match classification {
        JsonClass::Case(Detection::Known(format)) => Some(format.name()),
        _ => None,
    };
    Ok(JsonDropClassification {
        kind: classification.family().try_into()?,
        format,
    })
}

/// Classify JSON bytes for the browser drop router. Invalid UTF-8 is never
/// replaced; it follows powerio's unknown classification.
#[wasm_bindgen]
pub fn classify_json(bytes: &[u8]) -> Result<String, JsValue> {
    ensure_input_bytes(bytes)?;
    install_panic_hook();
    serde_json::to_string(&classify_json_drop_value(bytes).map_err(jserr)?).map_err(jserr)
}

/// Classify and ingest one dropped JSON byte buffer. Known inputs return their
/// render-ready payload; ambiguous and unknown documents return a null payload
/// so the caller can request an explicit format without decoding the bytes a
/// second time. A stored module is read once and its value routed to the
/// balanced or multiconductor view. The TS drop-classify layer must mirror
/// the kinds (`module` and powerio's families).
#[cfg(feature = "sensitivity")]
#[wasm_bindgen]
pub fn ingest_json_drop(bytes: &[u8]) -> Result<String, JsValue> {
    ensure_input_bytes(bytes)?;
    install_panic_hook();
    serde_json::to_string(&ingest_json_drop_value(bytes).map_err(jserr)?).map_err(jserr)
}

/// [`ingest_json_drop`] that keeps a multiconductor module in the engine
/// instead of serializing it into the payload. A balanced drop is unchanged:
/// it still carries `module_json` and retains nothing.
#[cfg(feature = "sensitivity")]
#[wasm_bindgen]
pub fn ingest_json_drop_retained(bytes: &[u8]) -> Result<RetainedIngest, JsValue> {
    ensure_input_bytes(bytes)?;
    install_panic_hook();
    let (drop, module) = ingest_json_drop_parts(bytes, true).map_err(jserr)?;
    Ok(RetainedIngest {
        payload: serde_json::to_string(&drop).map_err(jserr)?,
        input: module.map(McInput::retain),
    })
}

#[cfg(feature = "sensitivity")]
fn ingest_json_drop_value(bytes: &[u8]) -> Result<IngestedJsonDrop, String> {
    ingest_json_drop_parts(bytes, false).map(|(drop, _)| drop)
}

/// Route one JSON drop. With `retain`, a multiconductor module comes back
/// beside the payload rather than serialized inside it.
#[cfg(feature = "sensitivity")]
fn ingest_json_drop_parts(
    bytes: &[u8],
    retain: bool,
) -> Result<(IngestedJsonDrop, Option<powerio::PioModule<PioValue>>), String> {
    let mut retained = None;
    let mut multiconductor = |parts: (serde_json::Value, powerio::PioModule<PioValue>)| {
        retained = Some(parts.1);
        parts.0
    };
    let classification = powerio::classify_json_bytes(bytes);
    let (kind, format, payload) = match classification {
        JsonClass::Module => {
            let module = read_module_bytes(bytes)?;
            let diagnostics = module.diagnostics().to_vec();
            let payload = if let Some(network) = balanced_study_network(module.value()) {
                let mut payload = ingest_value(network, &diagnostics, Vec::new(), None)?;
                mark_generated_coords(&mut payload, &module);
                set_declared_formulation(&mut payload, module.value());
                let module_json = std::str::from_utf8(bytes)
                    .map_err(|_| "stored module document is not valid UTF-8".to_owned())?;
                payload
                    .as_object_mut()
                    .ok_or("balanced module ingest payload is not an object")?
                    .insert(
                        "module_json".to_owned(),
                        serde_json::Value::String(module_json.to_owned()),
                    );
                payload
            } else if dist::is_viewable_module_value(module.value()) {
                if retain {
                    multiconductor(dist::ingest_dist_module_retained(module)?)
                } else {
                    dist::ingest_dist_module_value(module)?
                }
            } else {
                return Err(format!(
                    "stored module holds {}, which tellegen cannot view",
                    module.value().type_name()
                ));
            };
            ("module", None, payload)
        }
        JsonClass::Case(Detection::Known(format)) => {
            let kind = classification.family();
            let payload = match kind {
                "transmission" => ingest_case_value(bytes, format.name())?,
                "distribution" if retain => {
                    multiconductor(dist::ingest_dist_bytes_retained(bytes, format.name())?)
                }
                "distribution" => dist::ingest_dist_bytes_value(bytes, format.name())?,
                _ => return Err(format!("unsupported JSON family '{kind}'")),
            };
            (kind, Some(format.name()), payload)
        }
        JsonClass::Case(Detection::Ambiguous) => ("ambiguous", None, serde_json::Value::Null),
        JsonClass::Case(Detection::Unknown) => ("unknown", None, serde_json::Value::Null),
    };

    let drop = IngestedJsonDrop {
        kind: kind.try_into()?,
        format,
        payload,
    };
    Ok((drop, retained))
}

/// Route Rust panics to `console.error` (with a JS stack) once. Without this a wasm panic
/// surfaces only as the opaque `unreachable` trap; with it the engine's panic message — the
/// real failure — is visible in the browser console and in the `JsError` chain. Every
/// `#[wasm_bindgen]` entry point installs it, including the ones outside `sensitivity`:
/// dropping a case file is often the first thing a session does, so that is exactly where
/// an unexplained trap costs the most.
fn install_panic_hook() {
    use std::sync::Once;
    static HOOK: Once = Once::new();
    HOOK.call_once(console_error_panic_hook::set_once);
}

/// For a file drop, give PowerIO the suffix on an anonymous source.
/// Programmatic callers may instead supply an explicit format token.
fn parse_case_module(
    bytes: &[u8],
    format: &str,
) -> Result<powerio::PioModule<powerio::BalancedNetwork>, String> {
    let source = if let Some(suffix) = format.strip_prefix('.') {
        if suffix.is_empty() || !suffix.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return Err("invalid file extension".into());
        }
        Source::from_memory(format!("<case>.{suffix}"), bytes.to_vec())
            .map_err(|e| e.to_string())?
    } else {
        Source::from_memory("<case>", bytes.to_vec())
            .map_err(|e| e.to_string())?
            .with_format(source_format_id(format)?)
    };
    let module = powerio::parse(source).map_err(|e| e.to_string())?;
    tellegen::ir::balanced_module(module)
}

/// Parse a case file (MATPOWER, PSS/E RAW, PowerWorld aux, PowerModels or
/// egret JSON) and return `{"network": ..., "diagnostics": [...]}` as JSON.
///
/// Takes the upload's bytes, not decoded text: powerio refuses a text format
/// whose bytes are not UTF-8, where a browser side `File.text()` would have
/// replaced each offending byte with U+FFFD and parsed on. It also reaches
/// PowerWorld `.pwb`, which has no text form at all.
#[wasm_bindgen]
pub fn parse_case(bytes: &[u8], format: &str) -> Result<String, JsValue> {
    ensure_input_bytes(bytes)?;
    install_panic_hook();
    let module = parse_case_module(bytes, format).map_err(jserr)?;
    let network = serde_json::to_value(module.value()).map_err(jserr)?;
    serde_json::to_string(&serde_json::json!({
        "network": network,
        "diagnostics": module.diagnostics(),
    }))
    .map_err(jserr)
}

/// The stateless solve front door: a retained PowerIO module and a
/// [`tellegen::SolveRequest`] JSON in, a [`tellegen::SolveOutput`] JSON out (the
/// `SolveResponse` fields plus `objective_kind` for an OPF). One-shot callers only;
/// the reactive hot path is the [`Study`].
#[wasm_bindgen]
pub fn solve_module(module_json: &str, request_json: &str) -> Result<String, JsValue> {
    install_panic_hook();
    tellegen::solve_module_output_json(module_json, request_json).map_err(engine_err)
}

/// Export the selected balanced network without constructing another optimizer.
#[cfg(feature = "sensitivity")]
#[wasm_bindgen]
pub fn export_network_case(
    module_json: &str,
    edits_json: &str,
    format: &str,
) -> Result<String, JsValue> {
    export_network(module_json, edits_json, format, None)
}

/// Save settings without parsing and rewriting the source module in JavaScript.
#[cfg(feature = "sensitivity")]
#[wasm_bindgen]
pub fn export_network_case_with_settings(
    module_json: &str,
    edits_json: &str,
    format: &str,
    settings_json: &str,
) -> Result<String, JsValue> {
    ensure_input_text(settings_json)?;
    export_network(module_json, edits_json, format, Some(settings_json))
}

#[cfg(feature = "sensitivity")]
fn export_network(
    module_json: &str,
    edits_json: &str,
    format: &str,
    settings: Option<&str>,
) -> Result<String, JsValue> {
    ensure_input_text(module_json)?;
    ensure_input_text(edits_json)?;
    ensure_input_text(format)?;
    install_panic_hook();
    let invalid = |e: serde_json::Error| {
        engine_err(tellegen::EngineError::new(
            tellegen::ErrorCode::InvalidRequest,
            e.to_string(),
        ))
    };
    let edits = serde_json::from_str(edits_json).map_err(invalid)?;
    let result = match settings {
        Some(text) => tellegen::study::export_network_case_with_settings(
            module_json,
            &edits,
            format,
            &serde_json::from_str(text).map_err(invalid)?,
        ),
        None => tellegen::study::export_network_case(module_json, &edits, format),
    }
    .map_err(engine_err)?;
    serde_json::to_string(&result).map_err(jserr)
}

/// Optimize explicitly curtailable demand in a separate calculation. The
/// ordinary solve and its price output remain independent of this objective.
#[wasm_bindgen]
pub fn optimize_load_service(
    module_json: &str,
    request_json: &str,
    policy_json: &str,
) -> Result<String, JsValue> {
    install_panic_hook();
    tellegen::load_service::optimize_json(module_json, request_json, policy_json)
        .map_err(engine_err)
}

/// Solve a raw BMOPF multiconductor constant-power case.  The parser and
/// fixed-point implementation remain in the engine crate; this export only
/// performs the bounded text/JSON conversion at the browser boundary.
#[cfg(feature = "mc-pf")]
#[wasm_bindgen]
pub fn solve_mc_bmopf(text: &str, options_json: &str) -> Result<String, JsValue> {
    ensure_input_text(text)?;
    ensure_input_text(options_json)?;
    install_panic_hook();
    let options = if options_json.trim().is_empty() {
        tellegen::McPfOptions::default()
    } else {
        serde_json::from_str(options_json).map_err(jserr)?
    };
    tellegen::solve_bmopf_json(text, &options).map_err(jserr)
}

/// Explicitly prepare a source-covered subset while retaining the full input.
#[cfg(feature = "mc-pf")]
#[wasm_bindgen]
pub fn prepare_mc_energized_network(module_json: &str) -> Result<String, JsValue> {
    ensure_input_text(module_json)?;
    install_panic_hook();
    tellegen::prepare_mc_energized_network_json(module_json).map_err(jserr)
}

/// Create an independent case using written taps and capacitor states.
#[cfg(feature = "mc-pf")]
#[wasm_bindgen]
pub fn prepare_mc_fixed_controls(module_json: &str) -> Result<String, JsValue> {
    ensure_input_text(module_json)?;
    install_panic_hook();
    let module = crate::read_module_bytes(module_json.as_bytes()).map_err(jserr)?;
    let prepared = tellegen::prepare_mc_fixed_controls(&module).map_err(jserr)?;
    dist::ingest_dist_module_value(prepared)
        .map(|value| value.to_string())
        .map_err(jserr)
}

/// Solve a stored PowerIO multiconductor module. This accepts the portable
/// module form used by browser persistence in addition to raw BMOPF text.
#[cfg(feature = "mc-pf")]
#[wasm_bindgen]
pub fn solve_mc_module(module_json: &str, options_json: &str) -> Result<String, JsValue> {
    ensure_input_text(module_json)?;
    ensure_input_text(options_json)?;
    install_panic_hook();
    let options = if options_json.trim().is_empty() {
        tellegen::McPfOptions::default()
    } else {
        serde_json::from_str(options_json).map_err(jserr)?
    };
    tellegen::solve_mc_module_json(module_json, &options).map_err(jserr)
}

/// Solve a supported multiconductor Study input and return a self-contained,
/// replayable snapshot containing the typed input, PowerIO solution module, and
/// terminal-aware result view.
#[cfg(feature = "mc-pf")]
#[wasm_bindgen]
pub fn solve_mc_study(
    module_json: &str,
    study_id: &str,
    study_title: &str,
    options_json: &str,
) -> Result<String, JsValue> {
    ensure_input_text(module_json)?;
    ensure_input_text(options_json)?;
    install_panic_hook();
    let options: tellegen::McPfOptions = serde_json::from_str(options_json).map_err(jserr)?;
    tellegen::solve_mc_study_json(module_json, study_id, study_title, &options).map_err(jserr)
}

/// A retained fixed-point current-injection session. The prepared network,
/// sparse LU, and last converged voltage remain in this WASM object across
/// load edits. Ordinary edits return the compact summary; detailed terminal
/// and equipment values are fetched on demand.
#[cfg(feature = "mc-pf")]
#[wasm_bindgen]
pub struct McPfSession(tellegen::McPfSession);

#[cfg(all(feature = "mc-pf", target_arch = "wasm32"))]
#[wasm_bindgen]
extern "C" {
    // A global in both window and worker scopes.
    #[wasm_bindgen(js_namespace = performance, js_name = now)]
    fn performance_now() -> f64;
}

/// Time solve phases with the host's monotonic clock; `Instant` is
/// unavailable on wasm32-unknown-unknown.
#[cfg(feature = "mc-pf")]
fn install_profile_clock() {
    #[cfg(target_arch = "wasm32")]
    {
        let _ = tellegen::set_mc_pf_profile_clock(performance_now);
    }
}

#[cfg(feature = "mc-pf")]
#[wasm_bindgen]
impl McPfSession {
    #[wasm_bindgen(constructor)]
    pub fn new(module_json: &str, options_json: &str) -> Result<McPfSession, JsValue> {
        ensure_input_text(module_json)?;
        ensure_input_text(options_json)?;
        install_panic_hook();
        install_profile_clock();
        let options = if options_json.trim().is_empty() {
            tellegen::McPfOptions::default()
        } else {
            serde_json::from_str(options_json).map_err(jserr)?
        };
        tellegen::McPfSession::from_module_json(module_json, options)
            .map(McPfSession)
            .map_err(jserr)
    }

    /// Create a session from a module the engine already holds. The network
    /// is shared with `input`, and no IR text is read or written.
    pub fn from_input(input: &McInput, options_json: &str) -> Result<McPfSession, JsValue> {
        ensure_input_text(options_json)?;
        install_panic_hook();
        install_profile_clock();
        let options = if options_json.trim().is_empty() {
            tellegen::McPfOptions::default()
        } else {
            serde_json::from_str(options_json).map_err(jserr)?
        };
        tellegen::McPfSession::from_module(&input.0, options)
            .map(McPfSession)
            .map_err(jserr)
    }

    /// The current edited input as a module kept in the engine, the
    /// counterpart of [`McPfSession::input_module`] that writes no IR text.
    pub fn input(&self) -> Result<McInput, JsValue> {
        self.0.input_module().map(McInput).map_err(jserr)
    }

    /// The compact summary of the current operating point (constant size).
    pub fn summary(&self) -> Result<String, JsValue> {
        serde_json::to_string(self.0.summary()).map_err(jserr)
    }

    /// The complete terminal and equipment result, built on demand. Its size
    /// grows with the network; the interactive path uses `summary`/`detail`.
    pub fn result(&self) -> Result<String, JsValue> {
        serde_json::to_string(&self.0.build_result().map_err(jserr)?).map_err(jserr)
    }

    /// The complete result as packed columns (see [`McPfResultBuffers`]), for
    /// whole-network views: a few typed arrays instead of the JSON of
    /// [`McPfSession::result`], which grows by an object per port.
    pub fn result_tables(&self) -> Result<McPfResultBuffers, JsValue> {
        Ok(McPfResultBuffers::pack(
            self.0.result_tables().map_err(jserr)?,
        ))
    }

    /// Editable load branches with base and current P/Q values.
    pub fn load_branches(&self) -> Result<String, JsValue> {
        serde_json::to_string(&self.0.load_branches()).map_err(jserr)
    }

    /// Replace the absolute branch-power edit state, solve with the retained
    /// factorization and previous converged voltage, and return the summary.
    pub fn replace_load_powers(&mut self, edits_json: &str) -> Result<String, JsValue> {
        ensure_input_text(edits_json)?;
        let edits: Vec<tellegen::McLoadPowerEdit> = serde_json::from_str(edits_json)
            .map_err(|error| jserr(format!("bad multiconductor load edits JSON: {error}")))?;
        let summary = self.0.replace_load_powers(&edits).map_err(jserr)?;
        serde_json::to_string(summary).map_err(jserr)
    }

    /// Terminal identities as `[bus, terminal]` pairs in calculation order.
    /// They never change for a session, so a host fetches them once.
    pub fn terminal_ids(&self) -> Result<String, JsValue> {
        serde_json::to_string(self.0.terminal_ids()).map_err(jserr)
    }

    /// Terminal voltages as interleaved `[re, im]` volts (a `Float64Array`).
    pub fn terminal_voltages(&self) -> Vec<f64> {
        self.0.terminal_voltages()
    }

    /// Currents injected into the network as interleaved `[re, im]` amperes.
    pub fn terminal_currents(&self) -> Vec<f64> {
        self.0.terminal_currents()
    }

    /// One bounded page of terminal and equipment values for a bus or element.
    pub fn detail(&self, query_json: &str) -> Result<String, JsValue> {
        ensure_input_text(query_json)?;
        let query: tellegen::McPfDetailQuery = serde_json::from_str(query_json)
            .map_err(|error| jserr(format!("bad multiconductor detail query JSON: {error}")))?;
        serde_json::to_string(&self.0.detail(&query).map_err(jserr)?).map_err(jserr)
    }

    /// Phase timings of the most recent solve.
    pub fn profile(&self) -> Result<String, JsValue> {
        serde_json::to_string(&self.0.profile()).map_err(jserr)
    }

    /// Phase timings of the session's parse, preparation, factorization, and first solve.
    pub fn cold_profile(&self) -> Result<String, JsValue> {
        serde_json::to_string(&self.0.cold_profile()).map_err(jserr)
    }

    /// Edited networks materialized for portable output; ordinary edits build none.
    pub fn materialization_count(&self) -> usize {
        self.0.materialization_count()
    }

    /// Materialize the current edited input as PowerIO IR.
    pub fn input_module(&self) -> Result<String, JsValue> {
        self.0.input_module_json().map_err(jserr)
    }

    /// Save the current edited point and result without re-solving.
    pub fn snapshot(&self, study_id: &str, study_title: &str) -> Result<String, JsValue> {
        ensure_input_text(study_id)?;
        ensure_input_text(study_title)?;
        let snapshot = self.0.snapshot(study_id, study_title).map_err(jserr)?;
        // The session constructs this from its current typed input and
        // converged result. Avoid the replay validator here: it prepares a
        // separate network and would defeat retained-factor interaction.
        serde_json::to_string(&snapshot).map_err(jserr)
    }
}

/// [`tellegen::McPfResultTables`] packed into one index and one value array,
/// so the host moves two buffers instead of sixteen columns. With `t` terminals,
/// `p` ports, and `s` source reactions (from `counts`), `indices` holds
/// terminal bus and terminal name (`t` each), port element, kind, branch, bus,
/// and terminal (`p` each), then source name and terminal (`s` each).
/// `values` holds interleaved `[re, im]` terminal voltage, current, and power
/// (`2t` each), port current and power (`2p` each), then source current and
/// power (`2s` each). Each part is taken once; then `free()` the object.
#[cfg(feature = "mc-pf")]
#[wasm_bindgen]
pub struct McPfResultBuffers {
    metadata: String,
    counts: Vec<u32>,
    strings: Vec<String>,
    indices: Vec<u32>,
    values: Vec<f64>,
}

#[cfg(feature = "mc-pf")]
impl McPfResultBuffers {
    fn pack(tables: tellegen::McPfResultTables) -> Self {
        let metadata = serde_json::to_string(&tellegen::mc_pf::McPfResultMetadata {
            load_model: &tables.load_model,
            network_scope: &tables.network_scope,
            excluded_islands: &tables.excluded_islands,
        })
        .expect("result metadata is JSON");
        let counts = [
            tables.iterations,
            tables.terminal_count(),
            tables.port_count(),
            tables.source_count(),
        ]
        .map(|count| count as u32)
        .to_vec();
        let tellegen::McPfResultTables {
            strings,
            terminal_bus,
            terminal_name,
            terminal_voltage,
            terminal_current,
            terminal_power,
            port_element,
            port_kind,
            port_branch,
            port_bus,
            port_terminal,
            port_current,
            port_power,
            source_name,
            source_terminal,
            source_current,
            source_power,
            ..
        } = tables;
        let index_columns = [
            terminal_bus,
            terminal_name,
            port_element,
            port_kind,
            port_branch,
            port_bus,
            port_terminal,
            source_name,
            source_terminal,
        ];
        let value_columns = [
            terminal_voltage,
            terminal_current,
            terminal_power,
            port_current,
            port_power,
            source_current,
            source_power,
        ];
        Self {
            metadata,
            counts,
            strings,
            indices: index_columns.concat(),
            values: value_columns.concat(),
        }
    }
}

#[cfg(feature = "mc-pf")]
#[wasm_bindgen]
impl McPfResultBuffers {
    /// Load-model qualification and excluded-network provenance as JSON.
    pub fn metadata(&self) -> String {
        self.metadata.clone()
    }

    /// Iterations, terminals, ports, and source reactions.
    pub fn counts(&self) -> Vec<u32> {
        self.counts.clone()
    }

    /// The names the index array refers to, as a JSON array.
    pub fn take_strings(&mut self) -> Result<String, JsValue> {
        serde_json::to_string(&std::mem::take(&mut self.strings)).map_err(jserr)
    }

    pub fn take_indices(&mut self) -> Vec<u32> {
        std::mem::take(&mut self.indices)
    }

    pub fn take_values(&mut self) -> Vec<f64> {
        std::mem::take(&mut self.values)
    }
}

#[derive(Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
struct MemoryStats {
    heap_live_bytes: usize,
    heap_peak_bytes: usize,
    linear_memory_bytes: usize,
}

/// Engine heap accounting: live and peak bytes held by the WASM allocator
/// (peak since the last reset) and the size of linear memory, which only
/// grows. Native builds report zeros.
#[wasm_bindgen]
pub fn memory_stats() -> String {
    serde_json::to_string(&MemoryStats {
        heap_live_bytes: alloc_stats::ALLOCATOR.live(),
        heap_peak_bytes: alloc_stats::ALLOCATOR.peak(),
        linear_memory_bytes: alloc_stats::linear_memory_bytes(),
    })
    .expect("memory stats serialize")
}

/// Start a new peak-heap window at the current live size.
#[wasm_bindgen]
pub fn reset_peak_memory() {
    alloc_stats::ALLOCATOR.reset_peak();
}

/// Validate and canonicalize a saved multiconductor Study snapshot without
/// re-solving it.
#[cfg(feature = "mc-pf")]
#[wasm_bindgen]
pub fn replay_mc_study(snapshot_json: &str) -> Result<String, JsValue> {
    ensure_input_text(snapshot_json)?;
    install_panic_hook();
    tellegen::replay_mc_study_json(snapshot_json).map_err(jserr)
}

/// Attach geographic or drawing positions to a saved multiconductor result.
#[cfg(feature = "mc-pf")]
#[wasm_bindgen]
pub fn apply_mc_study_geo(snapshot_json: &str, layer_geojson: &str) -> Result<String, JsValue> {
    ensure_input_text(snapshot_json)?;
    ensure_input_text(layer_geojson)?;
    install_panic_hook();
    let mut snapshot = tellegen::McStudySnapshot::from_json(snapshot_json).map_err(jserr)?;
    snapshot
        .apply_geo_layer(&geo::parse_layer(layer_geojson).map_err(jserr)?)
        .map_err(jserr)?;
    snapshot.to_json().map_err(jserr)
}

/// The capability matrix as JSON: which `(formulation, operand, parameter)` cells this
/// build supports, so the UI can populate menus and grey out the rest.
#[wasm_bindgen]
pub fn capabilities_json() -> String {
    tellegen::capabilities_json()
}

#[cfg(feature = "sensitivity")]
mod saved_study;

/// Create a portable application Study through the shared native controller.
#[cfg(feature = "sensitivity")]
#[wasm_bindgen]
pub fn study_document_create(request_json: &str) -> Result<String, JsValue> {
    install_panic_hook();
    let request = serde_json::from_str(request_json).map_err(jserr)?;
    tellegen::study_ops::create_study(request)
        .and_then(|bundle| bundle.serialize_validated())
        .map_err(jserr)
}

/// Validate and normalize a portable bundle without executing its contents.
#[cfg(feature = "sensitivity")]
#[wasm_bindgen]
pub fn study_document_import(bundle_json: &str) -> Result<String, JsValue> {
    install_panic_hook();
    tellegen::document::StudyBundle::import(bundle_json)
        .and_then(|bundle| bundle.serialize_validated())
        .map_err(jserr)
}

/// Execute a revision-checked Study operation and return the completed bundle.
#[cfg(feature = "sensitivity")]
#[wasm_bindgen]
pub async fn study_document_run(
    bundle_json: String,
    request_json: String,
    cancelled: js_sys::Function,
) -> Result<String, JsValue> {
    install_panic_hook();
    let mut bundle = tellegen::document::StudyBundle::import(&bundle_json).map_err(jserr)?;
    let request = serde_json::from_str(&request_json).map_err(jserr)?;
    let result = tellegen::study_ops::execute_study_async(&mut bundle, request, || {
        let cancelled = cancelled.clone();
        async move {
            let promise = js_sys::Promise::new(&mut |resolve, _| study_set_timeout(&resolve, 0));
            let _ = wasm_bindgen_futures::JsFuture::from(promise).await;
            cancelled
                .call0(&JsValue::NULL)
                .ok()
                .and_then(|value| value.as_bool())
                .unwrap_or(true)
        }
    })
    .await
    .map_err(jserr)?;
    serde_json::to_string(
        &serde_json::json!({ "bundle": bundle, "result": result.output(&bundle).map_err(jserr)? }),
    )
    .map_err(jserr)
}

#[cfg(feature = "sensitivity")]
#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_name = setTimeout)]
    fn study_set_timeout(callback: &js_sys::Function, milliseconds: i32);
}

// ---------------------------------------------------------------------------
// Stateful study (build once, solve many) — the reactive hot path
// ---------------------------------------------------------------------------

/// A retained handle over the engine, exported to JS. Construct once per PowerIO module;
/// then [`replace_edits`](Study::replace_edits)
/// solves exactly at an absolute edit state and [`preview_replacement`](Study::preview_replacement)
/// returns a first order linearization toward an absolute edit state.
///
/// Arguments and results are JSON in the engine's `Study` shapes: edits are a
/// `NetworkEdit[]` (e.g. `[{"kind":"add_load","bus":2,"p_mw":50}]`; the element key
/// also accepts a powerio row uid string when the source format carries uids,
/// e.g. `"bus":"buses:1"`), `preview` watches an
/// `Operand[]` (e.g. `[{"Price":"Active"}]`) and returns a `Preview`. `commit` takes the
/// edits plus a `SensRequest[]` of watched cells and returns `{ solution, iterations,
/// sensitivities }` — the committed [`SolveResponse`] plus the requested ∂operand/∂param
/// columns, computed in the *same* solve (no second round-trip). Only in the sensitivity
/// build (preview needs the differentiable path).
#[cfg(feature = "sensitivity")]
#[wasm_bindgen]
pub struct Study(tellegen::Study);

#[cfg(feature = "sensitivity")]
#[wasm_bindgen]
impl Study {
    /// Build a study over `module_json` for `formulation` (`"dcopf"` / `"acpf"`, and —
    /// in a build that includes them — `"socwr"` / `"acopf"`), solving the base case.
    /// Bare model JSON and unknown or unavailable formulations are rejected.
    #[wasm_bindgen(constructor)]
    pub fn new(
        module_json: &str,
        formulation: &str,
        options_json: Option<String>,
    ) -> Result<Study, JsValue> {
        install_panic_hook();
        ensure_input_text(module_json)?;
        if let Some(options) = &options_json {
            ensure_input_text(options)?;
        }
        let problem = parse_problem(formulation)?;
        let options = options_json
            .as_deref()
            .map(serde_json::from_str::<tellegen::StudyOptions>)
            .transpose()
            .map_err(jserr)?
            .unwrap_or_default();
        tellegen::Study::new_with_options(module_json, problem, options)
            .map(Study)
            .map_err(jserr)
    }

    /// Build with validated common settings, retained by later commits.
    pub fn with_settings(module_json: &str, request: &str) -> Result<Study, JsValue> {
        ensure_input_text(module_json)?;
        ensure_input_text(request)?;
        let request = serde_json::from_str(request).map_err(jserr)?;
        tellegen::Study::new_with_settings(module_json, &request)
            .map(Study)
            .map_err(jserr)
    }

    /// Build a study directly from a retained [`BalancedInput`] without
    /// serializing or deserializing PowerIO IR text across the wasm boundary.
    pub fn from_input(
        input: &BalancedInput,
        formulation: &str,
        options_json: Option<String>,
    ) -> Result<Study, JsValue> {
        install_panic_hook();
        if let Some(options) = &options_json {
            ensure_input_text(options)?;
        }
        let problem = parse_problem(formulation)?;
        let options = options_json
            .as_deref()
            .map(serde_json::from_str::<tellegen::StudyOptions>)
            .transpose()
            .map_err(jserr)?
            .unwrap_or_default();
        tellegen::Study::from_dynamic_module_with_options(input.0.clone(), problem, options)
            .map(Study)
            .map_err(jserr)
    }

    /// Build a study directly from a retained [`BalancedInput`] with validated
    /// common settings, avoiding a PowerIO IR JSON round-trip.
    pub fn from_input_with_settings(
        input: &BalancedInput,
        request: &str,
    ) -> Result<Study, JsValue> {
        install_panic_hook();
        ensure_input_text(request)?;
        let request = serde_json::from_str(request).map_err(jserr)?;
        tellegen::Study::from_dynamic_module_with_settings(input.0.clone(), &request)
            .map(Study)
            .map_err(jserr)
    }

    /// Apply `edits_json` (a `NetworkEdit[]`) at the committed point and exact-re-solve,
    /// attaching the `sensitivities_json` cells (a `SensRequest[]`, or empty/blank for
    /// none) in the same solve. Advances the committed point. Returns
    /// `{ "solution": SolveResponse, "iterations": Iterations, "sensitivities":
    /// SensitivityMatrix[] }` — `solution` is the full committed response, and
    /// `iterations` / `sensitivities` mirror its convergence trace and the watched
    /// columns so the UI renders the ∂LMP/∂d column without a second solve.
    pub fn commit(
        &mut self,
        edits_json: &str,
        sensitivities_json: &str,
    ) -> Result<String, JsValue> {
        install_panic_hook();
        let edits = parse_edits(edits_json)?;
        let sensitivities = parse_sensitivities(sensitivities_json)?;
        let resp = self.0.commit_with(&edits, &sensitivities).map_err(jserr)?;
        serde_json::to_string(&commit_output(&self.0.output(resp))).map_err(jserr)
    }

    /// Replace the committed edit set with `edits_json` and exact-re-solve, attaching
    /// the `sensitivities_json` cells in the same solve. Use this for UI state that stores
    /// absolute demand deltas from the base case.
    pub fn replace_edits(
        &mut self,
        edits_json: &str,
        sensitivities_json: &str,
    ) -> Result<String, JsValue> {
        install_panic_hook();
        let edits = parse_edits(edits_json)?;
        let sensitivities = parse_sensitivities(sensitivities_json)?;
        let resp = self
            .0
            .replace_edits_with(&edits, &sensitivities)
            .map_err(jserr)?;
        serde_json::to_string(&commit_output(&self.0.output(resp))).map_err(jserr)
    }

    /// Solve one independent operating point and return whole-network metrics.
    pub fn scenario_metrics(&self, edits_json: &str) -> Result<String, JsValue> {
        let metrics = self
            .0
            .scenario_metrics(&parse_edits(edits_json)?)
            .map_err(jserr)?;
        serde_json::to_string(&metrics).map_err(jserr)
    }

    /// Price sensitivity and an optional local DC OPF response at the committed point.
    pub fn demand_sensitivity(&self, bus: usize) -> Result<String, JsValue> {
        let response = self.0.demand_sensitivity(bus).map_err(jserr)?;
        serde_json::to_string(&response).map_err(jserr)
    }

    /// First-order preview of `edits_json` (a `NetworkEdit[]`) for the `watched_json`
    /// operands (an `Operand[]`), at the committed point, without re-solving. Returns the
    /// `Preview` JSON.
    pub fn preview(&self, edits_json: &str, watched_json: &str) -> Result<String, JsValue> {
        let edits = parse_edits(edits_json)?;
        let watched: Vec<tellegen::Operand> = serde_json::from_str(watched_json)
            .map_err(|e| jserr(format!("bad watched-operands JSON: {e}")))?;
        let prev = self.0.preview(&edits, &watched).map_err(jserr)?;
        serde_json::to_string(&prev).map_err(jserr)
    }

    /// First-order preview for replacing the committed edit set with `edits_json`.
    /// This accepts absolute demand delta state and internally previews only the step
    /// from the current committed point.
    pub fn preview_replacement(
        &self,
        edits_json: &str,
        watched_json: &str,
    ) -> Result<String, JsValue> {
        let edits = parse_edits(edits_json)?;
        let watched: Vec<tellegen::Operand> = serde_json::from_str(watched_json)
            .map_err(|e| jserr(format!("bad watched-operands JSON: {e}")))?;
        let prev = self
            .0
            .preview_replacement(&edits, &watched)
            .map_err(jserr)?;
        serde_json::to_string(&prev).map_err(jserr)
    }

    /// The most recent committed solution as `SolveOutput` JSON: the
    /// `SolveResponse` fields plus `objective_kind` for an OPF Study.
    pub fn solution(&self) -> Result<String, JsValue> {
        serde_json::to_string(&self.0.solution_output()).map_err(jserr)
    }

    /// The PV buses still held at reactive limits in the committed AC power
    /// flow. Read the retained state without solving again.
    pub fn ac_pf_q_limits(&self) -> Result<String, JsValue> {
        let limits = self.0.ac_pf_q_limits().ok_or_else(|| {
            jserr_code(
                ErrorCode::InvalidRequest,
                "ac_pf_q_limits applies only to acpf",
            )
        })?;
        serde_json::to_string(&limits).map_err(jserr)
    }

    /// The formulation tag (`"dcopf"` / `"acpf"`).
    pub fn formulation(&self) -> String {
        serde_json::to_value(self.0.formulation())
            .ok()
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_default()
    }

    /// Serialize the committed operating point as a stored PowerIO module:
    /// the materialized network with one descriptive `Edit` history entry per
    /// committed edit, ready to download as `.pio.json`. Any PowerIO reader
    /// understands the file; reloading it starts a fresh session.
    pub fn save_module(&self) -> Result<String, JsValue> {
        install_panic_hook();
        self.0.save_module().map_err(jserr)
    }

    /// Serialize the exact problem instance, including its inner objective and constraints.
    pub fn save_instance_module(&self) -> Result<String, JsValue> {
        install_panic_hook();
        self.0.save_instance_module().map_err(jserr)
    }

    /// Save the committed exact DC OPF result as a PowerIO solution module.
    /// The embedded instance contains the materialized case that was solved.
    pub fn save_solution_module(&self) -> Result<String, JsValue> {
        install_panic_hook();
        self.0.save_solution_module().map_err(jserr)
    }

    /// Export the committed operating point to a powerio `format` (`matpower`,
    /// `psse`, ...). Returns `{ text, diagnostics, format,
    /// extension }` as JSON: the serialized case, this output operation's
    /// structured diagnostics, and the format token and file extension.
    pub fn export(&self, format: &str) -> Result<String, JsValue> {
        ensure_input_text(format)?;
        install_panic_hook();
        let exported = self.0.export(format).map_err(jserr)?;
        serde_json::to_string(&exported).map_err(jserr)
    }

    /// Run a bounded differentiable planning search over the committed
    /// operating point: the implicit gradient of the serializable outer
    /// objective through the exact DC OPF KKT orders capacity trials
    /// whose every step is verified by an exact re-solve. Read only — the
    /// committed case, edits, and revision are untouched. `spec_json` is a
    /// [`tellegen::plan::CapacityPlanSpec`]; the returned JSON is the complete
    /// [`tellegen::plan::CapacityPlanOutcome`] trace with the unapplied
    /// proposal. A non-DC formulation returns a typed error.
    pub fn plan(&self, spec_json: &str) -> Result<String, JsValue> {
        ensure_input_text(spec_json)?;
        install_panic_hook();
        let spec: tellegen::plan::CapacityPlanSpec = serde_json::from_str(spec_json)
            .map_err(|e| jserr(format!("unreadable planning specification: {e}")))?;
        let outcome = self.0.plan(&spec).map_err(jserr)?;
        serde_json::to_string(&outcome).map_err(jserr)
    }

    /// Apply a geographic layer (a canonical `.geo.json` from [`parse_geo`] or
    /// [`apply_layout`]) onto this study's base network, so a later
    /// [`save_module`](Study::save_module) or export carries the coordinates
    /// on screen. Locations are metadata the model never reads; nothing
    /// re-solves. Returns the apply report JSON.
    pub fn apply_geo(&mut self, layer_geojson: &str) -> Result<String, JsValue> {
        install_panic_hook();
        let layer = crate::geo::parse_layer(layer_geojson).map_err(jserr)?;
        let report = self.0.apply_geo_layer(&layer);
        serde_json::to_string(&crate::geo::report_value(&report)).map_err(jserr)
    }
}

/// Parse a formulation tag (`Problem` is serde-lowercase: dcpf/dcopf/acpf/socwr/acopf).
#[cfg(feature = "sensitivity")]
fn parse_problem(formulation: &str) -> Result<tellegen::Problem, JsValue> {
    serde_json::from_value(serde_json::Value::String(formulation.to_string())).map_err(|_| {
        jserr_code(
            ErrorCode::InvalidRequest,
            format!("unknown formulation '{formulation}'"),
        )
    })
}

/// Parse a `NetworkEdit[]`; empty/blank is no edits.
#[cfg(feature = "sensitivity")]
fn parse_edits(edits_json: &str) -> Result<Vec<tellegen::NetworkEdit>, JsValue> {
    if edits_json.trim().is_empty() {
        return Ok(Vec::new());
    }
    serde_json::from_str(edits_json)
        .map_err(|e| jserr_code(ErrorCode::InvalidRequest, format!("bad edits JSON: {e}")))
}

/// Parse a `SensRequest[]` (the watched ∂operand/∂param cells); empty/blank is none.
/// A cell is `{"operand":{"Price":"Active"},"parameter":{"Demand":"Active"},"indices":[1]}`.
#[cfg(feature = "sensitivity")]
fn parse_sensitivities(sens_json: &str) -> Result<Vec<tellegen::SensRequest>, JsValue> {
    if sens_json.trim().is_empty() {
        return Ok(Vec::new());
    }
    serde_json::from_str(sens_json).map_err(|e| {
        jserr_code(
            ErrorCode::InvalidRequest,
            format!("bad sensitivities JSON: {e}"),
        )
    })
}

/// Wrap a committed solve as `{ solution, iterations, sensitivities }`: the full
/// [`SolveOutput`](tellegen::SolveOutput) under `solution` (the response fields plus
/// `objective_kind`), with its convergence trace and the watched sensitivity columns
/// mirrored at the top level so the frontend reads the ∂LMP/∂d column directly off the
/// commit without a second solve.
#[cfg(feature = "sensitivity")]
fn commit_output(output: &tellegen::SolveOutput) -> serde_json::Value {
    serde_json::to_value(tellegen::study::StudyCommit::new(output))
        .expect("serializable Study commit result")
}

// ---------------------------------------------------------------------------
// Case file ingest (the drop-panel payload)
// ---------------------------------------------------------------------------

#[derive(Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
struct ViewBus {
    id: usize,
    name: Option<String>,
    area: usize,
    zone: usize,
    /// powerio row uid when the source format carries one (GOC3 does), null
    /// otherwise. The numeric `id` remains the edit key. The TS layer mirrors
    /// this shape.
    uid: Option<String>,
    lon: f64,
    lat: f64,
    /// Geographic position before colocated map markers are separated.
    source_position: Option<[f64; 2]>,
    demand_mw: f64,
    gen_mw: f64,
    /// Nominal voltage in kV (0 when the source gives none).
    base_kv: f64,
    /// Source operating voltage bounds, per unit; absent for lowered display rows.
    #[serde(skip_serializing_if = "Option::is_none")]
    vmin_pu: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    vmax_pu: Option<f64>,
    /// Index into the payload's `substations`.
    substation: u32,
    /// False for a display-only bus synthesized by analysis lowering.
    editable: bool,
}

#[derive(Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
struct ViewBranch {
    id: usize,
    /// powerio row uid, as on [`ViewBus`].
    uid: Option<String>,
    from: usize,
    to: usize,
    rate_mw: f64,
    status: u8,
    /// Joins two voltage levels (see `tellegen::substations::is_transformer`).
    transformer: bool,
    /// False for a display-only branch synthesized by analysis lowering.
    editable: bool,
    /// The rendered polyline: the branch's `route` when a geographic file
    /// carried one (already endpoint-to-endpoint in file order), else the
    /// straight segment between the bus points.
    path: Vec<[f64; 2]>,
}

#[derive(Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
struct View<'a> {
    equipment: &'a tellegen::equipment::EquipmentOutput,
    coordinate_space: &'static str,
    buses: Vec<ViewBus>,
    branches: Vec<ViewBranch>,
    substations: &'a [Substation],
}

#[derive(Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
struct TopologyBus {
    id: usize,
    name: Option<String>,
    area: usize,
    zone: usize,
    /// powerio row uid, as on [`ViewBus`].
    uid: Option<String>,
    demand_mw: f64,
    gen_mw: f64,
    base_kv: f64,
    /// Source operating voltage bounds, per unit; absent for lowered display rows.
    #[serde(skip_serializing_if = "Option::is_none")]
    vmin_pu: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    vmax_pu: Option<f64>,
    substation: u32,
    editable: bool,
}

#[derive(Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
struct TopologyBranch {
    id: usize,
    /// powerio row uid, as on [`ViewBus`].
    uid: Option<String>,
    from: usize,
    to: usize,
    rate_mw: f64,
    status: u8,
    transformer: bool,
    editable: bool,
}

/// One optional uid per rendered analysis row, in row order.
type AnalysisUids = Vec<Option<String>>;

/// Deterministic identities for rendered analysis rows. Source rows keep their
/// source uid when the format carries one. Lowered rows receive display-only
/// ids chosen outside every canonical bus and branch uid, so forwarding one to
/// an edit API always fails closed instead of aliasing a source element with
/// an unfortunate custom uid.
fn analysis_uids(
    source: &powerio::BalancedNetwork,
    analysis: &powerio::BalancedNetwork,
) -> Result<(AnalysisUids, AnalysisUids), String> {
    let mut reserved: HashSet<String> = source
        .buses()
        .iter()
        .filter_map(|bus| bus.uid.clone())
        .chain(
            source
                .branches()
                .iter()
                .filter_map(|branch| branch.uid.clone()),
        )
        .collect();

    let mut unique_synthetic = |family: &str, index: usize| -> Result<String, String> {
        let stem = format!("analysis:{family}:{index}");
        if reserved.insert(stem.clone()) {
            return Ok(stem);
        }
        let mut suffix = 1usize;
        loop {
            let candidate = format!("{stem}:{suffix}");
            if reserved.insert(candidate.clone()) {
                return Ok(candidate);
            }
            suffix = suffix
                .checked_add(1)
                .ok_or_else(|| format!("{family} analysis uid space exhausted"))?;
        }
    };

    let mut buses = Vec::with_capacity(analysis.buses().len());
    for (index, bus) in analysis.buses().iter().enumerate() {
        buses.push(if index < source.buses().len() {
            bus.uid.clone()
        } else {
            Some(unique_synthetic("buses", index)?)
        });
    }
    let mut branches = Vec::with_capacity(analysis.branches().len());
    for (index, branch) in analysis.branches().iter().enumerate() {
        branches.push(if index < source.branches().len() {
            branch.uid.clone()
        } else {
            Some(unique_synthetic("branches", index)?)
        });
    }
    Ok((buses, branches))
}

#[derive(Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
struct Topology<'a> {
    equipment: &'a tellegen::equipment::EquipmentOutput,
    buses: Vec<TopologyBus>,
    branches: Vec<TopologyBranch>,
    substations: &'a [Substation],
}

/// Everything the drop panel needs from one parse: counts, total load and
/// capacity, parse diagnostics, and a `view` of buses and branches in the shape
/// the tellegen API serves, placed at the coordinates the file carries
/// (PowerWorld complete case aux exports). `view` is null when the file has no
/// coordinates.
///
/// Takes the dropped file's bytes, as [`parse_case`] does and for the same
/// reason.
pub fn ingest_case(bytes: &[u8], format: &str) -> Result<String, JsValue> {
    ensure_input_bytes(bytes)?;
    install_panic_hook();
    serde_json::to_string(&ingest_case_value(bytes, format).map_err(jserr)?).map_err(jserr)
}

/// With one geographic layer, keep the parsed module here until its coordinates
/// are attached. Return the source summary/topology and the normal applied
/// payload together, sending the large serialized PowerIO module only once.
/// A bad layer must leave the source case available for the usual placement
/// error handling, just as if the files had been opened separately.
#[wasm_bindgen(js_name = ingest_case)]
pub fn ingest_case_with_geo(
    bytes: &[u8],
    format: &str,
    layer: Option<String>,
) -> Result<String, JsValue> {
    if let Some(layer) = layer {
        ensure_input_bytes(bytes)?;
        ensure_input_text(&layer)?;
        install_panic_hook();
        let (source, module) = ingest_case_parts(bytes, format).map_err(jserr)?;
        if let Ok(applied) =
            geo::parse_layer(&layer).and_then(|layer| geo::apply_balanced_geo(module, &layer))
        {
            let source = serde_json::to_string(&source).map_err(jserr)?;
            return Ok(format!("[{source},{applied}]"));
        }
    }
    ingest_case(bytes, format)
}

fn mark_input_retained(mut payload: serde_json::Value) -> Result<serde_json::Value, String> {
    payload
        .as_object_mut()
        .ok_or("balanced ingest payload is not an object")?
        .insert("input_retained".to_owned(), serde_json::Value::Bool(true));
    Ok(payload)
}

/// [`ingest_case_with_geo`] that keeps the parsed balanced module inside the
/// engine as a [`BalancedInput`] instead of serializing and double-escaping
/// PowerIO IR text into `module_json`. This avoids V8 string length limits and
/// repeated JSON round-trips on large transmission grids.
#[wasm_bindgen]
pub fn ingest_case_retained(
    bytes: &[u8],
    format: &str,
    layer: Option<String>,
) -> Result<RetainedBalancedIngest, JsValue> {
    ensure_input_bytes(bytes)?;
    if let Some(layer) = &layer {
        ensure_input_text(layer)?;
    }
    install_panic_hook();
    let (source, module) = ingest_case_parts(bytes, format).map_err(jserr)?;
    if let Some(layer_text) = layer {
        if let Ok(parsed_layer) = geo::parse_layer(&layer_text) {
            if let Ok((applied, updated)) =
                geo::apply_balanced_geo_parts(module.clone(), &parsed_layer)
            {
                let source =
                    mark_input_retained(with_module_metadata(source, &module)).map_err(jserr)?;
                let applied = mark_input_retained(applied).map_err(jserr)?;
                let payload = serde_json::to_string(&[source, applied]).map_err(jserr)?;
                return Ok(RetainedBalancedIngest {
                    payload,
                    input: Some(BalancedInput::retain(updated)),
                });
            }
        }
    }
    let payload = mark_input_retained(with_module_metadata(source, &module)).map_err(jserr)?;
    Ok(RetainedBalancedIngest {
        payload: serde_json::to_string(&payload).map_err(jserr)?,
        input: Some(BalancedInput::retain(module)),
    })
}

/// A parsed balanced transmission module kept in the engine, so geo updates
/// and [`Study`] builds run directly on the in-memory module without crossing
/// the wasm boundary as PowerIO IR text. The IR text is built lazily via
/// [`BalancedInput::module_json`] only when saving or exporting.
#[wasm_bindgen]
pub struct BalancedInput(powerio::PioModule<PioValue>);

impl BalancedInput {
    fn retain(module: powerio::PioModule<PioValue>) -> Self {
        BalancedInput(module.sever_source())
    }
}

#[wasm_bindgen]
impl BalancedInput {
    /// Read a stored PowerIO IR document holding a viewable balanced value.
    #[wasm_bindgen(constructor)]
    pub fn new(module_json: &str) -> Result<BalancedInput, JsValue> {
        ensure_input_text(module_json)?;
        install_panic_hook();
        let module = deserialize_module(module_json).map_err(jserr)?;
        geo::module_network(&module).map_err(jserr)?;
        Ok(BalancedInput(module))
    }

    /// The module as PowerIO IR text, built on demand for saving or exporting.
    pub fn module_json(&self) -> Result<String, JsValue> {
        install_panic_hook();
        serialize_module(&self.0).map_err(jserr)
    }

    /// Extract the case's coordinates as a canonical `.geo.json` document.
    pub fn extract_geo(&self) -> Result<String, JsValue> {
        install_panic_hook();
        geo::extract_geo_module(&self.0).map_err(jserr)
    }

    /// Apply a parsed `.geo.json` layer directly to this module and return a
    /// new retained [`BalancedInput`] with the refreshed view and report.
    pub fn apply_geo(&self, layer_geojson: &str) -> Result<RetainedBalancedIngest, JsValue> {
        ensure_input_text(layer_geojson)?;
        install_panic_hook();
        let layer = geo::parse_layer(layer_geojson).map_err(jserr)?;
        let (value, updated) =
            geo::apply_balanced_geo_parts(self.0.clone(), &layer).map_err(jserr)?;
        let payload = mark_input_retained(value).map_err(jserr)?;
        Ok(RetainedBalancedIngest {
            payload: serde_json::to_string(&payload).map_err(jserr)?,
            input: Some(BalancedInput::retain(updated)),
        })
    }

    /// Stamp a computed layout directly onto this module and return a new
    /// retained [`BalancedInput`] with the refreshed view and `.geo.json` layer.
    pub fn apply_layout(
        &self,
        coords_json: &str,
        kind: &str,
    ) -> Result<RetainedBalancedIngest, JsValue> {
        ensure_input_text(coords_json)?;
        install_panic_hook();
        let (value, updated) =
            geo::apply_layout_parts(self.0.clone(), coords_json, kind).map_err(jserr)?;
        let payload = mark_input_retained(value).map_err(jserr)?;
        Ok(RetainedBalancedIngest {
            payload: serde_json::to_string(&payload).map_err(jserr)?,
            input: Some(BalancedInput::retain(updated)),
        })
    }

    /// Apply PowerWorld `.pwd` display positions directly to this module and
    /// return a new retained [`BalancedInput`].
    pub fn apply_display_geo(&self, bytes: &[u8]) -> Result<RetainedBalancedIngest, JsValue> {
        ensure_input_bytes(bytes)?;
        install_panic_hook();
        let (value, updated) =
            geo::apply_display_geo_parts(self.0.clone(), bytes).map_err(jserr)?;
        let payload = mark_input_retained(value).map_err(jserr)?;
        Ok(RetainedBalancedIngest {
            payload: serde_json::to_string(&payload).map_err(jserr)?,
            input: Some(BalancedInput::retain(updated)),
        })
    }
}

/// A balanced ingest/geo payload with the parsed module kept beside it.
#[wasm_bindgen]
pub struct RetainedBalancedIngest {
    payload: String,
    input: Option<BalancedInput>,
}

#[wasm_bindgen]
impl RetainedBalancedIngest {
    /// The drop-panel payload JSON, without `module_json`.
    pub fn take_payload(&mut self) -> String {
        std::mem::take(&mut self.payload)
    }

    /// The retained balanced module.
    pub fn take_input(&mut self) -> Option<BalancedInput> {
        self.input.take()
    }
}

fn ingest_case_value(bytes: &[u8], format: &str) -> Result<serde_json::Value, String> {
    let (payload, module) = ingest_case_parts(bytes, format)?;
    with_module_json(payload, module)
}

fn ingest_case_parts(
    bytes: &[u8],
    format: &str,
) -> Result<(serde_json::Value, powerio::PioModule<PioValue>), String> {
    let module = parse_case_module(bytes, format)?;
    // The aux reader retains the complete source table beside the typed
    // network. Materialize its substation join on the module value so the map
    // and every later save see the same coordinates.
    let is_aux = module.sources().iter().any(|source| {
        source
            .format()
            .is_some_and(|format| matches!(format.as_str(), "aux" | "powerworld"))
    });
    let mut module = module;
    if is_aux {
        let source_text = std::str::from_utf8(bytes)
            .map_err(|_| "PowerWorld aux source is not valid UTF-8".to_owned())?;
        apply_aux_substation_locations(module.value_mut(), source_text)?;
    }
    let payload = ingest_value(module.value(), module.diagnostics(), Vec::new(), None)?;
    Ok((payload, module.map_value(PioValue::BalancedNetwork)))
}

/// The distribution counterpart of [`ingest_case`]: view a multiconductor case
/// with no solve. `format` is a distribution reader token (`dss`, `bmopf`,
/// `pmd`) parsed by [`powerio_dist`], or `pio` for a `.pio.json` stored module
/// holding a supported multiconductor network, instance, or solution. Returns
/// the drop-panel payload JSON:
/// name, element counts, connected load/generation (kW), parse diagnostics,
/// coordinate provenance, and the bus/terminal graph the frontend renders (see
/// the private `dist` adapter).
///
/// Untrusted input: the parse and module restore return error strings (mapped
/// to `JsError` here), so a malformed, truncated, or oversized `.dss`/JSON
/// rejects cleanly and never panics the wasm instance.
#[wasm_bindgen]
pub fn ingest_dist_case(text: &str, format: &str) -> Result<String, JsValue> {
    ensure_input_text(text)?;
    install_panic_hook();
    let out = match format {
        "pio" | "pio-json" => dist::ingest_dist_module(text),
        _ => dist::ingest_dist(text, format),
    };
    out.map_err(jserr)
}

/// Byte counterpart of [`ingest_dist_case`] for dropped files.
#[wasm_bindgen]
pub fn ingest_dist_case_bytes(bytes: &[u8], format: &str) -> Result<String, JsValue> {
    ensure_input_bytes(bytes)?;
    install_panic_hook();
    let out = match format {
        "pio" | "pio-json" => dist::ingest_dist_module_bytes(bytes),
        _ => dist::ingest_dist_bytes(bytes, format),
    };
    out.map_err(jserr)
}

/// [`ingest_dist_case_bytes`] that keeps the parsed module in the engine as
/// an [`McInput`] instead of serializing it into the payload's `module_json`.
#[wasm_bindgen]
pub fn ingest_dist_case_bytes_retained(
    bytes: &[u8],
    format: &str,
) -> Result<RetainedIngest, JsValue> {
    ensure_input_bytes(bytes)?;
    install_panic_hook();
    let (payload, module) = match format {
        "pio" | "pio-json" => {
            let module = read_module_bytes(bytes).map_err(jserr)?;
            dist::ingest_dist_module_retained(module)
        }
        _ => dist::ingest_dist_bytes_retained(bytes, format),
    }
    .map_err(jserr)?;
    Ok(RetainedIngest {
        payload: serde_json::to_string(&payload).map_err(jserr)?,
        input: Some(McInput::retain(module)),
    })
}

/// A parsed multiconductor module kept in the engine, so a calculation can
/// start from it without the module crossing the wasm boundary as PowerIO IR
/// text in either direction. The text is built only when a host asks for it.
#[wasm_bindgen]
pub struct McInput(powerio::PioModule<PioValue>);

impl McInput {
    /// Keep a module parsed from a case file. Its source bytes are released:
    /// IR text never echoes them, so holding them would only cost memory.
    fn retain(module: powerio::PioModule<PioValue>) -> Self {
        McInput(module.sever_source())
    }
}

#[wasm_bindgen]
impl McInput {
    /// Read a stored PowerIO IR document holding a multiconductor value.
    #[wasm_bindgen(constructor)]
    pub fn new(module_json: &str) -> Result<McInput, JsValue> {
        ensure_input_text(module_json)?;
        install_panic_hook();
        let module = deserialize_module(module_json).map_err(jserr)?;
        if !dist::is_viewable_module_value(module.value()) {
            return Err(jserr(format!(
                "stored module holds {}, expected a multiconductor network or calculation",
                module.value().type_name()
            )));
        }
        Ok(McInput(module))
    }

    /// Explicitly select source-covered islands, keeping the full input in the engine.
    #[cfg(feature = "mc-pf")]
    pub fn prepare_energized(&self) -> Result<RetainedIngest, JsValue> {
        let (module, islands) = tellegen::prepare_mc_energized_network(&self.0).map_err(jserr)?;
        let scope = tellegen::McNetworkScope::from_excluded_islands(&islands);
        let payload = serde_json::to_string(&outputs::RetainedEnergized {
            input_retained: true,
            network_scope: scope,
            excluded_islands: islands,
        })
        .map_err(jserr)?;
        Ok(RetainedIngest {
            payload,
            input: Some(McInput::retain(module)),
        })
    }

    /// The module as PowerIO IR text, for saving or exporting.
    pub fn module_json(&self) -> Result<String, JsValue> {
        serialize_module(&self.0).map_err(jserr)
    }
}

/// An ingest payload with the parsed module kept beside it. The host takes
/// each part once.
#[wasm_bindgen]
pub struct RetainedIngest {
    payload: String,
    input: Option<McInput>,
}

#[wasm_bindgen]
impl RetainedIngest {
    /// The drop-panel payload JSON, without `module_json`.
    pub fn take_payload(&mut self) -> String {
        std::mem::take(&mut self.payload)
    }

    /// The retained module; none for a balanced JSON drop.
    pub fn take_input(&mut self) -> Option<McInput> {
        self.input.take()
    }
}

/// The drop-panel payload for an already-parsed network, as a JSON value.
/// `source_text` is the original case text
/// for formats that keep coordinate data in retained source (PowerWorld aux
/// substation tables); callers without it pass None. Errors are strings
/// (mapped to `JsError` at the wasm edge) so the same body runs in native
/// unit tests.
pub(crate) fn ingest_value(
    net: &powerio::BalancedNetwork,
    diagnostics: &[powerio::Diagnostic],
    mut warnings: Vec<String>,
    source_text: Option<&str>,
) -> Result<serde_json::Value, String> {
    net.validate().map_err(|error| error.to_string())?;
    // Reject a duplicate or numeric-looking source uid before the browser
    // receives an ambiguous edit/persistence key.
    tellegen::validate_canonical_identity(net)?;
    let power_scale = if net.is_normalized() {
        net.check_base_mva().map_err(|error| error.to_string())?;
        net.base_mva()
    } else {
        1.0
    };
    let indexed = powerio_tx::IndexedNetwork::new(net);
    let analysis = indexed.network();
    let (analysis_bus_uids, analysis_branch_uids) = analysis_uids(net, analysis)?;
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
    let mut demand: BTreeMap<usize, f64> = BTreeMap::new();
    for l in analysis.loads().iter().filter(|l| l.in_service) {
        *demand.entry(l.bus.0).or_default() += l.p * power_scale;
    }
    let mut gen: BTreeMap<usize, f64> = BTreeMap::new();
    for g in analysis.generators().iter().filter(|g| g.in_service) {
        *gen.entry(g.bus.0).or_default() += g.pmax * power_scale;
    }

    // Coordinates and co-located stacks first: substation grouping reads the shared coordinates
    // that the display spread erases, and the topology and view carry the same grouping.
    let source_coords = network_coords(net, source_text);
    let mut cs = lowered_coords(net, &source_coords);
    let space = net.geo().as_ref().map(|g| &g.space);
    let geographic = !matches!(space, Some(powerio::CoordinateSpace::Diagram { .. }));
    let synthetic = matches!(
        net.geo().as_ref().and_then(|g| g.kind),
        Some(powerio::geo::CoordsKind::Synthetic)
    );
    let stacks = if geographic && !cs.is_empty() {
        spread_stacks(&mut cs)
    } else {
        Vec::new()
    };
    let grouping = group_for_display(analysis, &stacks, geographic.then_some(&cs), synthetic);

    let mut equipment = tellegen::equipment::project_with_analysis(net, analysis)?;
    equipment.import_notes = diagnostics
        .iter()
        .map(|d| format!("{}: {}", d.code(), d.message()))
        .chain(warnings.iter().cloned())
        .collect();
    let equipment = tellegen::equipment::EquipmentOutput {
        equipment,
        node_breaker: tellegen::equipment::node_breaker::project(net),
    };
    let topology = Topology {
        equipment: &equipment,
        substations: &grouping.substations,
        buses: analysis
            .buses()
            .iter()
            .enumerate()
            .map(|(i, b)| {
                Ok(TopologyBus {
                    id: b.id.0,
                    name: b.name.clone(),
                    area: b.area,
                    zone: b.zone,
                    uid: analysis_bus_uids[i].clone(),
                    demand_mw: demand.get(&b.id.0).copied().unwrap_or(0.0),
                    gen_mw: gen.get(&b.id.0).copied().unwrap_or(0.0),
                    base_kv: b.base_kv,
                    vmin_pu: (i < net.buses().len() && b.vmin.is_finite()).then_some(b.vmin),
                    vmax_pu: (i < net.buses().len() && b.vmax.is_finite()).then_some(b.vmax),
                    substation: grouping.bus_substation[i],
                    editable: i < net.buses().len() && editable_bus_ids.contains(&b.id.0),
                })
            })
            .collect::<Result<_, String>>()?,
        branches: analysis
            .branches()
            .iter()
            .enumerate()
            .map(|(i, br)| {
                Ok(TopologyBranch {
                    id: i + 1,
                    uid: analysis_branch_uids[i].clone(),
                    from: br.from.0,
                    to: br.to.0,
                    rate_mw: tellegen::ratings::rate_mw(br.rate_a, power_scale),
                    status: br.in_service as u8,
                    transformer: grouping.transformer[i],
                    editable: editable_branch_rows.contains(&i),
                })
            })
            .collect::<Result<_, String>>()?,
    };

    let view = {
        if cs.is_empty() {
            None
        } else {
            let missing_buses = analysis.buses().len().saturating_sub(cs.len());
            if missing_buses > 0 {
                warnings.push(format!(
                    "{missing_buses} bus(es) lacked coordinates and are omitted from the map"
                ));
            }
            let coordinate_space = match space {
                Some(powerio::CoordinateSpace::Diagram { .. }) => "diagram",
                Some(powerio::CoordinateSpace::Projected { .. }) => {
                    return Err(
                        "Projected coordinates require an explicit geographic transformation"
                            .into(),
                    )
                }
                _ => "geographic",
            };
            let buses: Vec<ViewBus> = analysis
                .buses()
                .iter()
                .enumerate()
                .filter_map(|(i, b)| {
                    let &(lon, lat) = cs.get(&b.id.0)?;
                    Some(Ok(ViewBus {
                        id: b.id.0,
                        name: b.name.clone(),
                        area: b.area,
                        zone: b.zone,
                        uid: analysis_bus_uids[i].clone(),
                        lon,
                        lat,
                        source_position: source_coords
                            .get(&b.id.0)
                            .filter(|_| {
                                geographic
                                    && !synthetic
                                    && b.location.and_then(|location| location.kind)
                                        != Some(powerio::geo::CoordsKind::Synthetic)
                            })
                            .map(|&(x, y)| [x, y]),
                        demand_mw: demand.get(&b.id.0).copied().unwrap_or(0.0),
                        gen_mw: gen.get(&b.id.0).copied().unwrap_or(0.0),
                        base_kv: b.base_kv,
                        vmin_pu: (i < net.buses().len() && b.vmin.is_finite()).then_some(b.vmin),
                        vmax_pu: (i < net.buses().len() && b.vmax.is_finite()).then_some(b.vmax),
                        substation: grouping.bus_substation[i],
                        editable: i < net.buses().len() && editable_bus_ids.contains(&b.id.0),
                    }))
                })
                .collect::<Result<_, String>>()?;
            let branches: Vec<ViewBranch> = analysis
                .branches()
                .iter()
                .enumerate()
                .filter_map(|(i, br)| {
                    let f = cs.get(&br.from.0)?;
                    let t = cs.get(&br.to.0)?;
                    let path = match &br.route {
                        Some(route) if route.len() >= 2 => {
                            route.iter().map(|p| [p.x, p.y]).collect()
                        }
                        _ => vec![[f.0, f.1], [t.0, t.1]],
                    };
                    Some(Ok(ViewBranch {
                        id: i + 1,
                        uid: analysis_branch_uids[i].clone(),
                        from: br.from.0,
                        to: br.to.0,
                        rate_mw: tellegen::ratings::rate_mw(br.rate_a, power_scale),
                        status: br.in_service as u8,
                        transformer: grouping.transformer[i],
                        editable: editable_branch_rows.contains(&i),
                        path,
                    }))
                })
                .collect::<Result<_, String>>()?;
            let missing_branches = analysis.branches().len().saturating_sub(branches.len());
            if missing_branches > 0 {
                warnings.push(format!(
                    "{missing_branches} branch(es) lacked endpoint coordinates and are omitted from the map"
                ));
            }
            Some(View {
                equipment: &equipment,
                coordinate_space,
                buses,
                branches,
                substations: &grouping.substations,
            })
        }
    };

    serde_json::to_value(outputs::BalancedIngest {
        name: net.name(),
        base_mva: net.base_mva(),
        n_bus: net.buses().len(),
        n_branch: net.branches().len(),
        n_analysis_bus: analysis.buses().len(),
        n_analysis_branch: analysis.branches().len(),
        n_gen: net.generators().iter().filter(|g| g.in_service).count(),
        load_mw: demand.values().sum(),
        gen_mw: gen.values().sum(),
        has_coords: view.is_some(),
        coords_kind: coords_kind_token(net, view.is_some()),
        topology,
        diagnostics: outputs::diagnostic_objects(diagnostics)?,
        warnings,
        view,
        module_json: None,
        input_retained: None,
        formulation: None,
        coords_method: None,
        layer: None,
        report: None,
    })
    .map_err(|e| e.to_string())
}

/// The coordinate provenance token the frontend placement logic reads:
/// `synthetic`/`manual` echo a saved PowerIO module's layout provenance, so a
/// reloaded case comes back placed with the same badge,
/// `file` is any other located case, and `synthetic_pending` awaits placement.
fn coords_kind_token(
    net: &powerio::BalancedNetwork,
    has_view: bool,
) -> outputs::BalancedCoordinates {
    use outputs::BalancedCoordinates;
    if !has_view {
        return BalancedCoordinates::SyntheticPending;
    }
    match net.geo().as_ref().and_then(|g| g.kind) {
        Some(powerio::geo::CoordsKind::Synthetic) => BalancedCoordinates::Synthetic,
        Some(powerio::geo::CoordsKind::Manual) => BalancedCoordinates::Manual,
        _ => BalancedCoordinates::File,
    }
}

/// Error text of a synthetic generation call: the generator's `{code,
/// message, buses?, branches?}` payload as JSON.
#[cfg(feature = "synth")]
fn synth_err(payload: String) -> JsValue {
    jserr(payload)
}

/// Load the populated places table every synthetic session of this instance
/// reads (the engine package's `data/populated_places.json`, or any table of
/// `{n, lo, la, p, c}` rows). Returns `{count, sha256}`.
#[cfg(feature = "synth")]
#[wasm_bindgen]
pub fn synth_load_places(bytes: &[u8]) -> Result<String, JsValue> {
    ensure_input_bytes(bytes)?;
    install_panic_hook();
    synth::load_places_impl(bytes).map_err(synth_err)
}

/// The Overpass QL queries for a synthetic request's region: a JSON array, two
/// entries when the region crosses the antimeridian.
#[cfg(feature = "synth")]
#[wasm_bindgen]
pub fn synth_overpass_queries(request_json: &str) -> Result<String, JsValue> {
    ensure_input_text(request_json)?;
    install_panic_hook();
    synth::overpass_queries_impl(request_json).map_err(synth_err)
}

/// Run every stage of a synthetic generation: `{module_json, report, ingest}`.
#[cfg(feature = "synth")]
#[wasm_bindgen]
pub fn synth_generate(request_json: &str, osm_json: Option<String>) -> Result<String, JsValue> {
    ensure_input_text(request_json)?;
    if let Some(osm) = &osm_json {
        ensure_input_text(osm)?;
    }
    install_panic_hook();
    synth::generate_impl(request_json, osm_json).map_err(synth_err)
}

/// Milliseconds from the host clock, for stage timings.
#[cfg(all(feature = "synth", target_arch = "wasm32"))]
fn synth_clock() -> f64 {
    js_sys::Date::now()
}

/// A staged synthetic generation: one bounded stage per `advance`, a map
/// preview between stages, and the module, the report and the drop-panel
/// payload once it is done.
#[cfg(feature = "synth")]
#[wasm_bindgen]
pub struct SynthSession(tellegen_synth::Generator);

#[cfg(feature = "synth")]
#[wasm_bindgen]
impl SynthSession {
    /// Open a session at the `context` stage. `osm_json` is the Overpass
    /// document (one, or a JSON array of documents) for `source: "osm"`.
    #[wasm_bindgen(constructor)]
    pub fn new(request_json: &str, osm_json: Option<String>) -> Result<SynthSession, JsValue> {
        ensure_input_text(request_json)?;
        if let Some(osm) = &osm_json {
            ensure_input_text(osm)?;
        }
        install_panic_hook();
        #[allow(unused_mut)]
        let mut generator = synth::session_new_impl(request_json, osm_json).map_err(synth_err)?;
        #[cfg(target_arch = "wasm32")]
        generator.set_clock(synth_clock);
        Ok(SynthSession(generator))
    }

    /// Run one stage (one calibration iteration for `calibrate`); returns the
    /// `StepOutcome` JSON.
    pub fn advance(&mut self) -> Result<String, JsValue> {
        synth::advance_impl(&mut self.0).map_err(synth_err)
    }

    /// The stage the next `advance` runs.
    pub fn stage(&self) -> String {
        self.0.stage().as_str().to_owned()
    }

    /// The map preview as `Preview` JSON records.
    pub fn preview(&self) -> Result<String, JsValue> {
        synth::preview_impl(&self.0).map_err(synth_err)
    }

    /// The map preview as flat arrays for binary map attributes, computed
    /// once; read each array, then `free()` the buffers.
    pub fn preview_buffers(&self) -> SynthPreviewBuffers {
        SynthPreviewBuffers(self.0.preview_arrays())
    }

    /// The `GenerationReport` JSON, partial until the session is done.
    pub fn report(&self) -> Result<String, JsValue> {
        synth::report_impl(&self.0).map_err(synth_err)
    }

    /// The module as PowerIO IR text, with bus locations and
    /// branch routes, from `electrify` on.
    pub fn module(&self) -> Result<String, JsValue> {
        synth::module_impl(&self.0).map_err(synth_err)
    }

    /// The drop-panel payload of the module (the `ingest_case` shape with
    /// `module_json`).
    pub fn ingest(&self) -> Result<String, JsValue> {
        synth::ingest_impl(&self.0).map_err(synth_err)
    }

    /// `ingest` without `module_json`, for a caller that already holds the
    /// text of `module` and adds it itself.
    pub fn ingest_view(&self) -> Result<String, JsValue> {
        synth::ingest_view_impl(&self.0).map_err(synth_err)
    }

    /// The network as GridFM graphkit JSON (per-unit feature matrices on a
    /// 0-based bus index), from `electrify` on.
    pub fn export_gridfm(&self) -> Result<String, JsValue> {
        synth::export_gridfm_impl(&self.0).map_err(synth_err)
    }
}

/// A synthetic preview as flat arrays: bus `[lon, lat]` pairs, kinds (0 load,
/// 1 substation, 2 generator, 3 converter) and kV in bus order, branch route
/// points, the index where each route starts (one entry more than there are
/// branches) and branch kV.
#[cfg(feature = "synth")]
#[wasm_bindgen]
pub struct SynthPreviewBuffers(tellegen_synth::PreviewArrays);

#[cfg(feature = "synth")]
#[wasm_bindgen]
impl SynthPreviewBuffers {
    pub fn bus_positions(&self) -> Vec<f64> {
        self.0.bus_positions.clone()
    }

    pub fn bus_kinds(&self) -> Vec<u8> {
        self.0.bus_kinds.clone()
    }

    pub fn bus_kv(&self) -> Vec<f32> {
        self.0.bus_kv.clone()
    }

    pub fn branch_positions(&self) -> Vec<f64> {
        self.0.branch_positions.clone()
    }

    pub fn branch_start_indices(&self) -> Vec<u32> {
        self.0.branch_start_indices.clone()
    }

    pub fn branch_kv(&self) -> Vec<f32> {
        self.0.branch_kv.clone()
    }
}

/// Decode a PowerWorld drawing as a canonical PowerIO GeoLayer in diagram units.
#[wasm_bindgen]
pub fn parse_display(bytes: &[u8], format: &str) -> Result<String, JsValue> {
    ensure_input_bytes(bytes)?;
    if !format.eq_ignore_ascii_case("pwd") {
        return Err(jserr_code(
            ErrorCode::Unsupported,
            "unsupported display format",
        ));
    }
    install_panic_hook();
    let source = Source::from_memory("display.pwd", bytes.to_vec()).map_err(jserr)?;
    let module = powerio::parse(source).map_err(jserr)?;
    let PioValue::GeoLayer(layer) = module.value() else {
        return Err(jserr_code(
            ErrorCode::InvalidInput,
            "Display did not parse as a PowerIO GeoLayer",
        ));
    };
    serde_json::to_string(&outputs::ParsedGeo {
        layer: layer.to_geojson(),
        diagnostics: outputs::diagnostic_objects(module.diagnostics()).map_err(jserr)?,
        n_points: layer
            .features
            .iter()
            .filter(|f| matches!(f.geometry, powerio::GeoGeometry::Point(_)))
            .count(),
        n_routes: layer
            .features
            .iter()
            .filter(|f| matches!(f.geometry, powerio::GeoGeometry::LineString(_)))
            .count(),
    })
    .map_err(jserr)
}

// ---------------------------------------------------------------------------
// Geographic sidecars, layouts, and `.pwd` promotion (see [`geo`])
// ---------------------------------------------------------------------------

/// Parse a geographic sidecar (buscoords CSV, aliased CSV/JSON records,
/// GeoJSON) from raw dropped bytes; `hint` is the file name ("" to sniff).
/// Returns `{ layer, diagnostics, n_points, n_routes }` — the layer as its
/// canonical `.geo.json` document, ready for [`apply_geo`]. Untrusted input
/// rejects as a `JsError`, never a panic.
#[wasm_bindgen]
pub fn parse_geo(bytes: &[u8], hint: &str) -> Result<String, JsValue> {
    ensure_input_bytes(bytes)?;
    install_panic_hook();
    geo::parse_geo_impl(bytes, hint).map_err(jserr)
}

/// Apply a [`parse_geo`] layer onto a case network: matched bus points land in
/// `Bus.location`, matched routes in `Branch.route` (matching by uid, external
/// id, name, and the unordered endpoint pair — upstream semantics). Returns
/// the refreshed `ingest_case` payload plus a `report` of matched/unmatched
/// counts; errors when nothing matched.
#[wasm_bindgen]
pub fn apply_geo(module_json: &str, layer_geojson: &str) -> Result<String, JsValue> {
    ensure_input_text(module_json)?;
    install_panic_hook();
    geo::apply_geo_impl(module_json, layer_geojson).map_err(jserr)
}

/// Stamp a computed layout (bus id => `[lon, lat]`) onto a case network with
/// `kind` provenance (`synthetic` or `manual`). Returns the refreshed
/// `ingest_case` payload plus `layer`, the stamped layout as a canonical
/// `.geo.json` document.
#[wasm_bindgen]
pub fn apply_layout(module_json: &str, coords_json: &str, kind: &str) -> Result<String, JsValue> {
    ensure_input_text(module_json)?;
    install_panic_hook();
    geo::apply_layout_impl(module_json, coords_json, kind).map_err(jserr)
}

/// A case's coordinates as a canonical `.geo.json` document (one point per
/// located bus, one route per routed branch, provenance preserved). Errors
/// when the case carries none.
#[wasm_bindgen]
pub fn extract_geo(module_json: &str) -> Result<String, JsValue> {
    ensure_input_text(module_json)?;
    install_panic_hook();
    geo::extract_geo_impl(module_json).map_err(jserr)
}

/// Schematic layout of a multiconductor graph (the `graph` of `ingest_dist_case`): columnar bus
/// positions, routed branch segments, edge roles and the display forest. `options_json` may be
/// empty for the defaults (`{"strategy":"tidy","dx":120,"dy":28}`).
#[wasm_bindgen]
pub fn mc_schematic_layout(graph_json: &str, options_json: &str) -> Result<String, JsValue> {
    ensure_input_text(graph_json)?;
    install_panic_hook();
    let graph: powerio_dist::DistGraph = serde_json::from_str(graph_json).map_err(jserr)?;
    let options: tellegen::schematic::SchematicOptions = if options_json.trim().is_empty() {
        Default::default()
    } else {
        serde_json::from_str(options_json).map_err(jserr)?
    };
    serde_json::to_string(&tellegen::schematic::schematic_layout(&graph, &options)).map_err(jserr)
}

/// Solve an explicit resistive DC network with converter voltage/power/current
/// controls. This is independent of the AC-network DC power-flow approximation.
#[wasm_bindgen]
pub fn solve_dc_grid(input_json: &str) -> Result<String, JsValue> {
    ensure_input_text(input_json)?;
    install_panic_hook();
    let grid: tellegen::dc_grid::DcGrid = serde_json::from_str(input_json).map_err(jserr)?;
    let result = tellegen::dc_grid::solve(&grid).map_err(jserr)?;
    serde_json::to_string(&result).map_err(jserr)
}

/// Detailed VSC/LCC study with converter Q/voltage controls and optional source regulators.
#[wasm_bindgen]
pub fn solve_ac_dc(
    module_json: &str,
    formulation: &str,
    automatic_regulators: bool,
) -> Result<String, JsValue> {
    ensure_input_text(module_json)?;
    install_panic_hook();
    let mode: tellegen::Problem =
        serde_json::from_value(serde_json::Value::String(formulation.to_owned())).map_err(jserr)?;
    tellegen::ac_dc::solve_module_json_with_regulators(module_json, mode, automatic_regulators)
        .map_err(jserr)
}

/// Substation overview layout of a balanced network (`txSchematicLayout` in `@tellegen/engine`):
/// columnar bus positions, busbars, substation boxes, routed branch segments and edge roles, in
/// the units of the seed positions. `options_json` may be empty for the defaults.
#[wasm_bindgen]
pub fn tx_schematic_layout(input_json: &str, options_json: &str) -> Result<String, JsValue> {
    ensure_input_text(input_json)?;
    install_panic_hook();
    let input: tellegen::tx_schematic::TxLayoutInput =
        serde_json::from_str(input_json).map_err(jserr)?;
    input.validate().map_err(jserr)?;
    let options: tellegen::tx_schematic::TxLayoutOptions = if options_json.trim().is_empty() {
        Default::default()
    } else {
        serde_json::from_str(options_json).map_err(jserr)?
    };
    serde_json::to_string(&tellegen::tx_schematic::tx_schematic_layout(
        &input, &options,
    ))
    .map_err(jserr)
}

/// Fill case coordinates from a PowerWorld `.pwd` sibling: substation symbols
/// project to approximate longitude/latitude and join onto buses through the
/// `SubNum` extras key. Returns the refreshed `ingest_case` payload plus a
/// `report`; errors when no bus joined.
#[wasm_bindgen]
pub fn apply_display_geo(module_json: &str, bytes: &[u8]) -> Result<String, JsValue> {
    ensure_input_text(module_json)?;
    ensure_input_bytes(bytes)?;
    install_panic_hook();
    geo::apply_display_geo_impl(module_json, bytes).map_err(jserr)
}

/// Discover calculation settings supported by this WASM build.
#[wasm_bindgen]
pub fn describe_settings() -> String {
    tellegen::settings::describe().to_string()
}

#[wasm_bindgen]
pub fn resolve_settings(request: &str) -> Result<String, JsValue> {
    ensure_input_text(request)?;
    let request = serde_json::from_str(request).map_err(jserr)?;
    serde_json::to_string(&tellegen::settings::resolve(&request).map_err(jserr)?).map_err(jserr)
}

#[wasm_bindgen]
pub fn calculate_with_settings(request: &str) -> Result<String, JsValue> {
    ensure_input_text(request)?;
    let request = serde_json::from_str(request).map_err(jserr)?;
    serde_json::to_string(&tellegen::settings::calculate_coded(&request, None).map_err(engine_err)?)
        .map_err(jserr)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    /// Parse in-memory MATPOWER text over the module route (tests only).
    fn parse_matpower(text: &str) -> powerio::BalancedNetwork {
        parse_case_module(text.as_bytes(), "matpower")
            .expect("parse matpower")
            .into_value()
    }

    #[test]
    fn equipment_payload_survives_ingest_without_coordinates() {
        let mut net = parse_matpower(CASE14_NO_COORDS);
        let bus = net.buses()[0].id;
        net.shunts_mut().push(powerio::Shunt::new(bus, 0.0, -20.0));
        let mut h = powerio::Hvdc::new(bus, net.buses()[1].id);
        h.pf = 20.0;
        h.pt = 19.0;
        net.hvdc_mut().push(h);
        let value = ingest_value(&net, &[], vec![], None).unwrap();
        assert_eq!(value["topology"]["equipment"]["hvdc"][0]["pf_mw"], 20.0);
        let shunts = value["topology"]["equipment"]["shunts"].as_array().unwrap();
        assert_eq!(shunts.last().unwrap()["b_mvar"], -20.0);
        assert_eq!(
            value["topology"]["branches"].as_array().unwrap().len(),
            net.branches().len()
        );
    }

    #[test]
    fn byte_input_limit_is_inclusive_without_allocating_the_boundary() {
        assert_eq!(ensure_input_len(MAX_INPUT_BYTES), Ok(()));
        assert_eq!(ensure_input_len(MAX_INPUT_BYTES + 1), Err(INPUT_TOO_LARGE));
    }

    const CASE14_NO_COORDS: &str = "\
function mpc = case14synthetic
mpc.version = '2';
mpc.baseMVA = 100;
mpc.bus = [
 1 3 0 0 0 0 1 1 0 230 1 1.1 0.9;
 2 1 21.7 12.7 0 0 1 1 0 230 1 1.1 0.9;
 3 1 94.2 19 0 0 1 1 0 230 1 1.1 0.9;
 4 1 47.8 -3.9 0 0 1 1 0 230 1 1.1 0.9;
 5 1 7.6 1.6 0 0 1 1 0 230 1 1.1 0.9;
 6 2 11.2 7.5 0 0 1 1 0 230 1 1.1 0.9;
 7 1 0 0 0 0 1 1 0 230 1 1.1 0.9;
 8 2 0 0 0 0 1 1 0 230 1 1.1 0.9;
 9 1 29.5 16.6 0 0 1 1 0 230 1 1.1 0.9;
 10 1 9 5.8 0 0 1 1 0 230 1 1.1 0.9;
 11 1 3.5 1.8 0 0 1 1 0 230 1 1.1 0.9;
 12 1 6.1 1.6 0 0 1 1 0 230 1 1.1 0.9;
 13 1 13.5 5.8 0 0 1 1 0 230 1 1.1 0.9;
 14 1 14.9 5 0 0 1 1 0 230 1 1.1 0.9;
];
mpc.gen = [
 1 232.4 0 300 -300 1 100 1 332 0 0 0 0 0 0 0 0 0 0 0 0;
 6 40 0 300 -300 1 100 1 140 0 0 0 0 0 0 0 0 0 0 0 0;
 8 0 0 300 -300 1 100 1 100 0 0 0 0 0 0 0 0 0 0 0 0;
];
mpc.branch = [
 1 2 0.01938 0.05917 0.0528 9900 0 0 0 0 1 -360 360;
 1 5 0.05403 0.22304 0.0492 9900 0 0 0 0 1 -360 360;
 2 3 0.04699 0.19797 0.0438 9900 0 0 0 0 1 -360 360;
 2 4 0.05811 0.17632 0.034 9900 0 0 0 0 1 -360 360;
 2 5 0.05695 0.17388 0.0346 9900 0 0 0 0 1 -360 360;
 3 4 0.06701 0.17103 0.0128 9900 0 0 0 0 1 -360 360;
 4 5 0.01335 0.04211 0 9900 0 0 0 0 1 -360 360;
 4 7 0 0.20912 0 9900 0 0 0.978 0 1 -360 360;
 4 9 0 0.55618 0 9900 0 0 0.969 0 1 -360 360;
 5 6 0 0.25202 0 9900 0 0 0.932 0 1 -360 360;
 6 11 0.09498 0.1989 0 9900 0 0 0 0 1 -360 360;
 6 12 0.12291 0.25581 0 9900 0 0 0 0 1 -360 360;
 6 13 0.06615 0.13027 0 9900 0 0 0 0 1 -360 360;
 7 8 0 0.17615 0 9900 0 0 0 0 1 -360 360;
 7 9 0 0.11001 0 9900 0 0 0 0 1 -360 360;
 9 10 0.03181 0.0845 0 9900 0 0 0 0 1 -360 360;
 9 14 0.12711 0.27038 0 9900 0 0 0 0 1 -360 360;
 10 11 0.08205 0.19207 0 9900 0 0 0 0 1 -360 360;
 12 13 0.22092 0.19988 0 9900 0 0 0 0 1 -360 360;
 13 14 0.17093 0.34802 0 9900 0 0 0 0 1 -360 360;
];
mpc.gencost = [
 2 0 0 3 0.043 20 0;
 2 0 0 3 0.25 20 0;
 2 0 0 3 0.01 20 0;
];
";

    #[test]
    fn matpower_without_coordinates_returns_topology_for_placement() {
        let out = ingest_case(CASE14_NO_COORDS.as_bytes(), "m").expect("ingest case14");
        let v: Value = serde_json::from_str(&out).unwrap();

        assert_eq!(v["n_bus"].as_u64().unwrap(), 14);
        assert_eq!(v["coords_kind"].as_str().unwrap(), "synthetic_pending");
        assert!(v["view"].is_null());
        assert!(v["module_json"]
            .as_str()
            .unwrap()
            .contains("case14synthetic"));
        assert_eq!(v["topology"]["buses"].as_array().unwrap().len(), 14);
        assert_eq!(v["topology"]["buses"][0]["vmin_pu"], 0.9);
        assert_eq!(v["topology"]["buses"][0]["vmax_pu"], 1.1);
        assert_eq!(v["topology"]["branches"].as_array().unwrap().len(), 20);
        assert_eq!(
            v["topology"]["buses"][1]["demand_mw"].as_f64().unwrap(),
            21.7
        );

        // A source without uids carries the ones PowerIO assigned, the bus
        // number and the branch terminals; the numeric id stays an edit key
        // and neither payload invents a row key.
        assert_eq!(v["topology"]["buses"][0]["uid"], "1");
        assert_eq!(v["topology"]["branches"][1]["uid"], "1-5");
        assert!(!v["module_json"].as_str().unwrap().contains("buses:0"));

        // Tap-changing rows 4-7, 4-9 and 5-6 are transformers; their ends are drawn as one
        // substation each, every other bus on its own.
        let topology = &v["topology"];
        let sub = |row: usize| topology["buses"][row]["substation"].as_u64().unwrap();
        assert_eq!(topology["buses"][0]["base_kv"], 230.0);
        assert_eq!((sub(3), sub(6), sub(8)), (sub(3), sub(3), sub(3)));
        assert_eq!(sub(4), sub(5));
        assert_ne!(sub(3), sub(4));
        assert_eq!(topology["substations"].as_array().unwrap().len(), 14 - 3);
        assert_eq!(topology["branches"][7]["transformer"], true);
        assert_eq!(topology["branches"][0]["transformer"], false);
    }

    #[test]
    fn normalized_ingest_still_reports_native_mw() {
        let raw = parse_matpower(CASE14_NO_COORDS);
        let normalized = raw.to_normalized().expect("normalize case14");

        let source = ingest_value(&raw, &[], Vec::new(), None).expect("ingest raw");
        let derived = ingest_value(&normalized, &[], Vec::new(), None).expect("ingest normalized");
        let close = |left: &Value, right: &Value| {
            let delta = left.as_f64().unwrap() - right.as_f64().unwrap();
            assert!(delta.abs() < 1e-9, "{left} != {right}");
        };
        close(&source["load_mw"], &derived["load_mw"]);
        close(&source["gen_mw"], &derived["gen_mw"]);
        close(
            &source["topology"]["buses"][1]["demand_mw"],
            &derived["topology"]["buses"][1]["demand_mw"],
        );
        close(
            &source["topology"]["branches"][0]["rate_mw"],
            &derived["topology"]["branches"][0]["rate_mw"],
        );
    }

    #[test]
    fn ingest_rejects_duplicate_source_uids() {
        let mut net = parse_matpower(CASE14_NO_COORDS);
        // Two rows carrying the same source uid would make an ambiguous
        // edit/persistence key; the ingest refuses before the browser sees it.
        net.buses_mut()[0].uid = Some("same-bus".into());
        net.buses_mut()[1].uid = Some("same-bus".into());
        let error = ingest_value(&net, &[], Vec::new(), None).unwrap_err();
        assert!(error.contains("duplicate bus uid"), "{error}");
    }

    #[test]
    fn co_located_and_unplaced_buses_keep_their_electrical_identity() {
        let mut net = parse_matpower(CASE14_NO_COORDS);
        for bus in net.buses_mut().iter_mut().take(2) {
            bus.location = Some(powerio::Location {
                x: -81.0,
                y: 35.0,
                kind: None,
            });
        }
        let value = ingest_value(&net, &[], Vec::new(), None).unwrap();
        let markers = value["view"]["buses"].as_array().unwrap();
        assert_eq!(markers.len(), 2);
        assert_eq!(
            markers[0]["source_position"],
            serde_json::json!([-81.0, 35.0])
        );
        assert_eq!(markers[1]["source_position"], markers[0]["source_position"]);
        assert_ne!(markers[0]["lon"], markers[1]["lon"]);
        assert_eq!(
            value["topology"]["buses"].as_array().unwrap().len(),
            net.buses().len()
        );
    }

    #[test]
    fn voltage_limits_survive_geographic_and_normalized_ingest() {
        let mut net = parse_matpower(CASE14_NO_COORDS);
        for (i, bus) in net.buses_mut().iter_mut().enumerate() {
            bus.location = Some(powerio::Location {
                x: -81.0 + i as f64 * 0.01,
                y: 35.0,
                kind: None,
            });
        }
        net.buses_mut()[1].vmin = 0.96;
        net.buses_mut()[1].vmax = 1.04;
        for source in [&net, &net.to_normalized().expect("normalize")] {
            let value = ingest_value(source, &[], Vec::new(), None).expect("ingest geographic");
            for key in ["view", "topology"] {
                let bus = &value[key]["buses"][1];
                assert_eq!(bus["id"], 2);
                assert_eq!(bus["vmin_pu"], 0.96);
                assert_eq!(bus["vmax_pu"], 1.04);
            }
        }
    }

    #[test]
    fn three_winding_transformer_topology_is_closed_but_canonical_payload_stays_typed() {
        let mut net = parse_matpower(CASE14_NO_COORDS);
        let windings = [1, 2, 3].map(|id| powerio::Winding::new(powerio::BusId(id)));
        let impedance = powerio::Impedance::new(0.02, 0.2, net.base_mva());
        net.transformers_3w_mut()
            .push(powerio::Transformer3W::new(windings, [impedance; 3]));

        let value = ingest_value(&net, &[], Vec::new(), None).expect("ingest 3W case");
        assert_eq!(value["n_bus"], 14);
        assert_eq!(value["n_branch"], 20);
        assert_eq!(value["topology"]["buses"].as_array().unwrap().len(), 15);
        assert_eq!(value["topology"]["branches"].as_array().unwrap().len(), 23);
        let star = &value["topology"]["buses"][14];
        assert_eq!(star["editable"], false);
        assert!(star.get("vmin_pu").is_none());
        assert!(star.get("vmax_pu").is_none());
        assert!(star["uid"].as_str().unwrap().starts_with("analysis:buses:"));
        for branch in &value["topology"]["branches"].as_array().unwrap()[20..] {
            assert_eq!(branch["to"], 15);
            assert_eq!(branch["editable"], false);
            assert!(branch["uid"]
                .as_str()
                .unwrap()
                .starts_with("analysis:branches:"));
        }
        let dynamic = powerio::PioModule::new(PioValue::BalancedNetwork(net));
        let module_json = serialize_module(&dynamic).expect("PowerIO IR");
        let canonical = tellegen::ir::balanced_module(
            deserialize_module(&module_json).expect("read PowerIO IR"),
        )
        .expect("balanced network");
        assert_eq!(canonical.value().buses().len(), 14);
        assert_eq!(canonical.value().branches().len(), 20);
        assert_eq!(canonical.value().transformers_3w().len(), 1);
    }

    #[test]
    fn topology_marks_only_solver_rows_editable() {
        let mut net = parse_matpower(CASE14_NO_COORDS);
        net.buses_mut()[0].kind = powerio::BusType::Isolated;
        net.branches_mut()[0].in_service = false;
        let self_loop_from = net.branches()[1].from;
        net.branches_mut()[1].to = self_loop_from;

        let value = ingest_value(&net, &[], Vec::new(), None).expect("ingest filtered rows");
        assert_eq!(value["topology"]["buses"][0]["editable"], false);
        assert_eq!(value["topology"]["branches"][0]["editable"], false);
        assert_eq!(value["topology"]["branches"][1]["editable"], false);
    }

    #[test]
    fn json_drop_classification_comes_from_powerio_bytes() {
        let transmission = classify_json_drop_value(PM_NO_QMAX.as_bytes()).expect("classify PM");
        assert_eq!(transmission.kind, "transmission");
        assert_eq!(transmission.format, Some("powermodels-json"));

        // PMD's explicit model marker takes precedence over the baseMVA,
        // branch and gen fields it can share with PowerModels JSON.
        for (model, format) in [
            ("ENGINEERING", "pmd-json"),
            ("MATHEMATICAL", "pmd-math-json"),
        ] {
            let pmd = serde_json::to_vec(&serde_json::json!({
                "data_model": model, "baseMVA": 100.0,
                "bus": {}, "branch": {}, "gen": {}
            }))
            .expect("PMD JSON bytes");
            let distribution = classify_json_drop_value(&pmd).expect("classify PMD");
            assert_eq!(distribution.kind, "distribution");
            assert_eq!(distribution.format, Some(format));
        }

        let net = parse_matpower(CASE14_NO_COORDS);
        let module = serialize_module(&powerio::PioModule::new(
            powerio::PioValue::BalancedNetwork(net),
        ))
        .expect("module JSON");
        let mut bom_module = b"\xef\xbb\xbf".to_vec();
        bom_module.extend_from_slice(module.as_bytes());
        let module_class =
            classify_json_drop_value(&bom_module).expect("classify BOM-prefixed module");
        assert_eq!(module_class.kind, "module");
        assert_eq!(module_class.format, None);

        let mut invalid = br#"{"base_mva":100,"buses":[]"#.to_vec();
        invalid.push(0xff);
        invalid.push(b'}');
        let unknown = classify_json_drop_value(&invalid).expect("invalid UTF-8 classifies unknown");
        assert_eq!(unknown.kind, "unknown");
        assert!(std::str::from_utf8(&invalid).is_err());
        assert!(dist::ingest_dist_bytes(&invalid, "bmopf-json").is_err());
    }

    #[cfg(feature = "sensitivity")]
    #[test]
    fn unified_json_drop_ingests_bare_families_and_preserves_unresolved_bytes() {
        let transmission =
            ingest_json_drop_value(PM_NO_QMAX.as_bytes()).expect("ingest PowerModels JSON");
        assert_eq!(transmission.kind, "transmission");
        assert_eq!(transmission.format, Some("powermodels-json"));
        assert_eq!(transmission.payload["n_bus"], 2);
        assert!(transmission.payload["diagnostics"].is_array());
        assert!(transmission.payload["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .all(serde_json::Value::is_object));

        let distribution =
            ingest_json_drop_value(include_bytes!("../tests/fixtures/dist/micro_pmd.json"))
                .expect("ingest PMD JSON");
        assert_eq!(distribution.kind, "distribution");
        assert_eq!(distribution.format, Some("pmd-json"));
        assert_eq!(distribution.payload["model"], "multiconductor");
        assert_eq!(distribution.payload["n_bus"], 1);
        assert!(distribution.payload["diagnostics"].is_array());

        // Since PowerIO 0.11.8, PMD's `data_model` marker decides the family
        // even when the tables are shaped like PowerModels'.
        let pmd_marked =
            classify_json_drop_value(br#"{"baseMVA":100.0,"bus":{},"data_model":"ENGINEERING"}"#)
                .expect("classify a PMD-marked document");
        assert_eq!(pmd_marked.kind, "distribution");

        // Without a PMD model marker, these strong transmission and
        // distribution markers conflict and must leave the bytes unresolved.

        let ambiguous = ingest_json_drop_value(br#"{"baseMVA":100.0,"voltage_source":{}}"#)
            .expect("ambiguous JSON remains unresolved");
        assert_eq!(ambiguous.kind, "ambiguous");
        assert_eq!(ambiguous.format, None);
        assert!(ambiguous.payload.is_null());

        let unknown = ingest_json_drop_value(b"{\"unrecognized\":true}")
            .expect("unknown JSON remains unresolved");
        assert_eq!(unknown.kind, "unknown");
        assert_eq!(unknown.format, None);
        assert!(unknown.payload.is_null());

        let invalid_utf8 = ingest_json_drop_value(b"{\"base_mva\":100,\"buses\":[]\xff}")
            .expect("invalid UTF-8 remains unresolved");
        assert_eq!(invalid_utf8.kind, "unknown");
        assert!(invalid_utf8.payload.is_null());

        let serialized = serde_json::to_value(transmission).expect("serialize drop result");
        let keys = serialized.as_object().expect("drop result object");
        assert_eq!(keys.len(), 3);
        assert!(keys.contains_key("kind"));
        assert!(keys.contains_key("format"));
        assert!(keys.contains_key("payload"));
    }

    #[test]
    fn module_reader_error_is_not_prefixed_twice() {
        // A document that is not PowerIO IR is refused by the reader; its
        // message must reach the caller once, with no prefix stacked on by
        // this crate.
        let error = dist::ingest_dist_module(r#"{"model_kind":"multiconductor","model":{}}"#)
            .expect_err("malformed module");
        assert_eq!(error.matches("not PowerIO IR").count(), 1, "{error}");
    }

    #[cfg(feature = "sensitivity")]
    #[test]
    fn study_argument_parsing() {
        // The `#[wasm_bindgen] Study` struct can't be exercised natively (returning
        // an exported struct crosses the wasm ABI), and JsError can't be constructed
        // off-wasm — so the end-to-end binding is covered by the browser (Playwright) and
        // the engine `tellegen::Study` is unit-tested in the engine crate. Here we cover
        // this shim's own logic: parsing the JSON arguments (success paths).
        assert!(matches!(
            parse_problem("dcopf").unwrap(),
            tellegen::Problem::DcOpf
        ));
        assert!(matches!(
            parse_problem("acpf").unwrap(),
            tellegen::Problem::AcPf
        ));
        let edits = parse_edits(
            r#"[{"kind":"add_load","bus":3,"p_mw":10.0},{"kind":"adjust_branch_rating","branch":2,"delta_mw":-25.0}]"#,
        )
        .unwrap();
        assert_eq!(edits.len(), 2);
        // The element key also accepts the powerio row-uid string form.
        let edits = parse_edits(
            r#"[{"kind":"add_load","bus":"buses:2","p_mw":10.0},{"kind":"adjust_branch_rating","branch":"branches:1","delta_mw":-25.0}]"#,
        )
        .unwrap();
        assert_eq!(edits.len(), 2);
        assert!(parse_edits("").unwrap().is_empty());
        assert!(parse_edits("   ").unwrap().is_empty());

        // The `commit` sensitivity argument: a `SensRequest[]`, empty/blank for none.
        let sens = parse_sensitivities(
            r#"[{"operand":{"Price":"Active"},"parameter":{"Demand":"Active"},"indices":[1]}]"#,
        )
        .unwrap();
        assert_eq!(sens.len(), 1);
        assert!(parse_sensitivities("").unwrap().is_empty());
        assert!(parse_sensitivities("   ").unwrap().is_empty());
    }

    #[cfg(feature = "sensitivity")]
    fn case14_module_json() -> String {
        let module = powerio::PioModule::new(powerio::PioValue::BalancedNetwork(parse_matpower(
            CASE14_NO_COORDS,
        )));
        serialize_module(&module).expect("module JSON")
    }

    #[cfg(feature = "sensitivity")]
    #[test]
    fn a_saved_module_ingests_as_a_fresh_case_at_the_committed_point() {
        // Study::save_module -> the unified JSON drop: the saved file is a
        // plain stored PowerIO module holding the materialized network, so it
        // ingests under the `module` kind as a fresh base with no sliders to
        // restore. The committed edit rides along as descriptive history.
        let net = case14_module_json();
        let mut study = tellegen::Study::new(&net, tellegen::Problem::DcOpf).expect("study");
        study
            .commit(&[tellegen::NetworkEdit::AddLoad {
                bus: tellegen::ElementKey::Id(2),
                p_mw: 10.0,
            }])
            .expect("commit");
        let text = study.save_module().expect("save_module");

        let value: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["schema"], "pio-ir");
        assert_eq!(value["version"], serde_json::json!(powerio::IR_VERSION));
        assert_eq!(value["history"][0]["name"], "tellegen.add_load");

        let restored = ingest_json_drop_value(text.as_bytes()).expect("ingest saved module");
        assert_eq!(restored.kind, "module");
        assert_eq!(restored.format, None);
        assert_eq!(restored.payload["n_bus"], 14);
        assert_eq!(restored.payload["module_json"], text);
    }

    #[cfg(feature = "sensitivity")]
    #[test]
    fn unified_json_drop_routes_each_module_kind() {
        // A stored module holding a balanced network ingests like a plain
        // network drop under the one `module` kind.
        let balanced_json = serialize_module(&powerio::PioModule::new(
            powerio::PioValue::BalancedNetwork(parse_matpower(CASE14_NO_COORDS)),
        ))
        .expect("balanced module JSON");
        let balanced =
            ingest_json_drop_value(balanced_json.as_bytes()).expect("ingest balanced module");
        assert_eq!(balanced.kind, "module");
        assert_eq!(balanced.format, None);
        assert_eq!(balanced.payload["n_bus"], 14);

        // A declared problem module remains the browser Study input. Its
        // network supplies the render payload without replacing the instance.
        let dc_instance = powerio::DcOpfInstance::from_network(parse_matpower(CASE14_NO_COORDS))
            .expect("DC OPF instance");
        let dc_instance_json = serialize_module(&powerio::PioModule::new(
            powerio::PioValue::DcOpfInstance(dc_instance),
        ))
        .expect("DC OPF instance module JSON");
        let dc_class = classify_json_drop_value(dc_instance_json.as_bytes())
            .expect("classify DC OPF instance module");
        assert_eq!(dc_class.kind, "module");
        let dc_drop = ingest_json_drop_value(dc_instance_json.as_bytes())
            .expect("ingest DC OPF instance module");
        assert_eq!(dc_drop.payload["n_bus"], 14);
        assert_eq!(dc_drop.payload["module_json"], dc_instance_json);

        let ac_opf = powerio::AcOpfInstance::from_network(parse_matpower(CASE14_NO_COORDS))
            .expect("AC OPF instance");
        let (ac_pf, _) = ac_opf.to_ac_pf().expect("AC PF instance");
        let pf_json = serialize_module(&powerio::PioModule::new(powerio::PioValue::AcPfInstance(
            ac_pf,
        )))
        .unwrap();
        assert_eq!(
            classify_json_drop_value(pf_json.as_bytes()).unwrap().kind,
            "module"
        );
        let pf_drop = ingest_json_drop_value(pf_json.as_bytes()).unwrap();
        assert_eq!(pf_drop.payload["formulation"], "acpf");
        assert_eq!(pf_drop.payload["module_json"], pf_json);
        assert_eq!(pf_drop.payload["n_bus"], 14);

        // Preserve the canonical AC OPF input; worker availability is a host
        // concern and must not require enabling POUNCE in this adapter.
        let opf_json = serialize_module(&powerio::PioModule::new(
            powerio::PioValue::AcOpfInstance(ac_opf),
        ))
        .unwrap();
        assert_eq!(
            classify_json_drop_value(opf_json.as_bytes()).unwrap().kind,
            "module"
        );
        let opf_drop = ingest_json_drop_value(opf_json.as_bytes()).unwrap();
        assert_eq!(opf_drop.payload["formulation"], "acopf");
        assert_eq!(opf_drop.payload["module_json"], opf_json);
        assert_eq!(opf_drop.payload["n_bus"], 14);

        // One holding a multiconductor network routes to the dist view.
        let dist_source = Source::from_memory(
            "micro.json",
            include_bytes!("../tests/fixtures/dist/micro_pmd.json").to_vec(),
        )
        .expect("dist source")
        .with_format(powerio::FormatId::new("pmd").expect("pmd format id"));
        let dist_module = powerio::parse(dist_source).expect("parse distribution module");
        let dist_json = serialize_module(&dist_module).expect("multiconductor network module JSON");
        let multiconductor =
            ingest_json_drop_value(dist_json.as_bytes()).expect("ingest multiconductor module");
        assert_eq!(multiconductor.kind, "module");
        assert_eq!(multiconductor.format, None);
        assert_eq!(multiconductor.payload["model"], "multiconductor");
        assert_eq!(multiconductor.payload["n_bus"], 1);

        // A BMOPF document with no calculation section parses to the
        // multiconductor network; the view reads it like any other
        // distribution module.
        let bmopf_source = Source::from_memory(
            "micro.json",
            include_bytes!("../tests/fixtures/dist/micro_bmopf.json").to_vec(),
        )
        .expect("BMOPF source")
        .with_format(powerio::FormatId::new("bmopf").expect("BMOPF format id"));
        let bmopf_module = powerio::parse(bmopf_source).expect("parse BMOPF instance module");
        assert!(
            matches!(bmopf_module.value(), PioValue::MulticonductorNetwork(_)),
            "{}",
            bmopf_module.value().type_name()
        );
        let bmopf_json = serialize_module(&bmopf_module).expect("BMOPF instance module JSON");
        let classification =
            classify_json_drop_value(bmopf_json.as_bytes()).expect("classify BMOPF module");
        assert_eq!(classification.kind, "module");
        let bmopf =
            ingest_json_drop_value(bmopf_json.as_bytes()).expect("ingest BMOPF instance module");
        assert_eq!(bmopf.kind, "module");
        assert_eq!(bmopf.payload["model"], "multiconductor");
        assert_eq!(bmopf.payload["n_bus"], 2);
    }

    #[cfg(feature = "mc-pf")]
    #[test]
    fn result_buffers_pack_the_tables_in_the_documented_order() {
        let text = include_str!("../../tellegen/tests/data/mc_pf/oracle_inputs/pf_dy_xfmr.json");
        let session = tellegen::McPfSession::new(
            tellegen::parse_bmopf_instance(text).unwrap(),
            tellegen::McPfOptions::default(),
        )
        .unwrap();
        let tables = session.result_tables().unwrap();
        let mut buffers = McPfResultBuffers::pack(tables.clone());
        let (t, p, s) = (
            tables.terminal_count(),
            tables.port_count(),
            tables.source_count(),
        );
        assert_eq!(
            buffers.counts(),
            vec![tables.iterations as u32, t as u32, p as u32, s as u32]
        );
        let strings: Vec<String> =
            serde_json::from_str(&buffers.take_strings().ok().unwrap()).unwrap();
        assert_eq!(strings, tables.strings);
        let indices = buffers.take_indices();
        let values = buffers.take_values();
        let mut at = 0;
        let mut next = |len: usize| {
            at += len;
            at - len..at
        };
        for column in [&tables.terminal_bus, &tables.terminal_name] {
            assert_eq!(&indices[next(t)], column.as_slice());
        }
        for column in [
            &tables.port_element,
            &tables.port_kind,
            &tables.port_branch,
            &tables.port_bus,
            &tables.port_terminal,
        ] {
            assert_eq!(&indices[next(p)], column.as_slice());
        }
        for column in [&tables.source_name, &tables.source_terminal] {
            assert_eq!(&indices[next(s)], column.as_slice());
        }
        assert_eq!(at, indices.len());
        let mut at = 0;
        let mut next = |len: usize| {
            at += 2 * len;
            at - 2 * len..at
        };
        for column in [
            &tables.terminal_voltage,
            &tables.terminal_current,
            &tables.terminal_power,
        ] {
            assert_eq!(&values[next(t)], column.as_slice());
        }
        for column in [&tables.port_current, &tables.port_power] {
            assert_eq!(&values[next(p)], column.as_slice());
        }
        for column in [&tables.source_current, &tables.source_power] {
            assert_eq!(&values[next(s)], column.as_slice());
        }
        assert_eq!(at, values.len());
    }

    #[cfg(feature = "sensitivity")]
    #[test]
    fn retained_json_drop_keeps_only_multiconductor_modules() {
        // A balanced drop is the serialized route unchanged and keeps nothing.
        let balanced_json = serialize_module(&powerio::PioModule::new(
            powerio::PioValue::BalancedNetwork(parse_matpower(CASE14_NO_COORDS)),
        ))
        .unwrap();
        let (balanced, kept) = ingest_json_drop_parts(balanced_json.as_bytes(), true).unwrap();
        assert!(kept.is_none());
        assert_eq!(balanced.payload["module_json"], balanced_json);

        // A raw BMOPF case and a stored multiconductor module are kept, and
        // the payload says so in place of carrying the module text.
        let bmopf =
            include_bytes!("../../tellegen/tests/data/mc_pf/oracle_inputs/pf_1ph_line.json");
        let stored = serialize_module(&{
            let source = Source::from_memory("line.json", bmopf.to_vec())
                .unwrap()
                .with_format(powerio::FormatId::new("bmopf").unwrap());
            powerio::parse(source).unwrap()
        })
        .unwrap();
        for bytes in [&bmopf[..], stored.as_bytes()] {
            let (drop, kept) = ingest_json_drop_parts(bytes, true).unwrap();
            let serialized = ingest_json_drop_value(bytes).unwrap();
            assert_eq!(drop.kind, serialized.kind);
            assert_eq!(drop.payload["input_retained"], true);
            assert!(drop.payload.get("module_json").is_none());
            assert_eq!(drop.payload["n_bus"], serialized.payload["n_bus"]);
            let input = McInput::retain(kept.expect("kept module"));
            // The kept module writes the IR the serialized route returned.
            assert_eq!(
                input.module_json().ok().unwrap(),
                serialized.payload["module_json"].as_str().unwrap()
            );
            #[cfg(feature = "mc-pf")]
            {
                let session = McPfSession::from_input(&input, "").ok().unwrap();
                let edited = session.input().ok().unwrap();
                assert_eq!(edited.module_json().ok(), session.input_module().ok());
            }
        }
    }

    #[test]
    fn anonymous_drop_uses_the_powerio_reader() {
        let bytes = CASE14_NO_COORDS.as_bytes();
        let explicit = parse_case_module(bytes, "matpower").unwrap();
        let dropped = parse_case_module(bytes, ".m").unwrap();
        assert_eq!(dropped.value().name(), explicit.value().name());
        assert_eq!(dropped.value().buses(), explicit.value().buses());
        assert!(parse_case_module(bytes, ".m/path").is_err());
        assert!(parse_case_module(&[0xff, 0xfe], ".m").is_err());
    }

    #[test]
    fn aux_ingest_materializes_substation_locations_in_the_retained_module() {
        let aux = b"DATA (Substation, [SubNum, Latitude, Longitude])\n{\n12 35.0 -81.0\n}\n\
                    DATA (Bus, [BusNum, BusName, BusNomVolt, BusSlack, SubNum])\n{\n\
                    1 \"ALPHA\" 138 \"YES\" 12\n}\n";

        for format in ["aux", "powerworld", ".aux"] {
            let payload = ingest_case_value(aux, format).expect("ingest PowerWorld aux");
            assert_eq!(payload["view"]["buses"][0]["lon"], -81.0);
            assert_eq!(payload["view"]["buses"][0]["lat"], 35.0);
            assert_eq!(payload["view"]["substations"][0]["key"], "sub:12");
            assert_eq!(payload["view"]["substations"][0]["source"], "declared");
            assert_eq!(payload["view"]["buses"][0]["base_kv"], 138.0);

            let module_json = payload["module_json"]
                .as_str()
                .expect("retained module JSON");
            let module = deserialize_module(module_json).expect("read retained module");
            let module: powerio::PioModule<powerio::BalancedNetwork> =
                tellegen::ir::balanced_module(module).expect("retained balanced network");
            let location = module.value().buses()[0]
                .location
                .expect("materialized bus location");
            assert_eq!((location.x, location.y), (-81.0, 35.0));
        }
    }

    #[cfg(feature = "sensitivity")]
    #[test]
    fn unified_json_drop_rejects_a_malformed_module_after_classification() {
        let malformed = br#"{"schema":"pio-ir","version":2}"#;
        assert_eq!(powerio::classify_json_bytes(malformed), JsonClass::Module);
        assert!(ingest_json_drop_value(malformed).is_err());
    }

    #[cfg(feature = "sensitivity")]
    #[test]
    fn a_retired_study_document_is_not_a_module() {
        // The tellegen.study format is gone: classification is powerio's rule
        // alone, so the retired header is ordinary unrecognized JSON — never
        // a module, never a restored session.
        let retired = br#"{"schema":"tellegen.study","version":1,"module":{},"formulation":"dcopf","options":{},"commits":[]}"#;
        let classified = classify_json_drop_value(retired).expect("classification");
        assert_ne!(classified.kind, "module");
        let ingested = ingest_json_drop_value(retired).expect("ingest");
        assert_ne!(ingested.kind, "module");
        assert!(ingested.payload.is_null(), "payload: {}", ingested.payload);
    }

    #[cfg(feature = "sensitivity")]
    #[test]
    fn export_rejects_an_unknown_format_without_panicking() {
        let net = case14_module_json();
        let study = tellegen::Study::new(&net, tellegen::Problem::DcOpf).expect("study");
        assert!(study.export("nonesuch").is_err());
        assert!(study.export("").is_err());
    }

    /// A PowerModels generator that omits `qmax` reads as an unbounded reactive
    /// limit, which powerio carries as `+Inf`. JSON has no `Inf` literal, so
    /// powerio spells it as the string `"Infinity"` and reads it back the same
    /// way: the PowerIO IR this payload hands the Study round-trips
    /// the unbounded limit, and the case both views and studies.
    #[test]
    fn a_case_with_an_unbounded_reactive_limit_reaches_a_study() {
        let out = ingest_case(PM_NO_QMAX.as_bytes(), "powermodels-json").expect("ingest");
        let v: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["n_bus"].as_u64().unwrap(), 2);

        let module_json = v["module_json"].as_str().unwrap();
        assert!(
            module_json.contains("\"qmax\": \"Infinity\"")
                || module_json.contains("\"qmax\":\"Infinity\""),
            "expected a string-spelled qmax in PowerIO IR, got: {module_json}"
        );
        let module = tellegen::ir::balanced_module(
            deserialize_module(module_json).expect("read PowerIO IR"),
        )
        .expect("balanced network");
        let qmax = module.value().generators()[0].qmax;
        assert!(
            qmax.is_infinite() && qmax.is_sign_positive(),
            "expected qmax to read back as +Inf, got: {qmax}"
        );

        #[cfg(feature = "sensitivity")]
        tellegen::Study::new(module_json, tellegen::Problem::DcOpf).expect("study");
    }

    #[test]
    fn retained_balanced_ingest_roundtrips_geo_layout_and_study_without_module_json() {
        let mut retained =
            ingest_case_retained(PM_NO_QMAX.as_bytes(), "powermodels-json", None).expect("ingest");
        let payload: Value = serde_json::from_str(&retained.take_payload()).unwrap();
        assert_eq!(payload["n_bus"].as_u64(), Some(2));
        assert_eq!(payload["input_retained"].as_bool(), Some(true));
        assert!(
            payload.get("module_json").is_none(),
            "retained ingest should omit module_json"
        );
        let input = retained.take_input().expect("retained BalancedInput");

        // Stamp a layout directly on the retained handle.
        let mut stamped = input
            .apply_layout(r#"{"1":[-83.74,42.28],"2":[-83.70,42.30]}"#, "manual")
            .expect("apply_layout");
        let stamped_payload: Value = serde_json::from_str(&stamped.take_payload()).unwrap();
        assert_eq!(stamped_payload["input_retained"].as_bool(), Some(true));
        assert!(stamped_payload.get("module_json").is_none());
        assert!(stamped_payload["layer"].as_str().is_some());
        let located = stamped.take_input().expect("located BalancedInput");

        // Extract GeoJSON directly from the retained handle.
        let geo = located.extract_geo().expect("extract_geo");
        assert!(geo.contains("FeatureCollection"));

        // Re-apply the extracted GeoJSON onto the original unlocated handle.
        let mut applied = input.apply_geo(&geo).expect("apply_geo");
        let applied_payload: Value = serde_json::from_str(&applied.take_payload()).unwrap();
        assert_eq!(applied_payload["report"]["matched_buses"].as_u64(), Some(2));
        assert_eq!(applied_payload["input_retained"].as_bool(), Some(true));
        assert!(applied_payload.get("module_json").is_none());
        let applied_input = applied.take_input().expect("applied BalancedInput");

        // On-demand IR materialization still produces a valid PowerIO module.
        let ir = applied_input.module_json().expect("module_json");
        assert!(ir.contains("\"schema\""));

        // Study builds directly from the retained handle without IR round-trip,
        // matching Study::new when no explicit options are provided.
        #[cfg(feature = "sensitivity")]
        {
            let study =
                Study::from_input(&applied_input, "dcopf", None).expect("Study::from_input");
            let from_json = Study::new(&ir, "dcopf", None).expect("Study::new");
            let sol: Value = serde_json::from_str(&study.solution().expect("solution")).unwrap();
            assert_eq!(sol["status"].as_str(), Some("optimal"));

            // Plain DC OPF cases must not acquire a calculation_settings extension on save.
            let saved_retained: Value =
                serde_json::from_str(&study.save_module().expect("save_module")).unwrap();
            let saved_json: Value =
                serde_json::from_str(&from_json.save_module().expect("save_module")).unwrap();
            assert!(saved_retained["extensions"]
                .get("tellegen.calculation_settings")
                .is_none());
            assert!(saved_json["extensions"]
                .get("tellegen.calculation_settings")
                .is_none());

            // A saved module with an unknown future_option preserves settings_ignored diagnostics.
            let mut extended: Value = serde_json::from_str(&ir).unwrap();
            extended["extensions"] = serde_json::json!({
                "tellegen.calculation_settings": {
                    "version": 1,
                    "calculation": "dcopf",
                    "overrides": {"thermal": "rated", "future_option": 3}
                }
            });
            let extended_json = extended.to_string();
            let extended_input =
                BalancedInput::retain(deserialize_module(&extended_json).expect("deserialize"));
            let reopened_json = Study::new(&extended_json, "dcopf", None).expect("Study::new");
            let reopened_retained =
                Study::from_input(&extended_input, "dcopf", None).expect("Study::from_input");
            let diag_json: Value =
                serde_json::from_str(&reopened_json.solution().expect("solution")).unwrap();
            let diag_retained: Value =
                serde_json::from_str(&reopened_retained.solution().expect("solution")).unwrap();
            assert_eq!(diag_retained["diagnostics"], diag_json["diagnostics"]);
            let notices = diag_retained["diagnostics"]
                .as_array()
                .expect("diagnostics");
            assert!(notices.iter().any(|d| {
                d["code"].as_str() == Some("settings_ignored")
                    && d["message"]
                        .as_str()
                        .is_some_and(|m| m.contains("dcopf.future_option"))
            }));

            let settings_study = Study::from_input_with_settings(
                &applied_input,
                r#"{"calculation":"dcopf","overrides":{}}"#,
            )
            .expect("Study::from_input_with_settings");
            let sol2: Value =
                serde_json::from_str(&settings_study.solution().expect("solution")).unwrap();
            assert_eq!(sol2["status"].as_str(), Some("optimal"));
        }
    }

    /// Two buses, one generator with no `qmax`/`qmin`.
    const PM_NO_QMAX: &str = r#"{
      "name": "nq",
      "baseMVA": 100.0,
      "per_unit": true,
      "bus": {
        "1": {"index": 1, "bus_i": 1, "bus_type": 3, "vm": 1.0, "va": 0.0, "base_kv": 230.0, "vmax": 1.1, "vmin": 0.9},
        "2": {"index": 2, "bus_i": 2, "bus_type": 1, "vm": 1.0, "va": 0.0, "base_kv": 230.0, "vmax": 1.1, "vmin": 0.9}
      },
      "gen": {
        "1": {"index": 1, "gen_bus": 1, "pg": 0.5, "qg": 0.0, "pmax": 2.0, "pmin": 0.0, "vg": 1.0, "mbase": 100.0,
              "gen_status": 1, "model": 2, "ncost": 3, "cost": [0.0, 10.0, 0.0]}
      },
      "load": {"1": {"index": 1, "load_bus": 2, "pd": 0.5, "qd": 0.1, "status": 1}},
      "branch": {
        "1": {"index": 1, "f_bus": 1, "t_bus": 2, "br_r": 0.01, "br_x": 0.1, "b_fr": 0.0, "b_to": 0.0,
              "g_fr": 0.0, "g_to": 0.0, "tap": 1.0, "shift": 0.0, "br_status": 1, "rate_a": 2.0,
              "angmin": -0.5, "angmax": 0.5, "transformer": false}
      },
      "shunt": {}, "storage": {}, "switch": {}, "dcline": {}
    }"#;
}

/// AC power flow with bounded, explicit transformer and switched-shunt control.
#[wasm_bindgen]
pub fn solve_regulated(module_json: &str) -> Result<String, JsValue> {
    ensure_input_text(module_json)?;
    install_panic_hook();
    tellegen::regulation::solve_module_json(module_json).map_err(jserr)
}
