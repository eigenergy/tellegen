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
