//! Physical terminal selection, restored voltage control and voltage-only demand.
#![cfg(feature = "contingency")]

use powerio::{
    network::LoadVoltageModel, BalancedNetwork, Branch, Bus, BusId, BusType, Generator, Load,
};
use tellegen::contingency::{
    ac::{AcScreenOptions, AcScreener, CpfOptions, QLimit, QLimits},
    parse_mon, Basis, ContingencyList,
};

const A: BusId = BusId(81);
const B: BusId = BusId(913);

fn pair(p: f64, q: f64, r: f64, pv: bool) -> BalancedNetwork {
    let buses = vec![
        Bus::new(A, BusType::Ref, 345.),
        Bus::new(B, if pv { BusType::Pv } else { BusType::Pq }, 345.),
    ];
    let mut net =
        BalancedNetwork::in_memory("parallel", 100., buses, vec![Branch::new(A, B, r, 0.2); 2]);
    let mut g = Generator::new(A);
    g.pg = p;
    g.pmax = 200.;
    g.qmin = -200.;
    g.qmax = 200.;
    net.generators_mut().push(g);
    net.loads_mut().push(Load::new(B, p, q));
    net
}

fn events(line: &str) -> ContingencyList {
    ContingencyList::parse_con(&format!("CONTINGENCY 'event'\n{line}\nEND\nEND\n")).unwrap()
}

fn study(net: &BalancedNetwork) -> (AcScreener, AcScreenOptions) {
    let mut o = AcScreenOptions::default();
    o.pf.tolerance = 1e-10;
    o.pf.q_limits = QLimits::Immediately;
    let screen = AcScreener::from_network(net, Basis::Setpoints, &o.pf).unwrap();
    (screen, o)
}

fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 2e-5, "{a} != {b}");
}

// Positive voltage root for identical parallel lines and a unit source.
fn voltage(p: f64, q: f64, r: f64, n: f64) -> f64 {
    let d = (p * r + 0.2 * q) / n;
    let h = (0.2 * p - q * r) / n;
    (0.5 - d + 0.5 * (1. - 4. * d - 4. * h * h).sqrt()).sqrt()
}

#[test]
fn reversed_members_use_the_power_at_the_selected_terminal() {
    let (monitor, notes) =
        parse_mon("MONITOR INTERFACE 'net' RATING 20 MW\n81 913 1\n913 81 2\nEND\nEND\n").unwrap();
    assert!(notes.is_empty());
    let named=ContingencyList::parse_con(
      "CONTINGENCY 'one'\nOPEN LINE FROM BUS 81 TO BUS 913 CKT 1\nEND\nCONTINGENCY 'two'\nOPEN LINE FROM BUS 81 TO BUS 913 CKT 2\nEND\nEND\n"
    ).unwrap();
    for r in [0., 0.04] {
        let (s, mut o) = study(&pair(50., 10., r, false));
        o.monitored = Some(s.monitored(&monitor, &Default::default()).unwrap());
        // Each forward member draws the receiving demand plus its
        // resistive loss. A reversed member contributes the withdrawal.
        let loss = |n: f64| {
            100. * r * (0.5_f64.powi(2) + 0.1_f64.powi(2)) / (n * voltage(0.5, 0.1, r, n)).powi(2)
        };
        let expected = [-50., 50. + loss(1.)];
        let index = usize::from(r > 0.);
        let serial = s.screen_all(&o).unwrap();
        let parallel = s.screen_all_parallel(&o, 1).unwrap();
        assert_eq!(
            serde_json::to_value(&serial).unwrap(),
            serde_json::to_value(&parallel).unwrap()
        );
        let row = &serial.interfaces[0];
        near(row.pre_mw, loss(2.));
        near(row.worst_mw.unwrap(), expected[index]);
        assert_eq!(row.worst_outage, Some(index + 1));
        assert_eq!(serial.interface_violations.len(), 2);
        for v in &serial.interface_violations {
            near(v.post_mw, expected[v.outage - 1]);
            near(v.post_loading.unwrap(), v.post_mw.abs() / 20.);
        }
        let report = s.screen_list_parallel(&named, &o, 1).unwrap();
        assert_eq!(report.interfaces[0].worst_case, Some(index));
        near(report.interfaces[0].worst_mw.unwrap(), expected[index]);
    }
}

#[test]
fn returning_a_regulator_recovers_its_setpoint_or_reports_a_finite_limit() {
    for high in [12., 100.] {
        let mut net = pair(60., 10., 0., true);
        let mut spare = Generator::new(B);
        spare.in_service = false;
        spare.pg = 15.;
        spare.pmax = 150.;
        spare.vg = 1.015;
        spare.qmin = -100.;
        spare.qmax = high;
        net.generators_mut().push(spare);
        let (s, o) = study(&net);
        for (action, n) in [
            ("ADD MACHINE 1 TO BUS 913", 2.),
            ("ADD MACHINE 1 TO BUS 913\nADD MACHINE 1 TO BUS 913", 2.),
            (
                "ADD MACHINE 1 TO BUS 913\nOPEN LINE FROM BUS 81 TO BUS 913 CKT 1",
                1.,
            ),
        ] {
            let named = events(action);
            let case = &named.cases()[0];
            let report = s.screen_list(&named, &o).unwrap();
            assert_eq!(report.cases[0].added_generators, [2]);
            let v = if high == 12. {
                voltage(0.45, -0.02, 0., n)
            } else {
                1.015
            };
            for d in [
                s.case_detail(case, &o).unwrap(),
                s.case_brute_force(case, &o).unwrap(),
            ] {
                assert!((d.voltages[1].vm - v).abs() < 1e-7);
                near(d.flows.iter().map(|row| row.p_to_mw).sum(), -45.);
                assert_eq!(d.at_limits.len(), usize::from(high == 12.));
                if let Some(row) = d.at_limits.first() {
                    assert_eq!((row.bus, row.limit), (913, QLimit::Max));
                    near(row.q_mvar, high);
                }
            }
            assert!((s.base().vm[1] - voltage(0.6, 0.1, 0., 2.)).abs() < 1e-7);
        }
    }
}

#[test]
fn pure_voltage_dependent_load_changes_keep_their_voltage_law() {
    let mut net = pair(40., 15., 0.02, false);
    net.loads_mut()[0].voltage_model = Some(LoadVoltageModel::Zip {
        p_constant_power: 0.,
        q_constant_power: 0.,
        p_constant_current: 30.,
        q_constant_current: 13.,
        p_constant_impedance: 10.,
        q_constant_impedance: 2.,
        v_nom: None,
        load_type: None,
        scaling: None,
    });
    net.loads_mut().push(Load::new(B, 15., 5.));
    net.generators_mut()[0].pg = 55.;
    let (s, o) = study(&net);
    let named = events("REMOVE LOAD 2 FROM BUS 913\nDECREASE BUS 913 LOAD BY 50 PERCENT");
    let case = &named.cases()[0];
    for d in [
        s.case_detail(case, &o).unwrap(),
        s.case_brute_force(case, &o).unwrap(),
    ] {
        let v = d.voltages[1].vm;
        near(
            -d.flows.iter().map(|r| r.p_to_mw).sum::<f64>(),
            0.5 * v * (30. + 10. * v),
        );
        near(
            -d.flows.iter().map(|r| r.q_to_mvar).sum::<f64>(),
            0.5 * v * (13. + 2. * v),
        );
    }
    let mixed = events("OPEN LINE FROM BUS 81 TO BUS 913 CKT 1\nREMOVE LOAD 1 FROM BUS 913");
    let event = &mixed.cases()[0];
    let d = s.case_detail(event, &o).unwrap();
    near(d.flows[0].p_to_mw, -15.);
    near(d.flows[0].q_to_mvar, -5.);
    assert!(s.continuation(event, &o, &CpfOptions::default()).is_err());
}
