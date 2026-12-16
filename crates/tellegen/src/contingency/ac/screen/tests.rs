use super::*;
use crate::contingency::ac::tests::{near, radial};
use crate::contingency::monitor::MonitoredInterface;
use crate::contingency::report::enumerate_ac;
use powerio::{Branch, BusId, Generator, Shunt};

fn check(model: &AcModel, f: impl FnOnce(&Kernel<'_>)) {
    let opts = PfOptions::default();
    let sys = AcSystem::new(model, &[]).unwrap();
    let set = enumerate_ac(&model.dc);
    let mut base = AcState::initial(model, &sys, &model.dc.gen_pg, &opts);
    let result = newton::solve(&sys, model, &mut base, &mut AcWorkspace::new(&sys), &opts);
    assert_eq!(result.status, PfStatus::Converged);
    f(&Kernel {
        model,
        sys: &sys,
        set: &set,
        base: &base,
        factor: None,
    });
}

#[test]
fn terminal_selection_preserves_losses_and_zero_limits() {
    let mut net = radial();
    net.branches_mut()[0].r = 0.03;
    let mut model = AcModel::from_network(&net).unwrap();
    model.branches.rate[Rating::B.index()][0] = 0.;
    let reverse = MonitoredInterface {
        name: "Receiving bus".into(),
        rating_mw: Some(0.),
        members: vec![(0, -2.)],
    };
    let forward = MonitoredInterface {
        name: "Sending bus".into(),
        rating_mw: None,
        members: vec![(0, 3.)],
    };
    let opts = AcScreenOptions {
        monitored: Some(Monitored {
            branches: vec![true],
            interfaces: vec![reverse, forward],
            ..Monitored::default()
        }),
        min_flow_change: Some(FlowChange {
            mva: 100.,
            of_rating: 1.,
        }),
        ..AcScreenOptions::default()
    };
    check(&model, |kernel| {
        let mut out = AcChunk::empty(1, 1);
        let mut scratch = Scratch::new(kernel);
        kernel.screen(7, &AcCase::default(), &opts, &mut scratch, &mut out);
        assert_eq!(out.status, [OutageStatus::Screened]);
        assert_eq!(out.worst_line, [u32::MAX]);
        assert_eq!(out.violations.len(), 1);
        let v = out.violations[0];
        assert_eq!(v.post_loading, None);
        assert!(v.measured_pu > v.post_pu && v.post_pu > 0.45);
        near(out.interface_worst_pu[1], 3. * v.post_pu);
        assert_eq!(out.interface_violations.len(), 1);
        assert_eq!(out.interface_violations[0].post_loading, None);
        assert!((out.interface_violations[0].post_pu + 0.90).abs() < 1e-6);
        near(
            out.interface_worst_pu[0],
            interface_flow(&model, &scratch.state, &[(0, -2.)]),
        );
        assert!((out.interface_worst_pu[0] + 2. * v.post_pu).abs() > 0.001);
    });
    model.branches.rate[Rating::B.index()][0] = f64::INFINITY;
    assert!(!opts.monitors_branch(&model, 0));
    assert!(!exceeds(1e-9, 0., 1., 100.));
    assert!(exceeds(1e-7, 0., 1., 100.));
}

#[test]
fn island_demand_respects_returned_machines_and_zip_at_solved_voltage() {
    let mut net = radial();
    let mut standby = Generator::new(BusId(42));
    standby.in_service = false;
    standby.pg = 7.;
    standby.qg = 1.;
    standby.pmax = 10.;
    standby.qmin = -3.;
    standby.qmax = 3.;
    net.generators_mut().push(standby);
    let model = AcModel::from_network(&net).unwrap();
    check(&model, |kernel| {
        let case = AcCase {
            branches: &[0],
            added: &[1],
            bus_changes: &[(1, 0.02, -0.01)],
            zip_changes: &[(1, [0.01, 0.04], [-0.01, 0.02])],
            ..AcCase::default()
        };
        let v = kernel.base.vm[1];
        let mut scratch = Scratch::new(kernel);
        let mut out = AcChunk::empty(1, 2);
        let opts = AcScreenOptions::default();
        kernel.screen(0, &case, &opts, &mut scratch, &mut out);
        assert_eq!(out.status, [OutageStatus::IslandDropped]);
        assert_eq!(out.island_ids, [vec![1]]);
        near(out.island_p[0], 0.45 + v * (0.01 + 0.04 * v) - 0.02 - 0.07);
        near(out.island_q[0], 0.15 + v * (-0.01 + 0.02 * v) + 0.01 - 0.01);
        assert!(!scratch.state.gen_on[1]);
        assert_eq!(scratch.state.aux[1].physical_rows(), (false, false));
        let report = AcScreenOptions {
            islands: IslandPolicy::Report,
            ..opts
        };
        kernel.screen(1, &case, &report, &mut scratch, &mut out);
        assert_eq!(out.status[1], OutageStatus::SplitsNetwork);
        assert!(out.mismatch[1].is_nan());
    });
}

#[test]
fn continuation_rebuilds_shared_slots_without_replaying_edits() {
    let mut net = radial();
    net.branches_mut()
        .push(Branch::new(BusId(77), BusId(42), 0., 0.3));
    net.shunts_mut().push(Shunt::new(BusId(42), 1., 2.));
    let model = AcModel::from_network(&net).unwrap();
    check(&model, |kernel| {
        let case = AcCase {
            branches: &[0],
            shunt_rows: &[0],
            bus_changes: &[(1, 0.03, 0.02)],
            zip_changes: &[(1, [0.02, 0.01], [0., 0.01])],
            ..AcCase::default()
        };
        let mut scratch = Scratch::new(kernel);
        let opts = AcScreenOptions::default();
        let mut out = AcChunk::empty(2, 2);
        kernel.screen(0, &case, &opts, &mut scratch, &mut out);
        assert_eq!(out.status[0], OutageStatus::Screened);
        let mut endpoint = scratch.state.clone();
        endpoint.closed.fill(true);
        endpoint.b.fill(0.);
        endpoint.g.fill(1.);
        kernel.screen_from(1, &case, &opts, &mut scratch, &mut out, Some(&endpoint));
        assert_eq!(out.status[1], OutageStatus::Screened);
        near(scratch.state.vm[1], endpoint.vm[1]);
        near(scratch.state.p_change[1], 0.03);
        near(scratch.state.q_zip_change[1][1], 0.01);
        near(scratch.state.gs[1], 0.);
        near(scratch.state.bs[1], 0.);
        assert_eq!(scratch.state.closed, [false, true]);
        near(
            scratch.state.b[kernel.sys.ybus.branch[0][1] as usize],
            1. / 0.3,
        );
        assert_eq!(kernel.base.closed, [true, true]);
        kernel.screen(2, &AcCase::default(), &opts, &mut scratch, &mut out);
        near(scratch.state.vm[1], kernel.base.vm[1]);
    });
}

#[test]
fn rated_terminals_and_loading_units_are_independent() {
    let mut model = AcModel::from_network(&radial()).unwrap();
    let opts = AcScreenOptions {
        line_loading: Loading::Current,
        transformer_loading: Loading::Power,
        ..AcScreenOptions::default()
    };
    let flows = ((0.3, 0.4), (-0.4, 0.3));
    near(opts.measured(&model, 0, flows, (1., 0.8)), 0.625);
    model.branches.transformer[0] = true;
    near(opts.measured(&model, 0, flows, (1., 0.8)), 0.5);
    model.n_source_buses = 1;
    near(
        opts.measured(&model, 0, ((0.3, 0.4), (1., 1.)), (1., 0.8)),
        0.5,
    );
    assert_eq!(stars_cut_off(&model, &[true, true]), 1);
}

#[test]
fn skipped_and_invalid_rows_remain_distinct_through_json() {
    let model = AcModel::from_network(&radial()).unwrap();
    check(&model, |kernel| {
        let opts = AcScreenOptions::default();
        let mut first = AcChunk::empty(1, 2);
        first.push_prefiltered(0);
        first.len = 1;
        let mut second = AcChunk::empty(1, 2);
        second.start = 1;
        second.len = 1;
        let mut endpoint = kernel.base.clone();
        endpoint.vm[1] = -1.;
        kernel.screen_from(
            1,
            &AcCase::default(),
            &opts,
            &mut Scratch::new(kernel),
            &mut second,
            Some(&endpoint),
        );
        let both = AcChunk::concat(vec![second, first]);
        let data = serde_json::to_string(&both).unwrap();
        let restored: AcChunk = serde_json::from_str(&data).unwrap();
        assert_eq!(
            restored.status,
            [OutageStatus::Prefiltered, OutageStatus::NotConverged]
        );
        assert_eq!(restored.count(OutageStatus::Prefiltered), 1);
        assert_eq!(restored.count(OutageStatus::NotConverged), 1);
        assert_eq!(restored.count_unsettled(), 0);
        assert!(restored.mismatch[0].is_nan());
        assert!(restored.vmin.iter().all(|v| v.is_nan()));
        assert!(restored.violations.is_empty());
    });
}

#[test]
fn case_voltage_exclusions_follow_all_detail_paths() {
    use crate::contingency::{ac::AcScreener, tara};
    let mut net = radial();
    net.branches_mut()
        .push(Branch::new(BusId(77), BusId(42), 0., 0.2));
    let mut opts = AcScreenOptions::default();
    let s = AcScreener::from_network(&net, Default::default(), &opts.pf).unwrap();
    opts.monitored = Some(Monitored {
        bands: vec![Some((0.9, 1.1)); 2],
        case_buses: vec![("cut".into(), 1)],
        ..Default::default()
    });
    let list = tara::read_con("CONTINGENCY 'cut'\nOPEN LINE FROM BUS 77 TO BUS 42 CKT 1\nEND\nEND")
        .unwrap();
    let case = &list.cases()[0];
    let bulk = s.screen_list(&list, &opts).unwrap();
    let expected = bulk.cases[0].result.as_ref().unwrap().vmin_bus;
    assert_eq!(expected, Some(77));
    let path = s.continuation(case, &opts, &Default::default()).unwrap();
    for detail in [
        s.case_detail(case, &opts).unwrap(),
        s.case_brute_force(case, &opts).unwrap(),
        path.detail.unwrap(),
    ] {
        assert_eq!(detail.result.vmin_bus, expected);
        assert_eq!(detail.voltages.len(), 2);
    }
}
