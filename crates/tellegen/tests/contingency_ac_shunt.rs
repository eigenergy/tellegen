//! A shunt can meet its own limit even when its bus has no machine.
#![cfg(feature = "contingency")]

use powerio::network::{ShuntBlock, SwitchedShuntControl, SwitchedShuntMode};
use powerio::{BalancedNetwork, Branch, Bus, BusId, BusType, Generator, Load, Shunt};
use tellegen::contingency::{
    ac::{AcScreenOptions, AcScreener, Adjust, QLimit},
    engine::BranchKey,
    Basis,
};

fn pair(p: f64, q: f64) -> BalancedNetwork {
    let (a, b) = (BusId(81), BusId(913));
    let buses = vec![
        Bus::new(a, BusType::Ref, 345.),
        Bus::new(b, BusType::Pq, 345.),
    ];
    let mut net = BalancedNetwork::in_memory(
        "parallel",
        100.,
        buses,
        vec![Branch::new(a, b, 0., 0.35); 2],
    );
    let mut machine = Generator::new(a);
    machine.pg = p;
    machine.pmax = 200.;
    net.generators_mut().push(machine);
    net.loads_mut().push(Load::new(b, p, q));
    let mut shunt = Shunt::new(b, 0., 0.);
    shunt.control = Some(SwitchedShuntControl::new(
        SwitchedShuntMode::Continuous,
        1.,
        1.,
        vec![ShuntBlock::new(12, 2.5)],
    ));
    net.shunts_mut().push(shunt);
    net
}

#[test]
fn shunt_saturation_is_not_a_generator_limit() {
    // The first bank reaches its stop in the base case. The second
    // still holds 1 pu, then reaches its stop after losing a line.
    for (p, q) in [(60., 45.), (50., 27.)] {
        let net = pair(p, q);
        let mut opt = AcScreenOptions::default();
        opt.pf.controls.switched_shunts = Adjust::Enabled;
        opt.pf.tolerance = 1e-10;
        let s = AcScreener::from_network(&net, Basis::Setpoints, &opt.pf).unwrap();
        let required = |x: f64| q + 100. / x * (1. - (1_f64 - (p * x / 100.).powi(2)).sqrt());
        let base = required(0.175).min(30.);
        assert!((100. * s.base().shunt_b[0] - base).abs() < 2e-6);
        assert!(required(0.35) > 30.);
        assert_eq!(s.base().q_limit[1], QLimit::Free);
        assert_eq!(s.screen_all(&opt).unwrap().base.limited_buses, 0);
        let key = BranchKey::Row(1);
        for detail in [
            s.outage_detail(&key, &opt).unwrap(),
            s.outage_brute_force(&key, &opt).unwrap(),
        ] {
            assert!(detail.at_limits.is_empty() && detail.beyond_limits.is_empty());
            // The shunt supplies B |V|² MVAr. No generator at bus 913
            // participates in its power balance.
            let v = detail.voltages.iter().find(|r| r.bus == 913).unwrap().vm;
            assert!(v < 1.);
            assert!((detail.flows[0].q_to_mvar + q - 30. * v * v).abs() < 2e-5);
            if base < 30. {
                let m = &detail.moves[0];
                assert_eq!(
                    (m.kind.as_str(), m.bus, m.at_limit),
                    ("switched_shunt", 913, true)
                );
                assert!((m.from - base).abs() < 2e-5 && (m.to - 30.).abs() < 2e-5);
            }
        }
    }
}
