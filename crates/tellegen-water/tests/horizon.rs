//! Compare the schedule and bound with volumes and energy calculated from
//! prescribed demands. The nominal hydraulic time step is one hour.

use powerio_water::inp::read_inp;
use powerio_water::WaterNetwork;
use tellegen_water::{
    optimize_pump_schedule, pump_schedule_lower_bound, EfficiencyModel, EnergyPrices,
    NlpFormulation, PumpEnergyProblem, PumpScheduleProblem, PumpSpeedRange,
};

const PUMP: &str = "[JUNCTIONS]
J 0 10 demand
[RESERVOIRS]
R 0
[PUMPS]
P R J HEAD C
[CURVES]
C 0 40
C 10 30
C 20 0
[OPTIONS]
UNITS LPS
[PATTERNS]
demand 1 0.5
tariff 1 4
[ENERGY]
GLOBAL PRICE 0.25
GLOBAL PATTERN tariff
[TIMES]
DURATION 1:23
[END]";

fn pump_problem() -> PumpScheduleProblem {
    PumpScheduleProblem {
        energy: PumpEnergyProblem {
            efficiency: EfficiencyModel::Constant(0.8),
            min_pressure: 20.0,
            speeds: vec![PumpSpeedRange {
                pump: "P".into(),
                min: 0.3,
                max: 1.2,
            }],
            ..Default::default()
        },
        prices: EnergyPrices::Network,
        water_costs: vec![("R".into(), 0.2)],
        ..Default::default()
    }
}

fn kwh(volume: f64, lift: f64) -> f64 {
    1_000.0 * 9.806_65 * volume * lift / (0.8 * 3_600_000.0)
}

fn close(actual: f64, expected: f64) {
    assert!((actual - expected).abs() < 1e-6, "{actual} vs {expected}");
}

/// The only supplier must lift every cubic metre to the 20 m floor. Both
/// the optimum and the relaxation attain that floor. At 1:00, flow halves
/// and price quadruples. No demand or energy accrues past the end.
#[test]
fn energy_and_water_cover_exactly_the_requested_seconds() {
    for (seconds, periods, first, last) in [
        (900, None, 900, 0),
        (4_980, None, 3_600, 1_380),
        (3_601, None, 3_600, 1),
        (0, Some(1), 3_600, 0),
        (4_980, Some(1), 3_600, 0),
        (4_980, Some(2), 3_600, 3_600),
    ] {
        let mut net = read_inp(PUMP).unwrap().network;
        net.times.duration = seconds;
        let problem = PumpScheduleProblem {
            periods,
            ..pump_problem()
        };
        let a = 0.010 * first as f64;
        let b = 0.005 * last as f64;
        let water = 0.2 * (a + b);
        let cost = water + 0.25 * kwh(a, 20.0) + kwh(b, 20.0);
        let bound = pump_schedule_lower_bound(&net, &problem, Default::default()).unwrap();
        close(bound.lower_bound, cost);
        #[cfg(feature = "pounce")]
        for f in [NlpFormulation::Nc, NlpFormulation::Ncd] {
            let sol = optimize_pump_schedule(&net, f, &problem, Default::default()).unwrap();
            assert_eq!(sol.step, 3_600);
            assert_eq!(sol.duration, first + last);
            assert_eq!(sol.periods.len(), if last == 0 { 1 } else { 2 });
            for (p, (start, length)) in sol.periods.iter().zip([(0, first), (3_600, last)]) {
                assert_eq!((p.time, p.duration), (start, length));
            }
            close(sol.energy_kwh, kwh(a + b, 20.0));
            close(sol.water_cost, water);
            close(sol.cost, cost);
        }
    }
}

fn reject(net: &WaterNetwork, problem: &PumpScheduleProblem, reason: &str) {
    let bound = pump_schedule_lower_bound(net, problem, Default::default()).unwrap_err();
    assert!(bound.to_string().contains(reason), "{bound}");
    for f in [NlpFormulation::Nc, NlpFormulation::Ncd] {
        let err = optimize_pump_schedule(net, f, problem, Default::default()).unwrap_err();
        assert_eq!(err, bound);
    }
}

#[test]
fn peak_charges_only_block_file_prices_and_efficiency_is_independent() {
    let mut problem = pump_problem();
    problem.water_costs.clear();
    problem.energy.efficiency = EfficiencyModel::Network;
    let text = PUMP.replace("[ENERGY]", "[ENERGY]\nGLOBAL EFFIC 50\nDEMAND CHARGE 7");
    let net = read_inp(&text).unwrap().network;
    reject(&net, &problem, "DEMAND CHARGE");

    // 36 and 6.9 m³ lifted 20 m at 50% efficiency. The same floor
    // is tight in the relaxation. The helper kwh() assumes 80%.
    let energy = kwh(36.0 + 6.9, 20.0) * 0.8 / 0.5;
    let cost = kwh(0.25 * 36.0 + 6.9, 20.0) * 0.8 / 0.5;
    let no_peak = read_inp(&text.replace("CHARGE 7", "CHARGE 0"))
        .unwrap()
        .network;
    for (network, prices, expected) in [
        (&net, EnergyPrices::Unit, energy),
        (&net, EnergyPrices::PerPeriod(vec![0.25, 1.0]), cost),
        (&no_peak, EnergyPrices::Network, cost),
    ] {
        problem.prices = prices;
        let bound = pump_schedule_lower_bound(network, &problem, Default::default()).unwrap();
        close(bound.lower_bound, expected);
        #[cfg(feature = "pounce")]
        for f in [NlpFormulation::Nc, NlpFormulation::Ncd] {
            let sol = optimize_pump_schedule(network, f, &problem, Default::default()).unwrap();
            close(sol.energy_kwh, energy);
            close(sol.cost, expected);
        }
    }
    problem.energy.efficiency = EfficiencyModel::Constant(0.8);
    let bound = pump_schedule_lower_bound(&no_peak, &problem, Default::default()).unwrap();
    close(bound.lower_bound, cost * 0.5 / 0.8);
}

#[test]
fn both_solvers_reject_empty_or_excessive_horizons_and_missing_prices() {
    let mut net = read_inp(PUMP).unwrap().network;
    let mut p = pump_problem();
    p.prices = EnergyPrices::PerPeriod(vec![1.0]);
    reject(&net, &p, "2 required, 1 supplied");
    p.prices = EnergyPrices::Unit;
    net.times.duration = 0;
    reject(&net, &p, "duration is zero");
    p.periods = Some(0);
    reject(&net, &p, "no periods");
    for n in [10_000_000, usize::MAX] {
        p.periods = Some(n);
        reject(&net, &p, "too long");
    }
    p.periods = None;
    net.times.duration = u64::MAX;
    reject(&net, &p, "too long");
    net.times.duration = 4_980;
    net.times.pattern_start = u64::MAX;
    reject(&net, &p, "too long");
}

#[test]
#[cfg(feature = "pounce")]
fn api_reports_seconds_and_can_read_older_schedules() {
    let args = serde_json::json!({"text": PUMP, "problem": pump_problem()}).to_string();
    let result = tellegen_water::api::call("schedule", &args, None).unwrap();
    let mut value: serde_json::Value = serde_json::from_str(&result).unwrap();
    assert_eq!(value["step"], 3_600);
    assert_eq!(value["duration"], 4_980);
    assert_eq!(value["periods"][0]["duration"], 3_600);
    assert_eq!(value["periods"][1]["duration"], 1_380);
    value.as_object_mut().unwrap().remove("duration");
    for period in value["periods"].as_array_mut().unwrap() {
        period.as_object_mut().unwrap().remove("duration");
    }
    let saved: tellegen_water::PumpScheduleSolution = serde_json::from_value(value).unwrap();
    assert_eq!(saved.duration, 0);
    assert!(saved.periods.iter().all(|p| p.duration == 0));
}

/// A 10 m diameter tank starts with 2 m of water, at head 17 m.
fn tank(control: &str) -> WaterNetwork {
    let text = PUMP
        .replace("J 0 10 demand", "J 0 5")
        .replace("P R J HEAD C", "P R T HEAD C")
        .replace(
            "[END]",
            &format!(
                "[TANKS]
T 15 2 0 10 10 0 *
[PIPES]
L T J 100 300 120 0 OPEN
{control}
[END]"
            ),
        );
    read_inp(&text).unwrap().network
}

/// When the pump closes at the start of the final period, it must already
/// have supplied all 24.9 m³. Its first-period lift is fixed at 17 m.
#[test]
fn timed_closure_requires_storage_for_the_partial_period() {
    for at in ["TIME 1", "CLOCKTIME 1:00 AM"] {
        let net = tank(&format!("[CONTROLS]\nLINK P CLOSED AT {at}"));
        let mut p = pump_problem();
        p.energy.min_pressure = 0.0;
        let cost = 0.2 * 24.9 + 0.25 * kwh(24.9, 17.0);
        let bound = pump_schedule_lower_bound(&net, &p, Default::default()).unwrap();
        // The relaxation may understate the pump energy, but the required
        // volume (and thus water cost alone) follows from exact balances.
        assert!(bound.lower_bound <= cost + 1e-6);
        let water_only = PumpScheduleProblem {
            prices: EnergyPrices::PerPeriod(vec![0.0, 0.0]),
            ..p.clone()
        };
        let water = pump_schedule_lower_bound(&net, &water_only, Default::default()).unwrap();
        close(water.lower_bound, 0.2 * 24.9);
        #[cfg(feature = "pounce")]
        for f in [NlpFormulation::Nc, NlpFormulation::Ncd] {
            let sol = optimize_pump_schedule(&net, f, &p, Default::default()).unwrap();
            let heads = &sol.tanks[0].heads;
            close(heads[1], 17.0 + 6.9 / (25.0 * std::f64::consts::PI));
            close(heads[2], 17.0);
            close(sol.periods[1].speeds[0].1, 0.0);
            close(sol.energy_kwh, kwh(24.9, 17.0));
            close(sol.cost, cost);
            assert!(sol.max_tank_residual < 1e-6);
        }
    }
}

/// Even at half price, charging the shorter period as a full hour would
/// make it more expensive per m³. With the correct weights the cheapest
/// feasible plan pumps all 24.9 m³ at the lower price and lower tank head.
#[test]
#[cfg(feature = "pounce")]
fn partial_period_cost_changes_the_optimal_pumping_decision() {
    let net = tank("");
    let mut p = pump_problem();
    p.energy.min_pressure = 0.0;
    p.prices = EnergyPrices::PerPeriod(vec![1.0, 0.5]);
    let lift = 17.0 - 18.0 / (25.0 * std::f64::consts::PI);
    let expected = 0.2 * 24.9 + 0.5 * kwh(24.9, lift);
    let bound = pump_schedule_lower_bound(&net, &p, Default::default()).unwrap();
    assert!(bound.lower_bound <= expected + 1e-6);
    for f in [NlpFormulation::Nc, NlpFormulation::Ncd] {
        let sol = optimize_pump_schedule(&net, f, &p, Default::default()).unwrap();
        close(sol.tanks[0].heads[1], lift);
        close(sol.tanks[0].heads[2], 17.0);
        close(sol.energy_kwh, kwh(24.9, lift));
        close(sol.cost, expected);
        close(sol.water_cost, 0.2 * 24.9);
        assert!(sol.max_tank_residual < 1e-6);
    }
}
