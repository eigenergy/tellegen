use super::*;
use powerio::network::ImpedanceCorrectionPoint as Point;
use powerio::{
    Bus, BusId, BusType, Impedance, TransformerControl, TransformerControlMode, Winding,
};
use serde_json::json;

fn network() -> BalancedNetwork {
    let buses = (1..=3)
        .map(|i| {
            Bus::new(
                BusId(i),
                if i == 1 { BusType::Ref } else { BusType::Pq },
                115.,
            )
        })
        .collect();
    let mut net = BalancedNetwork::in_memory("taps", 100., buses, vec![]);
    net.generators_mut().push(powerio::Generator::new(BusId(1)));
    net
}

fn table(variable: ImpedanceCorrectionVariable, lo: f64, hi: f64) -> ImpedanceCorrection {
    ImpedanceCorrection::new(
        19,
        variable,
        vec![Point::new(lo, 1., 0.), Point::new(hi, 1.4, 0.2)],
    )
}

fn branch() -> BalancedNetwork {
    let mut net = network();
    let mut b = Branch::new(BusId(1), BusId(2), 0.035, 0.2);
    b.tap = 1.;
    b.set_impedance_correction(Some(table(ImpedanceCorrectionVariable::Ratio, 0.9, 1.1)));
    net.branches_mut().push(b);
    net
}

fn check_z(net: &BalancedNetwork, expected: (f64, f64)) {
    let b = &net.branches()[0];
    assert!((b.r - expected.0).abs() < 1e-13);
    assert!((b.x - expected.1).abs() < 1e-13);
}

#[test]
fn correction_changes_once_and_can_be_undone() {
    let net = branch();
    let (corrected, count) = prepare(&net, true).unwrap();
    assert_eq!(count, 1);
    check_z(&net, (0.035, 0.2));
    // (0.035 + 0.2j) * (1.2 + 0.1j).
    check_z(&corrected, (0.022, 0.2435));
    check_z(&prepare(&corrected, true).unwrap().0, (0.022, 0.2435));
    let plain = prepare(&corrected, false).unwrap().0;
    check_z(&plain, (0.035, 0.2));
    assert!(plain.branches()[0].impedance_correction().is_some());
    assert_eq!(branch_nominal(&plain.branches()[0]).unwrap(), None);
    check_z(&prepare(&plain, true).unwrap().0, (0.022, 0.2435));
    let mut moved = corrected.into_owned();
    moved.branches_mut()[0].tap = 1.1;
    check_z(&prepare(&moved, true).unwrap().0, (0.009, 0.287));
    // An explicit impedance edit supersedes the cached nominal pair.
    moved.branches_mut()[0].x = 0.32;
    check_z(&prepare(&moved, false).unwrap().0, (0.022, 0.32));
    check_z(&prepare(&moved, true).unwrap().0, (-0.0332, 0.4524));
}

fn windings(pairwise: bool) -> BalancedNetwork {
    let mut net = network();
    let mut w = [1, 2, 3].map(|i| Winding::new(BusId(i)));
    w[1].shift = 5.;
    let mut control = TransformerControl::new(TransformerControlMode::ActiveFlow);
    control.enabled = false;
    w[1].control = Some(control);
    let z = [0.1, 0.1, 0.1].map(|x| Impedance::new(0., x, 100.));
    let mut t = Transformer3W::new(w, z);
    if pairwise {
        t.extras.insert("psse_zcod".into(), json!(1));
    }
    t.set_winding_impedance_correction(
        usize::from(!pairwise),
        Some(table(ImpedanceCorrectionVariable::Angle, -10., 10.)),
    );
    net.transformers_3w_mut().push(t);
    net
}

#[test]
fn pair_and_star_tables_use_the_adjustable_angle_in_degrees() {
    for pairwise in [true, false] {
        let net = windings(pairwise);
        for source in [&net, &net.to_normalized().unwrap()] {
            let (corrected, count) = prepare(source, true).unwrap();
            assert_eq!(count, 1);
            let z = corrected.transformers_3w()[0].z;
            // At 5 degrees the factor is 1.3 + 0.15j. It multiplies all
            // of Z12 in pair mode, or half of each of Z12 and Z23.
            let scale = if pairwise {
                [1., 0., 0.]
            } else {
                [0.5, 0.5, 0.]
            };
            for (pair, f) in z.into_iter().zip(scale) {
                assert!((pair.r + 0.015 * f).abs() < 1e-13);
                assert!((pair.x - 0.1 - 0.03 * f).abs() < 1e-13);
            }
            let nominal = prepare(&corrected, false).unwrap().0;
            assert_eq!(
                nominal.transformers_3w()[0].z,
                source.transformers_3w()[0].z
            );
            let mut edited = corrected.into_owned();
            edited.transformers_3w_mut()[0].z[2].x = 0.4;
            let plain = prepare(&edited, false).unwrap().0;
            assert_eq!(plain.transformers_3w()[0].z, edited.transformers_3w()[0].z);
            let revised = prepare(&edited, true).unwrap().0;
            let restored = prepare(&revised, false).unwrap().0;
            assert_eq!(
                restored.transformers_3w()[0].z,
                edited.transformers_3w()[0].z
            );
        }
    }
}

#[test]
fn malformed_tables_missing_targets_and_partial_caches_fail_closed() {
    let mut net = branch();
    let bad = |net: &BalancedNetwork| {
        let e = prepare(net, true).unwrap_err();
        assert_eq!(e.code, crate::ErrorCode::InvalidInput);
        e.message
    };
    let mut table = table(ImpedanceCorrectionVariable::Ratio, 1., 1.);
    net.branches_mut()[0].set_impedance_correction(Some(table.clone()));
    assert!(bad(&net).contains("table 19"));
    table.points = vec![Point::new(0., 1., 0.), Point::new(2., -1., 0.)];
    net.branches_mut()[0].set_impedance_correction(Some(table));
    assert!(bad(&net).contains("table 19"));
    let mut net = branch();
    net.branches_mut()[0]
        .extras
        .insert(TABLE.into(), json!(true));
    assert!(bad(&net).contains("malformed"));
    let mut net = branch();
    net.branches_mut()[0]
        .extras
        .insert(APPLIED.into(), json!([0., 0.3]));
    assert!(bad(&net).contains("nominal"));
    net.branches_mut()[0]
        .extras
        .insert(NOMINAL.into(), json!([0.1]));
    assert!(bad(&net).contains("malformed"));
    let mut net = windings(true);
    net.transformers_3w_mut()[0].windings[1].control = None;
    assert!(bad(&net).contains("exactly one"));
    let mut net = windings(false);
    net.transformers_3w_mut()[0]
        .extras
        .insert("psse_tab3".into(), json!(42));
    assert!(bad(&net).contains("winding 3"));
}

#[test]
fn no_tables_borrow_the_input_and_overflow_is_reported() {
    assert!(matches!(
        prepare(&network(), true).unwrap().0,
        Cow::Borrowed(_)
    ));
    let mut net = branch();
    net.branches_mut()[0].x = f64::MAX;
    assert!(prepare(&net, true)
        .unwrap_err()
        .message
        .contains("nonfinite"));
}

#[test]
fn undo_handles_legacy_nominals_and_detached_tables_without_double_scaling() {
    let mut net = prepare(&branch(), true).unwrap().0.into_owned();
    net.branches_mut()[0].extras.remove(APPLIED);
    check_z(&prepare(&net, true).unwrap().0, (0.022, 0.2435));
    net.branches_mut()[0].set_impedance_correction(None);
    let (nominal, count) = prepare(&net, true).unwrap();
    assert_eq!(count, 0);
    check_z(&nominal, (0.035, 0.2));
    assert!(!nominal.branches()[0].extras.contains_key(NOMINAL));
}

#[test]
fn moving_an_open_adjustable_winding_rebuilds_the_live_pair_from_its_nominal() {
    let mut net = windings(true);
    let t = &mut net.transformers_3w_mut()[0];
    t.set_winding_in_service([true, true, false]);
    t.windings[2].control = t.windings[1].control.take();
    for angle in [-10., 0., 10., -10.] {
        net.transformers_3w_mut()[0].windings[2].shift = angle;
        net = prepare(&net, true).unwrap().0.into_owned();
        let study = crate::contingency::equipment::analysis_network(&net).unwrap();
        let t = &study.transformers_3w()[0];
        let star = t.calc_star_impedances();
        let f = (angle + 10.) / 20.;
        for &(r, x) in &star[..2] {
            assert!((r + 0.01 * f).abs() < 1e-13);
            assert!((x - (0.05 + 0.02 * f)).abs() < 1e-13);
        }
        assert!(transformer_nominal(t).unwrap().is_none());
        assert!(t.winding_impedance_correction(0).is_none());
        assert!(net.transformers_3w()[0]
            .winding_impedance_correction(0)
            .is_some());
    }
}
