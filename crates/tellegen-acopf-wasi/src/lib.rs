//! Raw WASI ABI for the development-only browser AC OPF worker.
//!
//! The shipping wasm-bindgen adapter deliberately excludes POUNCE. This small
//! reactor is built separately for `wasm32-wasip1`, loaded in its own Worker,
//! and communicates only with length-prefixed UTF-8 JSON buffers.

#![cfg(feature = "acopf")]

// Unused in native builds, which keep the platform allocator.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
mod grow_alloc;

use std::alloc::{alloc, dealloc, Layout};
use std::panic::{catch_unwind, AssertUnwindSafe};

use tellegen::{EngineError, ErrorCode};

#[cfg(target_arch = "wasm32")]
#[global_allocator]
static ALLOCATOR: grow_alloc::GrowAhead = grow_alloc::GrowAhead;

const PREFIX: usize = std::mem::size_of::<u32>();

fn layout_for(len: usize) -> Option<Layout> {
    Layout::from_size_align(len, 1).ok()
}

/// Allocate an input buffer for JavaScript. The same length must be supplied
/// to [`tellegen_acopf_dealloc`].
#[no_mangle]
pub extern "C" fn tellegen_acopf_alloc(len: usize) -> *mut u8 {
    match layout_for(len) {
        // SAFETY: `len > 0` and `layout_for` returned a valid layout.
        Some(layout) if len > 0 => unsafe { alloc(layout) },
        _ => std::ptr::null_mut(),
    }
}

/// Release an input buffer allocated by [`tellegen_acopf_alloc`].
///
/// # Safety
/// `ptr` and `len` must identify one live allocation from
/// [`tellegen_acopf_alloc`].
#[no_mangle]
pub unsafe extern "C" fn tellegen_acopf_dealloc(ptr: *mut u8, len: usize) {
    if ptr.is_null() {
        return;
    }
    if let Some(layout) = layout_for(len) {
        // SAFETY: guaranteed by the caller contract above.
        unsafe { dealloc(ptr, layout) };
    }
}

fn to_payload(text: &str) -> *mut u8 {
    let bytes = text.as_bytes();
    let Ok(len) = u32::try_from(bytes.len()) else {
        return std::ptr::null_mut();
    };
    let Some(layout) = layout_for(PREFIX + bytes.len()) else {
        return std::ptr::null_mut();
    };
    // SAFETY: the non-zero prefix makes this a non-zero allocation.
    let ptr = unsafe { alloc(layout) };
    if ptr.is_null() {
        return ptr;
    }
    // SAFETY: `ptr` owns the prefix and all payload bytes.
    unsafe {
        std::ptr::write_unaligned(ptr.cast::<u32>(), len);
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr.add(PREFIX), bytes.len());
    }
    ptr
}

/// The error payload: `error` is the message, unchanged, and `code` is one of
/// [`ErrorCode`]'s wire names.
fn error_payload(error: &EngineError) -> *mut u8 {
    to_payload(
        &serde_json::json!({ "error": error.message, "code": error.code.as_str() }).to_string(),
    )
}

/// Release a length-prefixed result returned by [`tellegen_acopf_solve`].
///
/// # Safety
/// `ptr` must identify one live result allocation from this module.
#[no_mangle]
pub unsafe extern "C" fn tellegen_acopf_free_payload(ptr: *mut u8) {
    if ptr.is_null() {
        return;
    }
    // SAFETY: every result begins with the prefix written by `to_payload`.
    let len = unsafe { std::ptr::read_unaligned(ptr.cast::<u32>()) } as usize;
    if let Some(layout) = layout_for(PREFIX + len) {
        // SAFETY: this is the same allocation and layout used by `to_payload`.
        unsafe { dealloc(ptr, layout) };
    }
}

unsafe fn input<'a>(
    ptr: *const u8,
    len: usize,
    name: &str,
    code: ErrorCode,
) -> Result<&'a str, EngineError> {
    if ptr.is_null() || len == 0 {
        return Err(EngineError::new(code, format!("{name} must not be empty")));
    }
    // SAFETY: the ABI caller promises a readable input allocation for this call.
    let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
    std::str::from_utf8(bytes)
        .map_err(|error| EngineError::new(code, format!("{name} is not UTF-8: {error}")))
}

/// Solve one canonical PowerIO module as nonlinear AC OPF.
///
/// Returns either a `SolveOutput` JSON object (the `SolveResponse` fields plus
/// `objective_kind`) or `{ "error": "...", "code": "..." }`.
///
/// This target aborts on panic, so the `catch_unwind` below catches nothing
/// in the shipped module: a panic traps the instance and the worker replaces
/// it. The guard only takes effect in native builds, such as the tests.
/// The worker is the cancellation boundary: terminating it stops a synchronous
/// solve without leaving a reusable wasm instance in an uncertain state.
///
/// # Safety
/// Both pointer/length pairs must describe initialized readable memory owned by
/// the caller for the duration of this call.
#[no_mangle]
pub unsafe extern "C" fn tellegen_acopf_solve(
    module_ptr: *const u8,
    module_len: usize,
    request_ptr: *const u8,
    request_len: usize,
) -> *mut u8 {
    match catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: forwarded from this function's caller contract.
        let module = unsafe {
            input(
                module_ptr,
                module_len,
                "module JSON",
                ErrorCode::InvalidInput,
            )
        }?;
        // SAFETY: forwarded from this function's caller contract.
        let request = unsafe {
            input(
                request_ptr,
                request_len,
                "request JSON",
                ErrorCode::InvalidRequest,
            )
        }?;
        let mut value: serde_json::Value = serde_json::from_str(request)
            .map_err(|e| EngineError::new(ErrorCode::InvalidRequest, e.to_string()))?;
        if let Some(scenario) = value.as_object_mut().and_then(|v| v.remove("scenario")) {
            let metrics = match scenario.as_str() {
                Some("metrics") => true,
                Some("solve") => false,
                _ => {
                    return Err(EngineError::new(
                        ErrorCode::InvalidRequest,
                        "Expected scenario metrics or solve",
                    ))
                }
            };
            tellegen::ac_scenario::solve_json(module, &value.to_string(), metrics)
        } else if let Some(policy) = value.as_object_mut().and_then(|v| v.remove("load_service")) {
            if !matches!(
                value.get("formulation").and_then(|v| v.as_str()),
                Some("acopf" | "acpf")
            ) {
                return Err(EngineError::new(
                    ErrorCode::InvalidRequest,
                    "AC load-service solve requires formulation acopf or acpf",
                ));
            }
            tellegen::load_service::optimize_json(module, &value.to_string(), &policy.to_string())
        } else if value.get("ac_dc").is_some() {
            if value.get("ac_dc") != Some(&serde_json::Value::Bool(true))
                || value.get("formulation").and_then(|v| v.as_str()) != Some("acopf")
                || value.as_object().is_none_or(|o| o.len() != 2)
            {
                return Err(EngineError::new(
                    ErrorCode::InvalidRequest,
                    "Joint AC/DC request accepts only formulation=acopf and ac_dc=true",
                ));
            }
            // The joint solve reports plain messages. Its failures are the
            // model refusing the case unless the message names another class.
            tellegen::ac_dc::solve_module_json(module, tellegen::Problem::Acopf).map_err(
                |message| {
                    let code = ErrorCode::from_message(&message).unwrap_or(ErrorCode::InvalidInput);
                    EngineError::new(code, message)
                },
            )
        } else {
            tellegen::solve_module_output_json(module, request)
        }
    })) {
        Ok(Ok(response)) => to_payload(&response),
        Ok(Err(error)) => error_payload(&error),
        Err(_) => error_payload(&EngineError::new(
            ErrorCode::Internal,
            "AC OPF solve panicked; the worker must be replaced",
        )),
    }
}

/// Optional progress messages use a reserved virtual descriptor on the
/// existing WASI fd_write import. A host predating controlled solves can
/// instantiate the same reactor and never receives a progress write.
#[cfg(target_arch = "wasm32")]
fn report(json: &str) -> bool {
    #[link(wasm_import_module = "wasi_snapshot_preview1")]
    extern "C" {
        #[link_name = "fd_write"]
        fn write(fd: u32, iovs: *const usize, count: usize, written: *mut usize) -> i32;
    }
    let iov = [json.as_ptr() as usize, json.len()];
    let mut written = 0;
    // SAFETY: a Preview 1 ciovec is a pointer and length. The host reads
    // the live string and writes a byte count only during this call.
    let errno = unsafe { write(0x7fff_fffe, iov.as_ptr(), 1, &mut written) };
    errno == 0 && written == json.len()
}

/// A stand-in for the host's progress listener in native builds (tests).
#[cfg(not(target_arch = "wasm32"))]
type NativeHost = Box<dyn FnMut(&str) -> bool>;

#[cfg(not(target_arch = "wasm32"))]
thread_local! {
    static HOST: std::cell::RefCell<Option<NativeHost>> = std::cell::RefCell::new(None);
}

#[cfg(not(target_arch = "wasm32"))]
fn report(json: &str) -> bool {
    HOST.with(|h| h.borrow_mut().as_mut().is_none_or(|f| f(json)))
}

/// How often a progress-reporting solve sends the point it has reached, so
/// a page that stops it by terminating the worker keeps a recent point.
const CHECKPOINT_INTERVAL: std::time::Duration = std::time::Duration::from_secs(2);

/// Solve one canonical PowerIO module as nonlinear AC OPF, reporting
/// progress on virtual WASI descriptor 0x7fff_fffe when
/// `with_progress` is nonzero. Mode 2 sends every iteration, while mode 1
/// throttles to ten per second. Both send each phase and a periodic checkpoint.
///
/// Returns a `SolveOutcome` JSON object (`{"outcome": "solved", ...}` or
/// `{"outcome": "stopped", ...}` for a solve its `solver` limits stopped) or
/// `{ "error": "...", "code": "..." }`.
///
/// # Safety
/// As [`tellegen_acopf_solve`].
#[no_mangle]
pub unsafe extern "C" fn tellegen_acopf_solve_controlled(
    module_ptr: *const u8,
    module_len: usize,
    request_ptr: *const u8,
    request_len: usize,
    with_progress: u32,
) -> *mut u8 {
    // SAFETY: the caller owns both buffers through this call.
    unsafe {
        controlled(
            module_ptr,
            module_len,
            request_ptr,
            request_len,
            with_progress,
            tellegen::solve_module_controlled_json,
        )
    }
}

/// Optional distribution dispatch. The versioned export also serves as the
/// capability check, independently of support for balanced AC dispatch.
///
/// # Safety
/// As [`tellegen_acopf_solve`].
#[cfg(feature = "distribution-opf")]
#[no_mangle]
pub unsafe extern "C" fn tellegen_mc_opf_solve_v1(
    module_ptr: *const u8,
    module_len: usize,
    request_ptr: *const u8,
    request_len: usize,
    with_progress: u32,
) -> *mut u8 {
    // SAFETY: the caller owns both buffers through this call.
    unsafe {
        controlled(
            module_ptr,
            module_len,
            request_ptr,
            request_len,
            with_progress,
            tellegen::distribution_opf::run_module_json,
        )
    }
}

unsafe fn controlled(
    module_ptr: *const u8,
    module_len: usize,
    request_ptr: *const u8,
    request_len: usize,
    with_progress: u32,
    solve: fn(&str, &str, tellegen::SolveControl) -> Result<String, EngineError>,
) -> *mut u8 {
    match catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: forwarded from this function's caller contract.
        let module = unsafe {
            input(
                module_ptr,
                module_len,
                "module JSON",
                ErrorCode::InvalidInput,
            )
        }?;
        // SAFETY: forwarded from this function's caller contract.
        let request = unsafe {
            input(
                request_ptr,
                request_len,
                "request JSON",
                ErrorCode::InvalidRequest,
            )
        }?;
        let mut control = tellegen::SolveControl::new();
        if with_progress == 2 {
            control = control.with_min_interval(std::time::Duration::ZERO);
        }
        if with_progress != 0 {
            control = control
                .with_checkpoints(CHECKPOINT_INTERVAL)
                .with_observer(|event| {
                    let go_on = serde_json::to_string(event).map_or(true, |json| report(&json));
                    if go_on {
                        tellegen::Flow::Continue
                    } else {
                        tellegen::Flow::Stop
                    }
                });
        }
        solve(module, request, control)
    })) {
        Ok(Ok(response)) => to_payload(&response),
        Ok(Err(error)) => error_payload(&error),
        Err(_) => error_payload(&EngineError::new(
            ErrorCode::Internal,
            "AC OPF solve panicked; the worker must be replaced",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_solver_includes_sensitivities() {
        let capabilities: serde_json::Value =
            serde_json::from_str(&tellegen::capabilities_json()).expect("capabilities JSON");
        let text = capabilities.to_string();
        assert!(text.contains("acopf"));
        // Deserializing the request proves that this separately built adapter
        // includes the sensitivity fields, which are feature-gated in Rust.
        let request: tellegen::SolveRequest = serde_json::from_str(
            r#"{"formulation":"acopf","sensitivities":[{"operand":{"Price":"Active"},"parameter":{"Demand":"Active"}}]}"#,
        ).expect("browser sensitivity request");
        assert_eq!(request.sensitivities.len(), 1);
    }

    fn payload(ptr: *mut u8) -> serde_json::Value {
        assert!(!ptr.is_null());
        // SAFETY: the function just returned this live payload.
        let len = unsafe { std::ptr::read_unaligned(ptr.cast::<u32>()) } as usize;
        // SAFETY: payload allocation owns PREFIX + len initialized bytes.
        let bytes = unsafe { std::slice::from_raw_parts(ptr.add(PREFIX), len) };
        let value = serde_json::from_slice(bytes).expect("payload JSON");
        // SAFETY: release the live payload once.
        unsafe { tellegen_acopf_free_payload(ptr) };
        value
    }

    #[cfg(feature = "distribution-opf")]
    #[test]
    fn dispatch_is_versioned_and_separate_from_balanced_solves() {
        const MODULE: &str = include_str!("../tests/fixtures/harbor.pio.json");
        let call = |module: &str, request: &str| {
            // SAFETY: both immutable input slices stay live until the call returns.
            payload(unsafe {
                tellegen_mc_opf_solve_v1(
                    module.as_ptr(),
                    module.len(),
                    request.as_ptr(),
                    request.len(),
                    1,
                )
            })
        };
        let inventory = call(MODULE, r#"{"calculation":"inspect"}"#);
        assert_eq!(inventory["channels"][0]["target"]["device"], "roof");
        assert_eq!(inventory["default_objective"], "source_import");
        let mut request = serde_json::json!({
            "calculation":"mc_linear_opf",
            "dispatch":{"controls":[{
                "target":inventory["channels"][0]["target"],
                "active_w":[75,1100],"reactive_var":[0,0]
            }]}
        });
        let linear = call(MODULE, &request.to_string());
        assert_eq!(linear["status"], "linear_estimate");
        assert!((linear["objective_value"].as_f64().unwrap() - 1.10).abs() < 1e-7);
        let measured = linear["checked"]["source_kw"].as_f64().unwrap();
        assert!((measured - 1.113106688).abs() < 1e-6);
        request["calculation"] = "mc_ac_opf".into();
        request["options"] = serde_json::json!({"start":"refine","options":{"collect_duals":true}});
        let nonlinear = call(MODULE, &request.to_string());
        assert_eq!(nonlinear["status"], "nonlinear_solution");
        assert_eq!(nonlinear["marginal_status"], "conditional");
        assert!((nonlinear["objective_value"].as_f64().unwrap() - measured).abs() < 1e-6);

        HOST.with(|h| *h.borrow_mut() = Some(Box::new(|_| false)));
        let stopped = call(MODULE, &request.to_string());
        HOST.with(|h| *h.borrow_mut() = None);
        assert_eq!(stopped["code"], "cancelled");
        assert_eq!(
            call(MODULE, r#"{"formulation":"acopf"}"#)["code"],
            "invalid_request"
        );
        assert_eq!(
            call(&case3_module(), r#"{"calculation":"inspect"}"#)["code"],
            "unsupported"
        );
        assert_eq!(
            call("", r#"{"calculation":"inspect"}"#)["code"],
            "invalid_input"
        );
    }

    const CASE3: &str = include_str!("../../../validation/evidence/studies/case3.m");

    fn case3_module() -> String {
        let source =
            powerio::Source::from_memory("case3.m", CASE3.as_bytes().to_vec()).expect("source");
        let module = powerio::parse(source).expect("parse case3");
        tellegen::ir::serialize_module(&module).expect("module JSON")
    }

    #[test]
    fn a_controlled_solve_reports_progress_and_checkpoints_and_can_be_stopped() {
        let module = case3_module();
        let events = std::rc::Rc::new(std::cell::RefCell::new(Vec::<serde_json::Value>::new()));
        let seen = events.clone();
        HOST.with(|h| {
            *h.borrow_mut() = Some(Box::new(move |json| {
                seen.borrow_mut().push(serde_json::from_str(json).unwrap());
                true
            }))
        });
        let request = r#"{"formulation":"acopf"}"#;
        // SAFETY: both buffers are live for the call.
        let value = payload(unsafe {
            tellegen_acopf_solve_controlled(
                module.as_ptr(),
                module.len(),
                request.as_ptr(),
                request.len(),
                1,
            )
        });
        assert_eq!(value["outcome"], "solved", "{value}");
        assert!(value["objective"].as_f64().is_some());
        let kinds: Vec<String> = events
            .borrow()
            .iter()
            .map(|e| e["event"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(kinds[0], "phase");
        assert!(kinds.iter().any(|k| k == "iteration"), "{kinds:?}");
        assert!(kinds.iter().any(|k| k == "checkpoint"), "{kinds:?}");

        events.borrow_mut().clear();
        // SAFETY: both buffers remain live for the call.
        let full = payload(unsafe {
            tellegen_acopf_solve_controlled(
                module.as_ptr(),
                module.len(),
                request.as_ptr(),
                request.len(),
                2,
            )
        });
        let mut count = 0_u64;
        for event in events.borrow().iter().filter(|e| e["event"] == "iteration") {
            count += 1;
            assert_eq!(event["iteration"], count);
        }
        assert!(count > 1);
        assert_eq!(full["iterations"]["total_nlp_iterations"], count);

        // The host's zero stops the solve, which keeps its last point.
        HOST.with(|h| {
            *h.borrow_mut() = Some(Box::new(|json| !json.contains("\"event\":\"iteration\"")))
        });
        // SAFETY: both buffers are live for the call.
        let value = payload(unsafe {
            tellegen_acopf_solve_controlled(
                module.as_ptr(),
                module.len(),
                request.as_ptr(),
                request.len(),
                1,
            )
        });
        assert_eq!(value["outcome"], "stopped", "{value}");
        assert_eq!(value["reason"], "requested");
        HOST.with(|h| *h.borrow_mut() = None);
    }

    #[test]
    fn empty_input_returns_structured_error() {
        // SAFETY: `(null, 0)` is deliberately accepted as an invalid empty input.
        let ptr = unsafe { tellegen_acopf_solve(std::ptr::null(), 0, std::ptr::null(), 0) };
        assert!(!ptr.is_null());
        // SAFETY: the function just returned this live payload.
        let len = unsafe { std::ptr::read_unaligned(ptr.cast::<u32>()) } as usize;
        // SAFETY: payload allocation owns PREFIX + len initialized bytes.
        let bytes = unsafe { std::slice::from_raw_parts(ptr.add(PREFIX), len) };
        let value: serde_json::Value = serde_json::from_slice(bytes).expect("error JSON");
        assert!(value["error"].as_str().unwrap().contains("module JSON"));
        assert_eq!(value["code"], "invalid_input");
        // SAFETY: release the live payload once.
        unsafe { tellegen_acopf_free_payload(ptr) };
    }
}
