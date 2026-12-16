//! Exact two-terminal and symmetric star checks for regulator moves, retries and outages.
use super::*;
use crate::contingency::{
    ac::{
        newton::{Adjust, PfOptions, PfStatus, Slack},
        power_flow,
        tests::{near, radial},
        AcContingencyDetail, AcResult, AcScreenOptions, AcScreener, CpfOptions, CpfStop,
        TapControl,
    },
    engine::BranchKey,
    report::{IslandPolicy, OutageStatus},
    Basis, ContingencyList,
};
use powerio::{
    network::{
        ImpedanceCorrection, ImpedanceCorrectionPoint as Pt, ImpedanceCorrectionVariable as Axis,
        ShuntBlock, SwitchedShuntControl, SwitchedShuntMode,
    },
    BalancedNetwork, Branch, Bus, BusId, BusType, Generator, Impedance, Load, Shunt, Transformer3W,
    TransformerControl, TransformerControlMode, Winding,
};
const A: BusId = BusId(77);
const B: BusId = BusId(42);
const OTHER: BusId = BusId(83);

fn settings() -> PfOptions {
    PfOptions {
        tolerance: 1e-11,
        start: Start::Case,
        ..Default::default()
    }
}

fn radial_v(x: f64, b: f64, tap: f64) -> f64 {
    let (p, q) = (0.45_f64, 0.15_f64);
    let y = 1. - x * b;
    let k = 1. / (tap * tap) - 2. * x * y * q;
    ((k + (k * k - 4. * y * y * x * x * (p * p + q * q)).sqrt()) / (2. * y * y)).sqrt()
}

fn machinery(m: &AcModel) -> (AcSystem, AcState, AcWorkspace) {
    let sys = AcSystem::new(m, &[]).unwrap();
    let s = AcState::initial(m, &sys, &m.dc.gen_pg, &settings());
    let w = AcWorkspace::new(&sys);
    (sys, s, w)
}

fn controlled(
    n: &mut BalancedNetwork,
    bus: BusId,
    low: f64,
    high: f64,
    num: u32,
    mvar: f64,
    continuous: bool,
) {
    let mut sh = Shunt::new(bus, 0., 0.);
    sh.control = Some(SwitchedShuntControl::new(
        if continuous {
            SwitchedShuntMode::Continuous
        } else {
            SwitchedShuntMode::Discrete
        },
        high,
        low,
        vec![ShuntBlock::new(num, mvar)],
    ));
    n.shunts_mut().push(sh);
}

#[test]
fn reference_excess_preserves_both_reference_equations() {
    let mut n = radial();
    n.generators_mut()[0].qmax = 1.;
    let m = AcModel::from_network(&n).unwrap();
    let s = power_flow(&m, &Basis::Setpoints, &settings()).unwrap();
    assert_eq!(s.status, PfStatus::Converged);
    assert_eq!(s.q_limit, [QLimit::Free; 2]);
    near(s.va[0], 0.);
    near(s.vm[0], 1.);
    let v = radial_v(0.2, 0., 1.);
    near(s.vm[1], v);
    near(s.qg[0], 0.15 + 0.2 * (0.45 * 0.45 + 0.15 * 0.15) / (v * v));
    assert!(s.qg[0] > 0.01);
}

#[test]
fn a_spent_release_budget_needs_settlement_and_a_pin_never_releases() {
    let mut n = radial();
    n.buses_mut()[1].kind = BusType::Pv;
    let mut g = Generator::new(B);
    g.pmax = 50.;
    g.qmin = -4.;
    g.qmax = 4.;
    n.generators_mut().push(g);
    let m = AcModel::from_network(&n).unwrap();
    let (sys, mut s, _) = machinery(&m);
    let mut check = LimitCheck {
        switching: Switching::All,
        tol: 1e-11,
        settling: false,
        machines: true,
    };
    for _ in 0..MAX_FLIPS {
        s.vm[1] = 1.;
        assert_eq!(
            enforce_q_limits(&sys, &m, &mut s, &[(0., 0.); 2], &check),
            1
        );
        near(s.qg[1], 0.04);
        s.vm[1] = 1.003;
        assert_eq!(
            enforce_q_limits(&sys, &m, &mut s, &[(0., 0.); 2], &check),
            1
        );
        assert_eq!(s.limit[1], QLimit::Free);
    }
    assert_eq!(s.flips[1], MAX_FLIPS);
    for direction in [-1., 1.] {
        s.vm[1] = 1.;
        let supply = [(0., 0.), (0., 0.2 * direction - 0.15)];
        assert_eq!(enforce_q_limits(&sys, &m, &mut s, &supply, &check), 1);
        near(s.qg[1], direction * 0.04);
        s.vm[1] = 1. + direction * 0.003;
        assert_eq!(enforce_q_limits(&sys, &m, &mut s, &supply, &check), 0);
        check.settling = true;
        let mut pinned = s.clone();
        pinned.flips[1] = PINNED;
        assert_eq!(enforce_q_limits(&sys, &m, &mut pinned, &supply, &check), 0);
        assert_eq!(enforce_q_limits(&sys, &m, &mut s, &supply, &check), 1);
        assert_eq!(s.limit[1], QLimit::Free);
        check.settling = false;
    }
}

fn proposed_shift(parallel: bool, low: f64, high: f64, scale: f64) -> Option<f64> {
    let mut n = radial();
    if parallel {
        n.branches_mut().push(Branch::new(A, B, 0., 0.2));
    }
    n.loads_mut().clear();
    n.generators_mut()[0].pg = 0.;
    let mut m = AcModel::from_network(&n).unwrap();
    m.tap_controls.push(TapControl {
        branch: 0,
        target: TapTarget::Flow { low, high },
        min: -0.6,
        max: 0.6,
        step: 0.,
    });
    let (sys, mut s, mut w) = machinery(&m);
    let ds = DeviceSet::new(
        &m,
        &Controls {
            phase_shifters: Adjust::Enabled,
            ..Default::default()
        },
    );
    newton::injections(&sys, &s, &s.va, &s.vm, &mut w.s);
    let plan = plan_devices(&sys, &m, &mut s, &mut w, &ds, scale);
    if plan.devices().is_empty() {
        return None;
    }
    apply_plan(&sys, &m, &mut s, &plan);
    Some(s.shift[0])
}

#[test]
fn phase_mw_deadband_and_travel_use_the_controlled_line() {
    // At flat no-load voltage the parallel paths carry equal and opposite
    // incremental powers. The slope of a single x=.2 path is -2.5 pu/rad.
    assert_eq!(proposed_shift(true, 0.005, 0.05, 1.), None);
    let x = 0.005_f64.next_up();
    near(proposed_shift(true, x, 0.05, 1.).unwrap(), -x / 2.5);
    assert_eq!(proposed_shift(true, 0.006, 7., 1.), None);
    near(proposed_shift(true, 0.008, 7., 1.).unwrap(), -0.008 / 2.5);
    for scale in [1., 0.5] {
        near(proposed_shift(true, 0.8, 1., scale).unwrap(), -0.1 * scale);
        near(proposed_shift(true, -1., -0.8, scale).unwrap(), 0.1 * scale);
    }
    // With one path the bus angle alone absorbs the shift.
    assert_eq!(proposed_shift(false, 0.8, 1., 1.), None);
}

fn singular() -> AcModel {
    let mut n = radial();
    n.generators_mut()[0].pg = 40.;
    let mut g = Generator::new(A);
    g.pmax = 20.;
    g.qmin = -10.;
    g.qmax = 10.;
    n.generators_mut().push(g);
    let t = &mut n.branches_mut()[0];
    t.tap = 0.875;
    t.set_impedance_correction(Some(ImpedanceCorrection::new(
        5,
        Axis::Ratio,
        vec![Pt::new(0.75, 2., 0.), Pt::new(1.25, -2., 0.)],
    )));
    let mut m = AcModel::from_network(&n).unwrap();
    m.tap_controls.push(TapControl {
        branch: 0,
        target: TapTarget::Voltage {
            bus: 1,
            low: 0.96,
            high: 0.98,
            rises: false,
        },
        min: 0.875,
        max: 1.125,
        step: 0.125,
    });
    m
}

#[test]
fn a_zero_interpolated_impedance_cannot_be_an_operating_point() {
    let m = singular();
    let (sys, mut s, mut w) = machinery(&m);
    near(s.tap[0], 0.875);
    apply_move(&sys, &m, &mut s, 0, 1.);
    let r = newton::solve(&sys, &m, &mut s, &mut w, &settings());
    assert_eq!(r.status, PfStatus::Diverged);
}

#[test]
fn rejection_retains_the_last_live_admittance_even_under_redispatch() {
    let m = singular();
    for slack in [Slack::Single, Slack::Distributed] {
        let mut p = settings();
        p.slack = slack;
        p.controls.taps = Adjust::Enabled;
        let (sys, mut s, mut w) = machinery(&m);
        let old = s.b.clone();
        let r = newton::solve(&sys, &m, &mut s, &mut w, &p);
        assert_eq!(r.status, PfStatus::Converged);
        assert!(r.unsettled.frozen, "{r:?} {:?}", s.reversals);
        assert_eq!(s.b, old);
        assert_eq!(s.reversals, [u8::MAX]);
        near(s.tap[0], 0.875);
        near(s.vm[1], radial_v(0.2, 0., 0.875));
        if slack == Slack::Distributed {
            near(s.pickup, 0.05);
            near(s.gen_p[0], 0.44);
            near(s.gen_p[1], 0.01);
        }
    }
}

// On a line with unit sending voltage, q - b V² is supplied through x.
// Differentiate that balance along the curve of fixed real power.
fn db_dv(v: f64, b: f64) -> f64 {
    let x = 0.2;
    (2. * (1. - x * b) * v - v / (v * v - 0.09 * 0.09).sqrt()) / (x * v * v)
}

#[test]
fn a_rejected_continuous_correction_restarts_from_the_half_step() {
    let mut n = radial();
    controlled(&mut n, B, 1.015, 1.025, 4, 30., true);
    let m = AcModel::from_network(&n).unwrap();
    let mut p = settings();
    p.max_iterations = 3;
    p.controls.switched_shunts = Adjust::Enabled;
    let ds = DeviceSet::new(&m, &p.controls);
    let (sys, mut initial, mut work) = machinery(&m);
    let base = radial_v(0.2, 0., 1.);
    initial.vm[1] = base;
    initial.va[1] = -(0.09 / base).asin();
    let b = (1.015 - base) * db_dv(base, 0.);
    for (scale, expect) in [(1., PfStatus::IterationLimit), (0.5, PfStatus::Converged)] {
        let mut s = initial.clone();
        newton::injections(&sys, &s, &s.va, &s.vm, &mut work.s);
        let plan = plan_devices(&sys, &m, &mut s, &mut work, &ds, scale);
        apply_plan(&sys, &m, &mut s, &plan);
        near(s.shunt_b[0], scale * b);
        let mut locked = p.clone();
        locked.controls.switched_shunts = Adjust::Locked;
        let r = newton::solve(&sys, &m, &mut s, &mut work, &locked);
        assert_eq!(r.status, expect);
        assert_eq!(r.iterations, 3);
    }
    let half = radial_v(0.2, b / 2., 1.);
    let end = b / 2. + (1.015 - half) * db_dv(half, b / 2.);
    let r = newton::solve(&sys, &m, &mut initial, &mut work, &p);
    assert_eq!(r.status, PfStatus::Converged);
    assert_eq!(r.iterations, 9);
    assert!(r.unsettled.caps().is_empty());
    near(initial.shunt_b[0], end);
    near(initial.vm[1], radial_v(0.2, end, 1.));
}

fn twins() -> BalancedNetwork {
    let mut n = radial();
    n.buses_mut().push(Bus::new(OTHER, BusType::Pq, 230.));
    n.branches_mut().push(Branch::new(A, OTHER, 0., 0.2));
    n.loads_mut().push(Load::new(OTHER, 45., 15.));
    n.generators_mut()[0].pg = 70.;
    n
}

fn overshoot_target() -> (f64, f64) {
    let base = radial_v(0.2, 0., 1.);
    let predicted = base + 0.4 / db_dv(base, 0.);
    let actual = radial_v(0.2, 0.4, 1.);
    let midpoint = (predicted + actual + 2. * base) / 4.;
    assert!(predicted - midpoint < midpoint - base && actual - midpoint > midpoint - base);
    (base, midpoint)
}

#[test]
fn rejected_banks_exhaust_retries_without_using_device_rounds() {
    let mut net = radial();
    let g = &mut net.generators_mut()[0];
    g.pg = 13. * 45.;
    g.pmax = 1000.;
    g.qmin = -1000.;
    g.qmax = 1000.;

    // Each predicted move improves the voltage error, but its exact
    // two-bus solution overshoots. Every attempted group must be undone.
    let (base, midpoint) = overshoot_target();
    for i in 0..13 {
        let bus = BusId(B.0 + i);
        if bus != B {
            net.buses_mut().push(Bus::new(bus, BusType::Pq, 230.));
            net.branches_mut().push(Branch::new(A, bus, 0., 0.2));
            net.loads_mut().push(Load::new(bus, 45., 15.));
        }
        controlled(
            &mut net,
            bus,
            midpoint - 0.0001,
            midpoint + 0.0001,
            1,
            40.,
            false,
        );
    }

    let model = AcModel::from_network(&net).unwrap();
    let mut pf = settings();
    pf.controls.switched_shunts = Adjust::Enabled;
    let (sys, mut state, mut work) = machinery(&model);
    let outcome = newton::solve(&sys, &model, &mut state, &mut work, &pf);
    assert_eq!(outcome.status, PfStatus::Converged);
    assert!(outcome.unsettled.devices);
    for &v in &state.vm[1..] {
        near(v, base);
    }
    assert!(state.shunt_b.iter().all(|&b| b == 0.));
    let err = AcScreener::new(model, Basis::Setpoints, &pf).err().unwrap();
    assert_eq!(err.code, crate::ErrorCode::NotConverged);
    assert!(err.message.contains("retry limit"), "{}", err.message);
    assert!(!err.message.contains("round cap"));
}

#[test]
fn one_overshooting_bank_rests_and_the_other_moves_under_redispatch() {
    let (base, midpoint) = overshoot_target();
    for reverse in [false, true] {
        let mut n = twins();
        controlled(
            &mut n,
            B,
            midpoint - 0.0001,
            midpoint + 0.0001,
            1,
            40.,
            false,
        );
        controlled(&mut n, OTHER, 0.98, 0.994, 1, 10., false);
        if reverse {
            n.shunts_mut().reverse();
        }
        let m = AcModel::from_network(&n).unwrap();
        for slack in [Slack::Single, Slack::Distributed] {
            let mut p = settings();
            p.slack = slack;
            p.controls.switched_shunts = Adjust::Enabled;
            let (sys, mut s, mut w) = machinery(&m);
            let r = newton::solve(&sys, &m, &mut s, &mut w, &p);
            assert_eq!(r.status, PfStatus::Converged);
            assert!(r.unsettled.caps().is_empty(), "{r:?}");
            let stopped = m.switched_shunts.iter().position(|d| d.bus == 1).unwrap();
            near(s.shunt_b[stopped], 0.);
            near(s.shunt_b[1 - stopped], 0.1);
            near(s.vm[1], base);
            near(s.vm[2], radial_v(0.2, 0.1, 1.));
            assert!(s.rest[stopped] < 0.);
            assert!(s.reversals.iter().all(|&x| x == 0));
            if slack == Slack::Distributed {
                near(s.pickup, 20. / 50.);
                near(s.gen_p[0], 0.90);
            }
        }
    }
}

#[test]
fn opening_a_zero_flow_tie_rechecks_the_resting_remote_bank() {
    let mut n = twins();
    for x in [0.01, 0.6] {
        n.branches_mut().push(Branch::new(B, OTHER, 0., x));
    }
    let v = radial_v(0.2, 0., 1.);
    controlled(&mut n, OTHER, v + 0.014, v + 0.019, 1, 40., false);
    n.shunts_mut()[0].control.as_mut().unwrap().control_bus = Some(B);
    let mut o = AcScreenOptions {
        pf: settings(),
        ..Default::default()
    };
    o.pf.controls.switched_shunts = Adjust::Enabled;
    let s = AcScreener::from_network(&n, Basis::Setpoints, &o.pf).unwrap();
    near(s.base().shunt_b[0], 0.);
    near(s.base().vm[1], v);
    near(s.base().vm[2], v);
    near(s.base().s_from[2].0, 0.);
    near(s.base().s_from[2].1, 0.);
    let list = ContingencyList::parse_con(
        "CONTINGENCY 'weaker'\nOPEN LINE FROM BUS 42 TO BUS 83 CKT 1\nEND\nEND\n",
    )
    .unwrap();
    let case = &list.cases()[0];
    for r in [
        s.case_detail(case, &o).unwrap(),
        s.case_brute_force(case, &o).unwrap(),
    ] {
        assert!(r.result.controls_settled);
        assert_eq!(r.moves.len(), 1, "{r:?}");
        assert_eq!(r.moves[0].watched, Some(B.0));
        near(r.moves[0].to, 40.);
        let at = |k: usize| (r.voltages[k].vm, r.voltages[k].va_deg.to_radians());
        for (i, j, b) in [(1, 2, 0.), (2, 1, 0.4)] {
            let (u, a) = at(i);
            let (mut p, mut q) = (0.45, 0.15 - b * u * u);
            for (k, x) in [(0, 0.2), (j, 0.6)] {
                let (v, d) = at(k);
                p += u * v * (a - d).sin() / x;
                q += (u * u - u * v * (a - d).cos()) / x;
            }
            near(p, 0.);
            near(q, 0.);
        }
    }
}

#[test]
fn high_threshold_closure_includes_each_projected_terminal_once() {
    use crate::contingency::{Hvdc, Prepare};
    use serde_json::json;
    let buses: Vec<_> = (1..=7)
        .map(|n| {
            json!([
                n * 11,
                format!("U{n}"),
                115,
                if n == 1 { 3 } else { 1 },
                1,
                0
            ])
        })
        .collect();
    let lines: Vec<_> = (2..=7)
        .map(|n| json!([11, n * 11, "1", 0., 0.18, 1]))
        .collect();
    let raw = json!({"network":{
        "caseid":{"fields":["rev","sbase","basfrq"],"data":[35,100,60]},
        "bus":{"fields":["ibus","name","baskv","ide","vm","va"],"data":buses},
        "generator":{"fields":["ibus","machid","pg","qg","qt","qb","vs","ireg","mbase","stat","pt","pb"],"data":[[11,"A",4,0,40,-40,1,0,100,1,150,0]]},
        "acline":{"fields":["ibus","jbus","ckt","rpu","xpu","stat"],"data":lines},
        "vscdc":{"fields":["name","mdc","rdc","ibus1","type1","mode1","dcset1","acset1","aloss1","ibus2","type2","mode2","dcset2","acset2","aloss2","smax2","maxq2","minq2","vsreg2","rmpct2"],"data":[["pair",1,0,22,2,2,-14,1,0,33,1,2,180,1,0,34,30,-30,0,100]]}
    }});
    let module = powerio::parse(
        powerio::Source::from_memory("terminals.rawx", serde_json::to_vec(&raw).unwrap()).unwrap(),
    )
    .unwrap();
    let module = crate::ir::balanced_module(module).unwrap();
    let mut n = module.value().clone();
    let mut link = powerio::Hvdc::new(BusId(44), BusId(55));
    link.pf = 9.;
    link.pt = 9.;
    n.hvdc_mut().push(link);
    for id in [66, 77, 33] {
        let mut svc = powerio_tx::StaticVarCompensator::new(BusId(id), -0.02, 0.02);
        svc.voltage_setpoint_kv = 115.;
        svc.regulating = true;
        svc.in_service = id != 77;
        n.static_var_compensators_mut().push(svc);
    }
    for source in [&n, &n.to_normalized().unwrap()] {
        for hvdc in [Hvdc::Inject, Hvdc::Ignore] {
            for stated_outputs in [false, true] {
                let prep = Prepare {
                    hvdc,
                    stated_outputs,
                    ..Default::default()
                };
                let mut m = AcModel::prepared(source, &prep).unwrap();
                let devices = m.closure(&Basis::Setpoints, 1e6).unwrap();
                let mut labels = devices.buses.iter().map(|b| b.bus).collect::<Vec<_>>();
                labels.sort_unstable();
                let mut expected = vec![33, 66];
                if hvdc == Hvdc::Inject {
                    expected = vec![22, 33, 44, 55, 66];
                }
                assert_eq!(labels, expected);
                let all = m.closure(&Basis::Setpoints, 0.).unwrap();
                assert_eq!(all.held(), 7);
                assert!(devices.buses.iter().all(|b| all.buses.contains(b)));
                if hvdc == Hvdc::Inject {
                    near(devices.mw(), 46.);
                }
                assert_eq!(m.hold(&devices).unwrap(), labels.len());
                for d in m.closure(&Basis::Setpoints, 1e6).unwrap().buses {
                    near(d.p, 0.);
                    near(d.q, 0.);
                }
            }
        }
    }
}

fn ltc(watched: BusId, side: bool, band: (f64, f64)) -> TransformerControl {
    let mut z = TransformerControl::new(TransformerControlMode::Voltage);
    z.enabled = true;
    z.controlled_bus = Some(watched);
    z.controlled_bus_on_winding_side = side;
    (z.band_min, z.band_max) = band;
    (z.tap_min, z.tap_max) = (0.97, 1.03);
    z.ntp = 7;
    z
}

fn tap_options() -> AcScreenOptions {
    let mut o = AcScreenOptions {
        pf: settings(),
        ..Default::default()
    };
    o.pf.controls.taps = Adjust::Enabled;
    o
}

fn event(action: &str) -> ContingencyList {
    ContingencyList::parse_con(&format!("CONTINGENCY 'trial'\n{action}\nEND\nEND\n")).unwrap()
}

#[test]
fn a_remote_target_uses_the_declared_side_and_stops_at_the_grid_edge() {
    for reversed in [false, true] {
        for wrong in [false, true] {
            let mut n = radial();
            n.buses_mut().push(Bus::new(OTHER, BusType::Pq, 230.));
            n.loads_mut()[0] = Load::new(OTHER, 45., 15.);
            if reversed {
                n.branches_mut()[0] = Branch::new(B, A, 0., 0.2);
            }
            let tr = &mut n.branches_mut()[0];
            tr.tap = 1.;
            tr.control = Some(ltc(OTHER, reversed != wrong, (0.958, 0.965)));
            n.branches_mut().push(Branch::new(B, OTHER, 0., 0.1));
            let m = AcModel::from_network(&n).unwrap();
            let s = power_flow(&m, &Basis::Setpoints, &tap_options().pf).unwrap();
            assert_eq!(s.status, PfStatus::Converged);
            let t = 1. + if reversed { 1. } else { -1. } * if wrong { -0.03 } else { 0.02 };
            near(s.tap[0], t);
            // Referred to the receiving side, reversing the ideal tap
            // changes both the open-circuit voltage and the series reactance.
            let v = if reversed {
                radial_v(0.1 + 0.2 * t * t, 0., 1. / t)
            } else {
                radial_v(0.3, 0., t)
            };
            near(s.vm[2], v);
            assert_eq!((0.958..=0.965).contains(&v), !wrong);
        }
    }
}

#[test]
fn the_surviving_tap_moves_at_a_continuation_endpoint() {
    let mut n = radial();
    n.branches_mut()[0].tap = 1.;
    n.branches_mut()[0].control = Some(ltc(B, false, (0.978, 0.987)));
    n.branches_mut().push(Branch::new(A, B, 0., 0.2));
    n.branches_mut()[0]
        .extras
        .insert("id".into(), serde_json::json!("T"));
    n.branches_mut()[1]
        .extras
        .insert("id".into(), serde_json::json!("F"));
    let o = tap_options();
    let s = AcScreener::from_network(&n, Basis::Setpoints, &o.pf).unwrap();
    near(s.base().vm[1], radial_v(0.1, 0., 1.));
    let list = event("OPEN LINE FROM BUS 77 TO BUS 42 CKT F");
    let c = &list.cases()[0];
    let trace = s.continuation(c, &o, &CpfOptions::default()).unwrap();
    assert_eq!(trace.trace.controlled_stop, CpfStop::ReachedTarget);
    for d in [
        s.case_detail(c, &o).unwrap(),
        s.case_brute_force(c, &o).unwrap(),
        trace.detail.unwrap(),
    ] {
        assert_eq!(d.result.status, OutageStatus::Screened);
        assert_eq!(d.moves.len(), 1);
        near(d.moves[0].from, 1.);
        near(d.moves[0].to, 0.98);
        assert_eq!(d.moves[0].watched, Some(42));
        near(d.voltages[1].vm, radial_v(0.2, 0., 0.98));
        assert_eq!(d.flows.len(), 1);
        near(d.flows[0].p_to_mw, -45.);
        near(d.flows[0].q_to_mvar, -15.);
    }
}

#[test]
fn rawx_correction_tables_keep_the_neutral_winding_two_base() {
    use serde_json::json;
    let deck = json!({"network":{
       "caseid":{"fields":["rev","sbase","basfrq"],"data":[35,100,60]},
       "bus":{"fields":["ibus","name","baskv","ide","vm","va"],"data":[[77,"N",230,3,1,0],[42,"S",115,1,1,0]]},
       "generator":{"fields":["ibus","machid","pg","qg","qt","qb","vs","ireg","mbase","stat","pt","pb"],"data":[[77,"G",45,0,80,-80,1,0,100,1,120,0]]},
       "transformer":{"fields":["ibus","jbus","kbus","ckt","cw","cz","cm","stat","r1_2","x1_2","sbase1_2","windv1","nomv1","ang1","tab1","windv2","nomv2"],"data":[[77,42,0,"1",1,1,1,1,0.003,0.16,100,1.03,230,0,4,1.08,115]]},
       "impcor":{"fields":["itable","tap","refact","imfact"],"data":[[4,0.88,1.24,0.],[4,1.,1.,0.],[4,1.12,1.06,0.]]}
    }});
    let module = powerio::parse(
        powerio::Source::from_memory("ratio.rawx", serde_json::to_vec(&deck).unwrap()).unwrap(),
    )
    .unwrap();
    let source = crate::ir::balanced_module(module).unwrap();
    for net in [source.value(), &source.value().to_normalized().unwrap()] {
        let m = AcModel::from_network(net).unwrap();
        let br = &m.branches;
        near(br.tap[0], 1.03 / 1.08);
        for primary in [1.03_f64, 0.94, 1., 1.09, 1.03] {
            let factor = 1. + (primary - 1.) * if primary < 1. { -2. } else { 0.5 };
            let z = factor * 1.08 * 1.08;
            let (r, x) = (0.003 * z, 0.16 * z);
            let y = br.block_at(0, &br.tap, &br.shift, Some((0, primary / 1.08, 0.)))[3];
            near(y.0, r / (r * r + x * x));
            near(y.1, -x / (r * r + x * x));
        }
    }
}

fn coupled_net() -> BalancedNetwork {
    let mut n = twins();
    n.branches_mut().clear();
    let mut windings = [A, B, OTHER].map(Winding::new);
    windings[0].control = Some(ltc(B, false, (0.958, 0.965)));
    let mut t = Transformer3W::new(
        windings,
        [0.22, 0.24, 0.22].map(|x| Impedance::new(0., x, 100.)),
    );
    t.extras.insert("psse_zcod".into(), serde_json::json!(1));
    for (i, slope) in [0.6, -0.4, 0.6].into_iter().enumerate() {
        t.set_winding_impedance_correction(
            i,
            Some(ImpedanceCorrection::new(
                1 + i as u32,
                Axis::Ratio,
                vec![
                    Pt::new(0.9, 1. - 0.1 * slope, 0.),
                    Pt::new(1.1, 1. + 0.1 * slope, 0.),
                ],
            )),
        );
    }
    n.transformers_3w_mut().push(t);
    n
}

fn reactance(t: f64, double: bool) -> f64 {
    let pair = 0.22 * (1. + 0.6 * (t - 1.));
    // A carries twice the receiving current when both equal loads survive.
    // Each receiving leg has half the measured pair impedance between them.
    if double {
        2. * pair - 0.12 * (1. - 0.4 * (t - 1.))
    } else {
        pair
    }
}

#[test]
fn coupled_transformer_derivative_and_reversal_match_scalar_impedance() {
    let n = coupled_net();
    for source in [&n, &n.to_normalized().unwrap()] {
        let m = AcModel::from_network(source).unwrap();
        assert_eq!(m.tap_controls.len(), 1);
        let e = m.dc.winding_index(0, 0).unwrap() as usize;
        let (sys, mut s, mut w) = machinery(&m);
        let mut p = settings();
        p.controls.taps = Adjust::Locked;
        for t in [1., 0.98, 1.02, 1.] {
            apply_move(&sys, &m, &mut s, 0, t);
            let r = newton::solve(&sys, &m, &mut s, &mut w, &p);
            assert_eq!(r.status, PfStatus::Converged);
            let v = |u: f64| radial_v(reactance(u, true), 0., u);
            near(s.vm[1], v(t));
            near(s.vm[2], v(t));
            assert!(newton::factor_here(&sys, &m, &s, &mut w));
            let dv = sensitivity(&sys, &m, &s, &mut w, e, false, Some(1)).unwrap();
            let h = 1e-5;
            let finite = (v(t + h) - v(t - h)) / (2. * h);
            assert!((dv - finite).abs() < 1e-7, "{dv} != {finite}");
        }
        let o = tap_options();
        let screen = AcScreener::new(m, Basis::Setpoints, &o.pf).unwrap();
        near(screen.base().tap[e], 0.98);
        let list = event("OPEN WND 3 FROM BUS 77 TO BUS 42 TO BUS 83 CKT 1");
        let c = &list.cases()[0];
        for d in [
            screen.case_detail(c, &o).unwrap(),
            screen.case_brute_force(c, &o).unwrap(),
        ] {
            assert_eq!(d.result.status, OutageStatus::IslandDropped);
            assert_eq!(d.result.island_buses, Some(1));
            near(d.result.island_mw.unwrap(), 45.);
            near(d.moves[0].from, 0.98);
            near(d.moves[0].to, 1.);
            let v = d.voltages.iter().find(|r| r.bus == 42).unwrap().vm;
            near(v, radial_v(reactance(1., false), 0., 1.));
        }
    }
}

#[test]
fn edits_on_a_cut_and_a_retained_regulated_bus_balance_separately() {
    let mut n = twins();
    n.buses_mut()[1].kind = BusType::Pv;
    let mut live = Generator::new(B);
    live.pg = 20.;
    live.pmax = 90.;
    live.qmin = -80.;
    live.qmax = 80.;
    let mut lost = Generator::new(OTHER);
    lost.pg = 10.;
    lost.pmax = 40.;
    lost.qg = 2.;
    lost.qmin = 2.;
    lost.qmax = 2.;
    lost.voltage_regulation_on = false;
    n.generators_mut().extend([live, lost]);
    let list=event("OPEN LINE FROM BUS 77 TO BUS 83 CKT 1\nINCREASE BUS 42 LOAD BY 100 PERCENT\nDECREASE BUS 42 GENERATION BY 5 MW\nINCREASE BUS 83 LOAD BY 20 PERCENT\nDECREASE BUS 83 GENERATION BY 4 MW");
    let c = &list.cases()[0];
    for qmax in [80., 25.] {
        n.generators_mut()[1].qmax = qmax;
        for source in [&n, &n.to_normalized().unwrap()] {
            let mut o = tap_options();
            let s = AcScreener::from_network(source, Basis::Setpoints, &o.pf).unwrap();
            let limited = qmax == 25.;
            let x = 0.2_f64;
            let p = 0.75_f64;
            let q = if limited {
                0.05
            } else {
                ((1. - (p * x).powi(2)).sqrt() - 1.) / x
            };
            let a = 1. - 2. * x * q;
            let v = ((a + (a * a - 4. * x * x * (p * p + q * q)).sqrt()) / 2.).sqrt();
            let check = |r: &AcResult| {
                assert_eq!(r.status, OutageStatus::IslandDropped);
                assert_eq!(r.island_bus_ids, [83]);
                assert_eq!(r.island_buses, Some(1));
                near(r.island_mw.unwrap(), 48.);
                near(r.island_mvar.unwrap(), 16.);
                near(r.vmin.unwrap(), v);
                assert!(r.controls_settled);
            };
            for d in [
                s.case_detail(c, &o).unwrap(),
                s.case_brute_force(c, &o).unwrap(),
            ] {
                check(&d.result);
                assert_eq!(d.voltages.len(), 2);
                near(d.voltages[1].vm, v);
                near(d.voltages[1].va_deg.to_radians(), -(p * x / v).asin());
                assert_eq!(d.at_limits.len(), usize::from(limited));
                near(d.flows[0].p_from_mw / 100., p);
                near(d.flows[0].q_to_mvar / 100., -q);
            }
            for report in [
                s.screen_list(&list, &o).unwrap(),
                #[cfg(not(target_arch = "wasm32"))]
                s.screen_list_parallel(&list, &o, 1).unwrap(),
            ] {
                check(report.cases[0].result.as_ref().unwrap());
            }
            o.islands = IslandPolicy::Report;
            for d in [
                s.case_detail(c, &o).unwrap(),
                s.case_brute_force(c, &o).unwrap(),
            ] {
                assert_eq!(d.result.status, OutageStatus::SplitsNetwork);
                assert!(d.flows.is_empty() && d.voltages.is_empty());
            }
        }
    }
}

fn full_opening(d: &AcContingencyDetail) {
    let r = &d.result;
    assert_eq!(r.status, OutageStatus::Screened);
    assert_eq!(r.island_buses, None);
    assert!(r.island_bus_ids.is_empty());
    assert_eq!(r.island_star_buses, Some(1));
    assert_eq!(d.voltages.len(), 3);
    assert_eq!(d.flows.len(), 2);
    let v = radial_v(0.2, 0., 1.);
    for i in 1..=2 {
        near(d.voltages[i].vm, v);
        near(d.flows[i - 1].p_from_mw / 100., 0.45);
        near(d.flows[i - 1].q_to_mvar / 100., -0.15);
    }
}

#[test]
fn winding_cuts_remove_stranded_stars_and_their_charging() {
    let wnd = |k| format!("OPEN WND {k} FROM BUS 77 TO BUS 42 TO BUS 83 CKT 1");
    for intact in [true, false] {
        let mut n = twins();
        let mut t = Transformer3W::new(
            [A, B, OTHER].map(Winding::new),
            [0.22, 0.24, 0.22].map(|x| Impedance::new(0., x, 100.)),
        );
        t.mag_b = -0.03;
        for w in &mut t.windings {
            w.rate_a = 120.;
            w.rate_b = 132.;
            w.rate_c = 144.;
        }
        if !intact {
            t.set_winding_in_service([true, true, false]);
        }
        n.transformers_3w_mut().push(t);
        let mut o = tap_options();
        o.islands = IslandPolicy::Report;
        let s = AcScreener::from_network(&n, Basis::Setpoints, &o.pf).unwrap();
        let sweep = s.screen_all(&o).unwrap();
        let legs = sweep
            .lines
            .iter()
            .filter(|l| l.identity.winding.is_some())
            .collect::<Vec<_>>();
        assert_eq!(legs.len(), if intact { 3 } else { 2 });
        for (i, l) in legs.iter().enumerate() {
            assert_eq!(l.identity.winding, Some(i as u8 + 1));
            assert_eq!(l.identity.three_winding_buses, Some([77, 42, 83]));
            assert_eq!(l.identity.three_winding_circuit.as_deref(), Some("1"));
            if !intact {
                let e = BranchKey::Row(l.branch);
                for d in [
                    s.outage_detail(&e, &o).unwrap(),
                    s.outage_brute_force(&e, &o).unwrap(),
                ] {
                    full_opening(&d);
                }
                let r = &sweep
                    .outages
                    .iter()
                    .find(|o| o.branch == l.branch)
                    .unwrap()
                    .result;
                assert_eq!(r.island_star_buses, Some(1));
                assert_eq!(r.island_buses, None);
            }
        }
        let mut actions = vec!["OPEN THREEWINDING AT BUS 77 TO BUS 42 TO BUS 83 CKT 1".to_owned()];
        if intact {
            for (x, y) in [(1, 2), (2, 3), (3, 1)] {
                actions.push(format!("{}\n{}", wnd(x), wnd(y)));
            }
        } else {
            actions.extend([wnd(1), wnd(2)]);
        }
        for a in actions {
            let list = event(&a);
            let c = &list.cases()[0];
            for d in [
                s.case_detail(c, &o).unwrap(),
                s.case_brute_force(c, &o).unwrap(),
            ] {
                full_opening(&d);
            }
            for report in [
                s.screen_list(&list, &o).unwrap(),
                #[cfg(not(target_arch = "wasm32"))]
                s.screen_list_parallel(&list, &o, 1).unwrap(),
            ] {
                let r = report.cases[0].result.as_ref().unwrap();
                assert_eq!(r.status, OutageStatus::Screened);
                assert_eq!(r.island_star_buses, Some(1));
                assert_eq!(r.island_buses, None);
                near(r.vmin.unwrap(), radial_v(0.2, 0., 1.));
            }
        }
        o.islands = IslandPolicy::Drop;
        for both in [false, true] {
            let list = event(if both {
                "DISCONNECT BUS 42\nDISCONNECT BUS 83"
            } else {
                "DISCONNECT BUS 42"
            });
            let c = &list.cases()[0];
            for d in [
                s.case_detail(c, &o).unwrap(),
                s.case_brute_force(c, &o).unwrap(),
            ] {
                let r = d.result;
                assert_eq!(
                    r.island_star_buses,
                    if both || !intact { Some(1) } else { None }
                );
                if both {
                    assert_eq!(r.status, OutageStatus::SystemLoss);
                    assert_eq!(r.island_bus_ids, [42, 83]);
                    assert!(d.voltages.is_empty() && d.flows.is_empty());
                    near(r.island_mw.unwrap(), 90.);
                    near(r.island_mvar.unwrap(), 30.);
                } else {
                    assert_eq!(r.status, OutageStatus::IslandDropped);
                    assert_eq!(r.island_bus_ids, [42]);
                    near(r.island_mw.unwrap(), 45.);
                    near(r.island_mvar.unwrap(), 15.);
                }
            }
        }
    }
}

#[test]
fn splitting_two_ties_rebuilds_three_conflicting_setpoints() {
    let mut n = twins();
    *n.source_format_mut() = powerio::SourceFormat::Psse;
    let last = BusId(96);
    n.buses_mut().push(Bus::new(last, BusType::Pv, 230.));
    n.branches_mut().push(Branch::new(A, last, 0., 0.2));
    n.loads_mut().push(Load::new(last, 45., 15.));
    n.generators_mut()[0].pmax = 220.;
    n.generators_mut()[0].pg = 135.;
    for (k, (bus, vs)) in [(B, 1.004), (OTHER, 1.012), (last, 1.016)]
        .into_iter()
        .enumerate()
    {
        n.buses_mut()[k + 1].kind = BusType::Pv;
        let mut g = Generator::new(bus);
        g.vg = vs;
        g.pmax = 20.;
        g.qmin = -80.;
        g.qmax = 80.;
        n.generators_mut().push(g);
    }
    n.branches_mut().push(Branch::new(B, OTHER, 0., 0.0001));
    n.branches_mut().push(Branch::new(OTHER, last, 0., 0.00008));
    let m = AcModel::from_network(&n).unwrap();
    assert_eq!(m.zero_z.buses(1), [1, 2, 3]);
    assert_eq!(m.shared_regulation, 1);
    let d = &m.dc;
    let mut closed = vec![true; 5];
    for e in [3, 4] {
        closed[e] = false;
        let labels = m.zero_z.labels_with(&d.br_from, &d.br_to, &closed);
        assert_ne!(labels[1], labels[2]);
        assert_eq!(labels[2] == labels[3], e == 3);
    }
    let o = tap_options();
    let s = AcScreener::new(m, Basis::Setpoints, &o.pf).unwrap();
    let list =
        event("OPEN LINE FROM BUS 42 TO BUS 83 CKT 1\nOPEN LINE FROM BUS 83 TO BUS 96 CKT 1");
    let c = &list.cases()[0];
    for d in [
        s.case_detail(c, &o).unwrap(),
        s.case_brute_force(c, &o).unwrap(),
    ] {
        assert_eq!(d.result.status, OutageStatus::Screened);
        assert!(d.result.controls_settled);
        for (i, v) in [1.004, 1.012, 1.016].into_iter().enumerate() {
            near(d.voltages[i + 1].vm, v);
            let q = (v * v - (v * v - 0.09 * 0.09).sqrt()) / 0.2;
            near(d.flows[i].q_to_mvar / 100., q);
            near(d.flows[i].p_from_mw / 100., 0.45);
        }
    }
    assert!(s.continuation(c, &o, &CpfOptions::default()).is_err());
    let mut solver = powerio_tx::SolverParams::new();
    solver.zero_impedance_threshold = Some(0.);
    *n.solver_mut() = Some(solver);
    let explicit = AcModel::from_network(&n).unwrap();
    assert_eq!(explicit.shared_regulation, 0);
    assert!(explicit.zero_z.buses(1).is_empty());
}

#[test]
fn staged_start_restores_voltage_then_moves_the_shunt_and_tap_in_order() {
    use crate::contingency::ac::{staged_power_flow, Step};
    let mut n = radial();
    n.buses_mut().push(Bus::new(OTHER, BusType::Pq, 230.));
    n.buses_mut()[1].vm = 0.70;
    n.buses_mut()[2].vm = 0.85;
    n.loads_mut().push(Load::new(OTHER, 45., 15.));
    n.generators_mut()[0].pg = 90.;
    controlled(&mut n, B, 0.982, 0.988, 3, 10., false);
    let mut tr = Branch::new(A, OTHER, 0., 0.2);
    tr.tap = 1.;
    tr.control = Some(ltc(OTHER, false, (0.982, 0.988)));
    n.branches_mut().push(tr);
    let mut model = AcModel::from_network(&n).unwrap();
    model.case_controls.taps = Some(true);
    model.case_controls.switched_shunts = Some(true);
    let reports = staged_power_flow(&mut model, &Basis::Setpoints, 1e-11).unwrap();
    let (locked, bank, tap) = (
        radial_v(0.2, 0., 1.),
        radial_v(0.2, 0.1, 1.),
        radial_v(0.2, 0., 0.98),
    );
    assert_eq!(reports.len(), 3);
    for (row, (stage, v1, v2, t)) in reports.iter().zip([
        ("stored state", locked, locked, 1.),
        ("switched shunts", bank, locked, 1.),
        ("taps", bank, tap, 0.98),
    ]) {
        assert!(row.came_up() && row.unsettled.is_empty(), "{row:?}");
        assert_eq!(row.stage, stage);
        let (x, y) = (v1 - 0.70, v2 - 0.85);
        near(row.max_dv, x.max(y));
        near(row.rms_dv, ((x * x + y * y) / 3.).sqrt());
        near(
            row.max_dtheta_deg,
            (0.09 / v1)
                .asin()
                .to_degrees()
                .max((0.09 * t / v2).asin().to_degrees()),
        );
    }
    for step in [Step::Halving, Step::OptimalMultiplier] {
        for slack in [Slack::Single, Slack::Distributed] {
            let opts = PfOptions {
                step,
                slack,
                start: Start::Solved,
                ..settings()
            };
            let s = power_flow(&model, &Basis::Setpoints, &opts).unwrap();
            assert_eq!(s.status, PfStatus::Converged);
            assert!(s.unsettled.is_empty());
            near(s.vm[1], bank);
            near(s.vm[2], tap);
            near(s.shunt_b[0], 0.1);
            near(s.tap[1], 0.98);
        }
    }
}
