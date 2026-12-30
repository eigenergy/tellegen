//! Minimum pump power with variable speeds and a pressure floor.
//!
//! The two-loop network with its reservoir lowered to 150 m and pipe 1
//! replaced by a pump: all demand passes through the pump, so its flow is
//! fixed, the network's head drops below junction 2 are the gravity-fed
//! network's, and every junction head moves with the pump's outlet head.
//! The least power then lowers that head until the worst junction sits at
//! the floor, and the speed follows from the affinity law in closed form.
//! The expected answer is computed from the independent nodal reference
//! (`validation/two_loop_heads.txt`), not from either solver.

use powerio_water::hydraulics::{HydraulicSnapshot, LinkLaw, ResistanceOptions, GRAVITY};
use powerio_water::inp::read_inp;
use tellegen_water::{
    optimize_pump_energy, EfficiencyModel, NlpFormulation, PumpEnergyProblem, PumpSpeedRange,
    WaterFlowError, WaterNlpOptions, WATER_DENSITY,
};

fn fixture(name: &str) -> String {
    let path = format!("{}/{name}", powerio_water::test_data_dir().display());
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn pumped() -> HydraulicSnapshot {
    let text = fixture("two_loop.inp")
        .replace("1     210\n", "1     150\n")
        .replace(
            "1    1     2     1000   457.2  130       0         Open\n",
            "",
        )
        .replace(
            "[OPTIONS]",
            "[PUMPS]\nPU   1     2     HEAD C1\n\n[CURVES]\nC1   1120  70\n\n[OPTIONS]",
        );
    let net = read_inp(&text).unwrap().network;
    HydraulicSnapshot::build(&net, 0, ResistanceOptions::default()).unwrap()
}

fn problem(max_speed: f64) -> PumpEnergyProblem {
    PumpEnergyProblem {
        efficiency: EfficiencyModel::Constant(0.75),
        min_pressure: 30.0,
        floor_at_demand_only: false,
        pressure_overrides: Vec::new(),
        speeds: vec![PumpSpeedRange {
            pump: "PU".into(),
            min: 0.5,
            max: max_speed,
        }],
    }
}

/// The outlet head at the optimum: the gravity-fed reference heads,
/// shifted so the lowest junction pressure is the floor.
fn expected_outlet_head(snap: &HydraulicSnapshot, floor: f64) -> f64 {
    let reference = std::fs::read_to_string(format!(
        "{}/validation/two_loop_heads.txt",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let mut h2 = f64::NAN;
    let mut min_pressure = f64::INFINITY;
    for line in reference.lines().filter(|l| !l.starts_with('#')) {
        let (id, head) = line.split_once(' ').unwrap();
        let head: f64 = head.parse().unwrap();
        let node = snap.nodes.iter().find(|n| n.id == id).unwrap();
        min_pressure = min_pressure.min(head - node.elevation);
        if id == "2" {
            h2 = head;
        }
    }
    h2 - (min_pressure - floor)
}

#[test]
fn the_pressure_floor_sets_the_least_power_speed() {
    let snap = pumped();
    let total: f64 = snap.nodes.iter().map(|n| n.demand).sum();
    let LinkLaw::PumpCurve { a, b, c } = snap.links.iter().find(|l| l.id == "PU").unwrap().law
    else {
        panic!("PU is not a pump")
    };
    let gain = expected_outlet_head(&snap, 30.0) - 150.0;
    let speed = ((gain + b * total.powf(c)) / a).sqrt();
    let power = WATER_DENSITY * GRAVITY * total * gain / 0.75;

    for formulation in [NlpFormulation::Nc, NlpFormulation::Ncd] {
        let sol = optimize_pump_energy(
            &snap,
            formulation,
            &problem(1.2),
            WaterNlpOptions::default(),
        )
        .unwrap_or_else(|e| panic!("{formulation:?}: {e}"));
        let st = &sol.state;
        eprintln!(
            "{formulation:?}: speed {:?}, power {:.3} kW (expected speed {speed:.6}, {:.3} kW), \
             {} iterations, stage {:?}, {:?}",
            sol.speeds,
            sol.total_power / 1e3,
            power / 1e3,
            st.iterations,
            st.stage,
            st.residuals
        );
        assert!(st.residuals.max_head_residual < 1e-7, "{:?}", st.residuals);
        assert!(
            st.residuals.max_balance_residual < 1e-9,
            "{:?}",
            st.residuals
        );
        assert!(
            (sol.speeds[0].1 - speed).abs() < 1e-6,
            "{formulation:?}: {:?}",
            sol.speeds
        );
        assert!(
            (sol.total_power - power).abs() < 1e-6 * power,
            "{formulation:?}"
        );
        let lowest = snap
            .nodes
            .iter()
            .zip(&st.heads)
            .filter(|(n, _)| n.fixed_head.is_none())
            .map(|(n, h)| h - n.elevation)
            .fold(f64::INFINITY, f64::min);
        assert!((lowest - 30.0).abs() < 1e-6, "lowest pressure {lowest}");
    }
}

/// Fixed at the snapshot's speed the pump overshoots the floor and draws
/// more power.
#[test]
fn a_fixed_speed_draws_more_power() {
    let snap = pumped();
    let fixed = PumpEnergyProblem {
        speeds: Vec::new(),
        ..problem(1.2)
    };
    let at_one = optimize_pump_energy(
        &snap,
        NlpFormulation::Nc,
        &fixed,
        WaterNlpOptions::default(),
    )
    .unwrap();
    let best = optimize_pump_energy(
        &snap,
        NlpFormulation::Nc,
        &problem(1.2),
        WaterNlpOptions::default(),
    )
    .unwrap();
    assert!(at_one.state.residuals.max_head_residual < 1e-7);
    // At speed 1 the pump delivers its design point: 70 m at 1120 m³/h.
    let h2 = at_one.state.heads[snap.nodes.iter().position(|n| n.id == "2").unwrap()];
    assert!((h2 - 220.0).abs() < 1e-6, "{h2}");
    assert!(best.total_power < at_one.total_power);
}

/// A speed ceiling below the one the floor needs leaves no feasible point.
#[test]
fn an_unreachable_floor_is_reported() {
    let snap = pumped();
    let err = optimize_pump_energy(
        &snap,
        NlpFormulation::Nc,
        &problem(0.8),
        WaterNlpOptions::default(),
    )
    .unwrap_err();
    assert!(matches!(err, WaterFlowError::Infeasible(_)), "{err}");
}

/// The feature tour's pump at a variable speed, with its PRV, check valve,
/// tank, and emitter: a floor the tank alone cannot hold makes the pump
/// run, the floor binds, and both formulations reach the same point.
#[test]
fn feature_tour_pump_speed() {
    let net = read_inp(&fixture("feature_tour.inp")).unwrap().network;
    let snap = HydraulicSnapshot::build(&net, 0, ResistanceOptions::default()).unwrap();
    let problem = PumpEnergyProblem {
        efficiency: EfficiencyModel::Constant(0.75),
        // Above the 78.5 m the tank alone gives J10 and J11, so the pump
        // must run. Hill Top hangs off the tank's junction, where a floor
        // above the tank's head would need the pump to fill the tank, and
        // J22 is behind the PRV.
        min_pressure: 79.0,
        floor_at_demand_only: false,
        pressure_overrides: vec![("Hill Top".into(), 60.0), ("J22".into(), 20.0)],
        speeds: vec![PumpSpeedRange {
            pump: "PU9".into(),
            min: 0.3,
            max: 1.5,
        }],
    };
    let mut powers = Vec::new();
    for formulation in [NlpFormulation::Nc, NlpFormulation::Ncd] {
        let sol = optimize_pump_energy(&snap, formulation, &problem, WaterNlpOptions::default())
            .unwrap_or_else(|e| panic!("{formulation:?}: {e}"));
        eprintln!(
            "{formulation:?}: speed {:?}, power {:.4} kW, {} iterations, {:?}",
            sol.speeds,
            sol.total_power / 1e3,
            sol.state.iterations,
            sol.state.residuals
        );
        assert!(sol.state.residuals.max_head_residual < 1e-7);
        assert!(sol.state.residuals.max_balance_residual < 1e-9);
        assert!(sol.total_power > 0.0);
        let lowest = ["J10", "J11"]
            .iter()
            .map(|id| {
                let i = snap.nodes.iter().position(|n| n.id == *id).unwrap();
                sol.state.heads[i] - snap.nodes[i].elevation
            })
            .fold(f64::INFINITY, f64::min);
        assert!((lowest - 79.0).abs() < 1e-6, "{formulation:?}: {lowest}");
        powers.push(sol.total_power);
    }
    assert!((powers[0] - powers[1]).abs() < 1e-6 * powers[0].abs().max(1.0));
}

/// A listed pump that is closed at the instant (Net3's pump 10 by its
/// `[STATUS]` at t = 0) stays closed: no speed decision, speed zero, no
/// flow, no power; the other listed pump is optimised.
#[test]
fn a_closed_pump_stays_closed() {
    let path = format!(
        "{}/epanet-examples/Net3.inp",
        powerio_water::test_data_dir().display()
    );
    let net = read_inp(&std::fs::read_to_string(path).unwrap())
        .unwrap()
        .network;
    let snap = HydraulicSnapshot::build(&net, 0, ResistanceOptions::default()).unwrap();
    let problem = PumpEnergyProblem {
        speeds: ["10", "335"]
            .iter()
            .map(|p| PumpSpeedRange {
                pump: (*p).into(),
                min: 0.5,
                max: 1.2,
            })
            .collect(),
        ..PumpEnergyProblem::default()
    };
    let sol = optimize_pump_energy(
        &snap,
        NlpFormulation::Nc,
        &problem,
        WaterNlpOptions::default(),
    )
    .unwrap();
    assert_eq!(sol.speeds[0], ("10".into(), 0.0));
    assert!(
        sol.speeds[1].1 >= 0.5 && sol.speeds[1].1 <= 1.2,
        "{:?}",
        sol.speeds
    );
    let p10 = snap.links.iter().position(|l| l.id == "10").unwrap();
    assert_eq!(sol.state.flows[p10], 0.0);
    assert_eq!(
        sol.pump_power.iter().find(|(id, _)| id == "10").unwrap().1,
        0.0
    );
    assert!(sol.state.residuals.max_head_residual < 1e-7);
}
