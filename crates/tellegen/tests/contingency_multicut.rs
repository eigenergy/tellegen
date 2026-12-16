//! Neither single outage cuts the transfer. Both together disconnect its far end.
#![cfg(feature = "contingency")]
#[path = "common/projected.rs"]
mod projected;
use powerio::{Branch, BusId};
use projected::{event, near, studies};
use tellegen::contingency::{
    ac::{AcScreenOptions, AcScreener},
    engine::Screener,
    report::ScreenOptions,
    Basis, ContingencyList,
};

#[test]
fn a_joint_cut_separates_converter_edits_from_coincident_load_changes() {
    let opening = "OPEN LINE FROM BUS 41 TO BUS 93 CKT 1\nOPEN LINE FROM BUS 41 TO BUS 106 CKT 1";
    let cuts=ContingencyList::parse_con(&format!("CONTINGENCY 'cut'\n{opening}\nEND\nCONTINGENCY 'edit'\n{opening}\nDECREASE BUS 72 LOAD BY 20 PERCENT\nEND\nEND\n")).unwrap();
    let single = event();
    for (mut net, pre, post, cut) in studies().take(2) {
        net.branches_mut()
            .push(Branch::new(BusId(41), BusId(106), 0., 0.22));
        let mut o = ScreenOptions::default();
        o.flow_table = Some(true);
        let d = Screener::from_network(&net, Basis::Setpoints).unwrap();
        let mut p = AcScreenOptions::default();
        p.pf.tolerance = 1e-10;
        let a = AcScreener::from_network(&net, Basis::Setpoints, &p.pf).unwrap();
        near(
            d.case_detail(&single.cases()[0], &o).unwrap().flows[0].post_mw,
            pre / 2.,
        );
        near(
            a.case_detail(&single.cases()[0], &p).unwrap().flows[0].p_from_mw,
            pre / 2.,
        );
        let dc = d.screen_list_parallel(&cuts, &o, 1).unwrap();
        let ac = a.screen_list_parallel(&cuts, &p, 1).unwrap();
        for (k, case) in cuts.cases().iter().enumerate() {
            let expected = post / 2. - 5. * k as f64;
            near(dc.cases[k].island_mw.unwrap(), cut);
            near(dc.monitored[0].post_mw[k].unwrap(), expected);
            near(ac.cases[k].result.as_ref().unwrap().island_mw.unwrap(), cut);
            for rows in [
                d.case_detail(case, &o).unwrap().flows,
                d.case_brute_force(case, &o).unwrap(),
            ] {
                assert_eq!(rows.len(), 2);
                for row in rows {
                    near(row.post_mw, expected);
                }
            }
            for detail in [
                a.case_detail(case, &p).unwrap(),
                a.case_brute_force(case, &p).unwrap(),
            ] {
                assert_eq!(detail.flows.len(), 2);
                for row in detail.flows {
                    near(row.p_from_mw, expected);
                    near(row.q_to_mvar, -expected * 0.2);
                }
            }
        }
    }
}
