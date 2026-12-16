//! Reactive limits must round-trip when just one side is bounded.
#![cfg(feature = "contingency")]
use powerio::{BalancedNetwork, Branch, Bus, BusId, BusType, Generator, Load};
use tellegen::contingency::{
    ac::{AcContingencyDetail, AcScreenOptions, AcScreener, QLimits},
    engine::BranchKey,
    Basis,
};

fn pair(demand: f64, low: f64, high: f64) -> BalancedNetwork {
    let a = BusId(81);
    let b = BusId(913);
    let buses = vec![
        Bus::new(a, BusType::Ref, 230.),
        Bus::new(b, BusType::Pv, 230.),
    ];
    let mut grid =
        BalancedNetwork::in_memory("parallel", 100., buses, vec![Branch::new(a, b, 0., 0.2); 2]);
    let mut slack = Generator::new(a);
    slack.pg = 50.;
    slack.pmax = 100.;
    let mut unit = Generator::new(b);
    unit.pg = 10.;
    unit.pmax = 80.;
    unit.qmin = low;
    unit.qmax = high;
    grid.generators_mut().extend([slack, unit]);
    grid.loads_mut().push(Load::new(b, 60., demand));
    grid
}

#[test]
fn missing_reactive_bound_survives_the_detail_report() {
    for (demand, low, high) in [(10., f64::NEG_INFINITY, 12.), (-20., -17., f64::INFINITY)] {
        let net = pair(demand, low, high);
        for mode in [QLimits::Ignore, QLimits::Immediately] {
            let mut opts = AcScreenOptions::default();
            opts.pf.q_limits = mode;
            let screen = AcScreener::from_network(&net, Basis::Setpoints, &opts.pf).unwrap();
            let detail = screen.outage_detail(&BranchKey::Row(1), &opts).unwrap();
            let text = serde_json::to_string(&detail).unwrap();
            let restored: AcContingencyDetail =
                serde_json::from_str(&text).unwrap_or_else(|error| panic!("{error} in {text}"));
            let rows = if mode == QLimits::Ignore {
                &restored.beyond_limits
            } else {
                &restored.at_limits
            };
            assert_eq!(rows.len(), 1);
            let row = &rows[0];
            assert_eq!(row.bus, 913);
            assert_eq!((row.q_min_mvar, row.q_max_mvar), (low, high));
            // A 50 MW transfer at unit voltage through x=0.2 absorbs
            // 500 * (1 - cos(delta)) MVAr at the receiving generator.
            let required = demand + 500. * (1. - (1_f64 - 0.1 * 0.1).sqrt());
            let expected = if mode == QLimits::Ignore {
                required
            } else {
                required.clamp(low, high)
            };
            assert!((row.q_mvar - expected).abs() < 2e-5);
        }
    }
}

#[test]
fn only_the_opposite_reactive_limit_can_be_null() {
    use serde_json::{from_value, json};
    use tellegen::contingency::ac::LimitRow;
    let valid = json!({"bus":913,"limit":"max","q_mvar":0.0,"q_min_mvar":0.0,"q_max_mvar":0.0});
    let row = from_value::<LimitRow>(valid.clone()).unwrap();
    assert_eq!((row.q_min_mvar, row.q_max_mvar), (0., 0.));
    for (key, value) in [
        ("limit", json!("free")),
        ("q_mvar", json!(null)),
        ("q_min_mvar", json!(1.)),
        ("q_max_mvar", json!(null)),
    ] {
        let mut invalid = valid.clone();
        invalid[key] = value;
        assert!(from_value::<LimitRow>(invalid).is_err());
    }
    let mut lower = valid.clone();
    lower["limit"] = json!("min");
    lower["q_min_mvar"] = json!(null);
    assert!(from_value::<LimitRow>(lower).is_err());
    let mut missing = valid;
    missing.as_object_mut().unwrap().remove("q_min_mvar");
    assert!(from_value::<LimitRow>(missing).is_err());
}
