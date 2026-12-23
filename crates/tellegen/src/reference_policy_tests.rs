//! The AC power flow's reference policies (`designate` and `stated`) on small
//! islanded fixtures, through the module, prepared module, typed instance and
//! Study entry points.

use super::*;
use crate::model::{parse_matpower, CASE3};
use crate::settings::{Calculation, SettingsRequest};
use crate::{IslandReferenceReason as Why, IslandReferenceViolation, Study};
use powerio::{AcBusSpecification, BusId, BusType, PioModule, PioValue};
use serde_json::json;

/// Three islands, each stating one reference bus that hosts its generator:
/// bus 1 at 0 degrees, bus 6 at 10 degrees and bus 7 at -5 degrees.
const THREE_ISLANDS: &str = include_str!("../tests/data/three_islands.m");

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
    bus_value(&output.response.va, bus).to_degrees()
}

fn bus_value(values: &Option<Vec<BusScalar>>, bus: usize) -> f64 {
    values
        .iter()
        .flatten()
        .find(|v| v.bus == bus)
        .unwrap()
        .value
}

fn violation(reason: Why, island: &[usize], buses: &[usize]) -> IslandReferenceViolation {
    IslandReferenceViolation {
        reason,
        island: island.to_vec(),
        buses: buses.to_vec(),
    }
}

fn says(error: &EngineError, text: &str) {
    assert!(error.message.contains(text), "{}", error.message);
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

/// [`THREE_ISLANDS`] with bus 5 a second reference of bus 6's island, at
/// 1.03 pu and 8 degrees, hosting a generator of its own. Bus 6 states 1.01 pu
/// and 10 degrees.
fn second_reference() -> BalancedNetwork {
    let mut network = three_islands();
    let bus = &mut network.buses_mut()[4];
    (bus.kind, bus.vm, bus.va) = (BusType::Ref, 1.03, 8.0);
    let mut generator = network.generators()[1].clone();
    (generator.bus, generator.vg, generator.uid) = (BusId(5), 1.03, None);
    network.generators_mut().push(generator);
    network
}

/// The branches of [`THREE_ISLANDS`], by id, as (from, to) buses.
const BRANCHES: [(usize, usize); 7] = [(1, 2), (1, 3), (2, 3), (4, 5), (4, 6), (5, 6), (7, 8)];

/// Check that the solved flows close the power balance at every bus of
/// [`THREE_ISLANDS`]: what leaves a bus over its branches is its dispatched
/// generation less its load, in MW and MVAr.
fn assert_balanced(network: &BalancedNetwork, output: &SolveOutput) {
    let response = &output.response;
    let mw = network.base_mva() / network.per_unit_base();
    for bus in 1..=8 {
        let (mut p, mut q) = (0.0, 0.0);
        for flow in response.flows.iter().flatten() {
            let (from, to) = BRANCHES[flow.branch - 1];
            if from == bus {
                p += flow.pf;
                q += flow.qf.unwrap();
            } else if to == bus {
                p += flow.pt.unwrap();
                q += flow.qt.unwrap();
            }
        }
        let (mut net_p, mut net_q) = (0.0, 0.0);
        for unit in response.dispatch.iter().flatten() {
            if unit.bus == Some(bus) {
                net_p += unit.pg;
                net_q += unit.qg.unwrap();
            }
        }
        for load in network
            .loads()
            .iter()
            .filter(|l| l.in_service && l.bus.0 == bus)
        {
            net_p -= load.p * mw;
            net_q -= load.q * mw;
        }
        assert!(
            (p - net_p).abs() < 1e-5,
            "bus {bus}: {p} MW leaves, {net_p} MW net"
        );
        assert!(
            (q - net_q).abs() < 1e-5,
            "bus {bus}: {q} MVAr leaves, {net_q} MVAr net"
        );
    }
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
        [violation(Why::OutOfService, &[1, 2, 3], &[1])]
    );
    says(&error, "reference bus(es) 1 that are out of service");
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
    assert_eq!(refused(&error), [violation(Why::Missing, &[7, 8], &[])]);
    says(
        &error,
        "the island of 2 buses (7, 8) states no reference bus",
    );
}

#[test]
fn several_references_in_one_island_each_hold_their_stated_voltage_when_stated() {
    let network = second_reference();
    // `designate` keeps bus 5 as the island's slack and holds bus 6 as PV.
    let designated = solve(&network, DESIGNATE).unwrap();
    assert_eq!(
        reference_findings(&designated),
        [("island_extra_reference", &[6][..])]
    );
    assert!((angle_degrees(&designated, 5) - 8.0).abs() < 1e-9);
    assert!((angle_degrees(&designated, 6) - 10.0).abs() > 1e-3);
    assert_balanced(&network, &designated);

    // `stated` holds both at their stated magnitude and angle, and each
    // absorbs the balance at its own bus.
    let stated = solve(&network, STATED).unwrap();
    assert_eq!(stated.reference_policy, Some(AcPfReferencePolicy::Stated));
    assert!(
        stated.response.diagnostics.is_empty(),
        "{:?}",
        stated.response.diagnostics
    );
    for (bus, degrees, vm) in [
        (1, 0.0, 1.02),
        (5, 8.0, 1.03),
        (6, 10.0, 1.01),
        (7, -5.0, 1.0),
    ] {
        assert!(
            (angle_degrees(&stated, bus) - degrees).abs() < 1e-9,
            "bus {bus}"
        );
        assert!((bus_value(&stated.response.vm, bus) - vm).abs() < 1e-9);
    }
    assert_balanced(&network, &stated);
    // The island's load of 40 MW, plus losses, is shared by the two references.
    let dispatch = stated.response.dispatch.as_ref().unwrap();
    let (at_6, at_5) = (dispatch[1].pg, dispatch[3].pg);
    assert!(at_5.abs() > 1.0 && at_6.abs() > 1.0, "{at_5} {at_6}");
    assert!(at_5 + at_6 > 40.0 && at_5 + at_6 < 41.0, "{at_5} {at_6}");
}

#[test]
fn an_island_made_only_of_references_is_refused_when_stated() {
    // Bus 7's island loses its line to bus 8: a one-bus island whose only bus
    // is a reference hosting a generator. Bus 8 is left unsupplied.
    let mut network = three_islands();
    network.branches_mut()[6].in_service = false;
    let designated = solve(&network, DESIGNATE).unwrap();
    assert!(reference_findings(&designated).is_empty());
    assert_eq!(angle_degrees(&designated, 7), -5.0);
    let error = solve(&network, STATED).unwrap_err();
    assert_eq!(refused(&error), [violation(Why::AllReference, &[7], &[7])]);
    says(
        &error,
        "the island of bus 7 states every one of its buses as a reference",
    );

    // Bus 8 becomes a second reference of bus 7's island, with a generator
    // of its own: a two-bus island of two references.
    let mut network = three_islands();
    let bus = &mut network.buses_mut()[7];
    (bus.kind, bus.va) = (BusType::Ref, -3.0);
    let mut generator = network.generators()[2].clone();
    (generator.bus, generator.uid) = (BusId(8), None);
    network.generators_mut().push(generator);
    let designated = solve(&network, DESIGNATE).unwrap();
    assert_eq!(
        reference_findings(&designated),
        [("island_extra_reference", &[8][..])]
    );
    let error = solve(&network, STATED).unwrap_err();
    assert_eq!(
        refused(&error),
        [violation(Why::AllReference, &[7, 8], &[7, 8])]
    );
    assert_eq!(
        serde_json::to_value(&error.island_references[0]).unwrap()["reason"],
        "all_reference"
    );
}

#[test]
fn every_failing_island_is_named_in_order() {
    // Bus 3 states a second reference with no generator, and bus 7's island
    // states none.
    let mut network = three_islands();
    network.buses_mut()[2].kind = BusType::Ref;
    network.buses_mut()[6].kind = BusType::Pv;
    // `designate` sets the generator-less reference aside, and says so.
    let designated = solve(&network, DESIGNATE).unwrap();
    assert_eq!(
        reference_findings(&designated),
        [
            ("island_reference_designated", &[7][..]),
            ("island_reference_demoted", &[3][..]),
        ]
    );
    let error = solve(&network, STATED).unwrap_err();
    assert_eq!(
        refused(&error),
        [
            violation(Why::OutOfService, &[1, 2, 3], &[3]),
            violation(Why::Missing, &[7, 8], &[]),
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
        [violation(Why::OutOfService, &[7, 8], &[7])]
    );
    // An unsupplied island that states no reference needs none.
    network.buses_mut()[6].kind = BusType::Pq;
    assert!(solve(&network, STATED).is_ok());
}

#[test]
fn the_error_and_the_option_have_stable_wire_names() {
    let mut network = three_islands();
    network.buses_mut()[6].kind = BusType::Pv;
    let error = solve(&network, STATED).unwrap_err();
    let value = serde_json::to_value(&error).unwrap();
    assert_eq!(value["code"], "island_reference");
    assert_eq!(
        value["island_references"],
        json!([{"reason": "none", "island": [7, 8], "buses": []}])
    );
    assert_eq!(
        ErrorCode::from_message(&error.message),
        Some(ErrorCode::IslandReference)
    );
    for (reason, name) in [
        (Why::Missing, "none"),
        (Why::AllReference, "all_reference"),
        (Why::OutOfService, "out_of_service"),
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
    assert_eq!(refused(&error), [violation(Why::Missing, &[7, 8], &[])]);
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

    // A second reference specification in the island holds its own angle.
    specifications[2] = AcBusSpecification::Reference { vm: 1.0, va: 3.0 };
    let instance = AcPfInstance::new(network, specifications).unwrap();
    let output = solve_ac_pf_with_settings(&instance, &request).unwrap();
    assert!(output.response.diagnostics.is_empty());
    assert!((angle_degrees(&output, 1) - 0.0).abs() < 1e-9);
    assert!((angle_degrees(&output, 3) - 3.0).abs() < 1e-9);
    request.ac_options = None;
    let designated = solve_ac_pf_with_settings(&instance, &request).unwrap();
    assert_eq!(
        reference_findings(&designated),
        [("island_extra_reference", &[3][..])]
    );

    // Bus 7 is typed PV, but the instance states it as the island's reference:
    // nothing is designated under either policy.
    let mut network = three_islands();
    network.buses_mut()[6].kind = BusType::Pv;
    let mut specifications = AcPfInstance::from_network(network.clone())
        .unwrap()
        .specifications()
        .to_vec();
    specifications[6] = AcBusSpecification::Reference { vm: 1.0, va: -5.0 };
    let instance = AcPfInstance::new(network, specifications).unwrap();
    for policy in [AcPfReferencePolicy::Designate, AcPfReferencePolicy::Stated] {
        request.ac_options = Some(AcPfOptions {
            reference_policy: policy,
            ..Default::default()
        });
        let output = solve_ac_pf_with_settings(&instance, &request).unwrap();
        assert!(reference_findings(&output).is_empty(), "{policy:?}");
        assert!((angle_degrees(&output, 7) + 5.0).abs() < 1e-9);
    }
}

#[test]
fn a_study_follows_the_policy_in_its_settings() {
    let mut network = three_islands();
    network.buses_mut()[6].kind = BusType::Pv;
    let mut settings = SettingsRequest::new(Calculation::AcPf);
    let study = Study::new_with_settings(&module(&network), &settings).unwrap();
    let policy = study.solution_output().reference_policy;
    assert_eq!(policy, Some(AcPfReferencePolicy::Designate));
    settings
        .overrides
        .insert("reference_policy".into(), json!("stated"));
    let Err(error) = Study::try_new_with_settings(&module(&network), &settings) else {
        panic!("the stated policy accepted an island with no reference");
    };
    let missing = violation(Why::Missing, &[7, 8], &[]);
    assert_eq!(refused(&error), [missing]);
    let study = Study::new_with_settings(&module(&three_islands()), &settings).unwrap();
    let policy = study.solution_output().reference_policy;
    assert_eq!(policy, Some(AcPfReferencePolicy::Stated));
    // AC load service designates references, so it refuses the stated policy.
    let request = r#"{"formulation":"acpf","settings":{"reference_policy":"stated"}}"#;
    let policy = r#"{"mode":"minimum_unserved"}"#;
    let error =
        crate::load_service::optimize_json(&module(&three_islands()), request, policy).unwrap_err();
    assert_eq!(error.code, ErrorCode::Unsupported, "{}", error.message);
}

#[test]
fn a_typed_instance_reports_no_demotion_of_a_bus_it_specifies() {
    // Buses 2 and 3 are typed references with no generator. The instance
    // restates bus 2 as a reference, an external source with no generator,
    // and bus 3 as a PQ bus.
    let mut network = three_islands();
    network.buses_mut()[1].kind = BusType::Ref;
    network.buses_mut()[2].kind = BusType::Ref;
    let mut specifications = AcPfInstance::from_network(network.clone())
        .unwrap()
        .specifications()
        .to_vec();
    specifications[1] = AcBusSpecification::Reference { vm: 1.0, va: 2.0 };
    specifications[2] = AcBusSpecification::Pq { p: -0.2, q: -0.05 };
    let instance = AcPfInstance::new(network, specifications).unwrap();
    let mut request = ControlledRequest::from(SolveRequest {
        formulation: Problem::AcPf,
        ..Default::default()
    });
    let designated = solve_ac_pf_with_settings(&instance, &request).unwrap();
    assert_eq!(
        reference_findings(&designated),
        [("island_extra_reference", &[2][..])]
    );
    // The generator rule is a network's: `stated` holds bus 2 at its angle.
    request.ac_options = Some(AcPfOptions {
        reference_policy: AcPfReferencePolicy::Stated,
        ..Default::default()
    });
    let stated = solve_ac_pf_with_settings(&instance, &request).unwrap();
    assert!(reference_findings(&stated).is_empty());
    assert!((angle_degrees(&stated, 2) - 2.0).abs() < 1e-9);
    let dispatch = stated.response.dispatch.as_ref().unwrap();
    assert!(dispatch.iter().all(|row| row.bus != Some(2)));
}

/// One island with references at bus 1 (0 degrees) and bus 4 (5 degrees), a PV
/// bus, an off-nominal tap and a phase shifter.
const TWO_REFERENCES_6BUS: &str = include_str!("../tests/data/two_references_6bus.m");

#[test]
fn the_stated_policy_matches_newtonpf_with_two_references_in_an_island() {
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
    let output = solve(&network, STATED).unwrap();
    assert!(output.response.diagnostics.is_empty());
    for (bus, vm, va) in expected {
        assert!(
            (bus_value(&output.response.vm, bus) - vm).abs() < 1e-8,
            "bus {bus}"
        );
        assert!((angle_degrees(&output, bus) - va).abs() < 1e-6, "bus {bus}");
    }
    // Each reference absorbs its own mismatch; the PV bus keeps its 30 MW.
    let dispatch = output.response.dispatch.as_ref().unwrap();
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
