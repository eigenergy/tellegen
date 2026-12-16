use super::*;
use powerio::{BalancedNetwork, Branch, Bus, BusId, BusType, Generator, Load, PioModule};
use serde_json::{json, Value};

fn loop_network() -> BalancedNetwork {
    let buses = vec![
        Bus::new(BusId(11), BusType::Ref, 138.),
        Bus::new(BusId(22), BusType::Pq, 138.),
        Bus::new(BusId(33), BusType::Pq, 230.),
    ];
    let branches = [(11, 22), (22, 33), (33, 11)]
        .into_iter()
        .map(|(from, to)| {
            let mut branch = Branch::new(BusId(from), BusId(to), 0.01, 0.12);
            branch.rate_a = 45.;
            branch.rate_b = 0.;
            branch.uid = Some(format!("wire-{from}"));
            branch
        })
        .collect();
    let mut net = BalancedNetwork::in_memory("loop", 100., buses, branches);
    let mut g = Generator::new(BusId(11));
    g.pg = 60.;
    g.pmax = 120.;
    g.qmin = -90.;
    g.qmax = 90.;
    net.generators_mut().push(g);
    net.loads_mut().push(Load::new(BusId(22), 30., 8.));
    net.loads_mut().push(Load::new(BusId(33), 30., 5.));
    net
}

fn module() -> String {
    tellegen::ir::serialize_module(&PioModule::new(loop_network())).unwrap()
}

fn open(request: Value) -> Study {
    Study::new(&module(), &request.to_string()).unwrap()
}

fn decode(bytes: Vec<u8>) -> Value {
    serde_json::from_slice(&bytes).unwrap()
}

fn run(study: &Study, start: usize, len: usize) -> (Value, Vec<f64>) {
    let packet = study.run(start, len, |_, _| true).unwrap();
    (decode(packet.json), packet.values)
}

#[test]
fn live_rows_preserve_physical_ids_and_rebuilds_match() {
    for mode in ["dc", "ac"] {
        let study = open(json!({"mode": mode, "options":{"rating":"a"}}));
        let inspection = decode(study.inspect().unwrap());
        assert_eq!(inspection["total"], 3);
        assert_eq!(inspection["mode"], mode);
        assert_eq!(inspection["engine_version"], tellegen::VERSION);
        assert!(inspection.get("bring_up").is_none());
        assert_eq!(inspection["equipment"][1]["branch"], 2);
        assert_eq!(inspection["equipment"][1]["uid"], "wire-22");
        assert_eq!(inspection["equipment"][1]["source_row"], 1);
        assert_eq!(inspection["equipment"][1]["from_bus"], 22);
        let base = decode(study.operating_point().unwrap());
        assert_eq!(base["branches"].as_array().unwrap().len(), 3);
        assert_eq!(base["generators"][0]["bus"], 11);
        let (full, values) = run(&study, 0, 3);
        assert!(values.is_empty());
        assert_eq!(full["coverage"]["complete"], true, "{full}");
        assert_eq!(full["coverage"]["solved"], 3);
        assert_eq!(full["report"]["basis"], mode);
        let (page, _) = run(&study, 1, 99);
        assert_eq!(page["coverage"]["complete"], false);
        assert_eq!(page["coverage"]["incomplete"], 1);
        assert_eq!(page["report"]["outages"][0], full["report"]["outages"][1]);
        let target = Target::Branch { branch: 1 };
        let first = decode(study.detail(target, false).unwrap());
        let verified = decode(study.detail(target, true).unwrap());
        assert_eq!(first["status"], "screened");
        assert_eq!(verified["status"], "screened");
        let key = if mode == "dc" { "post_mw" } else { "p_from_mw" };
        let flow = |result: &Value| {
            result["flows"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["branch"] == 3)
                .unwrap()[key]
                .as_f64()
                .unwrap()
        };
        assert!((flow(&first) - flow(&verified)).abs() < 1e-4);
        assert!(flow(&first) > 58. || flow(&first) < -58.);
        assert!(study.detail(Target::Case { case: 0 }, false).is_err());
        assert_eq!(run(&study, 0, 3).0, full);
    }
}

const CASES: &str = "CONTINGENCY 'repeat'
OPEN BRANCH FROM BUS 11 TO BUS 22
END
CONTINGENCY 'missing'
OPEN BRANCH FROM BUS 11 TO BUS 999
END
CONTINGENCY 'repeat'
OPEN BRANCH FROM BUS 22 TO BUS 33
END
END
";

#[test]
fn unresolved_and_duplicate_labels_keep_their_columns() {
    for mode in ["dc", "ac"] {
        let mut request = json!({"mode":mode,"deck":{"con":CASES},"options":{"rating":"b"}});
        if mode == "dc" {
            request["options"]["flow_table"] = json!(true);
        }
        let study = open(request);
        let (page, values) = run(&study, 1, 2);
        let report = &page["report"];
        assert_eq!(report["total"], 3, "{page}");
        assert_eq!(report["start"], 1);
        assert_eq!(report["len"], 2);
        assert_eq!(page["coverage"]["solved"], 1);
        assert_eq!(page["coverage"]["invalid"], 1);
        assert_eq!(page["coverage"]["incomplete"], 2);
        assert_eq!(report["cases"][0]["name"], "missing");
        assert!(report["cases"][0]["unresolved"].is_string());
        assert_eq!(report["cases"][1]["name"], "repeat");
        assert_eq!(report["cases"][1]["status"], "screened");
        let index = if mode == "dc" { "case" } else { "outage" };
        assert_eq!(report["violations"][0][index], 2, "{report}");
        assert_eq!(report["violations"][0]["post_loading"], Value::Null);
        if mode == "dc" {
            assert_eq!(page["flow_branches"], json!([1, 2, 3]));
            assert_eq!(values.len(), 6);
            assert!(values.iter().step_by(2).all(|value| value.is_nan()));
            assert!((values[1] - 30.).abs() < 1e-6);
        }
        let target = Target::Case { case: 2 };
        let detail = decode(study.detail(target, true).unwrap());
        assert_eq!(detail["status"], "screened");
        assert!(study.detail(Target::Case { case: 3 }, true).is_err());
    }
}

#[test]
fn details_follow_the_study_outages_and_target_kind() {
    for mode in ["dc", "ac"] {
        let sweep = open(json!({"mode":mode,"outages":{"kv":{"low":100,"high":150}}}));
        let list = open(json!({"mode":mode,"deck":{"con":CASES}}));
        for verify in [false, true] {
            for (study, target) in [
                (&sweep, Target::Branch { branch: 2 }),
                (&sweep, Target::Case { case: 0 }),
                (&list, Target::Branch { branch: 1 }),
            ] {
                let error = study.detail(target, verify).unwrap_err();
                assert_eq!(error.code, ErrorCode::InvalidRequest);
            }
            assert!(sweep.detail(Target::Branch { branch: 1 }, verify).is_ok());
            assert!(list.detail(Target::Case { case: 2 }, verify).is_ok());
        }
    }
}

#[test]
fn selection_is_distinct_from_monitoring_and_empty_ranges_are_stable() {
    for mode in ["dc", "ac"] {
        let study = open(json!({"mode":mode,"outages":{"kv":{"low":100,"high":150}}}));
        let (result, _) = run(&study, 0, 1);
        assert_eq!(result["report"]["outages"][0]["branch"], 1);
        assert_eq!(result["report"]["lines"].as_array().unwrap().len(), 3);
        assert_eq!(result["coverage"]["excluded"], 2);
        assert_eq!(result["coverage"]["complete"], false);
        let (empty, _) = run(&study, 1, 1);
        assert_eq!(empty["coverage"]["length"], 0);
        assert_eq!(empty["report"]["total"], 1);
        assert_eq!(empty["report"]["start"], 1);
        assert!(study.run(2, 0, |_, _| true).is_err());
    }
}

#[test]
fn virtual_deck_is_relative_and_self_contained() {
    let mut request = json!({
        "mode":"dc",
        "deck":{
            "dialect":"tara",
            "mon":"MONITOR BRANCH FROM BUS 11 TO BUS 22\nEND\n",
            "exc":"%include rules/common.exc",
            "includes":{"rules/common.exc":"EXCLUDE BUS 33 COMMENT 'other area'"}
        }
    });
    let (page, values) = run(&open(request.clone()), 0, 3);
    assert_eq!(page["report"]["lines"].as_array().unwrap().len(), 1);
    assert!(values.is_empty());
    for invalid in [
        "/file",
        "../file",
        "D:/tmp",
        "folder//file",
        "dir\\file",
        "missing.exc",
    ] {
        request["deck"]["includes"] = json!({(invalid):""});
        assert!(Study::new(&module(), &request.to_string()).is_err());
    }
}

#[test]
fn callback_cancellation_preserves_the_solved_base() {
    for mode in ["dc", "ac"] {
        let study = open(json!({"mode":mode}));
        for (start, length) in [(0, 3), (1, 2)] {
            let err = study.run(start, length, |_, _| false).err().unwrap();
            assert_eq!(err.code, ErrorCode::Cancelled);
            assert_eq!(run(&study, start, length).0["coverage"]["solved"], length);
        }
    }
}

#[test]
fn dc_prefilter_does_not_claim_ac_completion() {
    let study = open(json!({"mode":"ac","options":{"rating":"a","prefilter":10.}}));
    let (page, _) = run(&study, 0, 3);
    let coverage = &page["coverage"];
    assert_eq!(coverage["solved"], 0, "{page}");
    assert_eq!(coverage["skipped"], 3);
    assert_eq!(coverage["attempted"], 0);
    assert_eq!(coverage["complete"], false);
    assert_eq!(
        decode(study.detail(Target::Branch { branch: 1 }, true).unwrap())["status"],
        "screened"
    );
}

#[test]
fn unknown_modes_mismatches_and_oversize_ranges_are_rejected() {
    for bad in [
        json!({"mode":"dc","deck":{"con":CASES},"outages":{"areas":[1]}}),
        json!({"mode":"ac","options":{"flow_table":true}}),
        json!({"mode":"dc","options":{"prefilter":1.}}),
        json!({"mode":"dc","options":{"monitored":{}}}),
        json!({"mode":"ac","setup":{"pf":{"tolerance":-1.}}}),
        json!({"mode":"ac","deck":{"sub":""}}),
        json!({"mode":"invalid"}),
    ] {
        assert!(Study::new(&module(), &bad.to_string()).is_err(), "{bad}");
    }
    let mut study = open(json!({"mode":"dc"}));
    study.total = study.max_length() + 1;
    let error = study.run(0, study.total, |_, _| true).err().unwrap();
    assert_eq!(error.code, ErrorCode::OutOfRange);
}

#[test]
fn voltage_only_and_unrated_selections_have_distinct_coverage() {
    let dc = open(json!({"mode":"dc","options":{"rating":"c"}}));
    let (page, _) = run(&dc, 0, 3);
    assert_eq!(page["coverage"]["thermal_limits"], 0);
    assert_eq!(page["coverage"]["complete"], false);
    let ac = open(
        json!({"mode":"ac","options":{"rating":"c","voltage":{"kind":"fixed","low":0.99,"high":1.1}}}),
    );
    let (page, _) = run(&ac, 0, 3);
    assert_eq!(page["coverage"]["thermal_limits"], 0);
    assert_eq!(page["coverage"]["voltage_buses"], 3);
    assert_eq!(page["coverage"]["complete"], true);
    assert!(!page["report"]["voltage_violations"]
        .as_array()
        .unwrap()
        .is_empty());
}

#[test]
fn the_base_and_post_event_iteration_budgets_are_independent() {
    let study = open(
        json!({"mode":"ac","setup":{"pf":{"max_iterations":30}},"options":{"pf":{"max_iterations":0}}}),
    );
    let (result, _) = run(&study, 0, 3);
    assert_eq!(result["coverage"]["base_settled"], true);
    assert_ne!(result["coverage"]["failed"], 0);
    assert_eq!(result["coverage"]["complete"], false);
}

#[test]
fn a_typo_must_not_silently_change_the_study_area_or_controls() {
    for bad in [
        json!({"mode":"dc","outages":{"area":[12]}}),
        json!({"mode":"ac","options":{"monitor":{"kV":{"low":10,"high":20}}}}),
        json!({"mode":"ac","setup":{"pf":{"controls":{"tap":"enabled"}}}}),
        json!({"mode":"dc","setup":{"prepare":{"shunts":true}}}),
    ] {
        assert!(Study::new(&module(), &bad.to_string()).is_err(), "{bad}");
    }
    assert!(serde_json::from_value::<Target>(json!({"case":0,"branch":1})).is_err());
}

#[test]
fn a_radial_split_cannot_count_as_a_full_solution() {
    let mut network = loop_network();
    network.branches_mut().pop();
    let input = tellegen::ir::serialize_module(&PioModule::new(network)).unwrap();
    for mode in ["dc", "ac"] {
        let request = json!({"mode":mode,"options":{"islands":"report"}});
        let study = Study::new(&input, &request.to_string()).unwrap();
        let (page, _) = run(&study, 0, 2);
        assert_eq!(page["coverage"]["splits_network"], 2);
        assert_eq!(page["coverage"]["complete"], false);
        assert_eq!(page["coverage"]["solved"], 0);
    }
}

#[test]
fn inspection_retains_the_stored_case_and_control_stages() {
    let study = open(json!({"mode":"ac","setup":{"base":{"kind":"stored","min_mva":0.01}}}));
    let inspection = decode(study.inspect().unwrap());
    let report = &inspection["bring_up"];
    assert_eq!(report["closure"]["min_mva"], 0.01);
    assert_eq!(report["closure"]["base_mva"], 100.0);
    let stages = report["stages"].as_array().unwrap();
    assert_eq!(stages.len(), 3);
    for (stage, name) in stages
        .iter()
        .zip(["stored state", "switched shunts", "taps"])
    {
        assert_eq!(stage["stage"], name);
        assert_eq!(stage["status"], "converged");
        assert!(stage["max_mismatch"].as_f64().is_some_and(|r| r < 1e-6));
    }
    let Runner::Ac(s, _) = &study.runner else {
        unreachable!()
    };
    assert_eq!(report, &json!(s.bring_up().unwrap()));
}

#[test]
fn ac_monitor_files_own_the_voltage_limits() {
    let mon = "MONITOR BRANCH FROM BUS 11 TO BUS 22\nEND\n";
    let study = open(json!({"mode":"ac","deck":{"mon":mon}}));
    let (page, _) = run(&study, 0, 3);
    assert_eq!(page["coverage"]["thermal_limits"], 1);
    assert_eq!(page["coverage"]["voltage_buses"], 0);

    for options in [
        json!({"voltage":{"kind":"fixed","low":0.99,"high":1.01}}),
        json!({"max_voltage_change":0.01}),
    ] {
        let request = json!({"mode":"ac","deck":{"mon":mon},"options":options});
        let error = Study::new(&module(), &request.to_string()).err().unwrap();
        assert_eq!(error.code, ErrorCode::InvalidRequest);
        assert!(error.message.contains("monitor file"));
    }
}

#[test]
fn a_list_keeps_automatic_rules_until_a_study_supplies_the_grid() {
    let con = "SINGLE BRANCH IN SUBSYSTEM 'North'\nEND\n";
    let list = deck::parse_list(&json!({ "con": con }).to_string()).unwrap();
    assert_eq!(list, ContingencyList::parse_con(con).unwrap());
    assert!(list.cases().is_empty());
    assert_eq!(list.set.automatic[0].subsystem, "North");
    assert!(list.notes.is_empty());
    let sub = "SUBSYSTEM 'North'\nBUS 11\nBUS 22\nBUS 33\nEND\nEND\n";
    let study = open(json!({"mode":"dc","deck":{"con":con,"sub":sub}}));
    assert_eq!(study.total, 3);
    assert!(study.list.unwrap().set.automatic.is_empty());
}

#[test]
fn list_options_and_invalid_file_contents_have_distinct_codes() {
    for request in [
        json!({}),
        json!({"con": 1}),
        json!({"con": "END", "dialect": "other"}),
        json!({"con": "END", "mon": ""}),
    ] {
        let err = deck::parse_list(&request.to_string()).unwrap_err();
        assert_eq!(err.code, ErrorCode::InvalidRequest);
    }
    let long = "x".repeat(65_537);
    for dialect in ["psse", "tara"] {
        let request = json!({"con": long, "dialect": dialect});
        let err = deck::parse_list(&request.to_string()).unwrap_err();
        assert_eq!(err.code, ErrorCode::InvalidInput);
        assert!(err.to_string().contains("line 1"));
    }
}

#[test]
fn continue_an_ac_opening_with_the_same_named_position_and_base() {
    let deck = json!({"con": "CONTINGENCY 'loop'\nOPEN BRANCH FROM BUS 11 TO BUS 22\nEND\nEND"});
    let study = open(json!({"mode":"ac", "deck":deck}));
    let base = study.operating_point().unwrap();
    let full = decode(study.continuation(r#"{"case":0}"#).unwrap());
    assert_eq!(full["trace"]["controlled_stop"], "reached_target");
    assert_eq!(full["trace"]["lambda"], 1.);
    assert_eq!(full["detail"]["status"], "screened");
    assert_eq!(full["detail"]["voltages"].as_array().unwrap().len(), 3);

    let short = decode(
        study
            .continuation(r#"{"case":0,"options":{"max_controlled_steps":1,"max_arc_steps":0}}"#)
            .unwrap(),
    );
    assert_eq!(short["trace"]["controlled_stop"], "step_limit");
    assert_eq!(short["trace"]["lambda"], 0.25);
    assert!(short.get("detail").is_none());
    for input in [
        r#"{"case":1}"#,
        r#"{"branch":1}"#,
        r#"{"case":0,"branch":1}"#,
        r#"{"case":0,"options":{"max_arc_stepz":1}}"#,
        r#"{"case":0,"options":{"first_step":0}}"#,
        r#"{"case":0,"options":{"max_arc_steps":4294967295}}"#,
    ] {
        assert!(study.continuation(input).is_err(), "{input}");
    }
    assert_eq!(study.operating_point().unwrap(), base);
    for settings in [
        json!({"mode":"dc","deck":deck}),
        json!({"mode":"ac"}),
        json!({"mode":"ac","deck":deck,"options":{"pf":{"slack":"distributed"}}}),
    ] {
        assert!(open(settings).continuation(r#"{"case":0}"#).is_err());
    }
}
