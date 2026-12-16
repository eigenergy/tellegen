//! A reciprocal can overflow even when the requested loading ratio is finite.
#![cfg(feature = "contingency")]

use powerio::{BalancedNetwork, Branch, Bus, BusId, BusType, Generator, Load};
use tellegen::contingency::{
    engine::{BranchKey, Screener},
    parse_mon,
    report::ScreenOptions,
    Basis, ContingencyList, DcModel,
};

fn pair(p: f64) -> Screener {
    let (a, b) = (BusId(41), BusId(72));
    let buses = vec![
        Bus::new(a, BusType::Ref, 230.),
        Bus::new(b, BusType::Pq, 230.),
    ];
    let mut net =
        BalancedNetwork::in_memory("pair", 100., buses, vec![Branch::new(a, b, 0., 0.2); 2]);
    let mut g = Generator::new(a);
    g.pg = p;
    g.pmax = 100.;
    net.generators_mut().push(g);
    net.loads_mut().push(Load::new(b, p, 0.));
    let mut model = DcModel::from_network(&net).unwrap();
    model.rate[0].fill(1e-310);
    Screener::new(model, Basis::Setpoints).unwrap()
}

#[test]
fn a_finite_ratio_is_used_even_when_the_inverse_rating_overflows() {
    let s = pair(1e-4);
    let mut o = ScreenOptions::default();
    o.threshold = 1.1e304;
    let report = s.screen_all(&o).unwrap();
    assert!(report.violations.is_empty());
    for row in &report.outages {
        assert!((row.worst_loading.unwrap() / 1e304 - 1.).abs() < 1e-12);
    }
    let detail = s.outage_detail(&BranchKey::Row(1), &o).unwrap();
    assert!((detail.flows[0].post_loading.unwrap() / 1e304 - 1.).abs() < 1e-12);
    let (mon, _) =
        parse_mon("MONITOR INTERFACE 'sum' RATING 10 MW\n41 72 1\n41 72 2\nEND\nEND\n").unwrap();
    let mut resolved = s.monitored(&mon, &Default::default()).unwrap();
    resolved.interfaces[0].rating_mw = Some(1e-308);
    o.monitored = Some(resolved);
    assert!(s.screen_all(&o).unwrap().interface_violations.is_empty());
    o.threshold = 0.9e304;
    let report = s.screen_all(&o).unwrap();
    assert_eq!(report.interface_violations.len(), 2);
    for v in report.interface_violations {
        assert!((v.post_loading.unwrap() / 1e304 - 1.).abs() < 1e-12);
    }
}

#[test]
fn unrepresentable_ratios_keep_the_power_and_violation_in_every_view() {
    let s = pair(40.);
    let mut o = ScreenOptions::default();
    o.flow_table = Some(true);
    let report = s.screen_all(&o).unwrap();
    assert_eq!(report.violations.len(), 2);
    for row in &report.lines {
        assert_eq!(row.pre_loading, None);
    }
    for (i, row) in report.monitored.iter().enumerate() {
        assert_eq!(row.pre_loading, None);
        assert_eq!(row.post_loading(1 - i), None);
        assert!((row.post_mw[1 - i].unwrap() - 40.).abs() < 1e-9);
    }
    let detail = s.outage_detail(&BranchKey::Row(1), &o).unwrap();
    assert_eq!(detail.flows[0].post_loading, None);
    let cases = ContingencyList::parse_con(
        "CONTINGENCY 'open'\nOPEN LINE FROM BUS 41 TO BUS 72 CKT 1\nEND\nEND\n",
    )
    .unwrap();
    let list = s.screen_list(&cases, &o).unwrap();
    assert_eq!(list.violations.len(), 1);
    assert!(list.lines.iter().all(|r| r.pre_loading.is_none()));
    let (mon, _) =
        parse_mon("MONITOR INTERFACE 'sum' RATING 10 MW\n41 72 1\n41 72 2\nEND\nEND\n").unwrap();
    let mut resolved = s.monitored(&mon, &Default::default()).unwrap();
    resolved.interfaces[0].rating_mw = Some(1e-308);
    o.monitored = Some(resolved);
    let report = s.screen_all(&o).unwrap();
    assert_eq!(report.interfaces[0].pre_loading, None);
    assert_eq!(report.interfaces[0].worst_loading, None);
    assert_eq!(report.interface_violations.len(), 2);
    assert!(report
        .interface_violations
        .iter()
        .all(|r| r.post_loading.is_none()));
}
