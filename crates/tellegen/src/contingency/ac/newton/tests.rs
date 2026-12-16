use super::*;
use crate::contingency::ac::chord::{BaseFactor as Factor, Chord as Update};
use crate::contingency::ac::tests::{near, radial};

fn tapped() -> (AcModel, AcSystem, AcState) {
    let mut net = radial();
    let line = &mut net.branches_mut()[0];
    line.r = 0.045;
    line.tap = 0.97;
    line.shift = -2.;
    let model = AcModel::from_network(&net).unwrap();
    let sys = AcSystem::new(&model, &[]).unwrap();
    let mut state = AcState::initial(&model, &sys, &model.dc.gen_pg, &PfOptions::default());
    state.va[1] = -0.12;
    state.vm[1] = 0.93;
    (model, sys, state)
}

#[test]
fn the_quadratic_step_respects_bounds_stationary_points_and_flat_ties() {
    // The scalar mismatch 1 - alpha * mu + c * mu^2 has a known
    // zero at u. Its other zero, when positive, is beyond 2.
    for alpha in [0.25, 0.875, 1.] {
        for i in 1..200 {
            let u = f64::from(i) / 100.;
            let c = (alpha * u - 1.) / (u * u);
            let mu = multiplier([-alpha, alpha * alpha, c, -alpha * c, c * c]);
            near(mu, u);
        }
    }
    near(multiplier([-0.25, 0.0625, 0., 0., 0.]), 2.);
    near(multiplier([0.; 5]), 1.);
    // At the flat upper root (1 - mu/2)^2, check mismatch directly.
    let mu = multiplier([-1., 1., 0.25, -0.25, 0.0625]);
    near((1. - mu / 2.).powi(2), 0.);
}

#[test]
fn the_quadratic_step_weights_the_balance_row_but_ignores_fixed_voltage_and_angle() {
    let (_, _, state) = tapped();
    let before = [1e4, -1e4, 1., 0.];
    let trial = [2., 0., 0., 0.];
    let choose = |balance| optimal_multiplier(&state, &before, &trial, 1., balance);
    near(choose(None), 1.);
    // (1 - mu)^2 + 2 mu^4 is strictly convex and stationary at 1/2.
    near(choose(Some((0., 2f64.sqrt()))), 0.5);
}

#[test]
fn each_jacobian_column_matches_the_ac_equations() {
    let (model, sys, mut state) = tapped();
    state.p_zip_change[1] = [0.08, 0.02];
    state.q_zip_change[1] = [-0.03, 0.015];
    let mut work = AcWorkspace::new(&sys);
    injections(&sys, &state, &state.va, &state.vm, &mut work.s);
    assert!(factor_here(&sys, &model, &state, &mut work));
    let ptr = sys.symbolic.col_ptr();
    let rows = sys.symbolic.row_idx();
    for c in 0..4 {
        let shifted = |delta: f64| {
            let (mut va, mut vm) = (state.va.clone(), state.vm.clone());
            if c % 2 == 0 {
                va[c / 2] += delta;
            } else {
                vm[c / 2] += delta;
            }
            let mut f = [0.; 4];
            mismatch(&sys, &model, &state, &va, &vm, &mut [(0., 0.); 2], &mut f);
            f
        };
        let h = 1e-5;
        let (a, b) = (shifted(h), shifted(-h));
        let mut col = [0.; 4];
        for p in ptr[c]..ptr[c + 1] {
            col[rows[p]] = work.values[p];
        }
        for r in 0..4 {
            assert!(
                (col[r] - (a[r] - b[r]) / (2. * h)).abs() < 2e-8,
                "row {r}, column {c}"
            );
        }
    }
}

#[test]
fn adjoint_and_primal_forward_substitutions_are_dual() {
    let (model, sys, state) = tapped();
    let mut work = AcWorkspace::new(&sys);
    injections(&sys, &state, &state.va, &state.vm, &mut work.s);
    assert!(factor_here(&sys, &model, &state, &mut work));
    let a = [0.3, -0.1, 1.4, -0.2];
    let b = [0., 1., 2., 3.];
    let mut x = Mat::from_fn(4, 2, |r, c| if c == 0 { a[r] } else { b[r] });
    column_mut(&mut work.adj, 0).copy_from_slice(&b);
    assert!(work.solve(&sys, &mut x));
    assert!(adjoint(&sys, &mut work));
    for j in 0..2 {
        let v = if j == 0 { a } else { b };
        let dot = |a: &[f64], b: &[f64]| a.iter().zip(b).map(|(x, y)| x * y).sum();
        near(dot(column(&x, j), &b), dot(column(&work.adj, 0), &v));
    }
}

#[test]
fn local_correction_matches_refactorization_and_drops_a_singular_secant() {
    let (model, sys, mut state) = tapped();
    let factor = Factor::new(&sys, &model, &state).unwrap();
    let mut chord = Update::new(&sys);
    state.q_zip_change[1] = [0.005, 0.04];
    let mut work = AcWorkspace::new(&sys);
    mismatch(
        &sys,
        &model,
        &state,
        &state.va,
        &state.vm,
        &mut work.s,
        &mut work.f,
    );
    assert!(factor_here(&sys, &model, &state, &mut work));
    assert!(factored_step(&sys, &mut work));
    assert!(chord.setup(&sys, &model, &factor, &state));
    assert!(chord.ready);
    let mut corrected = Mat::zeros(4, 1);
    assert!(chord.step(&sys, &factor, &work.f, &mut corrected));
    for r in 0..4 {
        near(corrected[(r, 0)], work.rhs[(r, 0)]);
    }
    chord.remember(column(&corrected, 0), &[]);
    assert!(!chord.broyden(&mut corrected, &mut []));
    assert!(chord.broyden(&mut corrected, &mut []));
}

fn run(net: &powerio::BalancedNetwork, options: PfOptions) -> (AcState, Outcome) {
    options.validate().unwrap();
    let model = AcModel::from_network(net).unwrap();
    let sys = AcSystem::new(&model, &[]).unwrap();
    let mut state = AcState::initial(&model, &sys, &model.dc.gen_pg, &options);
    let mut work = AcWorkspace::new(&sys);
    let result = solve(&sys, &model, &mut state, &mut work, &options);
    if result.status == PfStatus::Converged {
        assert!(result.max_mismatch <= options.tolerance);
        assert!(!result.unsettled.capped());
        assert!(result.unsettled.caps().is_empty());
    }
    (state, result)
}

fn exact(p: f64, q: f64) -> (f64, f64) {
    // v sin(a) = -x p and v cos(a) = v^2 + x q. Use the larger root.
    let x = 0.2;
    let v2 = 0.5 - x * q + (0.25 - x * q - (x * p).powi(2)).sqrt();
    (v2.sqrt(), (-x * p).atan2(v2 + x * q))
}

#[test]
fn two_bus_solution_satisfies_the_power_circle_with_either_step_rule() {
    let (v, a) = exact(0.45, 0.15);
    for step in [Step::Halving, Step::OptimalMultiplier] {
        let (state, out) = run(
            &radial(),
            PfOptions {
                step,
                tolerance: 1e-11,
                ..Default::default()
            },
        );
        assert_eq!(out.status, PfStatus::Converged);
        near(state.vm[1], v);
        near(state.va[1], a);
        assert_eq!(out.share_rounds, 0);
        assert!(out.iterations > 0);
    }
}

#[test]
fn the_iteration_budget_counts_updates_and_allows_a_zero_step_check() {
    for max_iterations in [0, 1] {
        let (_, out) = run(
            &radial(),
            PfOptions {
                max_iterations,
                ..Default::default()
            },
        );
        assert_eq!(out.status, PfStatus::IterationLimit);
        assert_eq!(out.iterations, max_iterations);
        if max_iterations == 0 {
            near(out.max_mismatch, 0.45);
        }
    }
    let mut net = radial();
    net.loads_mut().clear();
    net.generators_mut()[0].pg = 0.;
    let (_, out) = run(
        &net,
        PfOptions {
            max_iterations: 0,
            ..Default::default()
        },
    );
    assert_eq!(out.status, PfStatus::Converged);
    assert_eq!(out.iterations, 0);
}

#[test]
fn strict_bounds_and_fixed_output_match_the_equivalent_pq_load() {
    use powerio::{BusId, BusType, Generator};
    let mut net = radial();
    net.buses_mut()[1].kind = BusType::Pv;
    let mut g = Generator::new(BusId(42));
    g.pmax = 10.;
    g.qmax = 5.;
    g.qmin = -5.;
    net.generators_mut().push(g);
    for (setpoint, minimum, bound, q) in [
        (1.0, -5., QLimit::Max, 0.05),
        (0.92, -5., QLimit::Min, -0.05),
        (1., 5., QLimit::Max, 0.05),
    ] {
        net.generators_mut()[1].vg = setpoint;
        net.generators_mut()[1].qmin = minimum;
        for q_limits in [QLimits::Immediately, QLimits::AfterMismatch(1e-4)] {
            let (state, out) = run(
                &net,
                PfOptions {
                    q_limits,
                    tolerance: 1e-11,
                    ..Default::default()
                },
            );
            assert_eq!(out.status, PfStatus::Converged);
            let (v, a) = exact(0.45, 0.15 - q);
            near(state.vm[1], v);
            near(state.va[1], a);
            near(state.qg[1], q);
            assert_eq!(state.limit[1], bound);
        }
        let (unconstrained, out) = run(
            &net,
            PfOptions {
                q_limits: QLimits::Ignore,
                ..Default::default()
            },
        );
        assert_eq!(out.status, PfStatus::Converged);
        near(unconstrained.vm[1], setpoint);
        assert_eq!(unconstrained.limit[1], QLimit::Free);
    }
}

#[test]
fn distributed_pickup_uses_available_room_and_reports_exhaustion() {
    let mut net = radial();
    let mut second = net.generators()[0].clone();
    net.generators_mut()[0].pg = 20.;
    net.generators_mut()[0].pmax = 50.;
    second.pg = 5.;
    second.pmax = 15.;
    net.generators_mut().push(second);
    let opts = PfOptions {
        slack: Slack::Distributed,
        tolerance: 1e-11,
        ..Default::default()
    };
    let (state, out) = run(&net, opts.clone());
    assert_eq!(out.status, PfStatus::Converged);
    near(state.gen_p[0], 0.35);
    near(state.gen_p[1], 0.10);
    near(state.pickup, 0.5);
    net.generators_mut()[0].pmax = 25.;
    let (_, out) = run(&net, opts.clone());
    assert_eq!(out.status, PfStatus::SlackLimit);
    let (_, out) = run(
        &net,
        PfOptions {
            max_iterations: 1,
            ..opts
        },
    );
    assert_eq!(out.status, PfStatus::IterationLimit);
}

#[test]
fn repeated_solve_with_the_base_factor_matches_a_new_solve() {
    let model = AcModel::from_network(&radial()).unwrap();
    let sys = AcSystem::new(&model, &[]).unwrap();
    let opts = PfOptions {
        tolerance: 1e-11,
        ..Default::default()
    };
    let mut state = AcState::initial(&model, &sys, &model.dc.gen_pg, &opts);
    let mut work = AcWorkspace::new(&sys);
    assert_eq!(
        solve(&sys, &model, &mut state, &mut work, &opts).status,
        PfStatus::Converged
    );
    let base = Factor::new(&sys, &model, &state).unwrap();
    let mut update = Update::new(&sys);
    state.p_change[1] = -0.02;
    state.refresh_injections(&model);
    let mut fresh = state.clone();
    let out = solve_with(
        &sys,
        &model,
        &mut state,
        &mut work,
        &opts,
        Some((&base, &mut update)),
    );
    assert_eq!(out.status, PfStatus::Converged);
    assert_eq!(
        solve(&sys, &model, &mut fresh, &mut work, &opts).status,
        PfStatus::Converged
    );
    let (v, a) = exact(0.47, 0.15);
    near(fresh.va[1], a);
    near(state.vm[1], v);
    near(state.vm[1], fresh.vm[1]);
    near(state.va[1], fresh.va[1]);
}

#[test]
fn invalid_thresholds_do_not_disable_stopping_or_limit_checks() {
    for t in [0., -1., f64::NAN, f64::INFINITY] {
        assert!(PfOptions {
            tolerance: t,
            ..Default::default()
        }
        .validate()
        .is_err());
        assert!(PfOptions {
            q_limits: QLimits::AfterMismatch(t),
            ..Default::default()
        }
        .validate()
        .is_err());
    }
}

#[test]
fn a_negative_root_of_the_voltage_equation_is_not_an_operating_point() {
    // With only capacitive demand the scalar equation v² - v - 0.03 = 0
    // has one negative root. A small, positive starting value can reach it.
    let mut net = radial();
    net.loads_mut().clear();
    net.loads_mut()
        .push(powerio::Load::new(powerio::BusId(42), 0., -15.));
    net.generators_mut()[0].pg = 0.;
    net.buses_mut()[1].vm = 0.02;
    let (_, out) = run(&net, PfOptions::default());
    assert_eq!(out.status, PfStatus::Diverged);
    net.buses_mut()[1].vm = 1.0;
    let (state, out) = run(&net, PfOptions::default());
    assert_eq!(out.status, PfStatus::Converged);
    near(state.vm[1], exact(0., -0.15).0);
}

#[test]
fn optimal_step_can_be_stationary_at_the_lower_bound() {
    let (a, b, c) = (3e-6, -3e-6, -2.997);
    let mu = multiplier([a * b, b * b, a * c, b * c, c * c]);
    assert_eq!(mu, 1e-3);
}
