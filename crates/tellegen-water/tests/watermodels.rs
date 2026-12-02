//! WaterModels.jl's water flow and optimal water flow tests
//! (`test/wf.jl`, `test/owf.jl`), on the networks PowerIO vendors from
//! WaterModels.jl (`powerio-water/tests/data/watermodels`, BSD-3-style).
//!
//! The expected values and tolerances are WaterModels'. Where a closed form
//! exists (a single Hazen-Williams pipe) the test also checks it tightly,
//! since WaterModels' tolerances (up to 25 %) are set for its
//! piecewise-linear formulations. Single-instant cases run the content
//! model where it applies and NC and NCD; multi-period cases run
//! `optimize_pump_schedule` with no speed decisions, which with nothing to
//! optimise is a multi-period simulation with EPANET's explicit tank step.

use powerio_water::hydraulics::{HydraulicSnapshot, ResistanceOptions};
use powerio_water::inp::read_inp;
use powerio_water::WaterNetwork;
use tellegen_water::{
    optimize_pump_energy, optimize_pump_schedule, pump_energy_lower_bound, solve_water_flow,
    solve_water_flow_nlp, EfficiencyModel, NlpFormulation, PumpEnergyProblem, PumpScheduleProblem,
    PumpScheduleSolution, WaterFlowOptions, WaterNlpOptions,
};

fn network(path: &str) -> WaterNetwork {
    let path = format!(
        "{}/watermodels/{path}",
        powerio_water::test_data_dir().display()
    );
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    read_inp(&text).unwrap().network
}

fn snapshot(path: &str) -> HydraulicSnapshot {
    HydraulicSnapshot::build(&network(path), 0, ResistanceOptions::default()).unwrap()
}

/// Flows, heads, and pressures by ID from one solve.
struct State<'a> {
    snap: &'a HydraulicSnapshot,
    flows: Vec<f64>,
    heads: Vec<f64>,
}

impl State<'_> {
    fn node(&self, id: &str) -> usize {
        self.snap.nodes.iter().position(|n| n.id == id).unwrap()
    }
    fn h(&self, id: &str) -> f64 {
        self.heads[self.node(id)]
    }
    fn p(&self, id: &str) -> f64 {
        self.h(id) - self.snap.nodes[self.node(id)].elevation
    }
    fn q(&self, id: &str) -> f64 {
        self.flows[self.snap.links.iter().position(|l| l.id == id).unwrap()]
    }
}

/// Every solver that takes the snapshot: the content model unless the
/// snapshot has an active control valve, then NC and NCD.
fn solve_all(snap: &HydraulicSnapshot) -> Vec<(&'static str, State<'_>)> {
    let mut out = Vec::new();
    if let Ok(s) = solve_water_flow(snap, WaterFlowOptions::default()) {
        assert!(s.residuals.max_head_residual < 1e-7, "{:?}", s.residuals);
        out.push((
            "content",
            State {
                snap,
                flows: s.flows,
                heads: s.heads,
            },
        ));
    }
    for (label, f) in [("NC", NlpFormulation::Nc), ("NCD", NlpFormulation::Ncd)] {
        let s = solve_water_flow_nlp(snap, f, WaterNlpOptions::default())
            .unwrap_or_else(|e| panic!("{label}: {e}"));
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
        out.push((
            label,
            State {
                snap,
                flows: s.flows,
                heads: s.heads,
            },
        ));
    }
    out
}

fn close(label: &str, got: f64, want: f64, rtol: f64) {
    assert!(
        (got - want).abs() <= rtol * want.abs(),
        "{label}: {got} vs {want} (rtol {rtol})"
    );
}

/// Hazen-Williams loss of WaterModels' test pipe (1000 m, 1 m, C = 100) at
/// flow `q`, m.
/// A Hazen-Williams loss on these tests' pipe (1 km, C = 100, 1 m), with
/// EPANET's constant: 4.727 in feet and cfs, 10.66683 in metres and m³/s.
fn hw_loss(q: f64) -> f64 {
    let k = 4.727 * 0.3048f64.powf(4.871) / 0.028_316_846_592f64.powf(1.852);
    k * 1000.0 * q.powf(1.852) / 100f64.powf(1.852)
}

/// "Hazen-Williams Head Loss (Pipe | Check Valve)": the same physical
/// solution for both (shutoff valves: see below).
#[test]
fn hazen_williams_pipe_and_check_valve() {
    for name in ["pipe", "check_valve"] {
        let snap = snapshot(&format!("snapshot/{name}-hw-lps.inp"));
        for (solver, s) in solve_all(&snap) {
            let label = format!("{name} {solver}");
            close(&label, s.h("1"), 10.0, 1e-4);
            close(&label, s.p("2"), 7.89, 1e-2);
            close(&label, s.p("2"), 10.0 - hw_loss(1.0), 1e-9);
            close(&label, s.q("1"), 1.0, 1e-4);
        }
    }
}

/// WaterModels reads a pipe stated `Closed` (in `[PIPES]` or `[STATUS]`) as
/// a shutoff valve whose status the optimiser chooses, so its tests find
/// the open pipe's solution. EPANET, and PowerIO, read it as closed: the
/// junction it fed has no supply. The content model and NC refuse it; GGA,
/// like EPANET, solves the rest and reports the junction disconnected.
#[test]
fn a_closed_pipe_is_closed() {
    for path in [
        "snapshot/shutoff_valve-hw-lps.inp",
        "snapshot/shutoff_valve-status-hw-lps.inp",
        "snapshot/shutoff_valve-controls-hw-lps.inp",
    ] {
        let snap = snapshot(path);
        let unanchored = tellegen_water::WaterFlowError::Unanchored(vec!["2".into()]);
        assert_eq!(
            solve_water_flow(&snap, WaterFlowOptions::default()).unwrap_err(),
            unanchored,
            "{path}"
        );
        assert_eq!(
            solve_water_flow_nlp(&snap, NlpFormulation::Nc, WaterNlpOptions::default())
                .unwrap_err(),
            unanchored,
            "{path}"
        );
        let g = tellegen_water::solve_gga(&snap, tellegen_water::GgaOptions::default(), None)
            .unwrap_or_else(|e| panic!("{path}: {e}"));
        let two = snap.nodes.iter().position(|n| n.id == "2").unwrap();
        assert_eq!(g.disconnected, [two], "{path}");
    }
}

/// "Hazen-Williams Head Loss (Negative Demand)".
#[test]
fn hazen_williams_negative_demand() {
    let snap = snapshot("snapshot/negative_demand-hw-lps.inp");
    for (solver, s) in solve_all(&snap) {
        close(solver, s.h("1"), 10.0, 1e-4);
        close(solver, s.p("2"), 8.27, 1e-2);
        close(solver, s.p("3"), 8.29, 1e-1);
        close(solver, s.q("1"), 0.9, 1e-4);
    }
}

/// "Head Loss (Regulator)": the PRV holds node 3 at 1 m of pressure. The
/// content model refuses the active PRV; NC and NCD state it.
#[test]
fn pressure_reducing_valve() {
    let snap = snapshot("snapshot/prv-hw-lps.inp");
    let states = solve_all(&snap);
    assert_eq!(states.len(), 2, "the content model must refuse the PRV");
    for (solver, s) in states {
        close(solver, s.h("1"), 10.0, 1e-4);
        close(solver, s.p("2"), 2.38, 1e-1);
        close(solver, s.h("3"), 2.00, 1e-2);
        close(solver, s.p("3"), 1.00, 1e-4);
        close(solver, s.q("1"), 2.0, 1e-4);
    }
}

/// "Darcy-Weisbach Head Loss": WaterModels' tolerance (10 %) also covers
/// our friction factor, fixed at a reference velocity where EPANET
/// iterates it with flow.
#[test]
fn darcy_weisbach_pipe() {
    let snap = snapshot("snapshot/pipe-dw-lps.inp");
    for (solver, s) in solve_all(&snap) {
        close(solver, s.h("1"), 10.0, 1e-4);
        close(solver, s.p("2"), 9.07, 1e-1);
        close(solver, s.q("1"), 1.0, 1e-4);
    }
}

/// "Short Pipe Dynamics": WaterModels makes the 1 m pipe lossless; EPANET
/// keeps its 2 mm loss, which the test checks exactly beside WaterModels'
/// value at 1e-3. The check valve variant behaves the same.
#[test]
fn short_pipe() {
    for path in [
        "snapshot/short-pipe-lps.inp",
        "snapshot/short-pipe-valve-lps.inp",
    ] {
        let snap = snapshot(path);
        for (solver, s) in solve_all(&snap) {
            let label = format!("{path} {solver}");
            close(&label, s.h("1"), 10.0, 1e-4);
            close(&label, s.h("2"), 10.0, 1e-3);
            close(&label, s.h("2"), 10.0 - hw_loss(1.0) / 1000.0, 1e-9);
            close(&label, s.q("1"), 1.0, 1e-4);
        }
    }
}

/// "Head Gain (Pump)": the pump runs and lifts node 2 above the reservoir.
#[test]
fn pump_head_gain() {
    let snap = snapshot("snapshot/pump-hw-lps.inp");
    for (solver, s) in solve_all(&snap) {
        close(solver, s.h("1"), 10.0, 1e-3);
        assert!(s.h("2") > 10.0, "{solver}: {}", s.h("2"));
        assert!(s.q("1") > 0.0, "{solver}: the pump must run");
    }
}

/// "Hazen-Williams Head Loss (Tank)".
#[test]
fn tank_feeding_a_junction() {
    let snap = snapshot("snapshot/tank-hw-lps.inp");
    for (solver, s) in solve_all(&snap) {
        close(solver, s.h("1"), 20.0, 1e-3);
        close(solver, s.h("2"), 19.97, 2.5e-1);
        close(solver, s.h("2"), 20.0 - hw_loss(0.1), 1e-9);
        close(solver, s.q("1"), 0.1, 1e-3);
    }
}

/// Optimal water flow: minimum pump power with the pump at its snapshot
/// speed, which is the water flow state; WaterModels asserts the pump runs
/// and the objective is nonnegative. The relaxation brackets it.
#[test]
fn optimal_water_flow_with_a_pump() {
    for (path, efficiency) in [
        ("snapshot/pump-hw-lps.inp", EfficiencyModel::Constant(0.75)),
        (
            "snapshot/pump-hw-lps-eff-curve.inp",
            EfficiencyModel::Network,
        ),
    ] {
        let snap = snapshot(path);
        let problem = PumpEnergyProblem {
            efficiency,
            ..PumpEnergyProblem::default()
        };
        let bound = pump_energy_lower_bound(&snap, &problem, WaterFlowOptions::default())
            .unwrap_or_else(|e| panic!("{path}: {e}"));
        for f in [NlpFormulation::Nc, NlpFormulation::Ncd] {
            let sol = optimize_pump_energy(&snap, f, &problem, WaterNlpOptions::default())
                .unwrap_or_else(|e| panic!("{path} {f:?}: {e}"));
            let s = State {
                snap: &snap,
                flows: sol.state.flows.clone(),
                heads: sol.state.heads.clone(),
            };
            close(path, s.h("1"), 10.0, 1e-3);
            assert!(s.h("2") > 10.0);
            assert!(sol.total_power >= -1e-6);
            assert!(bound.lower_bound <= sol.total_power * (1.0 + 1e-7) + 1e-9);
            eprintln!(
                "{path} {f:?}: {:.4} kW, bound {:.4} kW, fit {:?}",
                sol.total_power / 1e3,
                bound.lower_bound / 1e3,
                sol.fit_errors
            );
        }
    }
}

/// A multi-period run with nothing to decide: every period's laws hold and
/// the tank follows EPANET's explicit step.
fn simulate(path: &str) -> PumpScheduleSolution {
    let net = network(path);
    let problem = PumpScheduleProblem {
        tanks_recover: false,
        ..PumpScheduleProblem::default()
    };
    let sol = optimize_pump_schedule(
        &net,
        NlpFormulation::Nc,
        &problem,
        WaterNlpOptions::default(),
    )
    .unwrap_or_else(|e| panic!("{path}: {e}"));
    for p in &sol.periods {
        assert!(
            p.residuals.max_head_residual < 1e-7,
            "{path}: {:?}",
            p.residuals
        );
        assert!(
            p.residuals.max_balance_residual < 1e-9,
            "{path}: {:?}",
            p.residuals
        );
    }
    assert!(
        sol.max_tank_residual < 1e-6,
        "{path}: {}",
        sol.max_tank_residual
    );
    sol
}

fn period_state<'a>(
    snap: &'a HydraulicSnapshot,
    sol: &PumpScheduleSolution,
    k: usize,
) -> State<'a> {
    State {
        snap,
        flows: sol.periods[k].flows.clone(),
        heads: sol.periods[k].heads.clone(),
    }
}

/// Multinetwork "Hazen-Williams Head Loss (Pipe | Check Valve)": demands
/// 1, 0.5, 0.25 over three hours.
#[test]
fn multinetwork_hazen_williams() {
    for name in ["pipe", "check_valve"] {
        let path = format!("multinetwork/{name}-hw-lps.inp");
        let sol = simulate(&path);
        let snap = snapshot(&path);
        let at = |k| period_state(&snap, &sol, k);
        close(&path, at(1).h("1"), 10.0, 1e-3);
        close(&path, at(0).p("2"), 7.89, 1e-1);
        close(&path, at(1).h("2"), 9.42, 1e-1);
        close(&path, at(2).h("2"), 9.84, 1e-1);
        for (k, q) in [(0, 1.0), (1, 0.5), (2, 0.25)] {
            close(&path, at(k).q("1"), q, 1e-3);
            close(&path, at(k).h("2"), 10.0 - hw_loss(q), 1e-9);
        }
    }
}

/// Multinetwork "Hazen-Williams Head Loss (Negative Demand)".
#[test]
fn multinetwork_negative_demand() {
    let path = "multinetwork/negative_demand-hw-lps.inp";
    let sol = simulate(path);
    let snap = snapshot(path);
    let at = |k| period_state(&snap, &sol, k);
    close(path, at(0).h("1"), 10.0, 1e-3);
    close(path, at(1).p("2"), 8.27, 1e-1);
    close(path, at(2).p("3"), 8.29, 1e-1);
    close(path, at(0).q("1"), 0.9, 1e-3);
}

/// Multinetwork "Head Loss (Regulator)".
#[test]
fn multinetwork_pressure_reducing_valve() {
    let path = "multinetwork/prv-hw-lps.inp";
    let sol = simulate(path);
    let snap = snapshot(path);
    let at = |k| period_state(&snap, &sol, k);
    close(path, at(0).h("2"), 2.38, 2.5e-1);
    close(path, at(1).h("2"), 7.89, 2.5e-1);
    close(path, at(2).h("2"), 9.42, 2.5e-1);
    close(path, at(1).h("3"), 2.00, 1e-3);
    close(path, at(1).h("1"), 10.0, 1e-3);
    close(path, at(0).q("1"), 2.00, 1e-3);
    close(path, at(2).q("1"), 0.50, 1e-3);
    close(path, at(0).q("2"), 1.00, 1e-3);
    close(path, at(2).q("2"), 0.25, 1e-3);
}

/// Multinetwork "Short Pipe Dynamics".
#[test]
fn multinetwork_short_pipe() {
    let path = "multinetwork/short-pipe-lps.inp";
    let sol = simulate(path);
    let snap = snapshot(path);
    let at = |k| period_state(&snap, &sol, k);
    close(path, at(0).h("2"), 10.0, 1e-3);
    close(path, at(0).q("1"), 1.0, 1e-3);
    close(path, at(2).h("2"), 10.0 - hw_loss(0.25) / 1000.0, 1e-9);
    close(path, at(2).q("1"), 0.25, 1e-3);
}

/// Multinetwork "Head Gain (Pump)".
#[test]
fn multinetwork_pump() {
    let path = "multinetwork/pump-hw-lps.inp";
    let sol = simulate(path);
    let snap = snapshot(path);
    let at = |k| period_state(&snap, &sol, k);
    close(path, at(0).q("1"), 0.125, 1e-3);
    close(path, at(2).q("1"), 0.03125, 1e-3);
    for k in [0, 2] {
        let s = at(k);
        let pump = &snap.links[snap.links.iter().position(|l| l.id == "1").unwrap()];
        assert!(s.heads[pump.to] - s.heads[pump.from] > 0.0, "period {k}");
    }
}

/// Multinetwork "Hazen-Williams Head Loss (Tank)": the tank drains from
/// 60 m to 25.62 m by EPANET's explicit step.
#[test]
fn multinetwork_tank() {
    let path = "multinetwork/tank-hw-lps.inp";
    let sol = simulate(path);
    let snap = snapshot(path);
    let at = |k| period_state(&snap, &sol, k);
    close(path, at(0).h("1"), 60.00, 1e-3);
    close(path, at(0).h("2"), 59.42, 1e-1);
    close(path, at(2).h("1"), 25.62, 1e-3);
    close(path, at(2).h("2"), 25.58, 1e-1);
    close(path, at(0).q("1"), 0.500, 1e-3);
    close(path, at(2).q("1"), 0.125, 1e-3);
    close(path, sol.tanks[0].heads[2], 25.62, 1e-3);
}
