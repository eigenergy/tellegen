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

#[test]
fn a_near_turn_tangent_uses_the_same_forward_fraction() {
    // Two parallel 0.5 pu reactances with P=1.375, Q=0. The fold
    // occurs at lambda=0.625, exactly representable in binary.
    let mut net = radial();
    net.branches_mut().clear();
    net.branches_mut()
        .extend(vec![Branch::new(BusId(77), BusId(42), 0., 0.5); 2]);
    net.loads_mut().clear();
    net.loads_mut().push(Load::new(BusId(42), 137.5, 0.));
    let g = &mut net.generators_mut()[0];
    g.pg = 137.5;
    g.pmax = 500.;
    g.qmax = 500.;
    let model = AcModel::from_network(&net).unwrap();
    let sys = AcSystem::new(&model, &[]).unwrap();
    for tolerance in [1e-8, 1e-10] {
        let pf = PfOptions {
            tolerance,
            max_iterations: 60,
            ..Default::default()
        };
        let mut base = AcState::initial(&model, &sys, &model.dc.gen_pg, &pf);
        let res = newton::solve(&sys, &model, &mut base, &mut AcWorkspace::new(&sys), &pf);
        assert_eq!(res.status, PfStatus::Converged);
        let event = Outage::new(&model, &sys, &base, &[0]);
        for step in [0.02, 0.0201402, 0.0201403] {
            let opts = CpfOptions {
                min_step: 0.25,
                arc_step: step,
                max_arc_step: step,
                max_arc_steps: 30,
                ..Default::default()
            };
            let (t, end) = trace(&model, &sys, &base, &event, &pf, &opts);
            assert!(end.is_none() && t.stop == CpfStop::Fold && !t.arc_reached_one);
            assert_eq!(t.controlled_stop, CpfStop::MinimumStep);
            assert_eq!(t.lambda, 0.5);
            let total = t
                .arclength
                .iter()
                .map(|p| u64::from(p.iterations))
                .sum::<u64>();
            if step == 0.0201403 {
                // Roundoff can put the last forward point on either side
                // of the exact singularity. Never infer a full opening.
                continue;
            }
            assert_eq!(t.weak_at, Some(t.arclength[13].lambda));
            let lambda = t.weak_at.unwrap();
            let gap = 0.625 - lambda;
            assert!(gap > 0.);
            if step > 0.02 {
                assert!(gap < 1e-11);
            }
            assert_eq!(t.arc_iterations, total + u64::from(step > 0.02));
            // Factor the discriminant to preserve accuracy at the turn.
            let den = 2. - lambda;
            let root = (gap * (1.375 + den)).sqrt() / den;
            let v = ((1. + root) * 0.5).sqrt();
            let expected = -(1. - root * root) / (4. * v * root * den);
            let point = t.weakest[0];
            assert_eq!(point.bus, 42);
            assert!((point.vm - v).abs() < 2e-7);
            assert!(
                (expected / point.dv_dlambda - 1.).abs() < 1e-4,
                "{point:?} vs {expected:?}"
            );
        }
    }
}

#[test]
fn series_differences_match_the_frozen_network_and_opening() {
    use powerio::BranchCharging;
    let mut net = radial();
    net.branches_mut()[0].tap = 1.12;
    net.branches_mut()[0].shift = -5.;
    net.branches_mut()[0].r = 0.012;
    net.branches_mut()
        .push(Branch::new(BusId(77), BusId(42), 0.03, 0.15));
    net.branches_mut()[0].charging = Some(BranchCharging::new(0.002, 0.014, 0.003, -0.008));
    net.branches_mut()[1].charging = Some(BranchCharging::new(0.001, 0.02, 0., 0.014));
    let model = AcModel::from_network(&net).unwrap();
    let sys = AcSystem::new(&model, &[]).unwrap();
    let mut st = AcState::initial(&model, &sys, &model.dc.gen_pg, &PfOptions::default());
    st.va[1] = -0.22;
    st.vm[1] = 0.93;
    st.gs[1] += 0.012;
    st.bs[1] -= 0.017;
    st.g[sys.ybus.diag[1] as usize] += 0.012;
    st.b[sys.ybus.diag[1] as usize] -= 0.017;
    let mut work = AcWorkspace::new(&sys);
    let event = Outage::new(&model, &sys, &st, &[1, 1]);
    event.open(&mut st);
    event.take(&mut st, 0.713);
    let err = newton::mismatch(&sys, &model, &st, &st.va, &st.vm, &mut work.s, &mut work.f);
    let powers = work.s.clone();
    near(
        terminal_balance(&sys, &model, &event, &st, 0.713, &mut work),
        err,
    );
    for (a, b) in powers.iter().zip(&work.s) {
        near(a.0, b.0);
        near(a.1, b.1);
    }
}

#[test]
fn a_fold_just_before_full_opening_is_still_a_diagnostic() {
    let gap = 1e-6;
    let (path, end) = run((1. + gap) / (2. * X), CpfOptions::default());
    assert_eq!(path.stop, CpfStop::Fold);
    assert_eq!(path.controlled_stop, CpfStop::MinimumStep);
    assert!(path.lambda < 1. && !path.arc_reached_one && end.is_none());
    assert!((path.fold.unwrap() - (1. - gap)).abs() < 1e-7);
}

#[test]
fn a_small_accepted_mismatch_can_distort_the_forward_slope() {
    let p = 1.5;
    let (model, sys, mut st, _) = parallel(p);
    let event = Outage::new(&model, &sys, &st, &[0]);
    let lambda = 2. - 2. * X * p - 2_f64.powi(-22);
    event.open(&mut st);
    event.take(&mut st, lambda);

    // For a unit sending voltage, Im(V) fixes P and Q = 0 gives
    // (Re(V) - 1/2)² = 1/4 - Im(V)². Perturb the distance to the
    // double root, keeping the active balance exact.
    let im = -X * p / (2. - lambda);
    let re = 0.5 + (1. + 1. / 256.) * (0.25 - im * im).sqrt();
    st.vm[1] = im.hypot(re);
    st.va[1] = im.atan2(re);
    let tol = 1e-8;
    let mut work = AcWorkspace::new(&sys);
    assert!(terminal_balance(&sys, &model, &event, &st, lambda, &mut work) < tol);
    let d = slope(&sys, &model, &event, &st, &mut work).unwrap();
    let (v, expected) = voltage(p, lambda);
    assert!((st.vm[1] - v).abs() > 2e-7);
    assert!((expected / d[3] - 1.).abs() > 1e-4);
    let mut peak = (lambda, d, st.clone());
    let count = refine_peak(&sys, &model, &event, &mut work, st, &mut peak, tol);
    assert_eq!(peak.0, lambda);
    assert!((peak.2.vm[1] - v).abs() < 2e-7);
    assert!((expected / peak.1[3] - 1.).abs() < 1e-4);
    assert_eq!(count, 1);
}

#[test]
fn a_stiff_leaf_keeps_the_forward_tangent_at_the_same_fraction() {
    use powerio::{Bus, BusType};
    let mut net = radial();
    net.buses_mut().push(Bus::new(BusId(89), BusType::Pq, 230.));
    net.branches_mut().clear();
    net.branches_mut()
        .extend(vec![Branch::new(BusId(77), BusId(42), 0., 0.5); 2]);
    net.branches_mut()
        .push(Branch::new(BusId(42), BusId(89), 0., 1. / 32768.));
    net.loads_mut().clear();
    net.loads_mut().push(Load::new(BusId(42), 137.5, 0.));
    let g = &mut net.generators_mut()[0];
    g.pg = 137.5;
    g.pmax = 500.;
    g.qmax = 500.;
    let model = AcModel::from_network(&net).unwrap();
    let sys = AcSystem::new(&model, &[]).unwrap();
    let mut base = AcState::initial(&model, &sys, &model.dc.gen_pg, &PfOptions::default());
    let event = Outage::new(&model, &sys, &base, &[0]);
    let lambda = 0.625 - 2_f64.powi(-27);
    event.open(&mut base);
    event.take(&mut base, lambda);
    let mut work = AcWorkspace::new(&sys);
    // Zero current into the leaf. The exact receiving phasor satisfies
    // Im(V) = -P/B and Re(V) = (1 + sqrt(1 - 4 Im(V)^2))/2.
    let b = 2. * (2. - lambda);
    let im = -1.375 / b;
    let root = ((b - 2.75) * (b + 2.75)).sqrt() / b;
    let v = ((1. + root) * 0.5).sqrt();
    let expected = 2.75 * im / (b * b * root * v);
    for (scale, steps) in [(1.001, 1), (1.05, 2), (0.8, 3), (0.6, 2), (0.4, 1)] {
        // Perturb the distance to the fold while staying inside the residual bound.
        let mut st = base.clone();
        let re = (1. + scale * root) * 0.5;
        st.vm[1..].fill(im.hypot(re));
        st.va[1..].fill(im.atan2(re));
        let d = slope(&sys, &model, &event, &st, &mut work).unwrap();
        let original = d[3];
        let mut peak = (lambda, d, st);
        let count = refine_peak(
            &sys,
            &model,
            &event,
            &mut work,
            base.clone(),
            &mut peak,
            1e-8,
        );

        assert_eq!(count, steps);
        assert_eq!(peak.0, lambda);
        if scale == 0.4 {
            // The first change would exceed half of the original peak.
            assert_eq!(peak.1[3], original);
        } else if scale == 0.6 {
            // A second change would take the cumulative motion past half.
            // The first Newton step on r² = 1 gives (r + 1/r)/2.
            assert!((expected / peak.1[3] - 0.5 * (scale + 1. / scale)).abs() < 1e-4);
        } else {
            assert!((expected / peak.1[3] - 1.).abs() < 1e-4);
            assert!((peak.2.vm[1] - v).abs() < 2e-7);
        }
    }
}
// Place the analytical turn just past a natural step, so the equations
// can meet the mismatch tolerance before the voltage settles.
fn near_limit(lambda: f64, budget: u32, arc_steps: u32) -> (CpfTrace, Option<AcState>) {
    let p = (2. - lambda - 3e-5) / (2. * X);
    let (model, sys, base, mut pf) = parallel(p);
    pf.tolerance = 1e-8;
    let opts = CpfOptions {
        step_iterations: budget,
        max_arc_steps: arc_steps,
        ..Default::default()
    };
    let event = Outage::new(&model, &sys, &base, &[0]);
    trace(&model, &sys, &base, &event, &pf, &opts)
}

fn check_last(path: &CpfTrace, lambda: f64) {
    let p = (2. - lambda - 3e-5) / (2. * X);
    let last = path.controlled.last().unwrap();
    let (v, slope) = voltage(p, lambda);
    assert_eq!(last.lambda, lambda);
    assert_eq!(last.vmin_bus, 42);
    assert_eq!(path.weak_at, Some(lambda));
    assert_eq!(path.weakest[0].vm, last.vmin);
    assert!((last.vmin - v).abs() < 2e-7);
    assert!((slope / path.weakest[0].dv_dlambda - 1.).abs() < 1e-4);
}

#[test]
fn the_controlled_endpoint_and_its_slope_share_the_same_voltage() {
    let (path, end) = near_limit(1., 12, 0);
    assert_eq!(path.stop, CpfStop::ReachedTarget);
    check_last(&path, 1.);
    let last = path.controlled.last().unwrap();
    assert_eq!(end.unwrap().vm[1], last.vmin);
    // The final segment uses its entire budget at ten corrections.
    // Prior chord updates are included in the step total.
    let (limited, _) = near_limit(1., 10, 0);
    let capped = limited.controlled.last().unwrap();
    assert_eq!(capped.lambda, last.lambda);
    assert_eq!(capped.iterations + 1, last.iterations);
    assert_eq!(
        limited.controlled_iterations + 1,
        path.controlled_iterations
    );
}

#[test]
fn the_last_controlled_point_can_be_the_initial_forward_peak() {
    let (path, end) = near_limit(0.75, 12, 120);
    assert_eq!(path.controlled_stop, CpfStop::MinimumStep);
    assert_eq!(path.stop, CpfStop::Fold);
    assert!(end.is_none());
    check_last(&path, 0.75);
    let (natural, end) = near_limit(0.75, 12, 0);
    assert!(end.is_none());
    assert_eq!(natural.stop, path.controlled_stop);
    assert_eq!(natural.controlled_iterations, path.controlled_iterations);
    assert_eq!(
        natural.controlled.last().unwrap().vmin,
        path.controlled.last().unwrap().vmin
    );
}

#[test]
fn a_terminal_correction_cannot_release_a_reactive_limit() {
    let p = (1. - 3e-5) / (2. * X);
    let (model, sys, base, mut pf) = parallel(p);
    pf.tolerance = 1e-8;
    let event = Outage::new(&model, &sys, &base, &[0]);
    let (mut path, end) = near_limit(1., 10, 0);
    let mut state = end.unwrap();
    // A controller at its lower bound supplies zero Q. Its setpoint
    // lies between the accepted voltage and the proposed correction.
    let v = state.vm[1];
    let exact = voltage(p, 1.).0;
    assert!(v > exact);
    state.hold[1] = Some((1, (v + exact) / 2.));
    state.limit[1] = crate::contingency::ac::QLimit::Min;
    state.q_max[1] = 1.;
    let mut work = AcWorkspace::new(&sys);
    let mut d = slope(&sys, &model, &event, &state, &mut work).unwrap();
    let original = d.clone();
    let last = *path.controlled.last().unwrap();
    let count = path.controlled_iterations;
    refine_controlled(
        &sys,
        &model,
        &event,
        &pf,
        &mut work,
        &mut path,
        (&mut state, &mut d),
    );
    assert_eq!(path.controlled_iterations, count + 1);
    assert_eq!(path.controlled.last().unwrap().iterations, last.iterations);
    assert_eq!(path.controlled.last().unwrap().vmin, v);
    assert_eq!(state.vm[1], v);
    assert_eq!(state.limit[1], crate::contingency::ac::QLimit::Min);
    assert_eq!(d, original);
}
