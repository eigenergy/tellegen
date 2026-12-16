#![cfg(feature = "sensitivity")]

use powerio::{BalancedNetwork, BusId, PioModule, PioValue, Source};
use powerio_tx::PsseEquipmentIndex;
use tellegen::{ir, study::export_network_case, Edits, Problem, Study};

const INPUT: &str = include_str!("data/dc_variants/case3_variants.m");

fn read(file: &str, text: &str) -> BalancedNetwork {
    let source = Source::from_memory(file, text.as_bytes().to_vec()).unwrap();
    ir::balanced_module(powerio::parse(source).unwrap())
        .unwrap()
        .into_value()
}

fn save(net: BalancedNetwork) -> String {
    ir::serialize_module(&PioModule::new(PioValue::BalancedNetwork(net))).unwrap()
}

fn voltages(net: &BalancedNetwork) -> Vec<f64> {
    let study = Study::new(&save(net.clone()), Problem::AcPf).unwrap();
    study
        .solution()
        .vm
        .as_ref()
        .unwrap()
        .iter()
        .map(|v| v.value)
        .collect()
}

#[test]
fn raw_exports_preserve_opposite_circuit_identity_and_terminal_charging() {
    let mut net = read("network.m", INPUT);
    let mut line = net.branches()[1].clone();
    line.from = BusId(2);
    line.to = BusId(1);
    line.b = 0.034;
    line.tap = 1.0;
    line.rate_a = 125.0;
    line.rate_b = 150.0;
    line.rate_c = 180.0;
    line.uid = None;
    net.branches_mut().push(line);
    let original = voltages(&net);
    let ir = save(net.clone());
    let index = PsseEquipmentIndex::new(&net);
    let ids = index.circuit_ids();
    assert_ne!(ids[0], ids[3]);
    for format in ["psse", "psse35", "psse-rawx"] {
        let export = export_network_case(&ir, &Edits::default(), format).unwrap();
        let back = read(&format!("saved.{}", export.extension), &export.text);
        let index = PsseEquipmentIndex::new(&back);
        for &i in &[0, 3] {
            let rows = index.branch_rows(BusId(1), BusId(2), &ids[i]);
            assert_eq!(rows.len(), 1, "{format} circuit {}", ids[i]);
            assert_eq!(rows, index.branch_rows(BusId(2), BusId(1), &ids[i]));
            let out = &back.branches()[rows[0]];
            let branch = &net.branches()[i];
            assert_eq!(
                [out.rate_a, out.rate_b, out.rate_c],
                [branch.rate_a, branch.rate_b, branch.rate_c]
            );
            let c = out.calc_terminal_charging();
            let expected = branch.calc_terminal_charging();
            assert!((c.b_fr - expected.b_fr).abs() < 1e-9);
            assert!((c.b_to - expected.b_to).abs() < 1e-9);
        }
        let actual = voltages(&back);
        assert_eq!(actual.len(), original.len());
        for (a, b) in actual.iter().zip(&original) {
            assert!((a - b).abs() < 1e-6, "{format} voltage changed: {a}, {b}");
        }
    }
}

#[test]
fn powermodels_reports_retyping_without_modifying_the_source_network() {
    let mut net = read("network.m", INPUT);
    net.buses_mut()[2].kind = powerio::BusType::Pq;
    let source = save(net);
    let output = export_network_case(&source, &Edits::default(), "powermodels-json").unwrap();
    assert!(output
        .diagnostics
        .iter()
        .any(|d| d.code() == "EMIT.POWERMODELS.BUS_RETYPED"));
    let json: serde_json::Value = serde_json::from_str(&output.text).unwrap();
    assert_eq!(json["bus"]["3"]["bus_type"], 1);
    let stored = ir::balanced_module(ir::deserialize_module(&source).unwrap()).unwrap();
    assert_eq!(stored.value().buses()[2].kind, powerio::BusType::Pq);
}

#[test]
fn a_disabled_aux_regulator_keeps_its_target_without_changing_the_power_flow() {
    let input = r#"DATA (Bus, [BusNum, BusName, BusNomVolt, AreaNum, ZoneNum, BusSlack, BusVoltLimHigh:1, BusVoltLimLow:1])
{
1 "One" 230 1 1 "YES" 1.05 0.95
2 "Two" 230 1 1 "NO" 1.06 0.94
3 "Three" 230 1 1 "NO" 1.1 0.9
}
DATA (Load, [BusNum, LoadID, LoadStatus, LoadSMW, LoadSMVR])
{
3 "1" "Closed" 40 10
}
DATA (Gen, [BusNum, GenID, GenStatus, GenMW, GenMWMax, GenMVRMin, GenMVRMax, GenVoltSet, GenAVRAble, GenRegNum])
{
1 "1" "Closed" 30 80 -100 100 1.02 "YES" 1
2 "1" "Closed" 10 30 -100 100 1.01 "NO" 3
}
DATA (Branch, [BusNum, BusNum:1, LineCircuit, BranchDeviceType, LineStatus, LineR, LineX, LineC, LineAMVA, LineAMVA:1, LineAMVA:2, LineTap, LinePhase])
{
1 2 "1" "Line" "Closed" 0.01 0.1 0.02 100 110 120 1 0
2 3 "1" "Line" "Closed" 0.002 0.05 0 200 210 220 1 0
}
"#;
    let remote = read("network.aux", input);
    let local = read("network.aux", &input.replace("\"NO\" 3", "\"NO\" 2"));
    let g = &remote.generators()[1];
    assert_eq!(g.regulated_bus, Some(BusId(3)));
    assert!(!g.voltage_regulation_on);
    assert_eq!(remote.buses()[1].kind, powerio::BusType::Pq);
    let vm = voltages(&remote);
    assert_eq!(vm, voltages(&local));
    assert!((vm[1] - 1.0068408372).abs() < 1e-8);
    let active = read("network.aux", &input.replace("\"NO\" 3", "\"YES\" 3"));
    let Err(error) = Study::new(&save(active), Problem::AcPf) else {
        panic!("active remote control must be rejected");
    };
    assert!(error.contains("remote"), "{error}");
}
