use super::*;
use tellegen::contingency::{tara, MergeRule, Prepare};

fn bind(net: BalancedNetwork, con: &str, mon: &str, rating: Rating) -> Batch {
    Batch::bind(pf(net), &[], con, SUB, mon, rating).unwrap()
}

fn net() -> BalancedNetwork {
    read("case9.m", CASE).into_value()
}

fn delivered(rows: &[Row]) -> Vec<Row> {
    serde_json::from_slice(&serde_json::to_vec(rows).unwrap()).unwrap()
}

#[test]
fn equal_flow_and_topology_do_not_establish_dispatch() {
    let a = run(90., 85.);
    let b = run(107., 85.);
    assert_eq!(a.options.monitored, b.options.monitored);
    let mut left = delivered(&a.all().1);
    let mut right = delivered(&b.all().1);
    let (Outcome::Measured(x), Outcome::Measured(y)) = (&left[1].outcome, &right[1].outcome) else {
        panic!()
    };
    near(*x, 15.);
    near(*y, 15.);
    std::mem::swap(&mut left[1], &mut right[1]);
    assert_eq!(a.input.collect(&left), Err("foreign input"));
    assert_eq!(b.input.collect(&right), Err("foreign input"));

    // Correct metadata cannot authenticate a numerical result.
    let mut copied = a.all().1;
    copied[0].outcome = right[0].outcome.clone();
    let Some(Outcome::Measured(wrong)) = a.input.collect(&copied).unwrap()[0] else {
        panic!()
    };
    let (fresh, _, _) = replay(&opened(&a, 0), &a.input.monitor);
    assert!((wrong - fresh).abs() > 16.);
    copied[3].outcome = Outcome::Measured(0.);
    assert_eq!(a.input.collect(&copied), Err("inconsistent outcome"));
}

#[test]
fn resume_and_reassemble_ranges_without_losing_siblings() {
    let batch = run(90., 85.);
    let first = delivered(&batch.range(0, 1).unwrap().1);
    let partial = batch.input.collect(&first).unwrap();
    assert_eq!(partial.len(), 4);
    assert_eq!(partial[1..], [None, None, None]);
    let mut stopped = first.clone();
    stopped.extend(batch.interrupted(1..4, None));
    assert_eq!(
        batch.input.collect(&stopped).unwrap()[1],
        Some(Outcome::Skipped)
    );

    let zero = run(90., 100.);
    let Outcome::Measured(mw) = zero.range(1, 1).unwrap().1[0].outcome else {
        panic!()
    };
    near(mw, 0.);

    let mut bad = batch.options.clone();
    bad.block = 0;
    let failure = batch
        .screen
        .screen_list_range(&batch.list, &bad, 1, 1)
        .unwrap_err();
    assert!(failure.message.contains("block size"));
    let mut received = first.clone();
    received.extend(batch.interrupted(1..2, Some(&failure.message)));
    received.extend(batch.range(2, 2).unwrap().1);
    let coverage = batch.input.collect(&delivered(&received)).unwrap();
    assert!(matches!(
        coverage.as_slice(),
        [
            Some(Outcome::Measured(_)),
            Some(Outcome::InvocationError(_)),
            Some(Outcome::Split),
            Some(Outcome::Unresolved(_))
        ]
    ));
    for outcome in [
        Outcome::Failed(OutageStatus::NotConverged),
        Outcome::Missing,
        Outcome::Measured(0.),
    ] {
        received[1].outcome = outcome.clone();
        assert_eq!(
            batch.input.collect(&delivered(&received)).unwrap()[1],
            Some(outcome)
        );
    }
    let mut resumed = first;
    resumed.extend(batch.range(1, 3).unwrap().1);
    resumed.reverse();
    assert_eq!(
        batch.input.collect(&delivered(&resumed)),
        batch.input.collect(&delivered(&batch.all().1))
    );
    resumed.extend(batch.range(1, 1).unwrap().1);
    assert_eq!(batch.input.collect(&resumed), Err("overlapping positions"));
}

#[test]
fn rate_columns_are_independent_of_the_mw_threshold() {
    for rating in [Rating::A, Rating::B] {
        let mut source = net();
        source.branches_mut()[2].rate_b = 10.;
        let batch = bind(source, CON, MON, rating);
        let (page, rows) = batch.range(1, 3).unwrap();
        assert_eq!((page.start, page.len, page.total), (1, 3, 4));
        assert_eq!(rows[0].position, 1);
        assert_eq!(page.lines[0].worst_case, Some(1));
        let m = &page.monitored[0];
        near(m.pre_loading.unwrap(), m.pre_mw.abs() / 150.);
        near(m.post_mw[0].unwrap(), 15.);
        if rating == Rating::A {
            near(m.post_loading(0).unwrap(), 0.1);
            assert!(page.violations.is_empty());
        } else {
            near(m.post_loading(0).unwrap(), 1.5);
            assert_eq!(page.violations.len(), 1);
            assert_eq!(page.violations[0].case, 1);
            assert_eq!(page.violations[0].line, m.branch);
        }
    }
    for rate in [0., f64::INFINITY] {
        let mut source = net();
        source.branches_mut()[2].rate_a = rate;
        let (report, rows) = bind(source, CON, MON, Rating::A).all();
        assert!(matches!(rows[0].outcome, Outcome::Measured(_)));
        let m = &report.monitored[0];
        assert_eq!(m.rate_mw, rate.is_finite().then_some(rate));
        assert!(m.post_loading(0).is_none());
        assert_eq!(report.violations.len(), if rate == 0. { 2 } else { 0 });
    }
}

#[test]
fn reordered_and_parallel_circuits_keep_source_identity_and_direction() {
    let original = run(90., 85.);
    let mut source = original.base.network().clone();
    source.branches_mut().reverse();
    let reordered = bind(source.clone(), CON, MON, Rating::A);
    assert_eq!(reordered.input.bindings, original.input.bindings);
    assert_eq!(reordered.input.monitor, original.input.monitor);
    assert_eq!(
        original.input.collect(&reordered.all().1),
        Err("foreign input")
    );
    let Outcome::Measured(mw) = reordered.all().1[0].outcome else {
        panic!()
    };
    near(mw, -90.);
    verify(&reordered, 0, mw);

    let row = source
        .branches()
        .iter()
        .position(|b| b.from == BusId(4) && b.to == BusId(5))
        .unwrap();
    source.branches_mut()[row]
        .extras
        .insert("id".into(), "X".into());
    let changed = bind(source.clone(), CON, MON, Rating::A);
    assert_eq!(
        changed.input.bindings[0],
        Binding::Unresolved("no_such_branch".into())
    );
    let named = CON.replacen("CKT 1", "CKT X", 1);
    let mut parallel = source
        .branches()
        .iter()
        .find(|b| b.from == BusId(5))
        .unwrap()
        .clone();
    std::mem::swap(&mut parallel.from, &mut parallel.to);
    parallel.uid = Some("reverse".into());
    parallel.extras.insert("id".into(), "B".into());
    source.branches_mut().push(parallel);
    let reversed = bind(source, &named, &MON.replace("CKT 1", "CKT B"), Rating::A);
    let (report, rows) = reversed.all();
    assert_eq!(reversed.input.monitor.local_id(), "reverse");
    near(report.monitored[0].post_mw[0].unwrap(), 45.);
    let Outcome::Measured(signed) = rows[0].outcome else {
        panic!()
    };
    near(signed, -45.);
    verify(&reversed, 0, signed);
}

#[test]
fn empty_rule_open_line_monitor_trip_and_compound_action() {
    let rule = "SINGLE BRANCH IN SUBSYSTEM 'pair'\nEND\n";
    let single = bind(net(), rule, MON, Rating::A);
    let native = single.screen.expand(
        &ContingencyList::from_set(single.input.selections.clone())
            .with_subsystems(single.input.subsystems.clone()),
    );
    assert_eq!(native.set, single.input.expanded);
    assert_eq!(single.all().0.cases[0].branches, [2]);

    let mut source = net();
    source.branches_mut()[1].in_service = false;
    let empty = bind(source.clone(), rule, MON, Rating::A);
    assert_eq!(empty.input.selections.automatic.len(), 1);
    assert!(empty
        .input
        .diagnostics
        .to_string()
        .contains("holds 0 in service"));
    assert!(empty.all().1.is_empty());
    let already = bind(source, CON, MON, Rating::A);
    let (page, rows) = already.all();
    assert!(page.cases[0].branches.is_empty());
    assert_eq!(rows[0].outcome, Outcome::AlreadyOpen);
    let actions = "CONTINGENCY 'watched'
OPEN LINE FROM BUS 5 TO BUS 6
END
CONTINGENCY 'both'
OPEN LINE FROM BUS 4 TO BUS 5
REMOVE LOAD FROM BUS 7
END
END
";
    let both = bind(net(), actions, MON, Rating::A);
    let (_, rows) = both.all();
    assert_eq!(rows[0].outcome, Outcome::MonitorOutaged);
    assert!(matches!(rows[1].outcome, Outcome::Unsupported(_)));
    let missing = Batch::bind(
        pf(net()),
        &[],
        CON,
        SUB,
        &MON.replace("CKT 1", "CKT ZZ"),
        Rating::A,
    );
    assert!(missing.err().unwrap().contains("ZZ"));
}

#[test]
fn strict_instances_refuse_changes_of_model() {
    use powerio::{AcBusSpecification, AcPfInstance, DiagnosticCode, DiagnosticSeverity};
    let ac = AcPfInstance::from_network(net()).unwrap();
    let mut specs = ac.specifications().to_vec();
    specs[4] = AcBusSpecification::Pq { p: -91., q: -30. };
    let mismatch = AcPfInstance::new(ac.network().clone(), specs)
        .unwrap()
        .to_dc_pf()
        .0;
    let mut split = net();
    split.branches_mut()[0].in_service = false;
    let mut storage = net();
    storage.storage_mut().push(powerio::Storage::new(BusId(2)));
    let mut svc = net();
    svc.static_var_compensators_mut()
        .push(powerio_tx::StaticVarCompensator::new(BusId(2), -0.01, 0.01));
    for (base, reason) in [
        (
            mismatch,
            "bus specifications differ from the network setpoints",
        ),
        (pf(split), "select one energized AC island"),
        (
            pf(storage),
            "DC contingency studies do not model active storage",
        ),
        (
            pf(svc),
            "project active compensators before building a DC instance",
        ),
    ] {
        let e = DcModel::from_instance(&base).unwrap_err();
        assert!(e.message.contains(reason), "{e:?}");
        println!("{:?} {}", e.code, e.message);
    }
    let diagnostic = |severity| {
        Diagnostic::new(
            DiagnosticCode::new("READ.TEST.FINDING").unwrap(),
            severity,
            "from the reader",
        )
    };
    let study =
        |severity| Batch::bind(pf(net()), &[diagnostic(severity)], CON, SUB, MON, Rating::A);
    assert!(study(DiagnosticSeverity::Warning)
        .unwrap()
        .input
        .diagnostics
        .to_string()
        .contains("from the reader"));
    assert!(study(DiagnosticSeverity::Error).is_err());
}

#[test]
fn merged_branches_and_star_windings_have_no_ordinary_row() {
    let mut merged = net();
    merged.branches_mut()[1].r = 0.;
    merged.branches_mut()[1].x = 0.;
    let mut options = Prepare::default();
    options.merge = MergeRule::Exact;
    let model = DcModel::prepared(&merged, &options).unwrap();
    assert_eq!(model.carrier(4), model.carrier(5));
    assert!(model.uncarried_branches().iter().any(|(row, _)| *row == 1));
    assert!(!model.branch_source_rows.contains(&Some(1)));
    let mut source = net();
    source
        .transformers_3w_mut()
        .push(powerio::Transformer3W::new(
            [4, 5, 6].map(|b| powerio::Winding::new(BusId(b))),
            [powerio::Impedance::new(0., 0.1, 100.); 3],
        ));
    let model = DcModel::from_instance(&pf(source)).unwrap();
    let e = model.winding_index(0, 1).unwrap() as usize;
    assert_eq!(branch_id(&model, e), None);
    assert_eq!(model.branch_identity(e).winding, Some(2));
    let text = "CONTINGENCY 'leg'\nOPEN WND 2 FROM BUS 4 TO BUS 5 TO BUS 6 CKT 1\nEND\nEND\n";
    let parsed = ContingencySet::parse(text).unwrap();
    let resolved = parsed.set.resolve_with(&model.equipment_index());
    assert_eq!(
        resolved.cases[0].unresolved[0].reason.name(),
        "unrecognized"
    );
    let list = tara::read_con(text).unwrap();
    let screen = Screener::new(model, Basis::Setpoints).unwrap();
    let native = screen
        .screen_list(&list, &ScreenOptions::default())
        .unwrap();
    assert_eq!(native.cases[0].branches, [screen.model().branch_ids[e]]);
}
