use super::*;
use powerio::network::{ShuntBlock, SwitchedShuntControl, SwitchedShuntMode};
use powerio::{
    Branch, Bus, Generator, Impedance, Load, Shunt, Switch, Transformer3W, TransformerControl,
    TransformerControlMode, Winding,
};
use serde_json::json;

fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-10, "{a} != {b}");
}

fn line(a: usize, b: usize, x: f64) -> Branch {
    Branch::new(BusId(a), BusId(b), 0., x)
}

fn generator(bus: usize, pg: f64) -> Generator {
    let mut g = Generator::new(BusId(bus));
    g.pg = pg;
    g.pmax = pg + 10.;
    g
}

fn grid(n: usize, lines: Vec<Branch>) -> BalancedNetwork {
    let buses = (1..=n)
        .map(|i| {
            Bus::new(
                BusId(i),
                if i == 1 { BusType::Ref } else { BusType::Pq },
                100.,
            )
        })
        .collect();
    let mut net = BalancedNetwork::in_memory("study", 100., buses, lines);
    net.generators_mut().push(generator(1, 40.));
    net
}

fn gone(p: &Prepared, component: &str, row: usize, reason: &str) {
    assert!(matches!(p.place(component,row), Placed::Gone(s) if s.contains(reason)));
}

#[test]
fn merge_then_cut_preserves_source_ids_and_charging() {
    let mut tie = line(3, 4, 0.);
    tie.b = 0.04;
    let mut net = grid(
        5,
        vec![line(1, 2, 0.1), tie, line(4, 5, 0.15), line(3, 4, 0.2)],
    );
    net.buses_mut()[2].kind = BusType::Ref;
    let mut g = generator(3, 22.);
    g.regulated_bus = Some(BusId(4));
    net.generators_mut().push(g);
    net.shunts_mut()
        .extend([Shunt::new(BusId(1), 0., 3.), Shunt::new(BusId(5), 0., 6.)]);
    net.loads_mut()
        .extend([Load::new(BusId(2), 20., 3.), Load::new(BusId(5), 40., 6.)]);
    net.switches_mut().extend([
        Switch::new(BusId(1), BusId(2), false),
        Switch::new(BusId(3), BusId(4), true),
    ]);
    let opts = Prepare::new(
        MergeRule::Exact,
        IslandChoice::Containing { bus: 4 },
        Hvdc::Inject,
    );
    let p = prepare(&net, &opts).unwrap();
    let r = p.report();
    assert_eq!(
        (r.merged_branches, r.shorted_branches, r.merged_switches),
        (1, 1, 1)
    );
    assert_eq!((r.buses, r.reference_bus, r.charging_shunts), (2, 3, 1));
    assert_eq!(r.bus_numbering, BusNumbering::Survivor);
    near(r.charging_mvar, 4.);
    let o = p.origin().unwrap();
    assert_eq!(o.carrier(4), 3);
    assert_eq!(o.charging_shunts(), &[1]);
    near(p.network().shunts()[1].b, 4.);
    assert_eq!(p.network().generators()[0].regulated_bus, Some(BusId(3)));
    assert_eq!(p.source().generators()[1].regulated_bus, Some(BusId(4)));
    assert_eq!(p.network().branches()[0].from, BusId(3));
    assert_eq!(p.source().branches()[2].from, BusId(4));
    for (table, row) in [
        ("branch", 2),
        ("generator", 1),
        ("shunt", 1),
        ("load", 1),
        ("bus", 2),
    ] {
        assert_eq!(p.place(table, row), Placed::Row(0));
        gone(&p, table, 0, "outside_island");
    }
    for (table, row) in [("branch", 1), ("branch", 3), ("bus", 3), ("switch", 1)] {
        gone(&p, table, row, "merged");
    }
    gone(&p, "bus", 99, "absent");
    gone(&p, "shunt", 2, "absent");
    assert!(p.for_export().is_err());
}

#[test]
fn island_selection_preserves_only_the_live_dc_injections() {
    let mut net = grid(5, vec![line(1, 2, 0.1), line(3, 4, 0.2), line(4, 5, 0.1)]);
    net.generators_mut()[0].regulated_bus = Some(BusId(4));
    net.generators_mut().push(generator(5, 22.));
    net.loads_mut()
        .extend([Load::new(BusId(2), 20., 2.), Load::new(BusId(4), 46., 6.)]);
    let mut dc = powerio::Hvdc::new(BusId(2), BusId(3));
    dc.pf = 37.;
    dc.pt = 36.;
    net.hvdc_mut().push(dc);
    for source in [&net, &net.to_normalized().unwrap()] {
        let a = prepare(source, &Prepare::default()).unwrap();
        let r = a.report();
        assert_eq!(r.islands, [3, 2]);
        assert_eq!(
            (r.buses, r.island, r.reference_bus, r.trimmed_buses),
            (5, 1, 1, 3)
        );
        near(r.trimmed_load_mw, 46.);
        near(r.trimmed_generation_mw, 22.);
        near(r.hvdc_boundary_mw, -37.);
        assert_eq!(a.network().generators()[0].regulated_bus, None);
        assert_eq!(a.source().generators()[0].regulated_bus, Some(BusId(4)));
        assert!(r.notes.iter().any(|s| s.contains("target bus 4")));
        assert_eq!(a.hvdc_terminals(0), [Some(2), None]);
        assert!(a.network().buses()[2..]
            .iter()
            .all(|b| b.kind == BusType::Isolated));
        gone(&a, "bus", 3, "outside_island");
        gone(&a, "generator", 1, "outside_island");
        gone(&a, "branch", 1, "outside_island");
        assert!(prepare(a.network(), &Prepare::default()).is_err());
        let mut options = Prepare::new(MergeRule::None, IslandChoice::Largest, Hvdc::Inject);
        let b = prepare(source, &options).unwrap();
        assert_eq!((b.report().buses, b.report().reference_bus), (3, 5));
        near(b.report().trimmed_load_mw, 20.);
        near(b.report().trimmed_generation_mw, 40.);
        near(b.report().hvdc_boundary_mw, 36.);
        assert_eq!(b.hvdc_terminals(0), [None, Some(1)]);
        assert_eq!(devices::link(&b.network().generators()[1]), Some(0));
        options.hvdc = Hvdc::Ignore;
        let c = prepare(source, &options).unwrap();
        assert_eq!(c.hvdc_terminals(0), [None, None]);
        assert_eq!(c.report().hvdc_boundary, 0);
        assert!(c.source().hvdc()[0].in_service);
        assert!(c.for_export().is_err());
    }
    net.generators_mut().pop();
    assert!(prepare(&net, &Prepare::planning())
        .unwrap_err()
        .message
        .contains("no in-service generator"));
}

#[test]
fn retained_dead_windings_lose_external_control_and_preserve_positions() {
    let mut net = grid(3, vec![]);
    let w = [1, 2, 3].map(|i| Winding::new(BusId(i)));
    let z = [0.1, 0.3, 0.2].map(|x| Impedance::new(0., x, 100.));
    let mut t = Transformer3W::new(w, z);
    t.set_winding_in_service([true, true, false]);
    let mut c = TransformerControl::new(TransformerControlMode::Voltage);
    c.controlled_bus = Some(BusId(3));
    c.controlled_bus_on_winding_side = true;
    t.windings[0].control = Some(c);
    net.transformers_3w_mut().push(t);
    let mut shunt = Shunt::new(BusId(1), 0., 2.);
    let mut control = SwitchedShuntControl::new(
        SwitchedShuntMode::Discrete,
        1.02,
        0.98,
        vec![ShuntBlock::new(2, 2.)],
    );
    control.control_bus = Some(BusId(3));
    shunt.control = Some(control);
    net.shunts_mut().push(shunt);
    net.loads_mut().push(Load::new(BusId(3), 7., 1.));
    let options = Prepare::new(MergeRule::None, IslandChoice::Largest, Hvdc::Inject);
    let p = prepare(&net, &options).unwrap();
    let r = p.report();
    assert_eq!((r.partial_transformers, r.series_midpoints), (1, 1));
    near(r.trimmed_load_mw, 7.);
    assert!(p.network().loads().is_empty());
    assert_eq!(p.network().buses()[2].kind, BusType::Isolated);
    assert_eq!(p.network().buses()[2].extras["tie_bus"], true);
    assert_eq!(
        p.network().shunts()[0]
            .control
            .as_ref()
            .unwrap()
            .control_bus,
        None
    );
    let t = &p.network().transformers_3w()[0];
    assert_eq!(t.winding_in_service(), [true, true, false]);
    let c = t.windings[0].control.as_ref().unwrap();
    assert!(!c.enabled && !c.controlled_bus_on_winding_side);
    assert_eq!(c.controlled_bus, None);
    assert!(
        p.source().transformers_3w()[0].windings[0]
            .control
            .as_ref()
            .unwrap()
            .enabled
    );
    assert_eq!(p.place("transformer_3w", 0), Placed::Row(0));
    gone(&p, "bus", 2, "outside_island");
    gone(&p, "load", 0, "outside_island");
}

#[test]
fn projected_devices_never_supply_the_reference() {
    let mut net = grid(2, vec![line(1, 2, 0.1)]);
    net.generators_mut()[0] = generator(2, 1.);
    let mut dc = powerio::Hvdc::new(BusId(2), BusId(1));
    dc.pf = 50.;
    dc.pt = 49.;
    net.hvdc_mut().push(dc);
    assert!(prepare(&net, &Prepare::default())
        .unwrap_err()
        .message
        .contains("balancing generator"));
    let p = prepare(&net, &Prepare::planning()).unwrap();
    assert_eq!(p.report().reference_bus, 2);
    assert_eq!(p.report().hvdc_inside, 1);
    assert_eq!(p.hvdc_terminals(0), [Some(1), Some(2)]);
}

#[test]
fn stored_voltage_sets_regulating_outputs_in_mvar_within_limits() {
    let mut net = grid(2, vec![line(1, 2, 0.1)]);
    for mvar in [5., 8.] {
        let b = mvar / 100.0_f64.powi(2);
        let mut svc = powerio_tx::StaticVarCompensator::new(BusId(2), -b, b);
        svc.regulating = true;
        svc.voltage_setpoint_kv = 100.;
        net.static_var_compensators_mut().push(svc);
    }
    for (q, expected) in [(12., [5.0_f64, 7.]), (20., [5., 8.]), (-3., [-3., 0.])] {
        *net.loads_mut() = vec![Load::new(BusId(2), 0., q)];
        for source in [&net, &net.to_normalized().unwrap()] {
            let p = prepare(source, &Prepare::planning()).unwrap();
            assert_eq!(p.report().stated_devices, 2);
            near(
                p.report().stated_mvar,
                expected[0].abs() + expected[1].abs(),
            );
            for (g, output) in p.network().generators()[1..].iter().zip(expected) {
                near(g.qg * scale(p.network()), output);
                assert!(g.qg >= g.qmin && g.qg <= g.qmax);
            }
            assert_eq!(
                p.report()
                    .notes
                    .iter()
                    .any(|s| s.contains("reached their limits")),
                q > 13.
            );
        }
    }
}

#[test]
fn initially_isolated_rows_are_accounted_once_and_cannot_join_live_buses() {
    let mut net = grid(3, vec![line(1, 2, 0.1)]);
    net.buses_mut()[2].kind = BusType::Isolated;
    net.generators_mut().push(generator(3, 8.));
    net.loads_mut().push(Load::new(BusId(3), 7., 1.));
    net.switches_mut()
        .push(Switch::new(BusId(2), BusId(3), true));
    let p = prepare(&net, &Prepare::planning()).unwrap();
    assert_eq!(p.report().merged_buses, 0);
    assert_eq!(p.report().trimmed_buses, 0);
    near(p.report().trimmed_load_mw, 7.);
    near(p.report().trimmed_generation_mw, 8.);
    assert_eq!(p.network().buses().len(), 2);
    assert!(p.source().switches()[0].closed);
    assert!(p.for_export().is_err());
}

#[test]
fn strict_whole_and_reference_ties_use_the_source_order() {
    let mut net = grid(4, vec![line(1, 2, 0.1), line(3, 4, 0.2)]);
    net.buses_mut()[2].kind = BusType::Ref;
    net.buses_mut().swap(0, 2);
    net.generators_mut().push(generator(3, 20.));
    let p = prepare(&net, &Prepare::default()).unwrap();
    assert_eq!(p.report().reference_bus, 3);
    let mut options = Prepare::new(MergeRule::None, IslandChoice::Whole, Hvdc::Inject);
    assert!(prepare(&net, &options).is_err());
    net.branches_mut().push(line(2, 3, 0.1));
    assert!(prepare(&net, &options).is_err());
    options.island = IslandChoice::Containing { bus: 56 };
    assert!(prepare(&net, &options).unwrap_err().message.contains("56"));
}

#[test]
fn export_requires_a_study_that_did_not_rewrite_the_input() {
    use powerio::network::{
        ImpedanceCorrection, ImpedanceCorrectionPoint, ImpedanceCorrectionVariable,
    };
    let mut net = grid(2, vec![line(1, 2, 0.1)]);
    let p = prepare(&net, &Prepare::default()).unwrap();
    assert!(p.for_export().is_ok() && p.origin().is_none());
    assert_eq!(p.place("branch", 0), Placed::Row(0));
    gone(&p, "branch", 1, "absent");
    net.branches_mut()[0].tap = 1.;
    net.branches_mut()[0].set_impedance_correction(Some(ImpedanceCorrection::new(
        5,
        ImpedanceCorrectionVariable::Ratio,
        vec![ImpedanceCorrectionPoint::new(1., 1.25, 0.)],
    )));
    let p = prepare(&net, &Prepare::default()).unwrap();
    assert_eq!(p.report().impedance_corrected, 1);
    near(p.source().branches()[0].x, 0.1);
    near(p.network().branches()[0].x, 0.125);
    assert!(p.for_export().is_err());
    let off = Prepare {
        impedance_correction: false,
        ..Prepare::default()
    };
    let q = prepare(p.network(), &off).unwrap();
    near(q.network().branches()[0].x, 0.1);
    assert!(q.for_export().is_err());
    net.branches_mut()[0].uid = Some("tellegen:switch:12".into());
    assert!(prepare(&net, &Prepare::default()).is_err());
}

#[test]
fn switch_binding_uses_source_rows_after_the_island_cut() {
    let mut net = grid(4, vec![line(3, 4, 0.2)]);
    net.switches_mut().extend([
        Switch::new(BusId(3), BusId(4), true),
        Switch::new(BusId(1), BusId(2), true),
    ]);
    let opts = Prepare::new(
        MergeRule::None,
        IslandChoice::Containing { bus: 1 },
        Hvdc::Inject,
    );
    let p = prepare(&net, &opts).unwrap();
    assert_eq!(p.switch_branch(0), None);
    assert_eq!(p.switch_branch(1), Some(0));
    assert_eq!(p.report().switch_branches, 1);
    assert!(p.for_export().is_err());
    assert_eq!(p.network().calc_islands().islands.len(), 1);
    assert!(p.source().switches().iter().all(|s| s.closed));
}

#[test]
fn threshold_uses_the_solver_setting_and_never_contracts_a_transformer() {
    let mut net = grid(
        4,
        vec![line(1, 2, -0.0002), line(2, 3, 0.0001), line(3, 4, 0.0001)],
    );
    net.branches_mut()[1].r = 0.00005;
    net.branches_mut()[2].tap = 1.;
    net.branches_mut()[2]
        .extras
        .insert("psse_winding2_ratio".into(), json!(0.9));
    let mut solver = powerio_tx::SolverParams::new();
    solver.zero_impedance_threshold = Some(0.0002);
    *net.solver_mut() = Some(solver);
    let retained = prepare(&net, &Prepare::default()).unwrap();
    assert_eq!(retained.report().zero_impedance_lines, 1);
    assert_eq!(retained.report().winding2_referred, 1);
    let p = prepare(&net, &Prepare::planning()).unwrap();
    assert_eq!(p.report().merged_buses, 1);
    assert_eq!(p.network().branches().len(), 2);
    let disabled = Prepare::new(
        MergeRule::PsseThreshold { threshold: 0. },
        IslandChoice::Whole,
        Hvdc::Inject,
    );
    assert_eq!(prepare(&net, &disabled).unwrap().report().merged_buses, 0);
    let invalid = Prepare {
        merge: MergeRule::PsseThreshold {
            threshold: f64::NAN,
        },
        ..disabled
    };
    assert!(prepare(&net, &invalid).is_err());
}

#[test]
fn moving_the_reference_preserves_compensator_voltage_regulation() {
    let mut net = grid(2, vec![line(1, 2, 0.1)]);
    net.generators_mut()[0] = generator(2, 20.);
    let mut svc = powerio_tx::StaticVarCompensator::new(BusId(1), -0.001, 0.001);
    svc.regulating = true;
    svc.voltage_setpoint_kv = 100.;
    net.static_var_compensators_mut().push(svc);
    let p = prepare(&net, &Prepare::planning()).unwrap();
    assert_eq!(p.report().reference_bus, 2);
    assert_eq!(p.network().buses()[0].kind, BusType::Pv);
    assert!(p.network().generators()[1].voltage_regulation_on);
}

#[test]
fn correction_precedes_the_admittance_fold_of_a_bypassed_tap() {
    use powerio::network::{
        ImpedanceCorrection, ImpedanceCorrectionPoint, ImpedanceCorrectionVariable,
    };
    use powerio_tx::{ClosedSwitchPolicy, NormalizeSettings};
    let mut transformer = line(1, 2, 0.2);
    transformer.tap = 0.8;
    transformer.set_impedance_correction(Some(ImpedanceCorrection::new(
        8,
        ImpedanceCorrectionVariable::Ratio,
        vec![ImpedanceCorrectionPoint::new(0.8, 2., 0.)],
    )));
    let mut net = grid(3, vec![transformer, line(2, 3, 0.1)]);
    net.switches_mut()
        .push(Switch::new(BusId(1), BusId(2), true));
    let settings = NormalizeSettings::default().with_closed_switches(ClosedSwitchPolicy::Keep);
    let normalized = net.to_normalized_with(&settings).unwrap().0;
    for source in [&net, &normalized.network] {
        let options = Prepare::new(MergeRule::Exact, IslandChoice::Whole, Hvdc::Inject);
        let p = prepare(source, &options).unwrap();
        assert_eq!(p.report().impedance_corrected, 1);
        assert_eq!(p.report().shorted_branches, 1);
        // At equal terminal voltages the folded susceptance is
        // -(1/tap - 1)^2 / X with X = 0.4 pu after correction.
        near(p.report().charging_mvar, -15.625);
        let off = Prepare {
            impedance_correction: false,
            ..options
        };
        near(
            prepare(source, &off).unwrap().report().charging_mvar,
            -31.25,
        );
    }
}
