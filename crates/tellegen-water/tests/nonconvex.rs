//! NC and NCD on POUNCE reach the content model's state: with every control
//! fixed the hydraulic equations have one solution, which the convex and
//! the nonconvex formulations must agree on.

use powerio_water::hydraulics::{HydraulicSnapshot, ResistanceOptions};
use powerio_water::inp::read_inp;
use tellegen_water::{
    solve_water_flow, solve_water_flow_nlp, NlpFormulation, WaterFlowError, WaterFlowOptions,
    WaterNlpOptions,
};

fn fixture(name: &str) -> String {
    let path = format!("{}/{name}", powerio_water::test_data_dir().display());
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn snapshot(text: &str, time: u64) -> HydraulicSnapshot {
    let net = read_inp(text).unwrap().network;
    HydraulicSnapshot::build(&net, time, ResistanceOptions::default()).unwrap()
}

fn agree(label: &str, snap: &HydraulicSnapshot, formulation: NlpFormulation) {
    let content = solve_water_flow(snap, WaterFlowOptions::default()).unwrap();
    let nlp = solve_water_flow_nlp(snap, formulation, WaterNlpOptions::default())
        .unwrap_or_else(|e| panic!("{label} {formulation:?}: {e}"));
    eprintln!(
        "{label} {formulation:?}: {} iterations, stage {:?}, {} pairs, max product {:.1e}, {:?}",
        nlp.iterations, nlp.stage, nlp.pairs, nlp.max_abs_product, nlp.residuals
    );
    let r = &nlp.residuals;
    // 1e-6 m: the two-loop network's pipe 8 (r = 7.6e7, 0.16 L/s across
    // 6.7 m) turns a 3e-12 m³/s flow difference, far inside the per-unit
    // tolerance, into 2.6e-7 m of head under NCD.
    assert!(r.max_head_residual < 1e-6, "{label} {formulation:?}: {r:?}");
    assert!(
        r.max_balance_residual < 1e-9,
        "{label} {formulation:?}: {r:?}"
    );
    assert!(
        r.max_emitter_residual < 1e-7,
        "{label} {formulation:?}: {r:?}"
    );
    for (i, (a, b)) in nlp.heads.iter().zip(&content.heads).enumerate() {
        assert!(
            (a - b).abs() < 1e-6,
            "{label} {formulation:?}: node {} head {a} vs content {b}",
            snap.nodes[i].id
        );
    }
    let q_scale: f64 = snap.nodes.iter().map(|n| n.demand.abs()).sum();
    // Near zero flow Hazen and Williams leave a flow poorly determined by
    // the heads (the feature tour's P31 sits there): 1e-6 m³/s, 1 mL/s, is
    // the floor, as in the GGA comparisons.
    let q_tol = (1e-6 * q_scale).max(1e-6);
    for (i, (a, b)) in nlp.flows.iter().zip(&content.flows).enumerate() {
        assert!(
            (a - b).abs() < q_tol,
            "{label} {formulation:?}: link {} flow {a} vs content {b}",
            snap.links[i].id
        );
    }
}

#[test]
fn two_loop_nc_and_ncd_match_the_content_model() {
    let snap = snapshot(&fixture("two_loop.inp"), 0);
    agree("two_loop", &snap, NlpFormulation::Nc);
    agree("two_loop", &snap, NlpFormulation::Ncd);
}

/// The check valve, the pump on its pattern, and the emitter are
/// complementarity pairs in both formulations.
#[test]
fn feature_tour_nc_and_ncd_match_the_content_model() {
    let text = fixture("feature_tour.inp").replace(" V2    Open", " V2    Open\n V1    Open");
    for time in [0, 7_200, 14_400] {
        let snap = snapshot(&text, time);
        let label = format!("feature_tour t={time}");
        agree(&label, &snap, NlpFormulation::Nc);
        agree(&label, &snap, NlpFormulation::Ncd);
    }
}

/// The content model refuses active control valves; NC and NCD state them
/// as complementarity (see `control_valves.rs`).
#[test]
fn only_the_content_model_refuses_active_control_valves() {
    let snap = snapshot(&fixture("feature_tour.inp"), 0);
    assert_eq!(
        solve_water_flow(&snap, WaterFlowOptions::default()).unwrap_err(),
        WaterFlowError::ControlValves(vec!["V1".into()])
    );
    assert!(solve_water_flow_nlp(&snap, NlpFormulation::Nc, WaterNlpOptions::default()).is_ok());
}

/// One-sided links that sit idle at the answer: a check valve facing a
/// reverse gradient and a pump facing more lift than its shutoff head, both
/// towards a reservoir above the network. Each pair is then biactive or
/// has the flow side at zero, which the head-loss equalities of NC alone
/// cannot express.
#[test]
fn idle_check_valve_and_pump_match_the_content_model() {
    let text = fixture("two_loop.inp")
        .replace("1     210\n", "1     210\nR2    250\n")
        .replace(
            "8    7     5     1000   25.4   130       0         Open\n",
            "8    7     5     1000   25.4   130       0         Open\n\
             9    6     R2    500    200    130       0         CV\n\n\
             [PUMPS]\nPU   6     R2    HEAD C1\n\n\
             [CURVES]\nC1   200   30\n",
        );
    let snap = snapshot(&text, 0);
    let content = solve_water_flow(&snap, WaterFlowOptions::default()).unwrap();
    for id in ["9", "PU"] {
        let l = snap.links.iter().position(|l| l.id == id).unwrap();
        assert!(
            content.flows[l].abs() < 1e-9,
            "{id} carries {}",
            content.flows[l]
        );
    }
    agree("two_loop idle", &snap, NlpFormulation::Nc);
    agree("two_loop idle", &snap, NlpFormulation::Ncd);
}
