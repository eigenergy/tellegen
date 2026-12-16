//! Projected transfers after losing one or both converter terminals.
#![cfg(feature = "contingency")]
#[path = "common/projected.rs"]
mod projected;
use projected::{event, near, studies};
use tellegen::contingency::{
    engine::{BranchKey, Screener},
    report::{IslandPolicy, OutageStatus, ScreenOptions},
    Basis, DcModel,
};

#[test]
fn dc_branch_cut_blocks_only_the_crossing_transfer() {
    let list = event();
    let named = &list.cases()[0];
    let outage = BranchKey::Row(3);
    for (net, pre, post, cut) in studies() {
        let s = Screener::from_network(&net, Basis::Setpoints).unwrap();
        let mut o = ScreenOptions::default();
        o.flow_table = Some(true);
        let direct = s.outage_detail(&outage, &o).unwrap();
        let detail = s.case_detail(named, &o).unwrap();
        assert_eq!(direct.status, OutageStatus::IslandDropped);
        assert_eq!(detail.status, Some(direct.status));
        for rows in [
            detail.flows,
            s.case_brute_force(named, &o).unwrap(),
            direct.flows,
            s.outage_brute_force(&outage, &o).unwrap(),
        ] {
            assert_eq!(rows.len(), 2);
            for row in rows {
                near(row.pre_mw, pre / 2.);
                near(row.post_mw, post / 2.);
            }
        }
        for r in [
            s.screen_all(&o).unwrap(),
            s.screen_all_parallel(&o, 1).unwrap(),
            s.screen_all_with(&o, 2, |_, _| true).unwrap(),
        ] {
            assert_eq!(r.outages[2].island_buses, Some(2));
            near(r.outages[2].island_mw.unwrap(), cut);
            near(r.monitored[0].post_mw[1].unwrap(), pre);
            near(r.monitored[0].post_mw[2].unwrap(), post / 2.);
        }
        for r in [
            s.screen_list(&list, &o).unwrap(),
            s.screen_list_parallel(&list, &o, 1).unwrap(),
        ] {
            assert_eq!(r.cases[0].island_buses, Some(2));
            near(r.cases[0].island_mw.unwrap(), cut);
            near(r.monitored[0].post_mw[0].unwrap(), post / 2.);
        }
        near(
            s.screen_range(&o, 2, 1).unwrap().monitored[0].post_mw[0].unwrap(),
            post / 2.,
        );
        o.islands = IslandPolicy::Report;
        assert_eq!(
            s.outage_detail(&outage, &o).unwrap().status,
            OutageStatus::SplitsNetwork
        );
        assert!(s.outage_brute_force(&outage, &o).is_err());
    }
}

#[test]
fn reject_stale_projected_terminal_indices_before_screening() {
    let (net, ..) = studies().next().unwrap();
    let dc = DcModel::from_network(&net).unwrap();
    let mut wrong = dc.clone();
    wrong.dc_links[0].buses[0] = u32::MAX;
    assert!(Screener::new(wrong, Basis::Setpoints).is_err());
    for j in [0, dc.dc_links[0].machines[1], u32::MAX] {
        let mut wrong = dc.clone();
        wrong.dc_links[0].machines[0] = j;
        assert!(Screener::new(wrong, Basis::Setpoints).is_err());
    }
}
