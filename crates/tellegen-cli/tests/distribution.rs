//! Exercise the native file boundary and re-open every feeder through solve-mc.
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

use powerio::{
    geo::CoordinateSpace, BalancedNetwork, Bus, BusId, BusType, GeoMeta, Location, PioModule,
};
use serde_json::{json, Value};
use tellegen_synth::Region;

const STREETS: &str =
    include_str!("../../tellegen-synth/src/distribution/circuit/synthetic-streets.json");

struct Temp(PathBuf);
impl Temp {
    fn new(label: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "tellegen-distribution-{label}-{}",
            std::process::id()
        ));
        fs::create_dir(&dir).unwrap();
        let req = json!({"region":Region::bbox(-0.1,-0.1,0.3,0.1,"district"),
            "seed":73,"settings":{"feeder_kw":100.}});
        fs::write(dir.join("request.json"), req.to_string()).unwrap();
        fs::write(dir.join("streets.json"), STREETS).unwrap();
        Self(dir)
    }

    fn run(&self, dest: &str, extra: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_tellegen"))
            .current_dir(&self.0)
            .args([
                "generate",
                "--layer",
                "distribution",
                "--request",
                "request.json",
                "--osm",
                "streets.json",
                "--out",
                dest,
            ])
            .args(extra)
            .output()
            .unwrap()
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn solve(path: &Path) {
    let output = Command::new(env!("CARGO_BIN_EXE_tellegen"))
        .args(["solve-mc", r#"{"output":"summary"}"#])
        .stdin(fs::File::open(path).unwrap())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["converged"], true);
}

#[test]
fn native_generation_is_deterministic_and_every_peak_case_reopens() {
    let dir = Temp::new("replay");
    let first = dir.run("out", &[]);
    assert!(
        first.status.success(),
        "{}",
        String::from_utf8_lossy(&first.stderr)
    );
    let summary: Value = serde_json::from_slice(&first.stdout).unwrap();
    assert_eq!(summary["feeders"], 3);
    assert_eq!(
        summary["files"],
        json!([
            "feeder-0.pio.json",
            "feeder-1.pio.json",
            "feeder-2.pio.json",
            "report.json"
        ])
    );
    assert!(dir.run("repeat", &[]).status.success());
    for name in summary["files"].as_array().unwrap() {
        let name = name.as_str().unwrap();
        let path = dir.0.join("out").join(name);
        assert_eq!(
            fs::read(&path).unwrap(),
            fs::read(dir.0.join("repeat").join(name)).unwrap()
        );
        if name.ends_with(".pio.json") {
            solve(&path);
        }
    }
}

#[test]
fn native_sites_can_come_from_a_balanced_powerio_module() {
    let dir = Temp::new("upstream");
    let mut upstream = BalancedNetwork::new("grid", 100.);
    let mut bus = Bus::new(BusId(17), BusType::Ref, 69.);
    bus.location = Some(Location {
        x: 0.,
        y: 0.,
        kind: None,
    });
    upstream.buses_mut().push(bus);
    *upstream.geo_mut() = Some(GeoMeta {
        space: CoordinateSpace::Geographic { crs: None },
        kind: None,
    });
    let bytes = tellegen::ir::serialize_module(&PioModule::new(upstream)).unwrap();
    fs::write(dir.0.join("site.pio.json"), bytes).unwrap();
    let output = dir.run("out", &["--upstream", "site.pio.json"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value =
        serde_json::from_slice(&fs::read(dir.0.join("out/report.json")).unwrap()).unwrap();
    assert_eq!(report["stations"][0]["source"]["bus"], 17);
    assert!(report["upstream_sites_sha256"].is_string());
}

#[test]
fn invalid_inputs_and_destination_collisions_leave_no_partial_files() {
    let dir = Temp::new("invalid");
    assert!(!dir.run("out", &["--places", "no"]).status.success());
    assert!(!dir
        .run("out", &["--upstream", "streets.json"])
        .status
        .success());
    assert!(!dir.0.join("out").exists());
    fs::create_dir(dir.0.join("out")).unwrap();
    let second = dir.0.join("out/feeder-1.pio.json");
    fs::write(&second, "keep").unwrap();
    assert!(!dir.run("out", &[]).status.success());
    assert_eq!(fs::read_to_string(second).unwrap(), "keep");
    assert_eq!(fs::read_dir(dir.0.join("out")).unwrap().count(), 1);
    fs::write(dir.0.join("streets.json"), vec![b' '; 8 * 1024 * 1024 + 1]).unwrap();
    let bad = dir.run("oversize", &[]);
    assert!(!bad.status.success());
    assert!(String::from_utf8_lossy(&bad.stderr).contains("8 MiB"));
    assert!(!dir.0.join("oversize").exists());
}

#[test]
fn rejected_feeders_leave_a_report_but_no_module() {
    let dir = Temp::new("unqualified");
    let weak = include_str!("../../tellegen-synth/src/distribution/design/weak-street.json");
    let remote = weak
        .replace("0.0295", "0.1995")
        .replace("0.0305", "0.2005")
        .replace("0.03,", "0.2,");
    fs::write(dir.0.join("streets.json"), remote).unwrap();
    let request = json!({"region":Region::bbox(-0.1,-0.1,0.3,0.1,"district"),"seed":73});
    fs::write(dir.0.join("request.json"), request.to_string()).unwrap();
    let result = dir.run("out", &[]);
    assert!(!result.status.success());
    let report: Value =
        serde_json::from_slice(&fs::read(dir.0.join("out/report.json")).unwrap()).unwrap();
    assert_eq!(report["passed"], false);
    assert!(report["feeders"][0]["stopped"]
        .as_str()
        .unwrap()
        .contains("did not converge"));
    assert!(!dir.0.join("out/feeder-0.pio.json").exists());
}
