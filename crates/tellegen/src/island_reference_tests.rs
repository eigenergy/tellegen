//! The AC power flow's reference buses per island: each energized island needs an
//! in-service reference bus and a bus that is not a reference, and every stated
//! reference holds its voltage and angle.

use super::*;
use crate::model::{parse_matpower, CASE3};
use crate::Study;
use powerio::{AcBusSpecification, BusType, PioModule, PioValue};

/// Two islands: buses 1-3 with their reference at bus 1 (0 degrees) and buses 4-6
/// with theirs at bus 6 (10 degrees). Each reference hosts the island's unit.
const TWO_ISLANDS: &str = "\
function mpc = two_islands
mpc.version = '2';
mpc.baseMVA = 100;
mpc.bus = [
 1 3 0  0  0 0 1 1.02 0  230 1 1.1 0.9;
 2 1 60 10 0 0 1 1    0  230 1 1.1 0.9;
 3 1 20 5  0 0 1 1    0  230 1 1.1 0.9;
 4 1 0  0  0 0 1 1    0  230 1 1.1 0.9;
 5 1 40 10 0 0 1 1    0  230 1 1.1 0.9;
 6 3 0  0  0 0 1 1.01 10 230 1 1.1 0.9;
];
mpc.gen = [
 1 0 0 300 -300 1.02 100 1 250 0 0 0 0 0 0 0 0 0 0 0 0;
 6 0 0 300 -300 1.01 100 1 250 0 0 0 0 0 0 0 0 0 0 0 0;
];
mpc.branch = [
 1 2 0.01 0.1 0 250 250 250 0 0 1 -360 360;
 1 3 0.01 0.1 0 250 250 250 0 0 1 -360 360;
 2 3 0.01 0.1 0 250 250 250 0 0 1 -360 360;
 4 5 0.01 0.1 0 250 250 250 0 0 1 -360 360;
 4 6 0.01 0.1 0 250 250 250 0 0 1 -360 360;
 5 6 0.01 0.1 0 250 250 250 0 0 1 -360 360;
];
";

/// One island with references at bus 1 (0 degrees) and bus 4 (5 degrees), a PV
/// bus, an off-nominal tap and a phase shifter.
const TWO_REFERENCES_6BUS: &str = include_str!("../tests/data/two_references_6bus.m");

const ACPF: &str = r#"{"formulation":"acpf"}"#;

fn module(network: &BalancedNetwork) -> String {
    crate::ir::serialize_module(&PioModule::new(PioValue::BalancedNetwork(network.clone())))
        .unwrap()
}

fn solve(network: &BalancedNetwork) -> Result<SolveResponse, EngineError> {
    let text = solve_module_output_json(&module(network), ACPF)?;
    Ok(serde_json::from_str::<SolveOutput>(&text).unwrap().response)
}

/// The same solve through the plain-network path, which builds the model from the
/// network without a power flow instance.
fn solve_plain(network: &BalancedNetwork) -> SolveResponse {
    let json = serde_json::to_string(network).unwrap();
    serde_json::from_str(&solve_test_network_json(&json, ACPF).unwrap()).unwrap()
}

fn value(values: &Option<Vec<BusScalar>>, bus: usize) -> f64 {
    values
        .iter()
        .flatten()
        .find(|v| v.bus == bus)
        .unwrap()
        .value
}

/// Assert that `error` refuses the solve for exactly `reasons`.
fn refused(error: &EngineError, reasons: &str) {
    assert_eq!(error.code, ErrorCode::IslandReference, "{}", error.message);
    assert_eq!(
        error.message,
        format!(
            "the AC power flow needs an in-service reference bus and a non-reference bus in \
             every energized island: {reasons}"
        )
    );
}

#[test]
fn each_island_solves_on_its_own_reference_at_its_stated_angle() {
    let network = parse_matpower(TWO_ISLANDS).unwrap();
    let study = Study::new(&module(&network), Problem::AcPf).unwrap();
    for response in [solve(&network).unwrap(), study.solution().clone()] {
        assert!(
            response.diagnostics.is_empty(),
            "{:?}",
            response.diagnostics
        );
        assert!(value(&response.va, 1).abs() < 1e-12);
        assert!((value(&response.va, 6) - 10f64.to_radians()).abs() < 1e-12);
        assert!((value(&response.vm, 1) - 1.02).abs() < 1e-9);
        assert!((value(&response.vm, 6) - 1.01).abs() < 1e-9);
    }
}

#[test]
fn two_references_in_one_island_match_newtonpf() {
    // MATPOWER's newtonpf (as PYPOWER 5.1 runs it) with ref = [1, 4], pv = [3]
    // and pq = [2, 5, 6], to a mismatch of 1e-12: (bus, |V| pu, angle degrees).
    let expected = [
        (1, 1.02, 0.0),
        (2, 0.998930045233795, 0.31893720724887337),
        (3, 1.0, 2.6587181615141593),
        (4, 1.01, 5.0),
        (5, 0.9931301518390142, -0.5564239825835952),
        (6, 1.0005652125690168, -1.1068043625368609),
    ];
    let network = parse_matpower(TWO_REFERENCES_6BUS).unwrap();
    for response in [solve(&network).unwrap(), solve_plain(&network)] {
        assert!(
            response.diagnostics.is_empty(),
            "{:?}",
            response.diagnostics
        );
        for (bus, vm, va) in expected {
            assert!((value(&response.vm, bus) - vm).abs() < 1e-8, "bus {bus}");
            assert!(
                (value(&response.va, bus).to_degrees() - va).abs() < 1e-6,
                "bus {bus}"
            );
        }
        // Each reference absorbs the mismatch at its own bus; the PV bus keeps
        // its 30 MW.
        let dispatch = response.dispatch.as_ref().unwrap();
        for (row, pg, qg) in [
            (0, 33.24230076838936, 43.8842132900512),
            (1, 30.0, 21.05718054693143),
            (2, 108.62826328634468, -14.382431395556027),
        ] {
            assert!((dispatch[row].pg - pg).abs() < 1e-6, "{:?}", dispatch[row]);
            assert!(
                (dispatch[row].qg.unwrap() - qg).abs() < 1e-6,
                "{:?}",
                dispatch[row]
            );
        }
    }
}

#[test]
fn an_island_whose_reference_is_out_of_service_is_refused() {
    let mut network = parse_matpower(TWO_ISLANDS).unwrap();
    network.generators_mut()[0].in_service = false;
    // Bus 3 keeps the island supplied.
    let mut unit = network.generators()[1].clone();
    unit.bus = powerio::BusId(3);
    unit.uid = None;
    network.generators_mut().push(unit);
    refused(
        &solve(&network).unwrap_err(),
        "the island of buses 1, 2, 3 has no in-service reference bus: reference bus 1 has \
         no in-service generator",
    );
    // A Study reports the same refusal as text, which still carries the code.
    let study = Study::new(&module(&network), Problem::AcPf)
        .map(|_| ())
        .unwrap_err();
    assert_eq!(
        ErrorCode::from_message(&study),
        Some(ErrorCode::IslandReference)
    );
}

#[test]
fn every_failing_island_is_named() {
    let mut network = parse_matpower(TWO_ISLANDS).unwrap();
    network.buses_mut()[5].kind = BusType::Pv;
    // A one-bus island whose only bus is a reference with a unit.
    network
        .buses_mut()
        .push(powerio::Bus::new(powerio::BusId(7), BusType::Ref, 230.0));
    let mut unit = network.generators()[0].clone();
    unit.bus = powerio::BusId(7);
    unit.uid = None;
    network.generators_mut().push(unit);
    refused(
        &solve(&network).unwrap_err(),
        "the island of buses 4, 5, 6 has no reference bus; the island of bus 7 has only \
         reference buses",
    );
}

#[test]
fn a_reference_without_a_unit_beside_another_is_solved_as_a_load_bus() {
    // Bus 2 is typed reference but hosts no unit; bus 1 keeps the island's
    // in-service reference, so the case solves as MATPOWER's bustypes would.
    let mut network = parse_matpower(CASE3).unwrap();
    network.buses_mut()[1].kind = BusType::Ref;
    let response = solve(&network).unwrap();
    let injection = response
        .injections
        .iter()
        .flatten()
        .find(|i| i.bus == 2)
        .unwrap();
    assert!((injection.p + 90.0).abs() < 1e-6);
}

#[test]
fn a_typed_instance_needs_a_reference_specification_in_every_island() {
    let network = parse_matpower(TWO_ISLANDS).unwrap();
    let mut specifications = AcPfInstance::from_network(network.clone())
        .unwrap()
        .specifications()
        .to_vec();
    specifications[5] = AcBusSpecification::Pv { p: 0.0, vm: 1.01 };
    let instance = AcPfInstance::new(network, specifications).unwrap();
    let request = ControlledRequest::from(SolveRequest {
        formulation: Problem::AcPf,
        ..Default::default()
    });
    refused(
        &solve_ac_pf_with_settings(&instance, &request).unwrap_err(),
        "the island of buses 4, 5, 6 has no reference bus",
    );
}
