use super::*;
use powerio::{Bus, Impedance, Switch, Winding};
use powerio_tx::{ClosedSwitchPolicy, NormalizeSettings};
use serde_json::json;

fn near(a: f64, b: f64) {
    assert!((a - b).abs() <= 2e-11 * b.abs().max(1.), "{a} != {b}");
}

fn circuit() -> BalancedNetwork {
    let buses = (1..=3)
        .map(|i| {
            let mut b = Bus::new(
                BusId(i),
                if i == 1 { BusType::Ref } else { BusType::Pq },
                115.,
            );
            b.vm = [1.02, 0.96, 1.01][i - 1];
            b.va = [3., -5., 1.][i - 1];
            b
        })
        .collect();
    let mut net = BalancedNetwork::in_memory("circuit", 100., buses, vec![]);
    net.generators_mut().push(powerio::Generator::new(BusId(1)));
    net
}

#[test]
fn switch_branches_keep_reactance_ratings_and_orientation() {
    let mut source = circuit();
    let mut s = Switch::new(BusId(3), BusId(1), true);
    s.thermal_rating = Some(38.);
    s.current_rating = Some(64.);
    s.extras.insert("psse_xpu".into(), json!(0.1));
    s.extras.insert("psse_rate2".into(), json!(45));
    s.extras.insert("psse_rate3".into(), json!(70));
    source
        .switches_mut()
        .extend([Switch::new(BusId(1), BusId(2), false), s]);
    let settings = NormalizeSettings::default().with_closed_switches(ClosedSwitchPolicy::Keep);
    let normalized = source.to_normalized_with(&settings).unwrap().0;
    for net in [&source, &normalized.network] {
        let projection = project_switches(net).unwrap();
        assert_eq!(projection.switch_rows, [None, Some(0)]);
        assert!(projection.notes.is_empty());
        assert!(net.switches()[1].closed);
        assert!(!projection.network.switches()[1].closed);
        assert!(project_switches(&projection.network).is_err());
        let b = &projection.network.branches()[0];
        assert_eq!((b.from, b.to), (BusId(3), BusId(1)));
        near(b.x, 0.1);
        near(b.rate_a / net.per_unit_base(), 0.38);
        near(b.rate_b / net.per_unit_base(), 0.45);
        near(b.rate_c / net.per_unit_base(), 0.70);
        near(b.current_ratings.unwrap().c_rating_a, 64.);
        let flows = powerio_matrix::calc_stated_branch_flows(&projection.network).unwrap();
        let expected = 100. * 1.02 * 1.01 * (-2.0_f64).to_radians().sin() / 0.1;
        near(flows.p_from_mw[0], expected);
        near(flows.p_to_mw[0], -expected);
    }
}

#[test]
fn individual_switch_openings_record_approximations_and_reject_invalid_metadata() {
    let mut source = circuit();
    source.buses_mut()[2].kind = BusType::Isolated;
    source.switches_mut().extend([
        Switch::new(BusId(1), BusId(2), true),
        Switch::new(BusId(1), BusId(1), true),
        Switch::new(BusId(2), BusId(3), true),
    ]);
    let p = project_switches(&source).unwrap();
    assert_eq!(p.switch_rows, [Some(0), None, None]);
    assert_eq!(p.notes.len(), 2);
    near(
        p.network.branches()[0].x,
        powerio_tx::PSSE_DEFAULT_ZERO_IMPEDANCE_THRESHOLD,
    );
    source.switches_mut()[0]
        .extras
        .insert("psse_xpu".into(), json!("bad"));
    assert!(project_switches(&source)
        .unwrap_err()
        .message
        .contains("row 0"));
    assert!(source.switches().iter().all(|s| s.closed));
}

fn partial(open: usize) -> BalancedNetwork {
    let mut net = circuit();
    let mut w = [1, 2, 3].map(|i| Winding::new(BusId(i)));
    for (i, leg) in w.iter_mut().enumerate() {
        leg.tap = [1.06, 0.95, 1.01][i];
        leg.shift = [5., -4., 2.][i];
        leg.rate_a = [88., 57., 43.][i];
    }
    let active = (open + 1) % 3;
    // Z12 + Z31 = Z23 (up to permutation) cancels one live leg.
    let mut z = [0.1, 0.1, 0.1].map(|x| Impedance::new(0.01, x, 100.));
    z[(active + 1) % 3] = Impedance::new(0.03, 0.3, 100.);
    z[(active + 2) % 3] = Impedance::new(0.02, 0.2, 100.);
    let mut t = Transformer3W::new(w, z);
    t.set_winding_in_service(std::array::from_fn(|i| i != open));
    t.magnetizing_connection = MagnetizingConnection::Winding1Terminal;
    t.mag_g = 0.003;
    t.mag_b = -0.015;
    net.transformers_3w_mut().push(t);
    net
}

#[test]
fn midpoint_matches_the_series_circuit_at_both_physical_terminals() {
    for open in 0..3 {
        let net = partial(open);
        let physical = &net.transformers_3w()[0];
        let a = (open + 1) % 3;
        let b = (open + 2) % 3;
        let z = physical.z[a];
        let voltage = |i: usize| {
            let w = &physical.windings[i];
            let bus = &net.buses()[i];
            (bus.vm / w.tap, (bus.va - w.shift).to_radians())
        };
        for source in [&net, &net.to_normalized().unwrap()] {
            let study = analysis_network(source).unwrap();
            assert!(matches!(study, Cow::Owned(_)));
            let t = &study.transformers_3w()[0];
            assert_eq!(t.windings, source.transformers_3w()[0].windings);
            assert_eq!(t.winding_in_service(), physical.winding_in_service());
            let flows = powerio_matrix::calc_stated_branch_flows(&study).unwrap();
            assert!(!flows.in_service[open]);
            near(flows.p_to_mw[a] + flows.p_to_mw[b], 0.);
            near(flows.q_to_mvar[a] + flows.q_to_mvar[b], 0.);
            for (i, j) in [(a, b), (b, a)] {
                // S_i = E_i conj((E_i - E_j) / Z_ij), E = V / complex tap.
                let ((ei, ai), (ej, aj)) = (voltage(i), voltage(j));
                let (s, c) = (ai - aj).sin_cos();
                let u = ei * ei - ei * ej * c;
                let v = -ei * ej * s;
                let d = z.r * z.r + z.x * z.x;
                let vm2 = if i == 0 {
                    net.buses()[0].vm.powi(2)
                } else {
                    0.
                };
                near(
                    flows.p_from_mw[i] / 100.,
                    (u * z.r - v * z.x) / d + vm2 * physical.mag_g,
                );
                near(
                    flows.q_from_mvar[i] / 100.,
                    (u * z.x + v * z.r) / d - vm2 * physical.mag_b,
                );
            }
        }
    }
}

#[test]
fn ordinary_legs_stay_native_and_invalid_midpoints_are_refused() {
    let mut net = partial(2);
    net.transformers_3w_mut()[0].magnetizing_connection = MagnetizingConnection::StarPoint;
    assert_eq!(
        analysis_network(&net).unwrap_err().code,
        crate::ErrorCode::Unsupported
    );
    net.transformers_3w_mut()[0].z = [Impedance::new(0.01, 0.1, 100.); 3];
    assert!(matches!(analysis_network(&net).unwrap(), Cow::Borrowed(_)));
    let mut net = partial(0);
    net.transformers_3w_mut()[0].windings[1].tap = 0.;
    assert_eq!(
        analysis_network(&net).unwrap_err().code,
        crate::ErrorCode::InvalidInput
    );
    net.transformers_3w_mut()[0].z = [Impedance::new(0., 0., 100.); 3];
    assert!(analysis_network(&net)
        .unwrap_err()
        .message
        .contains("series equivalent"));
}

#[test]
fn supervision_holds_only_active_unsupported_controls_and_records_band_repairs() {
    use powerio::network::{Shunt, ShuntBlock, SwitchedShuntControl, SwitchedShuntMode};
    use powerio::{TransformerControl, TransformerControlMode};
    let mut net = partial(2);
    let reactive = Some(TransformerControl::new(
        TransformerControlMode::ReactiveFlow,
    ));
    let windings = &mut net.transformers_3w_mut()[0].windings;
    windings[1].control = reactive.clone();
    windings[2].control = reactive.clone();
    let mut branch = Branch::new(BusId(1), BusId(3), 0., 0.1);
    branch.tap = 1.05;
    branch.control = reactive;
    net.branches_mut().push(branch);
    let mut s = Shunt::new(BusId(2), 0., 6.);
    let mut c = SwitchedShuntControl::new(
        SwitchedShuntMode::Discrete,
        1.015,
        4.,
        vec![ShuntBlock::new(2, 6.)],
    );
    c.control_bus = Some(BusId(3));
    s.control = Some(c);
    let mut regulated = s.clone();
    regulated.extras.insert("psse_modsw".into(), json!(4));
    let mut offline = regulated.clone();
    offline.in_service = false;
    net.shunts_mut().extend([s, regulated, offline]);
    assert!(supervise(&net, false).repaired_shunts.is_empty());
    for source in [&net, &net.to_normalized().unwrap()] {
        let p = supervise(source, true);
        let shunts = p.network.shunts();
        let c = shunts[0].control.as_ref().unwrap();
        near(c.vlow, 0.975);
        near(c.vhigh, 1.02);
        near(shunts[0].b / source.per_unit_base(), 0.06);
        assert_eq!(p.repaired_shunts.len(), 2);
        assert!(p.repaired_shunts.iter().all(|r| r.row == 0));
        assert_eq!(
            shunts[1].control.as_ref().unwrap().mode,
            SwitchedShuntMode::Locked
        );
        assert_eq!(source.shunts()[0].control.as_ref().unwrap().vlow, 4.);
        assert_eq!(p.notes.len(), 3);
        assert!(!p.network.branches()[0].control.as_ref().unwrap().enabled);
        let windings = &p.network.transformers_3w()[0].windings;
        assert!(!windings[1].control.as_ref().unwrap().enabled);
        assert!(windings[2].control.as_ref().unwrap().enabled);
        assert!(source.branches()[0].control.as_ref().unwrap().enabled);
    }
}

#[test]
fn switch_ratings_preserve_typed_zeros_and_interpret_raw_emergency_fields() {
    let mut source = circuit();
    let mut s = Switch::new(BusId(3), BusId(1), true);
    s.thermal_rating = Some(0.);
    s.extras.insert("psse_rate2".into(), json!(0));
    s.extras.insert("psse_rate3".into(), json!(0));
    source.switches_mut().push(s);
    let settings = NormalizeSettings::default().with_closed_switches(ClosedSwitchPolicy::Keep);
    let normalized = source.to_normalized_with(&settings).unwrap().0;
    for net in [&source, &normalized.network] {
        let projection = project_switches(net).unwrap();
        let br = &projection.network.branches()[0];
        assert_eq!(
            [br.rate_a, br.rate_b, br.rate_c],
            [0., f64::INFINITY, f64::INFINITY]
        );
    }
    for bad in [-1., f64::NAN, f64::NEG_INFINITY] {
        source.switches_mut()[0].thermal_rating = Some(bad);
        assert!(project_switches(&source).is_err(), "{bad}");
    }
    source.switches_mut()[0].thermal_rating = None;
    let projection = project_switches(&source).unwrap();
    assert_eq!(projection.network.branches()[0].rate_a, f64::INFINITY);
    for key in ["psse_rate2", "psse_rate3"] {
        for value in [json!(-1), json!("bad")] {
            source.switches_mut()[0].extras.insert(key.into(), value);
            assert!(project_switches(&source).is_err());
        }
        source.switches_mut()[0].extras.remove(key);
    }
}

#[test]
fn a_positive_switch_rating_cannot_disappear_on_normalization() {
    let mut source = circuit();
    source
        .switches_mut()
        .push(Switch::new(BusId(1), BusId(3), true));
    let settings = NormalizeSettings::default().with_closed_switches(ClosedSwitchPolicy::Keep);
    let mut net = source.to_normalized_with(&settings).unwrap().0.network;
    for key in ["psse_rate2", "psse_rate3"] {
        net.switches_mut()[0]
            .extras
            .insert(key.into(), json!(f64::from_bits(1)));
        assert!(project_switches(&net).is_err());
        net.switches_mut()[0].extras.remove(key);
    }
}
