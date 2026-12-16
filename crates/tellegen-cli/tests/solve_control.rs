#![cfg(any(feature = "acopf", feature = "ots"))]

use std::io::Write;
use std::process::{Command, Output, Stdio};

use serde_json::{json, Value};

fn solve(request: Value, progress: bool) -> Output {
    let source = powerio::Source::from_memory(
        "case3.m",
        include_bytes!("../../../validation/evidence/studies/case3.m").to_vec(),
    )
    .unwrap();
    let module = tellegen::ir::serialize_module(&powerio::parse(source).unwrap()).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_tellegen"));
    command.arg(request.to_string());
    if progress {
        command.arg("--progress");
    }
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(module.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

#[test]
fn progress_is_json_lines_on_stderr_and_success_keeps_the_original_output() {
    let output = solve(json!({"formulation": "acopf"}), true);
    assert!(output.status.success(), "{output:?}");
    let answer: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(answer["formulation"], "acopf");
    assert!(answer["objective"].is_number() && answer.get("outcome").is_none());
    let events: Vec<Value> = std::str::from_utf8(&output.stderr)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(events[0], json!({"event": "phase", "label": "base solve"}));
    assert_eq!(events[1]["event"], "iteration");
    assert_eq!(events[1]["iteration"], 1);
    assert!(events[1]["primal_infeasibility"].is_number());

    let dc = solve(json!({}), true);
    assert!(dc.status.success() && dc.stderr.is_empty());
}

#[test]
fn limits_report_stopped_points_and_allow_a_stop_before_the_first_point() {
    for (settings, reason, count) in [
        (json!({"max_iterations": 2}), "iteration_limit", 2),
        (json!({"time_limit_s": 1e-15}), "time_limit", 0),
    ] {
        let output = solve(json!({"formulation":"acopf","solver":settings}), false);
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        let stopped: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(stopped["outcome"], "stopped");
        assert_eq!(stopped["reason"], reason);
        assert_eq!(stopped["iterations"], count);
        if count == 0 {
            for key in ["response", "max_violation", "feasible"] {
                assert_eq!(stopped.get(key), Some(&Value::Null));
            }
        } else {
            assert_eq!(stopped["response"]["status"], "stopped");
            assert!(stopped["response"].get("lmp").is_none());
            assert!(stopped["max_violation"].is_number());
        }
        assert!(String::from_utf8_lossy(&output.stderr).contains("stopped"));
    }
}
