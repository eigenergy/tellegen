use super::*;
use powerio::{
    BalancedNetwork, Branch, BranchCharging, Bus, BusId, BusType, Generator, Hvdc, Impedance, Load,
    LoadVoltageModel, MagnetizingConnection, Shunt, Transformer3W, Winding,
};
use powerio_prob::DcPfInstance;

fn near(a: f64, b: f64) {
    assert!((a - b).abs() <= 1e-11 * b.abs().max(1.), "{a} != {b}");
}

fn line(i: usize, j: usize, x: f64) -> Branch {
    Branch::new(BusId(i), BusId(j), 0., x)
}

fn network(n: usize, lines: Vec<Branch>) -> BalancedNetwork {
    let buses = (1..=n)
        .map(|i| {
            Bus::new(
                BusId(i),
                if i == 1 { BusType::Ref } else { BusType::Pq },
                115.,
            )
        })
        .collect();
    let mut net = BalancedNetwork::in_memory("flows", 100., buses, lines);
    net.generators_mut().push(Generator::new(BusId(1)));
    net
}

fn check_against_powerio(dc: &DcModel) -> StatedFlows {
    let flows = stated_flows(dc).unwrap();
    let oracle = powerio_matrix::calc_stated_branch_flows(&dc.network).unwrap();
    let mut totals = flows.loss_withdrawal(dc);
    for (e, p) in flows.midpoint().iter().enumerate() {
        let row = dc.branch_ids[e] - 1;
        near(flows.from[e], oracle.p_from_mw[row] / dc.base_mva);
        near(flows.to[e], oracle.p_to_mw[row] / dc.base_mva);
        totals[dc.br_from[e]] += p;
        totals[dc.br_to[e]] -= p;
    }
    let mut bus = vec![0.; dc.n];
    for e in 0..dc.m {
        bus[dc.br_from[e]] += flows.from[e];
        bus[dc.br_to[e]] += flows.to[e];
    }
    for (a, b) in totals.into_iter().zip(bus) {
        near(a, b);
    }
    let mismatch =
        powerio_matrix::calc_stated_state_mismatch(&dc.network, &Default::default()).unwrap();
    let max = mismatch
        .buses
        .iter()
        .filter(|b| b.island.is_some())
        .map(|b| b.p_mw.abs())
        .fold(0., f64::max);
    let (k, p) = flows.check.worst.unwrap();
    near(p * dc.base_mva, mismatch.buses[k].p_mw);
    near(p.abs() * dc.base_mva, max);
    flows
}

#[test]
fn both_ends_and_loss_allocation_match_the_stated_network() {
    let mut net = crate::model::parse_matpower(crate::model::CASE3).unwrap();
    net.buses_mut()[1].vm = 0.982;
    net.buses_mut()[2].va = 2.8;
    net.branches_mut()[0].tap = 1.08;
    net.branches_mut()[0].shift = -4.;
    net.branches_mut()[2].charging = Some(BranchCharging::new(0.001, -0.016, 0.004, 0.008));
    for source in [&net, &net.to_normalized().unwrap()] {
        let dc = DcModel::from_network(source).unwrap();
        let flows = check_against_powerio(&dc);
        assert!(flows.loss_withdrawal(&dc).iter().all(|&p| p > 0.));
        assert_eq!(flows.check.star_points, 0);
        assert_eq!(flows.check.ties, 0);
        assert!(flows.check.loop_ties.is_empty());
    }
}

#[cfg(feature = "sensitivity")]
#[test]
fn solved_nine_bus_voltages_recover_the_active_balance() {
    let mut net = crate::model::parse_matpower(crate::model::CASE9).unwrap();
    let ac = crate::model::AcNetwork::from_network(&net).unwrap();
    let sol = crate::problem::ac_pf(&crate::formulation::AcPolar::new(), &ac).unwrap();
    for (i, b) in net.buses_mut().iter_mut().enumerate() {
        b.vm = sol.vm[i];
        b.va = sol.va[i].to_degrees();
    }
    net.generators_mut()[0].pg = 100. * sol.p[0];
    for source in [&net, &net.to_normalized().unwrap()] {
        let dc = DcModel::from_network(source).unwrap();
        let flows = check_against_powerio(&dc);
        assert!(flows.check.worst.unwrap().1.abs() < 1e-8);
        let loss = flows.loss_withdrawal(&dc).iter().sum::<f64>();
        assert!(loss > 0.);
        assert!(
            (loss - (dc.gen_pg.iter().sum::<f64>() - dc.demand.iter().sum::<f64>())).abs() < 1e-8
        );
    }
}

#[test]
fn typed_voltage_laws_and_shunts_use_the_stored_magnitude() {
    let mut net = network(2, vec![line(1, 2, 0.1)]);
    net.buses_mut()[1].vm = 0.93;
    let mut zip = Load::new(BusId(2), 30., 5.);
    zip.voltage_model = Some(LoadVoltageModel::Zip {
        p_constant_power: 10.,
        p_constant_current: 12.,
        p_constant_impedance: 8.,
        q_constant_power: 5.,
        q_constant_current: 0.,
        q_constant_impedance: 0.,
        v_nom: Some(120.),
        load_type: None,
        scaling: None,
    });
    let mut exp = Load::new(BusId(2), 8., 1.);
    exp.voltage_model = Some(LoadVoltageModel::Exponential {
        p: 8.,
        q: 1.,
        v_nom: Some(0.98),
        gamma_p: 1.7,
        gamma_q: 0.,
    });
    net.loads_mut().extend([zip, exp]);
    net.shunts_mut().push(Shunt::new(BusId(2), 2., -4.));
    let ratio = 0.93 * 115. / 120.;
    let expected = 10.
        + 12. * ratio
        + 8. * ratio * ratio
        + 8. * (0.93_f64 / 0.98).powf(1.7)
        + 2. * 0.93 * 0.93;
    for source in [&net, &net.to_normalized().unwrap()] {
        let dc = DcModel::from_network(source).unwrap();
        let flows = check_against_powerio(&dc);
        let (bus, delta) = flows.check.worst.unwrap();
        assert_eq!(bus, 1);
        near(delta, expected / 100.);
    }
    if let Some(LoadVoltageModel::Exponential { v_nom, .. }) = &mut net.loads_mut()[1].voltage_model
    {
        *v_nom = Some(9.);
    }
    let dc = DcModel::from_network(&net).unwrap();
    assert!(stated_flows(&dc)
        .unwrap_err()
        .message
        .contains("load at bus 2"));
}

#[test]
fn projected_and_native_hvdc_and_dispatch_enter_the_residual_once() {
    let mut net = network(2, vec![line(1, 2, 0.1)]);
    let mut link = Hvdc::new(BusId(1), BusId(2));
    link.pf = 30.;
    link.pt = 29.;
    net.hvdc_mut().push(link);
    for source in [&net, &net.to_normalized().unwrap()] {
        let dc = DcModel::from_network(source).unwrap();
        let fixed =
            DcModel::from_instance(&DcPfInstance::from_network(source.clone()).unwrap()).unwrap();
        for mut model in [dc, fixed] {
            let flows = check_against_powerio(&model);
            assert_eq!(flows.check.worst, Some((0, 0.30)));
            model.gen_pg[0] = 0.3;
            let (bus, mismatch) = stated_flows(&model).unwrap().check.worst.unwrap();
            assert_eq!(bus, 1);
            near(mismatch, -0.29);
        }
        let ignored =
            DcPfInstance::from_network_with_hvdc(source.clone(), powerio_tx::HvdcTreatment::Ignore)
                .unwrap();
        let dc = DcModel::from_instance(&ignored).unwrap();
        assert_eq!(stated_flows(&dc).unwrap().check.worst, Some((0, 0.)));
    }
}

fn tied(lines: Vec<Branch>) -> BalancedNetwork {
    let mut net = network(3, lines);
    let mut solver = powerio_tx::SolverParams::new();
    solver.zero_impedance_threshold = Some(0.0001);
    *net.solver_mut() = Some(solver);
    net.loads_mut().push(Load::new(BusId(2), 18., 0.));
    net.loads_mut().push(Load::new(BusId(3), 12., 0.));
    net.generators_mut()[0].pg = 30.;
    net
}

#[test]
fn parallel_and_loop_ties_receive_explicit_deterministic_treatment() {
    let mut net = tied(vec![
        line(2, 1, 1e-5),
        line(2, 3, -1e-5),
        line(1, 3, 1e-5),
        line(1, 2, 1e-5),
    ]);
    net.buses_mut()[0].va = 0.03;
    net.buses_mut()[2].va = -0.08;
    let mut dc = DcModel::from_network(&net).unwrap();
    let flows = stated_flows(&dc).unwrap();
    assert_eq!(flows.check.ties, 2);
    assert_eq!(flows.check.loop_ties, [2, 3]);
    near(flows.from[0], -0.30);
    near(flows.from[1], 0.12);
    near(flows.check.worst.unwrap().1, 0.);
    assert_eq!(flows.from[2..], [0., 0.]);
    assert_eq!(flows.to[2..], [0., 0.]);
    dc.sw[0] = 0.;
    let flows = stated_flows(&dc).unwrap();
    assert_eq!(flows.check.ties, 2);
    assert_eq!(flows.check.loop_ties, [3]);
    assert_eq!((flows.from[0], flows.to[0]), (0., 0.));
    near(flows.from[1], -0.18);
    near(flows.from[2], 0.30);
    near(flows.check.worst.unwrap().1, 0.);
}

#[test]
fn tie_transfer_preserves_charging_and_leaves_imbalance_at_the_reference() {
    let mut tie = line(2, 1, 0.0001);
    tie.charging = Some(BranchCharging::new(0.01, 0., 0.02, 0.));
    let mut net = tied(vec![tie, line(2, 3, 0.0001)]);
    net.buses_mut().swap(0, 2);
    let dc = DcModel::from_network(&net).unwrap();
    let flows = stated_flows(&dc).unwrap();
    near(flows.from[0], -0.30);
    near(flows.to[0], 0.33);
    near(flows.from[1], 0.12);
    let (bus, residual) = flows.check.worst.unwrap();
    assert_eq!(bus, dc.ref_bus);
    near(residual, 0.03);
    near(flows.loss_withdrawal(&dc).iter().sum(), 0.03);
}

#[test]
fn tie_balance_subtracts_ordinary_outgoing_power() {
    let mut net = tied(vec![line(1, 2, 0.2), line(2, 3, 0.0001)]);
    net.buses_mut()[0].va = 2.;
    let dc = DcModel::from_network(&net).unwrap();
    let flows = stated_flows(&dc).unwrap();
    assert_eq!(flows.check.ties, 1);
    near(flows.from[0], 2_f64.to_radians().sin() / 0.2);
    near(flows.from[1], 0.12);
    let mut net = tied(vec![line(1, 2, 0.0001), line(2, 3, 0.2)]);
    net.buses_mut()[2].va = -2.;
    let dc = DcModel::from_network(&net).unwrap();
    let flows = stated_flows(&dc).unwrap();
    near(flows.from[0], 0.18 + 2_f64.to_radians().sin() / 0.2);
}

#[test]
fn invalid_energized_inputs_fail_and_inactive_voltages_do_not_leak() {
    let net = network(3, vec![line(1, 2, 0.2)]);
    let mut dc = DcModel::from_network(&net).unwrap();
    dc.network.buses_mut()[2].vm = f64::NAN;
    dc.network.buses_mut()[2].va = f64::NAN;
    assert_eq!(stated_flows(&dc).unwrap().check.worst, Some((0, 0.)));
    dc.network.buses_mut()[1].vm = 0.;
    assert!(stated_flows(&dc).unwrap_err().message.contains("bus 2"));
    dc.network.buses_mut()[1].vm = 1.;
    dc.network.buses_mut()[1].va = f64::NAN;
    assert!(stated_flows(&dc).is_err());
    dc.network.buses_mut()[1].va = 0.;
    dc.sw[0] = 0.5;
    assert!(stated_flows(&dc).is_err());
    dc.sw[0] = 1.;
    dc.gen_pg[0] = f64::INFINITY;
    assert!(stated_flows(&dc).is_err());
}

fn star(connection: MagnetizingConnection) -> BalancedNetwork {
    let mut net = network(3, vec![]);
    let mut windings = [1, 2, 3].map(|id| Winding::new(BusId(id)));
    for (i, w) in windings.iter_mut().enumerate() {
        w.tap = [1.03, 0.97, 1.01][i];
        w.shift = [4., -2., 7.][i];
        net.buses_mut()[i].vm = [1.06, 0.93, 0.97][i];
        net.buses_mut()[i].va = [-1., 2., -4.][i];
    }
    let mut t = Transformer3W::new(windings, [Impedance::new(0., 0.1, 100.); 3]);
    t.magnetizing_connection = connection;
    t.mag_g = 0.02;
    t.mag_b = -0.07;
    t.star_vm = 0.7;
    t.star_va = 49.;
    net.transformers_3w_mut().push(t);
    net
}

// Each leg has the same impedance, so the ungrounded star takes the
// average of the live terminal voltages after referral. A star shunt
// scales that average by 1 / (1 + Zleg * Ymag / live_count).
fn reference_star(dc: &DcModel, grounded: bool) -> (f64, f64) {
    let mut x = 0.;
    let mut y = 0.;
    let mut n = 0.;
    for (i, w) in dc.source().transformers_3w()[0].windings.iter().enumerate() {
        let Some(e) = dc.winding_index(0, i) else {
            continue;
        };
        if dc.sw[e as usize] == 0. {
            continue;
        }
        let bus = &dc.network.buses()[i];
        let a = radians(&dc.network, bus.va - w.shift);
        x += bus.vm * a.cos() / w.tap;
        y += bus.vm * a.sin() / w.tap;
        n += 1.;
    }
    if n == 0. {
        return (0., 0.);
    }
    let (a, b) = if grounded {
        (n + 0.05 * 0.07, 0.05 * 0.02)
    } else {
        (n, 0.)
    };
    let d = a * a + b * b;
    let (re, im) = ((x * a + y * b) / d, (y * a - x * b) / d);
    (re.hypot(im), im.atan2(re))
}

#[test]
fn each_star_follows_the_remaining_windings_and_physical_shunt() {
    for connection in [
        MagnetizingConnection::StarPoint,
        MagnetizingConnection::Winding1Terminal,
    ] {
        let net = star(connection);
        let grounded = connection == MagnetizingConnection::StarPoint;
        for source in [&net, &net.to_normalized().unwrap()] {
            let mut dc = DcModel::from_network(source).unwrap();
            let branches = pi_branches(&dc).unwrap();
            for mask in 0u32..8 {
                for e in 0..3 {
                    dc.sw[e] = f64::from((mask >> e) & 1);
                }
                let (vm, va) = reference_star(&dc, grounded);
                let volts = stated_voltages(&dc, &branches).unwrap();
                near(volts.vm[3], vm);
                near(volts.va[3], va);
                let flows = stated_flows(&dc).unwrap();
                assert_eq!(flows.check.star_points, usize::from(mask != 0));
                let mut oracle = dc.network.clone();
                oracle.buses_mut()[3].vm = vm;
                oracle.buses_mut()[3].va = if source.is_normalized() {
                    va
                } else {
                    va.to_degrees()
                };
                for (e, line) in oracle.branches_mut().iter_mut().enumerate() {
                    line.in_service = dc.sw[e] > 0.;
                }
                let power = powerio_matrix::calc_stated_branch_flows(&oracle).unwrap();
                for e in 0..3 {
                    near(flows.from[e], power.p_from_mw[e] / 100.);
                    near(flows.to[e], power.p_to_mw[e] / 100.);
                }
                let g = if grounded { 0.02 } else { 0. };
                near(flows.to.iter().sum::<f64>() + g * vm * vm, 0.);
                near(dc.network.buses()[3].vm, 0.7);
            }
        }
    }
}

#[test]
fn stated_dc_slope_and_phase_use_the_reconstructed_star() {
    let net = star(MagnetizingConnection::StarPoint);
    for source in [&net, &net.to_normalized().unwrap()] {
        let mut dc = DcModel::from_network(source).unwrap();
        let (vm, _) = reference_star(&dc, true);
        dc.scale_to_stated_voltages().unwrap();
        for e in 0..3 {
            let winding = &dc.source().transformers_3w()[0].windings[e];
            let expected = -20. * vm * dc.network.buses()[e].vm / winding.tap;
            near(dc.b[e], expected);
            near(
                dc.flow_offset[e],
                expected * radians(&dc.network, winding.shift),
            );
        }
        near(dc.network.buses()[3].vm, 0.7);
        near(dc.parsed().transformers_3w()[0].star_vm, 0.7);
    }
}

#[test]
fn a_full_opening_does_not_overwrite_the_base_coefficients() {
    let net = star(MagnetizingConnection::StarPoint);
    let mut dc = DcModel::from_network(&net).unwrap();
    let before = (dc.b.clone(), dc.flow_offset.clone());
    dc.sw.fill(0.);
    assert!(dc.scale_to_stated_voltages().is_err());
    assert_eq!(dc.b, before.0);
    assert_eq!(dc.flow_offset, before.1);

    dc.sw.fill(1.);
    dc.scale_to_stated_voltages().unwrap();
    let scaled = (dc.b.clone(), dc.flow_offset.clone());
    assert_ne!(before, scaled);
    dc.sw.fill(0.);
    dc.scale_to_stated_voltages().unwrap();
    assert_eq!(dc.b, scaled.0);
    assert_eq!(dc.flow_offset, scaled.1);
    assert_eq!(stated_flows(&dc).unwrap().check.star_points, 0);
}

#[test]
fn partial_ideal_legs_use_the_finite_midpoint_in_both_units() {
    let mut net = star(MagnetizingConnection::Winding1Terminal);
    let t = &mut net.transformers_3w_mut()[0];
    t.z = [0.1, 0.3, 0.2].map(|x| Impedance::new(0., x, 100.));
    t.set_winding_in_service([true, true, false]);
    for source in [&net, &net.to_normalized().unwrap()] {
        let dc = DcModel::from_network(source).unwrap();
        assert_eq!(dc.preparation.series_midpoints, 1);
        let flows = check_against_powerio(&dc);
        assert_eq!(flows.check.star_points, 1);
        near(flows.to.iter().sum(), 0.);
    }
}

#[test]
fn a_singular_star_is_reported_without_reusing_the_placeholder() {
    let mut net = star(MagnetizingConnection::Winding1Terminal);
    // The three leg reactances are 1/8, 1/8 and -1/16.
    net.transformers_3w_mut()[0].z = [0.25, 0.0625, 0.0625].map(|x| Impedance::new(0., x, 100.));
    let mut dc = DcModel::from_network(&net).unwrap();
    let before = dc.b.clone();
    let e = stated_flows(&dc).unwrap_err();
    assert!(e.message.contains("singular current balance"));
    assert!(dc.scale_to_stated_voltages().is_err());
    assert_eq!(dc.b, before);
    dc.sw[2] = 0.;
    assert!(stated_flows(&dc).is_ok());
}

#[test]
fn a_long_tie_chain_balances_iteratively() {
    let n = 4096;
    let mut net = network(n, (1..n).map(|i| line(i + 1, i, 0.0001)).collect());
    let mut solver = powerio_tx::SolverParams::new();
    solver.zero_impedance_threshold = Some(0.0001);
    *net.solver_mut() = Some(solver);
    net.loads_mut().push(Load::new(BusId(n), 25., 0.));
    net.generators_mut()[0].pg = 25.;
    let dc = DcModel::from_network(&net).unwrap();
    let flows = stated_flows(&dc).unwrap();
    assert_eq!(flows.check.ties, n - 1);
    assert_eq!(flows.check.worst, Some((0, 0.)));
    assert!(flows.from.iter().all(|&p| p == -0.25));
}
