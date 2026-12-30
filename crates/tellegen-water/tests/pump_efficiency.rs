//! Pump efficiency curves from `[ENERGY]` in the energy objective.
//!
//! The pumped two-loop network of `pump_energy.rs`: every demand passes
//! through the one pump, so its flow `Q` is fixed and its power at total
//! speed `σ` is `ρ g Q gain(σ) / η(Q/σ)`, with `gain(σ) = a σ² − b σ^(2−c)
//! Q^c` and the pressure floor setting the least admissible gain. Both are
//! one-variable functions the test evaluates directly.

use powerio_water::hydraulics::{HydraulicSnapshot, LinkLaw, ResistanceOptions, GRAVITY};
use powerio_water::inp::read_inp;
use tellegen_water::{
    optimize_pump_energy, EfficiencyModel, NlpFormulation, PumpEnergyProblem, PumpEnergySolution,
    PumpSpeedRange, WaterNlpOptions, WATER_DENSITY,
};

fn fixture(name: &str) -> String {
    let path = format!("{}/{name}", powerio_water::test_data_dir().display());
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// The pumped network with `energy` as its `[ENERGY]` section and `curve`
/// as efficiency curve `E` (flow m³/h, percent).
fn pumped(energy: &str, curve: &[(f64, f64)]) -> HydraulicSnapshot {
    let points: String = curve
        .iter()
        .map(|(q, e)| format!("E    {q}  {e}\n"))
        .collect();
    let text = fixture("two_loop.inp")
        .replace("1     210\n", "1     150\n")
        .replace(
            "1    1     2     1000   457.2  130       0         Open\n",
            "",
        )
        .replace(
            "[OPTIONS]",
            &format!(
                "[PUMPS]\nPU   1     2     HEAD C1\n\n[CURVES]\nC1   1120  70\n{points}\n\
                 [ENERGY]\n{energy}\n\n[OPTIONS]"
            ),
        );
    let net = read_inp(&text).unwrap().network;
    HydraulicSnapshot::build(&net, 0, ResistanceOptions::default()).unwrap()
}

fn problem(efficiency: EfficiencyModel) -> PumpEnergyProblem {
    PumpEnergyProblem {
        efficiency,
        min_pressure: 30.0,
        floor_at_demand_only: false,
        pressure_overrides: Vec::new(),
        speeds: vec![PumpSpeedRange {
            pump: "PU".into(),
            min: 0.5,
            max: 1.5,
        }],
    }
}

fn solve(snap: &HydraulicSnapshot, p: &PumpEnergyProblem, f: NlpFormulation) -> PumpEnergySolution {
    let sol = optimize_pump_energy(snap, f, p, WaterNlpOptions::default())
        .unwrap_or_else(|e| panic!("{f:?}: {e}"));
    assert!(
        sol.state.residuals.max_head_residual < 1e-7,
        "{:?}",
        sol.state.residuals
    );
    assert!(
        sol.state.residuals.max_balance_residual < 1e-9,
        "{:?}",
        sol.state.residuals
    );
    sol
}

/// `(Q, a, b, c)` of the pump and the gain the floor requires.
fn pump_and_floor(
    snap: &HydraulicSnapshot,
    floor_sol: &PumpEnergySolution,
) -> (f64, f64, f64, f64, f64) {
    let q: f64 = snap.nodes.iter().map(|n| n.demand).sum();
    let pu = snap.links.iter().find(|l| l.id == "PU").unwrap();
    let LinkLaw::PumpCurve { a, b, c } = pu.law else {
        panic!("PU is not a pump")
    };
    let st = &floor_sol.state;
    (q, a, b, c, st.heads[pu.to] - st.heads[pu.from])
}

/// A flat curve at 75 % is the constant efficiency: the cubic power fit is
/// exact for the quadratic one-point head curve, and the speed and power
/// match the constant model's.
#[test]
fn a_flat_curve_is_the_constant_efficiency() {
    let snap = pumped("Pump PU Efficiency E", &[(0.0, 75.0), (2240.0, 75.0)]);
    for f in [NlpFormulation::Nc, NlpFormulation::Ncd] {
        let constant = solve(&snap, &problem(EfficiencyModel::Constant(0.75)), f);
        let curve = solve(&snap, &problem(EfficiencyModel::Network), f);
        eprintln!(
            "{f:?}: {:?} {:?} {:?}",
            constant.speeds, curve.speeds, curve.fit_errors
        );
        // Exact but for EPANET's one-point shutoff factor 1.33334 ≠ 4/3.
        assert!(curve.fit_errors[0].1 < 1e-5, "{:?}", curve.fit_errors);
        assert!((constant.speeds[0].1 - curve.speeds[0].1).abs() < 1e-6);
        assert!((constant.total_power - curve.total_power).abs() < 1e-6 * constant.total_power);
    }
    // No curve: the global efficiency, EPANET's default 75 % when unstated.
    let global = pumped("Global Efficiency 60", &[(0.0, 75.0), (2240.0, 75.0)]);
    let sixty = solve(
        &global,
        &problem(EfficiencyModel::Network),
        NlpFormulation::Nc,
    );
    let constant = solve(
        &global,
        &problem(EfficiencyModel::Constant(0.6)),
        NlpFormulation::Nc,
    );
    assert!(sixty.fit_errors.is_empty());
    assert!((sixty.total_power - constant.total_power).abs() < 1e-6 * constant.total_power);
}

/// An efficiency peaking above the floor's speed: running faster than the
/// floor needs lifts the efficiency more than the gain, so the optimum
/// leaves the floor. The curve samples a smooth parabola, whose optimum
/// the refitted program must find; EPANET's linear interpolation between
/// the samples puts the exact optimum on a sample's kink instead, which
/// the program's power must come within its fit error of.
#[test]
fn a_peaked_curve_moves_the_speed_off_the_floor() {
    const PEAK_SPEED: f64 = 1.05;
    const WIDTH: f64 = 10.0;
    // At the floor (σ ≈ 0.90) the pump's homologous flow is about 1.1 Q; a
    // narrow parabola peaking at Q/1.05 favours a faster pump.
    let base = pumped("", &[(0.0, 75.0)]);
    let q_cmh: f64 = base.nodes.iter().map(|n| n.demand).sum::<f64>() * 3600.0;
    let peak = q_cmh / PEAK_SPEED;
    let curve: Vec<(f64, f64)> = (0..=16)
        .map(|i| {
            let x = 2.0 * peak * f64::from(i) / 16.0;
            (
                x,
                (85.0 * (1.0 - WIDTH * (x / peak - 1.0).powi(2))).max(0.0),
            )
        })
        .collect();
    let snap = pumped("Pump PU Efficiency E", &curve);
    let floor = solve(
        &snap,
        &problem(EfficiencyModel::Constant(0.75)),
        NlpFormulation::Nc,
    );
    let (q, a, b, c, floor_gain) = pump_and_floor(&snap, &floor);
    let eta = |x: f64| {
        let pts: Vec<(f64, f64)> = curve.iter().map(|(f, e)| (f / 3600.0, e / 100.0)).collect();
        powerio_water::hydraulics::PumpEfficiency::Curve(pts).at(x)
    };
    let gain = |s: f64| a * s * s - b * s.powf(2.0 - c) * q.powf(c);
    let power = |s: f64| WATER_DENSITY * GRAVITY * q * gain(s) / eta(q / s);
    let best = (0..=20_000)
        .map(|i| 0.5 + f64::from(i) * 1e-4)
        .filter(|&s| gain(s) >= floor_gain - 1e-9)
        .map(|s| (power(s), s))
        .fold((f64::INFINITY, 0.0), |m, v| if v.0 < m.0 { v } else { m });

    // The optimum of the smooth parabola itself.
    let smooth = |s: f64| {
        let x = q * 3600.0 / s / peak;
        let eta = 0.85 * (1.0 - WIDTH * (x - 1.0).powi(2));
        if eta > 0.0 {
            WATER_DENSITY * GRAVITY * q * gain(s) / eta
        } else {
            f64::INFINITY
        }
    };
    let smooth_best = (0..=20_000)
        .map(|i| 0.5 + f64::from(i) * 1e-4)
        .filter(|&s| gain(s) >= floor_gain - 1e-9)
        .map(|s| (smooth(s), s))
        .fold((f64::INFINITY, 0.0), |m, v| if v.0 < m.0 { v } else { m });
    let mut powers = Vec::new();
    for f in [NlpFormulation::Nc, NlpFormulation::Ncd] {
        let sol = solve(&snap, &problem(EfficiencyModel::Network), f);
        let s = sol.speeds[0].1;
        eprintln!(
            "{f:?}: speed {s:.4} (floor {:.4}, smooth optimum {:.4}), {:.3} kW vs \
             interpolated optimum {:.3} kW at {:.4}, fit {:?}, {} refits",
            floor.speeds[0].1,
            smooth_best.1,
            sol.total_power / 1e3,
            best.0 / 1e3,
            best.1,
            sol.fit_errors,
            sol.refits
        );
        assert!((sol.total_power - power(s)).abs() < 1e-6 * sol.total_power);
        assert!(gain(s) >= floor_gain - 1e-6);
        assert!(
            s > floor.speeds[0].1 + 0.02,
            "the speed stayed at the floor"
        );
        assert!((s - smooth_best.1).abs() < 2e-3, "{s} vs {}", smooth_best.1);
        let fit = sol.fit_errors[0].1;
        assert!(fit < 0.02, "{fit}");
        assert!(
            sol.total_power <= best.0 * (1.0 + fit),
            "{} vs {}",
            sol.total_power,
            best.0
        );
        powers.push(sol.total_power);
    }
    assert!((powers[0] - powers[1]).abs() < 1e-6 * powers[0]);
}
