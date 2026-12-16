use super::*;
use crate::contingency::parse_sub;
use powerio::{BalancedNetwork, Branch, Bus, BusId, BusType, Generator, Switch};
use serde_json::json;

fn network() -> BalancedNetwork {
    let buses = [(1, BusType::Ref), (2, BusType::Pq), (3, BusType::Pq)]
        .into_iter()
        .map(|(id, kind)| Bus::new(BusId(id), kind, 115.))
        .collect();
    let lines = [(1, 2), (3, 2)]
        .into_iter()
        .map(|(a, b)| Branch::new(BusId(a), BusId(b), 0., 0.1))
        .collect();
    let mut net = BalancedNetwork::in_memory("Parallel circuits", 100., buses, lines);
    let mut g = Generator::new(BusId(1));
    g.pmax = 200.;
    net.generators_mut().push(g);
    let mut switch = Switch::new(BusId(2), BusId(1), true);
    switch.extras.insert("psse_ckt".into(), json!("@1"));
    switch.extras.insert("psse_xpu".into(), json!(0.4));
    net.switches_mut().push(switch);
    net
}

fn sub() -> SubsystemSet {
    parse_sub("SUBSYSTEM 'West'\nBUS 1\nBUS 2\nEND\nEND\n")
        .unwrap()
        .0
}

const TRANSFER: &str = "MONITOR BRANCHES IN SUBSYSTEM 'West'
MONITOR INTERFACE 'transfer' RATING 0 MW
MONITOR BRANCH FROM BUS 1 TO BUS 2 CKT '@1'
MONITOR BRANCH FROM BUS 1 TO BUS 2 CKT 1
END
END
";

#[test]
fn physical_switches_share_subsystem_selection_but_keep_their_direction() {
    let dc = DcModel::from_network(&network()).unwrap();
    let (set, notes) = parse_mon(TRANSFER).unwrap();
    assert!(notes.is_empty());
    let monitor = Monitored::resolve_dc(&dc, &set, &sub()).unwrap();
    assert_eq!(monitor.branches, [true, false, true]);
    assert_eq!(monitor.interfaces[0].rating_mw, Some(0.));
    assert_eq!(monitor.interfaces[0].members, [(2, -1.), (0, 1.)]);
    let encoded = serde_json::to_vec(&monitor).unwrap();
    let copy: Monitored = serde_json::from_slice(&encoded).unwrap();
    copy.validate(&dc).unwrap();
    let mut different = network();
    different.branches_mut().swap(0, 1);
    assert!(copy
        .validate(&DcModel::from_network(&different).unwrap())
        .is_err());
}

#[test]
fn unavailable_interface_members_are_reported() {
    let mut net = network();
    net.switches_mut()[0].closed = false;
    let dc = DcModel::from_network(&net).unwrap();
    let (set, _) = parse_mon(TRANSFER).unwrap();
    assert!(Monitored::resolve_dc(&dc, &set, &sub()).is_err());
}

#[test]
fn ties_and_internal_lines_use_distinct_terminal_sets() {
    let dc = DcModel::from_network(&network()).unwrap();
    let (set, _) = parse_mon("MONITOR TIES FROM SUBSYSTEM 'West'\nEND\n").unwrap();
    let m = Monitored::resolve_dc(&dc, &set, &sub()).unwrap();
    assert_eq!(m.branches, [false, true, false]);
    let mut bad = m.clone();
    bad.branches.pop();
    assert!(bad.validate(&dc).is_err());
    assert!(!BranchFilter::default().keeps(&dc, dc.m));
}

#[test]
fn monitor_dialects_agree_on_parallel_lines_and_signed_transfers() {
    let dc = DcModel::from_network(&network()).unwrap();
    let (set, _) = parse_mon(TRANSFER).unwrap();
    let plain = Monitored::resolve_dc(&dc, &set, &sub()).unwrap();
    let extended = crate::contingency::tara::read_mon(&dc, TRANSFER, &sub()).unwrap();
    assert_eq!(plain.branches, extended.branches);
    assert_eq!(plain.interfaces, extended.interfaces);
    assert_eq!(plain.bands, extended.bands);
}

#[test]
fn exclusions_do_not_change_the_input_and_soft_exclusions_keep_the_flow() {
    use crate::contingency::tara::{self, Exclusions};
    let dc = DcModel::from_network(&network()).unwrap();
    let exclude=Exclusions::parse("EXCLUDE BRANCH FROM BUS 2 TO BUS 1 CKT '@1'\nSOFT EXCLUDE BRANCH FROM BUS 1 TO BUS 2 CKT 1 COMMENT 'check tap'\n").unwrap();
    let mon = "MONITOR BRANCHES IN SUBSYSTEM 'West'\nEND\n";
    let mut direct = tara::read_mon(&dc, mon, &sub()).unwrap();
    let first = tara::monitored(&dc, mon, &sub(), Some(&exclude)).unwrap();
    assert_eq!(first.branches, [true, false, false]);
    assert_eq!(first.branch_comment(0), Some("check tap"));
    assert_eq!(direct.branches, [true, false, true]);
    tara::exc::apply(&exclude, &dc, &mut direct).unwrap();
    assert_eq!(first, direct);
    direct.branches.pop();
    let before = direct.clone();
    assert!(tara::exc::apply(&exclude, &dc, &mut direct).is_err());
    assert_eq!(direct, before);
}

#[test]
fn incomplete_interface_and_nonfinite_limits_are_rejected() {
    let dc = DcModel::from_network(&network()).unwrap();
    for text in [
        TRANSFER.replace("0 MW", "-1 MW"),
        TRANSFER.replace("0 MW", "NaN MW"),
        TRANSFER.replace("0 MW", "inf MW"),
        TRANSFER.replace("END\nEND\n", ""),
        TRANSFER.replace("'West'", "'West"),
    ] {
        assert!(
            crate::contingency::tara::read_mon(&dc, &text, &sub()).is_err(),
            "{text}"
        );
    }
}
