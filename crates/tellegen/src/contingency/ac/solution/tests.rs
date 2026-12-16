use super::*;
use crate::contingency::ac::{
    power_flow, stored_state_mismatch,
    tests::{near, radial},
    Adjust, Controls, PfOptions, Rating, Start,
};
use crate::contingency::Basis;
use powerio::network::{ShuntBlock, SwitchedShuntControl, SwitchedShuntMode};
use powerio::{BusId, Shunt};

fn solve(model: &AcModel) -> AcSolution {
    let s = power_flow(
        model,
        &Basis::Setpoints,
        &PfOptions {
            tolerance: 1e-11,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(s.status, PfStatus::Converged);
    s
}

#[test]
fn terminal_flows_and_report_units_match_the_lossless_line() {
    let mut model = AcModel::from_network(&radial()).unwrap();
    model.branches.rate = [[0.5].to_vec(), vec![0.], vec![f64::INFINITY]];
    let solution = solve(&model);
    // The receiving end delivers 45 + j15 MVA. The line draws x |I|².
    let qline = 0.2 * (0.45_f64.powi(2) + 0.15_f64.powi(2)) / solution.vm[1].powi(2);
    near(solution.pg[0], 0.45);
    near(solution.qg[0], 0.15 + qline);
    near(solution.s_from[0].0, 0.45);
    near(solution.s_from[0].1, 0.15 + qline);
    near(solution.s_to[0].0, -0.45);
    near(solution.s_to[0].1, -0.15);
    let report = PowerFlowReport::new(&model, &solution, Rating::A).unwrap();
    assert!(report.controls_settled);
    assert_eq!(report.buses[0].bus, 77);
    assert_eq!(report.generators[0].gen, 1);
    near(report.generators[0].pg_mw, 45.);
    near(report.losses_mvar, 100. * qline);
    near(report.losses_mw, 0.);
    near(report.buses[1].va_deg, solution.va[1].to_degrees());
    near(
        report.branches[0].loading.unwrap(),
        0.45_f64.hypot(0.15 + qline) / 0.5,
    );
    for (rating, limit) in [(Rating::B, Some(0.)), (Rating::C, None)] {
        let r = PowerFlowReport::new(&model, &solution, rating).unwrap();
        let json = serde_json::to_vec(&r).unwrap();
        let restored: PowerFlowReport = serde_json::from_slice(&json).unwrap();
        assert_eq!(restored.branches[0].rate_mva, limit);
        assert_eq!(restored.branches[0].loading, None);
    }
}

#[test]
fn a_failed_or_mismatched_solution_cannot_become_a_start() {
    let mut model = AcModel::from_network(&radial()).unwrap();
    let original = model.buses.vm0.clone();
    let bad = power_flow(
        &model,
        &Basis::Setpoints,
        &PfOptions {
            max_iterations: 0,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(bad.status, PfStatus::IterationLimit);
    assert!(
        !PowerFlowReport::new(&model, &bad, Rating::A)
            .unwrap()
            .controls_settled
    );
    assert!(model.start_from(&bad).is_err());
    let mut other = radial();
    other.branches_mut()[0].x = 0.1;
    let wrong = solve(&AcModel::from_network(&other).unwrap());
    assert!(model.start_from(&wrong).is_err());
    assert!(PowerFlowReport::new(&model, &wrong, Rating::A).is_err());
    let mut edited = solve(&model.clone());
    edited.vm[1] = 0.;
    assert!(model.start_from(&edited).is_err());
    edited.vm.clear();
    assert!(PowerFlowReport::new(&model, &edited, Rating::A).is_err());
    assert_eq!(model.buses.vm0, original);
}

#[test]
fn a_switched_shunt_survives_repeated_starts_with_controls_locked() {
    let mut net = radial();
    let mut shunt = Shunt::new(BusId(42), 0., 0.);
    shunt.control = Some(SwitchedShuntControl::new(
        SwitchedShuntMode::Continuous,
        1.,
        1.,
        vec![ShuntBlock::new(5, 5.)],
    ));
    net.shunts_mut().push(shunt);
    let mut model = AcModel::from_network(&net).unwrap();
    let opts = PfOptions {
        controls: Controls {
            switched_shunts: Adjust::Enabled,
            ..Default::default()
        },
        tolerance: 1e-11,
        ..Default::default()
    };
    let s = power_flow(&model, &Basis::Setpoints, &opts).unwrap();
    assert_eq!(s.status, PfStatus::Converged);
    near(s.vm[1], 1.);
    near(
        s.shunt_b[0],
        0.15 + (1. - (1. - 0.09_f64.powi(2)).sqrt()) / 0.2,
    );
    for _ in 0..2 {
        model.start_from(&s).unwrap();
        near(model.buses.bs[1], s.shunt_b[0]);
        let locked = PfOptions {
            start: Start::Solved,
            max_iterations: 0,
            controls: Controls {
                switched_shunts: Adjust::Locked,
                ..Default::default()
            },
            ..Default::default()
        };
        let next = power_flow(&model, &Basis::Setpoints, &locked).unwrap();
        assert_eq!(next.status, PfStatus::Converged);
        near(next.vm[1], s.vm[1]);
    }
}

#[test]
fn stored_mismatch_uses_mw_dispatch_and_rejects_bad_inputs() {
    let model = AcModel::from_network(&radial()).unwrap();
    let mismatch = stored_state_mismatch(&model, &Basis::Dispatch(vec![(1, 27.)])).unwrap();
    near(mismatch[0].0, -0.27);
    near(mismatch[1].0, 0.45);
    near(mismatch[1].1, 0.15);
    assert!(power_flow(
        &model,
        &Basis::Setpoints,
        &PfOptions {
            tolerance: f64::NAN,
            ..Default::default()
        }
    )
    .is_err());
    assert!(power_flow(
        &model,
        &Basis::Dispatch(vec![(3, 5.)]),
        &PfOptions::default()
    )
    .is_err());
    let mut bad = radial();
    bad.generators_mut()[0].qmax = -100.;
    assert!(AcModel::from_network(&bad).is_err());
}

#[test]
fn a_zero_mw_unit_provides_reactive_reserve_after_the_online_leader_saturates() {
    let mut net = radial();
    *net.source_format_mut() = powerio::SourceFormat::Psse;
    let mut spare = net.generators()[0].clone();
    spare.pg = 0.;
    net.generators_mut()[0].qmax = 5.;
    net.generators_mut().push(spare);
    let model = AcModel::from_network(&net).unwrap();
    let s = solve(&model);
    near(s.qg[0], 0.05);
    near(s.qg[0] + s.qg[1], s.s_from[0].1);
}

#[test]
fn an_unbounded_partner_does_not_discard_a_finite_reactive_limit() {
    let mut net = radial();
    let mut spare = net.generators()[0].clone();
    spare.pg = 0.;
    spare.qmin = f64::NEG_INFINITY;
    spare.qmax = f64::INFINITY;
    net.generators_mut()[0].qmax = 5.;
    net.generators_mut().push(spare);
    let model = AcModel::from_network(&net).unwrap();
    let s = solve(&model);
    near(s.qg[0], 0.05);
    near(s.qg[0] + s.qg[1], s.s_from[0].1);
}

#[test]
fn a_preopened_tie_contributes_no_flow_or_voltage_group() {
    use crate::contingency::DcModel;
    use powerio::Branch;
    let mut lines = radial();
    lines
        .branches_mut()
        .push(Branch::new(BusId(77), BusId(42), 0., 0.0001));
    let mut params = powerio_tx::SolverParams::new();
    params.zero_impedance_threshold = Some(0.0002);
    *lines.solver_mut() = Some(params);
    let mut dc = DcModel::from_network(&lines).unwrap();
    dc.sw[1] = 0.;
    let model = AcModel::from_dc(dc.n_source_buses, dc).unwrap();
    assert_eq!(model.zero_z.line, [false, true]);
    assert_ne!(model.zero_z.label(0), model.zero_z.label(1));
    let s = solve(&model);
    let reference = solve(&AcModel::from_network(&radial()).unwrap());
    near(s.va[1], reference.va[1]);
    near(s.vm[1], reference.vm[1]);
    near(s.s_from[0].0, 0.45);
    assert_eq!(s.s_from[1], (0., 0.));
    assert_eq!(s.s_to[1], (0., 0.));
}

#[test]
fn initial_islands_and_modified_switch_masks_are_rejected() {
    use crate::contingency::DcModel;
    for value in [0., 0.5, -1., f64::NAN, f64::INFINITY] {
        let mut dc = DcModel::from_network(&radial()).unwrap();
        dc.sw[0] = value;
        assert!(AcModel::from_dc(dc.n_source_buses, dc).is_err());
    }
    let mut model = AcModel::from_network(&radial()).unwrap();
    let s = solve(&model);
    model.dc.sw[0] = 0.;
    assert!(power_flow(&model, &Basis::Setpoints, &PfOptions::default()).is_err());
    assert!(stored_state_mismatch(&model, &Basis::Setpoints).is_err());
    assert!(model.start_from(&s).is_err());
    assert!(PowerFlowReport::new(&model, &s, Rating::A).is_err());
}

#[test]
fn a_resistor_connects_its_endpoints_even_with_zero_dc_slope() {
    let mut net = radial();
    net.branches_mut()[0].r = 0.1;
    net.branches_mut()[0].x = 0.;
    let model = AcModel::from_network(&net).unwrap();
    near(model.dc.b[0], 0.);
    let s = solve(&model);
    near(s.s_to[0].0, -0.45);
    near(s.s_to[0].1, -0.15);
    assert!(s.s_from[0].0 > 0.45);
}

#[test]
fn report_rejects_nonfinite_measurements_and_unit_overflow() {
    let model = AcModel::from_network(&radial()).unwrap();
    let solved = solve(&model);
    for change in [
        |s: &mut AcSolution| s.vm[1] = f64::NAN,
        |s: &mut AcSolution| s.va[1] = f64::MAX,
        |s: &mut AcSolution| s.qg[0] = f64::MAX,
        |s: &mut AcSolution| s.pg[0] = f64::INFINITY,
        |s: &mut AcSolution| s.s_from[0].0 = f64::NAN,
        |s: &mut AcSolution| s.s_to[0].1 = f64::MAX,
        |s: &mut AcSolution| s.max_mismatch = f64::INFINITY,
    ] {
        let mut s = solved.clone();
        change(&mut s);
        assert!(PowerFlowReport::new(&model, &s, Rating::A).is_err());
    }
}

#[test]
fn report_preserves_a_tiny_rate_even_if_its_loading_overflows() {
    let mut model = AcModel::from_network(&radial()).unwrap();
    let solved = solve(&model);
    model.branches.rate[0][0] = 1e-310;
    let r = PowerFlowReport::new(&model, &solved, Rating::A).unwrap();
    assert_eq!(r.branches[0].rate_mva, Some(1e-310 * model.dc.base_mva));
    assert_eq!(r.branches[0].loading, None);
    for invalid_rate in [f64::MAX, -1., f64::NAN, f64::NEG_INFINITY] {
        model.branches.rate[0][0] = invalid_rate;
        assert!(PowerFlowReport::new(&model, &solved, Rating::A).is_err());
    }
    model.branches.rate[0].clear();
    assert!(PowerFlowReport::new(&model, &solved, Rating::A).is_err());
}
