use super::*;
use crate::contingency::{IslandChoice, MergeRule, Prepare};
use powerio::{BalancedNetwork, Branch, Bus, BusType, Generator, Load, LoadVoltageModel};

fn grid() -> BalancedNetwork {
    let buses = [10, 22, 23]
        .map(|id| {
            Bus::new(
                BusId(id),
                if id == 10 { BusType::Ref } else { BusType::Pq },
                115.,
            )
        })
        .to_vec();
    let lines = vec![
        Branch::new(BusId(10), BusId(22), 0., 0.15),
        Branch::new(BusId(22), BusId(23), 0., 0.),
    ];
    let mut net = BalancedNetwork::in_memory("source rows", 100., buses, lines);
    for (id, pg, on) in [
        (10, 20., true),
        (22, 10., true),
        (23, 30., true),
        (23, 8., false),
    ] {
        let mut machine = Generator::new(BusId(id));
        machine.pg = pg;
        machine.pmax = 90.;
        machine.in_service = on;
        net.generators_mut().push(machine);
    }
    net.loads_mut().push(Load::new(BusId(22), 40., 10.));
    let mut load = Load::new(BusId(23), 20., 8.);
    load.voltage_model = Some(LoadVoltageModel::Zip {
        p_constant_power: 8.,
        q_constant_power: 2.,
        p_constant_current: 10.,
        q_constant_current: 2.,
        p_constant_impedance: 2.,
        q_constant_impedance: 4.,
        v_nom: None,
        load_type: None,
        scaling: None,
    });
    net.loads_mut().push(load);
    net
}

fn prepared(net: &BalancedNetwork) -> DcModel {
    let options = Prepare {
        merge: MergeRule::Exact,
        island: IslandChoice::Largest,
        ..Default::default()
    };
    DcModel::prepared(net, &options).unwrap()
}

fn one(model: &DcModel, action: &str) -> ResolvedCase {
    let cases =
        crate::contingency::tara::read_con(&format!("CONTINGENCY 'C'\n{action}\nEND\nEND\n"))
            .unwrap();
    resolve_list(&cases, model, &model.gen_pg).cases.remove(0)
}

fn near(lhs: f64, rhs: f64) {
    assert!((lhs - rhs).abs() < 1e-11, "{lhs} != {rhs}");
}

fn change(model: &DcModel, action: &str, expected: f64) -> ResolvedCase {
    let case = one(model, action);
    assert!(case.unresolved.is_none(), "{action}: {:?}", case.unresolved);
    let k = model
        .bus_ids
        .iter()
        .position(|&id| id == model.carrier(22))
        .unwrap() as u32;
    assert!(case.injections.iter().all(|&(b, _)| b == k));
    near(case.injections.iter().map(|x| x.1).sum(), expected / 100.);
    case
}

#[test]
fn changes_use_the_file_bus_and_dispatch_before_contraction() {
    let net = grid();
    let mut dc = prepared(&net);
    change(&dc, "CHANGE BUS 22 LOAD BY -50%", 20.);
    change(&dc, "CHANGE BUS 23 LOAD BY -50%", 10.);
    change(&dc, "SET BUS 22 LOAD TO 19 MW", 21.);
    change(
        &dc,
        "CHANGE BUS 22 LOAD BY -50%\nCHANGE BUS 23 LOAD BY -50%",
        30.,
    );
    change(&dc, "CHANGE BUS 22 GENERATION BY -50%", -5.);
    change(&dc, "CHANGE BUS 23 GENERATION BY -50%", -15.);
    dc.gen_pg[2] = 0.26;
    change(&dc, "CHANGE BUS 23 GENERATION BY -50%", -13.);
    change(
        &dc,
        "ADD MACHINE 2 TO BUS 23\nCHANGE BUS 23 GENERATION BY -50%",
        -9.,
    );
    change(
        &dc,
        "ADD MACHINE 2 TO BUS 23\nCHANGE BUS 22 GENERATION BY -50%",
        3.,
    );
    change(
        &dc,
        "REMOVE MACHINE 1 FROM BUS 23\nCHANGE BUS 22 GENERATION BY -50%",
        -31.,
    );
    change(
        &dc,
        "REMOVE LOAD FROM BUS 23\nCHANGE BUS 22 LOAD BY -50%",
        40.,
    );
}

#[test]
fn zip_changes_scale_all_terms_and_keep_their_signs() {
    let net = grid();
    let dc = prepared(&net);
    for action in [
        "CHANGE BUS 23 LOAD BY -50%",
        "SET BUS 23 LOAD TO 10 MW",
        "DECREASE BUS 23 LOAD BY 10 MW",
    ] {
        let case = change(&dc, action, 10.);
        assert_eq!((case.bus_changes.len(), case.zip_changes.len()), (1, 1));
        let (k, ip, iq) = case.bus_changes[0];
        let (j, dp, dq) = case.zip_changes[0];
        assert_eq!(k, j);
        for v in [0.90, 1., 1.07] {
            near(ip - dp[0] * v - dp[1] * v * v, (4. + 5. * v + v * v) / 100.);
            near(iq - dq[0] * v - dq[1] * v * v, (1. + v + 2. * v * v) / 100.);
        }
    }
}

#[test]
fn reject_invalid_or_conflicting_edits_without_leaking_partial_changes() {
    let net = grid();
    let dc = prepared(&net);
    for action in [
        "REMOVE LOAD FROM BUS 22\nCHANGE BUS 22 LOAD BY -50%",
        "REMOVE MACHINE 1 FROM BUS 22\nCHANGE BUS 22 GENERATION BY -50%",
        "CHANGE BUS 23 LOAD BY -10%\nREMOVE LOAD FROM BUS 23",
        "CHANGE BUS 22 GENERATION BY -10%\nREMOVE MACHINE 1 FROM BUS 22",
        "CHANGE BUS 23 GENERATION BY -10%\nADD MACHINE 2 TO BUS 23",
        "CHANGE BUS 22 GENERATION BY -10%\nCHANGE BUS 10 LOAD BY 30%",
        "SET BUS 23 LOAD TO -3 MW",
    ] {
        let r = one(&dc, action);
        assert!(r.unresolved.is_some(), "{action}");
        assert!(r.injections.is_empty() && r.bus_changes.is_empty() && r.zip_changes.is_empty());
    }
}

#[test]
fn unsupported_voltage_laws_keep_the_dc_schedule_but_block_ac_changes() {
    let mut net = grid();
    net.loads_mut()[0].voltage_model = Some(LoadVoltageModel::Exponential {
        p: 40.,
        q: 10.,
        v_nom: None,
        gamma_p: 1.1,
        gamma_q: 1.3,
    });
    let dc = prepared(&net);
    let case = change(&dc, "CHANGE BUS 22 LOAD BY -50%", 20.);
    assert!(case.ac_unresolved.is_some());
}

#[test]
fn normalized_zip_coefficients_and_reactive_only_demand_follow_percent_edits() {
    let mut net = grid();
    net.branches_mut()[1].x = 0.05;
    net.loads_mut()[0].p = 0.;
    for source in [&net, &net.to_normalized().unwrap()] {
        let dc = prepared(source);
        let bus = source.loads()[1].bus;
        let case = one(&dc, &format!("INCREASE BUS {bus} LOAD BY 50 PERCENT"));
        assert!(case.unresolved.is_none(), "{:?}", case.unresolved);
        near(case.injections[0].1, -0.10);
        near(case.bus_changes[0].1, -0.04);
        near(case.bus_changes[0].2, -0.01);
        near(case.zip_changes[0].1[0], 0.05);
        near(case.zip_changes[0].2[1], 0.02);
        let bus = source.loads()[0].bus;
        let case = one(&dc, &format!("CHANGE BUS {bus} LOAD BY -30%"));
        assert!(case.injections.is_empty());
        near(case.bus_changes[0].2, 0.03);
    }
}

#[test]
fn absent_or_isolated_rows_do_not_borrow_neighboring_schedules() {
    let mut net = grid();
    net.loads_mut()[1].in_service = false;
    net.generators_mut()[2].in_service = false;
    let dc = prepared(&net);
    for text in [
        "INCREASE BUS 23 LOAD BY 5 MW",
        "INCREASE BUS 23 GENERATION BY 5 MW",
    ] {
        assert!(one(&dc, text).unresolved.is_some(), "{text}");
    }
    net.buses_mut()[2].kind = BusType::Isolated;
    let dc = prepared(&net);
    let change = one(&dc, "CHANGE BUS 23 LOAD BY -10%");
    assert!(change.unresolved.is_some() && change.injections.is_empty());
}

#[test]
fn ac_refusals_preserve_the_named_position_and_dialect() {
    let mut source = grid();
    source.loads_mut()[0].voltage_model = Some(LoadVoltageModel::Exponential {
        p: 40.,
        q: 10.,
        v_nom: None,
        gamma_p: 1.1,
        gamma_q: 1.3,
    });
    let dc = prepared(&source);
    let list = crate::contingency::tara::read_con(
        "CONTINGENCY 'C'\nCHANGE BUS 22 LOAD BY -50%\nEND\nEND\n",
    )
    .unwrap();
    let expanded = expand_list(&list, &dc);
    let changes = resolve_list(&expanded, &dc, &dc.gen_pg);
    assert_eq!(changes.cases[0].columns(), 1);
    let ac = changes.for_ac();
    assert_eq!(ac.dialect, list.dialect);
    assert_eq!(ac.heads[0].name, "C");
    assert_eq!(ac.cases[0].columns(), 0);
    assert!(ac.cases[0].unresolved.is_some());
}
