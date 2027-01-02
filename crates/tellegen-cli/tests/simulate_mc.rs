//! `simulate-mc`: the report, the CSV file and the refusals.
use serde_json::Value;
use std::path::PathBuf;
use std::process::{Command, Output};

const DECK: &str = "clear
new circuit.c basekv=0.4 pu=1 phases=3 bus1=sourcebus
redirect ../shared/shape.dss
new linecode.z nphases=4 r1=0.3 x1=0.1 r0=0.9 x0=0.3 c1=0 c0=0 units=km
new line.Main bus1=sourcebus.1.2.3.0 bus2=b1.1.2.3.4 phases=4 linecode=z length=0.2 units=km
new load.house bus1=b1.1.4 phases=1 kv=0.23094 kw=KW kvar=1 daily=day model=1
set mode=daily stepsize=1h number=4
set controlmode=off
solve
";

/// A case folder beside a shared profile folder, removed when dropped.
struct Case(PathBuf);

impl Case {
    fn new(name: &str, kw: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("tellegen-simulate-{name}-{}", std::process::id()));
        std::fs::create_dir_all(root.join("feeder")).unwrap();
        std::fs::create_dir_all(root.join("shared")).unwrap();
        std::fs::write(root.join("feeder/Master.dss"), DECK.replace("KW", kw)).unwrap();
        std::fs::write(
            root.join("shared/shape.dss"),
            "new loadshape.day npts=4 interval=1 mult=(0.2 1.0 0.5 0.1)\n",
        )
        .unwrap();
        Self(root)
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_tellegen"))
            .arg("simulate-mc")
            .arg(self.0.join("feeder/Master.dss"))
            .args(args)
            .current_dir(&self.0)
            .output()
            .unwrap()
    }

    fn csv(&self) -> Vec<Vec<String>> {
        std::fs::read_to_string(self.0.join("out.csv"))
            .unwrap()
            .lines()
            .map(|line| line.split(',').map(str::to_owned).collect())
            .collect()
    }
}

impl Drop for Case {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn report(output: &Output) -> Value {
    serde_json::from_slice(&output.stdout).unwrap_or_else(|e| panic!("{e}: {}", stderr(output)))
}

#[test]
fn a_run_writes_one_row_per_step_and_prints_totals() {
    let case = Case::new("run", "6");
    let output = case.run(&[
        "--include-root",
        ".",
        "--csv",
        "out.csv",
        "--voltages",
        "B1",
        "--flows",
        "line.main,load.house,source.source",
    ]);
    assert!(output.status.success(), "{}", stderr(&output));
    let report = report(&output);
    assert_eq!(report["status"], "finished");
    assert_eq!(report["step_count"], 4);
    assert_eq!(report["totals"]["steps"], 4);
    assert!(report.get("failure").is_none());

    let rows = case.csv();
    assert_eq!(rows.len(), 5);
    assert!(rows.iter().all(|row| row.len() == rows[0].len()));
    let column = |name: &str| -> Vec<f64> {
        let at = rows[0].iter().position(|c| c == name);
        let at = at.unwrap_or_else(|| panic!("{name} not in {:?}", rows[0]));
        rows[1..].iter().map(|r| r[at].parse().unwrap()).collect()
    };
    assert_eq!(column("step"), [0.0, 1.0, 2.0, 3.0]);
    assert_eq!(column("time_s"), [3600.0, 7200.0, 10800.0, 14400.0]);
    // Two taken load terminals carry the scheduled power between them.
    let phase = column("p_w[load.house:b1.1]");
    let neutral = column("p_w[load.house:b1.4]");
    for (k, kw) in [1.2, 6.0, 3.0, 0.6].into_iter().enumerate() {
        assert!((phase[k] + neutral[k] - 1000.0 * kw).abs() < 0.1);
    }
    let energy: f64 = column("source_p_w").iter().sum();
    let total = report["totals"]["source_energy_wh"]["re"].as_f64().unwrap();
    assert!((energy - total).abs() < 1e-6);
    let lowest = &report["totals"]["lowest_load_voltage"];
    assert_eq!(lowest["load"], "house");
    assert_eq!(lowest["step_index"], 1);
    column("voltage_v[b1.4]");
}

#[test]
fn a_run_can_stop_early_or_fail_and_keeps_its_rows() {
    let case = Case::new("stop", "6");
    let output = case.run(&["--include-root", ".", "--csv", "out.csv", "--steps", "2"]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(report(&output)["status"], "stopped");
    assert_eq!(case.csv().len(), 3);

    // Almost no load converges in three iterations; the overload does not.
    std::fs::write(
        case.0.join("shared/shape.dss"),
        "new loadshape.day npts=4 interval=1 mult=(0.0001 100 1 1)\n",
    )
    .unwrap();
    let output = case.run(&[
        "--include-root",
        ".",
        "--csv",
        "out.csv",
        "--options",
        r#"{"max_iterations":3}"#,
    ]);
    assert!(!output.status.success());
    assert!(stderr(&output).contains("step 1"), "{}", stderr(&output));
    let report = report(&output);
    assert_eq!(report["status"], "failed");
    assert_eq!(report["failure"]["step_index"], 1);
    assert_eq!(report["totals"]["steps"], 1);
    assert_eq!(case.csv().len(), 2);
}

#[test]
fn bad_arguments_are_refused_with_a_reason() {
    let case = Case::new("refuse", "6");
    for (args, reason) in [
        (&[][..], "INCLUDE_REFUSED"),
        (&["--include-root", ".", "--voltages", "all"], "--csv"),
        (
            &["--include-root", ".", "--csv", "x.csv", "--voltages", "b9"],
            "no bus `b9`",
        ),
        (
            &["--include-root", ".", "--csv", "x.csv", "--flows", "line.z"],
            "no line `z`",
        ),
        (
            &["--include-root", ".", "--csv", "x.csv", "--flows", "main"],
            "KIND.NAME",
        ),
        (&["--steps", "many"], "whole number"),
        (&["--csv"], "needs a value"),
        (&["--unknown"], "unexpected argument"),
    ] {
        let output = case.run(args);
        assert!(!output.status.success(), "{args:?}");
        assert!(output.stdout.is_empty(), "{args:?}");
        assert!(stderr(&output).contains(reason), "{}", stderr(&output));
    }
    assert!(!case.0.join("x.csv").exists());
}
