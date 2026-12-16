//! Voltage boundaries, load identities and reactive sharing on synthetic grids.
#![cfg(feature = "contingency")]

use powerio::network::LoadVoltageModel;
use powerio::{BalancedNetwork, Branch, Bus, BusId, BusType, Generator, Load};
use tellegen::contingency::{
    ac::{AcModel, AcScreenOptions, AcScreener, CpfOptions, QLimits, VoltageBand, VoltageIssue},
    engine::BranchKey,
    Basis, ContingencyList,
};

const A: BusId = BusId(81);
const B: BusId = BusId(913);

fn pair(p: f64, q: f64, r: f64, x: f64, pv: bool) -> BalancedNetwork {
    let buses = vec![
        Bus::new(A, BusType::Ref, 345.),
        Bus::new(B, if pv { BusType::Pv } else { BusType::Pq }, 345.),
    ];
    let mut net =
        BalancedNetwork::in_memory("parallel", 100., buses, vec![Branch::new(A, B, r, x); 2]);
    let mut g = Generator::new(A);
    g.pg = p;
    g.pmax = 200.;
    g.qmin = -200.;
    g.qmax = 200.;
    net.generators_mut().push(g);
    net.loads_mut().push(Load::new(B, p, q));
    net
}

#[test]
fn voltage_bands_and_maximum_changes_are_strict_and_minimum_changes_include_ties() {
    for q in [20., -30.] {
        let net = pair(40., q, 0., 0.3, false);
        let mut o = AcScreenOptions::default();
        o.pf.tolerance = 1e-10;
        let screen = AcScreener::from_network(&net, Basis::Setpoints, &o.pf).unwrap();
        let detail = screen.outage_detail(&BranchKey::Row(1), &o).unwrap();
        let v = detail.voltages.iter().find(|r| r.bus == 913).unwrap().vm;
        let before = screen.base().vm[1];
        let delta = (before - v).abs();
        assert!(delta > 0.01);
        let low = v < before;
        let issue = if low {
            VoltageIssue::Low
        } else {
            VoltageIssue::High
        };
        let band = |limit| {
            if low {
                VoltageBand::Fixed {
                    low: limit,
                    high: 1.5,
                }
            } else {
                VoltageBand::Fixed {
                    low: 0.5,
                    high: limit,
                }
            }
        };
        let check = |opts: &AcScreenOptions, expected: Option<VoltageIssue>| {
            let serial = screen.screen_all(opts).unwrap();
            let parallel = screen.screen_all_parallel(opts, 1).unwrap();
            assert_eq!(
                serde_json::to_value(&serial).unwrap(),
                serde_json::to_value(&parallel).unwrap()
            );
            assert_eq!(serial.screened, 2);
            assert_eq!(
                serial.voltage_violations.len(),
                2 * usize::from(expected.is_some())
            );
            for row in &serial.voltage_violations {
                assert_eq!(Some(row.issue), expected);
                assert_eq!(row.bus, 913);
                assert_eq!(row.vm, v);
            }
        };
        o.voltage = band(v);
        check(&o, None);
        o.voltage = band(if low { v.next_down() } else { v.next_up() });
        check(&o, None);
        o.voltage = band(if low { v.next_up() } else { v.next_down() });
        for cutoff in [delta.next_down(), delta, delta.next_up()] {
            o.min_voltage_change = Some(cutoff);
            check(&o, (cutoff <= delta).then_some(issue));
        }
        o.voltage = VoltageBand::Off;
        for cutoff in [delta.next_down(), delta, delta.next_up()] {
            o.max_voltage_change = Some(cutoff);
            check(&o, (cutoff < delta).then_some(VoltageIssue::Change));
        }
    }
}

fn list(action: &str) -> ContingencyList {
    ContingencyList::parse_con(&format!("CONTINGENCY 'event'\n{action}\nEND\nEND\n")).unwrap()
}

#[test]
fn named_load_actions_retain_the_surviving_voltage_coefficients() {
    let mut net = pair(40., 15., 0.02, 0.3, false);
    net.loads_mut()[0].voltage_model = Some(LoadVoltageModel::Zip {
        p_constant_power: 10.,
        q_constant_power: 5.,
        p_constant_current: 20.,
        q_constant_current: 8.,
        p_constant_impedance: 10.,
        q_constant_impedance: 2.,
        v_nom: None,
        load_type: None,
        scaling: None,
    });
    net.loads_mut().push(Load::new(B, 15., 5.));
    net.generators_mut()[0].pg = 55.;
    let mut opts = AcScreenOptions::default();
    opts.pf.tolerance = 1e-10;
    let screen = AcScreener::from_network(&net, Basis::Setpoints, &opts.pf).unwrap();
    for (action, zip, flat, removed) in [
        ("REMOVE LOAD 1 FROM BUS 913", 0., 1., vec![1]),
        ("REMOVE LOAD 2 FROM BUS 913", 1., 0., vec![2]),
        ("REMOVE LOAD FROM BUS 913", 0., 0., vec![1, 2]),
        (
            "REMOVE LOAD 1 FROM BUS 913\nREMOVE LOAD 1 FROM BUS 913",
            0.,
            1.,
            vec![1],
        ),
        (
            "OPEN LINE FROM BUS 81 TO BUS 913 CKT 1\nREMOVE LOAD 1 FROM BUS 913",
            0.,
            1.,
            vec![1],
        ),
        (
            "REMOVE LOAD 1 FROM BUS 913\nINCREASE BUS 913 LOAD BY 10 MW",
            0.,
            5. / 3.,
            vec![1],
        ),
        (
            "REMOVE LOAD 2 FROM BUS 913\nDECREASE BUS 913 LOAD BY 50 PERCENT",
            0.5,
            0.,
            vec![2],
        ),
    ] {
        let events = list(action);
        let event = &events.cases()[0];
        let serial = screen.screen_list(&events, &opts).unwrap();
        let parallel = screen.screen_list_parallel(&events, &opts, 1).unwrap();
        assert_eq!(
            serde_json::to_value(&serial).unwrap(),
            serde_json::to_value(&parallel).unwrap()
        );
        assert_eq!(serial.cases[0].loads, removed);
        assert!(screen
            .continuation(event, &opts, &CpfOptions::default())
            .is_err());
        for detail in [
            screen.case_detail(event, &opts).unwrap(),
            screen.case_brute_force(event, &opts).unwrap(),
        ] {
            let v = detail.voltages.iter().find(|r| r.bus == 913).unwrap().vm;
            let p = (10. + 20. * v + 10. * v * v) * zip + 15. * flat;
            let q = (5. + 8. * v + 2. * v * v) * zip + 5. * flat;
            let lines = if action.starts_with("OPEN") { 1 } else { 2 };
            assert_eq!(detail.flows.len(), lines);
            for row in detail.flows {
                assert!((row.p_to_mw * lines as f64 + p).abs() < 2e-5);
                assert!((row.q_to_mvar * lines as f64 + q).abs() < 2e-5);
            }
            // With unit source voltage, each receiving-end KCL solution
            // satisfies |V|² = ||V|² + conj(Z) S / C|².
            let re = v * v + (0.02 * p + 0.3 * q) / (100. * lines as f64);
            let im = (0.02 * q - 0.3 * p) / (100. * lines as f64);
            assert!((re.hypot(im) - v).abs() < 1e-7 && v > 0.9);
        }
    }
}

#[test]
fn an_idle_partner_supplies_the_balance_after_a_finite_q_limit() {
    let mut net = pair(60., 10., 0., 0.2, true);
    net.generators_mut()[0].pg = 50.;
    for (p, lo, hi) in [(10., f64::NEG_INFINITY, 3.), (0., -2., f64::INFINITY)] {
        let mut unit = Generator::new(B);
        unit.pg = p;
        unit.pmax = 80.;
        unit.qmin = lo;
        unit.qmax = hi;
        net.generators_mut().push(unit);
    }
    for by_plant in [false, true] {
        for mode in [QLimits::Immediately, QLimits::AfterMismatch(1e-4)] {
            let mut model = AcModel::from_network(&net).unwrap();
            model.share_by_rmpct = by_plant;
            let mut opts = AcScreenOptions::default();
            opts.pf.q_limits = mode;
            opts.pf.tolerance = 1e-10;
            let screen = AcScreener::new(model, Basis::Setpoints, &opts.pf).unwrap();
            let base = screen.base();
            let reactive = |x: f64| 10. + 100. / x * (1. - (1_f64 - (0.5 * x).powi(2)).sqrt());
            assert!((base.qg[1] * 100. - 3.).abs() < 2e-5);
            assert!((base.qg[2] * 100. - (reactive(0.1) - 3.)).abs() < 2e-5);
            let post = screen.outage_detail(&BranchKey::Row(1), &opts).unwrap();
            assert!(post.at_limits.is_empty() && post.beyond_limits.is_empty());
            assert!((post.flows[0].q_to_mvar + 10. - reactive(0.2)).abs() < 2e-5);
            assert!((post.voltages[1].vm - 1.).abs() < 1e-7);
        }
    }
}
