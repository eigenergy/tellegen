//! Control switching, ranking and failed operating-point edits on a two-line case.
#![cfg(feature = "contingency")]

use powerio::{BalancedNetwork, Branch, Bus, BusId, BusType, Generator, Load};
use tellegen::contingency::{
    ac::{
        AcModel, AcScreenOptions, AcScreener, CpfOptions, CpfStop, QLimit, QLimits, Slack,
        Switching,
    },
    engine::{BranchKey, Screener},
    report::{ScreenOptions, ScreenReport},
    BaseFlows, Basis, ContingencyList, DcModel, FlowBase, Losses,
};

fn pair() -> BalancedNetwork {
    let (a, b) = (BusId(41), BusId(72));
    let buses = vec![
        Bus::new(a, BusType::Ref, 230.),
        Bus::new(b, BusType::Pv, 230.),
    ];
    let mut net =
        BalancedNetwork::in_memory("pair", 100., buses, vec![Branch::new(a, b, 0., 0.2); 2]);
    let mut slack = Generator::new(a);
    slack.pg = 50.;
    slack.pmax = 100.;
    slack.qmin = -100.;
    slack.qmax = 100.;
    let mut unit = Generator::new(b);
    unit.pg = 10.;
    unit.pmax = 50.;
    unit.qmin = -100.;
    unit.qmax = 12.;
    net.generators_mut().extend([slack, unit]);
    net.loads_mut().push(Load::new(b, 60., 10.));
    net
}

fn openings() -> ContingencyList {
    ContingencyList::parse_con(
        "CONTINGENCY 'one'\nOPEN LINE FROM BUS 41 TO BUS 72 CKT 1\nEND\nCONTINGENCY 'two'\nOPEN LINE FROM BUS 41 TO BUS 72 CKT 2\nEND\nEND\n"
    ).unwrap()
}

#[test]
fn a_controlled_path_can_reach_a_reactive_limit_that_a_frozen_diagnostic_exceeds() {
    let net = pair();
    let names = openings();
    let case = &names.cases()[0];
    for mode in [QLimits::Immediately, QLimits::AfterMismatch(1e-4)] {
        for switching in [Switching::All, Switching::OneAtATime] {
            let mut o = AcScreenOptions::default();
            o.pf.q_limits = mode;
            o.pf.q_switching = switching;
            o.pf.tolerance = 1e-10;
            let s = AcScreener::from_network(&net, Basis::Setpoints, &o.pf).unwrap();
            let mut cfg = CpfOptions::default();
            let path = s.continuation(case, &o, &cfg).unwrap();
            assert_eq!(path.trace.controlled_stop, CpfStop::ReachedTarget);
            let physical = path.detail.unwrap();
            assert_eq!(physical.at_limits[0].limit, QLimit::Max);
            assert!((physical.at_limits[0].q_mvar - 12.).abs() < 2e-5);
            let direct = s.outage_detail(&BranchKey::Row(1), &o).unwrap();
            // At Qmax the bus consumes 50 MW and exports 2 MVAr.
            // The unit-source voltage polynomial in u=|V|² is
            // u² + (2xQ - 1)u + x²(P²+Q²) = 0.
            let v = physical.voltages[1].vm;
            assert!(v < 1. && v > 0.95);
            let u = v * v;
            assert!((u * u - 1.008 * u + 0.04 * (0.25 + 0.0004)).abs() < 1e-7);
            assert!((direct.voltages[1].vm - v).abs() < 1e-7);
            cfg.max_controlled_steps = 0;
            let diagnostic = s.continuation(case, &o, &cfg).unwrap();
            assert_eq!(diagnostic.trace.controlled_stop, CpfStop::StepLimit);
            assert!(diagnostic.trace.arc_reached_one);
            assert_eq!(diagnostic.trace.beyond_limits, 1);
            assert!(diagnostic.detail.is_none());
            assert_eq!(s.base().q_limit[1], QLimit::Free);
            o.pf.slack = Slack::Distributed;
            assert!(s.continuation(case, &o, &cfg).is_err());
        }
    }
}

#[test]
fn a_prefilter_follows_the_selected_emergency_overrides_in_every_slice() {
    let net = pair();
    let mut model = AcModel::from_network(&net).unwrap();
    model.branches.rate[0].fill(f64::INFINITY);
    model.branches.rate[1] = vec![4., 0.4];
    let mut o = AcScreenOptions::default();
    o.prefilter = Some(0.5);
    let s = AcScreener::new(model, Basis::Setpoints, &o.pf).unwrap();
    // Opening the first line leaves 50 MW on a 40 MVA branch.
    // Opening the second leaves the 400 MVA one.
    let sweep = s.screen_all(&o).unwrap();
    assert_eq!((sweep.screened, sweep.prefiltered), (1, 1));
    let names = openings();
    for index in 0..2 {
        let n = usize::from(index == 0);
        let one = s.screen_range(&o, index, 1).unwrap();
        let case = s.screen_list_range(&names, &o, index, 1).unwrap();
        assert_eq!((one.screened, one.prefiltered), (n, 1 - n));
        assert_eq!((case.screened, case.prefiltered), (n, 1 - n));
    }
}

#[test]
fn rejected_dc_edits_leave_the_committed_operating_point_intact() {
    let net = pair();
    let mut opts = ScreenOptions::default();
    opts.flow_table = Some(true);
    let mut rated = DcModel::from_network(&net).unwrap();
    rated.rate[0].fill(1.);
    let mut s = Screener::new(rated, Basis::Setpoints).unwrap();
    s.set_basis(Basis::Dispatch(vec![(2, 30.)])).unwrap();
    let state = |x: &Screener| serde_json::to_value(x.operating_point(&opts).unwrap()).unwrap();
    let before = state(&s);
    for flow in s.base_flows() {
        assert!((*flow - 0.15).abs() < 1e-10);
    }
    assert!(s.set_basis(Basis::Dispatch(vec![(3, 10.)])).is_err());
    assert!(s
        .set_base(BaseFlows::new(FlowBase::StatedAc, Losses::None))
        .is_err());
    assert_eq!(state(&s), before);
    let report = s.screen_all(&opts).unwrap();
    for (i, row) in report.monitored.iter().enumerate() {
        assert_eq!(row.post_loading(i), None);
        assert!((row.post_loading(1 - i).unwrap() - 0.3).abs() < 1e-10);
    }
    let mut old = serde_json::to_value(&report).unwrap();
    for field in ["rating", "base_flows"] {
        old.as_object_mut().unwrap().remove(field);
    }
    let decoded: ScreenReport = serde_json::from_value(old).unwrap();
    assert!(decoded.rating.is_none() && decoded.base_flows.is_none());
    assert_eq!(decoded.monitored[0].post_mw, report.monitored[0].post_mw);
}
