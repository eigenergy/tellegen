//! Analytical checks of the angle reference, active pickup and remote regulation.
use super::*;
use crate::contingency::ac::{
    tests::{near, radial},
    AcSolution,
};
use powerio::{BalancedNetwork, Branch, Bus, BusId, BusType, Generator, Load, SourceFormat};
const A: BusId = BusId(77);
const B: BusId = BusId(42);
const C: BusId = BusId(53);
const D: BusId = BusId(84);

fn opts() -> PfOptions {
    PfOptions {
        tolerance: 1e-11,
        ..Default::default()
    }
}

fn initialize(m: &AcModel, options: &PfOptions) -> (AcSystem, AcState) {
    let sys = AcSystem::new(m, &[]).unwrap();
    let state = AcState::initial(m, &sys, &m.dc.gen_pg, options);
    (sys, state)
}

fn operating_point(
    sys: &AcSystem,
    m: &AcModel,
    state: &mut AcState,
    options: &PfOptions,
) -> AcSolution {
    let mut work = AcWorkspace::new(sys);
    let outcome = solve(sys, m, state, &mut work, options);
    let s = AcSolution::from_state(sys, m, state, outcome);
    assert_eq!(s.status, PfStatus::Converged, "{s:?}");
    assert!(
        s.max_mismatch <= options.tolerance && s.unsettled.is_empty(),
        "{s:?}"
    );
    s
}

fn remote(id: BusId, n: &mut BalancedNetwork) -> &mut Generator {
    *n.source_format_mut() = SourceFormat::Psse;
    n.buses_mut().push(Bus::new(id, BusType::Pv, 230.));
    n.branches_mut().push(Branch::new(B, id, 0., 0.1));
    let mut g = Generator::new(id);
    g.regulated_bus = Some(B);
    g.qmax = 80.;
    g.qmin = -80.;
    g.pmax = 20.;
    g.vg = 1.;
    n.generators_mut().push(g);
    n.generators_mut().last_mut().unwrap()
}

// At unity receiving voltage, A supplies the active load across x = 0.2.
// Reactive support must meet both demand and the receiving-end line loss.
fn support() -> f64 {
    0.15 + (1. - (1. - 0.09_f64.powi(2)).sqrt()) / 0.2
}

#[test]
fn a_saved_remote_limit_releases_on_the_actual_regulated_voltage() {
    for (vm, qg, limit) in [(0.98, 80., QLimit::Max), (1.02, -80., QLimit::Min)] {
        let mut net = radial();
        remote(C, &mut net).qg = qg;
        net.buses_mut()[1].vm = vm;
        let m = AcModel::from_network(&net).unwrap();
        for (start, q_limits, want) in [
            (Start::Case, QLimits::Immediately, QLimit::Free),
            (Start::Solved, QLimits::Ignore, QLimit::Free),
            (Start::Auto, QLimits::Immediately, limit),
            (Start::Solved, QLimits::Immediately, limit),
        ] {
            let options = PfOptions {
                start,
                q_limits,
                ..opts()
            };
            let (sys, mut state) = initialize(&m, &options);
            assert_eq!(state.limit[2], want);
            assert_eq!(matches!(state.aux[2], Aux::Q), want != QLimit::Free);
            let s = operating_point(&sys, &m, &mut state, &options);
            assert_eq!(s.q_limit[2], QLimit::Free);
            assert!(matches!(state.aux[2], Aux::Hold { bus: 1, .. }));
            near(s.vm[1], 1.);
            near(s.vm[2], 1. + 0.1 * support());
            near(s.qg[1], s.vm[2] * support());
            near(s.va[2], s.va[1]);
        }
    }
}

#[test]
fn lost_machine_pickup_uses_rating_instead_of_placeholder_limits() {
    let mut net = radial();
    let g = &mut net.generators_mut()[0];
    g.pg = 20.;
    g.pmax = 9999.;
    g.pmin = -9999.;
    g.mbase = 80.;
    let mut h = g.clone();
    h.pg = 10.;
    h.pmax = 50.;
    h.pmin = 0.;
    let mut lost = h.clone();
    lost.pg = 15.;
    net.generators_mut().extend([h, lost]);
    for source in [&net, &net.to_normalized().unwrap()] {
        let m = AcModel::from_network(source).unwrap();
        let options = PfOptions {
            slack: Slack::Distributed,
            ..opts()
        };
        for (delta, parts) in [(0., [0.29, 0.16]), (0.30, [0.10, 0.05])] {
            let (sys, mut state) = initialize(&m, &options);
            state.gen_on[2] = false;
            state.p_change[1] = delta;
            state.refresh_injections(&m);
            let p = Participation::new(&m, &state);
            for (j, (up, down)) in [(0.60, 0.20), (0.40, 0.10), (0., 0.)]
                .into_iter()
                .enumerate()
            {
                near(p.up[j], up);
                near(p.down[j], down);
            }
            let s = operating_point(&sys, &m, &mut state, &options);
            near(s.pg[0], parts[0]);
            near(s.pg[1], parts[1]);
            near(s.pg[2], 0.);
            near(s.s_from[0].0, 0.45 - delta);
        }
    }
}

#[test]
fn a_small_slack_residual_still_selects_the_correct_participation_side() {
    let m = AcModel::from_network(&radial()).unwrap();
    for step in [Step::Halving, Step::OptimalMultiplier] {
        let options = PfOptions {
            slack: Slack::Distributed,
            step,
            ..opts()
        };
        let (sys, mut state) = initialize(&m, &options);
        operating_point(&sys, &m, &mut state, &options);
        for residue in [-3e-8, 3e-8] {
            let mut perturbed = state.clone();
            perturbed.gen_p[0] = 0.45 - residue;
            perturbed.refresh_injections(&m);
            let s = operating_point(&sys, &m, &mut perturbed, &options);
            near(s.pg[0], 0.45);
            near(perturbed.gen_p[0], 0.45);
            assert!((1..=2).contains(&s.iterations));
            let room = if residue > 0. {
                1.20 - (0.45 - residue)
            } else {
                0.45 - residue
            };
            near(perturbed.pickup, residue / room);
        }
    }
}

#[test]
fn a_reference_load_edit_changes_the_leader_while_preserving_the_other_schedule() {
    let mut n = radial();
    n.loads_mut().push(Load::new(A, 10., 4.));
    let mut g = n.generators()[0].clone();
    g.pg = 10.;
    n.generators_mut().push(g);
    let m = AcModel::from_network(&n).unwrap();
    for (dp, dq) in [(-0.12, -0.03), (0.05, 0.02)] {
        let options = opts();
        let (sys, mut state) = initialize(&m, &options);
        state.p_change[0] = dp;
        state.q_change[0] = dq;
        state.refresh_injections(&m);
        let s = operating_point(&sys, &m, &mut state, &options);
        near(s.pg[0], 0.45 - dp);
        near(s.pg[1], 0.10);
        let v2 = 0.5 - 0.03 + (0.25 - 0.03 - 0.09_f64.powi(2)).sqrt();
        near(s.qg.iter().sum(), 0.04 - dq + (1. - v2 - 0.03) / 0.2);
    }
}

#[test]
fn the_optimal_step_keeps_the_chord_history_and_rejects_a_load_beyond_the_fold() {
    let m = AcModel::from_network(&radial()).unwrap();
    let mut observed = Vec::new();
    for step in [Step::Halving, Step::OptimalMultiplier] {
        let options = PfOptions { step, ..opts() };
        let (sys, mut state) = initialize(&m, &options);
        operating_point(&sys, &m, &mut state, &options);
        let base = BaseFactor::new(&sys, &m, &state).unwrap();
        let mut update = Chord::new(&sys);
        state.p_change[1] = -0.03;
        state.refresh_injections(&m);
        let mut work = AcWorkspace::new(&sys);
        let out = solve_with(
            &sys,
            &m,
            &mut state,
            &mut work,
            &options,
            Some((&base, &mut update)),
        );
        assert_eq!(out.status, PfStatus::Converged);
        let v2 = 0.5 - 0.03 + (0.25 - 0.03 - 0.096_f64.powi(2)).sqrt();
        near(state.vm[1], v2.sqrt());
        near(state.va[1], (-0.096_f64).atan2(v2 + 0.03));
        let mut z = Mat::zeros(4, 1);
        z[(2, 0)] = 1e-4;
        assert!(update.broyden(&mut z, &mut []));
        assert!((z[(2, 0)] - 1e-4).abs() > 1e-12);
        observed.push(z[(2, 0)]);
        // P = 3 pu makes 1/4 - xQ - (xP)^2 negative.
        state.p_change[1] = -2.55;
        state.refresh_injections(&m);
        let out = solve(&sys, &m, &mut state, &mut work, &options);
        assert_ne!(out.status, PfStatus::Converged);
        assert!(out.max_mismatch > options.tolerance);
    }
    near(observed[0], observed[1]);
}

fn check_shares(s: &AcSolution) {
    // With no active injection on the two feeder ends, each plant
    // voltage is in phase with B. The line losses accrue at the plants.
    let (c, d) = (s.vm[2], s.vm[3]);
    near(s.vm[1], 1.);
    near(s.va[2], s.va[1]);
    near(s.va[3], s.va[1]);
    near((c + d - 2.) / 0.1, support());
    near(s.qg[1], c * (c - 1.) / 0.1);
    near(s.qg[2], d * (d - 1.) / 0.1);
    near(s.qg[2], 3. * s.qg[1]);
}

#[test]
fn the_heavier_plant_leads_and_the_first_online_setpoint_governs() {
    let n = super::sharing::paired_plants();
    let m = AcModel::from_network(&n).unwrap();
    assert_eq!(m.gens.rmpct, [100., 25., 75.]);
    let options = opts();
    let (sys, mut state) = initialize(&m, &options);
    assert_eq!(state.hold[3], Some((1, 1.)));
    assert_eq!(state.lead[1..], [3, 3]);
    let base = operating_point(&sys, &m, &mut state, &options);
    check_shares(&base);
    for lost in [1, 2] {
        let mut reduced = state.clone();
        reduced.gen_on[lost] = false;
        reduced.refresh_injections(&m);
        let s = operating_point(&sys, &m, &mut reduced, &options);
        let target = if lost == 1 { 0.995 } else { 1. };
        let live = 3 - lost;
        near(s.vm[1], target);
        near(s.qg[lost], 0.);
        near(s.vm[lost + 1], target);
        let need = 0.15 + (target.powi(2) - (target.powi(2) - 0.09_f64.powi(2)).sqrt()) / 0.2;
        near(s.vm[live + 1], target + 0.1 * need / target);
        near(s.qg[live], s.vm[live + 1] * need / target);
    }
}

#[test]
fn a_reference_shares_with_a_plant_on_a_retained_tie() {
    let mut n = radial();
    *n.source_format_mut() = SourceFormat::Psse;
    n.buses_mut().push(Bus::new(D, BusType::Pv, 230.));
    n.branches_mut().push(Branch::new(A, D, 0., 0.0001));
    let mut g = Generator::new(D);
    g.qmax = 80.;
    g.qmin = -80.;
    g.pmax = 20.;
    g.vg = 1.01;
    n.generators_mut().push(g);
    let m = AcModel::from_network(&n).unwrap();
    assert_eq!(m.zero_z.buses(0), [0, 2]);
    let options = opts();
    let (sys, mut state) = initialize(&m, &options);
    let s = operating_point(&sys, &m, &mut state, &options);
    near(s.vm[0], 1.);
    near(s.va[0], 0.);
    near(s.va[2], 0.);
    near(s.qg[0], s.qg[1]);
    near(s.qg[1], s.vm[2] * (s.vm[2] - 1.) / 0.0001);
    let v2 = 0.5 - 0.03 + (0.25 - 0.03 - 0.09_f64.powi(2)).sqrt();
    near(s.qg[0], (1. - v2 - 0.03) / 0.2 + (1. - s.vm[2]) / 0.0001);
}
