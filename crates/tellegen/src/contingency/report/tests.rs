use super::*;
use crate::model::{parse_matpower, CASE3};

#[test]
fn sparse_chunks_preserve_positions_missing_values_and_first_ties() {
    let block = |i: usize, mw: f64| {
        let mut c = ScreenChunk::empty(2, 2);
        c.start = i;
        c.len = 1;
        c.outage.push(i as u32);
        c.status.push(OutageStatus::Screened);
        c.table_width = 2;
        c.table = vec![mw, f64::NAN];
        c.line_worst_loading[0] = 1.5;
        c.line_worst_outage[0] = i as u32;
        c.interface_worst_pu.push(mw);
        c.interface_worst_outage.push(i as u32);
        c
    };
    let all = ScreenChunk::concat(vec![block(1, -4.), block(0, 4.)]);
    assert_eq!(all.line_worst_outage, [0, u32::MAX]);
    assert_eq!(all.interface_worst_outage, [0]);
    assert_eq!(all.interface_worst_pu, [4.]);
    let json = serde_json::to_value(&all).unwrap();
    assert_eq!(json["table"], serde_json::json!([4., null, -4., null]));
    let decoded: ScreenChunk = serde_json::from_value(json).unwrap();
    assert_eq!(decoded.count(OutageStatus::Screened), 2);
    assert!(decoded.table[1].is_nan() && decoded.table[3].is_nan());
}

#[test]
fn outage_sets_and_empty_reports_keep_source_dimensions() {
    use crate::contingency::list::{resolve::ResolvedList, ContingencyListReport};
    let net = DcModel::from_network(&parse_matpower(CASE3).unwrap()).unwrap();
    let set = enumerate(&net);
    assert_eq!(set.list, enumerate_ac(&net).list);
    assert!(!set.loses_system(1));
    assert!(set.loses_system(2));
    assert_eq!(set.source_buses_cut(0), set.tree.subtree_size(0));
    for &e in &set.list {
        assert_eq!(set.opened(e), [e]);
        assert_eq!(set.bridge(e as usize), set.tree.bridge[e as usize]);
    }
    let flow = vec![0.; net.m];
    let opts = ScreenOptions::default();
    let point = ScreenPoint::with_options(&net, &flow, &opts);
    assert_eq!(point.inv_fmax.len(), net.m);
    assert_eq!(point.zero_limit.len(), net.m);
    assert!(point.zero_tolerance_pu > 0.);
    assert!(point.zero_interface.is_empty());
    assert!(point.interfaces.is_empty());
    let chunk = ScreenChunk::empty(net.m, 0);
    let base = BaseFlows::default();
    let kind = FactorKind::Cholesky;
    let report = ScreenReport::from_chunk(&chunk, &net, &point, &opts, base, kind);
    assert_eq!(report.lines.len(), point.monitored.len());
    let empty = ContingencyListReport::from_chunk(
        &chunk,
        &ResolvedList::default(),
        &net,
        &point,
        &opts,
        base,
        kind,
    );
    assert_eq!(empty.lines.len(), report.lines.len());
    let json = serde_json::to_string(&empty).unwrap();
    let recovered: ContingencyListReport = serde_json::from_str(&json).unwrap();
    assert!(recovered.cases.is_empty());
}

#[test]
fn every_connected_outage_agrees_with_a_new_factorization() {
    use crate::contingency::{
        engine::{BranchKey, Screener},
        Basis,
    };
    let source = parse_matpower(CASE3).unwrap();
    let screen = Screener::from_network(&source, Basis::Setpoints).unwrap();
    let opts = ScreenOptions {
        flow_table: Some(true),
        ..Default::default()
    };
    let report = screen.screen_all(&opts).unwrap();
    assert!(report.screened > 0);
    for row in &report.outages {
        let key = BranchKey::Row(row.branch);
        let post = screen.outage_detail(&key, &opts).unwrap();
        let full = screen.outage_brute_force(&key, &opts).unwrap();
        assert_eq!(post.status, row.status);
        assert_eq!(post.flows.len(), full.len());
        for (a, b) in post.flows.iter().zip(full.iter()) {
            assert_eq!(a.branch, b.branch);
            assert!((a.post_mw - b.post_mw).abs() < 1e-8);
        }
    }
    let mut done = Vec::new();
    let err = screen
        .screen_all_with(&opts, 1, |n, _| {
            done.push(n);
            n < 1
        })
        .unwrap_err();
    assert_eq!(err.code, crate::ErrorCode::Cancelled);
    assert_eq!(done, [0, 1]);
}
