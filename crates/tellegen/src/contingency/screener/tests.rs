use super::*;
use crate::contingency::assembly::dc_pf;
use crate::contingency::basis::operating_point;
use crate::model::{parse_matpower, CASE3};
use crate::ErrorCode;
use powerio::{BalancedNetwork, Branch, Bus, BusId, BusType, Generator, Shunt};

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
    let mut net = BalancedNetwork::in_memory("study", 100., buses, lines);
    net.generators_mut().push(Generator::new(BusId(1)));
    net
}

fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-9 * b.abs().max(1.), "{a} != {b}");
}

fn same(a: &[f64], b: &[f64]) {
    assert_eq!(a.len(), b.len());
    for (&actual, &expected) in a.iter().zip(b) {
        near(actual, expected);
    }
}

#[test]
fn the_factor_can_be_shared_by_native_workers() {
    fn assert_shareable<T: Send + Sync>() {}
    assert_shareable::<FactorCache>();
}

#[test]
fn changes_in_bus_injection_match_new_powerio_solves() {
    for data in [
        CASE3,
        #[cfg(feature = "sensitivity")]
        crate::model::CASE9,
    ] {
        let mut net = parse_matpower(data).unwrap();
        net.branches_mut()[1].shift = 4.5;
        net.shunts_mut().push(Shunt::new(BusId(2), 1.5, 0.));
        for source in [&net, &net.to_normalized().unwrap()] {
            let mut dc = DcModel::from_network(source).unwrap();
            dc.scale_to_stated_voltages().unwrap();
            let factor = DcFactor::new(&dc).unwrap();
            let stats = factor.stats();
            assert_eq!(stats.kind, FactorKind::Cholesky);
            assert_eq!(stats.ordering, "amd");
            assert!(stats.operator_nnz >= dc.n);
            assert!(stats.fill >= 1.);
            assert_eq!(serde_json::to_value(stats).unwrap()["kind"], "cholesky");
            for k in 0..dc.n {
                let mut p = vec![0.; dc.n];
                p[k] = -0.47;
                same(&factor.flows(&p).unwrap(), &dc_pf(&dc, &p).unwrap().f);
            }
            for basis in [
                Basis::Setpoints,
                Basis::Dispatch(vec![(dc.gen_ids[1], 12.)]),
            ] {
                let expected = operating_point(&dc, &basis).unwrap();
                let actual = factor
                    .operating_point(&basis, BaseFlows::default())
                    .unwrap();
                same(&actual.flow, &expected.flow);
                same(&actual.injection, &expected.injection);
            }
        }
    }
}

#[test]
fn near_parallel_paths_and_isolated_rows_preserve_bus_order() {
    let mut net = network(
        4,
        vec![
            line(1, 3, 0.25),
            line(3, 4, 0.125),
            line(4, 3, 1e-6),
            line(1, 4, 0.5),
        ],
    );
    net.buses_mut()[1].kind = BusType::Isolated;
    let mut dc = DcModel::from_network(&net).unwrap();
    dc.sw[1] = 0.;
    let factor = DcFactor::new(&dc).unwrap();
    let p = [0., 0., -0.0625, 0.375];
    let f = factor.flows(&p).unwrap();
    same(&f, &dc_pf(&dc, &p).unwrap().f);
    near(f[1], 0.);
    assert!(factor.flows(&[0., 2., 0., 0.]).is_err());
    assert!(factor.flows(&[0.; 3]).is_err());
    assert!(factor.flows(&[0., 0., f64::NAN, 0.]).is_err());
    same(&f, &factor.flows(&p).unwrap());
}

#[test]
fn a_compensated_branch_selects_an_indefinite_factor() {
    let net = network(3, vec![line(1, 2, -0.125), line(1, 3, 0.25)]);
    let dc = DcModel::from_network(&net).unwrap();
    let factor = DcFactor::new(&dc).unwrap();
    assert_eq!(factor.stats().kind, FactorKind::Ldlt);
    same(&factor.flows(&[0., 0.25, -0.5]).unwrap(), &[-0.25, 0.5]);
}

#[test]
fn zero_diagonal_with_nonsingular_off_diagonals_requires_pivoting() {
    // Removing the reference leaves a two by two matrix with both
    // diagonal entries zero and off-diagonal entries eight.
    let net = network(
        3,
        vec![line(1, 2, 0.125), line(1, 3, 0.125), line(2, 3, -0.125)],
    );
    let dc = DcModel::from_network(&net).unwrap();
    let factor = DcFactor::new(&dc).unwrap();
    assert_eq!(factor.stats().kind, FactorKind::Lu);
    assert_eq!(factor.stats().ordering, "colamd");
    let p = [0., 0.25, -0.5];
    let f = factor.flows(&p).unwrap();
    same(&f, &[0.5, -0.25, 0.75]);
    same(&f, &dc_pf(&dc, &p).unwrap().f);
}

#[test]
fn a_singular_matrix_and_a_disconnected_graph_fail_separately() {
    let net = network(2, vec![line(1, 2, 0.125), line(2, 1, -0.125)]);
    let mut dc = DcModel::from_network(&net).unwrap();
    assert_eq!(
        FactorCache::new(&dc).unwrap_err().code,
        ErrorCode::NotConverged
    );
    dc.sw.fill(0.);
    let error = FactorCache::new(&dc).unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidInput);
    assert!(error.message.contains("nonzero slope"));
    let only_resistance = network(2, vec![Branch::new(BusId(1), BusId(2), 0.1, 0.)]);
    let dc = DcModel::from_network(&only_resistance).unwrap();
    assert_eq!(
        FactorCache::new(&dc).unwrap_err().code,
        ErrorCode::InvalidInput
    );
}

#[test]
fn an_overflow_in_a_sum_of_finite_parallel_weights_is_rejected() {
    let net = network(2, vec![line(1, 2, 0.125), line(2, 1, 0.125)]);
    let mut dc = DcModel::from_network(&net).unwrap();
    dc.b.fill(f64::MAX);
    assert!(FactorCache::new(&dc)
        .unwrap_err()
        .message
        .contains("nonfinite"));
}

fn mesh() -> DcModel {
    let mut net = network(
        4,
        vec![
            line(1, 2, 0.23),
            line(3, 2, 0.14),
            line(3, 4, 0.19),
            line(4, 1, 0.11),
            line(1, 3, 0.21),
            line(2, 4, 0.17),
            line(2, 1, 0.09),
        ],
    );
    net.branches_mut()[1].shift = -3.;
    net.branches_mut()[2].tap = 1.08;
    net.branches_mut()[3].shift = 2.3;
    net.shunts_mut().push(Shunt::new(BusId(3), 1.5, 0.));
    net.buses_mut()[1].vm = 0.95;
    let mut dc = DcModel::from_network(&net).unwrap();
    dc.scale_to_stated_voltages().unwrap();
    dc
}

#[test]
fn all_connected_subsets_match_new_factors_with_and_without_injection_changes() {
    let dc = mesh();
    let factor = DcFactor::new(&dc).unwrap();
    let before = [0., -0.31, 0.22, -0.15];
    let changes = [(1, 0.04), (3, -0.075), (1, 0.02), (0, 0.1)];
    let mut connected = 0;
    for mask in 0..1 << dc.m {
        let mut opened: Vec<u32> = (0..dc.m as u32).filter(|k| mask & (1 << k) != 0).collect();
        let mut post = dc.clone();
        for &e in &opened {
            post.sw[e as usize] = 0.;
        }
        for delta in [&changes[..], &[]] {
            let mut p = before;
            for &(i, d) in delta {
                p[i as usize] += d;
            }
            let answer = factor.post_flows(&before, &opened, delta);
            match dc_pf(&post, &p) {
                Ok(sol) => {
                    connected += 1;
                    same(&answer.unwrap(), &sol.f);
                    opened.reverse();
                    same(&factor.post_flows(&before, &opened, delta).unwrap(), &sol.f);
                }
                Err(e) => {
                    assert_eq!(e.code, ErrorCode::InvalidInput);
                    assert!(answer.unwrap_err().message.contains("split"));
                }
            }
        }
    }
    assert!(connected > 100);
    same(
        &factor.flows(&before).unwrap(),
        &dc_pf(&dc, &before).unwrap().f,
    );
}

#[test]
fn mixed_changes_use_their_own_block_columns() {
    let dc = mesh();
    let factor = DcFactor::new(&dc).unwrap();
    let cache = &factor.cache;
    let p = [0., -0.31, 0.22, -0.15];
    let base = factor.flows(&p).unwrap();
    let changes = [(1, 0.04), (3, -0.075)];
    let mut work = cache.workspace(5);
    cache.set_case_rhs(&mut work.rhs, 0, &[2], &[]);
    cache.set_case_rhs(&mut work.rhs, 1, &[4, 5], &changes);
    cache.set_case_rhs(&mut work.rhs, 4, &[], &changes);
    cache.solve_block(&mut work, 5);
    for (col, opened, delta) in [
        (0, &[2][..], &[][..]),
        (1, &[4, 5][..], &changes[..]),
        (4, &[][..], &changes[..]),
    ] {
        let (x, scale) = cache
            .direction(&base, opened, !delta.is_empty(), &mut work, col)
            .unwrap();
        let expected = brute_force_case_flows(&dc, &p, opened, delta).unwrap();
        for e in 0..dc.m {
            if opened.contains(&(e as u32)) {
                assert!(expected[e].is_nan());
            } else {
                near(base[e] + scale * cache.change(x, e), expected[e]);
            }
        }
    }
}

#[test]
fn direct_check_keeps_only_the_reference_component() {
    let net = network(4, vec![line(1, 2, 0.1), line(3, 2, 0.1), line(3, 4, 0.1)]);
    let dc = DcModel::from_network(&net).unwrap();
    let p = [0., -0.25, -0.4, 0.3];
    let post = brute_force_case_flows(&dc, &p, &[1], &[(1, 0.05), (2, 0.06)]).unwrap();
    near(post[0], 0.2);
    assert!(post[1].is_nan() && post[2].is_nan());
}

#[test]
fn a_large_outage_uses_a_fresh_sparse_solve() {
    let lines = (0..3000).map(|_| line(1, 2, 0.25)).collect();
    let dc = DcModel::from_network(&network(2, lines)).unwrap();
    let factor = DcFactor::new(&dc).unwrap();
    let opened: Vec<u32> = (0..2999).collect();
    assert!(!factor.cache.fits_update(opened.len()));
    let actual = factor
        .post_flows(&[0., -0.5], &opened, &[(1, 0.125)])
        .unwrap();
    assert!(actual[..2999].iter().all(|&p| p == 0.));
    near(actual[2999], 0.375);
}

#[test]
fn an_almost_radial_outage_gets_refinement_or_a_numerical_error() {
    for (x, stable) in [(1e-4, true), (1e-8, false)] {
        let dc = DcModel::from_network(&network(2, vec![line(1, 2, x), line(1, 2, 1.)])).unwrap();
        let factor = DcFactor::new(&dc).unwrap();
        let p = [0., -0.5];
        for changes in [&[][..], &[(1, -0.125)][..]] {
            let result = factor.post_flows(&p, &[0], changes);
            if stable {
                same(
                    &result.unwrap(),
                    &[0., if changes.is_empty() { 0.5 } else { 0.625 }],
                );
            } else {
                assert_eq!(result.unwrap_err().code, ErrorCode::NotConverged);
            }
        }
    }
}

#[test]
fn invalid_and_repeated_openings_cannot_change_the_factor() {
    let mut dc = mesh();
    dc.sw[0] = 0.;
    let factor = DcFactor::new(&dc).unwrap();
    let p = [0., -0.3, -0.2, 0.1];
    let base = factor.flows(&p).unwrap();
    for opened in [&[0][..], &[2, 2][..], &[17][..]] {
        assert!(factor.post_flows(&p, opened, &[]).is_err());
    }
    for changes in [[(0, f64::NAN)], [(9, 1.)], [(2, f64::INFINITY)]] {
        assert!(factor.post_flows(&p, &[], &changes).is_err());
    }
    same(&factor.post_flows(&p, &[], &[]).unwrap(), &base);
    assert_eq!(factor.cache.workspace(usize::MAX).block(), dc.m + 1);
}
