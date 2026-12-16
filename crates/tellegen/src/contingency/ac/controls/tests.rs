use super::*;
use crate::contingency::ac::{
    newton::{Adjust, PfOptions},
    share,
    tests::{near, radial},
};
use powerio::network::{ShuntBlock, SwitchedShuntControl, SwitchedShuntMode};
use powerio::{Branch, Bus, BusId, BusType, Generator, Shunt};

fn devices(model: &AcModel) -> DeviceSet {
    DeviceSet::new(
        model,
        &Controls {
            switched_shunts: Adjust::Enabled,
            ..Default::default()
        },
    )
}

fn bank(single: bool) -> (AcModel, AcSystem, AcState) {
    let mut net = radial();
    let mut shunt = Shunt::new(BusId(42), 0., 0.);
    let (mode, low, high) = if single {
        (SwitchedShuntMode::Continuous, 1., 1.)
    } else {
        (SwitchedShuntMode::Discrete, 0.98, 1.02)
    };
    shunt.control = Some(SwitchedShuntControl::new(
        mode,
        high,
        low,
        vec![ShuntBlock::new(4, 5.)],
    ));
    net.shunts_mut().push(shunt);
    let model = AcModel::from_network(&net).unwrap();
    let sys = AcSystem::new(&model, &[]).unwrap();
    let state = AcState::initial(&model, &sys, &model.dc.gen_pg, &PfOptions::default());
    (model, sys, state)
}

fn limits() -> LimitCheck {
    LimitCheck {
        switching: Switching::All,
        tol: 1e-9,
        settling: false,
        machines: true,
    }
}

#[test]
fn continuous_control_folds_the_reactive_injection_into_susceptance_once() {
    let (model, sys, mut state) = bank(true);
    regulate_shunts(&sys, &model, &mut state, &devices(&model), Start::Case);
    assert_eq!(state.regulator[1], 0);
    let s = [(0., 0.); 2];
    near(requirement(&model, &state, &s, 1), 0.15);
    assert!(fold_shunts(&sys, &model, &mut state, &s));
    near(state.shunt_b[0], 0.15);
    let mut updated = [(0., 0.); 2];
    newton::injections(&sys, &state, &state.va, &state.vm, &mut updated);
    near(updated[1].1, -0.15);
    near(requirement(&model, &state, &updated, 1), 0.);
    state.q_change[1] = -0.2;
    state.refresh_injections(&model);
    assert_eq!(
        enforce_q_limits(&sys, &model, &mut state, &updated, &limits()),
        1
    );
    assert_eq!(state.limit[1], QLimit::Max);
    near(state.shunt_b[0], 0.2);
    assert!(matches!(state.aux[1], Aux::Q));
    state.vm[1] = 1.01;
    assert_eq!(
        enforce_q_limits(&sys, &model, &mut state, &updated, &limits()),
        1
    );
    assert_eq!(state.limit[1], QLimit::Free);
    let locked = DeviceSet::new(
        &model,
        &Controls {
            switched_shunts: Adjust::Locked,
            ..Default::default()
        },
    );
    regulate_shunts(&sys, &model, &mut state, &locked, Start::Case);
    assert_eq!(state.regulator[1], NO_SHUNT);
    assert!(matches!(state.aux[1], Aux::Q));
}

#[test]
fn discrete_bank_moves_one_block_and_flags_reversal_outside_the_band() {
    let (model, sys, mut state) = bank(false);
    let mut work = AcWorkspace::new(&sys);
    state.vm[1] = 0.94;
    newton::injections(&sys, &state, &state.va, &state.vm, &mut work.s);
    let plan = plan_devices(&sys, &model, &mut state, &mut work, &devices(&model), 1.);
    assert_eq!(plan.devices(), [0]);
    assert!(plan.moves(0));
    assert_eq!(plan.round.continuous, 0);
    let mut omitted = plan.clone();
    omitted.without(&[0]);
    assert_eq!(omitted.round.moved, 0);
    omitted = plan.clone();
    omitted.only(0);
    assert_eq!(omitted.round.moved, 1);
    omitted.truncate(0);
    assert!(omitted.devices().is_empty());
    apply_plan(&sys, &model, &mut state, &plan);
    near(state.shunt_b[0], 0.05);
    state.vm[1] = 1.08;
    assert_eq!(worsened(&model, &state, &[0]), [0]);
    rest(&model, &mut state, 0);
    assert!(
        plan_devices(&sys, &model, &mut state, &mut work, &devices(&model), 1.)
            .devices()
            .is_empty()
    );
    freeze(&mut state, 0);
    assert!(frozen_outside(&model, &state));
    state.vm[1] = 1.;
    assert!(!frozen_outside(&model, &state));
}

#[test]
fn parallel_regulators_share_and_pin_both_plants_at_the_limit() {
    let mut net = radial();
    *net.source_format_mut() = powerio::SourceFormat::Psse;
    for bus in [4, 5] {
        net.buses_mut()
            .push(Bus::new(BusId(bus), BusType::Pv, 230.));
        net.branches_mut()
            .push(Branch::new(BusId(42), BusId(bus), 0., 0.1));
        let mut g = Generator::new(BusId(bus));
        g.regulated_bus = Some(BusId(42));
        g.pmax = 10.;
        g.qmin = -20.;
        g.qmax = 20.;
        net.generators_mut().push(g);
    }
    let model = AcModel::from_network(&net).unwrap();
    let sys = AcSystem::new(&model, &[(2, 1), (3, 1)]).unwrap();
    let mut state = AcState::initial(&model, &sys, &model.dc.gen_pg, &PfOptions::default());
    let leader = state
        .hold
        .iter()
        .position(|v| matches!(v, Some((1, _))))
        .unwrap();
    let other = if leader == 2 { 3 } else { 2 };
    let mut s = [(0., 0.); 4];
    s[leader].1 = 0.12;
    assert!(share::reshare(&model, &mut state, &s, 1e-9));
    near(state.qg[other], 0.06);
    s[leader].1 = -0.5;
    assert_eq!(enforce_q_limits(&sys, &model, &mut state, &s, &limits()), 1);
    assert_eq!(state.limit[leader], QLimit::Min);
    near(state.qg[leader], -0.2);
    near(state.qg[other], -0.2);
    state.vm[1] = 0.95;
    assert_eq!(enforce_q_limits(&sys, &model, &mut state, &s, &limits()), 1);
    assert_eq!(state.limit[leader], QLimit::Free);
}

#[test]
fn a_discrete_tap_raises_receiving_voltage_by_lowering_the_turns_ratio() {
    let mut model = AcModel::from_network(&radial()).unwrap();
    model.tap_controls.push(crate::contingency::ac::TapControl {
        branch: 0,
        target: TapTarget::Voltage {
            bus: 1,
            low: 0.98,
            high: 1.02,
            rises: false,
        },
        min: 0.9,
        max: 1.1,
        step: 0.01,
    });
    let sys = AcSystem::new(&model, &[]).unwrap();
    let mut state = AcState::initial(&model, &sys, &model.dc.gen_pg, &PfOptions::default());
    let mut work = AcWorkspace::new(&sys);
    state.vm[1] = 0.955;
    state.va[1] = -0.09;
    newton::injections(&sys, &state, &state.va, &state.vm, &mut work.s);
    let controls = Controls {
        taps: Adjust::Enabled,
        ..Default::default()
    };
    let plan = plan_devices(
        &sys,
        &model,
        &mut state,
        &mut work,
        &DeviceSet::new(&model, &controls),
        1.,
    );
    assert_eq!(plan.devices(), [0]);
    apply_plan(&sys, &model, &mut state, &plan);
    near(state.tap[0], 0.99);
    near(state.b[sys.ybus.branch[0][1] as usize], 1. / (0.99 * 0.2));
    near(
        state.b[sys.ybus.branch[0][0] as usize],
        -1. / (0.99 * 0.99 * 0.2),
    );
}

#[test]
fn a_phase_shifter_reduces_active_transfer_over_one_of_two_parallel_lines() {
    let mut net = radial();
    net.branches_mut()
        .push(Branch::new(BusId(77), BusId(42), 0., 0.2));
    let mut model = AcModel::from_network(&net).unwrap();
    model.tap_controls.push(crate::contingency::ac::TapControl {
        branch: 0,
        target: TapTarget::Flow {
            low: 0.13,
            high: 0.15,
        },
        min: -0.2,
        max: 0.2,
        step: 0.,
    });
    let sys = AcSystem::new(&model, &[]).unwrap();
    let mut state = AcState::initial(&model, &sys, &model.dc.gen_pg, &PfOptions::default());
    let mut work = AcWorkspace::new(&sys);
    state.vm[1] = 0.98;
    state.va[1] = -0.045;
    newton::injections(&sys, &state, &state.va, &state.vm, &mut work.s);
    let controls = Controls {
        phase_shifters: Adjust::Continuous,
        ..Default::default()
    };
    let plan = plan_devices(
        &sys,
        &model,
        &mut state,
        &mut work,
        &DeviceSet::new(&model, &controls),
        1.,
    );
    assert_eq!(plan.round.continuous, 1);
    apply_plan(&sys, &model, &mut state, &plan);
    // Near flat start, the two parallel paths split the response equally.
    assert!((0.02..0.04).contains(&state.shift[0]));
    near(state.shift[1], 0.);
}
