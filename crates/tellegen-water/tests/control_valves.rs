//! Active control valves in NC, NCD, and GGA: each type in each EPANET state,
//! on the two-loop network with its main 2→4 replaced by the valve and a
//! second reservoir feeding junction 3, so set points can move the flow.
//!
//! Settings are placed relative to the valve's fully open state (solved by
//! the content model with the valve's status fixed open), so each case
//! knows which state it must land in. The independent residual check
//! accepts a valve only if some EPANET state's conditions all hold.

use powerio_water::hydraulics::{HydraulicSnapshot, ResistanceOptions};
use powerio_water::inp::read_inp;
use tellegen_water::{
    solve_gga, solve_water_flow, solve_water_flow_nlp, GgaOptions, NlpFormulation,
    WaterFlowOptions, WaterNlpOptions, WaterNlpSolution,
};

fn fixture(name: &str) -> String {
    let path = format!("{}/{name}", powerio_water::test_data_dir().display());
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// The network with valve `V` described by `valve` (`from to type setting`)
/// in place of pipe 3, and an optional `[STATUS]` line.
fn network(valve: &str, status: &str) -> HydraulicSnapshot {
    let (from, rest) = valve.split_once(' ').unwrap();
    let (to, rest) = rest.split_once(' ').unwrap();
    let (kind, setting) = rest.split_once(' ').unwrap();
    let text = fixture("two_loop.inp")
        .replace("1     210\n", "1     210\nR2    215\n")
        .replace(
            "3    2     4     1000   406.4  130       0         Open\n",
            "9    R2    3     1000   254.0  130       0         Open\n",
        )
        .replace(
            "[OPTIONS]",
            &format!(
                "[VALVES]\nV  {from}  {to}  406.4  {kind}  {setting}  0.5\n\n\
                 [STATUS]\n{status}\n\n[OPTIONS]"
            ),
        );
    let net = read_inp(&text).unwrap().network;
    HydraulicSnapshot::build(&net, 0, ResistanceOptions::default()).unwrap()
}

fn index(snap: &HydraulicSnapshot, id: &str) -> usize {
    snap.nodes.iter().position(|n| n.id == id).unwrap()
}

/// Heads at 2 and 4 and the valve flow with the valve fully open.
fn open_state() -> (f64, f64, f64) {
    let snap = network("2 4 FCV 0", "V Open");
    let sol = solve_water_flow(&snap, WaterFlowOptions::default()).unwrap();
    let v = snap.links.iter().position(|l| l.id == "V").unwrap();
    let state = (
        sol.heads[index(&snap, "2")],
        sol.heads[index(&snap, "4")],
        sol.flows[v],
    );
    assert!(state.2 > 0.0 && state.0 > state.1, "{state:?}");
    state
}

/// Solve with NC, NCD, and GGA; all must satisfy every law and agree.
fn solve(snap: &HydraulicSnapshot, label: &str) -> WaterNlpSolution {
    let nc = solve_water_flow_nlp(snap, NlpFormulation::Nc, WaterNlpOptions::default())
        .unwrap_or_else(|e| panic!("{label} NC: {e}"));
    let ncd = solve_water_flow_nlp(snap, NlpFormulation::Ncd, WaterNlpOptions::default())
        .unwrap_or_else(|e| panic!("{label} NCD: {e}"));
    for s in [&nc, &ncd] {
        eprintln!(
            "{label} {:?}: {} iterations, stage {:?}, {} pairs, {:?}",
            s.formulation, s.iterations, s.stage, s.pairs, s.residuals
        );
        assert!(
            s.residuals.max_head_residual < 1e-7,
            "{label}: {:?}",
            s.residuals
        );
        assert!(
            s.residuals.max_balance_residual < 1e-9,
            "{label}: {:?}",
            s.residuals
        );
    }
    for (a, b) in nc.heads.iter().zip(&ncd.heads) {
        assert!((a - b).abs() < 1e-6, "{label}: NC {a} vs NCD {b}");
    }
    let gga =
        solve_gga(snap, GgaOptions::default(), None).unwrap_or_else(|e| panic!("{label} GGA: {e}"));
    eprintln!(
        "{label} GGA: {} iterations, {} status changes, {:?}",
        gga.iterations, gga.status_changes, gga.residuals
    );
    assert!(
        gga.residuals.max_head_residual < 1e-6,
        "{label} GGA: {:?}",
        gga.residuals
    );
    assert!(
        gga.residuals.max_balance_residual < 1e-7,
        "{label} GGA: {:?}",
        gga.residuals
    );
    assert!(
        gga.disconnected.is_empty(),
        "{label} GGA: {:?}",
        gga.disconnected
    );
    for (a, b) in nc.heads.iter().zip(&gga.heads) {
        assert!((a - b).abs() < 1e-6, "{label}: NC {a} vs GGA {b}");
    }
    // Near zero flow Hazen and Williams leave a flow poorly determined
    // by the heads (the feature tour's P31); 1e-6 m³/s is 1 mL/s.
    for (a, b) in nc.flows.iter().zip(&gga.flows) {
        assert!((a - b).abs() < 1e-6, "{label}: NC flow {a} vs GGA {b}");
    }
    nc
}

fn valve_flow(snap: &HydraulicSnapshot, sol: &WaterNlpSolution) -> f64 {
    sol.flows[snap.links.iter().position(|l| l.id == "V").unwrap()]
}

const Z2: f64 = 150.0;
const Z4: f64 = 155.0;
const CMH: f64 = 1.0 / 3600.0;

#[test]
fn pressure_reducing_valve_in_each_state() {
    let (_, h4, _) = open_state();
    // Active: the set point is below the open-state downstream head.
    let p = h4 - Z4 - 3.0;
    let snap = network(&format!("2 4 PRV {p}"), "");
    let sol = solve(&snap, "PRV active");
    assert!((sol.heads[index(&snap, "4")] - (Z4 + p)).abs() < 1e-6);
    assert!(valve_flow(&snap, &sol) > 1e-6);
    // Open: the set point is above it.
    let p = h4 - Z4 + 3.0;
    let snap = network(&format!("2 4 PRV {p}"), "");
    let sol = solve(&snap, "PRV open");
    assert!((sol.heads[index(&snap, "4")] - h4).abs() < 1e-6);
    // Closed: installed against the gradient.
    let snap = network(&format!("4 2 PRV {}", h4 - Z2), "");
    let sol = solve(&snap, "PRV closed");
    assert!(valve_flow(&snap, &sol).abs() < 1e-8);
}

#[test]
fn pressure_sustaining_valve_in_each_state() {
    let (h2, _, _) = open_state();
    // Active: the set point is above the open-state upstream head.
    let p = h2 - Z2 + 1.0;
    let snap = network(&format!("2 4 PSV {p}"), "");
    let sol = solve(&snap, "PSV active");
    assert!((sol.heads[index(&snap, "2")] - (Z2 + p)).abs() < 1e-6);
    assert!(valve_flow(&snap, &sol) > 1e-6);
    // Open: below it.
    let snap = network(&format!("2 4 PSV {}", h2 - Z2 - 1.0), "");
    let sol = solve(&snap, "PSV open");
    assert!((sol.heads[index(&snap, "2")] - h2).abs() < 1e-6);
    // Closed: installed against the gradient.
    let snap = network(&format!("4 2 PSV {}", h2 - Z4), "");
    let sol = solve(&snap, "PSV closed");
    assert!(valve_flow(&snap, &sol).abs() < 1e-8);
}

#[test]
fn flow_control_valve_in_each_state() {
    let (_, _, q) = open_state();
    // Active: half the open-state flow.
    let snap = network(&format!("2 4 FCV {}", 0.5 * q / CMH), "");
    let sol = solve(&snap, "FCV active");
    assert!((valve_flow(&snap, &sol) - 0.5 * q).abs() < 1e-9);
    // Open: twice it.
    let snap = network(&format!("2 4 FCV {}", 2.0 * q / CMH), "");
    let sol = solve(&snap, "FCV open");
    assert!((valve_flow(&snap, &sol) - q).abs() < 1e-9);
    // Reversed: installed against the gradient, EPANET passes the flow
    // backwards as an open valve; 0.18692 m³/s is EPANET's flow for this
    // network.
    let snap = network(&format!("4 2 FCV {}", q / CMH), "");
    let sol = solve(&snap, "FCV reversed");
    assert!((valve_flow(&snap, &sol) + 0.186_92).abs() < 1e-5);
}

#[test]
fn pressure_breaker_valve_holds_the_larger_drop() {
    let (h2, h4, _) = open_state();
    // The setting exceeds the open-valve loss: the drop is the setting.
    let s = 2.0 * (h2 - h4);
    let snap = network(&format!("2 4 PBV {s}"), "");
    let sol = solve(&snap, "PBV active");
    let drop = sol.heads[index(&snap, "2")] - sol.heads[index(&snap, "4")];
    assert!((drop - s).abs() < 1e-6, "drop {drop} vs setting {s}");
    // A setting below it: the valve is open.
    let snap = network("2 4 PBV 0.001", "");
    let sol = solve(&snap, "PBV open");
    assert!((sol.heads[index(&snap, "4")] - h4).abs() < 1e-6);
}

/// The feature tour's PRV, left active as its file states, at three times.
#[test]
fn feature_tour_with_its_active_prv() {
    let text = fixture("feature_tour.inp");
    for time in [0, 7_200, 14_400] {
        let net = read_inp(&text).unwrap().network;
        let snap = HydraulicSnapshot::build(&net, time, ResistanceOptions::default()).unwrap();
        solve(&snap, &format!("feature_tour t={time}"));
    }
}
