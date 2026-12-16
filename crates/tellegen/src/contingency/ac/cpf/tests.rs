use super::*;
use crate::contingency::ac::tests::{near, radial};
use powerio::{Branch, BusId, Load};

const X: f64 = 0.4;

fn parallel(p: f64) -> (AcModel, AcSystem, AcState, PfOptions) {
    let mut net = radial();
    net.branches_mut()[0].x = X;
    net.branches_mut()
        .push(Branch::new(BusId(77), BusId(42), 0., X));
    net.loads_mut().clear();
    net.loads_mut().push(Load::new(BusId(42), 100. * p, 0.));
    net.generators_mut()[0].pg = 100. * p;
    net.generators_mut()[0].pmax = 200.;
    let model = AcModel::from_network(&net).unwrap();
    let sys = AcSystem::new(&model, &[]).unwrap();
    let pf = PfOptions {
        tolerance: 1e-11,
        ..Default::default()
    };
    let mut state = AcState::initial(&model, &sys, &model.dc.gen_pg, &pf);
    let out = newton::solve(&sys, &model, &mut state, &mut AcWorkspace::new(&sys), &pf);
    assert_eq!(out.status, PfStatus::Converged);
    (model, sys, state, pf)
}

// Parallel reactance is X/(2-lambda). With Qd=0 the two voltage
// solutions coalesce where (X*P/(2-lambda))² reaches one quarter.
fn voltage(p: f64, lambda: f64) -> (f64, f64) {
    let z = X * p / (2. - lambda);
    let d = (0.25 - z * z).sqrt();
    let v = (0.5 + d).sqrt();
    (v, -z * z / (2. * v * d * (2. - lambda)))
}

fn run(p: f64, opts: CpfOptions) -> (CpfTrace, Option<AcState>) {
    opts.validate().unwrap();
    let (model, sys, base, pf) = parallel(p);
    let outage = Outage::new(&model, &sys, &base, &[0]);
    let initial = base.vm.clone();
    let result = trace(&model, &sys, &base, &outage, &pf, &opts);
    assert_eq!(base.vm, initial);
    assert_eq!(base.closed, [true, true]);
    result
}

#[test]
fn an_opening_reaches_the_physical_endpoint_with_the_correct_slope() {
    let (path, end) = run(0.9, CpfOptions::default());
    let end = end.unwrap();
    assert_eq!(end.closed, [false, true]);
    assert_eq!(path.stop, CpfStop::ReachedTarget);
    assert_eq!(path.controlled_status, Some(PfStatus::Converged));
    assert_eq!(path.controlled.len(), 4);
    assert_eq!(
        path.controlled_iterations,
        path.controlled
            .iter()
            .map(|p| u64::from(p.iterations))
            .sum::<u64>()
    );
    assert!(!path.arc_reached_one);
    for point in &path.controlled {
        near(point.vmin, voltage(0.9, point.lambda).0);
        assert_eq!(point.vmin_bus, 42);
    }
    near(end.vm[1], voltage(0.9, 1.).0);
    assert_eq!(path.weakest.len(), 1);
    assert!(path.weakest_ehv.is_empty());
    assert_eq!(path.weakest[0].bus, 42);
    near(path.weakest[0].dv_dlambda, voltage(0.9, 1.).1);
}

#[test]
fn fold_and_forward_slope_match_the_power_circle() {
    let p = 1.5;
    let opts = CpfOptions {
        arc_step: 0.001,
        max_arc_step: 0.002,
        ehv_kv: 230.,
        ..Default::default()
    };
    let (path, end) = run(p, opts);
    assert!(end.is_none());
    assert_eq!(path.stop, CpfStop::Fold, "{path:#?}");
    assert_eq!(path.controlled_stop, CpfStop::MinimumStep);
    assert_ne!(path.controlled_status, Some(PfStatus::Converged));
    assert!(!path.arc_reached_one);
    let expected = 2. - 2. * X * p;
    assert!((path.fold.unwrap() - expected).abs() < 5e-6, "{path:#?}");
    let lambda = path.weak_at.unwrap();
    assert!(lambda < expected);
    let (v, slope) = voltage(p, lambda);
    let w = path.weakest_ehv.first().unwrap();
    assert_eq!(w.bus, 42);
    assert!((w.vm - v).abs() < 2e-7);
    assert!(
        (w.dv_dlambda / slope - 1.).abs() < 1e-4,
        "{w:?}, expected {slope}"
    );
    assert_eq!(path.beyond_limits, 0);
    assert_eq!(path.arc_status, Some(PfStatus::Converged));
    assert!(
        path.arc_iterations
            >= path
                .arclength
                .iter()
                .map(|p| u64::from(p.iterations))
                .sum::<u64>()
    );
}

#[test]
fn an_arc_only_endpoint_retains_the_controlled_failure() {
    let (path, end) = run(
        0.9,
        CpfOptions {
            step_iterations: 0,
            ..Default::default()
        },
    );
    assert!(end.is_none());
    assert!(path.controlled.is_empty());
    assert_eq!(path.controlled_iterations, 0);
    assert_eq!(path.controlled_status, Some(PfStatus::IterationLimit));
    assert_eq!(path.controlled_stop, CpfStop::MinimumStep);
    assert_eq!(path.stop, CpfStop::ReachedTarget);
    assert!(path.arc_reached_one);
    let last = path.arclength.last().unwrap();
    near(last.lambda, 1.);
    near(last.vmin, voltage(0.9, 1.).0);
    near(path.lambda, 0.);
}

#[test]
fn natural_and_arc_limits_keep_distinct_stop_reasons() {
    let (natural, end) = run(
        0.9,
        CpfOptions {
            max_controlled_steps: 1,
            max_arc_steps: 0,
            ..Default::default()
        },
    );
    assert!(end.is_none());
    assert_eq!(natural.stop, CpfStop::StepLimit);
    near(natural.lambda, 0.25);
    let (arc, end) = run(
        1.5,
        CpfOptions {
            max_arc_steps: 1,
            ..Default::default()
        },
    );
    assert!(end.is_none());
    assert_eq!(arc.stop, CpfStop::StepLimit);
    assert_eq!(arc.controlled_stop, CpfStop::MinimumStep);
    assert!(arc.fold.is_none());
}

#[test]
fn one_branch_is_removed_once_and_its_derivative_matches_finite_differences() {
    let (model, sys, base, _) = parallel(0.8);
    let event = Outage::new(&model, &sys, &base, &[0, 0]);
    let mut d = vec![0.; 4];
    event.derivative(&base, &mut d);
    near(d[2], 0.4);
    near(d[3], 0.);
    let at = |lambda| {
        let mut trial = base.clone();
        event.take(&mut trial, lambda);
        let mut f = [0.; 4];
        newton::mismatch(
            &sys,
            &model,
            &trial,
            &trial.va,
            &trial.vm,
            &mut [(0., 0.); 2],
            &mut f,
        );
        f
    };
    let (plus, minus) = (at(0.51), at(0.49));
    for k in 0..4 {
        near((plus[k] - minus[k]) / 0.02, d[k]);
    }
}

#[test]
fn invalid_step_ranges_fail_before_continuation() {
    for bad in [f64::NAN, 0., -1., f64::INFINITY] {
        assert!(CpfOptions {
            min_step: bad,
            ..Default::default()
        }
        .validate()
        .is_err());
        assert!(CpfOptions {
            arc_step: bad,
            ..Default::default()
        }
        .validate()
        .is_err());
    }
    assert!(CpfOptions {
        past_fold: 0,
        ..Default::default()
    }
    .validate()
    .is_err());
    assert!(CpfOptions {
        min_step: 0.3,
        ..Default::default()
    }
    .validate()
    .is_err());
    assert!(CpfOptions {
        ehv_kv: f64::NAN,
        ..Default::default()
    }
    .validate()
    .is_err());
}

#[test]
fn reactive_demand_shifts_the_fold_of_unequal_parallel_branches() {
    for (p, q, removed, kept) in [
        (1.2_f64, 0.2_f64, 2., 2.5),
        (0.95, 0.45, 3., 2.),
        (1.6, -0.2, 2.5, 2.),
    ] {
        let mut net = radial();
        net.branches_mut()[0].x = 1. / removed;
        net.branches_mut()
            .push(Branch::new(BusId(77), BusId(42), 0., 1. / kept));
        net.loads_mut().clear();
        net.loads_mut()
            .push(Load::new(BusId(42), 100. * p, 100. * q));
        let model = AcModel::from_network(&net).unwrap();
        let sys = AcSystem::new(&model, &[]).unwrap();
        let pf = PfOptions {
            tolerance: 1e-11,
            ..Default::default()
        };
        let mut state = AcState::initial(&model, &sys, &model.dc.gen_pg, &pf);
        let out = newton::solve(&sys, &model, &mut state, &mut AcWorkspace::new(&sys), &pf);
        assert_eq!(out.status, PfStatus::Converged);
        let event = Outage::new(&model, &sys, &state, &[0]);
        let opts = CpfOptions {
            arc_step: 0.002,
            max_arc_step: 0.003,
            ..Default::default()
        };
        let (path, end) = trace(&model, &sys, &state, &event, &pf, &opts);
        assert_eq!(path.stop, CpfStop::Fold);
        assert!(end.is_none());
        let expected = (kept + removed - 2. * (q + p.hypot(q))) / removed;
        assert!((path.fold.unwrap() - expected).abs() < 5e-6);
    }
}

#[test]
fn a_singular_initial_tangent_stops_without_a_fold_estimate() {
    // At lambda zero, Xeq=0.2, P=0, Q=1.25 and vm=0.5 both
    // satisfy balance and make dQ/dV exactly zero.
    let mut net = radial();
    net.branches_mut()[0].x = X;
    net.branches_mut()
        .push(Branch::new(BusId(77), BusId(42), 0., X));
    net.loads_mut().clear();
    net.loads_mut().push(Load::new(BusId(42), 0., 125.));
    net.buses_mut()[1].vm = 0.5;
    let model = AcModel::from_network(&net).unwrap();
    let sys = AcSystem::new(&model, &[]).unwrap();
    let pf = PfOptions::default();
    let base = AcState::initial(&model, &sys, &model.dc.gen_pg, &pf);
    let event = Outage::new(&model, &sys, &base, &[0]);
    let (path, end) = trace(
        &model,
        &sys,
        &base,
        &event,
        &pf,
        &CpfOptions {
            max_controlled_steps: 0,
            ..Default::default()
        },
    );
    assert_eq!(path.stop, CpfStop::Singular);
    assert!(path.fold.is_none() && path.weakest.is_empty() && end.is_none());
}

#[test]
fn an_unrepresentable_arc_step_cannot_repeat_an_accepted_point() {
    let tiny = f64::from_bits(1);
    let (path, end) = run(
        0.9,
        CpfOptions {
            max_controlled_steps: 1,
            min_arc_step: tiny,
            arc_step: tiny,
            ..Default::default()
        },
    );
    assert_eq!(path.stop, CpfStop::MinimumStep);
    assert!(path.arclength.is_empty());
    assert!(end.is_none());
}

#[test]
fn an_adaptive_arc_resolves_the_turn_on_a_lossy_parallel_pair() {
    // Z conj(S) = d + j h, u = |V|² and C = 2 - lambda. The
    // receiving-end equation is u² + (2d/C - E²)u + |Z S|²/C² = 0.
    // Its double root occurs at C = 2(d + |Z S|)/E².
    let (r, x, e) = (0.04_f64, 0.38_f64, 1.025_f64);
    let (p, q) = (1.4_f64, 0.3_f64);
    let critical = 2. * (r * p + x * q + r.hypot(x) * p.hypot(q)) / e.powi(2);
    for expected in [0.04, 0.25, 0.5, 0.727, 0.956] {
        let scale = (2. - expected) / critical;
        let (p, q) = (p * scale, q * scale);
        let mut net = radial();
        net.buses_mut()[0].vm = e;
        let g = &mut net.generators_mut()[0];
        g.vg = e;
        g.pg = 100. * p;
        g.pmax = 300.;
        g.qmax = 500.;
        net.branches_mut().clear();
        net.branches_mut()
            .extend(vec![Branch::new(BusId(77), BusId(42), r, x); 2]);
        net.loads_mut().clear();
        net.loads_mut()
            .push(Load::new(BusId(42), 100. * p, 100. * q));
        let model = AcModel::from_network(&net).unwrap();
        let sys = AcSystem::new(&model, &[]).unwrap();
        let pf = PfOptions {
            tolerance: 1e-10,
            max_iterations: 40,
            ..Default::default()
        };
        let mut state = AcState::initial(&model, &sys, &model.dc.gen_pg, &pf);
        let res = newton::solve(&sys, &model, &mut state, &mut AcWorkspace::new(&sys), &pf);
        assert_eq!(res.status, PfStatus::Converged);
        let event = Outage::new(&model, &sys, &state, &[0]);
        // Force a long diagnostic path so the step size grows.
        let opts = CpfOptions {
            max_controlled_steps: 0,
            ..Default::default()
        };
        let (path, end) = trace(&model, &sys, &state, &event, &pf, &opts);
        assert_eq!(path.controlled_stop, CpfStop::StepLimit);
        assert_eq!(path.stop, CpfStop::Fold);
        assert!(end.is_none() && !path.arc_reached_one);
        let actual = path.fold.unwrap();
        assert!((actual - expected).abs() < 1e-4, "{actual} vs {expected}");
        for point in path.arclength {
            let c = 2. - point.lambda;
            let u = point.vmin.powi(2);
            let d = r * p + x * q;
            let h = x * p - r * q;
            let residual = u * u + (2. * d / c - e * e) * u + (d * d + h * h) / (c * c);
            assert!(residual.abs() < 2e-7);
        }
    }
}
