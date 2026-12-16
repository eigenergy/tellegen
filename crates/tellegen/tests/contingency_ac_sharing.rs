//! Independent voltage and reactive-power checks for remote and split controls.
#![cfg(feature = "contingency")]

use powerio::{BalancedNetwork, Branch, Bus, BusId, BusType, Generator, Load, SourceFormat};
use tellegen::contingency::{
    ac::{
        power_flow, AcModel, AcScreenOptions, AcScreener, CpfOptions, PfOptions, PfStatus, Start,
    },
    Basis, ContingencyList,
};

const A: BusId = BusId(41);
const B: BusId = BusId(72);
const C: BusId = BusId(83);
const D: BusId = BusId(94);
fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-7, "{a} != {b}");
}

fn gen_at(bus: BusId, p: f64, qmax: f64) -> Generator {
    let mut g = Generator::new(bus);
    g.pg = p;
    g.vg = 1.;
    g.pmax = 200.;
    g.qmin = -100.;
    g.qmax = qmax;
    g
}

fn remote(limits: [f64; 2]) -> BalancedNetwork {
    let buses = vec![
        Bus::new(A, BusType::Ref, 230.),
        Bus::new(B, BusType::Pq, 230.),
        Bus::new(C, BusType::Pv, 230.),
        Bus::new(D, BusType::Pv, 230.),
    ];
    let mut net = BalancedNetwork::in_memory(
        "sharing",
        100.,
        buses,
        vec![
            Branch::new(A, B, 0., 0.2),
            Branch::new(B, C, 0., 0.1),
            Branch::new(B, D, 0., 0.1),
        ],
    );
    net.generators_mut().push(gen_at(A, 50., 100.));
    for (bus, cap) in [(C, limits[0]), (D, limits[1])] {
        let mut g = gen_at(bus, 0., cap);
        g.regulated_bus = Some(B);
        net.generators_mut().push(g);
    }
    net.loads_mut().push(Load::new(B, 50., 16.));
    net
}

fn options() -> PfOptions {
    let mut p = PfOptions::default();
    p.tolerance = 1e-10;
    p
}

#[test]
fn automatic_start_uses_only_the_stated_voltage_formats() {
    let mut net = remote([100.; 2]);
    let model = AcModel::from_network(&net).unwrap();
    assert_eq!(Start::Auto.resolve(&model), Start::Case);
    for format in [SourceFormat::Psse, SourceFormat::PsseRawx] {
        *net.source_format_mut() = format;
        let model = AcModel::from_network(&net).unwrap();
        assert_eq!(Start::Auto.resolve(&model), Start::Solved);
        assert_eq!(Start::Flat.resolve(&model), Start::Flat);
        assert_eq!(Start::Case.resolve(&model), Start::Case);
    }
}

// A remote zero-MW plant injects q = g (g - v) / x into its feeder.
// It delivers v (g - v) / x at B. The main source supplies all real power.
fn g(v: f64, q: f64) -> f64 {
    0.5 * v + (0.25 * v * v + 0.1 * q).sqrt()
}
fn residual(v: f64, q: [f64; 2]) -> f64 {
    let source = ((v * v - 0.1_f64.powi(2)).sqrt() - v * v) / 0.2;
    source + v * (g(v, q[0]) + g(v, q[1]) - 2. * v) / 0.1 - 0.16
}
fn bisect(mut lo: f64, mut hi: f64, f: impl Fn(f64) -> f64) -> f64 {
    assert!(f(lo) < 0. && f(hi) > 0.);
    for _ in 0..60 {
        let mid = (lo + hi) / 2.;
        if f(mid) < 0. {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    (lo + hi) / 2.
}

#[test]
fn two_remote_plants_share_until_one_then_both_saturate() {
    for caps in [[100., 100.], [4., 100.], [4., 7.]] {
        let mut net = remote(caps);
        *net.source_format_mut() = SourceFormat::Psse;
        let mut model = AcModel::from_network(&net).unwrap();
        model.gens.rmpct[1] = 30.;
        model.gens.rmpct[2] = 70.;
        assert_eq!(model.shared_regulation, 1);
        let cur = power_flow(&model, &Basis::Setpoints, &options()).unwrap();
        assert_eq!(cur.status, PfStatus::Converged);
        assert!(cur.unsettled.is_empty());
        let (v, expected) = if caps[1] == 7. {
            let q = [0.04, 0.07];
            (bisect(0.90, 1., |v| -residual(v, q)), q)
        } else {
            let split = |total: f64| {
                let c = (0.3 * total).min(caps[0] / 100.);
                [c, total - c]
            };
            (1., split(bisect(0., 0.5, |q| residual(1., split(q)))))
        };
        near(cur.vm[1], v);
        for (i, q) in expected.into_iter().enumerate() {
            near(cur.qg[1 + i], q);
            near(cur.vm[2 + i], g(v, q));
            near(cur.s_to[1 + i].1, q);
        }
        near(cur.s_from[0].0, 0.5);
    }
}

#[test]
fn zero_megawatt_units_share_by_machine_base_then_release_the_saturated_share() {
    for cap in [100., 1.] {
        let mut net = remote([100., 100.]);
        *net.source_format_mut() = SourceFormat::Psse;
        let mut spare = net.generators()[1].clone();
        spare.qmax = cap;
        net.generators_mut().push(spare);
        let mut model = AcModel::from_network(&net).unwrap();
        model.gens.mbase[1] = 75.;
        model.gens.mbase[3] = 25.;
        let cur = power_flow(&model, &Basis::Setpoints, &options()).unwrap();
        assert_eq!(cur.status, PfStatus::Converged);
        assert!(cur.unsettled.is_empty());
        let plant = bisect(0., 0.5, |q| residual(1., [q, q]));
        near(cur.qg[2], plant);
        near(cur.qg[3], (0.25 * plant).min(cap / 100.));
        near(cur.qg[1] + cur.qg[3], plant);
    }
}

#[test]
fn separating_a_retained_tie_restores_both_local_setpoints() {
    let buses = vec![
        Bus::new(A, BusType::Ref, 230.),
        Bus::new(C, BusType::Pv, 230.),
        Bus::new(D, BusType::Pv, 230.),
    ];
    let mut net = BalancedNetwork::in_memory(
        "tied",
        100.,
        buses,
        vec![
            Branch::new(A, C, 0., 0.2),
            Branch::new(A, D, 0., 0.2),
            Branch::new(C, D, 0., 0.0001),
        ],
    );
    let mut params = powerio_tx::SolverParams::new();
    params.zero_impedance_threshold = Some(0.0002);
    *net.solver_mut() = Some(params);
    *net.source_format_mut() = SourceFormat::Psse;
    net.generators_mut().push(gen_at(A, 50., 100.));
    let targets = [(C, 1.01, 20.), (D, 1.025, 30.)];
    for (bus, v, p) in targets {
        let mut g = gen_at(bus, 0., 100.);
        g.vg = v;
        net.generators_mut().push(g);
        net.loads_mut().push(Load::new(bus, p, 8.));
    }
    let model = AcModel::from_network(&net).unwrap();
    assert_eq!(model.shared_regulation, 1);
    let mut o = AcScreenOptions::default();
    o.pf = options();
    let s = AcScreener::new(model, Basis::Setpoints, &o.pf).unwrap();
    let list = ContingencyList::parse_con(
        "CONTINGENCY 'split'\nOPEN LINE FROM BUS 83 TO BUS 94 CKT 1\nEND\nEND\n",
    )
    .unwrap();
    let case = &list.cases()[0];
    let error = s
        .continuation(case, &o, &CpfOptions::default())
        .unwrap_err();
    assert!(error.to_string().contains("zero-impedance"));
    for r in [
        s.case_detail(case, &o).unwrap(),
        s.case_brute_force(case, &o).unwrap(),
    ] {
        assert!(r.result.controls_settled);
        for (i, (bus, v, p)) in targets.into_iter().enumerate() {
            near(
                r.voltages.iter().find(|row| row.bus == bus.0).unwrap().vm,
                v,
            );
            near(r.flows[i].p_from_mw, p);
            let q = (v * v - (v * v - (p * 0.2 / 100.).powi(2)).sqrt()) / 0.2;
            near(r.flows[i].q_to_mvar / 100., q);
        }
    }
}
