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

use crate::contingency::bridges::{components, dc_closed};
use crate::contingency::list::ResolvedCase;
use crate::contingency::monitor::{Monitored, MonitoredInterface};
use crate::contingency::report::{
    IslandPolicy, OutageStatus, ScreenChunk, ScreenOptions, ScreenPoint,
};

fn monitored(n: usize) -> ScreenOptions {
    ScreenOptions {
        block: 4,
        monitored: Some(Monitored {
            branches: vec![true; n],
            interfaces: vec![MonitoredInterface {
                name: "transfer".into(),
                rating_mw: Some(9.),
                members: vec![(0, 1.), (1, -1.)],
            }],
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn same_table(a: &[f64], b: &[f64]) {
    assert_eq!(a.len(), b.len());
    for (&x, &y) in a.iter().zip(b) {
        if x.is_nan() {
            assert!(y.is_nan());
        } else {
            near(x, y);
        }
    }
}

fn compare_chunks(a: &ScreenChunk, b: &ScreenChunk) {
    assert_eq!((a.start, a.len, a.total), (b.start, b.len, b.total));
    assert_eq!(a.outage, b.outage);
    assert_eq!(a.status, b.status);
    assert_eq!(a.worst_line, b.worst_line);
    assert_eq!(a.line_worst_outage, b.line_worst_outage);
    assert_eq!(a.island_buses, b.island_buses);
    assert_eq!(a.interface_worst_outage, b.interface_worst_outage);
    assert_eq!(a.violations.len(), b.violations.len());
    assert_eq!(a.interface_violations.len(), b.interface_violations.len());
    same(&a.line_worst_loading, &b.line_worst_loading);
    same(&a.interface_worst_pu, &b.interface_worst_pu);
    same(&a.island_pu, &b.island_pu);
    same(&a.worst_loading, &b.worst_loading);
    same_table(&a.table, &b.table);
}

#[test]
fn every_cut_set_matches_a_new_solve_on_the_retained_component() {
    let mut dc = mesh();
    dc.rate[0].fill(0.11);
    let cache = FactorCache::new(&dc).unwrap();
    let p = [0., -0.31, 0.22, -0.15];
    let base = dc_pf(&dc, &p).unwrap().f;
    let cases: Vec<_> = (0..1 << dc.m)
        .map(|mask| ResolvedCase {
            branches: (0..dc.m as u32).filter(|k| mask & (1 << k) != 0).collect(),
            injections: vec![(1, 0.04), (3, -0.075), (1, 0.02), (0, 0.1)],
            ..Default::default()
        })
        .collect();
    for policy in [IslandPolicy::Report, IslandPolicy::Drop] {
        let mut opts = monitored(dc.m);
        opts.islands = policy;
        let point = ScreenPoint::with_options(&dc, &base, &opts);
        let result = cache.screen_cases_all(&point, &opts, &cases);
        assert_eq!(result.len, cases.len());
        assert_eq!(result.table_width, dc.m);
        for (i, case) in cases.iter().enumerate() {
            let mut on = dc_closed(&dc);
            for &k in &case.branches {
                on[k as usize] = false;
            }
            let labels = components(dc.n, &dc.br_from, &dc.br_to, &on);
            let cut = labels.iter().filter(|&&l| l != labels[dc.ref_bus]).count();
            let expected = match (policy, cut) {
                (_, 0) => OutageStatus::Screened,
                (IslandPolicy::Report, _) => OutageStatus::SplitsNetwork,
                (_, 3) => OutageStatus::SystemLoss,
                _ => OutageStatus::IslandDropped,
            };
            assert_eq!(result.status[i], expected, "opened {:?}", case.branches);
            assert_eq!(result.island_buses[i] as usize, cut);
            let detail = cache.case_flows(&point, case, policy);
            let row = &result.table[i * dc.m..(i + 1) * dc.m];
            if matches!(
                expected,
                OutageStatus::SplitsNetwork | OutageStatus::SystemLoss
            ) {
                assert_eq!(detail.unwrap_err(), expected);
                assert!(row.iter().all(|v| v.is_nan()));
            } else {
                let fresh =
                    brute_force_case_flows(&dc, &p, &case.branches, &case.injections).unwrap();
                same_table(&fresh, &detail.unwrap());
                same_table(&fresh, row);
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        for chunk in [1, 13, usize::MAX] {
            compare_chunks(
                &result,
                &cache.screen_cases_parallel(&point, &opts, &cases, chunk),
            );
        }
    }
}

#[test]
fn nonzero_transfers_against_explicit_zero_limits_have_no_multiple() {
    let mut dc = mesh();
    dc.rate[0].fill(f64::INFINITY);
    dc.rate[0][0] = 0.;
    dc.rate[0][1] = 0.5;
    let cache = FactorCache::new(&dc).unwrap();
    let mut opts = monitored(dc.m);
    opts.threshold = 10.;
    let interface = &mut opts.monitored.as_mut().unwrap().interfaces[0];
    interface.rating_mw = Some(0.);
    interface.members = vec![(0, -1.)];
    for (p, exceeds) in [(0., false), (5e-9, false), (2e-8, true), (-0.125, true)] {
        let mut flow = vec![0.6; dc.m];
        flow[0] = p;
        let point = ScreenPoint::with_options(&dc, &flow, &opts);
        assert_eq!(point.monitored, [0, 1]);
        let out = cache.screen_cases_all(&point, &opts, &[ResolvedCase::default()]);
        assert_eq!(out.worst_line, [1]);
        near(out.worst_loading[0], 1.2);
        assert_eq!(out.violations.len(), usize::from(exceeds));
        assert_eq!(out.interface_violations.len(), usize::from(exceeds));
        if exceeds {
            let v = out.violations[0];
            assert_eq!(v.line, 0);
            assert_eq!(v.post_loading, None);
            near(v.post_pu, p);
            let iv = out.interface_violations[0];
            assert_eq!(iv.post_loading, None);
            near(iv.post_pu, -p);
            let json = serde_json::to_value(&out).unwrap();
            assert!(json["violations"][0]["post_loading"].is_null());
        }
    }
}

#[test]
fn bridge_direction_and_island_policy_match_for_single_and_named_cases() {
    let mut net = network(4, vec![line(2, 1, 0.1), line(2, 3, 0.15), line(4, 3, 0.2)]);
    net.shunts_mut().push(Shunt::new(BusId(4), 1., 0.));
    let mut dc = DcModel::from_network(&net).unwrap();
    dc.rate[0].fill(0.11);
    let cache = FactorCache::new(&dc).unwrap();
    let p = [0., -0.31, 0.22, -0.15];
    let base = dc_pf(&dc, &p).unwrap().f;
    let opts = monitored(dc.m);
    let point = ScreenPoint::with_options(&dc, &base, &opts);
    let single = cache.screen_all(&point, &opts);
    assert_eq!(
        single.status,
        [
            OutageStatus::SystemLoss,
            OutageStatus::IslandDropped,
            OutageStatus::IslandDropped
        ]
    );
    assert_eq!(single.island_buses, [3, 2, 1]);
    same(&single.island_pu, &[0.25, -0.06, 0.16]);
    let cases: Vec<_> = (0..3)
        .map(|k| ResolvedCase {
            branches: vec![k],
            ..Default::default()
        })
        .collect();
    compare_chunks(&single, &cache.screen_cases_all(&point, &opts, &cases));
    #[cfg(not(target_arch = "wasm32"))]
    compare_chunks(&single, &cache.screen_all_parallel(&point, &opts, 1));
    for k in 1..3 {
        let post = cache.outage_flows(&point, k, opts.islands).unwrap();
        let fresh = brute_force_case_flows(&dc, &p, &[k as u32], &[]).unwrap();
        same_table(&post, &fresh);
    }
}

#[test]
fn zero_slope_crossing_a_cut_releases_its_stated_transfer() {
    let r = Branch::new(BusId(2), BusId(3), 0.1, 0.);
    let dc = DcModel::from_network(&network(
        4,
        vec![line(1, 2, 0.1), line(2, 3, 0.2), line(4, 1, 0.1), r],
    ))
    .unwrap();
    let base = [0.5, 0.25, 0.2, 0.125];
    let cache = FactorCache::new(&dc).unwrap();
    let opts = monitored(dc.m);
    let point = ScreenPoint::with_options(&dc, &base, &opts);
    let actual = cache.outage_flows(&point, 1, opts.islands).unwrap();
    near(actual[0], 0.125);
    assert!(actual[1].is_nan() && actual[3].is_nan());
    near(actual[2], 0.2);
}

#[test]
fn flow_table_storage_tracks_the_clipped_range() {
    let dc = mesh();
    let cache = FactorCache::new(&dc).unwrap();
    let base = vec![0.; dc.m];
    let opts = monitored(dc.m);
    let point = ScreenPoint::with_options(&dc, &base, &opts);
    let mut work = cache.workspace(opts.block);
    for start in [0, 2, usize::MAX] {
        let mut out = ScreenChunk::empty(dc.m, cache.total());
        cache.screen_range(&point, &opts, start, usize::MAX, &mut work, &mut out);
        let cells = dc.m * cache.total().saturating_sub(start);
        assert_eq!(out.table.len(), cells);
        assert_eq!(
            out.table.capacity(),
            Vec::<f64>::with_capacity(cells).capacity()
        );
    }
}

#[test]
fn empty_ranges_overflowing_counts_and_unresolved_rows_preserve_ordinals() {
    let dc = mesh();
    let cache = FactorCache::new(&dc).unwrap();
    let base = vec![0.; dc.m];
    let mut opts = monitored(dc.m);
    opts.block = 0;
    let point = ScreenPoint::with_options(&dc, &base, &opts);
    let mut work = cache.workspace(0);
    let mut out = ScreenChunk::empty(dc.m, dc.m);
    cache.screen_range(&point, &opts, 3, usize::MAX, &mut work, &mut out);
    assert_eq!(out.outage, [3, 4, 5, 6]);
    let mut empty = ScreenChunk::empty(dc.m, dc.m);
    cache.screen_range(&point, &opts, usize::MAX, 1, &mut work, &mut empty);
    assert_eq!((empty.start, empty.len), (dc.m, 0));
    let cases = [
        ResolvedCase::default(),
        ResolvedCase {
            unresolved: Some("unknown row".into()),
            ..Default::default()
        },
        ResolvedCase::default(),
    ];
    let named = cache.screen_cases_all(&point, &opts, &cases);
    assert_eq!(named.outage, [0, 2]);
    assert_eq!(named.table.len(), 2 * dc.m);
    #[cfg(not(target_arch = "wasm32"))]
    compare_chunks(
        &named,
        &cache.screen_cases_parallel(&point, &opts, &cases, 1),
    );
}

#[test]
fn paired_windings_do_not_count_a_stranded_star_as_a_lost_bus() {
    use powerio::{Impedance, Transformer3W, Winding};
    let mut net = network(3, vec![line(1, 2, 0.1), line(2, 3, 0.2)]);
    let mut t = Transformer3W::new(
        [1, 2, 3].map(|i| Winding::new(BusId(i))),
        [Impedance::new(0., 0.2, 100.); 3],
    );
    t.set_winding_in_service([true, true, false]);
    net.transformers_3w_mut().push(t);
    let mut dc = DcModel::from_network(&net).unwrap();
    dc.rate[0].fill(0.1);
    let cache = FactorCache::new(&dc).unwrap();
    let p = [0., -0.1, -0.25, 0.];
    let base = dc_pf(&dc, &p).unwrap().f;
    let mut opts = monitored(dc.m);
    opts.islands = IslandPolicy::Report;
    let point = ScreenPoint::with_options(&dc, &base, &opts);
    let result = cache.screen_all(&point, &opts);
    for &e in &dc.transformer_3w_windings[0] {
        let k = e as usize;
        let opened = cache.set.opened(e);
        assert_eq!(opened.len(), 2);
        assert_eq!(result.status[k], OutageStatus::Screened);
        assert_eq!(result.island_buses[k], 0);
        let post = cache.outage_flows(&point, k, opts.islands).unwrap();
        let fresh = brute_force_case_flows(&dc, &p, &opened, &[]).unwrap();
        same_table(&post, &fresh);
        same_table(&result.table[k * dc.m..(k + 1) * dc.m], &fresh);
    }
}

#[test]
fn public_outage_details_match_direct_dc_and_stated_checks() {
    use crate::contingency::engine::{BranchKey, Screener};
    use crate::contingency::{FlowBase, Losses};
    let mut dc = mesh();
    dc.rate[0].fill(0.1);
    dc.rate[0][1] = 0.;
    let opts = monitored(dc.m);
    for flows in [FlowBase::Dc, FlowBase::StatedAc] {
        for losses in [Losses::None, Losses::Stated] {
            let screen =
                Screener::with_base(dc.clone(), Basis::Setpoints, BaseFlows::new(flows, losses))
                    .unwrap();
            let report = screen.screen_all(&opts).unwrap();
            assert_eq!(report.screened, dc.m);
            for &row in &dc.branch_ids {
                let key = BranchKey::Row(row);
                let detail = screen.outage_detail(&key, &opts).unwrap();
                let direct = screen.outage_brute_force(&key, &opts).unwrap();
                assert_eq!(detail.status, OutageStatus::Screened);
                assert_eq!(detail.flows.len(), direct.len());
                for (a, b) in detail.flows.iter().zip(&direct) {
                    assert_eq!(a.branch, b.branch);
                    near(a.post_mw, b.post_mw);
                    if a.branch == dc.branch_ids[1] {
                        assert_eq!(a.post_loading, None);
                    }
                }
            }
        }
    }
}

#[test]
fn overflowing_multiples_still_produce_violations() {
    let mut dc = mesh();
    dc.rate[0].fill(f64::INFINITY);
    dc.rate[0][0] = f64::from_bits(1);
    let flow = vec![1.; dc.m];
    let opts = monitored(dc.m);
    let point = ScreenPoint::with_options(&dc, &flow, &opts);
    let cache = FactorCache::new(&dc).unwrap();
    let out = cache.screen_cases_all(&point, &opts, &[ResolvedCase::default()]);
    assert_eq!(out.violations.len(), 1);
    assert_eq!(out.violations[0].post_loading, None);
    assert_eq!(out.worst_line, [u32::MAX]);
    assert_eq!(out.worst_loading, [0.]);
}

#[test]
fn a_wide_named_case_rebuilds_the_sparse_change_equations() {
    let dc =
        DcModel::from_network(&network(2, (0..3000).map(|_| line(1, 2, 0.25)).collect())).unwrap();
    let p = [0., -0.625];
    let flow = dc_pf(&dc, &p).unwrap().f;
    let opts = monitored(dc.m);
    let point = ScreenPoint::with_options(&dc, &flow, &opts);
    let cache = FactorCache::new(&dc).unwrap();
    let case = ResolvedCase {
        branches: (0..2999).collect(),
        injections: vec![(1, 0.125)],
        ..Default::default()
    };
    let out = cache.screen_cases_all(&point, &opts, &[case]);
    assert_eq!(out.status, [OutageStatus::Screened]);
    assert!(out.table[..2999].iter().all(|v| v.is_nan()));
    near(out.table[2999], 0.5);
}

#[test]
fn small_transfers_on_a_stiff_branch_keep_the_physical_power_balance() {
    // Both non-reference buses have a large common angle. Subtracting
    // rounded angles loses precision on their low-reactance connection.
    let net = network(3, vec![line(1, 2, 1.), line(2, 3, 1e-6)]);
    let dc = DcModel::from_network(&net).unwrap();
    let factor = DcFactor::new(&dc).unwrap();
    for end in [0.0313131337, -0.0313131337] {
        let p = [0., -400., -end];
        let sol = dc_pf(&dc, &p).unwrap();
        for f in [factor.flows(&p).unwrap(), sol.f] {
            assert!((f[1] - end).abs() <= 1e-9, "{f:?}");
            assert!((f[0] - f[1] + p[1]).abs() <= 1e-9);
            assert!((sol.reference_injection + p[1] + p[2]).abs() <= 1e-9);
            // The angle difference still represents the same transfer to
            // within the rounding error of the two reported bus angles.
            let delta = sol.va[1] - sol.va[2];
            assert!((f[1] * 1e-6 - delta).abs() <= f64::EPSILON * sol.va[1].abs());
        }
    }
}
