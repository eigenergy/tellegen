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
