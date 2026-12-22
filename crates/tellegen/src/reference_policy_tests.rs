//! The AC power flow's reference policies (`designate` and `stated`) on small
//! islanded fixtures, through the module, prepared module, typed instance and
//! Study entry points.

use super::*;
use crate::model::{parse_matpower, CASE3};
use crate::settings::{Calculation, SettingsRequest};
use crate::{IslandReferenceReason, IslandReferenceViolation, Study};
use powerio::{AcBusSpecification, BusId, BusType, PioModule, PioValue};
use serde_json::json;

/// Three islands, each stating one reference bus that hosts its generator:
/// bus 1 at 0 degrees, bus 6 at 10 degrees and bus 7 at -5 degrees.
const THREE_ISLANDS: &str = "\
function mpc = three_islands
mpc.version = '2';
mpc.baseMVA = 100;
mpc.bus = [
 1 3 0  0  0 0 1 1.02 0  230 1 1.1 0.9;
 2 1 60 10 0 0 1 1    0  230 1 1.1 0.9;
 3 1 20 5  0 0 1 1    0  230 1 1.1 0.9;
 4 1 0  0  0 0 1 1    0  230 1 1.1 0.9;
 5 1 40 10 0 0 1 1    0  230 1 1.1 0.9;
 6 3 0  0  0 0 1 1.01 10 230 1 1.1 0.9;
 7 3 0  0  0 0 1 1    -5 230 1 1.1 0.9;
 8 1 5  1  0 0 1 1    0  230 1 1.1 0.9;
];
mpc.gen = [
 1 0 0 300 -300 1.02 100 1 250 0 0 0 0 0 0 0 0 0 0 0 0;
 6 0 0 300 -300 1.01 100 1 250 0 0 0 0 0 0 0 0 0 0 0 0;
 7 0 0 300 -300 1    100 1 250 0 0 0 0 0 0 0 0 0 0 0 0;
];
mpc.branch = [
 1 2 0.01 0.1 0 250 250 250 0 0 1 -360 360;
 1 3 0.01 0.1 0 250 250 250 0 0 1 -360 360;
 2 3 0.01 0.1 0 250 250 250 0 0 1 -360 360;
 4 5 0.01 0.1 0 250 250 250 0 0 1 -360 360;
 4 6 0.01 0.1 0 250 250 250 0 0 1 -360 360;
 5 6 0.01 0.1 0 250 250 250 0 0 1 -360 360;
 7 8 0.01 0.1 0 250 250 250 0 0 1 -360 360;
];
";

const DESIGNATE: &str = r#"{"formulation":"acpf","ac_options":{"reference_policy":"designate"}}"#;
const STATED: &str = r#"{"formulation":"acpf","ac_options":{"reference_policy":"stated"}}"#;

fn module(network: &BalancedNetwork) -> String {
    crate::ir::serialize_module(&PioModule::new(PioValue::BalancedNetwork(network.clone())))
        .unwrap()
}

fn solve(network: &BalancedNetwork, request: &str) -> Result<SolveOutput, EngineError> {
    let text = solve_module_output_json(&module(network), request)?;
    Ok(serde_json::from_str(&text).unwrap())
}

/// The reference diagnostics of a solve, as `(code, buses)`.
fn reference_findings(output: &SolveOutput) -> Vec<(&str, &[usize])> {
    output
        .response
        .diagnostics
        .iter()
        .filter(|d| d.code.starts_with("island_") && d.code.contains("reference"))
        .map(|d| (d.code.as_str(), d.buses.as_slice()))
        .collect()
}

fn angle_degrees(output: &SolveOutput, bus: usize) -> f64 {
    output
        .response
        .va
        .iter()
        .flatten()
        .find(|v| v.bus == bus)
        .unwrap()
        .value
        .to_degrees()
}

fn violation(
    reason: IslandReferenceReason,
    island: &[usize],
    buses: &[usize],
) -> IslandReferenceViolation {
    IslandReferenceViolation {
        reason,
        island: island.to_vec(),
        buses: buses.to_vec(),
    }
}

fn refused(error: &EngineError) -> &[IslandReferenceViolation] {
    assert_eq!(error.code, ErrorCode::IslandReference, "{}", error.message);
    assert!(
        error
            .message
            .starts_with("the stated reference policy refuses"),
        "{}",
        error.message
    );
    &error.island_references
}

fn three_islands() -> BalancedNetwork {
    parse_matpower(THREE_ISLANDS).unwrap()
}

/// [`THREE_ISLANDS`] without bus 7's island.
fn two_islands() -> BalancedNetwork {
    let mut case = THREE_ISLANDS.to_owned();
    for row in [
        " 7 3 0  0  0 0 1 1    -5 230 1 1.1 0.9;\n",
        " 8 1 5  1  0 0 1 1    0  230 1 1.1 0.9;\n",
        " 7 0 0 300 -300 1    100 1 250 0 0 0 0 0 0 0 0 0 0 0 0;\n",
        " 7 8 0.01 0.1 0 250 250 250 0 0 1 -360 360;\n",
    ] {
        assert!(case.contains(row), "{row}");
        case = case.replace(row, "");
    }
    parse_matpower(&case).unwrap()
}

/// [`THREE_ISLANDS`] with bus 5 a second reference of bus 6's island, hosting
/// a generator of its own.
fn second_reference() -> BalancedNetwork {
    let mut network = three_islands();
    network.buses_mut()[4].kind = BusType::Ref;
    let mut generator = network.generators()[1].clone();
    generator.bus = BusId(5);
    generator.uid = None;
    network.generators_mut().push(generator);
    network
}

#[test]
fn each_island_solves_on_its_own_stated_reference_under_both_policies() {
    for (network, references) in [
        (two_islands(), &[(1, 0.0), (6, 10.0)][..]),
        (three_islands(), &[(1, 0.0), (6, 10.0), (7, -5.0)][..]),
    ] {
        let default = solve(&network, r#"{"formulation":"acpf"}"#).unwrap();
        for (request, policy) in [
            (DESIGNATE, AcPfReferencePolicy::Designate),
            (STATED, AcPfReferencePolicy::Stated),
        ] {
            let output = solve(&network, request).unwrap();
            assert_eq!(output.reference_policy, Some(policy));
            assert!(
                output.response.diagnostics.is_empty(),
                "{:?}",
                output.response.diagnostics
            );
            for &(bus, degrees) in references {
                assert!((angle_degrees(&output, bus) - degrees).abs() < 1e-9);
            }
            // The policy changes nothing about a case that states its references.
            assert_eq!(
                serde_json::to_value(&output.response.va).unwrap(),
                serde_json::to_value(&default.response.va).unwrap()
            );
        }
        assert_eq!(
            default.reference_policy,
            Some(AcPfReferencePolicy::Designate)
        );
    }
}

#[test]
fn an_out_of_service_only_reference_is_moved_or_refused() {
    // Bus 1 is the case's only reference, and its generator is out of service.
    let mut network = parse_matpower(CASE3).unwrap();
    network.generators_mut()[0].in_service = false;
    let designated = solve(&network, DESIGNATE).unwrap();
    assert_eq!(
        reference_findings(&designated),
        [("island_reference_designated", &[3][..])]
    );
    assert_eq!(angle_degrees(&designated, 3), 0.0);
    let error = solve(&network, STATED).unwrap_err();
    assert_eq!(
        refused(&error),
        [violation(
            IslandReferenceReason::OutOfService,
            &[1, 2, 3],
            &[1]
        )]
    );
    assert!(
        error
            .message
            .contains("reference bus(es) 1 that are out of service"),
        "{}",
        error.message
    );
}

#[test]
fn an_island_with_no_reference_is_designated_or_refused() {
    let mut network = three_islands();
    network.buses_mut()[6].kind = BusType::Pv;
    let designated = solve(&network, DESIGNATE).unwrap();
    assert_eq!(
        reference_findings(&designated),
        [("island_reference_designated", &[7][..])]
    );
    let error = solve(&network, STATED).unwrap_err();
    assert_eq!(
        refused(&error),
        [violation(IslandReferenceReason::Missing, &[7, 8], &[])]
    );
    assert!(error
        .message
        .contains("the island of 2 buses (7, 8) states no reference bus"));
}

#[test]
fn an_island_with_two_references_keeps_one_or_is_refused() {
    let network = second_reference();
    let designated = solve(&network, DESIGNATE).unwrap();
    assert_eq!(
        reference_findings(&designated),
        [("island_extra_reference", &[6][..])]
    );
    let error = solve(&network, STATED).unwrap_err();
    assert_eq!(
        refused(&error),
        [violation(
            IslandReferenceReason::Several,
            &[4, 5, 6],
            &[5, 6]
        )]
    );
}

#[test]
fn every_failing_island_is_named_in_order() {
    // Bus 3 states a second reference with no generator, and bus 7's island
    // states none.
    let mut network = three_islands();
    network.buses_mut()[2].kind = BusType::Ref;
    network.buses_mut()[6].kind = BusType::Pv;
    // Today the generator-less reference is set aside without a finding.
    let designated = solve(&network, DESIGNATE).unwrap();
    assert_eq!(
        reference_findings(&designated),
        [("island_reference_designated", &[7][..])]
    );
    let error = solve(&network, STATED).unwrap_err();
    assert_eq!(
        refused(&error),
        [
            violation(IslandReferenceReason::OutOfService, &[1, 2, 3], &[3]),
            violation(IslandReferenceReason::Missing, &[7, 8], &[]),
        ]
    );
}

#[test]
fn a_reference_in_an_unsupplied_island_is_out_of_service() {
    // Bus 7's island loses its only generator: `designate` de-energizes it.
    let mut network = three_islands();
    network.generators_mut()[2].in_service = false;
    let designated = solve(&network, DESIGNATE).unwrap();
    assert!(designated
        .response
        .diagnostics
        .iter()
        .any(|d| d.code == "island_deenergized" && d.buses == [7, 8]));
    let error = solve(&network, STATED).unwrap_err();
    assert_eq!(
        refused(&error),
        [violation(
            IslandReferenceReason::OutOfService,
            &[7, 8],
            &[7]
        )]
    );
    // An unsupplied island that states no reference needs none.
    network.buses_mut()[6].kind = BusType::Pq;
    assert!(solve(&network, STATED).is_ok());
}

#[test]
fn the_error_and_the_option_have_stable_wire_names() {
    let error = solve(&second_reference(), STATED).unwrap_err();
    let value = serde_json::to_value(&error).unwrap();
    assert_eq!(value["code"], "island_reference");
    assert_eq!(
        value["island_references"],
        json!([{"reason": "several", "island": [4, 5, 6], "buses": [5, 6]}])
    );
    assert_eq!(
        ErrorCode::from_message(&error.message),
        Some(ErrorCode::IslandReference)
    );
    for (reason, name) in [
        (IslandReferenceReason::Missing, "none"),
        (IslandReferenceReason::Several, "several"),
        (IslandReferenceReason::OutOfService, "out_of_service"),
    ] {
        assert_eq!(serde_json::to_value(reason).unwrap(), json!(name));
        assert_eq!(reason.as_str(), name);
    }
    // Errors without islands keep their two fields.
    let plain = serde_json::to_value(EngineError::new(ErrorCode::Internal, "x")).unwrap();
    assert_eq!(plain, json!({"code": "internal", "message": "x"}));
    let bad = solve(
        &three_islands(),
        r#"{"formulation":"acpf","ac_options":{"reference_policy":"strict"}}"#,
    )
    .unwrap_err();
    assert_eq!(bad.code, ErrorCode::InvalidRequest);
    assert_eq!(
        serde_json::to_value(AcPfOptions::default()).unwrap()["reference_policy"],
        "designate"
    );
}

#[test]
fn a_prepared_module_checks_each_request() {
    let mut network = three_islands();
    network.buses_mut()[6].kind = BusType::Pv;
    let prepared = PreparedModule::from_json(&module(&network)).unwrap();
    let solved = |request| prepared.solve_controlled(request, SolveControl::new());
    assert!(matches!(solved(DESIGNATE), Ok(SolveOutcome::Solved(_))));
    let Err(error) = solved(STATED) else {
        panic!("the stated policy accepted an island with no reference");
    };
    assert_eq!(
        refused(&error),
        [violation(IslandReferenceReason::Missing, &[7, 8], &[])]
    );
    // The cached model from the first request still serves the default.
    assert!(matches!(
        solved(r#"{"formulation":"acpf"}"#),
        Ok(SolveOutcome::Solved(_))
    ));
}

#[test]
fn a_typed_instance_states_its_references_in_its_specifications() {
    // The network's reference, bus 1, lost its generator. The instance states
    // bus 1 as its reference anyway, which its equations hold without one.
    let mut network = parse_matpower(CASE3).unwrap();
    network.generators_mut()[0].in_service = false;
    let mut specifications = AcPfInstance::from_network(network.clone())
        .unwrap()
        .specifications()
        .to_vec();
    specifications[0] = AcBusSpecification::Reference { vm: 1.0, va: 0.0 };
    let instance = AcPfInstance::new(network.clone(), specifications.clone()).unwrap();
    let mut request = ControlledRequest::from(SolveRequest {
        formulation: Problem::AcPf,
        ..Default::default()
    });
    request.ac_options = Some(AcPfOptions {
        reference_policy: AcPfReferencePolicy::Stated,
        ..Default::default()
    });
    let output = solve_ac_pf_with_settings(&instance, &request).unwrap();
    assert_eq!(output.reference_policy, Some(AcPfReferencePolicy::Stated));
    assert!(output.response.diagnostics.is_empty());

    // A second reference specification in the same island is refused.
    specifications[2] = AcBusSpecification::Reference { vm: 1.0, va: 0.0 };
    let instance = AcPfInstance::new(network, specifications).unwrap();
    let error = solve_ac_pf_with_settings(&instance, &request).unwrap_err();
    assert_eq!(
        refused(&error),
        [violation(
            IslandReferenceReason::Several,
            &[1, 2, 3],
            &[1, 3]
        )]
    );
}

#[test]
fn a_study_follows_the_policy_in_its_settings() {
    let mut network = three_islands();
    network.buses_mut()[6].kind = BusType::Pv;
    let mut settings = SettingsRequest::new(Calculation::AcPf);
    assert!(Study::new_with_settings(&module(&network), &settings).is_ok());
    settings
        .overrides
        .insert("reference_policy".into(), json!("stated"));
    let Err(message) = Study::new_with_settings(&module(&network), &settings) else {
        panic!("the stated policy accepted an island with no reference");
    };
    assert_eq!(
        ErrorCode::from_message(&message),
        Some(ErrorCode::IslandReference)
    );
    assert!(Study::new_with_settings(&module(&three_islands()), &settings).is_ok());
}
