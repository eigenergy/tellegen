//! The content model on the PowerIO water fixtures, judged by the
//! independent residual check.

use powerio_water::hydraulics::{HydraulicSnapshot, NodeKind, ResistanceOptions};
use powerio_water::inp::read_inp;
use tellegen_water::{solve_water_flow, WaterFlowError, WaterFlowOptions};

fn fixture(name: &str) -> String {
    let path = format!("{}/{name}", powerio_water::test_data_dir().display());
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn snapshot(text: &str, time: u64) -> HydraulicSnapshot {
    let net = read_inp(text).unwrap().network;
    HydraulicSnapshot::build(&net, time, ResistanceOptions::default()).unwrap()
}

#[test]
fn two_loop_satisfies_every_law() {
    let snap = snapshot(&fixture("two_loop.inp"), 0);
    let sol = solve_water_flow(&snap, WaterFlowOptions::default()).unwrap();
    let r = &sol.residuals;
    assert!(sol.newton_iterations.is_some(), "polishing was refused");
    assert!(r.max_head_residual < 1e-9, "{r:?}");
    assert!(r.max_balance_residual < 1e-12, "{r:?}");
    eprintln!(
        "IPM iterations {}, Newton iterations {:?}, residuals {r:?}",
        sol.iterations, sol.newton_iterations
    );

    // The reservoir supplies the total demand through pipe 1.
    let total: f64 = snap.nodes.iter().map(|n| n.demand).sum();
    assert!((sol.flows[0] - total).abs() < 1e-9);
    // Heads fall from the reservoir along the main.
    let res = snap
        .nodes
        .iter()
        .position(|n| n.kind == NodeKind::Reservoir)
        .unwrap();
    assert_eq!(sol.heads[res], 210.0);
    assert!(sol.heads[0] < 210.0);
    for (n, h) in snap.nodes.iter().zip(&sol.heads) {
        eprintln!(
            "node {:>3}  head {h:10.4} m  pressure {:9.4} m",
            n.id,
            h - n.elevation
        );
    }
    for (l, q) in snap.links.iter().zip(&sol.flows) {
        eprintln!("pipe {:>3}  flow {:10.4} m³/h", l.id, q * 3600.0);
    }
}

/// The feature tour with its PRV fixed open, at three times of day: a pump
/// on a pattern, a closed pipe, a check valve, a throttle valve, an emitter,
/// and a tank.
#[test]
fn feature_tour_with_fixed_controls_satisfies_every_law() {
    let text = fixture("feature_tour.inp").replace(" V2    Open", " V2    Open\n V1    Open");
    for time in [0, 7_200, 14_400] {
        let snap = snapshot(&text, time);
        let sol = solve_water_flow(&snap, WaterFlowOptions::default()).unwrap();
        let r = &sol.residuals;
        assert!(
            sol.newton_iterations.is_some(),
            "t={time}: polishing was refused"
        );
        assert!(r.max_head_residual < 1e-9, "t={time}: {r:?}");
        assert!(r.max_balance_residual < 1e-12, "t={time}: {r:?}");
        assert!(r.max_emitter_residual < 1e-12, "t={time}: {r:?}");
        eprintln!(
            "t={time}: IPM {} + Newton {:?}; pump flow {:.3} gpm; residuals {r:?}",
            sol.iterations,
            sol.newton_iterations,
            sol.flows[snap.links.iter().position(|l| l.id == "PU9").unwrap()]
                / powerio_water::model::FlowUnits::Gpm.to_m3_per_s()
        );
    }
}

#[test]
fn active_control_valves_and_isolated_junctions_are_refused() {
    let snap = snapshot(&fixture("feature_tour.inp"), 0);
    assert_eq!(
        solve_water_flow(&snap, WaterFlowOptions::default()).unwrap_err(),
        WaterFlowError::ControlValves(vec!["V1".into()])
    );
    let isolated = fixture("two_loop.inp").replace("[STATUS]", "").replace(
        "[OPTIONS]",
        "[STATUS]\n4 Closed\n5 Closed\n7 Closed\n8 Closed\n2 Closed\n\n[OPTIONS]",
    );
    let snap = snapshot(&isolated, 0);
    let WaterFlowError::Unanchored(ids) =
        solve_water_flow(&snap, WaterFlowOptions::default()).unwrap_err()
    else {
        panic!("expected unanchored junctions")
    };
    // Pipe 3 keeps junction 4 on the main.
    assert_eq!(ids, ["3", "5", "6", "7"]);
}

/// Heads agree with an independent nodal Newton solve (its own reader, the
/// head-based formulation, Julia standard library), whose output is
/// committed in `validation/two_loop_heads.txt`. Regenerate it with
/// `julia validation/nodal_reference.jl <two_loop.inp>`.
#[test]
fn two_loop_heads_match_the_independent_nodal_reference() {
    let reference = std::fs::read_to_string(format!(
        "{}/validation/two_loop_heads.txt",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let snap = snapshot(&fixture("two_loop.inp"), 0);
    let sol = solve_water_flow(&snap, WaterFlowOptions::default()).unwrap();
    let mut compared = 0;
    for line in reference.lines().filter(|l| !l.starts_with('#')) {
        let (id, head) = line.split_once(' ').unwrap();
        let expected: f64 = head.parse().unwrap();
        let i = snap.nodes.iter().position(|n| n.id == id).unwrap();
        assert!(
            (sol.heads[i] - expected).abs() < 1e-9,
            "node {id}: content model {} vs nodal {expected}",
            sol.heads[i]
        );
        compared += 1;
    }
    assert_eq!(compared, 6);
}
