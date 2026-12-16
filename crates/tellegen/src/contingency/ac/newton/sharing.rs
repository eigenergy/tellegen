use super::*;
use crate::contingency::{
    ac::{
        power_flow,
        tests::{near, radial},
        AcScreener,
    },
    Basis,
};
use powerio::{BalancedNetwork, Branch, Bus, BusId, BusType, Generator, Load, SourceFormat};

pub(super) fn paired_plants() -> BalancedNetwork {
    use serde_json::json;
    let deck = json!({"network":{
        "caseid":{"fields":["rev","sbase","basfrq"],"data":[35,100,60]},
        "bus":{"fields":["ibus","name","baskv","ide","vm","va"],"data":[
            [77,"A",230,3,1,0],[42,"B",230,1,1,0],[53,"C",230,2,1,0],[84,"D",230,2,1,0]]},
        "generator":{"fields":["ibus","machid","pg","qg","qt","qb","vs","ireg","mbase","stat","pt","pb","rmpct"],"data":[
            [77,"A",45,0,80,-80,1,0,100,1,120,0,100],
            [53,"C",0,0,80,-80,1,42,100,1,20,0,25],
            [84,"D",0,0,80,-80,0.995,42,100,1,20,0,75]]},
        "acline":{"fields":["ibus","jbus","ckt","rpu","xpu","stat"],"data":[
            [77,42,"1",0.,0.2,1],[42,53,"1",0.,0.1,1],[42,84,"1",0.,0.1,1]]}
    }});
    let input =
        powerio::Source::from_memory("plants.rawx", serde_json::to_vec(&deck).unwrap()).unwrap();
    let source = crate::ir::balanced_module(powerio::parse(input).unwrap()).unwrap();
    let mut net = source.value().clone();
    net.loads_mut().push(Load::new(BusId(42), 45., 15.));
    net
}

#[test]
fn moving_a_discrete_bank_requires_a_new_reactive_split() {
    use powerio::network::{ShuntBlock, SwitchedShuntControl, SwitchedShuntMode};
    let mut n = paired_plants();
    let mut bank = powerio::Shunt::new(BusId(53), 0., 0.);
    bank.control = Some(SwitchedShuntControl::new(
        SwitchedShuntMode::Discrete,
        1.020,
        1.018,
        vec![ShuntBlock::new(35, 1.)],
    ));
    n.shunts_mut().push(bank);
    let m = AcModel::from_network(&n).unwrap();
    assert_eq!(m.gens.rmpct, [100., 25., 75.]);
    let pf = PfOptions {
        tolerance: 1e-11,
        controls: Controls {
            switched_shunts: Adjust::Enabled,
            ..Default::default()
        },
        ..Default::default()
    };
    let s = power_flow(&m, &Basis::Setpoints, &pf).unwrap();
    assert_eq!(s.status, PfStatus::Converged);
    assert!(s.unsettled.is_empty());
    let (c, d) = (s.vm[2], s.vm[3]);
    near(s.vm[1], 1.);
    near(s.shunt_b[0], 0.18);
    assert!((1.018..=1.020).contains(&c));
    // Both plants deliver at zero active power across 0.1 pu lines.
    near(
        (c + d - 2.) / 0.1,
        0.15 + (1. - (1. - 0.09_f64.powi(2)).sqrt()) / 0.2,
    );
    near(s.qg[1], c * (c - 1.) / 0.1 - 0.18 * c * c);
    near(s.qg[2], d * (d - 1.) / 0.1);
    assert!((s.qg[1] - (s.qg[1] + s.qg[2]) / 4.).abs() <= pf.tolerance);
    assert!(s.share_rounds > MAX_SHARE_ROUNDS);
}

fn coupled_groups() -> AcModel {
    let mut n = radial();
    *n.source_format_mut() = SourceFormat::Psse;
    n.buses_mut().push(Bus::new(BusId(101), BusType::Pq, 230.));
    n.loads_mut().push(Load::new(BusId(101), 45., -10.));
    n.generators_mut()[0].pg = 90.;
    n.branches_mut()
        .push(Branch::new(BusId(77), BusId(101), 0., 0.2));
    for (at, regulated) in [(53, 42), (84, 42), (102, 101), (103, 101)] {
        n.buses_mut().push(Bus::new(BusId(at), BusType::Pv, 230.));
        n.branches_mut()
            .push(Branch::new(BusId(regulated), BusId(at), 0., 0.1));
        let mut g = Generator::new(BusId(at));
        g.regulated_bus = Some(BusId(regulated));
        g.qmax = 80.;
        g.qmin = -80.;
        g.pmax = 20.;
        g.vg = 1.;
        n.generators_mut().push(g);
    }
    n.branches_mut()
        .push(Branch::new(BusId(53), BusId(102), 0., 0.02));
    AcModel::from_network(&n).unwrap()
}

#[test]
fn clipped_secants_do_not_certify_a_settled_base_case() {
    let mut m = coupled_groups();
    let pf = PfOptions {
        tolerance: 1e-11,
        ..Default::default()
    };
    let basis = Basis::Setpoints;
    let cold = power_flow(&m, &basis, &pf).unwrap();
    assert_eq!(cold.status, PfStatus::Converged);
    assert!(cold.max_mismatch <= pf.tolerance);
    assert!(cold.unsettled.iter().any(|cap| cap.is_cap()));
    assert!(m.start_from(&cold).is_err());
    let e = AcScreener::new(m.clone(), basis.clone(), &pf)
        .err()
        .unwrap();
    assert_eq!(e.code, crate::ErrorCode::NotConverged);
    assert!(e.message.contains("round cap"));

    // Use only the Q estimates as guesses. The final two solves enforce
    // all limits and keep the original loads, voltages and schedules.
    let mut s = power_flow(
        &m,
        &basis,
        &PfOptions {
            q_limits: QLimits::Ignore,
            ..pf.clone()
        },
    )
    .unwrap();
    for _ in 0..2 {
        m.gens.qg.clone_from(&s.qg);
        s = power_flow(&m, &basis, &pf).unwrap();
    }
    assert_eq!(s.status, PfStatus::Converged);
    assert!(s.unsettled.is_empty());
    // Each feeder carries 0.45 pu across 0.2 pu. The two regulated buses
    // have the same angle, so Q at either plant is V times its line currents.
    near(s.vm[1], 1.);
    near(s.vm[2], 1.);
    for (i, j, q) in [(3, 5, 0.15), (5, 3, -0.10)] {
        let (v, w) = (s.vm[i], s.vm[i + 1]);
        near(
            (v + w - 2.) / 0.1,
            q + (1. - (1. - 0.09_f64.powi(2)).sqrt()) / 0.2,
        );
        near(s.qg[i - 2], v * ((v - 1.) / 0.1 + (v - s.vm[j]) / 0.02));
        near(s.qg[i - 1], w * (w - 1.) / 0.1);
        assert!((s.qg[i - 2] - s.qg[i - 1]).abs() <= 2. * pf.tolerance);
    }
}
