//! The global gradient algorithm reaches the states of the content model
//! (no active control valves) and of NC (with them): the hydraulic
//! equations have one solution, which every solver here must agree on.

use powerio_water::hydraulics::{HydraulicSnapshot, ResistanceOptions};
use powerio_water::inp::read_inp;
use tellegen_water::{
    solve_gga, solve_water_flow, solve_water_flow_nlp, GgaOptions, GgaStart, NlpFormulation,
    WaterFlowOptions, WaterNlpOptions,
};

fn fixture(name: &str) -> String {
    let path = format!("{}/{name}", powerio_water::test_data_dir().display());
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn snapshot(text: &str, time: u64) -> HydraulicSnapshot {
    let net = read_inp(text).unwrap().network;
    HydraulicSnapshot::build(&net, time, ResistanceOptions::default()).unwrap()
}

/// GGA against `reference` heads: every law and balance holds, and heads
/// agree to 1e-6 m.
fn check(label: &str, snap: &HydraulicSnapshot, reference: &[f64]) {
    let g = solve_gga(snap, GgaOptions::default(), None).unwrap_or_else(|e| panic!("{label}: {e}"));
    eprintln!(
        "{label}: {} iterations, {} status changes, {:?}",
        g.iterations, g.status_changes, g.residuals
    );
    assert!(
        g.residuals.max_head_residual < 1e-6,
        "{label}: {:?}",
        g.residuals
    );
    // The rounding floor of a linear-region branch (see `gga`).
    assert!(
        g.residuals.max_balance_residual < 1e-7,
        "{label}: {:?}",
        g.residuals
    );
    assert!(
        g.residuals.max_emitter_residual < 1e-7,
        "{label}: {:?}",
        g.residuals
    );
    for (i, (a, b)) in g.heads.iter().zip(reference).enumerate() {
        assert!(
            (a - b).abs() < 1e-6,
            "{label}: node {} head {a} vs {b}",
            snap.nodes[i].id
        );
    }
}

fn against_content(label: &str, snap: &HydraulicSnapshot) {
    let content = solve_water_flow(snap, WaterFlowOptions::default())
        .unwrap_or_else(|e| panic!("{label} content: {e}"));
    check(label, snap, &content.heads);
}

fn against_nc(label: &str, snap: &HydraulicSnapshot) {
    let nc = solve_water_flow_nlp(snap, NlpFormulation::Nc, WaterNlpOptions::default())
        .unwrap_or_else(|e| panic!("{label} NC: {e}"));
    check(label, snap, &nc.heads);
}

#[test]
fn matches_the_content_model_on_the_example_networks() {
    for name in [
        "epanet-examples/Net1.inp",
        "epanet-examples/Net2.inp",
        "epanet-examples/Net3.inp",
    ] {
        let text = fixture(name);
        for time in [0, 6 * 3600, 12 * 3600] {
            against_content(&format!("{name} t={time}"), &snapshot(&text, time));
        }
    }
    against_content("two_loop", &snapshot(&fixture("two_loop.inp"), 0));
    against_content(
        "shamir",
        &snapshot(&fixture("watermodels/examples/shamir.inp"), 0),
    );
    against_content(
        "van_zyl",
        &snapshot(&fixture("watermodels/examples/van_zyl.inp"), 0),
    );
}

/// The check valve, the pump on its pattern, and the emitter: statuses
/// and the emitter branch.
#[test]
fn matches_the_content_model_with_check_valves_pumps_and_emitters() {
    let text = fixture("feature_tour.inp").replace(" V2    Open", " V2    Open\n V1    Open");
    for time in [0, 7_200, 14_400] {
        against_content(&format!("feature_tour t={time}"), &snapshot(&text, time));
    }
    // An idle check valve and a pump facing more than its shutoff head.
    let idle = fixture("two_loop.inp")
        .replace("1     210\n", "1     210\nR2    250\n")
        .replace(
            "8    7     5     1000   25.4   130       0         Open\n",
            "8    7     5     1000   25.4   130       0         Open\n\
             9    6     R2    500    200    130       0         CV\n\n\
             [PUMPS]\nPU   6     R2    HEAD C1\n\n\
             [CURVES]\nC1   200   30\n",
        );
    against_content("two_loop idle", &snapshot(&idle, 0));
}

/// Active control valves, which the content model refuses: against NC.
#[test]
#[cfg_attr(
    not(feature = "pounce"),
    ignore = "NC and NCD need the `pounce` feature"
)]
fn matches_nc_with_active_control_valves() {
    let text = fixture("feature_tour.inp");
    for time in [0, 7_200, 14_400] {
        against_nc(
            &format!("feature_tour PRV t={time}"),
            &snapshot(&text, time),
        );
    }
    against_nc(
        "prv",
        &snapshot(&fixture("watermodels/snapshot/prv-hw-lps.inp"), 0),
    );
}

/// A junction whose only link is a PRV leading away from it cannot be
/// supplied (utility models contain such islands): GGA reports it
/// disconnected, gives it its elevation as head, and solves the rest
/// exactly.
#[test]
fn a_junction_behind_a_prv_is_reported_disconnected() {
    let text = "[JUNCTIONS]\n J1 10 5\n J2 20 1\n\n[RESERVOIRS]\n R 100\n\n\
                [PIPES]\n P1 R J1 1000 300 100 0 Open\n\n\
                [VALVES]\n V1 J2 J1 300 PRV 30 0\n\n\
                [OPTIONS]\n Units LPS\n Headloss H-W\n\n[END]\n";
    let snap = snapshot(text, 0);
    let g = solve_gga(&snap, GgaOptions::default(), None).unwrap();
    let j2 = snap.nodes.iter().position(|n| n.id == "J2").unwrap();
    assert_eq!(g.disconnected, [j2]);
    assert!((g.heads[j2] - 20.0).abs() < 1e-12);
    assert!(g.residuals.max_head_residual < 1e-6, "{:?}", g.residuals);
    // The only imbalance is J2's unmet demand, 1 L/s.
    assert!(
        (g.residuals.max_balance_residual - 1e-3).abs() < 1e-9,
        "{:?}",
        g.residuals
    );
}

/// Junctions that only closed links reach are an island GGA settles, as
/// EPANET solves such a network: the rest balances as if the island were
/// absent, and only island junctions with demand are reported disconnected.
/// The content model, which needs every head determined, still refuses.
#[test]
fn an_island_behind_closed_links_is_settled_not_refused() {
    let base = "[JUNCTIONS]\n J1 10 5\n J2 12 2\n{island_j}\n[RESERVOIRS]\n R 100\n\n\
                [PIPES]\n P1 R J1 1000 300 100 0 Open\n P2 J1 J2 800 200 100 0 Open\n{island_p}\n\
                [OPTIONS]\n Units LPS\n Headloss H-W\n\n[END]\n";
    let main = base.replace("{island_j}", "").replace("{island_p}", "");
    let with_island = base
        .replace("{island_j}", " I1 5 0\n I2 6 0\n I3 7 1\n")
        .replace(
            "{island_p}",
            " C1 J1 I1 500 150 100 0 Closed\n P3 I1 I2 300 150 100 0 Open\n\
             C2 J2 I3 500 150 100 0 Closed\n",
        );
    let alone = solve_gga(&snapshot(&main, 0), GgaOptions::default(), None).unwrap();
    let snap = snapshot(&with_island, 0);
    let g = solve_gga(&snap, GgaOptions::default(), None).unwrap();
    let at = |id: &str| snap.nodes.iter().position(|n| n.id == id).unwrap();
    // Only I3 has demand; I1 and I2 lose nothing.
    assert_eq!(g.disconnected, [at("I3")]);
    assert_eq!(g.undefined_heads, [at("I1"), at("I2"), at("I3")]);
    let main_snap = snapshot(&main, 0);
    for id in ["J1", "J2"] {
        let i = main_snap.nodes.iter().position(|n| n.id == id).unwrap();
        assert!((g.heads[at(id)] - alone.heads[i]).abs() < 1e-9, "{id}");
    }
    assert!(g.residuals.max_head_residual < 1e-6, "{:?}", g.residuals);
    assert!(matches!(
        solve_water_flow(&snap, WaterFlowOptions::default()),
        Err(tellegen_water::WaterFlowError::Unanchored(_))
    ));
}

/// The warm start carries statuses with the flows: re-solving a converged
/// state with an active PRV takes a step or two, not a restart.
#[test]
fn a_warm_start_resumes_from_the_converged_statuses() {
    let snap = snapshot(&fixture("feature_tour.inp"), 0);
    let cold = solve_gga(&snap, GgaOptions::default(), None).unwrap();
    let warm = solve_gga(&snap, GgaOptions::default(), Some(&cold.start)).unwrap();
    assert!(warm.iterations <= 3, "{} iterations", warm.iterations);
    assert_eq!(warm.status_changes, 0);
    for (i, (a, b)) in warm.heads.iter().zip(&cold.heads).enumerate() {
        assert!((a - b).abs() < 1e-6, "{}: {a} vs {b}", snap.nodes[i].id);
    }
}

/// EPANET's UNBALANCED CONTINUE: iterations that run out end in a state
/// flagged unbalanced, after the extra iterations with statuses frozen;
/// without it, GGA fails as before.
#[test]
fn unbalanced_continue_accepts_the_last_state() {
    let snap = snapshot(&fixture("epanet-examples/Net1.inp"), 0);
    let cut = GgaOptions {
        max_iterations: 1,
        ..GgaOptions::default()
    };
    assert!(solve_gga(&snap, cut, None).is_err());
    let g = solve_gga(
        &snap,
        GgaOptions {
            unbalanced_continue: Some(2),
            ..cut
        },
        None,
    )
    .unwrap();
    assert!(g.unbalanced);
    assert_eq!(g.iterations, 3);
    // Converging within the iterations is not unbalanced.
    let full = solve_gga(
        &snap,
        GgaOptions {
            unbalanced_continue: Some(2),
            ..GgaOptions::default()
        },
        None,
    )
    .unwrap();
    assert!(!full.unbalanced);
}

/// EPANET's custom (piecewise linear) pump curves: GGA solves them, the
/// independent check holds the pump to its curve, and the methods that do
/// not formulate them yet say so.
#[test]
fn custom_pump_curves() {
    let text = fixture("feature_tour.inp")
        .replace(" V2    Open", " V2    Open\n V1    Open")
        .replace(
            " C1   1500   250\n",
            " C1   0   300\n C1   1000   280\n C1   2000   220\n C1   3000   100\n",
        );
    let snap = snapshot(&text, 0);
    let g = solve_gga(&snap, GgaOptions::default(), None).unwrap();
    assert!(g.residuals.max_head_residual < 1e-6, "{:?}", g.residuals);
    assert!(g.residuals.max_balance_residual < 1e-7, "{:?}", g.residuals);
    let pu9 = snap.links.iter().position(|l| l.id == "PU9").unwrap();
    assert!(g.flows[pu9] > 0.0);
    let err = solve_water_flow(&snap, WaterFlowOptions::default()).unwrap_err();
    assert!(err.to_string().contains("custom"), "{err}");
}

/// EPANET's constant-power pumps: the rise times the flow is the pump's
/// constant, the flow stays forward, and a pump whose far side takes no
/// flow settles blocked rather than reversed.
#[test]
fn constant_power_pumps() {
    let text = fixture("epanet-examples/Net1.inp").replace("HEAD 1\t;", "POWER 50\t;");
    let snap = snapshot(&text, 0);
    let pump = snap.links.iter().position(|l| l.id == "9").unwrap();
    let powerio_water::hydraulics::LinkLaw::PumpPower { k } = snap.links[pump].law else {
        panic!("{:?}", snap.links[pump].law);
    };
    let g = solve_gga(&snap, GgaOptions::default(), None).unwrap();
    assert!(g.residuals.max_head_residual < 1e-6, "{:?}", g.residuals);
    assert!(g.residuals.max_balance_residual < 1e-7, "{:?}", g.residuals);
    let (from, to) = (snap.links[pump].from, snap.links[pump].to);
    let q = g.flows[pump];
    assert!(q > 0.0);
    assert!(((g.heads[to] - g.heads[from]) * q - k).abs() < 1e-6 * k);
    let err = solve_water_flow(&snap, WaterFlowOptions::default()).unwrap_err();
    assert!(err.to_string().contains("constant-power"), "{err}");

    // A dead end: nothing downstream takes water.
    let dead = "[JUNCTIONS]\n J 0 0\n J2 0 1\n[RESERVOIRS]\n R 10\n\
                [PIPES]\n P1 R J2 100 300 100\n P2 J2 J 100 300 100 0 Closed\n\
                [PUMPS]\n PU R J POWER 10\n[OPTIONS]\n Units LPS\n Headloss H-W\n[END]\n";
    let snap = snapshot(dead, 0);
    let g = solve_gga(&snap, GgaOptions::default(), None).unwrap();
    let pu = snap.links.iter().position(|l| l.id == "PU").unwrap();
    assert!(g.flows[pu].abs() < 1e-12, "{}", g.flows[pu]);
}

/// The status-check schedule changes the path, not the state.
#[test]
fn check_schedule_and_damping_keep_the_state() {
    let snap = snapshot(&fixture("epanet-examples/Net1.inp"), 0);
    let base = solve_gga(&snap, GgaOptions::default(), None).unwrap();
    let other = solve_gga(
        &snap,
        GgaOptions {
            check_freq: 10,
            max_check: 20,
            damp_limit: 0.01,
            ..GgaOptions::default()
        },
        None,
    )
    .unwrap();
    for (a, b) in base.heads.iter().zip(&other.heads) {
        assert!((a - b).abs() < 1e-6, "{a} vs {b}");
    }
}

/// A NaN head or flow is no state: the independent check calls it
/// infinitely off rather than skipping it, so no solver can pass it on.
#[test]
fn nan_is_infinitely_off() {
    let snap = snapshot(&fixture("epanet-examples/Net1.inp"), 0);
    let g = solve_gga(&snap, GgaOptions::default(), None).unwrap();
    let mut heads = g.heads.clone();
    heads[0] = f64::NAN;
    let r = tellegen_water::check_solution(&snap, &g.flows, &heads, &g.emitter_flows);
    assert!(r.max_head_residual.is_infinite(), "{r:?}");
    let mut flows = g.flows.clone();
    flows[0] = f64::NAN;
    let r = tellegen_water::check_solution(&snap, &flows, &g.heads, &g.emitter_flows);
    assert!(r.max_head_residual.is_infinite() && r.max_balance_residual.is_infinite());
}

/// A loaded main of five junctions, each with a ring of DN300 and DN25 pipes
/// without demand. Rounding in the heads moves the flow of a near-zero-flow
/// pipe by up to 1e-7 m³/s, which on the DN25 pipes is a head loss residual
/// above the 1e-9 m tolerance however long the iteration runs.
fn rings_without_demand(elevation: f64) -> String {
    use std::fmt::Write;
    let (mut junctions, mut pipes) = (String::new(), String::new());
    for i in 0..5 {
        writeln!(junctions, " M{i} {elevation} 0.{}", (i * 37) % 90 + 10).unwrap();
        let from = if i == 0 {
            "R".to_owned()
        } else {
            format!("M{}", i - 1)
        };
        let (length, diameter) = (100 + (i * 53) % 170, [300, 200, 150][i % 3]);
        writeln!(pipes, " PM{i} {from} M{i} {length} {diameter} 130 0 Open").unwrap();
        let ring = |k: usize| {
            if k == 0 || k == 6 {
                format!("M{i}")
            } else {
                format!("L{i}_{k}")
            }
        };
        for k in 0..6 {
            if k > 0 {
                writeln!(junctions, " {} {elevation} 0", ring(k)).unwrap();
            }
            let (length, diameter) = (50 * (1 + (i + k) % 4), [300, 25][k % 2]);
            writeln!(
                pipes,
                " Q{i}_{k} {} {} {length} {diameter} 130 0 Open",
                ring(k),
                ring(k + 1)
            )
            .unwrap();
        }
    }
    format!(
        "[JUNCTIONS]\n{junctions}\n[RESERVOIRS]\n R {}\n\n[PIPES]\n{pipes}\n\
         [OPTIONS]\n Units LPS\n Headloss H-W\n\n[END]\n",
        elevation + 100.0
    )
}

/// The iteration ends where rounding stops it, at heads the content model
/// agrees with, with and without damping.
#[test]
fn rounding_ends_the_iteration() {
    for elevation in [10.0, 100.0, 1000.0] {
        let snap = snapshot(&rings_without_demand(elevation), 0);
        let content = solve_water_flow(&snap, WaterFlowOptions::default()).unwrap();
        for damp_limit in [0.0, 0.01] {
            let g = solve_gga(
                &snap,
                GgaOptions {
                    damp_limit,
                    ..GgaOptions::default()
                },
                None,
            )
            .unwrap_or_else(|e| panic!("{elevation} m, damping {damp_limit}: {e}"));
            assert!(!g.unbalanced);
            assert!(g.iterations < 100, "{elevation} m: {}", g.iterations);
            for (a, b) in g.heads.iter().zip(&content.heads) {
                assert!((a - b).abs() < 1e-5, "{elevation} m: head {a} vs {b}");
            }
        }
    }
}

/// A pump from a reservoir at 0 m into one at `lift` m.
fn pump_between_reservoirs(pump: &str, curve: &str, lift: f64) -> HydraulicSnapshot {
    snapshot(
        &format!(
            "[JUNCTIONS]\n J 0 10\n\n[RESERVOIRS]\n R 0\n T {lift}\n\n\
             [PIPES]\n P T J 100 300 130 0 Open\n\n[PUMPS]\n PU R T {pump}\n\n[CURVES]\n{curve}\n\n\
             [OPTIONS]\n Units LPS\n Headloss H-W\n\n[END]\n"
        ),
        0,
    )
}

/// Flows alone, as another method leaves them, do not say whether a pump
/// without flow was closed: it starts at its own flow, not at zero, which a
/// constant-power pump would never leave.
#[test]
fn a_pump_recovers_from_a_start_without_flow() {
    for (pump, curve) in [
        ("HEAD C", " C 0 62.2\n C 200 48\n C 400 0"),
        ("HEAD C", " C 0 60\n C 100 50\n C 200 45"),
        (
            "HEAD C",
            " C 0 62\n C 100 58\n C 200 48\n C 300 30\n C 400 1",
        ),
        ("POWER 90", ""),
    ] {
        let snap = pump_between_reservoirs(pump, curve, 44.0);
        let cold = solve_gga(&snap, GgaOptions::default(), None).unwrap();
        let start = GgaStart::from_flows(&vec![0.0; snap.links.len()]);
        let g = solve_gga(&snap, GgaOptions::default(), Some(&start)).unwrap();
        assert!(g.iterations < 100, "{pump}: {}", g.iterations);
        for (a, b) in g.flows.iter().zip(&cold.flows) {
            assert!((a - b).abs() < 1e-9, "{pump}: {a} vs {b}");
        }
    }
}

/// A curve steepest at zero flow (exponent 0.58) near its shutoff head, 60 m:
/// a step from half that head overshoots below zero and closes the pump, so
/// reopening must not send it back there.
#[test]
fn a_pump_with_a_falling_curve_solves_near_its_shutoff_head() {
    for lift in [30.0, 44.0, 50.0, 55.0, 59.0, 59.9] {
        let snap = pump_between_reservoirs("HEAD C", " C 0 60\n C 100 50\n C 200 45", lift);
        let g = solve_gga(&snap, GgaOptions::default(), None)
            .unwrap_or_else(|e| panic!("{lift} m: {e}"));
        assert!(g.iterations < 50, "{lift} m: {}", g.iterations);
        assert!(g.flows.iter().any(|q| *q > 1e-6), "{lift} m");
    }
}

/// A pump that can pass only a trickle: from half its shutoff head it
/// overshoots and closes, so reopening it at the same flow each time would
/// repeat until the iterations run out.
#[test]
fn a_pump_that_overshoots_reopens_at_a_smaller_flow() {
    let snap = snapshot(
        "[JUNCTIONS]\n\
          J0 113.536 40\n\
          J1 115.260 0\n\
          J2 116.736 2\n\
          J3 108.312 40\n\
          J4 103.366 0\n\
          J6 114.066 0.5\n\
          J7 104.287 0\n\
         [RESERVOIRS]\n\
          R0 100\n\
         [TANKS]\n\
         [PIPES]\n\
          P1 J0 J1 50 400 80 0 Open\n\
          P2 J1 J2 50 25 130 3 Open\n\
          P3 J1 J3 1 100 130 3 Open\n\
          P4 J1 J4 50 100 80 0 Open\n\
          P6 J2 J6 2000 100 80 3 Open\n\
          P7 J3 J7 300 25 130 0 Open\n\
          P8 J4 J6 300 25 130 0 Open\n\
         [PUMPS]\n\
          PU1 R0 J7 HEAD C1\n\
          PU3 J2 J1 HEAD C3\n\
         [VALVES]\n\
         [CURVES]\n\
          C1 10 22.43668\n\
          C3 5 27.1288\n\
         [STATUS]\n\
         [CONTROLS]\n\
         [PATTERNS]\n\
         [OPTIONS]\n\
          Units LPS\n\
         [TIMES]\n\
         [END]\n",
        0,
    );
    let g = solve_gga(&snap, GgaOptions::default(), None).unwrap();
    assert!(g.iterations < 50, "{}", g.iterations);
}
