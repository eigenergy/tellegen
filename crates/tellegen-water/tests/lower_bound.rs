//! The convex relaxation's lower bound against NC and NCD: on every
//! problem the bound sits at or below the best local optimum, and an
//! infeasible relaxation proves the problem infeasible.
//!
//! How close it gets depends on how firmly the hydraulics fix the flows.
//! Where every demand passes through the pump (the pumped two-loop
//! network) it is within 2 %. A schedule with tanks is within about 10 %
//! here, and a third on Net1, thanks to each tank's inflow range per
//! period. Where the head-derived flow bounds leave junction heads nearly
//! free of the tanks' (Net3, the feature tour) the bound still falls to
//! zero: valid, and what WaterModels.jl tightens with bound tightening
//! before relaxing.

use powerio_water::hydraulics::{HydraulicSnapshot, ResistanceOptions};
use powerio_water::inp::read_inp;
use tellegen_water::{
    optimize_pump_energy, optimize_pump_schedule, pump_energy_lower_bound,
    pump_schedule_lower_bound, EfficiencyModel, EnergyPrices, NlpFormulation, PumpEnergyProblem,
    PumpScheduleProblem, PumpSpeedRange, WaterFlowError, WaterFlowOptions, WaterNlpOptions,
};

fn fixture(name: &str) -> String {
    let path = format!("{}/{name}", powerio_water::test_data_dir().display());
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// The pumped two-loop network of `pump_energy.rs`.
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

/// `bound ≤ best` and the relative gap.
fn bracket(label: &str, bound: f64, best: f64) -> f64 {
    let gap = (best - bound) / best.abs().max(1e-12);
    eprintln!(
        "{label}: bound {bound:.6}, local optimum {best:.6}, gap {:.2} %",
        100.0 * gap
    );
    assert!(
        bound <= best * (1.0 + 1e-7) + 1e-9,
        "{label}: bound {bound} above {best}"
    );
    gap
}

#[test]
#[cfg_attr(
    not(feature = "pounce"),
    ignore = "NC and NCD need the `pounce` feature"
)]
fn the_bound_brackets_the_least_power() {
    let snap = pumped();
    let bound = pump_energy_lower_bound(&snap, &problem(1.2), WaterFlowOptions::default()).unwrap();
    for f in [NlpFormulation::Nc, NlpFormulation::Ncd] {
        let sol =
            optimize_pump_energy(&snap, f, &problem(1.2), WaterNlpOptions::default()).unwrap();
        let gap = bracket(
            &format!("pumped two-loop {f:?}"),
            bound.lower_bound,
            sol.total_power,
        );
        assert!(gap < 0.02, "{gap}");
    }
}

/// With the speed capped below what the floor needs, the relaxation is
/// already infeasible: a certificate, where POUNCE's report is local.
#[test]
fn an_unreachable_floor_is_certified_infeasible() {
    let err =
        pump_energy_lower_bound(&pumped(), &problem(0.8), WaterFlowOptions::default()).unwrap_err();
    assert!(matches!(err, WaterFlowError::Infeasible(_)), "{err}");
}

/// The feature tour: a PRV, a check valve, a tank, and an emitter.
#[test]
#[cfg_attr(
    not(feature = "pounce"),
    ignore = "NC and NCD need the `pounce` feature"
)]
fn the_bound_covers_the_feature_tour() {
    let net = read_inp(&fixture("feature_tour.inp")).unwrap().network;
    let snap = HydraulicSnapshot::build(&net, 0, ResistanceOptions::default()).unwrap();
    let problem = PumpEnergyProblem {
        efficiency: EfficiencyModel::Constant(0.75),
        min_pressure: 79.0,
        floor_at_demand_only: false,
        pressure_overrides: vec![("Hill Top".into(), 60.0), ("J22".into(), 20.0)],
        speeds: vec![PumpSpeedRange {
            pump: "PU9".into(),
            min: 0.3,
            max: 1.5,
        }],
    };
    let bound = pump_energy_lower_bound(&snap, &problem, WaterFlowOptions::default()).unwrap();
    let sol = optimize_pump_energy(
        &snap,
        NlpFormulation::Nc,
        &problem,
        WaterNlpOptions::default(),
    )
    .unwrap();
    bracket("feature tour", bound.lower_bound, sol.total_power);
}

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

fn schedule_problem(prices: EnergyPrices, recover: bool) -> PumpScheduleProblem {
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
        prices,
        tanks_recover: recover,
        ..PumpScheduleProblem::default()
    }
}

#[test]
#[cfg_attr(
    not(feature = "pounce"),
    ignore = "NC and NCD need the `pounce` feature"
)]
fn the_bound_brackets_pump_schedules() {
    let net = read_inp(NETWORK).unwrap().network;
    for (label, prices, recover) in [
        ("flat", EnergyPrices::Unit, true),
        (
            "priced",
            EnergyPrices::PerPeriod(vec![1.0, 10.0, 1.0, 10.0]),
            true,
        ),
        ("draining", EnergyPrices::Unit, false),
    ] {
        let p = schedule_problem(prices, recover);
        let bound = pump_schedule_lower_bound(&net, &p, WaterFlowOptions::default())
            .unwrap_or_else(|e| panic!("{label}: {e}"));
        let best = [NlpFormulation::Nc, NlpFormulation::Ncd]
            .into_iter()
            .map(|f| {
                optimize_pump_schedule(&net, f, &p, WaterNlpOptions::default())
                    .unwrap_or_else(|e| panic!("{label} {f:?}: {e}"))
                    .cost
            })
            .fold(f64::INFINITY, f64::min);
        let gap = bracket(&format!("schedule {label}"), bound.lower_bound, best);
        // With the tank's inflow range per period the envelope is tight
        // enough to certify these schedules within 15 %. A draining tank
        // needs no pumping, and the bound is zero alongside the optimum.
        if recover {
            assert!(gap < 0.15, "{label}: gap {gap}");
        }
    }
}
