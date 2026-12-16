use super::newton::{self, AcState, Adjust, PfOptions, Start};
use super::system::AcSystem;
use super::{share, AcModel};
use powerio::{BalancedNetwork, Branch, Bus, BusId, BusType, Generator, Load};

pub(super) fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-9, "{a} != {b}");
}

pub(super) fn radial() -> BalancedNetwork {
    let buses = vec![
        Bus::new(BusId(77), BusType::Ref, 230.),
        Bus::new(BusId(42), BusType::Pq, 230.),
    ];
    let br = Branch::new(BusId(77), BusId(42), 0., 0.2);
    let mut net = BalancedNetwork::in_memory("radial", 100., buses, vec![br]);
    let mut g = Generator::new(BusId(77));
    g.pg = 45.;
    g.pmax = 120.;
    g.qmin = -40.;
    g.qmax = 60.;
    net.generators_mut().push(g);
    net.loads_mut().push(Load::new(BusId(42), 45., 15.));
    net
}

#[test]
fn transformer_flow_and_zip_changes_use_the_operating_voltage() {
    let mut net = radial();
    net.branches_mut()[0].tap = 1.05;
    net.branches_mut()[0].shift = 3.;
    let model = AcModel::from_network(&net).unwrap();
    let sys = AcSystem::new(&model, &[]).unwrap();
    let mut state = AcState::initial(&model, &sys, &model.dc.gen_pg, &PfOptions::default());
    let vm = [1., 0.95];
    let va = [0., -0.2];
    state.p_zip_change[1] = [0.12, -0.07];
    state.q_zip_change[1] = [0.01, 0.04];
    let mut power = [(0., 0.); 2];
    let mut residual = [0.; 4];
    let max = newton::mismatch(&sys, &model, &state, &va, &vm, &mut power, &mut residual);
    let (sin, cos) = (va[1] + 3_f64.to_radians()).sin_cos();
    let p = vm[1] * sin / (1.05 * 0.2);
    let q = (vm[1].powi(2) - vm[1] * cos / 1.05) / 0.2;
    near(power[1].0, p);
    near(power[1].1, q);
    near(power[0].0, -p);
    near(residual[2], p + 0.45 + 0.12 * vm[1] - 0.07 * vm[1] * vm[1]);
    near(residual[3], q + 0.15 + 0.01 * vm[1] + 0.04 * vm[1] * vm[1]);
    near(max, residual[2].abs().max(residual[3].abs()));
    assert_eq!(state.aux[0].physical_rows(), (false, false));
    assert_eq!(state.aux[1].physical_rows(), (true, true));
    assert!(sys.ybus.alone(0, 1));
    assert!(!sys.ybus.alone(0, 0));
}

#[test]
fn remote_constraints_have_a_unique_slot_and_parallel_lines_share_theirs() {
    let mut net = radial();
    net.branches_mut()
        .push(Branch::new(BusId(42), BusId(77), 0., 0.3));
    let model = AcModel::from_network(&net).unwrap();
    let sys = AcSystem::new(&model, &[(1, 0), (1, 0)]).unwrap();
    assert_eq!(sys.remote.len(), 1);
    assert_eq!(
        sys.voltage_slot(1, 0),
        sys.jac[sys.ybus.branch[0][2] as usize][3]
    );
    assert!(!sys.ybus.alone(0, 2));
    assert!(!sys.ybus.alone(1, 1));
    assert_eq!(sys.symbolic.ncols(), 4);
    for (i, &col) in sys.order.iter().enumerate() {
        assert_eq!(sys.order_inv[col], i);
    }
    assert!(AcSystem::new(&model, &[(1, 2)]).is_err());
    let mut state = AcState::base(&model, &sys, &model.dc.gen_pg, Start::Case);
    near(state.b[sys.ybus.branch[0][1] as usize], 1. / 0.2 + 1. / 0.3);
    state.closed[0] = false;
    state.regroup(&model);
    let (_, b) = super::system::admittance(
        &sys,
        &model,
        &state.closed,
        &state.tap,
        &state.shift,
        &state.gs,
        &state.bs,
    );
    near(b[sys.ybus.branch[0][1] as usize], 1. / 0.3);
}

#[test]
fn weighted_sharing_redistributes_both_saturated_ends() {
    let weights = [1., 2., 4.];
    let (lo, hi) = ([-1., -0.5, -0.2], [1., 0.5, 0.2]);
    for sign in [-1., 1.] {
        let q = share::waterfill(&weights, &lo, &hi, 1.2 * sign);
        for (out, expect) in q.iter().zip([0.5, 0.5, 0.2]) {
            near(*out, sign * expect);
        }
    }
}

#[test]
fn locked_and_continuous_controls_limit_allowed_moves() {
    assert!(!Adjust::Locked.moves(Some(true)).allows(true));
    assert!(!Adjust::Case.moves(None).allows(false));
    assert!(Adjust::Continuous.moves(None).allows(true));
    assert!(!Adjust::Continuous.moves(Some(true)).allows(false));
    let model = AcModel::from_network(&radial()).unwrap();
    let sys = AcSystem::new(&model, &[]).unwrap();
    let mut state = AcState::base(&model, &sys, &model.dc.gen_pg, Start::Flat);
    state.set_group_voltage(&model, 1, 1.03);
    near(state.vm[1], 1.03);
    near(state.va[1], state.va[0]);
    assert!(state.shunt_on.is_empty() && state.shunt_b.is_empty());
    assert!(state.limits);
    near(state.pickup, 0.);
    state.forget_device_records();
    assert!(state.reversals.is_empty());
}
