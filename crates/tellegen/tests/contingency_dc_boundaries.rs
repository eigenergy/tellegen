//! Exact limits on reporting, near-ideal transfers and source preparation.
#![cfg(feature = "contingency")]

use powerio::{
    network::{
        ImpedanceCorrection, ImpedanceCorrectionPoint as Point,
        ImpedanceCorrectionVariable as Variable,
    },
    BalancedNetwork, Branch, BranchSusceptanceFormula, Bus, BusId, BusType, Generator, Load, Shunt,
};
use powerio_prob::DcPfInstance;
use tellegen::contingency::{
    engine::Screener,
    report::{FactorKind, ScreenOptions, MAX_FLOW_TABLE},
    BaseFlows, Basis, ContingencyList, DcModel, FlowBase, Losses, MergeRule, Prepare,
};

fn near(actual: f64, expected: f64) {
    assert!((actual - expected).abs() < 2e-11, "{actual} != {expected}");
}

fn circuit(n: usize, branches: Vec<Branch>) -> BalancedNetwork {
    let buses = (1..=n)
        .map(|k| {
            Bus::new(
                BusId(k),
                if k == 1 { BusType::Ref } else { BusType::Pq },
                230.,
            )
        })
        .collect();
    let mut net = BalancedNetwork::in_memory("paths", 100., buses, branches);
    let mut source = Generator::new(BusId(1));
    source.pg = 60.;
    source.pmax = 150.;
    source.qmin = -100.;
    source.qmax = 100.;
    net.generators_mut().push(source);
    net
}

#[test]
fn preflight_checks_the_exact_table_boundary_without_allocating_a_table() {
    let n = 2000;
    let net = circuit(2, vec![Branch::new(BusId(1), BusId(2), 0., 0.25); n]);
    let s = Screener::from_network(&net, Basis::Setpoints).unwrap();
    let case = ContingencyList::parse_con(
        "CONTINGENCY 'branch'\nOPEN LINE FROM BUS 1 TO BUS 2 CKT 1\nEND\nEND\n",
    )
    .unwrap();
    let mut o = ScreenOptions::default();
    o.flow_table = Some(true);
    let limit = MAX_FLOW_TABLE / n;
    assert_eq!(limit * n, MAX_FLOW_TABLE);
    for count in [limit - 1, limit, limit + 1] {
        let list = ContingencyList::new(vec![case.cases()[0].clone(); count]);
        assert_eq!(s.check_flow_table(&o, Some(&list)).is_ok(), count <= limit);
        let mut off = o.clone();
        off.flow_table = Some(false);
        s.check_flow_table(&off, Some(&list)).unwrap();
    }
}

#[test]
fn dispatch_and_stated_restarts_recover_the_division_between_two_paths() {
    let n = 2048;
    let jumper = 4e-8;
    let direct = 0.18;
    let mut lines = vec![Branch::new(BusId(1), BusId(n), 0., direct)];
    lines.extend((1..n).map(|i| {
        Branch::new(
            BusId(i),
            BusId(i + 1),
            0.,
            if i == n / 2 { jumper } else { 0.0125 },
        )
    }));
    let mut net = circuit(n, lines);
    let mut local = Generator::new(BusId(n));
    local.pg = 18.;
    local.pmax = 100.;
    net.generators_mut().push(local);
    net.loads_mut().push(Load::new(BusId(n), 78., 0.));
    let mut s = Screener::from_network(&net, Basis::Setpoints).unwrap();
    let stats = s.factor_stats();
    assert_eq!(stats.kind, FactorKind::Cholesky);
    let path = (n - 2) as f64 * 0.0125 + jumper;
    let check = |s: &Screener, net: f64| {
        let long = net * direct / (direct + path);
        assert_eq!(s.factor_stats(), stats);
        for (k, p) in s.base_flows().iter().enumerate() {
            let expected = if k == 0 { net - long } else { long };
            assert!(
                (p - expected).abs() < 1e-6,
                "branch {k} carries {p} vs {expected}"
            );
        }
    };
    check(&s, 0.6);
    for dispatch in [24., 75., 93.] {
        s.set_basis(Basis::Dispatch(vec![(2, dispatch)])).unwrap();
        check(&s, (78. - dispatch) / 100.);
        s.set_basis(Basis::Setpoints).unwrap();
        s.set_base(BaseFlows::new(FlowBase::StatedAc, Losses::None))
            .unwrap();
        check(&s, 0.);
        s.set_base(BaseFlows::default()).unwrap();
        check(&s, 0.6);
    }
}

#[test]
fn equipment_lookup_keeps_one_original_network_after_a_merge() {
    let net = circuit(
        3,
        vec![
            Branch::new(BusId(1), BusId(2), 0., 0.1),
            Branch::new(BusId(2), BusId(3), 0., 0.),
        ],
    );
    let mut opts = Prepare::default();
    opts.merge = MergeRule::Exact;
    let model = DcModel::prepared(&net, &opts).unwrap();
    assert_eq!(model.n_source_buses, 2);
    let first = model.equipment_index();
    assert_eq!(first.bus_row(BusId(3)), Some(2));
    for _ in 0..3 {
        let next = model.equipment_index();
        assert!(std::ptr::eq(first.network(), next.network()));
        assert_eq!(next.network().buses().len(), 3);
    }
}

#[test]
fn closed_connections_do_not_reenergize_declared_isolated_buses() {
    for count in [1, 2] {
        let mut net = circuit(
            4,
            vec![
                Branch::new(BusId(1), BusId(2), 0., 0.1),
                Branch::new(BusId(1), BusId(3), 0., 0.15),
                Branch::new(BusId(2), BusId(4), 0., 0.2),
            ],
        );
        net.loads_mut().push(Load::new(BusId(2), 42., 5.));
        for k in 0..count {
            net.buses_mut()[2 + k].kind = BusType::Isolated;
            net.loads_mut().push(Load::new(BusId(3 + k), 9., 2.));
        }
        let mut disconnected = Load::new(BusId(2), 77., 6.);
        disconnected.in_service = false;
        net.loads_mut().push(disconnected);
        let mut shunt = Shunt::new(BusId(2), 12., 0.);
        shunt.in_service = false;
        net.shunts_mut().push(shunt);
        let s = Screener::from_network(&net, Basis::Setpoints).unwrap();
        near(s.model().preparation.trimmed_load_mw, 9. * count as f64);
        near(s.base_flows()[0], 0.42);
        assert_eq!(s.model().live.iter().filter(|&&on| on).count(), 4 - count);
        assert_eq!(s.contingencies(), 3 - count);
        let instance = DcPfInstance::from_network(net).unwrap();
        assert!(DcModel::from_instance(&instance).is_err());
    }
}

#[test]
fn supplied_columns_keep_referred_impedance_while_preparation_applies_the_typed_correction() {
    let secondary = 1.1_f64;
    let k = secondary.powi(2);
    let mut line = Branch::new(BusId(1), BusId(2), 0.015 * k, 0.2 * k);
    line.tap = 0.95;
    line.shift = 7.;
    line.extras
        .insert("psse_winding2_ratio".into(), serde_json::json!(secondary));
    line.set_impedance_correction(Some(ImpedanceCorrection::new(
        81,
        Variable::Ratio,
        vec![Point::new(0.9, 1., 0.), Point::new(1., 1.2, 0.)],
    )));
    let mut net = circuit(2, vec![line]);
    net.buses_mut()[0].vm = 1.03;
    net.buses_mut()[1].vm = 0.97;
    let nominal = -0.2 / (0.015 * 0.015 + 0.2 * 0.2);
    for source in [&net, &net.to_normalized().unwrap()] {
        let mut dc = DcModel::from_network(source).unwrap();
        near(dc.b[0], nominal / 1.1);
        near(dc.flow_offset[0], dc.b[0] * 7_f64.to_radians());
        dc.scale_to_stated_voltages().unwrap();
        near(dc.b[0], nominal / 1.1 * 1.03 * 0.97 / (0.95 * k));
        for formula in [
            BranchSusceptanceFormula::SeriesSusceptance,
            BranchSusceptanceFormula::TapAdjustedReactance,
        ] {
            let instance = DcPfInstance::from_network(source.clone())
                .unwrap()
                .with_branch_susceptance_formula(formula);
            let mut model = DcModel::from_instance(&instance).unwrap();
            let expected = if formula.reads_resistance() {
                nominal / k
            } else {
                -1. / (0.2 * 0.95 * k)
            };
            near(model.b[0], expected);
            near(model.flow_offset[0], expected * 7_f64.to_radians());
            model.scale_to_stated_voltages().unwrap();
            near(
                model.b[0],
                expected * 1.03 * 0.97 / if formula.reads_tap() { 1. } else { 0.95 },
            );
        }
    }
}
