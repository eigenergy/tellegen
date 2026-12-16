//! Projected converter trips in the AC island solve and its independent rebuild.
#![cfg(feature = "contingency")]

#[path = "common/projected.rs"]
mod projected;
use projected::{event, near, studies};
use tellegen::contingency::{
    ac::{AcModel, AcResult, AcScreenOptions, AcScreener},
    engine::BranchKey,
    report::{IslandPolicy, OutageStatus},
    Basis,
};

#[test]
fn ac_branch_cut_blocks_only_the_crossing_transfer() {
    let list = event();
    let named = &list.cases()[0];
    let outage = BranchKey::Row(3);
    for (net, pre, post, cut) in studies() {
        let mut o = AcScreenOptions::default();
        o.pf.tolerance = 1e-10;
        let s = AcScreener::from_network(&net, Basis::Setpoints, &o.pf).unwrap();
        // With both remaining feeders in service, the equivalent x is 0.1 pu.
        // Solve the high-voltage root at B and use |I| at the unit source.
        let p = post / 100.;
        let q = 0.1;
        let v = (0.5 - 0.1 * q + 0.5 * (1. - 0.4 * q - 0.04 * p * p).sqrt()).sqrt();
        let loading = post.hypot(10.) / (2. * 20. * v);
        let check = |r: &AcResult| {
            assert_eq!(r.status, OutageStatus::IslandDropped);
            assert_eq!(r.island_buses, Some(2));
            assert!(r.controls_settled);
            near(r.island_mw.unwrap(), cut);
            near(r.vmin.unwrap(), v);
            near(r.worst_loading.unwrap(), loading);
        };
        for detail in [
            s.case_detail(named, &o).unwrap(),
            s.case_brute_force(named, &o).unwrap(),
            s.outage_detail(&outage, &o).unwrap(),
            s.outage_brute_force(&outage, &o).unwrap(),
        ] {
            check(&detail.result);
            assert_eq!(detail.flows.len(), 2);
            for row in detail.flows {
                near(row.p_from_mw, post / 2.);
                near(row.p_to_mw, -post / 2.);
            }
        }
        near(
            s.outage_detail(&BranchKey::Row(2), &o).unwrap().flows[0].p_from_mw,
            pre,
        );
        for r in [
            s.screen_all(&o).unwrap(),
            s.screen_all_parallel(&o, 1).unwrap(),
            s.screen_all_with(&o, 2, |_, _| true).unwrap(),
        ] {
            check(&r.outages[2].result);
        }
        for r in [
            s.screen_list(&list, &o).unwrap(),
            s.screen_list_parallel(&list, &o, 1).unwrap(),
        ] {
            check(r.cases[0].result.as_ref().unwrap());
        }
        check(&s.screen_range(&o, 2, 1).unwrap().outages[0].result);
        o.islands = IslandPolicy::Report;
        for r in [
            s.outage_detail(&outage, &o).unwrap(),
            s.outage_brute_force(&outage, &o).unwrap(),
        ] {
            assert_eq!(r.result.status, OutageStatus::SplitsNetwork);
            assert!(r.flows.is_empty());
        }
    }
}

#[test]
fn ac_rejects_a_stale_projected_terminal() {
    let (net, ..) = studies().next().unwrap();
    let mut model = AcModel::from_network(&net).unwrap();
    model.dc.dc_links[0].machines[0] = u32::MAX;
    assert!(AcScreener::new(model, Basis::Setpoints, &Default::default()).is_err());
}
