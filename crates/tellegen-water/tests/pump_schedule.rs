//! Multi-period pump scheduling with a tank carrying water between periods.
//!
//! A pump lifts water from a reservoir to a junction that feeds a demand
//! and floats on a tank; four hourly periods with a demand pattern. The
//! checks use only the reported flows and heads: each period's laws at its
//! speeds, each tank's volume balance, the level bounds, and optimality
//! against other schedules priced the same way.

use powerio_water::hydraulics::{HydraulicSnapshot, ResistanceOptions, GRAVITY};
use powerio_water::inp::read_inp;
use powerio_water::WaterNetwork;
use tellegen_water::{
    optimize_pump_schedule, EfficiencyModel, EnergyPrices, NlpFormulation, PumpEnergyProblem,
    PumpScheduleProblem, PumpScheduleSolution, PumpSpeedRange, WaterFlowError, WaterNlpOptions,
    WATER_DENSITY,
};

const NETWORK: &str = "\
[JUNCTIONS]
J1  0  0
J2  0  100  d

[RESERVOIRS]
R   0

[TANKS]
T   40  5  1  10  20  0  *

[PIPES]
P1  J1  J2  500  300  130  0  Open
P2  J2  T   200  300  130  0  Open

[PUMPS]
PU  R  J1  HEAD C1

[CURVES]
C1  200  60

[PATTERNS]
d  1.0  1.5  0.5  1.0

[OPTIONS]
Units     CMH
Headloss  H-W

[TIMES]
Duration           4:00
Hydraulic Timestep 1:00
Pattern Timestep   1:00

[END]
";

fn network() -> WaterNetwork {
    read_inp(NETWORK).unwrap().network
}

fn problem(prices: &[f64], recover: bool) -> PumpScheduleProblem {
    PumpScheduleProblem {
        energy: PumpEnergyProblem {
            efficiency: EfficiencyModel::Constant(0.75),
            min_pressure: 0.0,
            floor_at_demand_only: false,
            pressure_overrides: Vec::new(),
            speeds: vec![PumpSpeedRange {
                pump: "PU".into(),
                min: 0.5,
                max: 1.5,
            }],
        },
        prices: if prices.is_empty() {
            EnergyPrices::Unit
        } else {
            EnergyPrices::PerPeriod(prices.to_vec())
        },
        tanks_recover: recover,
        ..PumpScheduleProblem::default()
    }
}

fn schedule(prices: &[f64], recover: bool, formulation: NlpFormulation) -> PumpScheduleSolution {
    optimize_pump_schedule(
        &network(),
        formulation,
        &problem(prices, recover),
        WaterNlpOptions::default(),
    )
    .unwrap_or_else(|e| panic!("{formulation:?} {prices:?}: {e}"))
}

fn period_energy(sol: &PumpScheduleSolution) -> Vec<f64> {
    sol.periods
        .iter()
        .map(|p| p.pump_power.iter().map(|(_, w)| w).sum::<f64>() * p.duration as f64 / 3.6e6)
        .collect()
}

fn describe(label: &str, sol: &PumpScheduleSolution) {
    eprintln!(
        "{label}: cost {:.4}, energy {:.4} kWh, per period {:?} kWh, tank {:?} m, speeds {:?}, \
         {} iterations, stage {:?}, tank residual {:.1e} m³",
        sol.cost,
        sol.energy_kwh,
        period_energy(sol)
            .iter()
            .map(|e| (e * 1e3).round() / 1e3)
            .collect::<Vec<_>>(),
        sol.tanks[0]
            .heads
            .iter()
            .map(|h| (h * 1e3).round() / 1e3)
            .collect::<Vec<_>>(),
        sol.periods
            .iter()
            .map(|p| p.speeds[0].1)
            .collect::<Vec<_>>(),
        sol.iterations,
        sol.stage,
        sol.max_tank_residual
    );
}

/// Every period satisfies its laws, every tank balances, levels stay in
/// bounds and recover, and NC and NCD agree.
#[test]
fn a_schedule_satisfies_every_period_and_tank() {
    let mut costs = Vec::new();
    for formulation in [NlpFormulation::Nc, NlpFormulation::Ncd] {
        let sol = schedule(&[], true, formulation);
        describe(&format!("{formulation:?}"), &sol);
        assert_eq!(sol.periods.len(), 4);
        assert_eq!(sol.duration, 4 * 3_600);
        assert!(sol.periods.iter().all(|p| p.duration == 3_600));
        for p in &sol.periods {
            // Heads and flows follow the solution's own node and link order.
            assert_eq!(p.heads.len(), sol.nodes.len());
            assert_eq!(p.flows.len(), sol.links.len());
            assert!(
                p.residuals.max_head_residual < 1e-7,
                "t={}: {:?}",
                p.time,
                p.residuals
            );
            assert!(
                p.residuals.max_balance_residual < 1e-9,
                "t={}: {:?}",
                p.time,
                p.residuals
            );
        }
        assert!(sol.max_tank_residual < 1e-6, "{}", sol.max_tank_residual);
        let heads = &sol.tanks[0].heads;
        assert_eq!(heads.len(), 5);
        for h in heads {
            assert!((41.0 - 1e-9..=50.0 + 1e-9).contains(h), "{heads:?}");
        }
        assert!(heads[4] >= heads[0] - 1e-9, "{heads:?}");
        // Flat prices: the cost is the energy.
        assert!((sol.cost - sol.energy_kwh).abs() < 1e-12);
        costs.push(sol.cost);
    }
    assert!((costs[0] - costs[1]).abs() < 1e-6 * costs[0], "{costs:?}");
}

/// Dear periods push pumping into cheap ones, and each schedule is the
/// cheaper of the two at its own prices.
#[test]
fn prices_move_pumping_into_cheap_periods() {
    let prices = [1.0, 10.0, 1.0, 10.0];
    let flat = schedule(&[], true, NlpFormulation::Nc);
    let priced = schedule(&prices, true, NlpFormulation::Nc);
    describe("flat", &flat);
    describe("priced", &priced);
    let (ef, ep) = (period_energy(&flat), period_energy(&priced));
    let dear = |e: &[f64]| e[1] + e[3];
    assert!(dear(&ep) < dear(&ef), "{ef:?} vs {ep:?}");
    let flat_at_prices: f64 = ef.iter().zip(prices).map(|(e, p)| e * p).sum();
    assert!(
        priced.cost <= flat_at_prices + 1e-9,
        "{} vs {flat_at_prices}",
        priced.cost
    );
    // And the other way: at flat prices the priced schedule is just another
    // feasible schedule, so it uses no less energy than the flat optimum.
    assert!(flat.energy_kwh <= priced.energy_kwh + 1e-9);
    assert!(priced.max_tank_residual < 1e-6);
}

/// Dropping the end-level requirement relaxes the program: no more energy.
#[test]
fn letting_the_tank_drain_never_costs_more() {
    let strict = schedule(&[], true, NlpFormulation::Nc);
    let loose = schedule(&[], false, NlpFormulation::Nc);
    describe("strict", &strict);
    describe("loose", &loose);
    assert!(loose.cost <= strict.cost + 1e-9);
}

/// A pump too slow to refill the tank leaves no schedule.
#[test]
fn an_unrecoverable_tank_is_infeasible() {
    let mut p = problem(&[], true);
    p.energy.speeds[0].max = 0.55;
    let err = optimize_pump_schedule(
        &network(),
        NlpFormulation::Nc,
        &p,
        WaterNlpOptions::default(),
    )
    .unwrap_err();
    assert!(matches!(err, WaterFlowError::Infeasible(_)), "{err}");
}

/// `NETWORK` with `extra` sections spliced in before `[OPTIONS]`.
fn network_with(extra: &str) -> WaterNetwork {
    read_inp(&NETWORK.replace("[OPTIONS]", &format!("{extra}\n[OPTIONS]")))
        .unwrap()
        .network
}

fn run(net: &WaterNetwork, p: &PumpScheduleProblem, f: NlpFormulation) -> PumpScheduleSolution {
    let sol = optimize_pump_schedule(net, f, p, WaterNlpOptions::default())
        .unwrap_or_else(|e| panic!("{f:?}: {e}"));
    for period in &sol.periods {
        assert!(
            period.residuals.max_head_residual < 1e-7,
            "{:?}",
            period.residuals
        );
        assert!(
            period.residuals.max_balance_residual < 1e-9,
            "{:?}",
            period.residuals
        );
    }
    assert!(sol.max_tank_residual < 1e-6, "{}", sol.max_tank_residual);
    sol
}

/// `[ENERGY]` prices on their pattern are the same per-period prices, and
/// a pump's own price replaces the global one.
#[test]
fn network_prices_follow_the_energy_section() {
    let per_period = schedule(&[1.0, 10.0, 1.0, 10.0], true, NlpFormulation::Nc);
    let mut p = problem(&[], true);
    p.prices = EnergyPrices::Network;
    let net =
        network_with("[ENERGY]\nGlobal Price 1\nGlobal Pattern pr\n\n[PATTERNS]\npr 1 10 1 10\n");
    let global = run(&net, &p, NlpFormulation::Nc);
    describe("network prices", &global);
    assert!((global.cost - per_period.cost).abs() < 1e-6 * per_period.cost);
    assert!((global.energy_kwh - per_period.energy_kwh).abs() < 1e-6 * per_period.energy_kwh);
    let net = network_with(
        "[ENERGY]\nGlobal Price 1\nGlobal Pattern pr\nPump PU Price 2\n\n[PATTERNS]\npr 1 10 1 10\n",
    );
    let own = run(&net, &p, NlpFormulation::Nc);
    assert!((own.cost - 2.0 * per_period.cost).abs() < 1e-6 * per_period.cost);
}

/// Two identical pumped sources feeding J1, one of whose water costs
/// money: the split between them does not change the energy, and the
/// costed source stops supplying. Each schedule is the cheaper at its own
/// costs, and the water cost is the costed reservoir's outflow.
#[test]
fn water_costs_shift_supply_between_sources() {
    let net = read_inp(&NETWORK.replace("R   0\n", "R   0\nR2  0\n").replace(
        "PU  R  J1  HEAD C1\n",
        "PU  R  J1  HEAD C1\nPU2 R2 J1  HEAD C1\n",
    ))
    .unwrap()
    .network;
    let mut free = problem(&[], true);
    free.energy.speeds.push(PumpSpeedRange {
        pump: "PU2".into(),
        min: 0.5,
        max: 1.5,
    });
    let mu = 0.05;
    let costed = PumpScheduleProblem {
        water_costs: vec![("R2".into(), mu)],
        ..free.clone()
    };
    let drawn = |sol: &PumpScheduleSolution, pump: &str| -> f64 {
        sol.periods
            .iter()
            .map(|p| {
                let (_, q) = p
                    .pump_power
                    .iter()
                    .zip(&p.flows[2..])
                    .find(|((id, _), _)| id == pump)
                    .map(|((id, _), q)| (id, *q))
                    .unwrap();
                q * p.duration as f64
            })
            .sum()
    };
    for f in [NlpFormulation::Nc, NlpFormulation::Ncd] {
        let a = run(&net, &free, f);
        let b = run(&net, &costed, f);
        let (a2, b2) = (drawn(&a, "PU2"), drawn(&b, "PU2"));
        eprintln!(
            "{f:?}: free {:.3} kWh drawing {a2:.1} m³ from R2, costed {:.3} kWh + {:.3} water \
             drawing {b2:.1} m³ ({} / {} iterations)",
            a.energy_kwh, b.energy_kwh, b.water_cost, a.iterations, b.iterations
        );
        assert!((b.water_cost - mu * b2).abs() < 1e-9 * b.cost);
        assert!((b.cost - b.energy_kwh - b.water_cost).abs() < 1e-9 * b.cost);
        assert!(b2 < a2 - 1.0, "{b2} vs {a2}");
        // Each schedule is a local optimum of its own objective and the
        // other is feasible for it, so neither can beat it there by more
        // than the solves resolve. The free problem's optimum is a flat set
        // (with constant efficiency the energy does not depend on how the two
        // identical pumps split the flow), so the two energies agree only to
        // that accuracy, and on x86-64 the free one has come out the larger
        // by 7e-10 relative. `run` accepts head residuals up to 1e-7 m, which
        // on lifts of 41 m and more (the tank floor) moves each energy by 2.4e-9
        // relative; RESOLVED covers two such errors with room to spare and is
        // seven orders below the 10 kWh water cost the test turns on.
        const RESOLVED: f64 = 1e-8;
        assert!(b.cost <= (a.energy_kwh + mu * a2) * (1.0 + RESOLVED));
        assert!(
            a.energy_kwh <= b.energy_kwh * (1.0 + RESOLVED),
            "{f:?}: {} vs {} kWh",
            a.energy_kwh,
            b.energy_kwh
        );
    }
}

/// An efficiency curve over the horizon: every period's reported power is
/// the exact curve power at its flow and speed. The refits need not settle
/// here (pumping moves between periods as the fits change), and NC and NCD
/// may stop at different local optima.
#[test]
fn efficiency_curves_over_the_horizon() {
    let net = network_with(
        "[ENERGY]\nPump PU Efficiency E\n\n[CURVES]\nE 0 0\nE 100 60\nE 200 80\nE 300 70\nE 400 40\n",
    );
    let mut p = problem(&[], true);
    p.energy.efficiency = EfficiencyModel::Network;
    let mut costs = Vec::new();
    for f in [NlpFormulation::Nc, NlpFormulation::Ncd] {
        let sol = run(&net, &p, f);
        describe(&format!("{f:?} curve"), &sol);
        eprintln!("fit {:?}, {} refits", sol.fit_errors, sol.refits);
        let snap = HydraulicSnapshot::build(&net, 0, ResistanceOptions::default()).unwrap();
        let li = snap.links.iter().position(|l| l.id == "PU").unwrap();
        let (from, to) = (snap.links[li].from, snap.links[li].to);
        let e = &snap.pump_energy[0].efficiency;
        for period in &sol.periods {
            let q = period.flows[li];
            let s = period.speeds[0].1;
            let gain = period.heads[to] - period.heads[from];
            let exact = if q > 0.0 {
                WATER_DENSITY * GRAVITY * q * gain / e.at(q / s)
            } else {
                0.0
            };
            assert!(
                (period.pump_power[0].1 - exact).abs() < 1e-9 * exact.abs().max(1.0),
                "q={q}, s={s}, gain={gain}, actual={}, expected={exact}",
                period.pump_power[0].1
            );
        }
        costs.push(sol.cost);
    }
    eprintln!("costs {costs:?}");
}
