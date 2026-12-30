//! Run each mode in its own process so peak RSS includes setup for that mode.
use super::*;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::Instant;

#[test]
#[ignore = "large fixture, run with --release and TELLEGEN_SCREEN_MODE=native or adapter"]
fn europe3809() {
    let mode = std::env::var("TELLEGEN_SCREEN_MODE").unwrap_or_else(|_| "adapter".into());
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../apps/web/static/examples/europe3809.m"
    );
    let source = read("europe3809.m", &std::fs::read(path).unwrap());
    let base = pf(source.value().clone());
    let con = "SINGLE BRANCH IN SUBSYSTEM 'grid'\nEND\n";
    let mut sub = String::from("SUBSYSTEM 'grid'\n");
    for b in base.network().buses() {
        sub.push_str(&format!("BUS {}\n", b.id.0));
    }
    sub.push_str("END\nEND\n");
    let mon = "MONITOR BRANCH FROM BUS 1 TO BUS 2 CKT 1\nEND\n";
    let setup = Instant::now();
    let native;
    let adapter;
    let (screen, list, options) = match mode.as_str() {
        "native" => {
            let screen =
                Screener::new(DcModel::from_instance(&base).unwrap(), Basis::Setpoints).unwrap();
            let subsystems = SubsystemSet::parse(&sub).unwrap().set;
            let list = screen.expand(
                &ContingencyList::parse_con(con)
                    .unwrap()
                    .with_subsystems(subsystems.clone()),
            );
            let mut options = ScreenOptions::default();
            options.monitored = Some(
                screen
                    .monitored(&MonitoredSet::parse(mon).unwrap().set, &subsystems)
                    .unwrap(),
            );
            options.islands = IslandPolicy::Report;
            options.flow_table = Some(true);
            native = (screen, list, options);
            adapter = None;
            (&native.0, &native.1, &native.2)
        }
        "adapter" => {
            adapter = Some(
                Batch::bind(
                    base.clone(),
                    source.diagnostics(),
                    con,
                    &sub,
                    mon,
                    Rating::A,
                )
                .unwrap(),
            );
            let batch = adapter.as_ref().unwrap();
            (&batch.screen, &batch.list, &batch.options)
        }
        _ => panic!("unknown mode"),
    };
    let total = list.cases().len();
    let setup_ms = setup.elapsed().as_secs_f64() * 1e3;
    println!(
        "mode={mode} setup_ms={setup_ms:.3} buses={} branches={} requests={total} block={} {:?}",
        screen.model().n,
        screen.model().m,
        options.block,
        screen.factor_stats()
    );
    assert_eq!(
        total,
        base.network()
            .branches()
            .iter()
            .filter(|b| b.in_service)
            .count()
    );
    let mut previous = None;
    for pass in 0..6 {
        let start = Instant::now();
        let (mut measured, mut split, mut outaged, mut sum) = (0, 0, 0, 0.);
        let mut signature = DefaultHasher::new();
        let mut record = |position: usize, observation: &Outcome| {
            position.hash(&mut signature);
            std::mem::discriminant(observation).hash(&mut signature);
            match observation {
                Outcome::Split => split += 1,
                Outcome::MonitorOutaged => outaged += 1,
                Outcome::Measured(mw) => {
                    measured += 1;
                    sum += mw;
                    mw.to_bits().hash(&mut signature);
                }
                other => panic!("{other:?}"),
            }
        };
        for offset in (0..total).step_by(512) {
            if let Some(batch) = &adapter {
                let (_, rows) = batch.range(offset, 512).unwrap();
                for row in rows {
                    record(row.position, &row.outcome);
                }
            } else {
                let page = screen
                    .screen_list_range(list, options, offset, 512)
                    .unwrap();
                assert_eq!(page.monitored.len(), 1);
                let column = &page.monitored[0];
                for (local, case) in page.cases.iter().enumerate() {
                    let result = match case.status.unwrap() {
                        OutageStatus::SplitsNetwork => Outcome::Split,
                        OutageStatus::Screened if case.branches.contains(&column.branch) => {
                            Outcome::MonitorOutaged
                        }
                        OutageStatus::Screened => Outcome::Measured(column.post_mw[local].unwrap()),
                        other => panic!("{other:?}"),
                    };
                    record(page.start + local, &result);
                }
            }
        }
        let signature = signature.finish();
        let ms = start.elapsed().as_secs_f64() * 1e3;
        assert_eq!(total, measured + split + outaged);
        if let Some(last) = previous.replace((measured, split, outaged, sum, signature)) {
            assert_eq!(last, (measured, split, outaged, sum, signature));
        }
        println!("pass={pass} elapsed_ms={ms:.3} measured={measured} split={split} outaged={outaged} sum_mw={sum:.9} signature={signature:016x}");
    }
    assert_eq!(base.network().branches(), source.value().branches());
    assert_eq!(base.network().generators(), source.value().generators());
    assert_eq!(base.network().loads(), source.value().loads());
}
