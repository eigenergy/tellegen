use super::*;
use crate::contingency::Prepare;
use powerio::network::ImpedanceCorrectionPoint as Point;
use powerio::{
    Branch, BranchCharging, Bus, BusType, Generator, Impedance, Shunt, Transformer3W,
    TransformerControl, TransformerControlMode, Winding,
};
use serde_json::json;

fn near(x: f64, y: f64) {
    assert!((x - y).abs() <= 3e-12 * y.abs().max(1.), "{x} != {y}");
}

fn close(x: C, y: C) {
    near(x.0, y.0);
    near(x.1, y.1);
}

fn circuit(lines: Vec<Branch>) -> BalancedNetwork {
    let mut buses = Vec::new();
    for i in 1..=3 {
        let mut bus = Bus::new(
            BusId(i),
            if i == 1 { BusType::Ref } else { BusType::Pq },
            115.,
        );
        bus.vm = [1.03, 0.94, 0.98][i - 1];
        bus.va = [3., -4., 1.2][i - 1];
        buses.push(bus);
    }
    let mut net = BalancedNetwork::in_memory("admittance", 100., buses, lines);
    net.generators_mut().push(Generator::new(BusId(1)));
    net
}

fn line(i: usize, j: usize) -> Branch {
    let mut b = Branch::new(BusId(i), BusId(j), 0.01, 0.12);
    b.rate_a = 82.;
    b
}

fn table(variable: ImpedanceCorrectionVariable, lo: f64, hi: f64) -> ImpedanceCorrection {
    ImpedanceCorrection::new(
        5,
        variable,
        vec![Point::new(lo, 1., 0.), Point::new(hi, 1.4, 0.2)],
    )
}

fn projection(net: &BalancedNetwork) -> (DcModel, AcBranches) {
    let dc = DcModel::from_network(net).unwrap();
    let ac = pi_branches(&dc).unwrap();
    (dc, ac)
}

fn check_power(
    dc: &DcModel,
    br: &AcBranches,
    expected: &BalancedNetwork,
    taps: &[f64],
    shifts: &[f64],
) {
    let (vm, va) = case_voltages(&dc.network);
    let flows = br.flows(&vm, &va, taps, shifts, |_| true).unwrap();
    let oracle = powerio_matrix::calc_stated_branch_flows(expected).unwrap();
    for (e, &id) in dc.branch_ids.iter().enumerate() {
        let row = id - 1;
        assert!(oracle.in_service[row]);
        near(flows.pf[e], oracle.p_from_mw[row] / dc.base_mva);
        near(flows.qf[e], oracle.q_from_mvar[row] / dc.base_mva);
        near(flows.pt[e], oracle.p_to_mw[row] / dc.base_mva);
        near(flows.qt[e], oracle.q_to_mvar[row] / dc.base_mva);
    }
}

#[test]
fn an_isolated_bus_and_a_self_loop_keep_analysis_positions() {
    let mut off = line(1, 2);
    off.in_service = false;
    let mut loop_branch = line(3, 3);
    loop_branch.tap = 1.02;
    loop_branch.shift = 2.;
    loop_branch.charging = Some(BranchCharging::new(0.001, 0.02, 0.003, 0.04));
    let mut t = line(3, 1);
    t.tap = 1.07;
    t.shift = -6.;
    t.charging = Some(BranchCharging::new(0.004, 0.009, 0.002, -0.01));
    let mut net = circuit(vec![off, loop_branch, t]);
    net.shunts_mut().push(Shunt::new(BusId(3), 1., -3.));
    for source in [&net, &net.to_normalized().unwrap()] {
        let (dc, br) = projection(source);
        assert_eq!(dc.live, [true, false, true]);
        assert_eq!(br.columns().from_bus, [2]);
        assert_eq!(br.columns().to_bus, [0]);
        assert_eq!(br.columns().analysis_rows, [source.branches().len() - 1]);
        assert_eq!(br.transformer, [true]);
        near(br.rate[0][0], 0.82);
        near(br.shift[0], (-6_f64).to_radians());
        let a = 1.02_f64;
        let phi = 2_f64.to_radians();
        let norm = (1. / a - phi.cos()).powi(2) + phi.sin().powi(2);
        let d = 0.01 * 0.01 + 0.12 * 0.12;
        near(br.gs[2], 0.01 + 0.01 / d * norm + 0.001 / a.powi(2) + 0.003);
        near(br.bs[2], -0.03 - 0.12 / d * norm + 0.02 / a.powi(2) + 0.04);
        near(br.gs[1], 0.);
        near(br.bs[1], 0.);
        check_power(&dc, &br, &dc.network, &br.tap, &br.shift);
        let (vm, va) = case_voltages(&dc.network);
        let open = br.flows(&vm, &va, &br.tap, &br.shift, |_| false).unwrap();
        assert_eq!(
            (open.pf, open.pt, open.qf, open.qt),
            (vec![0.], vec![0.], vec![0.], vec![0.])
        );
    }
}

#[test]
fn fixed_magnetizing_and_moving_charging_have_different_tap_laws() {
    let mut t = line(1, 2);
    t.tap = 1.08;
    let k = t.tap * t.tap;
    t.charging = Some(BranchCharging::new(0.003 * k, -0.014 * k, 0., 0.));
    let mut fixed = t.clone();
    fixed
        .extras
        .insert("psse_magnetizing_referral".into(), json!(k));
    let net = circuit(vec![t, fixed]);
    let (dc, br) = projection(&net);
    assert_eq!(br.shunt_at_from_bus, [false, true]);
    for tap in [0.93_f64, 1., 1.08, 1.11] {
        let mut target = dc.network.clone();
        for e in 0..2 {
            target.branches_mut()[e].tap = tap;
            let [yff, _, _, ytt] = br.block(e, &[tap, tap], &br.shift);
            let factor = if e == 0 { k / tap.powi(2) } else { 1. };
            near(yff.0 - ytt.0 / tap.powi(2), 0.003 * factor);
            near(yff.1 - ytt.1 / tap.powi(2), -0.014 * factor);
        }
        target.branches_mut()[1].charging = Some(BranchCharging::new(
            0.003 * tap * tap,
            -0.014 * tap * tap,
            0.,
            0.,
        ));
        check_power(&dc, &br, &target, &[tap, tap], &br.shift);
    }
}

#[test]
fn correction_moves_from_the_nominal_and_can_be_disabled() {
    let mut t = line(1, 2);
    t.tap = 1.;
    t.set_impedance_correction(Some(table(ImpedanceCorrectionVariable::Ratio, 0.9, 1.1)));
    let net = circuit(vec![t]);
    for source in [&net, &net.to_normalized().unwrap()] {
        let (dc, br) = projection(source);
        for tap in [0.9, 1.04, 1.1, 0.9] {
            let mut target = dc.network.clone();
            target.branches_mut()[0].tap = tap;
            assert_eq!(target.apply_impedance_correction(), 1);
            check_power(&dc, &br, &target, &[tap], &br.shift);
        }
        let options = Prepare {
            impedance_correction: false,
            ..Default::default()
        };
        let dc = DcModel::prepared(source, &options).unwrap();
        let br = pi_branches(&dc).unwrap();
        assert_eq!(br.correction, [None]);
        let mut target = dc.network.clone();
        target.branches_mut()[0].tap = 1.1;
        check_power(&dc, &br, &target, &[1.1], &br.shift);
    }
}

fn transformer() -> Transformer3W {
    let mut windings = [1, 2, 3].map(|id| Winding::new(BusId(id)));
    for (i, w) in windings.iter_mut().enumerate() {
        w.tap = [1.06, 0.95, 1.01][i];
        w.shift = [5., -4., 2.][i];
        w.rate_a = [88., 57., 43.][i];
    }
    let mut t = Transformer3W::new(
        windings,
        [0.1, 0.1, 0.1].map(|x| Impedance::new(x / 10., x, 100.)),
    );
    t.magnetizing_connection = MagnetizingConnection::Winding1Terminal;
    t.mag_g = 0.003;
    t.mag_b = -0.015;
    t
}

fn with_transformer(t: Transformer3W) -> BalancedNetwork {
    let mut net = circuit(vec![line(1, 2), line(1, 3)]);
    net.transformers_3w_mut().push(t);
    net
}

fn controlled(pairwise: bool) -> Transformer3W {
    let mut t = transformer();
    t.windings[1].control = Some(TransformerControl::new(TransformerControlMode::ActiveFlow));
    if pairwise {
        t.extras.insert("psse_zcod".into(), json!(1));
    }
    t.set_winding_impedance_correction(
        usize::from(!pairwise),
        Some(table(ImpedanceCorrectionVariable::Angle, -10., 10.)),
    );
    t
}

#[test]
fn moving_a_winding_matches_a_fresh_powerio_star_expansion() {
    for pairwise in [true, false] {
        let net = with_transformer(controlled(pairwise));
        for source in [&net, &net.to_normalized().unwrap()] {
            let (dc, br) = projection(source);
            let control = dc.winding_index(0, 1).unwrap() as usize;
            let affected = br.affected(control);
            assert_eq!(
                affected.iter().flatten().count(),
                if pairwise { 3 } else { 1 }
            );
            assert_eq!(br.affected(2), [Some(2), None, None]);
            for angle in [-10_f64, -3., 0., 4., 10.] {
                let mut target = dc.source().clone();
                let mut shifts = br.shift.clone();
                shifts[control] = angle.to_radians();
                target.transformers_3w_mut()[0].windings[1].shift = if source.is_normalized() {
                    angle.to_radians()
                } else {
                    angle
                };
                assert_eq!(target.apply_impedance_correction(), 1);
                check_power(&dc, &br, &target, &br.tap, &shifts);
                for e in 2..5 {
                    let trial = br.block_at(
                        e,
                        &br.tap,
                        &br.shift,
                        Some((control, br.tap[control], shifts[control])),
                    );
                    assert_eq!(trial, br.block(e, &br.tap, &shifts));
                }
            }
        }
    }
}

#[test]
fn a_disconnected_control_keeps_its_last_solved_setting() {
    let net = with_transformer(controlled(true));
    let (dc, br) = projection(&net);
    let mut shifts = br.shift.clone();
    shifts[3] = 7_f64.to_radians();
    let rows = [1, 2, 3, 5];
    let corrections = br
        .remap_corrections(&dc.branch_ids, &rows, &br.tap, &shifts)
        .unwrap();
    let mut study = dc.network.clone();
    study.branches_mut()[3].in_service = false;
    let (after, mut rebuilt) = projection(&study);
    assert_eq!(after.branch_ids, rows);
    rebuilt.correction = corrections;
    for (i, j) in [(2, 2), (3, 4)] {
        for (actual, expected) in rebuilt
            .block(i, &rebuilt.tap, &rebuilt.shift)
            .into_iter()
            .zip(br.block(j, &br.tap, &shifts))
        {
            close(actual, expected);
        }
    }
    assert!(br
        .remap_corrections(&dc.branch_ids, &[1, 1], &br.tap, &br.shift)
        .is_err());
    assert!(br
        .remap_corrections(&dc.branch_ids, &[7], &br.tap, &br.shift)
        .is_err());
    assert!(br
        .remap_corrections(&dc.branch_ids, &rows, &[], &shifts)
        .is_err());
}

// Eliminate the virtual star and compare the currents against the
// two-terminal series circuit at unequal complex winding ratios.
fn pair_currents(
    br: &AcBranches,
    legs: [usize; 2],
    taps: &[f64],
    shifts: &[f64],
    z: C,
    first: usize,
) {
    let add = |(a, b): C, (c, d): C| (a + c, b + d);
    let mul = |(a, b): C, (c, d): C| (a * c - b * d, a * d + b * c);
    let neg = |(a, b): C| (-a, -b);
    let div = |v: C, (a, b): C| {
        let d = a * a + b * b;
        mul(v, (a / d, -b / d))
    };
    let polar = |r: f64, phi: f64| (r * phi.cos(), r * phi.sin());
    let [u, v] = [polar(1.015, 0.083), polar(0.956, -0.08)];
    let [ta, tb] = legs.map(|e| polar(taps[e], shifts[e]));
    let [a, b] = legs.map(|e| br.block(e, taps, shifts));
    let vs = div(neg(add(mul(a[2], u), mul(b[2], v))), add(a[3], b[3]));
    let current = div(add(div(u, ta), neg(div(v, tb))), z);
    for (i, y, ratio, voltage, series) in [
        (first, a, ta, u, current),
        ((first + 1) % 3, b, tb, v, neg(current)),
    ] {
        let shunt = if i == 0 {
            mul((0.003, -0.015), voltage)
        } else {
            (0., 0.)
        };
        let actual = add(mul(y[0], voltage), mul(y[1], vs));
        close(actual, add(div(series, (ratio.0, -ratio.1)), shunt));
    }
}

#[test]
fn each_partial_pair_preserves_complex_ratios_and_winding_ratings() {
    for open in 0..3 {
        let first = (open + 1) % 3;
        for ideal in [false, true] {
            let mut t = transformer();
            t.set_winding_in_service(std::array::from_fn(|i| i != open));
            if ideal {
                t.z[(first + 1) % 3] = Impedance::new(0.03, 0.3, 100.);
                t.z[(first + 2) % 3] = Impedance::new(0.02, 0.2, 100.);
            }
            let net = with_transformer(t);
            for source in [&net, &net.to_normalized().unwrap()] {
                let (dc, br) = projection(source);
                assert_eq!(dc.preparation.series_midpoints, usize::from(ideal));
                assert_eq!(dc.winding_index(0, open), None);
                let legs = [first, (first + 1) % 3].map(|i| {
                    let e = dc.winding_index(0, i).unwrap() as usize;
                    near(br.rate[0][e], [0.88, 0.57, 0.43][i]);
                    assert_eq!(dc.branch_identity(e).winding, Some(i as u8 + 1));
                    assert!(matches!(br.columns().analysis_sources[e],
                        powerio_matrix::AnalysisBranchSource::ThreeWindingTransformerWinding {
                            transformer_row:0,winding
                        } if winding==i
                    ));
                    e
                });
                let mut taps = br.tap.clone();
                let mut shifts = br.shift.clone();
                pair_currents(&br, legs, &taps, &shifts, (0.01, 0.1), first);
                for e in legs {
                    taps[e] *= 1.012;
                    shifts[e] += 0.021;
                    pair_currents(&br, legs, &taps, &shifts, (0.01, 0.1), first);
                }
            }
        }
    }
}

#[test]
fn coupled_and_independent_controls_track_the_live_pair() {
    for coupled in [true, false] {
        for ideal in [true, false] {
            let mut t = controlled(coupled);
            if ideal {
                t.z[1] = Impedance::new(0.03, 0.3, 100.);
                t.z[2] = Impedance::new(0.02, 0.2, 100.);
            }
            t.set_winding_in_service([true, true, false]);
            let net = with_transformer(t);
            for source in [&net, &net.to_normalized().unwrap()] {
                let (dc, br) = projection(source);
                let legs = [0, 1].map(|i| dc.winding_index(0, i).unwrap() as usize);
                let mut shifts = br.shift.clone();
                for angle in [-10_f64, -2.5, 0., 7.5, 10.] {
                    shifts[legs[1]] = angle.to_radians();
                    let x = (angle + 10.) / 20. * if coupled || ideal { 1. } else { 0.5 };
                    let factor = (1. + 0.4 * x, 0.2 * x);
                    let z = (
                        0.01 * factor.0 - 0.1 * factor.1,
                        0.1 * factor.0 + 0.01 * factor.1,
                    );
                    pair_currents(&br, legs, &br.tap, &shifts, z, 0);
                }
            }
        }
    }
}

#[test]
fn star_shunts_are_not_counted_at_the_winding() {
    let mut t = transformer();
    t.magnetizing_connection = MagnetizingConnection::StarPoint;
    let net = with_transformer(t);
    for source in [&net, &net.to_normalized().unwrap()] {
        let (dc, br) = projection(source);
        near(br.gs[3], 0.003);
        near(br.bs[3], -0.015);
        assert!(!br.shunt_at_from_bus.iter().any(|&x| x));
        check_power(&dc, &br, &dc.network, &br.tap, &br.shift);
    }
}

#[test]
fn malformed_referral_and_singular_trials_are_visible() {
    let mut t = line(1, 2);
    t.tap = 0.9;
    t.extras
        .insert("psse_magnetizing_referral".into(), json!(0.));
    let dc = DcModel::from_network(&circuit(vec![t.clone()])).unwrap();
    assert!(pi_branches(&dc).is_err());
    t.extras.clear();
    t.set_impedance_correction(Some(ImpedanceCorrection::new(
        2,
        ImpedanceCorrectionVariable::Ratio,
        vec![Point::new(0.5, 1., 0.), Point::new(1.5, -1., 0.)],
    )));
    let (dc, br) = projection(&circuit(vec![t]));
    let (vm, va) = case_voltages(&dc.network);
    let err = |taps: &[f64]| br.flows(&vm, &va, taps, &br.shift, |_| true).is_err();
    assert!(err(&[]) && err(&[0.]) && err(&[f64::NAN]) && err(&[1.]));
    assert!(!err(&[0.9]));
    assert!(br.block(0, &[1.], &br.shift)[0].0.is_nan());
    let mut bad = vm;
    bad[0] = f64::INFINITY;
    assert!(br.flows(&bad, &va, &br.tap, &br.shift, |_| true).is_err());
}

#[test]
fn retained_ties_require_a_declared_threshold() {
    let mut tie = Branch::new(BusId(1), BusId(2), 0., -0.0002);
    let mut net = circuit(vec![tie.clone()]);
    tie.tap = 1.;
    net.branches_mut().push(tie);
    let (dc, _) = projection(&net);
    assert_eq!(zero_z_lines(&dc), [false, false]);
    let mut solver = powerio_tx::SolverParams::new();
    solver.zero_impedance_threshold = Some(0.0002);
    *net.solver_mut() = Some(solver);
    let (dc, _) = projection(&net);
    assert_eq!(zero_z_lines(&dc), [true, false]);
}

#[test]
fn remapping_rejects_an_invalid_last_setting_of_a_disconnected_control() {
    let net = with_transformer(controlled(true));
    let (dc, br) = projection(&net);
    let rows = [1, 2, 3, 5];
    let mut taps = br.tap.clone();
    taps[3] = 0.;
    assert!(br
        .remap_corrections(&dc.branch_ids, &rows, &taps, &br.shift)
        .is_err());
    for bad in [f64::NAN, f64::INFINITY] {
        let mut shifts = br.shift.clone();
        shifts[3] = bad;
        assert!(br
            .remap_corrections(&dc.branch_ids, &rows, &br.tap, &shifts)
            .is_err());
    }
}
