#![cfg(feature = "contingency")]

use powerio::{BalancedNetwork, Branch, Bus, BusId, BusType, Generator, Load, Switch};
use serde_json::json;
use tellegen::contingency::{
    engine::{BranchKey, DcSetup, Screener},
    parse_mon, parse_sub,
    report::{IslandPolicy, OutageStatus, ScreenOptions},
    tara, Basis, BranchFilter, ContingencyList, KvRange, MergeRule, Rating,
};

// External labels are intentionally sparse. Two rows point opposite the
// usual transfer direction and the last row is a radial spur.
const BUS: [usize; 4] = [101, 245, 390, 585];
const LINES: [(usize, usize, f64); 4] = [(1, 0, 0.10), (2, 1, 0.20), (0, 2, 0.15), (2, 3, 0.10)];
const INJECTIONS: [f64; 4] = [70., -10., -45., -15.];

fn grid() -> BalancedNetwork {
    let buses = BUS
        .into_iter()
        .enumerate()
        .map(|(i, id)| {
            let mut b = Bus::new(
                BusId(id),
                if i == 0 { BusType::Ref } else { BusType::Pq },
                if i < 2 { 115. } else { 230. },
            );
            b.area = if i < 2 { 7 } else { 9 };
            b.name = Some(["West Hill", "Mill Road", "East Ridge", "Park"][i].into());
            b
        })
        .collect();
    let branches = LINES
        .into_iter()
        .enumerate()
        .map(|(i, (from, to, x))| {
            let mut b = Branch::new(BusId(BUS[from]), BusId(BUS[to]), 0., x);
            b.uid = Some(format!("line-{}", i + 1));
            b.rate_a = [33., 28., 50., 12.][i];
            b.rate_b = 2. * b.rate_a;
            b.rate_c = 3. * b.rate_a;
            b
        })
        .collect();
    let mut net = BalancedNetwork::in_memory("Four external labels", 100., buses, branches);
    for (id, pg, online) in [(101, 70., true), (245, 30., true), (390, 12., false)] {
        let mut g = Generator::new(BusId(id));
        g.pg = pg;
        g.pmax = 180.;
        g.in_service = online;
        net.generators_mut().push(g);
    }
    for (id, p) in [(245, 40.), (390, 45.), (585, 15.)] {
        net.loads_mut().push(Load::new(BusId(id), p, 0.));
    }
    net
}

fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-9, "{a} != {b}");
}

// Solve the reduced four-node Laplacian in MW. The source balances the
// remainder. If the spur is open, eliminate its node and load completely.
fn reference(
    edges: &[(usize, usize, f64)],
    open: &[usize],
    injections: [f64; 4],
) -> Vec<Option<f64>> {
    let n = if open.contains(&3) { 2 } else { 3 };
    let mut a = [[0.; 4]; 3];
    for (e, &(f, t, x)) in edges.iter().enumerate() {
        if open.contains(&e) {
            continue;
        }
        for (i, j) in [(f, t), (t, f)] {
            if i != 0 {
                a[i - 1][i - 1] += 1. / x;
                if j != 0 {
                    a[i - 1][j - 1] -= 1. / x;
                }
            }
        }
    }
    for i in 0..n {
        a[i][3] = injections[i + 1];
    }
    for i in 0..n {
        let d = a[i][i];
        assert!(d > 1e-10);
        for v in &mut a[i] {
            *v /= d;
        }
        let pivot = a[i];
        for (j, row) in a.iter_mut().take(n).enumerate() {
            if i == j {
                continue;
            }
            let weight = row[i];
            for (v, p) in row.iter_mut().zip(pivot) {
                *v -= weight * p;
            }
        }
    }
    let angle = [0., a[0][3], a[1][3], a[2][3]];
    edges
        .iter()
        .enumerate()
        .map(|(e, &(f, t, x))| (!open.contains(&e)).then(|| (angle[f] - angle[t]) / x))
        .collect()
}

fn list(rows: &[(&str, &str)]) -> ContingencyList {
    let mut text = String::new();
    for (name, action) in rows {
        text.push_str(&format!("CONTINGENCY '{name}'\n{action}\nEND\n"));
    }
    text.push_str("END\n");
    tara::read_con(&text).unwrap()
}

fn options() -> ScreenOptions {
    let mut o = ScreenOptions::default();
    o.flow_table = Some(true);
    o.block = 2;
    o
}

#[test]
fn named_cases_match_nodal_assembly_and_preserve_row_positions() {
    let net = grid();
    let cases = list(&[
        ("same", "OPEN BRANCH FROM BUS 101 TO BUS 245 CKT '1 '"),
        ("missing", "OPEN BRANCH FROM BUS 101 TO BUS 999"),
        ("same", "REMOVE MACHINE 1 FROM BUS 245"),
        ("offline", "ADD MACHINE 1 TO BUS 390"),
        ("decrease", "CHANGE BUS 390 LOAD BY -20%"),
        (
            "combined",
            "OPEN LINE FROM BUS 245 TO BUS 390\nREMOVE LOAD FROM BUS 585",
        ),
        ("spur", "OPEN LINE FROM BUS 585 TO BUS 390"),
        ("increase", "INCREASE BUS 390 LOAD BY 4 MW"),
        ("named", "OPEN LINE FROM BUS 'Mill Road 115' TO BUS 390"),
    ]);
    let scenarios: [(&[usize], [f64; 4]); 9] = [
        (&[0], INJECTIONS),
        (&[], INJECTIONS),
        (&[], [100., -40., -45., -15.]),
        (&[], [58., -10., -33., -15.]),
        (&[], [61., -10., -36., -15.]),
        (&[1], [55., -10., -45., 0.]),
        (&[3], INJECTIONS),
        (&[], [74., -10., -49., -15.]),
        (&[1], INJECTIONS),
    ];
    let base = reference(&LINES, &[], INJECTIONS);
    let screen = Screener::from_network(&net, Basis::Setpoints).unwrap();
    let opts = options();
    let bulk = screen.screen_list(&cases, &opts).unwrap();
    assert_eq!(bulk.total, 9);
    assert_eq!(
        (bulk.screened, bulk.unresolved, bulk.island_dropped),
        (7, 1, 1),
        "{:?}",
        bulk.cases
    );
    assert_eq!(bulk.monitored.len(), 4);
    assert_eq!(bulk.cases[0].branches, [1]);
    assert_eq!(bulk.cases[2].generators, [2]);
    assert_eq!(bulk.cases[3].added_generators, [3]);
    assert_eq!(bulk.cases[5].loads, [3]);
    for (c, (opened, p)) in scenarios.into_iter().enumerate() {
        let detail = screen.case_detail(&cases.cases()[c], &opts).unwrap();
        assert_eq!(detail.name, bulk.cases[c].name);
        assert_eq!(detail.status, bulk.cases[c].status);
        if c == 1 {
            assert!(detail.unresolved.is_some());
            assert!(bulk.monitored.iter().all(|r| r.post_mw[c].is_none()));
            continue;
        }
        let post = reference(&LINES, opened, p);
        let brute = screen.case_brute_force(&cases.cases()[c], &opts).unwrap();
        for flows in [&detail.flows, &brute] {
            assert_eq!(flows.len(), 4 - opened.len());
            for flow in flows {
                let e = flow.branch - 1;
                near(flow.pre_mw, base[e].unwrap());
                near(flow.post_mw, post[e].unwrap());
            }
        }
        for row in &bulk.monitored {
            let e = row.branch - 1;
            let (f, t, _) = LINES[e];
            assert_eq!(
                (row.identity.from_bus, row.identity.to_bus),
                (BUS[f], BUS[t])
            );
            near(row.pre_mw, base[e].unwrap());
            if let Some(expected) = post[e] {
                near(row.post_mw[c].unwrap(), expected);
            } else {
                assert!(row.post_mw[c].is_none_or(|mw| mw.abs() < 1e-10));
            }
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    for chunk in [1, 3, 12] {
        let parallel = screen.screen_list_parallel(&cases, &opts, chunk).unwrap();
        assert_eq!(
            serde_json::to_value(&parallel).unwrap(),
            serde_json::to_value(&bulk).unwrap()
        );
    }
}

const INTERFACE: &str = "MONITOR INTERFACE 'West transfer' RATING 72 MW
MONITOR BRANCH FROM BUS 101 TO BUS 245 CKT 1
MONITOR BRANCH FROM BUS 101 TO BUS 390 CKT 1
END
END
";

fn subsystems() -> tellegen::contingency::SubsystemSet {
    parse_sub("SUBSYSTEM 'West'\nBUS 101\nBUS 245\nEND\nSUBSYSTEM 'All'\nBUS 101\nBUS 245\nBUS 390\nBUS 585\nEND\nEND\n").unwrap().0
}

#[test]
fn named_transfer_uses_the_requested_direction_and_the_original_case_index() {
    let screen = Screener::from_network(&grid(), Basis::Setpoints).unwrap();
    let cases = list(&[
        ("unresolved", "OPEN LINE FROM BUS 245 TO BUS 777"),
        ("member", "OPEN LINE FROM BUS 101 TO BUS 245"),
        ("generator", "REMOVE MACHINE 1 FROM BUS 245"),
        ("load", "INCREASE BUS 390 LOAD BY 5 MW"),
    ]);
    let sub = subsystems();
    let (mon, diagnostics) = parse_mon(INTERFACE).unwrap();
    assert!(diagnostics.is_empty());
    for monitored in [
        screen.monitored(&mon, &sub).unwrap(),
        screen.tara_monitored(INTERFACE, &sub, None).unwrap(),
    ] {
        assert_eq!(monitored.interfaces[0].members, [(0, -1.), (2, 1.)]);
        let mut opts = options();
        opts.monitored = Some(monitored);
        let report = screen.screen_list(&cases, &opts).unwrap();
        assert_eq!(report.interfaces.len(), 1);
        let interface = &report.interfaces[0];
        near(interface.pre_mw, 70.);
        near(interface.worst_mw.unwrap(), 100.);
        assert_eq!(interface.worst_case, Some(2));
        assert_eq!(report.interface_violations.len(), 2);
        for (violation, (case, mw)) in report
            .interface_violations
            .iter()
            .zip([(2, 100.), (3, 75.)])
        {
            assert_eq!((violation.interface, violation.case), (0, case));
            near(violation.post_mw, mw);
            near(violation.post_loading.unwrap(), mw / 72.);
        }
        #[cfg(not(target_arch = "wasm32"))]
        assert_eq!(
            serde_json::to_value(&report).unwrap(),
            serde_json::to_value(screen.screen_list_parallel(&cases, &opts, 1).unwrap()).unwrap()
        );
    }
}

#[test]
fn named_switch_opens_an_individual_parallel_branch() {
    let mut net = grid();
    let mut switch = Switch::new(BusId(245), BusId(101), true);
    switch.thermal_rating = Some(12.);
    switch.extras.insert("psse_ckt".into(), json!("@1"));
    switch.extras.insert("psse_xpu".into(), json!(0.3));
    net.switches_mut().push(switch);
    let screen = Screener::from_network(&net, Basis::Setpoints).unwrap();
    let cases = list(&[
        ("parallel", "OPEN BRANCH FROM BUS 101 TO BUS 245 CKT '@1'"),
        ("parallel", "OPEN BRANCH FROM BUS 245 TO BUS 101 CKT '1 '"),
    ]);
    let mut edges = LINES.to_vec();
    edges.push((1, 0, 0.3));
    let opts = options();
    let report = screen.screen_list(&cases, &opts).unwrap();
    assert_eq!(report.screened, 2, "{:?}", report.cases);
    assert_eq!(report.cases[0].branches, [5]);
    assert_eq!(report.cases[1].branches, [1]);
    let identity = &report.monitored[4].identity;
    assert_eq!(
        (
            identity.from_bus,
            identity.to_bus,
            identity.circuit.as_str(),
            identity.switch_row
        ),
        (245, 101, "@1", Some(0))
    );
    for (case, e) in [4, 0].into_iter().enumerate() {
        let reference = reference(&edges, &[e], INJECTIONS);
        let detail = screen.outage_detail(&BranchKey::Row(e + 1), &opts).unwrap();
        for flow in detail.flows {
            near(flow.post_mw, reference[flow.branch - 1].unwrap());
            near(
                flow.post_mw,
                report.monitored[flow.branch - 1].post_mw[case].unwrap(),
            );
        }
    }
}

#[test]
fn outage_selection_and_monitor_filters_are_independent_and_resettable() {
    let mut screen = Screener::from_network(&grid(), Basis::Setpoints).unwrap();
    let mut opts = options();
    opts.rating = Rating::B;
    opts.monitor = BranchFilter::new(
        Some(KvRange {
            low: 115.,
            high: 115.,
        }),
        Some(vec![7]),
    );
    let east = BranchFilter::new(None, Some(vec![9]));
    assert_eq!(screen.restrict_outages(&east).unwrap(), 3);
    let report = screen.screen_all(&opts).unwrap();
    assert_eq!(
        report.outages.iter().map(|r| r.branch).collect::<Vec<_>>(),
        [2, 3, 4]
    );
    assert_eq!(report.monitored.len(), 1);
    let row = &report.monitored[0];
    assert_eq!(row.branch, 1);
    near(row.rate_mw.unwrap(), 66.);
    for (i, e) in [1, 2, 3].into_iter().enumerate() {
        near(
            row.post_mw[i].unwrap(),
            reference(&LINES, &[e], INJECTIONS)[0].unwrap(),
        );
    }
    assert_eq!(
        screen.restrict_outages(&BranchFilter::default()).unwrap(),
        4
    );
    let mut opts = options();
    opts.islands = IslandPolicy::Report;
    let all = screen.screen_all(&opts).unwrap();
    assert_eq!(
        (all.screened, all.splits_network, all.island_dropped),
        (3, 1, 0)
    );
    assert_eq!(all.outages[3].status, OutageStatus::SplitsNetwork);
    assert!(all.monitored.iter().all(|r| r.post_mw[3].is_none()));
    #[cfg(not(target_arch = "wasm32"))]
    assert_eq!(
        serde_json::to_value(&all).unwrap(),
        serde_json::to_value(screen.screen_all_parallel(&opts, 1).unwrap()).unwrap()
    );
}

#[test]
fn contracted_terminal_stays_visible_under_its_source_name() {
    let mut net = grid();
    net.buses_mut()
        .push(Bus::new(BusId(255), BusType::Pq, 115.));
    net.branches_mut()[0].from = BusId(255);
    net.branches_mut()
        .push(Branch::new(BusId(245), BusId(255), 0., 0.));
    let mut setup = DcSetup::default();
    setup.prepare.merge = MergeRule::Exact;
    let screen = Screener::prepared(&net, Basis::Setpoints, &setup).unwrap();
    let cases = list(&[
        ("source", "OPEN LINE FROM BUS 101 TO BUS 255"),
        ("carrier", "OPEN LINE FROM BUS 101 TO BUS 245"),
        ("internal", "OPEN LINE FROM BUS 245 TO BUS 255"),
    ]);
    let report = screen.screen_list(&cases, &options()).unwrap();
    assert_eq!(
        (report.screened, report.unresolved),
        (1, 2),
        "{:?}",
        report.cases
    );
    let first = &report.monitored[0].identity;
    assert_eq!((first.from_bus, first.to_bus), (255, 101));
    for row in &report.monitored[1..] {
        near(
            row.post_mw[0].unwrap(),
            reference(&LINES, &[0], INJECTIONS)[row.branch - 1].unwrap(),
        );
    }
    let monitor = screen
        .tara_monitored(
            "MONITOR BRANCH FROM BUS 101 TO BUS 255\nEND\n",
            &subsystems(),
            None,
        )
        .unwrap();
    assert_eq!(monitor.branches, [true, false, false, false]);
}

#[test]
fn duplicate_branch_uids_are_not_an_unambiguous_detail_key() {
    let mut net = grid();
    net.branches_mut()[1].uid = Some("line-1".into());
    let Ok(screen) = Screener::from_network(&net, Basis::Setpoints) else {
        return;
    };
    assert!(screen
        .outage_detail(&BranchKey::Uid("line-1".into()), &options())
        .is_err());
}

#[test]
fn invalid_interface_limits_are_rejected_before_screening() {
    let screen = Screener::from_network(&grid(), Basis::Setpoints).unwrap();
    for invalid in ["-3", "NaN", "inf", "1e309"] {
        let text = INTERFACE.replace("72", invalid);
        assert!(
            screen.tara_monitored(&text, &subsystems(), None).is_err(),
            "{invalid}"
        );
        if let Ok((mon, _)) = parse_mon(&text) {
            assert!(screen.monitored(&mon, &subsystems()).is_err(), "{invalid}");
        }
    }
}

#[test]
fn zero_interface_limit_is_not_unbounded() {
    let screen = Screener::from_network(&grid(), Basis::Setpoints).unwrap();
    let cases = list(&[("loss", "REMOVE MACHINE 1 FROM BUS 245")]);
    let text = INTERFACE.replace("72", "0");
    let sub = subsystems();
    let (mon, _) = parse_mon(&text).unwrap();
    for monitored in [
        screen.monitored(&mon, &sub).unwrap(),
        screen.tara_monitored(&text, &sub, None).unwrap(),
    ] {
        assert_eq!(monitored.interfaces[0].rating_mw, Some(0.));
        let mut opts = options();
        opts.monitored = Some(monitored);
        let report = screen.screen_list(&cases, &opts).unwrap();
        assert_eq!(report.interface_violations.len(), 1);
        near(report.interface_violations[0].post_mw, 100.);
        assert_eq!(report.interface_violations[0].post_loading, None);
    }
}

#[test]
fn island_cut_keeps_equipment_keys_and_original_injection_rows() {
    use tellegen::contingency::IslandChoice;
    let mut net = grid();
    for id in [11, 12] {
        net.buses_mut().push(Bus::new(
            BusId(id),
            if id == 11 { BusType::Ref } else { BusType::Pq },
            115.,
        ));
    }
    net.branches_mut()
        .insert(0, Branch::new(BusId(11), BusId(12), 0., 0.11));
    net.generators_mut().insert(0, Generator::new(BusId(11)));
    net.loads_mut().insert(0, Load::new(BusId(12), 10., 0.));
    let mut setup = DcSetup::default();
    setup.prepare.island = IslandChoice::Largest;
    let screen = Screener::prepared(&net, Basis::Setpoints, &setup).unwrap();
    let cases = list(&[
        ("line", "OPEN LINE FROM BUS 101 TO BUS 245"),
        (
            "trip",
            "REMOVE MACHINE 1 FROM BUS 245\nREMOVE LOAD FROM BUS 585\nADD MACHINE 1 TO BUS 390",
        ),
        ("outside", "CHANGE BUS 12 LOAD BY -10%"),
        ("lost", "OPEN LINE FROM BUS 11 TO BUS 12"),
        ("rebase", "CHANGE BUS 245 GENERATION BY -50%"),
    ]);
    let report = screen.screen_list(&cases, &options()).unwrap();
    assert_eq!(
        (report.screened, report.unresolved),
        (3, 2),
        "{:?}",
        report.cases
    );
    assert_eq!(report.cases[0].branches, [1]);
    assert_eq!(report.cases[1].generators, [3]);
    assert_eq!(report.cases[1].added_generators, [4]);
    assert_eq!(report.cases[1].loads, [4]);
    for (e, row) in report.monitored.iter().enumerate() {
        assert_eq!(row.uid, Some(format!("line-{}", e + 1)));
        assert_eq!(
            (row.identity.from_bus, row.identity.to_bus),
            (BUS[LINES[e].0], BUS[LINES[e].1])
        );
        if e != 0 {
            near(
                row.post_mw[0].unwrap(),
                reference(&LINES, &[0], INJECTIONS)[e].unwrap(),
            );
        }
        near(
            row.post_mw[1].unwrap(),
            reference(&LINES, &[], [73., -40., -33., 0.])[e].unwrap(),
        );
        near(
            row.post_mw[4].unwrap(),
            reference(&LINES, &[], [85., -25., -45., -15.])[e].unwrap(),
        );
        assert!(row.post_mw[2].is_none() && row.post_mw[3].is_none());
    }
    let m = "MONITOR BRANCH FROM BUS 101 TO BUS 245\nEND\n";
    let sub = subsystems();
    let (mon, _) = parse_mon(m).unwrap();
    for bound in [
        screen.tara_monitored(m, &sub, None).unwrap(),
        screen.monitored(&mon, &sub).unwrap(),
    ] {
        assert_eq!(bound.branches, [true, false, false, false]);
    }
}

#[test]
fn paging_retains_absolute_indices_and_relative_columns() {
    let cases = list(&[
        ("one", "OPEN LINE FROM BUS 101 TO BUS 245"),
        ("bad", "OPEN LINE FROM BUS 245 TO BUS 777"),
        ("loss", "REMOVE MACHINE 1 FROM BUS 245"),
        ("step", "INCREASE BUS 390 LOAD BY 5 MW"),
    ]);
    let screen = Screener::from_network(&grid(), Basis::Setpoints).unwrap();
    let mut opts = options();
    opts.monitored = Some(
        screen
            .tara_monitored(INTERFACE, &subsystems(), None)
            .unwrap(),
    );
    opts.monitored.as_mut().unwrap().branches.fill(true);
    let all = screen.screen_list(&cases, &opts).unwrap();
    let slice = screen.screen_list_range(&cases, &opts, 1, 2).unwrap();
    assert_eq!(
        (slice.start, slice.len, slice.total, slice.unresolved),
        (1, 2, 4, 1)
    );
    assert_eq!(json!(slice.cases), json!(all.cases[1..3]));
    assert_eq!(slice.interfaces[0].worst_case, Some(2));
    assert_eq!(slice.interface_violations[0].case, 2);
    assert!(!slice.monitored.is_empty());
    for (a, b) in slice.monitored.iter().zip(&all.monitored) {
        assert_eq!(a.post_mw, &b.post_mw[1..3]);
    }
    let empty = screen
        .screen_list_range(&cases, &opts, usize::MAX, usize::MAX)
        .unwrap();
    assert_eq!(
        (empty.start, empty.len, empty.total, empty.unresolved),
        (4, 0, 4, 0)
    );
    let mut seen = Vec::new();
    let report = screen
        .screen_list_with(&cases, &opts, 3, |n, total| {
            seen.push((n, total));
            true
        })
        .unwrap();
    assert_eq!(seen, [(0, 4), (3, 4), (4, 4)]);
    assert_eq!(json!(report), json!(all));
    assert!(screen.screen_all_with(&opts, 1, |n, _| n < 2).is_err());
    assert_eq!(
        json!(screen.screen_all_with(&opts, 1, |_, _| true).unwrap()),
        json!(screen.screen_all(&opts).unwrap())
    );
}

#[test]
fn invalid_options_and_stale_monitors_fail_before_indexing() {
    let screen = Screener::from_network(&grid(), Basis::Setpoints).unwrap();
    let mut opts = options();
    opts.monitored = Some(
        screen
            .tara_monitored(INTERFACE, &subsystems(), None)
            .unwrap(),
    );
    let text = serde_json::to_string(&opts).unwrap();
    let mut copy: ScreenOptions = serde_json::from_str(&text).unwrap();
    assert!(screen.screen_all(&copy).is_ok());
    let mut other = grid();
    other.branches_mut().swap(0, 1);
    let second = Screener::from_network(&other, Basis::Setpoints).unwrap();
    assert!(second.screen_all(&copy).is_err());
    copy.monitored.as_mut().unwrap().interfaces[0].members[0].0 = u32::MAX;
    copy.flow_table = Some(false);
    assert!(screen.check_flow_table(&copy, None).is_err());
    assert!(screen.outage_detail(&BranchKey::Row(1), &copy).is_err());
    assert!(screen.screen_all(&copy).is_err());
    assert!(screen.screen_all_with(&opts, 0, |_, _| true).is_err());
    opts.threshold = f64::NAN;
    assert!(screen.screen_range(&opts, 0, 1).is_err());
    opts.threshold = 1.;
    opts.block = 0;
    assert!(screen.screen_all(&opts).is_err());
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn parallel_ac_keeps_named_cases_when_there_are_no_branches() {
    use tellegen::contingency::ac::{AcScreenOptions, AcScreener};

    let bus = BusId(101);
    let buses = vec![Bus::new(bus, BusType::Ref, 230.)];
    let mut net = BalancedNetwork::in_memory("One bus", 100., buses, vec![]);
    let mut g = Generator::new(bus);
    g.pg = 45.;
    g.pmax = 100.;
    g.qmin = -50.;
    g.qmax = 50.;
    net.generators_mut().push(g);
    net.loads_mut().push(Load::new(bus, 45., 15.));
    let opts = AcScreenOptions::default();
    let ac = AcScreener::from_network(&net, Basis::Setpoints, &opts.pf).unwrap();
    let cases = list(&[
        ("drop", "REMOVE LOAD FROM BUS 101"),
        ("missing", "REMOVE LOAD FROM BUS 102"),
    ]);
    let serial = ac.screen_list(&cases, &opts).unwrap();
    assert_eq!((serial.len, serial.screened, serial.unresolved), (2, 1, 1));
    assert!(serial.lines.is_empty());
    for size in [1, 2] {
        let parallel = ac.screen_list_parallel(&cases, &opts, size).unwrap();
        assert_eq!(json!(parallel), json!(serial));
    }

    let mut net = grid();
    for g in net.generators_mut() {
        g.qmin = -200.;
        g.qmax = 200.;
    }
    let ac = AcScreener::from_network(&net, Basis::Setpoints, &opts.pf).unwrap();
    let empty = ContingencyList::new(vec![]);
    let serial = ac.screen_list(&empty, &opts).unwrap();
    assert_eq!(serial.len, 0);
    assert!(!serial.lines.is_empty());
    let parallel = ac.screen_list_parallel(&empty, &opts, 1).unwrap();
    assert_eq!(json!(parallel), json!(serial));
}

#[test]
fn ac_uses_identical_positions_and_cancellable_order() {
    use tellegen::contingency::ac::{AcScreenOptions, AcScreener, PfOptions};
    let mut net = grid();
    for g in net.generators_mut() {
        g.qmin = -200.;
        g.qmax = 200.;
    }
    let mut ac = AcScreener::from_network(&net, Basis::Setpoints, &PfOptions::default()).unwrap();
    let opts = AcScreenOptions::default();
    let cases = list(&[
        ("one", "OPEN LINE FROM BUS 101 TO BUS 245"),
        ("bad", "OPEN LINE FROM BUS 245 TO BUS 777"),
        ("loss", "REMOVE MACHINE 1 FROM BUS 245"),
    ]);
    let all = ac.screen_list(&cases, &opts).unwrap();
    let slice = ac.screen_list_range(&cases, &opts, 1, usize::MAX).unwrap();
    assert_eq!(
        (slice.start, slice.len, slice.total, slice.unresolved),
        (1, 2, 3, 1)
    );
    assert_eq!(json!(slice.cases), json!(all.cases[1..]));
    assert_eq!(
        json!(ac.screen_list_with(&cases, &opts, 1, |_, _| true).unwrap()),
        json!(all)
    );
    #[cfg(not(target_arch = "wasm32"))]
    assert_eq!(
        json!(ac.screen_list_parallel(&cases, &opts, 1).unwrap()),
        json!(all)
    );
    let err = ac
        .screen_all_with(&opts, 1, |done, _| done == 0)
        .unwrap_err();
    assert_eq!(err.code, tellegen::ErrorCode::Cancelled);
    assert_eq!(
        ac.restrict_outages(&BranchFilter::new(None, Some(vec![9])))
            .unwrap(),
        3
    );
    assert_eq!(ac.restrict_outages(&BranchFilter::default()).unwrap(), 4);
    let auto = ac.screen_all(&opts).unwrap();
    assert_eq!(
        json!(ac.screen_all_with(&opts, 1, |_, _| true).unwrap()),
        json!(auto)
    );
    let mut bad = opts;
    bad.min_voltage_change = Some(-0.1);
    assert!(ac.screen_all(&bad).is_err());
}

#[test]
fn switches_share_monitor_and_outage_identity_in_both_dialects() {
    let mut net = grid();
    let mut switch = Switch::new(BusId(245), BusId(101), true);
    switch.extras.insert("psse_ckt".into(), json!("@1"));
    switch.extras.insert("psse_xpu".into(), json!(0.3));
    net.switches_mut().push(switch);
    let screen = Screener::from_network(&net, Basis::Setpoints).unwrap();
    let sub = subsystems();
    for (selector, want) in [
        ("MONITOR BRANCHES IN SUBSYSTEM 'All'", vec![true; 5]),
        (
            "MONITOR BRANCHES IN SUBSYSTEM 'West'",
            vec![true, false, false, false, true],
        ),
    ] {
        let text=format!("{selector}\nMONITOR INTERFACE 'parallel' RATING 0 MW\nMONITOR BRANCH FROM BUS 101 TO BUS 245 CKT '@1'\nMONITOR BRANCH FROM BUS 245 TO BUS 101 CKT '1'\nEND\nEND\n");
        let (mon, _) = parse_mon(&text).unwrap();
        for monitor in [
            screen.monitored(&mon, &sub).unwrap(),
            screen.tara_monitored(&text, &sub, None).unwrap(),
        ] {
            assert_eq!(monitor.branches, want);
            assert_eq!(monitor.interfaces[0].members, [(4, -1.), (0, 1.)]);
            assert_eq!(monitor.interfaces[0].rating_mw, Some(0.));
        }
    }
    assert!(screen
        .tara_monitored("MONITOR BRANCHES IN SUBSYSTEM 'All\nEND\n", &sub, None)
        .is_err());
}

#[test]
fn a_named_trip_requires_a_surviving_or_added_balancing_machine() {
    use tellegen::contingency::ac::{AcScreenOptions, AcScreener, Slack};
    let mut net = grid();
    net.generators_mut()[2].bus = BusId(101);
    for g in net.generators_mut() {
        g.qmin = -200.;
        g.qmax = 200.;
    }
    let trip = "REMOVE MACHINE 1 FROM BUS 101";
    let cases = list(&[
        ("trip", trip),
        (
            "remote",
            &format!("{trip}\nINCREASE BUS 245 GENERATION BY 70 MW"),
        ),
        (
            "isolate",
            &format!(
                "{trip}\nOPEN LINE FROM BUS 101 TO BUS 245\nOPEN LINE FROM BUS 101 TO BUS 390"
            ),
        ),
        ("replace", &format!("{trip}\nADD MACHINE 2 TO BUS 101")),
    ]);
    for online in [false, true] {
        net.generators_mut()[2].in_service = online;
        let expected = if online { 0 } else { 3 };
        let dc = Screener::from_network(&net, Basis::Setpoints).unwrap();
        let opts = options();
        let bulk = dc.screen_list(&cases, &opts).unwrap();
        assert_eq!(bulk.unresolved, expected, "{:?}", bulk.cases);
        assert_eq!(bulk.cases[3].status, Some(OutageStatus::Screened));
        for (i, case) in cases.cases().iter().take(expected).enumerate() {
            let detail = dc.case_detail(case, &opts).unwrap();
            assert_eq!(detail.status, None);
            assert!(detail.unresolved.unwrap().contains("reference_bus:"));
            assert!(dc.case_brute_force(case, &opts).is_err());
            assert_eq!(bulk.cases[i].generators, [1]);
            assert!(bulk.monitored.iter().all(|row| row.post_mw[i].is_none()));
        }
        for slack in [Slack::Single, Slack::Distributed] {
            let mut opts = AcScreenOptions::default();
            opts.pf.slack = slack;
            let ac = AcScreener::from_network(&net, Basis::Setpoints, &opts.pf).unwrap();
            let report = ac.screen_list(&cases, &opts).unwrap();
            assert_eq!(report.unresolved, expected, "{:?}", report.cases);
            assert_eq!(
                report.cases[3].result.as_ref().unwrap().status,
                OutageStatus::Screened
            );
            for case in cases.cases().iter().take(expected) {
                assert!(ac.case_detail(case, &opts).is_err());
                assert!(ac.case_brute_force(case, &opts).is_err());
            }
        }
    }
}
