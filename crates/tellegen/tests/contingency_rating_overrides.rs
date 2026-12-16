//! A caller can adjust a prepared rating without re-importing the network.
#![cfg(feature = "contingency")]

use powerio::{BalancedNetwork, Branch, Bus, BusId, BusType, Generator, Load};
use tellegen::contingency::{
    ac::{AcModel, AcScreenOptions, AcScreener},
    engine::Screener,
    report::ScreenOptions,
    Basis, DcModel,
};

fn pair() -> BalancedNetwork {
    let (a, b) = (BusId(41), BusId(72));
    let buses = vec![
        Bus::new(a, BusType::Ref, 230.),
        Bus::new(b, BusType::Pq, 230.),
    ];
    let mut net =
        BalancedNetwork::in_memory("pair", 100., buses, vec![Branch::new(a, b, 0., 0.2); 2]);
    let mut g = Generator::new(a);
    g.pg = 40.;
    g.pmax = 100.;
    net.generators_mut().push(g);
    net.loads_mut().push(Load::new(b, 40., 10.));
    net
}

#[test]
fn invalid_dc_rating_overrides_fail_before_the_study_can_index_them() {
    let net = pair();
    for set in 0..3 {
        for invalid in [f64::NEG_INFINITY, -0.1, f64::NAN, f64::MAX] {
            let mut model = DcModel::from_network(&net).unwrap();
            model.rate[set][1] = invalid;
            assert!(
                Screener::new(model, Basis::Setpoints).is_err(),
                "{set}: {invalid}"
            );
        }
        for n in [1, 3] {
            let mut model = DcModel::from_network(&net).unwrap();
            model.rate[set].resize(n, 1.);
            assert!(
                Screener::new(model, Basis::Setpoints).is_err(),
                "{set}: {n} rows"
            );
        }
    }
}

#[test]
fn invalid_ac_rating_overrides_fail_before_the_study_can_index_them() {
    let net = pair();
    let opts = AcScreenOptions::default();
    for set in 0..3 {
        for invalid in [f64::NEG_INFINITY, -0.1, f64::NAN, f64::MAX] {
            let mut model = AcModel::from_network(&net).unwrap();
            model.branches.rate[set][1] = invalid;
            assert!(
                AcScreener::new(model, Basis::Setpoints, &opts.pf).is_err(),
                "{set}: {invalid}"
            );
        }
        for n in [1, 3] {
            let mut model = AcModel::from_network(&net).unwrap();
            model.branches.rate[set].resize(n, 1.);
            assert!(
                AcScreener::new(model, Basis::Setpoints, &opts.pf).is_err(),
                "{set}: {n} rows"
            );
        }
    }
}

#[test]
fn an_overridden_zero_limit_stays_binding_even_with_the_prefilter() {
    let net = pair();
    let rates = std::array::from_fn(|_| vec![0., f64::INFINITY]);
    let mut dc = DcModel::from_network(&net).unwrap();
    dc.rate = rates.clone();
    let screen = Screener::new(dc, Basis::Setpoints).unwrap();
    let report = screen.screen_all(&ScreenOptions::default()).unwrap();
    assert_eq!(report.violations.len(), 1);
    assert_eq!(report.violations[0].line, 1);
    assert!(report.violations[0].post_loading.is_none());

    let mut model = AcModel::from_network(&net).unwrap();
    model.branches.rate = rates;
    let mut opts = AcScreenOptions::default();
    opts.prefilter = Some(1e5);
    let ac = AcScreener::new(model, Basis::Setpoints, &opts.pf).unwrap();
    let report = ac.screen_all(&opts).unwrap();
    assert_eq!(report.prefiltered, 0);
    assert_eq!(report.violations.len(), 1);
    assert_eq!(report.violations[0].line, 1);
    assert!(report.violations[0].post_loading.is_none());
}
