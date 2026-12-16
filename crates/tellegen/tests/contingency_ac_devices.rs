//! Discrete device moves with exact two-bus voltage checks.
#![cfg(feature = "contingency")]
use powerio::{
    network::{ShuntBlock, SwitchedShuntControl, SwitchedShuntMode},
    BalancedNetwork, Branch, Bus, BusId, BusType, Generator, Load, Shunt, TransformerControl,
    TransformerControlMode,
};
use tellegen::contingency::{
    ac::{
        power_flow, staged_power_flow, AcBase, AcModel, AcScreenOptions, AcScreener, Adjust,
        ControlCap, CpfOptions, CpfStop, PfOptions, PfStatus, PowerFlowReport, QLimit, Rating,
    },
    Basis, ContingencyList,
};

const A: BusId = BusId(41);
const B: BusId = BusId(72);

fn supply(copies: usize, x: f64, q: f64) -> BalancedNetwork {
    let buses = vec![
        Bus::new(A, BusType::Ref, 230.),
        Bus::new(B, BusType::Pq, 230.),
    ];
    let mut net =
        BalancedNetwork::in_memory("bank", 100., buses, vec![Branch::new(A, B, 0., x); copies]);
    let mut s = Generator::new(A);
    s.pg = 50.;
    s.pmax = 150.;
    s.qmin = -120.;
    s.qmax = 120.;
    net.generators_mut().push(s);
    net.loads_mut().push(Load::new(B, 50., q));
    net
}

fn bank(copies: usize) -> AcModel {
    let mut net = supply(copies, 0.35, 25.);
    let mut shunt = Shunt::new(B, 0., 0.);
    shunt.control = Some(SwitchedShuntControl::new(
        SwitchedShuntMode::Discrete,
        0.955,
        0.945,
        vec![ShuntBlock::new(100, 0.2)],
    ));
    net.shunts_mut().push(shunt);
    let mut model = AcModel::from_network(&net).unwrap();
    model.case_controls.switched_shunts = Some(true);
    model
}
fn options() -> PfOptions {
    let mut p = PfOptions::default();
    p.tolerance = 1e-10;
    p
}

fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-7, "{a} != {b}");
}

// Squared receiving voltage solves a quadratic in the net load q - b V².
fn voltage(x: f64, b: f64) -> f64 {
    let c = 1. - x * b;
    let t = 1. - 2. * x * c * 0.25;
    ((t + (t * t - 4. * c * c * x * x * (0.5 * 0.5 + 0.25 * 0.25)).sqrt()) / (2. * c * c)).sqrt()
}

#[test]
fn reaching_the_shunt_round_limit_does_not_overwrite_the_last_accepted_stage() {
    let mut model = bank(1);
    let pf = options();
    let capped = power_flow(&model, &Basis::Setpoints, &pf).unwrap();
    assert_eq!(capped.status, PfStatus::Converged);
    assert_eq!(capped.unsettled, [ControlCap::Devices]);
    near(capped.shunt_b[0], 0.08);
    near(capped.vm[1], voltage(0.35, 0.08));
    assert!(model.start_from(&capped).is_err());
    assert!(AcScreener::new(model.clone(), Basis::Setpoints, &pf).is_err());
    let error = AcScreener::brought_up(
        model.clone(),
        Basis::Setpoints,
        AcBase::Stored { min_mva: 1e6 },
        &pf,
    )
    .unwrap_err();
    let stages = staged_power_flow(&mut model, &Basis::Setpoints, pf.tolerance).unwrap();
    for rows in [error.bring_up.unwrap().stages, stages] {
        assert_eq!(rows.len(), 2);
        assert!(rows[0].came_up());
        assert!(!rows[1].came_up());
        assert_eq!(rows[1].unsettled, [ControlCap::Devices]);
    }
    near(model.buses.vm0[1], voltage(0.35, 0.));
    near(model.switched_shunts[0].b0, 0.);
}

#[test]
fn continuation_rejects_a_converged_step_with_a_capped_controller() {
    let mut o = AcScreenOptions::default();
    o.pf = options();
    let s = AcScreener::new(bank(2), Basis::Setpoints, &o.pf).unwrap();
    near(s.base().vm[1], voltage(0.175, 0.));
    let names = ContingencyList::parse_con(
        "CONTINGENCY 'spur'\nOPEN LINE FROM BUS 41 TO BUS 72 CKT 1\nEND\nEND\n",
    )
    .unwrap();
    let case = &names.cases()[0];
    for out in [
        s.case_detail(case, &o).unwrap(),
        s.case_brute_force(case, &o).unwrap(),
    ] {
        assert!(!out.result.controls_settled);
        assert_eq!(out.result.unsettled, [ControlCap::Devices]);
        near(out.result.vmin.unwrap(), voltage(0.35, 0.08));
        near(out.moves[0].to, 8.);
    }
    let mut p = CpfOptions::default();
    p.first_step = 1.;
    p.max_step = 1.;
    p.min_step = 1.;
    p.max_arc_steps = 0;
    let out = s.continuation(case, &o, &p).unwrap();
    assert!(out.detail.is_none());
    assert_eq!(out.trace.controlled_status, Some(PfStatus::Converged));
    assert_eq!(out.trace.controlled_stop, CpfStop::MinimumStep);
    assert_eq!(out.trace.unsettled, [ControlCap::Devices]);
    near(out.trace.lambda, 0.);
    assert!(out.trace.controlled.is_empty());
    o.pf.controls.switched_shunts = Adjust::Locked;
    let settled = s.continuation(case, &o, &p).unwrap().detail.unwrap();
    assert!(settled.result.controls_settled);
    near(settled.result.vmin.unwrap(), voltage(0.35, 0.));
}

#[test]
fn switching_a_bank_can_release_a_limited_plant_without_overcorrecting() {
    for qmin in [-40., 17.] {
        let mut net = supply(1, 0.2, 16.);
        net.buses_mut()[1].kind = BusType::Pv;
        let mut plant = Generator::new(B);
        plant.pmax = 100.;
        plant.qmax = 17.5;
        plant.qmin = qmin;
        net.generators_mut().push(plant);
        let mut shunt = Shunt::new(B, 0., 0.);
        shunt.control = Some(SwitchedShuntControl::new(
            SwitchedShuntMode::Discrete,
            1.0005,
            0.9995,
            vec![ShuntBlock::new(1, 10.)],
        ));
        net.shunts_mut().push(shunt);
        let mut o = AcScreenOptions::default();
        o.pf = options();
        o.pf.controls.switched_shunts = Adjust::Enabled;
        let s = AcScreener::from_network(&net, Basis::Setpoints, &o.pf).unwrap();
        let b = s.base();
        if qmin < 0. {
            assert_eq!(b.q_limit[1], QLimit::Free);
            near(b.shunt_b[0], 0.1);
            near(b.vm[1], 1.);
            near(b.qg[1], 0.16 + (1. - 0.99_f64.sqrt()) / 0.2 - 0.1);
        } else {
            assert_eq!(b.q_limit[1], QLimit::Max);
            near(b.shunt_b[0], 0.);
            near(b.qg[1], 0.175);
            let names = ContingencyList::parse_con(
                "CONTINGENCY 'up'\nINCREASE BUS 72 LOAD BY 40 PERCENT\nEND\nEND\n",
            )
            .unwrap();
            let case = &names.cases()[0];
            for out in [
                s.case_detail(case, &o).unwrap(),
                s.case_brute_force(case, &o).unwrap(),
            ] {
                assert!(out.result.controls_settled);
                near(out.voltages[1].vm, 1.);
                near(out.moves[0].to, 10.);
                let expected = 0.224 + (1. - (1. - 0.14_f64.powi(2)).sqrt()) / 0.2 - 0.1;
                near(out.flows[0].q_to_mvar / 100. + 0.224 - 0.1, expected);
            }
            near(s.base().shunt_b[0], 0.);
        }
    }
}

#[test]
fn a_tap_stopped_by_reversals_still_reports_its_voltage_miss() {
    let mut net = supply(1, 0.2, 16.);
    net.branches_mut()[0].tap = 1.;
    let mut tap = TransformerControl::new(TransformerControlMode::Voltage);
    tap.enabled = true;
    tap.controlled_bus = Some(B);
    tap.band_min = 0.9999;
    tap.band_max = 1.0001;
    tap.tap_min = 0.9;
    tap.tap_max = 1.1;
    tap.ntp = 5;
    net.branches_mut()[0].control = Some(tap);
    let model = AcModel::from_network(&net).unwrap();
    let mut o = AcScreenOptions::default();
    o.pf = options();
    o.pf.controls.taps = Adjust::Enabled;
    let solution = power_flow(&model, &Basis::Setpoints, &o.pf).unwrap();
    assert_eq!(solution.status, PfStatus::Converged);
    assert!(!(0.9999..=1.0001).contains(&solution.vm[1]));
    assert_eq!(solution.unsettled, [ControlCap::Frozen]);
    assert!(
        !PowerFlowReport::new(&model, &solution, Rating::A)
            .unwrap()
            .controls_settled
    );
    let s = AcScreener::new(model, Basis::Setpoints, &o.pf).unwrap();

    // A fresh case clears the reversal budget. Only the second load can
    // reach the band, with the first tap below the unit ratio.
    let names=ContingencyList::parse_con("CONTINGENCY 'miss'\nINCREASE BUS 72 LOAD BY 1 PERCENT\nEND\nCONTINGENCY 'inside'\nINCREASE BUS 72 LOAD BY 36.7 PERCENT\nEND\nEND\n").unwrap();
    for report in [
        s.screen_list(&names, &o).unwrap(),
        s.screen_list_parallel(&names, &o, 1).unwrap(),
    ] {
        assert!(!report.base.controls_settled);
        assert_eq!(report.base.unsettled, [ControlCap::Frozen]);
        let miss = report.cases[0].result.as_ref().unwrap();
        assert!(!miss.controls_settled);
        assert_eq!(miss.unsettled, [ControlCap::Frozen]);
        let hit = report.cases[1].result.as_ref().unwrap();
        assert!(hit.controls_settled);
        let a = 1. / 0.95_f64.powi(2) - 2. * 0.2 * 0.16 * 1.367;
        let b = 0.2_f64.powi(2) * 1.367_f64.powi(2) * (0.5 * 0.5 + 0.16 * 0.16);
        near(
            hit.vmin.unwrap(),
            (0.5 * (a + (a * a - 4. * b).sqrt())).sqrt(),
        );
    }
    let hit = s.case_brute_force(&names.cases()[1], &o).unwrap();
    assert!(hit.result.controls_settled);
    near(hit.moves[0].to, 0.95);
}
