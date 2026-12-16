use super::*;
use crate::contingency::ac::newton::{self, AcState, AcWorkspace};
use crate::contingency::ac::screen::{AcCase, Kernel, Scratch};
use crate::contingency::ac::system::AcSystem;
use crate::contingency::ac::tests::{near, radial};
use crate::contingency::ac::ControlCap;
use crate::contingency::list::{CaseHead, ResolvedCase};
use crate::contingency::monitor::{Monitored, MonitoredInterface};
use crate::contingency::report::enumerate_ac;

fn run(model: &AcModel, opts: &AcScreenOptions) -> (AcSolution, AcChunk) {
    let sys = AcSystem::new(model, &[]).unwrap();
    let mut state = AcState::initial(model, &sys, &model.dc.gen_pg, &opts.pf);
    let outcome = newton::solve(
        &sys,
        model,
        &mut state,
        &mut AcWorkspace::new(&sys),
        &opts.pf,
    );
    let base = AcSolution::from_state(&sys, model, &state, outcome);
    assert_eq!(base.status, PfStatus::Converged);
    let kernel = Kernel {
        model,
        sys: &sys,
        set: &enumerate_ac(&model.dc),
        base: &state,
        factor: None,
    };
    let mut chunk = AcChunk::empty(model.dc.m, 1);
    chunk.len = 1;
    kernel.screen(
        0,
        &AcCase::default(),
        opts,
        &mut Scratch::new(&kernel),
        &mut chunk,
    );
    (base, chunk)
}

#[test]
fn zero_limits_keep_physical_readings_and_comments() {
    let mut net = radial();
    net.branches_mut()[0].r = 0.02;
    let mut model = AcModel::from_network(&net).unwrap();
    model.branches.rate[Rating::A.index()][0] = f64::INFINITY;
    model.branches.rate[Rating::B.index()][0] = 0.;
    let opts = AcScreenOptions {
        line_loading: Loading::Current,
        monitored: Some(Monitored {
            branches: vec![true],
            branch_comments: vec![Some("corridor".into())],
            base_bands: vec![None, Some((0.999, 1.1))],
            bus_comments: vec![None, Some("local load".into())],
            interfaces: vec![MonitoredInterface {
                name: "reverse".into(),
                rating_mw: Some(0.),
                members: vec![(0, -1.5)],
            }],
            ..Monitored::default()
        }),
        ..AcScreenOptions::default()
    };
    let (base, chunk) = run(&model, &opts);
    let report = AcScreenReport::from_chunk(&model, &base, &chunk, &opts);
    let text = serde_json::to_string(&report).unwrap();
    let report: AcScreenReport = serde_json::from_str(&text).unwrap();
    assert_eq!(report.screened, 1);
    assert_eq!(report.monitored, 1);
    let line = &report.lines[0];
    assert_eq!(line.base_rate_mva, None);
    assert_eq!(line.rate_mva, 0.);
    assert_eq!(line.pre_loading, None);
    assert_eq!(line.worst_loading, None);
    assert_eq!(line.worst_outage, None);
    let post = &report.violations[0];
    assert_eq!(post.comment.as_deref(), Some("corridor"));
    assert_eq!(post.loading_kind, Loading::Current);
    assert!(post.measured_mva > post.post_mw && post.post_mw > 45.);
    assert_eq!(post.post_loading, None);
    assert_eq!(report.outages[0].result.worst_loading, None);
    assert_eq!(report.outages[0].result.worst_line, None);
    assert_eq!(
        report.base_voltage_violations[0].comment.as_deref(),
        Some("local load")
    );
    let interface = &report.interfaces[0];
    near(interface.pre_mw, 150. * base.s_to[0].0);
    near(interface.worst_mw.unwrap(), interface.pre_mw);
    assert_eq!(interface.worst_loading, None);
    assert_eq!(interface.pre_loading, None);
    assert_eq!(report.interface_violations[0].post_loading, None);
    assert_eq!(
        report.interface_violations[0].outage,
        model.dc.branch_ids[0]
    );
}

#[test]
fn rank_uses_independent_base_and_emergency_denominators() {
    let mut model = AcModel::from_network(&radial()).unwrap();
    model.branches.rate[Rating::A.index()][0] = 1.;
    model.branches.rate[Rating::B.index()][0] = 0.25;
    let opts = AcScreenOptions::default();
    let (base, chunk) = run(&model, &opts);
    let report = AcScreenReport::from_chunk(&model, &base, &chunk, &opts);
    let row = &report.lines[0];
    let pre = row.pre_loading.unwrap();
    near(pre, row.pre_mva / 100.);
    near(row.worst_loading.unwrap(), 4. * pre);
    assert_eq!(row.worst_outage, Some(model.dc.branch_ids[0]));
    near(report.violations[0].post_loading.unwrap(), 4. * pre);
    assert_eq!(row.worst_loading, report.outages[0].result.worst_loading);
    model.dc.sw[0] = 0.;
    assert!(!opts.monitors_branch(&model, 0));
    assert_eq!(monitored(&model.dc, Rating::A), 0);
}

#[test]
fn settled_requires_a_converged_solve_and_uncapped_controls() {
    let model = AcModel::from_network(&radial()).unwrap();
    let opts = AcScreenOptions::default();
    let (mut base, mut chunk) = run(&model, &opts);
    assert!(chunk_result(&model, &chunk, 0).controls_settled);
    chunk.unsettled[0].frozen = true;
    base.unsettled.push(ControlCap::Shares);
    let report = AcScreenReport::from_chunk(&model, &base, &chunk, &opts);
    assert!(!report.base.controls_settled);
    assert_eq!(report.unsettled, 1);
    assert_eq!(report.outages[0].result.unsettled, [ControlCap::Frozen]);
    assert!(!report.outages[0].result.controls_settled);
    chunk.unsettled[0] = Default::default();
    chunk.mismatch[0] = f64::INFINITY;
    for status in [
        OutageStatus::NotConverged,
        OutageStatus::Prefiltered,
        OutageStatus::SplitsNetwork,
        OutageStatus::SystemLoss,
    ] {
        chunk.status[0] = status;
        let row = chunk_result(&model, &chunk, 0);
        assert!(!row.controls_settled);
        assert_eq!(row.max_mismatch_mva, None);
        assert_eq!(row.vmin, None);
        assert_eq!(row.worst_line, None);
    }
}

#[test]
fn named_rows_retain_unresolved_prefiltered_and_solved_positions() {
    let model = AcModel::from_network(&radial()).unwrap();
    let opts = AcScreenOptions::default();
    let (base, mut chunk) = run(&model, &opts);
    chunk.outage[0] = 1;
    chunk.push_prefiltered(2);
    chunk.len = 3;
    chunk.total = 3;
    let list = ResolvedList {
        heads: ["missing", "served", "estimated"]
            .into_iter()
            .map(|name| CaseHead {
                name: name.into(),
                kind: ContingencyKind::Load,
                elements: 1,
            })
            .collect(),
        cases: vec![
            ResolvedCase {
                unresolved: Some("No matching load".into()),
                ..ResolvedCase::default()
            },
            ResolvedCase {
                load_rows: vec![0],
                load_sources: vec![0],
                ..ResolvedCase::default()
            },
            ResolvedCase::default(),
        ],
        ..ResolvedList::default()
    };
    let report = AcListReport::from_chunk(&model, &base, &chunk, &list, &opts);
    let encoded = serde_json::to_vec(&report).unwrap();
    let restored: AcListReport = serde_json::from_slice(&encoded).unwrap();
    assert_eq!(restored.unresolved, 1);
    assert_eq!(restored.prefiltered, 1);
    assert_eq!(restored.screened, 1);
    assert!(restored.cases[0].result.is_none());
    assert_eq!(restored.cases[1].loads, [1]);
    let skipped = restored.cases[2].result.as_ref().unwrap();
    assert_eq!(skipped.status, OutageStatus::Prefiltered);
    assert!(!skipped.controls_settled);
    assert_eq!(skipped.max_mismatch_mva, None);
    assert_eq!(skipped.worst_loading, None);
}

#[test]
fn the_prefilter_keeps_dc_violations_without_a_finite_loading() {
    use crate::contingency::{ac::AcScreener, Basis, ContingencyList};
    let mut net = radial();
    let third = net.branches()[0].clone();
    net.branches_mut().extend([third.clone(), third]);
    let mut model = AcModel::from_network(&net).unwrap();
    model.branches.rate[1] = vec![1e-310, 4., 4.];
    let options = AcScreenOptions {
        prefilter: Some(0.5),
        ..Default::default()
    };
    let study = AcScreener::new(model, Basis::Setpoints, &options.pf).unwrap();

    // With line 1 open, the surviving lines each carry 22.5 MW on a 400 MVA limit.
    // Otherwise the same 22.5 MW on line 1 exceeds its rating by more than f64::MAX.
    let sweep = study.screen_all(&options).unwrap();
    assert_eq!((sweep.screened, sweep.prefiltered), (2, 1));
    assert_eq!(sweep.violations.len(), 2);
    assert!(sweep
        .violations
        .iter()
        .all(|v| v.line == 1 && v.post_loading.is_none()));

    let cases = ContingencyList::parse_con(
        "CONTINGENCY 'one'\nOPEN LINE FROM BUS 77 TO BUS 42 CKT 1\nEND\nCONTINGENCY 'two'\nOPEN LINE FROM BUS 77 TO BUS 42 CKT 2\nEND\nEND\n"
    ).unwrap();
    let list = study.screen_list(&cases, &options).unwrap();
    assert_eq!((list.screened, list.prefiltered), (1, 1));
    let slice = study.screen_list_range(&cases, &options, 1, 1).unwrap();
    assert_eq!(slice.screened, 1);
    assert_eq!(slice.violations[0].line, 1);
    assert!(slice.violations[0].post_loading.is_none());
}
