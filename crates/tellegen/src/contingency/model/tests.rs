use super::*;
use crate::contingency::{Hvdc, IslandChoice, MergeRule};
use powerio::{
    Branch, Bus, BusId, BusType, Generator, Impedance, Load, Shunt, Switch, Transformer3W, Winding,
};
use serde_json::json;

fn near(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() < 1e-11 * expected.abs().max(1.),
        "{actual} != {expected}"
    );
}

fn line(f: usize, t: usize, x: f64) -> Branch {
    Branch::new(BusId(f), BusId(t), 0., x)
}

fn network(n: usize, lines: Vec<Branch>) -> BalancedNetwork {
    let buses = (1..=n)
        .map(|id| {
            Bus::new(
                BusId(id),
                if id == 1 { BusType::Ref } else { BusType::Pq },
                115.,
            )
        })
        .collect();
    let mut net = BalancedNetwork::in_memory("operators", 100., buses, lines);
    let mut g = Generator::new(BusId(1));
    g.pg = 65.;
    g.pmax = 120.;
    net.generators_mut().push(g);
    net
}

fn transformer() -> BalancedNetwork {
    let (t1, t2) = (1.06, 0.95);
    let mut br = Branch::new(BusId(2), BusId(1), 0.01 * t2 * t2, 0.1 * t2 * t2);
    br.tap = t1 / t2;
    br.shift = 3.;
    br.rate_a = 42.;
    br.rate_c = 60.;
    br.extras.insert("psse_winding2_ratio".into(), json!(t2));
    let mut net = network(2, vec![br]);
    net.buses_mut()[0].vm = 1.04;
    net.buses_mut()[1].vm = 0.97;
    net
}

#[test]
fn supplied_columns_preserve_orientation_phase_and_units() {
    use BranchSusceptanceFormula::*;
    let net = transformer();
    for source in [&net, &net.to_normalized().unwrap()] {
        for formula in [
            ReactanceOnly,
            TapAdjustedReactance,
            SeriesSusceptance,
            TapAdjustedSeriesSusceptance,
            SeriesSusceptanceNoPhaseShift,
        ] {
            let instance = DcPfInstance::from_network(source.clone())
                .unwrap()
                .with_branch_susceptance_formula(formula);
            let mut model = DcModel::from_instance(&instance).unwrap();
            assert_eq!(model.formula, formula);
            let ops = DcOperators::build(&instance).unwrap();
            assert_eq!(model.branch_identities, ops.branch_identities());
            assert_eq!(model.b, ops.calc_branch_susceptances());
            assert_eq!((model.br_from[0], model.br_to[0]), (1, 0));
            let theta = [-0.032, 0.042];
            near(
                model.branch_flows(&theta).unwrap()[0],
                ops.calc_branch_flow_dc(&theta).unwrap()[0],
            );
            let phase = if formula.includes_phase_shifts() {
                3_f64.to_radians()
            } else {
                0.
            };
            near(model.flow_offset[0], model.b[0] * phase);
            model.scale_to_stated_voltages().unwrap();
            let b = if formula.reads_resistance() {
                -0.1 / 0.0101
            } else {
                -10.
            };
            let scaled = b * 1.04 * 0.97 / (1.06 * 0.95);
            near(model.b[0], scaled);
            near(
                model.branch_flows(&theta).unwrap()[0],
                -scaled * (0.074 - phase),
            );
            model.sw[0] = 0.;
            near(model.branch_flows(&theta).unwrap()[0], 0.);
        }
    }
}

#[test]
fn nominal_and_stated_winding_ratios_apply_once() {
    let net = transformer();
    for source in [&net, &net.to_normalized().unwrap()] {
        let mut dc = DcModel::from_network(source).unwrap();
        assert_eq!(dc.preparation.winding2_referred, 1);
        let b = -0.1 / 0.0101;
        near(dc.b[0], b);
        near(dc.flow_offset[0], b * 3_f64.to_radians());
        near(dc.rate[0][0], 0.42);
        assert_eq!(dc.rate[1][0], f64::INFINITY);
        near(dc.rate[2][0], 0.60);
        near(dc.network.branches()[0].x, 0.1 * 0.95 * 0.95);
        dc.scale_to_stated_voltages().unwrap();
        dc.scale_to_stated_voltages().unwrap();
        let expected = b * 1.04 * 0.97 / (1.06 * 0.95);
        near(dc.b[0], expected);
        near(dc.flow_offset[0], expected * 3_f64.to_radians());
        assert!(dc.branch_flows(&[0.]).is_err());
        assert!(dc.branch_flows(&[f64::NAN, 0.]).is_err());
    }
}

#[test]
fn failed_voltage_scaling_keeps_both_vectors_intact() {
    let mut net = transformer();
    net.branches_mut().push(line(1, 2, 0.2));
    let mut dc = DcModel::from_network(&net).unwrap();
    let before = (dc.b.clone(), dc.flow_offset.clone());
    dc.network.branches_mut()[1].tap = 1e-310;
    assert!(dc.scale_to_stated_voltages().is_err());
    assert_eq!(before, (dc.b, dc.flow_offset));
}

#[test]
fn fixed_and_projected_transfers_enter_the_balance_once() {
    let mut net = network(2, vec![line(1, 2, 0.1)]);
    net.loads_mut().push(Load::new(BusId(2), 50., 2.));
    net.shunts_mut().push(Shunt::new(BusId(1), 1., -4.));
    let mut line = powerio::Hvdc::new(BusId(1), BusId(2));
    line.pf = 27.;
    line.pt = 25.;
    net.hvdc_mut().push(line);
    for source in [&net, &net.to_normalized().unwrap()] {
        let dc = DcModel::from_network(source).unwrap();
        assert_eq!(dc.hvdc, [0., 0.]);
        assert_eq!(dc.gen_source_rows, [Some(0), None, None]);
        assert_eq!(dc.gen_synthetic, [false, true, true]);
        assert_eq!(dc.gen_bus, [0, 0, 1]);
        near(dc.gen_pg[0], 0.65);
        near(dc.gen_pg[1], -0.27);
        near(dc.gen_pg[2], 0.25);
        near(dc.demand[1], 0.5);
        near(dc.shunt_conductance[0], 0.01);
        assert_eq!(
            dc.dc_links,
            [DcLink {
                source_row: 0,
                buses: vec![0, 1],
                machines: vec![1, 2]
            }]
        );
        let fixed = DcPfInstance::from_network(source.clone()).unwrap();
        let native = DcModel::from_instance(&fixed).unwrap();
        near(native.hvdc[0], -0.27);
        near(native.hvdc[1], 0.25);
        assert_eq!(native.gen_ids, [1]);
        let ignore =
            DcPfInstance::from_network_with_hvdc(source.clone(), powerio_tx::HvdcTreatment::Ignore)
                .unwrap();
        let ignored = DcModel::from_instance(&ignore).unwrap();
        assert_eq!(ignored.hvdc, [0., 0.]);
        assert_eq!(ignored.gen_ids, [1]);
        assert!(ignored
            .diagnostics()
            .iter()
            .any(|d| d.code() == "BUILD.HVDC.IGNORED"));
    }
}

#[test]
fn active_rows_survive_a_merge_and_island_cut_in_source_numbering() {
    let mut inactive = line(4, 5, 0.1);
    inactive.in_service = false;
    let mut circuit = line(4, 5, 0.2);
    circuit.extras.insert("id".into(), json!("A"));
    let mut net = network(5, vec![line(1, 2, 0.2), line(3, 4, 0.), inactive, circuit]);
    net.generators_mut().push(Generator::new(BusId(3)));
    let options = Prepare::new(
        MergeRule::Exact,
        IslandChoice::Containing { bus: 4 },
        Hvdc::Inject,
    );
    let prepared = prepare(&net, &options).unwrap();
    let dc = DcModel::from_prepared(prepared).unwrap();
    assert_eq!((dc.n, dc.m, dc.k), (2, 1, 1));
    assert_eq!(dc.bus_numbering(), BusNumbering::Survivor);
    assert_eq!(dc.report_bus(dc.br_from[0]), 3);
    assert_eq!(dc.carrier(4), 3);
    assert_eq!(dc.branch_ids, [2]);
    assert_eq!(dc.gen_ids, [1]);
    assert_eq!(dc.gen_source_rows, [Some(1)]);
    assert_eq!(dc.branch_source_rows, [Some(3)]);
    assert_eq!(dc.uncarried_branches().len(), 2);
    assert_eq!(dc.place("branch", 3), Placed::Row(1));
    assert!(matches!(dc.place("branch", 4), Placed::Gone(_)));
    let id = dc.branch_identity(0);
    assert_eq!((id.from_bus, id.to_bus, id.circuit.as_str()), (4, 5, "A"));
    assert_eq!(dc.parsed().branches().len(), 4);
    assert_eq!(dc.source().branches().len(), 2);
}

#[test]
fn switch_columns_keep_original_terminals_and_circuit() {
    let mut net = network(3, vec![line(1, 2, 0.1)]);
    let mut s = Switch::new(BusId(3), BusId(2), true);
    s.extras.insert("psse_ckt".into(), json!("S"));
    s.extras.insert("psse_xpu".into(), json!(0.04));
    net.switches_mut()
        .extend([Switch::new(BusId(3), BusId(2), false), s]);
    let dc = DcModel::from_network(&net).unwrap();
    assert_eq!(dc.switch_branch(0), None);
    assert_eq!(dc.switch_branch(1), Some(1));
    assert_eq!(dc.branch_source_rows, [Some(0), None]);
    let id = dc.branch_identity(1);
    assert_eq!(id.switch_row, Some(1));
    assert_eq!((id.from_bus, id.to_bus, id.circuit.as_str()), (3, 2, "S"));
    near(dc.b[1], -25.);
}

fn three_winding() -> Transformer3W {
    Transformer3W::new(
        [1, 2, 3].map(|id| Winding::new(BusId(id))),
        // Finite star reactances of 0.055, 0.045 and 0.085 pu on 100 MVA.
        [0.1, 0.13, 0.14].map(|x| Impedance::new(0., x, 100.)),
    )
}

#[test]
fn inactive_legs_leave_holes_in_winding_order() {
    let mut net = network(3, vec![]);
    let mut t = three_winding();
    // A live ideal star leg has no finite operator row. Use exact binary
    // fractions so the second leg is zero even before PowerIO 0.12.8.
    t.z = [0.125, 0.25, 0.375].map(|x| Impedance::new(0., x, 100.));
    net.transformers_3w_mut().push(t);
    let error = DcModel::from_network(&net).unwrap_err();
    assert!(error.message.contains("ZERO_IMPEDANCE"), "{error:?}");
    net.transformers_3w_mut()[0].set_winding_in_service([true, false, true]);
    let dc = DcModel::from_network(&net).unwrap();
    assert_eq!(dc.live, [true, false, true, true]);
    assert!(dc.is_star_bus(3));
    assert_eq!(dc.transformer_3w_windings, [vec![0, 1]]);
    assert_eq!(dc.winding_index(0, 1), None);
    assert_eq!(dc.winding_branch(0, BusId(3)), Some(1));
    assert_eq!(dc.branch_source_rows, [None, None]);
    let id = dc.branch_identity(1);
    assert_eq!(id.three_winding_buses, Some([1, 2, 3]));
    assert_eq!(id.from_bus, 3);
    assert_eq!(id.winding, Some(3));
    assert_eq!(id.to_bus, dc.bus_ids[3]);
    assert_eq!(dc.branch_ids, [1, 3]);
}

#[test]
fn original_winding_terminal_survives_a_bus_merge() {
    let mut net = network(4, vec![line(1, 2, 0.)]);
    let mut t = three_winding();
    t.windings[0].bus = BusId(4);
    net.transformers_3w_mut().push(t);
    let options = Prepare::new(MergeRule::Exact, IslandChoice::Reference, Hvdc::Inject);
    let dc = DcModel::prepared(&net, &options).unwrap();
    assert_eq!(dc.carrier(2), 1);
    assert_eq!(dc.winding_branch(0, BusId(1)), Some(1));
    assert_eq!(dc.winding_index(0, 0), Some(0));
    assert_eq!(dc.winding_index(0, 1), Some(1));
    assert_eq!(dc.branch_identity(1).from_bus, 2);
    assert_eq!(dc.branch_identity(1).winding, Some(2));
    assert_eq!(dc.report_bus(dc.br_from[1]), 1);
}

#[test]
fn a_tie_across_two_live_windings_cannot_be_silently_dropped() {
    let mut net = network(3, vec![line(1, 2, 0.)]);
    net.transformers_3w_mut().push(three_winding());
    let options = Prepare::new(MergeRule::Exact, IslandChoice::Reference, Hvdc::Inject);
    let study = prepare(&net, &options).unwrap();
    assert_eq!(study.place("branch", 0), Placed::Row(0));
    assert!(study
        .report()
        .notes
        .iter()
        .any(|d| d.contains("WINDING_PAIR_KEPT")));
    let error = DcModel::from_prepared(study).unwrap_err();
    assert!(error.message.contains("ZERO_IMPEDANCE"));
}

#[test]
fn supplied_instances_require_one_live_island_and_supported_devices() {
    let mut net = network(3, vec![line(1, 2, 0.1)]);
    assert!(DcModel::from_instance(&DcPfInstance::from_network(net.clone()).unwrap()).is_err());
    let prepared = DcModel::from_network(&net).unwrap();
    assert_eq!(prepared.live, [true, true, false]);
    net.storage_mut().push(powerio::Storage::new(BusId(1)));
    assert_eq!(
        DcModel::from_network(&net).unwrap_err().code,
        crate::ErrorCode::Unsupported
    );
    net.storage_mut()[0].in_service = false;
    assert!(DcModel::from_network(&net).is_ok());
}

#[test]
fn typed_modules_keep_diagnostics_and_stop_on_errors() {
    use powerio::{Diagnostic, DiagnosticCode, DiagnosticSeverity, PioModule, PioValue};
    let mut dynamic = PioModule::new(PioValue::BalancedNetwork(transformer()));
    let finding = |severity| {
        Diagnostic::new(
            DiagnosticCode::new("READ.TEST.FINDING").unwrap(),
            severity,
            "study finding",
        )
    };
    dynamic
        .add_diagnostic(finding(DiagnosticSeverity::Warning))
        .unwrap();
    let mut typed = crate::ir::balanced_module(dynamic).unwrap();
    let study = DcModel::from_module(&typed, &Prepare::default()).unwrap();
    assert_eq!(study.diagnostics(), typed.diagnostics());
    assert!(study
        .preparation
        .notes
        .iter()
        .any(|n| n.contains("READ.TEST.FINDING")));
    typed
        .add_diagnostic(finding(DiagnosticSeverity::Error))
        .unwrap();
    assert!(DcModel::from_module(&typed, &Prepare::default()).is_err());
}

#[test]
fn supplied_bus_specifications_cannot_override_individual_equipment_silently() {
    use powerio_prob::{AcBusSpecification as Spec, AcPfInstance};
    let ac = AcPfInstance::new(
        transformer(),
        vec![
            Spec::Reference { vm: 1.04, va: 0. },
            Spec::Pq { p: -10., q: -1. },
        ],
    )
    .unwrap();
    let (dc, _) = ac.to_dc_pf();
    assert_eq!(
        DcModel::from_instance(&dc).unwrap_err().code,
        crate::ErrorCode::Unsupported
    );
}

#[test]
fn projected_boundary_terminals_keep_their_original_link_row() {
    let mut net = network(4, vec![line(1, 2, 0.1), line(3, 4, 0.1)]);
    let mut off = powerio::Hvdc::new(BusId(1), BusId(4));
    off.in_service = false;
    let mut transfer = powerio::Hvdc::new(BusId(3), BusId(2));
    transfer.pf = 28.;
    transfer.pt = 26.;
    net.hvdc_mut().extend([off, transfer]);
    for island in [IslandChoice::Reference, IslandChoice::Containing { bus: 2 }] {
        let options = Prepare::new(MergeRule::None, island, Hvdc::Inject);
        let dc = DcModel::prepared(&net, &options).unwrap();
        assert_eq!(dc.dc_links.len(), 1);
        assert_eq!(dc.dc_links[0].source_row, 1);
        assert_eq!(dc.dc_links[0].machines, [1]);
        assert_eq!(dc.gen_source_rows, [Some(0), None]);
        assert_eq!(dc.gen_bus, [0, 1]);
        near(dc.gen_pg[1], 0.26);
        near(dc.preparation.hvdc_boundary_mw, 26.);
        assert_eq!(dc.preparation.hvdc_boundary, 1);
        assert!(dc.hvdc.iter().all(|&x| x == 0.));
    }
}

#[test]
fn a_supplied_instance_cannot_impersonate_projected_equipment() {
    let reject = |net: BalancedNetwork| {
        let instance = DcPfInstance::from_network(net).unwrap();
        let error = DcModel::from_instance(&instance).unwrap_err();
        assert_eq!(error.code, crate::ErrorCode::InvalidInput);
        assert!(error.message.contains("reserved"));
    };
    for uid in [
        "tellegen:hvdc:5:to",
        "tellegen:hvdc:2:from",
        "tellegen:svc:1",
    ] {
        let mut net = transformer();
        net.generators_mut()[0].uid = Some(uid.into());
        reject(net);
    }
    let mut net = transformer();
    net.branches_mut()[0].uid = Some("tellegen:switch:4".into());
    reject(net);
}

#[test]
fn supplied_instances_keep_only_inactive_equipment_on_isolated_buses() {
    let mut net = network(3, vec![line(1, 2, 0.1)]);
    net.buses_mut()[2].kind = BusType::Isolated;
    let mut b = line(2, 3, 0.1);
    b.in_service = false;
    net.branches_mut().push(b);
    let mut g = Generator::new(BusId(3));
    g.pg = 12.;
    g.in_service = false;
    net.generators_mut().push(g);
    let mut load = Load::new(BusId(3), 19., 3.);
    load.in_service = false;
    net.loads_mut().push(load);
    let mut shunt = Shunt::new(BusId(3), 2., 3.);
    shunt.in_service = false;
    net.shunts_mut().push(shunt);
    let supplied = |n| DcModel::from_instance(&DcPfInstance::from_network(n).unwrap());
    let model = supplied(net.clone()).unwrap();
    assert_eq!(model.live, [true, true, false]);
    assert_eq!(model.gen_bus, [0]);
    assert_eq!(model.demand[2], 0.);
    assert_eq!(model.shunt_conductance[2], 0.);
    for kind in ["generator", "load", "shunt", "branch"] {
        let mut active = net.clone();
        match kind {
            "generator" => active.generators_mut()[1].in_service = true,
            "load" => active.loads_mut()[0].in_service = true,
            "shunt" => active.shunts_mut()[0].in_service = true,
            _ => active.branches_mut()[1].in_service = true,
        }
        let error = supplied(active.clone()).unwrap_err();
        assert!(error.message.contains(kind) && error.message.contains("isolated bus 3"));
        let prepared = DcModel::from_network(&active).unwrap();
        assert_eq!(prepared.live, model.live);
        assert_eq!(prepared.gen_bus, model.gen_bus);
        assert_eq!(prepared.demand, model.demand);
        assert_eq!(prepared.shunt_conductance, model.shunt_conductance);
    }
}

#[test]
fn zero_dc_slope_is_reported_without_losing_the_ac_branch() {
    let mut resistor = line(2, 1, 0.);
    resistor.r = 0.1;
    let mut net = network(2, vec![resistor]);
    net.buses_mut()[1].vm = 0.96;
    for with_other_path in [false, true] {
        if with_other_path {
            net.branches_mut().push(line(1, 2, 0.1));
        }
        for model in [
            DcModel::from_network(&net).unwrap(),
            DcModel::from_instance(&DcPfInstance::from_network(net.clone()).unwrap()).unwrap(),
        ] {
            assert_eq!(model.b[0], 0.);
            assert_eq!(model.branch_source_rows[0], Some(0));
            assert_eq!(model.branch_flows(&[0., -0.3]).unwrap()[0], 0.);
            assert!(model
                .preparation
                .notes
                .iter()
                .any(|note| note.contains("row 0 between buses 2 and 1")
                    && note.contains("zero DC slope")));
            let ac = crate::contingency::pi::pi_branches(&model).unwrap();
            let powers = ac
                .flows(&[1., 0.96], &[0.; 2], &ac.tap, &ac.shift, |_| true)
                .unwrap();
            near(powers.pf[0], -0.384);
            near(powers.pt[0], 0.4);
        }
    }
}

#[test]
fn supplied_windings_and_native_transfers_respect_bus_status() {
    let mut net = network(3, vec![line(1, 2, 0.1)]);
    net.buses_mut()[2].kind = BusType::Isolated;
    let mut link = powerio::Hvdc::new(BusId(1), BusId(3));
    link.pf = 20.;
    link.pt = 19.;
    net.hvdc_mut().push(link);
    let supplied = |net| DcModel::from_instance(&DcPfInstance::from_network(net).unwrap());
    let dc = supplied(net.clone()).unwrap();
    assert_eq!(dc.hvdc, [0.; 3]);
    assert!(!dc.diagnostics().is_empty());
    net.transformers_3w_mut().push(three_winding());
    assert!(supplied(net.clone())
        .unwrap_err()
        .message
        .contains("isolated bus 3"));
    net.transformers_3w_mut()[0].set_winding_in_service([true, true, false]);
    assert_eq!(supplied(net).unwrap().live, [true, true, false, true]);
}

#[test]
fn underflow_cannot_turn_a_nonzero_slope_into_a_disconnect() {
    let mut dc = DcModel::from_network(&transformer()).unwrap();
    let before = dc.b.clone();
    for b in dc.network.buses_mut() {
        b.vm = 1e-200;
    }
    assert!(dc.scale_to_stated_voltages().is_err());
    assert_eq!(dc.b, before);
}

#[test]
fn initially_isolated_hvdc_ends_cannot_create_a_boundary_transfer() {
    let mut net = network(4, vec![line(1, 2, 0.1)]);
    net.buses_mut()[2].kind = BusType::Isolated;
    for (from, to) in [(3, 2), (1, 3), (4, 2)] {
        let mut link = powerio::Hvdc::new(BusId(from), BusId(to));
        link.pf = 14.;
        link.pt = 13.;
        net.hvdc_mut().push(link);
    }
    let report = devices::project(&net, true).unwrap().report;
    assert_eq!(report.inactive_hvdc, [0, 1]);
    assert_eq!(report.lines, [(2, [1, 2])]);
    for island in [IslandChoice::Reference, IslandChoice::Containing { bus: 1 }] {
        let options = Prepare::new(MergeRule::None, island, Hvdc::Inject);
        let study = prepare(&net, &options).unwrap();
        assert_eq!(study.hvdc_terminals(0), [None, None]);
        assert_eq!(study.hvdc_terminals(1), [None, None]);
        assert_eq!(study.report().hvdc_boundary, 1);
        near(study.report().hvdc_boundary_mw, 13.);
        let dc = DcModel::from_prepared(study).unwrap();
        assert_eq!(dc.k, 2);
        assert_eq!(dc.dc_links.len(), 1);
        assert_eq!(dc.dc_links[0].source_row, 2);
        near(dc.gen_pg[1], 0.13);
        assert_eq!(
            dc.preparation
                .notes
                .iter()
                .filter(|note| note.contains("BUILD.HVDC.TERMINAL_INACTIVE"))
                .count(),
            2
        );
    }
    assert!(net.hvdc().iter().all(|h| h.in_service));
}

#[test]
fn exchange_and_typed_zero_ratings_remain_distinct_on_both_orientations() {
    use crate::model::{parse_matpower, CASE3};

    let mut net = parse_matpower(&CASE3.replace("250 250 250", "0 0 0")).unwrap();
    assert!(net
        .branches()
        .iter()
        .all(|br| [br.rate_a, br.rate_b, br.rate_c] == [f64::INFINITY; 3]));
    for (index, branch) in net.branches_mut().iter_mut().enumerate() {
        let mut limits = [f64::INFINITY; 3];
        limits[index] = 0.;
        limits[(index + 1) % 3] = 47.;
        [branch.rate_a, branch.rate_b, branch.rate_c] = limits;
    }
    let mut reversed = net.clone();
    for branch in reversed.branches_mut() {
        std::mem::swap(&mut branch.from, &mut branch.to);
    }
    for net in [net, reversed] {
        for source in [&net, &net.to_normalized().unwrap()] {
            let instance = DcPfInstance::from_network(source.clone()).unwrap();
            for dc in [
                DcModel::from_network(source).unwrap(),
                DcModel::from_instance(&instance).unwrap(),
            ] {
                for e in 0..dc.m {
                    assert_eq!(dc.rate[e][e], 0.);
                    near(dc.rate[(e + 1) % 3][e], 0.47);
                    assert_eq!(dc.rate[(e + 2) % 3][e], f64::INFINITY);
                }
                assert_eq!(
                    crate::contingency::pi::pi_branches(&dc).unwrap().rate,
                    dc.rate
                );
            }
        }
    }
}

#[test]
fn each_winding_keeps_zero_and_absent_ratings_through_partial_lowering() {
    for live in [[true; 3], [true, false, true]] {
        let mut net = network(3, vec![line(1, 2, 0.1), line(1, 3, 0.1)]);
        let mut t = three_winding();
        t.set_winding_in_service(live);
        for (i, w) in t.windings.iter_mut().enumerate() {
            let mut values = [f64::INFINITY; 3];
            values[i] = 0.;
            [w.rate_a, w.rate_b, w.rate_c] = values;
        }
        net.transformers_3w_mut().push(t);
        for source in [&net, &net.to_normalized().unwrap()] {
            let dc = DcModel::from_network(source).unwrap();
            for (position, &on) in live.iter().enumerate() {
                let column = dc.winding_index(0, position);
                assert_eq!(column.is_some(), on);
                if let Some(e) = column {
                    near(dc.b[e as usize], -1. / [0.055, 0.045, 0.085][position]);
                    for r in 0..3 {
                        assert_eq!(
                            dc.rate[r][e as usize],
                            if r == position { 0. } else { f64::INFINITY }
                        );
                    }
                }
            }
            assert_eq!(
                crate::contingency::pi::pi_branches(&dc).unwrap().rate,
                dc.rate
            );
        }
    }
}

#[test]
fn invalid_or_underflowing_ratings_do_not_remove_a_constraint() {
    for bad in [-1., f64::NAN, f64::NEG_INFINITY, f64::from_bits(1)] {
        for set in 0..3 {
            let mut values = [f64::INFINITY; 3];
            values[set] = bad;
            for (from, to) in [(1, 2), (2, 1)] {
                let mut b = line(from, to, 0.1);
                [b.rate_a, b.rate_b, b.rate_c] = values;
                let net = network(2, vec![b]);
                assert!(DcModel::from_network(&net).is_err(), "{bad} set {set}");
            }
            for position in 0..3 {
                let mut t = three_winding();
                let w = &mut t.windings[position];
                [w.rate_a, w.rate_b, w.rate_c] = values;
                let mut net = network(3, vec![]);
                net.transformers_3w_mut().push(t);
                assert!(
                    DcModel::from_network(&net).is_err(),
                    "{bad} set {set}, winding {position}"
                );
            }
        }
    }
}

#[test]
fn dc_and_stated_flows_require_one_binary_state_per_column() {
    let mut dc = DcModel::from_network(&transformer()).unwrap();
    for sw in [vec![0.5], vec![-1.], vec![2.], vec![1., 1.], vec![]] {
        dc.sw = sw;
        assert!(dc.branch_flows(&[0., 0.]).is_err());
        assert!(crate::contingency::stated::stated_flows(&dc).is_err());
    }
}

#[test]
fn switch_orientation_retains_typed_zero_and_raw_emergency_semantics() {
    use powerio_tx::{ClosedSwitchPolicy, NormalizeSettings};
    let settings = NormalizeSettings::default().with_closed_switches(ClosedSwitchPolicy::Keep);
    for (from, to) in [(1, 2), (2, 1)] {
        let mut net = network(2, vec![]);
        let mut switch = Switch::new(BusId(from), BusId(to), true);
        switch.thermal_rating = Some(0.);
        switch.extras.insert("psse_rate2".into(), json!(0));
        switch.extras.insert("psse_rate3".into(), json!(75));
        net.switches_mut().push(switch);
        let normalized = net.to_normalized_with(&settings).unwrap().0.network;
        for source in [&net, &normalized] {
            let dc = DcModel::from_network(source).unwrap();
            assert_eq!(dc.rate, [vec![0.], vec![f64::INFINITY], vec![0.75]]);
            assert_eq!(
                crate::contingency::pi::pi_branches(&dc).unwrap().rate,
                dc.rate
            );
        }
    }
}

#[test]
fn bare_bus_terminator_keeps_load_in_screening_demand() {
    let raw = "0,100,33,0,0,60
SIMPLE TRANSFER
ONE GENERATOR AND ONE LOAD
1,'SOURCE',138,3,1,1,1,1,0
2,'LOAD',138,1,1,1,1,1,0
0
2,'1',1,1,1,32,8,0,0,0,0,1,1,0
0 / END OF LOAD DATA, BEGIN FIXED SHUNT DATA
0 / END OF FIXED SHUNT DATA, BEGIN GENERATOR DATA
1,'1',32,0,60,-60,1,0,100,0,0.2,0,0,1,1,100,100,0
0 / END OF GENERATOR DATA, BEGIN BRANCH DATA
1,2,'1',0,0.1,0,90,100,110,0,0,0,0,1
0 / END OF BRANCH DATA
Q
";
    let source = powerio::Source::from_memory("transfer.raw", raw.as_bytes().to_vec()).unwrap();
    let typed = crate::ir::balanced_module(powerio::parse(source).unwrap()).unwrap();
    let model = DcModel::from_module(&typed, &Prepare::default()).unwrap();
    near(model.demand[1], 0.32);
}

#[test]
fn omitted_series_facts_cannot_be_screened_as_a_passive_line() {
    let doc = json!({"network":{
        "caseid":{"fields":["rev","sbase","basfrq"],"data":[35,100,60]},
        "bus":{"fields":["ibus","name","baskv","ide"],"data":[[1,"A",115,3],[2,"B",115,1]]},
        "generator":{"fields":["ibus","machid","stat","vs","pt","pb"],"data":[[1,"1",1,1,100,0]]},
        "acline":{"fields":["ibus","jbus","ckt","rpu","xpu","stat"],"data":[[1,2,"L",0,0.2,1]]},
        "facts":{"fields":["name","ibus","jbus","mode","vset","shmx"],"data":[["Series",2,1,1,1,22]]}
    }});
    let source =
        powerio::Source::from_memory("series.rawx", serde_json::to_vec(&doc).unwrap()).unwrap();
    let typed = crate::ir::balanced_module(powerio::parse(source).unwrap()).unwrap();
    let err = DcModel::from_module(&typed, &Prepare::default()).unwrap_err();
    assert_eq!(err.code, crate::ErrorCode::Unsupported);
    assert!(err.message.contains("FACTS") && err.message.contains("SECTION_UNSUPPORTED"));
    assert!(err.message.contains("Series"));
}

#[test]
fn unrelated_section_warnings_are_retained() {
    let mut typed = powerio::PioModule::new(transformer());
    let section = &powerio_tx::diagnostics::codes::READ_PSSE_SECTION_UNSUPPORTED;
    typed
        .add_diagnostic(powerio::Diagnostic::of(
            section,
            "PSS/E SUBSTATION section (1 record line) is not modeled",
        ))
        .unwrap();
    let study = DcModel::from_module(&typed, &Prepare::default()).unwrap();
    assert_eq!(study.diagnostics(), typed.diagnostics());
}
