//! End-to-end checks against one lossless four-bus network. The source
//! numbers are sparse and the first line opposes the interface direction.

#![cfg(feature = "contingency")]

use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::Value;
use tellegen::contingency::{
    ac::{AcContingencyDetail, AcListReport, AcScreenReport, PowerFlowReport},
    list::ContingencyListReport,
    report::ScreenReport,
    Rating,
};

const NETWORK: &str = r"function mpc = four
mpc.version = '2';
mpc.baseMVA = 100;
mpc.bus = [
101 3 0 0 0 0 7 1 0 115 1 1.1 0.9;
245 2 40 10 0 0 7 1 0 115 1 1.1 0.9;
390 1 45 8 0 0 9 1 0 230 1 1.1 0.9;
585 1 15 2 0 0 9 1 0 230 1 1.1 0.9;
];
mpc.gen = [
101 70 0 150 -150 1 100 1 200 0;
245 30 0 150 -150 1 100 1 150 0;
];
mpc.branch = [
245 101 0 0.1 0 33 66 99 0 0 1 -360 360;
390 245 0 0.2 0 28 56 84 0 0 1 -360 360;
101 390 0 0.15 0 50 100 150 0 0 1 -360 360;
390 585 0 0.1 0 12 24 36 0 0 1 -360 360;
];
mpc.gencost = [
2 0 0 2 10 0;
2 0 0 2 20 0;
];
";

const CASES: &str = r"CONTINGENCY 'repeat'
OPEN LINE FROM BUS 101 TO BUS 245
END
CONTINGENCY 'missing'
OPEN LINE FROM BUS 101 TO BUS 999
END
CONTINGENCY 'repeat'
REMOVE MACHINE 1 FROM BUS 245
END
CONTINGENCY 'spur'
OPEN LINE FROM BUS 390 TO BUS 585
END
END
";

const MONITORS: &str = r"MONITOR BRANCH FROM BUS 101 TO BUS 390
MONITOR BRANCH FROM BUS 101 TO BUS 245
MONITOR INTERFACE 'West' RATING 72 MW
MONITOR BRANCH FROM BUS 101 TO BUS 245
MONITOR BRANCH FROM BUS 101 TO BUS 390
END
END
";

struct Study(PathBuf);

impl Study {
    fn new() -> Self {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let n = COUNT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("tellegen-cli-{}-{n}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let study = Self(dir);
        study.write("four.m", NETWORK);
        study.write("list.con", CASES);
        study.write("watch.mon", MONITORS);
        study
    }
    fn write(&self, name: &str, data: &str) {
        fs::write(self.0.join(name), data).unwrap();
    }
    fn command(&self, args: &str) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_tellegen"));
        cmd.current_dir(&self.0).args(args.split_whitespace());
        if !args.contains("--threads") {
            cmd.args(["--threads", "1"]);
        }
        cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
        cmd
    }
    fn run(&self, args: &str) -> Output {
        let out = self.command(args).output().unwrap();
        assert!(out.status.success(), "{args} failed: {out:?}");
        out
    }
    fn fail(&self, args: &str, exit: i32, code: &str) {
        let out = self.command(args).output().unwrap();
        assert_eq!(out.status.code(), Some(exit), "{args} produced {out:?}");
        assert!(out.stdout.is_empty());
        let error = messages(&out).pop().unwrap();
        assert_eq!(error["code"], code, "{args} produced {error}");
        assert!(!error["message"].as_str().unwrap().is_empty());
    }
    fn report<T: serde::de::DeserializeOwned>(&self, args: &str) -> T {
        serde_json::from_slice(&self.run(args).stdout).unwrap()
    }
}

impl Drop for Study {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn messages(output: &Output) -> Vec<Value> {
    std::str::from_utf8(&output.stderr)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn near(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() < 1e-6,
        "got {actual}, expected {expected}"
    );
}

#[test]
fn named_rows_preserve_source_orientation_dispatch_and_missing_cells() {
    let study = Study::new();
    let args = "screen four.m --con list.con --mon watch.mon --chunk 1";
    let run = study.run(&format!("{args} --progress --flow-csv flows.csv"));
    let parallel = study.run(&format!("{args} --threads 2"));
    assert_eq!(run.stdout, parallel.stdout);
    let done: Vec<_> = messages(&run)
        .iter()
        .filter(|m| m["event"] == "screen")
        .map(|m| m["done"].as_u64().unwrap())
        .collect();
    assert_eq!(done, [0, 1, 2, 3, 4]);

    let report: ContingencyListReport = serde_json::from_slice(&run.stdout).unwrap();
    assert_eq!(
        (
            report.total,
            report.screened,
            report.unresolved,
            report.island_dropped
        ),
        (4, 2, 1, 1)
    );
    assert_eq!(report.cases[0].name, report.cases[2].name);
    assert!(report.cases[1].unresolved.is_some());
    assert_eq!(report.cases[2].generators, [2]);
    let row = &report.monitored[0];
    assert_eq!((row.identity.from_bus, row.identity.to_bus), (245, 101));
    assert_eq!(&row.post_mw[..2], &[None, None]);
    // KCL leaves 10 MW to supply at 245 and 60 MW at 390. The direct
    // line takes (0.15*70 + 0.2*10) / (0.1 + 0.15 + 0.2) MW into 245.
    near(row.pre_mw, -250. / 9.);
    near(row.post_mw[2].unwrap(), -460. / 9.);
    near(row.post_loading(2).unwrap(), 460. / (9. * 33.));
    let path = &report.interfaces[0];
    near(path.pre_mw, 70.);
    near(path.worst_mw.unwrap(), 100.);
    assert_eq!(path.worst_case, Some(2));

    let csv = fs::read_to_string(study.0.join("flows.csv")).unwrap();
    let lines = csv.lines().skip(1).collect::<Vec<_>>();
    assert_eq!(lines.len(), 8);
    for (i, line) in lines.iter().enumerate() {
        let fields = line.split(',').collect::<Vec<_>>();
        let row = &report.monitored[i / 4];
        assert_eq!(fields.len(), 8);
        assert_eq!(fields[0], (i % 4).to_string());
        assert_eq!(fields[1], row.branch.to_string());
        assert_eq!(fields[2], row.identity.from_bus.to_string());
        assert_eq!(fields[3], row.identity.to_bus.to_string());
        for (field, value) in [(6, row.post_mw[i % 4]), (7, row.post_loading(i % 4))] {
            if let Some(x) = value {
                near(fields[field].parse().unwrap(), x);
            } else {
                assert_eq!(fields[field], "");
            }
        }
    }
}

#[test]
fn single_outages_and_detail_use_the_same_prepared_keys() {
    let study = Study::new();
    let all = study.run("screen four.m --flow-table --chunk 1");
    assert_eq!(
        all.stdout,
        study
            .run("screen four.m --flow-table --threads 2 --chunk 1")
            .stdout
    );
    let full: ScreenReport = serde_json::from_slice(&all.stdout).unwrap();
    let slice: ScreenReport = study.report("screen four.m --range 1:2 --flow-table --rating b");
    assert_eq!((slice.start, slice.len, slice.total), (1, 2, 4));
    assert_eq!(slice.outages[0].branch, 2);
    assert_eq!(slice.rating, Some(Rating::B));
    assert_eq!(slice.monitored[0].rate_mw, Some(66.));
    assert_eq!(slice.monitored[0].post_mw, &full.monitored[0].post_mw[1..3]);
    let filtered: ScreenReport =
        study.report("screen four.m --contingency-kv 115:115 --monitor-areas 9");
    assert_eq!(filtered.total, 1);
    assert!(!filtered.lines.iter().any(|r| r.branch == 1));
    let detail: Value = study.report("screen four.m --branch 1");
    let uid = full.outages[0].uid.as_ref().unwrap();
    let reference: Value = study.report(&format!("screen four.m --uid {uid} --brute-force"));
    let rows = detail["flows"].as_array().unwrap();
    assert_eq!(rows.len(), 3);
    for (row, mw) in rows.iter().zip([10., 70., 15.]) {
        let i = row["branch"].as_u64().unwrap() as usize;
        near(row["post_mw"].as_f64().unwrap(), mw);
        near(reference[i - 2]["post_mw"].as_f64().unwrap(), mw);
        near(full.monitored[i - 1].post_mw[0].unwrap(), mw);
    }
    let detail: Value = study.report("screen four.m --con list.con --case-index 2");
    near(detail["flows"][0]["post_mw"].as_f64().unwrap(), -460. / 9.);
}

#[test]
fn tara_includes_use_only_explicitly_supplied_content() {
    let study = Study::new();
    study.write("root.exc", "%include skip.exc\n");
    study.write("skip.exc", "EXCLUDE LINE FROM BUS 101 TO BUS 245 CKT 1\n");
    let args = "screen four.m --dialect tara --mon watch.mon --con list.con --exc root.exc";
    study.fail(args, 1, "invalid_input");
    let report: ContingencyListReport =
        study.report(&format!("{args} --include skip.exc=skip.exc"));
    assert_eq!(report.total, 4);
    assert_eq!(report.monitored.len(), 1);
    assert_eq!(report.monitored[0].branch, 3);
    assert_eq!(report.dialect.as_deref(), Some("tara"));
}

#[test]
fn stored_module_and_powerio_export_reproduce_the_same_power_flow() {
    let study = Study::new();
    let module = powerio::parse(study.0.join("four.m")).unwrap();
    let json = tellegen::ir::serialize_module(&module).unwrap();
    study.write("case.pio.json", &json);
    let from_file = study.run("screen case.pio.json --emit-matpower copy.m");
    let mut child = study
        .command("screen -")
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(json.as_bytes())
        .unwrap();
    let stdin = child.wait_with_output().unwrap();
    assert!(stdin.status.success(), "{stdin:?}");
    assert_eq!(from_file.stdout, stdin.stdout);
    let copy: ScreenReport = study.report("screen copy.m");
    assert_eq!(copy.total, 4);
    near(copy.lines[0].pre_mw, -250. / 9.);
}

#[test]
fn ac_reports_keep_convergence_separate_from_coverage() {
    let study = Study::new();
    let pf: PowerFlowReport = study.report(
        "pf four.m --start flat --slack single --tolerance 1e-8 --q-limits immediately \
         --taps case --switched-shunts locked --phase-shifters continuous",
    );
    assert!(pf.controls_settled);
    assert!(pf.max_mismatch_mva < 1e-6);
    near(pf.losses_mw, 0.);
    near(pf.generators.iter().map(|g| g.pg_mw).sum(), 100.);
    near(
        pf.generators.iter().map(|g| g.qg_mvar).sum(),
        20. + pf.losses_mvar,
    );
    for line in &pf.branches {
        near(line.p_from_mw + line.p_to_mw, 0.);
    }
    assert_eq!(pf.buses[3].bus, 585);
    let stopped: Value = study.report("pf four.m --max-iterations 0 --start flat");
    assert_eq!(stopped["status"], "iteration_limit");
    assert_eq!(stopped["controls_settled"], false);
    study.fail(
        "screen four.m --formulation ac --max-iterations 0",
        1,
        "not_converged",
    );

    let args = "screen four.m --formulation ac --chunk 1";
    let all = study.run(args);
    assert_eq!(all.stdout, study.run(&format!("{args} --threads 2")).stdout);
    let full: AcScreenReport = serde_json::from_slice(&all.stdout).unwrap();
    assert_eq!((full.base_rating, full.rating), (Rating::A, Rating::B));
    assert_eq!((full.total, full.screened, full.island_dropped), (4, 3, 1));
    let filtered: AcScreenReport = study.report(&format!("{args} --prefilter 100"));
    assert_eq!(
        (
            filtered.screened,
            filtered.prefiltered,
            filtered.island_dropped
        ),
        (0, 3, 1)
    );
    let slice: AcScreenReport = study.report(&format!(
        "{args} --range 1:2 --voltage 0.999:1.001 --line-loading current \
         --transformer-loading mva --min-flow-change 0.01:0.01 --min-voltage-change 0.00001",
    ));
    assert_eq!((slice.start, slice.len, slice.total), (1, 2, 4));
    assert!(!slice.voltage_violations.is_empty());
}

#[test]
fn ac_named_results_agree_with_individual_and_refactored_solutions() {
    let study = Study::new();
    let args = "screen four.m --formulation ac --con list.con --mon watch.mon --chunk 1";
    let all = study.run(args);
    assert_eq!(all.stdout, study.run(&format!("{args} --threads 2")).stdout);
    let list: AcListReport = serde_json::from_slice(&all.stdout).unwrap();
    assert_eq!(
        (
            list.total,
            list.screened,
            list.unresolved,
            list.island_dropped
        ),
        (4, 2, 1, 1)
    );
    assert!(list.cases[1].result.is_none());
    assert!(list.cases[1].unresolved.is_some());
    assert_eq!(list.interfaces[0].worst_case, Some(2));
    near(list.interfaces[0].worst_mw.unwrap(), 100.);
    let detail: AcContingencyDetail = study.report(&format!("{args} --case-index 0"));
    let reference: AcContingencyDetail =
        study.report("screen four.m --formulation ac --branch 1 --mon watch.mon --brute-force");
    let bulk = list.cases[0].result.as_ref().unwrap();
    let loading = bulk.worst_loading.unwrap();
    near(detail.result.worst_loading.unwrap(), loading);
    near(reference.result.worst_loading.unwrap(), loading);
    assert_eq!((detail.flows.len(), reference.flows.len()), (3, 3));
    for ((a, b), mw) in detail
        .flows
        .iter()
        .zip(&reference.flows)
        .zip([10., 70., 15.])
    {
        assert_eq!(a.branch, b.branch);
        near(a.p_from_mw, mw);
        near(b.p_from_mw, mw);
        near(a.q_from_mvar, b.q_from_mvar);
    }
    let trace: Value = study.report(&format!("{args} --case-index 0 --continuation"));
    assert_eq!(trace["trace"]["stop"], "reached_target");
    near(trace["trace"]["lambda"].as_f64().unwrap(), 1.);
    let base = study.run("screen four.m --formulation ac --ac-base stored:0.01 --operating-point");
    let point: PowerFlowReport = serde_json::from_slice(&base.stdout).unwrap();
    assert_eq!(point.buses.len(), 4);
    let event = messages(&base)
        .into_iter()
        .find(|m| m["event"] == "ac_base")
        .unwrap();
    assert_eq!(event["closure_min_mva"], 0.01);
    assert!(event["absolute_injection_mw"].as_f64().unwrap() > 0.);
    assert!(!event["stages"].as_array().unwrap().is_empty());
}

#[test]
fn dispatch_and_timing_keep_units_and_report_order() {
    let study = Study::new();
    study.write("schedule.json", r#"{"2": 20}"#);
    let args = "screen four.m --dispatch schedule.json --operating-point";
    let answer: Value = study.report(args);
    assert_eq!(answer["generators"][1]["pg"], 20.);
    near(
        answer["branches"][0]["pre_mw"].as_f64().unwrap(),
        -320. / 9.,
    );
    let file = study.run(&format!(
        "{args} --repeats 2 --out answer.json --timing-json time.json"
    ));
    assert!(file.stdout.is_empty());
    let read = |name: &str| {
        serde_json::from_slice::<Value>(&fs::read(study.0.join(name)).unwrap()).unwrap()
    };
    assert_eq!(answer, read("answer.json"));
    let timing = read("time.json");
    assert_eq!(timing["screen_ms"].as_array().unwrap().len(), 2);
    assert_eq!(timing["threads"], 1);
    assert_eq!(timing["formulation"], "dc");
    assert_eq!(timing["workload"], "operating_point");
    assert_eq!(timing["buses"], 4);
    assert_eq!(timing["branches"], 4);
    assert_eq!(timing["reference_bus"], 101);
    assert!(timing["factor"]["operator_nnz"].as_u64().unwrap() > 0);
    assert!(timing.get("peak_rss_bytes").is_some());
    assert!(timing.get("case").is_none());
    study.fail(
        "screen four.m --out answer.json --timing-json other.json",
        1,
        "invalid_input",
    );
    assert_eq!(answer, read("answer.json"));
    assert!(!study.0.join("other.json").exists());
    study.fail(
        "screen four.m --out both.json --timing-json both.json",
        1,
        "invalid_input",
    );
    assert!(!study.0.join("both.json").exists());
    for text in [
        r#"{"2": 10, "2": 30}"#,
        r#"{"02": 10, "2": 30}"#,
        r#"{"0": 10}"#,
        "{}[]",
    ] {
        study.write("schedule.json", text);
        study.fail(args, 1, "invalid_input");
    }
    study.write("schedule.json", r#"{"3": 20}"#);
    study.fail(args, 1, "unknown_element");
}

#[test]
fn decreased_coverage_and_truncation_are_observable() {
    let study = Study::new();
    study.write("four.m", &NETWORK.replace("33 66 99", "33 0 99"));
    let run = study.run(
        "screen four.m --rating b --threshold 0.01 --max-violations 0 --timing-json summary.json",
    );
    let report: ScreenReport = serde_json::from_slice(&run.stdout).unwrap();
    assert!(report.violations.is_empty());
    assert_eq!(report.lines.len(), 3);
    let summary: Value =
        serde_json::from_slice(&fs::read(study.0.join("summary.json")).unwrap()).unwrap();
    assert_eq!(summary["contingencies"], 4);
    assert!(summary["violations"].as_u64().unwrap() > 0);
    let events = messages(&run);
    assert!(events
        .iter()
        .any(|m| m["event"] == "rating_coverage" && m["rating"] == "b"));
    assert!(events
        .iter()
        .any(|m| m["event"] == "truncated" && m["total"].as_u64().unwrap() > 0 && m["kept"] == 0));
}

#[test]
fn bad_flags_and_unknown_cases_report_stable_codes() {
    let study = Study::new();
    for flags in [
        "--threshold NaN",
        "--threshold -1",
        "--threshold 0 --threshold 1",
        "--block 0",
        "--threads 0",
        "--chunk 0",
        "--repeats 0",
        "--range 1:0",
        "--branch 0",
        "--operating-point --branch 1",
        "--brute-force",
        "--case-index 2",
        "--exc rules.exc --mon watch.mon",
        "--con list.con --contingency-kv 0:10",
        "--flow-table=off --flow-csv table.csv",
        "--monitor-kv 200:50",
        "--slack distributed",
        "--start solved",
        "--formulation ac --voltage 0.9:inf",
        "--formulation ac --tolerance 0",
        "--formulation ac --q-limits after:0",
        "--formulation ac --flow-table",
        "--formulation ac --mon watch.mon --voltage normal",
        "--formulation ac --continuation",
        "--formulation ac --dc-base dc",
        "--formulation ac --prefilter inf",
        "--formulation ac --line-loading amps",
    ] {
        study.fail(&format!("screen four.m {flags}"), 2, "invalid_request");
    }
    study.fail("pf four.m --con list.con", 2, "invalid_request");
    study.fail("screen missing.m", 1, "invalid_input");
    study.fail(
        "screen four.m --con list.con --case-index 4",
        1,
        "out_of_range",
    );
}

#[cfg(unix)]
#[test]
fn interrupt_after_first_progress_leaves_no_result_or_sidecar() {
    use std::io::{BufRead, BufReader};
    let study = Study::new();
    for threads in [1, 2] {
        let mut child = study
            .command(&format!(
                "screen four.m --progress --chunk 1 --repeats 10000 --threads {threads} \
             --out answer.json --timing-json timing.json",
            ))
            .spawn()
            .unwrap();
        let mut events = BufReader::new(child.stderr.take().unwrap()).lines();
        for line in events.by_ref() {
            let event: Value = serde_json::from_str(&line.unwrap()).unwrap();
            if event["event"] == "screen" {
                assert_eq!(event["done"], 0);
                break;
            }
        }
        let signal = Command::new("kill")
            .arg("-INT")
            .arg(child.id().to_string())
            .status()
            .unwrap();
        assert!(signal.success());
        let last: Value = serde_json::from_str(&events.last().unwrap().unwrap()).unwrap();
        assert_eq!(last["code"], "cancelled");
        let output = child.wait_with_output().unwrap();
        assert_eq!(output.status.code(), Some(130));
        assert!(output.stdout.is_empty());
        assert!(!study.0.join("answer.json").exists());
        assert!(!study.0.join("timing.json").exists());
    }
}

#[test]
fn subsystem_expansion_precedes_detail_selection_and_keeps_unresolved_rows() {
    let study = Study::new();
    study.write("auto.con", "SINGLE BRANCH IN SUBSYSTEM 'West'\nEND\n");
    study.write(
        "study.sub",
        "SUBSYSTEM 'West'\nBUS 101\nBUS 245\nEND\nEND\n",
    );
    let args = "screen four.m --con auto.con";
    let missing: ContingencyListReport = study.report(args);
    assert_eq!((missing.total, missing.unresolved), (1, 1));
    let expanded: ContingencyListReport = study.report(&format!("{args} --sub study.sub"));
    assert_eq!((expanded.total, expanded.screened), (1, 1));
    assert_eq!(expanded.cases[0].branches, [1]);
    let detail: Value = study.report(&format!("{args} --sub study.sub --case-index 0"));
    assert_eq!(detail["name"], expanded.cases[0].name);
    near(detail["flows"][1]["post_mw"].as_f64().unwrap(), 70.);
}

#[test]
fn case_preparation_and_balance_options_change_the_requested_study() {
    let study = Study::new();
    let run = study.run(
        "screen four.m --dc-base stated-ac --losses stated --dc-susceptance stated \
         --island 245 --merge psse=0.0001 --hvdc ignore --islands report --block 2",
    );
    let report: Value = serde_json::from_slice(&run.stdout).unwrap();
    let check = messages(&run)
        .into_iter()
        .find(|m| m["event"] == "stated_flows")
        .unwrap();
    assert_eq!(check["bus"], 101);
    near(check["mismatch_mw"].as_f64().unwrap(), -70.);
    assert_eq!(report["base_flows"]["flows"], "stated_ac");
    assert_eq!(report["base_flows"]["losses"], "stated");
    assert_eq!(report["splits_network"], 1);
    assert_eq!(report["island_dropped"], 0);
    study.write("schedule.json", r#"{"2":20}"#);
    let args = "pf four.m --dispatch schedule.json";
    let slack: PowerFlowReport = study.report(args);
    let shared: PowerFlowReport = study.report(&format!("{args} --slack=distributed"));
    near(slack.generators[0].pg_mw, 80.);
    near(slack.generators[1].pg_mw, 20.);
    // Both machines have 130 MW of available capacity above schedule.
    near(shared.generators[0].pg_mw, 75.);
    near(shared.generators[1].pg_mw, 25.);
    let shared_base: PowerFlowReport = study.report(
        "screen four.m --slack distributed --formulation ac --dispatch schedule.json --operating-point",
    );
    near(shared_base.generators[1].pg_mw, 25.);
    study.fail("pf four.m --slack area", 2, "invalid_request");
}

#[test]
fn timing_counts_every_violation_before_applying_the_display_cap() {
    let study = Study::new();
    let args = "screen four.m --formulation ac --rating a --threshold 0.3 --voltage 0.998:1.002";
    let full: AcScreenReport = study.report(args);
    let capped: AcScreenReport = study.report(&format!(
        "{args} --max-violations 0 --timing-json counts.json"
    ));
    assert!(capped.violations.is_empty());
    assert!(capped.voltage_violations.is_empty());
    let read = |path: &str| {
        serde_json::from_slice::<Value>(&fs::read(study.0.join(path)).unwrap()).unwrap()
    };
    let t = read("counts.json");
    let voltage = full.voltage_violations.len() + full.base_voltage_violations.len();
    assert!(voltage > 0 && !full.violations.is_empty());
    assert_eq!(t["thermal_violations"], full.violations.len());
    assert_eq!(t["voltage_violations"], voltage);
    assert_eq!(t["interface_violations"], 0);
    assert_eq!(t["violations"], voltage + full.violations.len());
    assert_eq!(t["chunk"], 16);
    study.run(&format!("{args} --chunk 3 --timing-json explicit.json"));
    assert_eq!(read("explicit.json")["chunk"], 3);
}

#[test]
fn named_ranges_keep_absolute_case_references_and_local_columns() {
    let study = Study::new();
    let args = "screen four.m --con list.con --mon watch.mon --range 1:2 --progress";
    let dc = study.run(&format!("{args} --flow-csv slice.csv"));
    let rows: ContingencyListReport = serde_json::from_slice(&dc.stdout).unwrap();
    assert_eq!((rows.start, rows.len, rows.total), (1, 2, 4));
    assert_eq!((rows.unresolved, rows.screened), (1, 1));
    assert_eq!(rows.interfaces[0].worst_case, Some(2));
    assert_eq!(rows.monitored[0].post_mw[0], None);
    near(rows.monitored[0].post_mw[1].unwrap(), -460. / 9.);
    let csv = fs::read_to_string(study.0.join("slice.csv")).unwrap();
    let records: Vec<_> = csv
        .lines()
        .skip(1)
        .map(|line| line.split(',').next().unwrap())
        .collect();
    assert_eq!(records, ["1", "2", "1", "2"]);
    let ac = study.run(&format!("{args} --formulation ac --threads 2"));
    let rows: AcListReport = serde_json::from_slice(&ac.stdout).unwrap();
    assert_eq!((rows.start, rows.len, rows.total), (1, 2, 4));
    assert_eq!((rows.unresolved, rows.screened), (1, 1));
    assert_eq!(rows.interfaces[0].worst_case, Some(2));
    for run in [dc, ac] {
        let events: Vec<_> = messages(&run)
            .into_iter()
            .filter(|e| e["event"] == "screen")
            .collect();
        assert_eq!(events[0]["total"], 2);
        assert_eq!(events.last().unwrap()["done"], 2);
    }
    study.write("auto.con", "SINGLE BRANCH IN SUBSYSTEM 'West'\nEND\n");
    study.fail(
        "screen four.m --con auto.con --case-index 0",
        1,
        "invalid_input",
    );
}
