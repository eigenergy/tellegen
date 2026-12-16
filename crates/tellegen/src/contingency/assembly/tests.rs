use super::*;
use crate::contingency::bridges::BridgeTree;
use powerio::{BalancedNetwork, Branch, Bus, BusId, BusType, Generator, Shunt};

fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-10 * b.abs().max(1.), "{a} != {b}");
}

fn line(i: usize, j: usize, x: f64) -> Branch {
    Branch::new(BusId(i), BusId(j), 0., x)
}

fn network(n: usize, r: usize, branches: Vec<Branch>) -> BalancedNetwork {
    let buses = (1..=n)
        .map(|i| {
            Bus::new(
                BusId(i),
                if i == r { BusType::Ref } else { BusType::Pq },
                115.,
            )
        })
        .collect();
    let mut net = BalancedNetwork::in_memory("flows", 75., buses, branches);
    net.generators_mut().push(Generator::new(BusId(r)));
    net
}

#[test]
fn slack_balances_shunts_and_net_power_independently_of_its_schedule() {
    let mut tap = line(1, 2, 0.2);
    tap.shift = 7.;
    let mut net = network(3, 2, vec![tap, line(2, 3, 0.3)]);
    net.shunts_mut().push(Shunt::new(BusId(1), 3., 1.));
    net.shunts_mut().push(Shunt::new(BusId(2), 1.5, 2.));
    for source in [&net, &net.to_normalized().unwrap()] {
        let dc = DcModel::from_network(source).unwrap();
        assert_eq!(dc.ref_bus, 1);
        for p in [-50., 0., 30.] {
            let sol = dc_pf(&dc, &[-0.36, p, 0.15]).unwrap();
            near(sol.reference_injection, 0.27);
            near(sol.va[0], 7_f64.to_radians() - 0.08);
            near(sol.va[1], 0.);
            near(sol.va[2], 0.045);
            near(sol.f[0], -0.40);
            near(sol.f[1], -0.15);
        }
    }
}

#[test]
fn opening_a_parallel_phase_shifter_removes_its_circulating_power() {
    let mut shifter = line(1, 2, 0.1);
    shifter.shift = 1.;
    let net = network(2, 1, vec![shifter, line(2, 1, 0.1)]);
    let mut dc = DcModel::from_network(&net).unwrap();
    let p = [0., -0.4];
    let sol = dc_pf(&dc, &p).unwrap();
    near(sol.f[0], 0.2 - 5. * 1_f64.to_radians());
    near(sol.f[1], -0.2 - 5. * 1_f64.to_radians());
    assert_eq!(BridgeTree::from_model(&dc).unwrap().cut_size(0), Some(0));
    dc.sw[0] = 0.;
    let sol = dc_pf(&dc, &p).unwrap();
    near(sol.va[1], -0.04);
    near(sol.f[0], 0.);
    near(sol.f[1], -0.4);
    assert_eq!(BridgeTree::from_model(&dc).unwrap().cut_size(1), Some(1));
}

#[test]
fn parallel_resistance_does_not_mask_a_dc_cut() {
    let r = Branch::new(BusId(1), BusId(2), 0.1, 0.);
    let net = network(3, 1, vec![r, line(1, 2, 0.1), line(2, 3, 0.2)]);
    let mut dc = DcModel::from_network(&net).unwrap();
    let tree = BridgeTree::from_model(&dc).unwrap();
    assert_eq!(tree.cut_size(0), Some(0));
    assert_eq!(tree.cut_size(1), Some(2));
    let p = [0., 0., -0.5];
    let sol = dc_pf(&dc, &p).unwrap();
    near(sol.f[0], 0.);
    near(sol.f[1], 0.5);
    dc.sw[1] = 0.;
    for p in [p, [0.; 3]] {
        let err = dc_pf(&dc, &p).unwrap_err();
        assert_eq!(err.code, ErrorCode::InvalidInput);
        assert!(err.message.contains("bus 2"));
        assert!(err.message.contains("nonzero slope"));
    }
    assert!(BridgeTree::from_model(&dc).is_err());
}

#[test]
fn an_untouched_live_bus_also_requires_a_dc_path() {
    let net = network(2, 1, vec![Branch::new(BusId(1), BusId(2), 0.1, 0.)]);
    let dc = DcModel::from_network(&net).unwrap();
    assert!(dc_pf(&dc, &[0., 0.]).is_err());
}

#[test]
fn inactive_rows_keep_zero_angle_and_accept_no_injections() {
    let mut net = network(3, 1, vec![line(1, 3, 0.1)]);
    net.buses_mut()[1].kind = BusType::Isolated;
    let dc = DcModel::from_network(&net).unwrap();
    let sol = dc_pf(&dc, &[0., 0., -0.5]).unwrap();
    near(sol.va[1], 0.);
    near(sol.va[2], -0.05);
    assert!(dc_pf(&dc, &[0., 0.1, -0.5]).is_err());
}

#[test]
fn a_negative_reactance_can_be_nonsingular_or_cancel_a_parallel_line() {
    let net = network(2, 1, vec![line(1, 2, 0.125), line(2, 1, -0.125)]);
    let mut dc = DcModel::from_network(&net).unwrap();
    let p = [0., -0.5];
    assert_eq!(dc_pf(&dc, &p).unwrap_err().code, ErrorCode::NotConverged);
    dc.sw[0] = 0.;
    let sol = dc_pf(&dc, &p).unwrap();
    near(sol.va[1], 0.0625);
    near(sol.f[1], -0.5);
}

#[test]
fn invalid_operator_changes_return_errors_before_the_solve() {
    let net = network(2, 1, vec![line(1, 2, 0.1)]);
    let mut dc = DcModel::from_network(&net).unwrap();
    let p = [0., -0.5];
    assert!(dc_pf(&dc, &[0.]).is_err());
    assert!(dc_pf(&dc, &[f64::NAN, 0.]).is_err());
    assert!(dc_pf(&dc, &[0., f64::INFINITY]).is_err());
    for value in [-1., 0.5, 2., f64::NAN] {
        dc.sw[0] = value;
        assert!(dc_pf(&dc, &p).is_err());
    }
    dc.sw[0] = 1.;
    dc.b[0] = f64::INFINITY;
    assert!(dc_pf(&dc, &p).is_err());
    dc.b[0] = -10.;
    dc.flow_offset[0] = f64::NAN;
    assert!(dc_pf(&dc, &p).is_err());
    dc.flow_offset[0] = 0.;
    dc.br_from[0] = 99;
    assert!(dc_pf(&dc, &p).is_err());
    dc.br_from.clear();
    assert!(dc_pf(&dc, &p).is_err());
    dc.live.clear();
    assert!(dc_pf(&dc, &p).is_err());
}

#[test]
fn residual_check_detects_a_bad_finite_solution_and_overflow() {
    let rhs = [0., 0.1];
    assert!(check_solution(&[(0, 1, 2.)], 0, &rhs, &[0., 0.05]).is_ok());
    assert!(check_solution(&[(0, 1, 2.)], 0, &rhs, &[0., 0.051]).is_err());
    assert!(check_solution(&[(0, 1, f64::MAX)], 0, &rhs, &[0., 3.]).is_err());
}

#[cfg(feature = "sensitivity")]
#[test]
fn every_connected_opening_matches_a_rebuilt_power_flow() {
    use crate::model::{parse_matpower, DcNetwork, CASE3, CASE9};
    for data in [CASE3, CASE9] {
        let mut net = parse_matpower(data).unwrap();
        net.branches_mut()[1].shift = 2.25;
        net.shunts_mut().push(Shunt::new(BusId(2), 0.25, 0.));
        let mut dc = DcModel::from_network(&net).unwrap();
        let tree = BridgeTree::from_model(&dc).unwrap();
        for open in 0..=dc.m {
            let mut study = net.clone();
            dc.sw.fill(1.);
            if open < dc.m {
                if tree.cut_size(open) != Some(0) {
                    continue;
                }
                study.branches_mut()[dc.branch_ids[open] - 1].in_service = false;
                dc.sw[open] = 0.;
            }
            let mut p = vec![0.; dc.n];
            for (&bus, &pg) in dc.gen_bus.iter().zip(&dc.gen_pg) {
                p[bus] += pg;
            }
            let rebuilt = DcNetwork::from_network_with_formula(&study, dc.formula).unwrap();
            let solved = crate::problem::dc_pf(&rebuilt, &p).unwrap();
            for (i, v) in p.iter_mut().enumerate() {
                *v += dc.hvdc[i] - dc.demand[i];
            }
            let actual = dc_pf(&dc, &p).unwrap();
            assert_eq!(actual.va.len(), solved.va.len());
            for (&v, &expected) in actual.va.iter().zip(&solved.va) {
                near(v, expected);
            }
            let mut fresh = solved.f.iter();
            for (e, &flow) in actual.f.iter().enumerate() {
                near(
                    flow,
                    if e == open {
                        0.
                    } else {
                        *fresh.next().unwrap()
                    },
                );
            }
            assert_eq!(fresh.next(), None);
        }
    }
}

#[test]
fn refinement_is_conditional_and_bounded() {
    let mut tap = line(1, 2, 0.25);
    tap.shift = 1.;
    let mut net = network(2, 1, vec![tap]);
    net.shunts_mut().push(Shunt::new(BusId(2), 3., 0.));
    let dc = DcModel::from_network(&net).unwrap();
    let p = [0., -0.36];
    let mut va = [0., -0.1 - 1_f64.to_radians()];
    let flow = checked_flows(&dc, &p, &mut va, None, |_| {
        panic!("a balanced solution used a second solve")
    })
    .unwrap();
    near(flow[0], 0.4);

    let mut count = 0;
    let err = checked_flows(&dc, &p, &mut [0.; 2], None, |d| {
        count += 1;
        d.fill(0.);
    })
    .unwrap_err();
    assert_eq!(count, 2);
    assert_eq!(err.code, ErrorCode::NotConverged);
}
