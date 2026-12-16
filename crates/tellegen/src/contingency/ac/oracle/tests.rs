use super::*;
use crate::contingency::ac::screen::{AcChunk, Kernel, Scratch};
use crate::contingency::ac::tests::radial;
use crate::contingency::ac::{Adjust, Controls, PfOptions, TapControl, TapTarget};
use crate::contingency::basis::Basis;
use crate::contingency::engine::BranchKey;
use powerio::{Branch, BranchCharging, Bus, BusId, BusType, Generator, Load, Shunt};

fn near(x: f64, y: f64) {
    assert!((x - y).abs() < 2e-5, "{x} != {y}");
}

fn compare(fast: &AcContingencyDetail, full: &AcContingencyDetail) {
    let a = &fast.result;
    let b = &full.result;
    assert_eq!(a.status, b.status);
    assert_eq!(a.controls_settled, b.controls_settled);
    assert_eq!(a.unsettled, b.unsettled);
    assert_eq!(a.island_bus_ids, b.island_bus_ids);
    assert_eq!(a.island_star_buses, b.island_star_buses);
    assert_eq!(a.worst_line, b.worst_line);
    for (x, y) in [
        (a.vmin, b.vmin),
        (a.vmax, b.vmax),
        (a.island_mw, b.island_mw),
        (a.island_mvar, b.island_mvar),
        (a.worst_loading, b.worst_loading),
    ] {
        match (x, y) {
            (Some(l), Some(r)) => near(l, r),
            _ => assert_eq!(x, y),
        }
    }
    assert_eq!(fast.voltages.len(), full.voltages.len());
    for (x, y) in fast.voltages.iter().zip(&full.voltages) {
        assert_eq!(x.bus, y.bus);
        near(x.vm, y.vm);
        near(x.va_deg, y.va_deg);
    }
    assert_eq!(fast.flows.len(), full.flows.len());
    for (x, y) in fast.flows.iter().zip(&full.flows) {
        assert_eq!(x.branch, y.branch);
        for (l, r) in [
            (x.p_from_mw, y.p_from_mw),
            (x.q_from_mvar, y.q_from_mvar),
            (x.p_to_mw, y.p_to_mw),
            (x.q_to_mvar, y.q_to_mvar),
        ] {
            near(l, r);
        }
    }
}

#[test]
fn tap_change_and_asymmetric_charging_match_terminal_equations() {
    let mut net = radial();
    let t = &mut net.branches_mut()[0];
    t.r = 0.02;
    t.tap = 1.01;
    t.shift = 2.1;
    t.rate_b = 40.;
    t.charging = Some(BranchCharging::new(0.004, 0.01, 0.002, 0.028));
    net.branches_mut()
        .push(Branch::new(BusId(77), BusId(42), 0.02, 0.20));
    for source in [&net, &net.to_normalized().unwrap()] {
        let mut model = AcModel::from_network(source).unwrap();
        model.tap_controls.push(TapControl {
            branch: 0,
            target: TapTarget::Voltage {
                bus: 1,
                low: 0.985,
                high: 0.997,
                rises: false,
            },
            min: 0.9,
            max: 1.1,
            step: 0.01,
        });
        let opts = AcScreenOptions {
            pf: PfOptions {
                controls: Controls {
                    taps: Adjust::Enabled,
                    ..Controls::default()
                },
                tolerance: 1e-10,
                ..PfOptions::default()
            },
            ..AcScreenOptions::default()
        };
        let engine = AcScreener::new(model, Basis::Setpoints, &opts.pf).unwrap();
        let key = BranchKey::Row(2);
        let fast = engine.outage_detail(&key, &opts).unwrap();
        let full = engine.outage_brute_force(&key, &opts).unwrap();
        compare(&fast, &full);
        assert_eq!(full.result.status, OutageStatus::Screened);
        assert!(full.result.controls_settled);
        let change = full.moves.iter().find(|m| m.kind == "tap").unwrap();
        assert!(change.to < change.from);
        let (f, t) = (&full.voltages[0], &full.voltages[1]);
        let (u, v) = (f.vm / change.to, t.vm);
        let (sin, cos) = (f.va_deg - t.va_deg - 2.1).to_radians().sin_cos();
        let (g, b) = (0.02 / 0.0404, -0.2 / 0.0404);
        let row = &full.flows[0];
        near(
            row.p_from_mw,
            100. * ((g + 0.004) * u * u - u * v * (g * cos + b * sin)),
        );
        near(
            row.q_from_mvar,
            100. * (-(b + 0.01) * u * u - u * v * (g * sin - b * cos)),
        );
        near(
            row.p_to_mw,
            100. * ((g + 0.002) * v * v - u * v * (g * cos - b * sin)),
        );
        near(
            row.q_to_mvar,
            100. * (-(b + 0.028) * v * v + u * v * (g * sin + b * cos)),
        );
        near(row.p_to_mw, -45.);
        near(row.q_to_mvar, -15.);
        assert!((0.985..=0.997).contains(&v));
        assert!(row.loading.unwrap() > 1.);
    }
}

#[test]
fn disconnected_demand_excludes_the_preexisting_isolated_bus() {
    let mut net = radial();
    net.buses_mut().push(Bus::new(BusId(61), BusType::Pq, 230.));
    net.buses_mut()
        .push(Bus::new(BusId(82), BusType::Isolated, 230.));
    net.branches_mut()
        .push(Branch::new(BusId(42), BusId(61), 0.015, 0.14));
    net.loads_mut().push(Load::new(BusId(61), 13., 4.));
    let opts = AcScreenOptions::default();
    let engine = AcScreener::new(
        AcModel::from_network(&net).unwrap(),
        Basis::Setpoints,
        &opts.pf,
    )
    .unwrap();
    let key = BranchKey::Row(2);
    let full = engine.outage_brute_force(&key, &opts).unwrap();
    compare(&engine.outage_detail(&key, &opts).unwrap(), &full);
    assert_eq!(full.result.status, OutageStatus::IslandDropped);
    assert_eq!(full.result.island_bus_ids, [61]);
    near(full.result.island_mw.unwrap(), 13.);
    near(full.result.island_mvar.unwrap(), 4.);
    assert_eq!(full.voltages.len(), 2);
    near(full.flows[0].p_to_mw, -45.);
    near(full.flows[0].q_to_mvar, -15.);
    let report = AcScreenOptions {
        islands: IslandPolicy::Report,
        ..opts.clone()
    };
    let split = engine.outage_brute_force(&key, &report).unwrap();
    assert_eq!(split.result.status, OutageStatus::SplitsNetwork);
    assert!(!split.result.controls_settled);
    let lost = engine
        .outage_brute_force(&BranchKey::Row(1), &opts)
        .unwrap();
    assert_eq!(lost.result.status, OutageStatus::SystemLoss);
    assert_eq!(lost.result.island_bus_ids, [42, 61]);
    near(lost.result.island_mw.unwrap(), 58.);
    near(lost.result.island_mvar.unwrap(), 19.);
    assert!(!lost.result.controls_settled);
    assert!(lost.flows.is_empty() && lost.voltages.is_empty());
}

#[test]
fn mixed_return_and_zip_curve_close_at_actual_voltage() {
    let mut net = radial();
    for (p, q, on) in [(13., 3., true), (9., 1., false)] {
        let mut machine = Generator::new(BusId(42));
        machine.pg = p;
        machine.pmax = 40.;
        machine.qg = q;
        machine.qmin = q;
        machine.qmax = q;
        machine.in_service = on;
        net.generators_mut().push(machine);
    }
    net.shunts_mut().push(Shunt::new(BusId(42), 2., 3.));
    let opts = AcScreenOptions::default();
    let engine = AcScreener::new(
        AcModel::from_network(&net).unwrap(),
        Basis::Dispatch(vec![(1, 40.), (2, 9.)]),
        &opts.pf,
    )
    .unwrap();
    let case = AcCase {
        generators: &[1],
        added: &[2],
        shunt_rows: &[0],
        bus_changes: &[(1, 0.01, 0.02)],
        zip_changes: &[(1, [0.04, 0.03], [0.01, 0.04])],
        ..AcCase::default()
    };
    let row = brute_force(&engine, &case, &opts).unwrap();
    assert_eq!(row.result.status, OutageStatus::Screened);
    let (model, sys, set, base) = engine.parts();
    let kernel = Kernel {
        model,
        sys,
        set,
        base,
        factor: None,
    };
    let mut scratch = Scratch::new(&kernel);
    let mut out = AcChunk::empty(1, 1);
    kernel.screen(0, &case, &opts, &mut scratch, &mut out);
    let (flows, _) = detail_rows(model, &scratch.state, &opts);
    let v = row.voltages[1].vm;
    near(v, scratch.state.vm[1]);
    for f in [&flows[0], &row.flows[0]] {
        near(f.p_to_mw, 9. + 1. - 45. - 4. * v - 3. * v * v);
        near(f.q_to_mvar, 1. + 2. - 15. - v - 4. * v * v);
    }
    assert_eq!(base.gen_on, [true, true, false]);
    near(base.gen_p[1], 0.09);
}

#[test]
fn a_two_leg_outage_disconnects_only_the_star_point() {
    use powerio::{Impedance, Transformer3W, Winding};
    for open in 0..3 {
        let mut net = radial();
        net.buses_mut().push(Bus::new(BusId(13), BusType::Pq, 230.));
        net.branches_mut()
            .push(Branch::new(BusId(77), BusId(13), 0.01, 0.15));
        net.loads_mut().push(Load::new(BusId(13), 5., 2.));
        let mut t = Transformer3W::new(
            [77, 42, 13].map(|id| Winding::new(BusId(id))),
            [0.1, 0.13, 0.12].map(|x| Impedance::new(0.01, x, 100.)),
        );
        t.set_winding_in_service(std::array::from_fn(|i| i != open));
        t.mag_g = 0.001;
        t.mag_b = -0.006;
        net.transformers_3w_mut().push(t);
        let model = AcModel::from_network(&net).unwrap();
        let winding = model.dc.transformer_3w_windings[0][0] as usize;
        let key = BranchKey::Row(model.dc.branch_ids[winding]);
        let opts = AcScreenOptions::default();
        let engine = AcScreener::new(model, Basis::Setpoints, &opts.pf).unwrap();
        let fast = engine.outage_detail(&key, &opts).unwrap();
        let full = engine.outage_brute_force(&key, &opts).unwrap();
        compare(&fast, &full);
        assert_eq!(full.result.status, OutageStatus::Screened);
        assert_eq!(full.result.island_star_buses, Some(1));
        assert_eq!(full.result.island_buses, None);
        assert_eq!(full.flows.len(), 2);
        near(full.flows[0].p_to_mw, -45.);
        near(full.flows[1].p_to_mw, -5.);
    }
}

#[test]
fn an_initially_open_parallel_branch_cannot_reenergize_an_island() {
    let mut net = radial();
    net.branches_mut()
        .push(Branch::new(BusId(77), BusId(42), 0., 0.25));
    let mut dc = crate::contingency::DcModel::from_network(&net).unwrap();
    dc.sw[0] = 0.;
    let model = AcModel::from_dc(dc.n_source_buses, dc).unwrap();
    let opts = AcScreenOptions::default();
    let engine = AcScreener::new(model, Basis::Setpoints, &opts.pf).unwrap();
    let key = BranchKey::Row(2);
    let full = engine.outage_brute_force(&key, &opts).unwrap();
    compare(&engine.outage_detail(&key, &opts).unwrap(), &full);
    assert_eq!(full.result.status, OutageStatus::IslandDropped);
    assert_eq!(full.result.island_bus_ids, [42]);
    assert!(full.flows.is_empty());
    assert_eq!(full.voltages.len(), 1);
}

#[test]
fn tripping_a_continuous_bank_removes_its_solved_susceptance() {
    use powerio::network::{ShuntBlock, SwitchedShuntControl, SwitchedShuntMode};
    let mut net = radial();
    let mut bank = Shunt::new(BusId(42), 0., 2.);
    bank.control = Some(SwitchedShuntControl::new(
        SwitchedShuntMode::Continuous,
        1.,
        1.,
        vec![ShuntBlock::new(5, 5.)],
    ));
    net.shunts_mut().push(bank);
    let opts = AcScreenOptions {
        pf: PfOptions {
            controls: Controls {
                switched_shunts: Adjust::Enabled,
                ..Default::default()
            },
            ..Default::default()
        },
        ..Default::default()
    };
    for source in [&net, &net.to_normalized().unwrap()] {
        let engine = AcScreener::new(
            AcModel::from_network(source).unwrap(),
            Basis::Setpoints,
            &opts.pf,
        )
        .unwrap();
        let (model, sys, set, base) = engine.parts();
        assert!(base.shunt_b[0] > 0.15);
        near(base.vm[1], 1.);
        let case = AcCase {
            shunt_rows: &[0],
            ..AcCase::default()
        };
        let row = brute_force(&engine, &case, &opts).unwrap();
        let kernel = Kernel {
            model,
            sys,
            set,
            base,
            factor: None,
        };
        let mut scratch = Scratch::new(&kernel);
        kernel.screen(0, &case, &opts, &mut scratch, &mut AcChunk::empty(1, 1));
        let (flows, _) = detail_rows(model, &scratch.state, &opts);
        near(scratch.state.vm[1], row.voltages[1].vm);
        assert!(row.voltages[1].vm < 0.98);
        near(row.flows[0].q_to_mvar, -15.);
        near(flows[0].q_to_mvar, -15.);
        near(scratch.state.bs[1], 0.);
    }
}

#[test]
fn a_failed_iteration_budget_never_returns_a_clean_detail() {
    let mut net = radial();
    net.branches_mut()
        .push(Branch::new(BusId(77), BusId(42), 0., 0.25));
    let mut opts = AcScreenOptions::default();
    let engine = AcScreener::new(
        AcModel::from_network(&net).unwrap(),
        Basis::Setpoints,
        &opts.pf,
    )
    .unwrap();
    opts.pf.max_iterations = 0;
    let key = BranchKey::Row(2);
    let full = engine.outage_brute_force(&key, &opts).unwrap();
    compare(&engine.outage_detail(&key, &opts).unwrap(), &full);
    assert_eq!(full.result.status, OutageStatus::NotConverged);
    assert!(full.result.max_mismatch_mva.unwrap() > 0.);
    assert!(!full.result.controls_settled);
    assert!(full.flows.is_empty() && full.voltages.is_empty());
}
