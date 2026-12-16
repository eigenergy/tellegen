//! Raw WASI ABI for the experimental browser water worker.
//!
//! The shipping wasm-bindgen adapter excludes POUNCE (it reads std's clock,
//! which `wasm32-unknown-unknown` lacks, and it is EPL-2.0). This reactor is
//! built separately for `wasm32-wasip1`, loaded in its own worker, and
//! speaks length-prefixed UTF-8 JSON buffers:
//!
//! * [`tellegen_water_call`] runs one [`tellegen_water::api`] operation and
//!   returns `{"ok": <result>}` or `{"error": "..."}`;
//! * while it runs, each progress report goes to the imported
//!   `tellegen_water.progress(ptr, len) -> i32`, whose zero return stops the
//!   solve (terminating the worker also stops it, at once).
//!
//! Buffers: inputs come from [`tellegen_water_alloc`] and go back through
//! [`tellegen_water_dealloc`]; a result is a `u32` little-endian length
//! followed by that many bytes, released with
//! [`tellegen_water_free_payload`].

use std::alloc::{alloc, dealloc, Layout};
use std::cell::RefCell;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::rc::Rc;

use tellegen_water::{Flow, Observer, Progress, ProgressSink, SolveEvent};

/// The wire protocol includes streamed progress and the JSON result envelope.
/// Increment this number for incompatible changes to those contracts.
#[no_mangle]
pub extern "C" fn tellegen_water_abi_version() -> u32 {
    1
}

/// An explicit opt-in to controlled requests, events and stopped reports.
/// Legacy reactors only implement version one of the base ABI.
#[no_mangle]
pub extern "C" fn tellegen_water_control_version() -> u32 {
    1
}

/// The browser advertises the nonlinear operations only with a solver build.
#[no_mangle]
pub extern "C" fn tellegen_water_has_pounce() -> u32 {
    u32::from(cfg!(feature = "pounce"))
}

const PREFIX: usize = std::mem::size_of::<u32>();

fn layout_for(len: usize) -> Option<Layout> {
    Layout::from_size_align(len, 1).ok()
}

/// Allocate an input buffer for JavaScript; release it with
/// [`tellegen_water_dealloc`] and the same length.
#[no_mangle]
pub extern "C" fn tellegen_water_alloc(len: usize) -> *mut u8 {
    match layout_for(len) {
        // SAFETY: `len > 0` and `layout_for` returned a valid layout.
        Some(layout) if len > 0 => unsafe { alloc(layout) },
        _ => std::ptr::null_mut(),
    }
}

/// Release an input buffer from [`tellegen_water_alloc`].
///
/// # Safety
/// `ptr` and `len` must identify one live allocation from
/// [`tellegen_water_alloc`].
#[no_mangle]
pub unsafe extern "C" fn tellegen_water_dealloc(ptr: *mut u8, len: usize) {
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
    // SAFETY: the prefix makes this a non-zero allocation.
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

fn error_payload(message: impl std::fmt::Display) -> *mut u8 {
    to_payload(&serde_json::json!({ "error": message.to_string() }).to_string())
}

/// Release a result from [`tellegen_water_call`].
///
/// # Safety
/// `ptr` must identify one live result allocation from this module.
#[no_mangle]
pub unsafe extern "C" fn tellegen_water_free_payload(ptr: *mut u8) {
    if ptr.is_null() {
        return;
    }
    // SAFETY: every result begins with the prefix written by `to_payload`.
    let len = unsafe { std::ptr::read_unaligned(ptr.cast::<u32>()) } as usize;
    if let Some(layout) = layout_for(PREFIX + len) {
        // SAFETY: the same allocation and layout `to_payload` used.
        unsafe { dealloc(ptr, layout) };
    }
}

unsafe fn input<'a>(ptr: *const u8, len: usize, name: &str) -> Result<&'a str, String> {
    if ptr.is_null() || len == 0 {
        return Err(format!("{name} must not be empty"));
    }
    // SAFETY: the ABI caller promises a readable input allocation.
    let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
    std::str::from_utf8(bytes).map_err(|error| format!("{name} is not UTF-8: {error}"))
}

#[cfg(target_arch = "wasm32")]
#[link(wasm_import_module = "tellegen_water")]
extern "C" {
    /// The host's progress listener: the report as UTF-8 JSON; zero stops.
    #[link_name = "progress"]
    fn host_progress(ptr: *const u8, len: usize) -> i32;
}

/// Hand one report to the host; whether to go on.
#[cfg(target_arch = "wasm32")]
fn report(json: &str) -> bool {
    // SAFETY: the host reads `len` bytes at `ptr` during the call only.
    unsafe { host_progress(json.as_ptr(), json.len()) != 0 }
}

/// A stand-in for the host's progress listener in native builds (tests).
#[cfg(not(target_arch = "wasm32"))]
type NativeHost = Box<dyn FnMut(&str) -> bool>;

#[cfg(not(target_arch = "wasm32"))]
thread_local! {
    static HOST: RefCell<Option<NativeHost>> = RefCell::new(None);
}

#[cfg(not(target_arch = "wasm32"))]
fn report(json: &str) -> bool {
    HOST.with(|h| h.borrow_mut().as_mut().is_none_or(|f| f(json)))
}

fn progress_sink() -> ProgressSink {
    Rc::new(RefCell::new(|p: &Progress| {
        let Ok(json) = serde_json::to_string(p) else {
            return Flow::Continue;
        };
        if report(&json) {
            Flow::Continue
        } else {
            Flow::Stop
        }
    }))
}

/// Run one [`tellegen_water::api`] operation: `op` names it, `args` is its
/// JSON arguments, and a nonzero `with_progress` sends reports to the host's
/// `progress` import. Returns `{"ok": <result>}` or `{"error": "..."}`.
///
/// # Safety
/// Both pointer and length pairs must describe initialised readable memory
/// owned by the caller for the duration of this call.
#[no_mangle]
pub unsafe extern "C" fn tellegen_water_call(
    op_ptr: *const u8,
    op_len: usize,
    args_ptr: *const u8,
    args_len: usize,
    with_progress: u32,
) -> *mut u8 {
    // `wasm32-wasip1` aborts on panic, so in the shipped module a panic
    // traps (its message goes to stderr, which the host reports with the
    // trap) and the arm below only runs in native builds and tests. The
    // host gives every call a fresh instance either way.
    match catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: forwarded from this function's caller contract.
        let op = unsafe { input(op_ptr, op_len, "operation") }?;
        // SAFETY: forwarded from this function's caller contract.
        let args = unsafe { input(args_ptr, args_len, "arguments") }?;
        let sink = (with_progress != 0).then(progress_sink);
        let observer = (with_progress != 0).then(|| {
            let observe: Observer = Box::new(|event: &SolveEvent| {
                if serde_json::to_string(event).is_ok_and(|json| report(&json)) {
                    Flow::Continue
                } else {
                    Flow::Stop
                }
            });
            observe
        });
        tellegen_water::api::call_with_observer(op, args, sink.as_ref(), observer)
    })) {
        Ok(Ok(result)) => to_payload(&format!("{{\"ok\":{result}}}")),
        Ok(Err(error)) => error_payload(error),
        Err(_) => error_payload("the water solve panicked"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(op: &str, args: &serde_json::Value, with_progress: bool) -> serde_json::Value {
        let args = args.to_string();
        // SAFETY: both inputs are live for the call.
        let ptr = unsafe {
            tellegen_water_call(
                op.as_ptr(),
                op.len(),
                args.as_ptr(),
                args.len(),
                u32::from(with_progress),
            )
        };
        assert!(!ptr.is_null());
        // SAFETY: the function just returned this live payload.
        let len = unsafe { std::ptr::read_unaligned(ptr.cast::<u32>()) } as usize;
        // SAFETY: the payload owns PREFIX + len initialised bytes.
        let bytes = unsafe { std::slice::from_raw_parts(ptr.add(PREFIX), len) };
        let value = serde_json::from_slice(bytes).expect("payload JSON");
        // SAFETY: released once.
        unsafe { tellegen_water_free_payload(ptr) };
        value
    }

    const NET: &str = "[JUNCTIONS]\nJ 0 10\n\n[RESERVOIRS]\nR 60\n\n[PIPES]\nP R J 100 300 130 0 Open\n\n[OPTIONS]\nUnits LPS\nHeadloss H-W\n\n[END]\n";

    #[test]
    fn empty_and_unknown_inputs_return_structured_errors() {
        // SAFETY: `(null, 0)` is deliberately accepted as an invalid empty input.
        let ptr = unsafe { tellegen_water_call(std::ptr::null(), 0, std::ptr::null(), 0, 0) };
        // SAFETY: live payload, released once.
        let len = unsafe { std::ptr::read_unaligned(ptr.cast::<u32>()) } as usize;
        let bytes = unsafe { std::slice::from_raw_parts(ptr.add(PREFIX), len) };
        let value: serde_json::Value = serde_json::from_slice(bytes).unwrap();
        unsafe { tellegen_water_free_payload(ptr) };
        assert!(value["error"].as_str().unwrap().contains("operation"));
        let unknown = call("melt", &serde_json::json!({ "text": NET }), false);
        assert!(unknown["error"]
            .as_str()
            .unwrap()
            .contains("unknown water operation"));
    }

    #[test]
    fn parse_and_simulate_through_the_abi() {
        let parsed = call("parse", &serde_json::json!({ "text": NET }), false);
        assert_eq!(parsed["ok"]["nodes"].as_array().unwrap().len(), 2);
        let reports = Rc::new(RefCell::new(Vec::<String>::new()));
        let seen = Rc::clone(&reports);
        HOST.with(|h| {
            *h.borrow_mut() = Some(Box::new(move |m| {
                seen.borrow_mut().push(m.to_owned());
                true
            }));
        });
        let sim = call("simulate", &serde_json::json!({ "text": NET }), true);
        HOST.with(|h| *h.borrow_mut() = None);
        assert_eq!(sim["ok"]["steps"].as_array().unwrap().len(), 1);
        // The node and link order once, then each instant as it is solved.
        let kinds: Vec<String> = reports
            .borrow()
            .iter()
            .map(|m| {
                let v: serde_json::Value = serde_json::from_str(m).unwrap();
                v.as_object().unwrap().keys().next().unwrap().clone()
            })
            .collect();
        assert_eq!(kinds, ["Layout", "Instant"]);

        // Asked to, the result leaves out the steps the reports carried.
        HOST.with(|h| *h.borrow_mut() = Some(Box::new(|_| true)));
        let lean = call(
            "simulate",
            &serde_json::json!({ "text": NET, "omit_steps": true }),
            true,
        );
        HOST.with(|h| *h.borrow_mut() = None);
        assert_eq!(lean["ok"]["steps"].as_array().unwrap().len(), 0);
        assert_eq!(lean["ok"]["steps_streamed"], 1);
    }

    #[test]
    fn the_host_can_stop_a_solve() {
        let feature_tour =
            std::fs::read_to_string(powerio_water::test_data_dir().join("feature_tour.inp"))
                .unwrap();
        HOST.with(|h| *h.borrow_mut() = Some(Box::new(|_| false)));
        let sim = call(
            "simulate",
            &serde_json::json!({ "text": feature_tour }),
            true,
        );
        HOST.with(|h| *h.borrow_mut() = None);
        assert_eq!(sim["ok"]["stopped"], true);
        assert_eq!(sim["ok"]["steps"].as_array().unwrap().len(), 0);
    }

    #[test]
    fn controlled_reports_and_streamed_steps_are_opt_in() {
        assert_eq!(tellegen_water_abi_version(), 1);
        assert_eq!(tellegen_water_control_version(), 1);
        let text = NET.replace(
            "[END]",
            "[TIMES]\nDuration 2:00\nHydraulic Timestep 1:00\n[END]",
        );
        let args = serde_json::json!({"text":text, "control":{}, "omit_steps":true});
        let full = call("simulate", &args, false);
        assert_eq!(full["ok"]["kind"], "solved");
        assert_eq!(full["ok"]["result"]["steps"].as_array().unwrap().len(), 3);
        let phases = Rc::new(RefCell::new(Vec::new()));
        let seen = phases.clone();
        HOST.with(|h| {
            *h.borrow_mut() = Some(Box::new(move |m| {
                let event: serde_json::Value = serde_json::from_str(m).unwrap();
                if event["event"] == "phase" {
                    seen.borrow_mut().push(event["label"].clone());
                }
                event.get("Instant").is_none()
            }));
        });
        let stopped = call("simulate", &args, true);
        HOST.with(|h| *h.borrow_mut() = None);
        assert_eq!(phases.borrow().len(), 1);
        let outcome = &stopped["ok"];
        assert_eq!(outcome["kind"], "stopped");
        assert_eq!(outcome["stopped"]["reason"], "requested");
        assert!(outcome["stopped"]["feasible"].is_null());
        assert!(outcome["stopped"]["max_violation"].is_null());
        assert_eq!(outcome["partial"]["steps_streamed"], 1);
        assert_eq!(outcome["partial"]["steps"], serde_json::json!([]));
        assert_eq!(outcome["partial"]["stopped"], true);
    }

    #[test]
    fn invalid_or_unsupported_controls_never_start_an_unlimited_solve() {
        use serde_json::json;
        for control in [
            json!(null),
            json!({"time_limit_s":0}),
            json!({"time_limit_s":null}),
            json!({"time_limit_s":1e60}),
            json!({"max_iterations":0}),
            json!({"max_iterations":2.5}),
            json!({"max_iterations":2147483648_u32}),
            json!({"checkpoint_interval_s":-1}),
            json!({"time_limit":1}),
        ] {
            let value = call("simulate", &json!({"text":NET, "control":control}), false);
            assert!(value["error"].is_string(), "accepted {control}");
        }
        for op in ["parse", "energy_bound", "schedule_bound"] {
            let value = call(op, &json!({"text":NET, "control":{}}), false);
            assert!(value["error"].as_str().unwrap().contains("control"));
        }
        let stop = call(
            "simulate",
            &json!({"text":NET, "control":{"time_limit_s":1e-9}}),
            false,
        );
        assert_eq!(stop["ok"]["stopped"]["reason"], "time_limit");
        assert!(stop["ok"]["partial"].is_null());
    }

    #[cfg(feature = "pounce")]
    #[test]
    fn bounded_pump_calls_report_diagnostics_at_the_wire_boundary() {
        use serde_json::json;
        let text = NET
            .replace(
                "[PIPES]\nP R J 100 300 130 0 Open",
                "[PUMPS]\nP R J HEAD C\n[CURVES]\nC 20 45",
            )
            .replace("[END]", "[TIMES]\nDuration 2:00\n[END]");
        let energy = json!({"speeds":[{"pump":"P","min":0.5,"max":1.25}],"min_pressure":70});
        for (op, problem) in [
            ("energy", energy.clone()),
            ("schedule", json!({"energy":energy})),
        ] {
            let mut args = json!({"text":text, "problem":problem, "control":{"max_iterations":2}});
            let limited = call(op, &args, false);
            assert_eq!(
                limited["ok"]["stopped"]["reason"], "iteration_limit",
                "{limited}"
            );
            assert_eq!(limited["ok"]["stopped"]["iterations"], 2);
            assert!(limited["ok"]["stopped"]["max_violation"].is_number());
            assert!(limited["ok"]["partial"].is_null());
            args["control"] = json!({"checkpoint_interval_s":0});
            HOST.with(|h| {
                *h.borrow_mut() = Some(Box::new(|m| {
                    let event: serde_json::Value = serde_json::from_str(m).unwrap();
                    assert!(event.get("Iteration").is_none() && event.get("Phase").is_none());
                    event["event"] != "checkpoint"
                }));
            });
            let requested = call(op, &args, true);
            HOST.with(|h| *h.borrow_mut() = None);
            assert_eq!(
                requested["ok"]["stopped"]["reason"], "requested",
                "{requested}"
            );
            assert!(requested["ok"]["stopped"]["response"].is_null());
        }
    }
}
