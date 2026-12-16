//! In-memory writer contract, independent of the browser.
use std::io::Read;

use flate2::read::GzDecoder;
use powerio::{FormatId, McAcPfInstance, MulticonductorNetwork, PioModule, PioValue, Source};
use powerio_dist::DistLocation;
use tellegen::{
    dist_export::{export, network, ExportOptions, MAX_FILE_BYTES},
    ErrorCode,
};

const FEEDER: &[u8] = include_bytes!("data/mc_opf/feeder.json");
const CENTER_TAP: &[u8] = include_bytes!("data/mc_pf/oracle_inputs/pf_center_tap_loaded.json");

fn read(input: &[u8], format: &str) -> PioModule<PioValue> {
    let source = Source::from_memory("case", input.to_vec())
        .unwrap()
        .with_format(FormatId::new(format).unwrap());
    powerio::parse(source).unwrap()
}

fn feeder() -> MulticonductorNetwork {
    let m = read(FEEDER, "bmopf-json");
    network(m.value()).unwrap().clone()
}

fn located() -> PioModule<PioValue> {
    let mut net = feeder();
    net.buses_mut()[0].location = Some(DistLocation {
        x: -101.25,
        y: 38.75,
        kind: None,
    });
    PioModule::new(PioValue::MulticonductorNetwork(net))
}

#[test]
fn each_writer_returns_repeatable_files_accepted_by_its_reader() {
    let module = read(FEEDER, "bmopf-json");
    let before = tellegen::ir::serialize_module(&module).unwrap();
    let opts = ExportOptions::default();
    for (target, extension) in [
        ("dss", "dss"),
        ("bmopf-json", "json"),
        ("pmd-json", "json"),
        ("pmd-math-json", "json"),
        ("cim-dist", "xml"),
        ("ravens-json", "json"),
    ] {
        let a = export(&module, target, &opts).unwrap();
        let b = export(&module, target, &opts).unwrap();
        assert_eq!(a.files, b.files, "{target}");
        assert_eq!(a.format, target);
        assert_eq!(a.extension, extension);
        assert_eq!(a.files.len(), 1);
        assert_eq!(a.files[0].name, format!("case.{extension}"));
        let parsed = read(&a.files[0].bytes, target);
        let n = network(parsed.value()).unwrap();
        assert_eq!(n.transformers().len(), 1, "{target}");
        if target == "bmopf-json" {
            assert!(a.diagnostics.is_empty());
            let bus = n.buses().iter().find(|b| b.id == "b").unwrap();
            assert_eq!(bus.vpn_min.as_deref(), Some(&[200.0; 3][..]));
            assert_eq!(bus.vpn_max.as_deref(), Some(&[250.0; 3][..]));
        } else {
            assert!(a.diagnostics.iter().any(|d| d.code().starts_with("EMIT.")));
        }
    }
    assert_eq!(before, tellegen::ir::serialize_module(&module).unwrap());
}

#[test]
fn dss_refers_to_one_shared_code_and_a_coordinate_companion() {
    let out = export(&located(), "dss", &ExportOptions::default()).unwrap();
    assert_eq!(out.files.len(), 2);
    let dss = std::str::from_utf8(&out.files[0].bytes)
        .unwrap()
        .to_lowercase();
    assert_eq!(dss.matches("new linecode.c ").count(), 1);
    assert_eq!(dss.matches(" linecode=c ").count(), 2);
    assert!(dss.contains("buscoords buscoords.csv"));
    assert_eq!(out.files[1].name, "buscoords.csv");
    let coords = std::str::from_utf8(&out.files[1].bytes).unwrap();
    assert!(coords.contains("-101.25") && coords.contains("38.75"));
}

#[test]
fn gzip_preserves_each_artifact_and_has_no_wall_clock_time() {
    let module = located();
    let mut opts = ExportOptions::default();
    let raw = export(&module, "dss", &opts).unwrap();
    opts.gzip = true;
    let out = export(&module, "dss", &opts).unwrap();
    assert_eq!(out.extension, "dss.gz");
    assert_eq!(out.files, export(&module, "dss", &opts).unwrap().files);
    assert_eq!(out.files.len(), 2);
    for (file, expected) in out.files.iter().zip(&raw.files) {
        assert_eq!(file.name, format!("{}.gz", expected.name));
        assert_eq!(file.bytes[4..8], [0; 4]);
        let mut decoded = vec![];
        GzDecoder::new(&file.bytes[..])
            .read_to_end(&mut decoded)
            .unwrap();
        assert_eq!(decoded, expected.bytes);
    }
}

#[test]
fn limit_is_inclusive_per_file_and_applies_before_compression() {
    let m = located();
    let mut options = ExportOptions::default();
    let raw = export(&m, "dss", &options).unwrap();
    options.max_file_bytes = raw.files.iter().map(|f| f.bytes.len()).max().unwrap();
    assert_eq!(export(&m, "dss", &options).unwrap().files, raw.files);
    options.max_file_bytes -= 1;
    options.gzip = true;
    let err = export(&m, "dss", &options).unwrap_err();
    assert_eq!(err.code, ErrorCode::OutOfRange);
    assert!(err.message.contains("case.dss"));
    for limit in [0, MAX_FILE_BYTES + 1] {
        options.max_file_bytes = limit;
        assert_eq!(
            export(&m, "dss", &options).unwrap_err().code,
            ErrorCode::InvalidRequest
        );
    }
    assert_eq!(
        export(&m, "matpower", &ExportOptions::default())
            .unwrap_err()
            .code,
        ErrorCode::Unsupported
    );
}

#[test]
fn warnings_distinguish_calculation_data_from_center_tap_conversion_risk() {
    let m = read(CENTER_TAP, "bmopf-json");
    let instance = McAcPfInstance::from_network(network(m.value()).unwrap().clone()).unwrap();
    let calc = PioModule::new(PioValue::McAcPfInstance(instance));
    for target in ["bmopf-json", "pmd-math-json", "cim-dist", "ravens-json"] {
        let out = export(&calc, target, &ExportOptions::default()).unwrap();
        let has = |code| out.diagnostics.iter().any(|d| d.code() == code);
        assert!(has("EMIT.CALCULATION.DATA_OMITTED"));
        assert_eq!(
            has("PARTNER.TELLEGEN.CENTER_TAP_FIDELITY"),
            target != "bmopf-json",
            "{target}"
        );
    }
}

fn options(declaration: serde_json::Value) -> ExportOptions {
    serde_json::from_value(serde_json::json!({"planning":declaration})).unwrap()
}

#[test]
fn planning_limits_change_a_copy_and_keep_the_winding_base() {
    use serde_json::{json, Value};
    let m = read(FEEDER, "bmopf-json");
    let before = tellegen::ir::serialize_module(&m).unwrap();
    let opts = options(json!({
        "transformer_rating_factor":1.2,
        "buses":{"b":{"vpn_min":[208,209,210],"vpp_min":[377,378,379],"vpp_max":[410,411,412]}},
        "lines":{"spur":{"i_max":[12,13,14,0],"s_max":[2400,2500,2600,0]}}
    }));
    let out = export(&m, "bmopf-json", &opts).unwrap();
    assert_eq!(out.provenance.planning.transformer_rating_factor, Some(1.2));
    assert_eq!(out.provenance.winding_s_rating_va["tx"][0], Some(2000.));
    let doc: Value = serde_json::from_slice(&out.files[0].bytes).unwrap();
    assert_eq!(doc["transformer"]["delta_wye"]["tx"]["s_rating"], 2000.);
    let reopened = read(&out.files[0].bytes, "bmopf-json");
    let n = network(reopened.value()).unwrap();
    let bus = n.bus("b").unwrap();
    assert_eq!(bus.vpn_min.as_deref(), Some(&[208., 209., 210.][..]));
    assert_eq!(bus.vpn_max.as_deref(), Some(&[250.; 3][..]));
    assert_eq!(bus.vpp_min.as_deref(), Some(&[377., 378., 379.][..]));
    assert_eq!(bus.vpp_max.as_deref(), Some(&[410., 411., 412.][..]));
    let l = n.lines().iter().find(|l| l.name == "spur").unwrap();
    assert_eq!(l.i_max.as_deref(), Some(&[12., 13., 14., 0.][..]));
    assert_eq!(l.s_max.as_deref(), Some(&[2400., 2500., 2600., 0.][..]));
    let pmd = export(&m, "pmd-json", &opts).unwrap();
    let doc: Value = serde_json::from_slice(&pmd.files[0].bytes).unwrap();
    assert_eq!(doc["line"]["spur"]["cm_ub"], json!([12., 13., 14., 0.]));
    assert_eq!(
        doc["line"]["spur"]["sm_ub"],
        json!([2400., 2500., 2600., 0.])
    );
    assert_eq!(pmd.provenance.planning.buses, out.provenance.planning.buses);
    assert!(pmd
        .diagnostics
        .iter()
        .any(|d| d.code() == "PARTNER.TELLEGEN.PMD_VOLTAGE_LIMITS"));
    assert!(pmd
        .diagnostics
        .iter()
        .any(|d| d.code() == "EMIT.PMD.FIELD_DROPPED"));
    assert_eq!(before, tellegen::ir::serialize_module(&m).unwrap());
}

fn numeric() -> MulticonductorNetwork {
    use powerio_dist::{DistBus, VoltageSource};
    let mut n = MulticonductorNetwork::named("four_wire");
    let ids: Vec<String> = ["1", "2", "3", "4"].into_iter().map(String::from).collect();
    let mut b = DistBus::new("source", ids.clone());
    b.grounded.push("4".into());
    n.buses_mut().push(b);
    let rotation = std::f64::consts::TAU / 3.;
    let mut source = VoltageSource::new(
        "grid",
        "source",
        ids[..3].to_vec(),
        vec![230.; 3],
        vec![0., -rotation, rotation],
    );
    source.reference_terminal = Some("4".into());
    n.sources_mut().push(source);
    n
}

#[test]
fn pmd_mathematical_scales_only_the_pair_magnitudes() {
    use serde_json::{json, Value};
    let mut n = numeric();
    n.sources_mut()[0].reference_terminal = None;
    let m = PioModule::new(PioValue::MulticonductorNetwork(n));
    let opts = options(json!({"buses":{"source":{
        "vpn_min":[218,219,220],"vpn_max":[240,241,242],
        "vpp_min":[371,372,373],"vpp_max":[411,412,413]
    }}}));
    let out = export(&m, "pmd-math-json", &opts).unwrap();
    assert!(out.provenance.pruned_grounded.is_empty());
    assert_eq!(out.provenance.pmd_pair_buses, ["source"]);
    assert!(out
        .diagnostics
        .iter()
        .any(|d| d.code() == "PARTNER.TELLEGEN.PMD_RETAINED_PAIRS"));
    let doc: Value = serde_json::from_slice(&out.files[0].bytes).unwrap();
    let bus = &doc["bus"]["1"];
    let scale =
        bus["vbase"].as_f64().unwrap() * doc["settings"]["voltage_scale_factor"].as_f64().unwrap();
    for (key, physical) in [
        ("vm_pair_lb", [218., 219., 220., 371., 372., 373.]),
        ("vm_pair_ub", [240., 241., 242., 411., 412., 413.]),
    ] {
        let rows = bus[key].as_array().unwrap();
        assert_eq!(rows.len(), 6);
        let pairs = [(1, 4), (2, 4), (3, 4), (1, 2), (1, 3), (2, 3)];
        for ((r, (i, j)), v) in rows.iter().zip(pairs).zip(physical) {
            assert_eq!(r[0], i);
            assert_eq!(r[1], j);
            assert!((r[2].as_f64().unwrap() * scale - v).abs() < 1e-9);
        }
    }
    let back = read(&out.files[0].bytes, "pmd-math-json");
    let net = network(back.value()).unwrap();
    assert_eq!(
        net.bus("source").unwrap().extras["pmd_vm_pair_lb"],
        bus["vm_pair_lb"]
    );
    assert!(export(&back, "pmd-math-json", &opts).is_err());
}

#[test]
fn prune_only_orphan_ground_and_never_the_source_return() {
    use powerio_dist::DistSwitch;
    let mut n = numeric();
    let mut orphan = n.buses()[0].clone();
    orphan.id = "unused".into();
    let mut switched = orphan.clone();
    switched.id = "open".into();
    let mut rated = orphan.clone();
    rated.id = "rated".into();
    rated.vn_max = Some(1.);
    n.buses_mut().extend([orphan, switched, rated]);
    n.switches_mut().push(DistSwitch::new(
        "normally_open",
        "source",
        "open",
        vec!["4".into()],
        vec!["4".into()],
        true,
    ));
    let m = PioModule::new(PioValue::MulticonductorNetwork(n));
    let mut opts = ExportOptions::default();
    let out = export(&m, "bmopf-json", &opts).unwrap();
    assert_eq!(out.provenance.pruned_grounded.len(), 1);
    assert!(out.provenance.pruned_grounded["unused"].contains("4"));
    let back = read(&out.files[0].bytes, "bmopf-json");
    let written = network(back.value()).unwrap();
    let orphan = written.bus("unused").unwrap();
    assert_eq!(orphan.terminals, ["1", "2", "3"]);
    assert!(orphan.grounded.is_empty());
    for id in ["source", "open", "rated"] {
        assert_eq!(written.bus(id).unwrap().grounded, ["4"]);
    }
    assert_eq!(
        network(m.value()).unwrap().bus("unused").unwrap().grounded,
        ["4"]
    );
    opts.prune_grounded = false;
    let unpruned = export(&m, "bmopf-json", &opts).unwrap();
    assert!(unpruned.provenance.pruned_grounded.is_empty());
    let back = read(&unpruned.files[0].bytes, "bmopf-json");
    assert_eq!(
        network(back.value())
            .unwrap()
            .bus("unused")
            .unwrap()
            .grounded,
        ["4"]
    );
}

#[test]
fn malformed_overrides_and_edits_to_a_calculation_are_refused() {
    use serde_json::json;
    let m = read(FEEDER, "bmopf-json");
    for declaration in [
        json!({"lines":{"spur":{}}}),
        json!({"lines":{"spur":{"s_max":[5,-1,5,4]}}}),
        json!({"lines":{"spur":{"i_max":[1,2,3]}}}),
        json!({"buses":{"b":{"vpn_min":[251,222,230]}}}),
        json!({"buses":{"b":{"vpp_max":[1,2,3,4]}}}),
        json!({"transformer_rating_factor":0}),
    ] {
        let err = export(&m, "bmopf-json", &options(declaration)).unwrap_err();
        assert_eq!(err.code, ErrorCode::InvalidRequest);
    }
    for declaration in [
        json!({"lines":{"missing":{"i_max":[1,2,3]}}}),
        json!({"buses":{"missing":{"vpp_max":[400]}}}),
    ] {
        let err = export(&m, "bmopf-json", &options(declaration)).unwrap_err();
        assert_eq!(err.code, ErrorCode::UnknownElement);
    }
    assert!(serde_json::from_value::<ExportOptions>(json!({"planning":{"factor":1.25}})).is_err());
    let mut opts = options(json!({"buses":{"b":{"vpn_min":[220,221,222]}}}));
    let instance = McAcPfInstance::from_network(network(m.value()).unwrap().clone()).unwrap();
    let calc = PioModule::new(PioValue::McAcPfInstance(instance));
    assert!(export(&calc, "dss", &opts).is_err());
    opts.planning.transformer_rating_factor = Some(f64::NAN);
    assert!(export(&m, "dss", &opts).is_err());
}

#[test]
fn reopened_three_phase_source_reuses_its_transmission_interface() {
    use powerio::tnd::{IntegratedNetwork, Interface, TransmissionDemand};
    let tx = read(
        include_bytes!("data/dc_variants/case3_variants.m"),
        "matpower",
    );
    let PioValue::BalancedNetwork(tx) = tx.into_value() else {
        panic!()
    };
    let mut net = numeric();
    net.sources_mut()[0].reference_terminal = None;
    let link = Interface::new(
        "station",
        tx.buses()[0].id,
        "feeder",
        "grid",
        ["1".into(), "2".into(), "3".into()],
        230. * 3f64.sqrt() / (tx.buses()[0].base_kv * 1e3),
        TransmissionDemand::Additional,
    );
    let compose = |n| {
        IntegratedNetwork::new(
            PioModule::new(tx.clone()),
            [("feeder".into(), PioModule::new(n))].into(),
            vec![link.clone()],
        )
        .unwrap()
        .boundary_voltages("station", 1.0.into())
        .unwrap()
    };
    let expected = compose(net.clone());
    let m = PioModule::new(PioValue::MulticonductorNetwork(net));
    let out = export(&m, "bmopf-json", &ExportOptions::default()).unwrap();
    let back = read(&out.files[0].bytes, "bmopf-json");
    let actual = compose(network(back.value()).unwrap().clone());
    assert_eq!(actual, expected);
    assert!((actual[0].re - 230.).abs() < 1e-10);
    assert!(actual[1].im < 0. && actual[2].im > 0.);
}

#[test]
fn opened_dss_reuses_the_explicit_linecode_name() {
    let m = read(
        br#"Clear
New Circuit.shared phases=3 basekv=12.47 bus1=s
New LineCode.Alpha nphases=3 r1=0.2 x1=0.4 r0=0.6 x0=0.8 units=km
New Line.first bus1=s bus2=b linecode=Alpha length=1 units=km
New Line.last bus1=b bus2=t linecode=Alpha length=0.2 units=km
"#,
        "dss",
    );
    let out = export(&m, "dss", &ExportOptions::default()).unwrap();
    let dss = std::str::from_utf8(&out.files[0].bytes)
        .unwrap()
        .to_lowercase();
    assert_eq!(dss.matches("new linecode.alpha ").count(), 1);
    assert_eq!(dss.matches(" linecode=alpha ").count(), 2);
}

#[test]
fn converter_equivalent_accepts_an_explicit_rating_and_keeps_zero() {
    let m = read(
        br#"New Circuit.test phases=3 basekv=11 bus1=station MVAsc3=2000 MVAsc1=2100
New Line.link phases=3 bus1=station bus2=end length=1 units=km emergamps=80
"#,
        "dss",
    );
    let net = network(m.value()).unwrap();
    let equivalent = net.lines().iter().find(|l| l.name != "link").unwrap();
    assert_eq!(equivalent.terminal_map_from.len(), 3);
    let out = export(&m, "bmopf-json", &ExportOptions::default()).unwrap();
    let finding = out
        .diagnostics
        .iter()
        .find(|d| d.code() == "PARTNER.TELLEGEN.UNRATED_LINES")
        .unwrap();
    assert_eq!(
        finding.details()["lines"],
        serde_json::json!([equivalent.name])
    );
    let declared =
        options(serde_json::json!({"lines":{(equivalent.name.clone()):{"i_max":[71,70,0]}}}));
    let rated = export(&m, "bmopf-json", &declared).unwrap();
    assert!(!rated
        .diagnostics
        .iter()
        .any(|d| d.code() == "PARTNER.TELLEGEN.UNRATED_LINES"));
    let back = read(&rated.files[0].bytes, "bmopf-json");
    let line = network(back.value())
        .unwrap()
        .lines()
        .iter()
        .find(|l| l.name == equivalent.name)
        .unwrap();
    assert_eq!(line.i_max.as_deref(), Some(&[71., 70., 0.][..]));
    assert!(equivalent.i_max.is_none());
}
