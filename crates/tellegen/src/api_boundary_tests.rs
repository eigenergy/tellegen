//! Tests for what crosses the engine boundary beside the numbers: the kind of
//! objective an OPF solved, and the code each error carries.

use super::super::model::CASE3;
use super::*;
use serde_json::Value;

fn case3() -> BalancedNetwork {
    crate::model::parse_matpower(CASE3).expect("parse")
}

fn module_json(value: powerio::PioValue) -> String {
    crate::ir::serialize_module(&powerio::PioModule::new(value)).expect("module JSON")
}

fn case3_module() -> String {
    module_json(powerio::PioValue::BalancedNetwork(case3()))
}

fn feasibility_dc_module() -> String {
    let instance = DcOpfInstance::from_network(case3())
        .expect("instance")
        .with_objective(powerio_prob::Objective::none());
    module_json(powerio::PioValue::DcOpfInstance(instance))
}

fn solved(module: &str, request: &str) -> Value {
    let text = solve_module_json(module, request).expect("solve");
    serde_json::from_str(&text).expect("response JSON")
}

fn failure(module: &str, request: &str) -> EngineError {
    let error = solve_module_output_json(module, request).expect_err("must fail");
    // The older entry point returns the same text with no code.
    let plain = solve_module_json(module, request).expect_err("must fail");
    assert_eq!(plain, error.message);
    assert_eq!(error.to_string(), plain);
    error
}

#[test]
fn older_diagnostics_distinguish_unknown_from_zero_unserved_load() {
    let old = serde_json::json!({
        "code": "island_deenergized", "message": "Unserved island", "buses": [2]
    });
    let diagnostic: SolveDiagnostic = serde_json::from_value(old.clone()).unwrap();
    assert_eq!(diagnostic.unserved_mw, None);
    assert_eq!(serde_json::to_value(&diagnostic).unwrap(), old);
    let mut measured = diagnostic.clone();
    measured.unserved_mw = Some(0.0);
    assert_ne!(diagnostic, measured);
}

fn case3_with_open_winding() -> String {
    let mut net = case3();
    net.branches_mut()[1].in_service = false;
    let mut idle = net.generators()[0].clone();
    idle.in_service = false;
    idle.uid = Some("idle-generator".into());
    net.generators_mut().insert(1, idle);
    let mut windings = [1, 2, 3].map(|id| powerio::Winding::new(powerio::BusId(id)));
    for winding in &mut windings {
        winding.rate_a = net.base_mva();
    }
    let z = powerio::Impedance::new(0.02, 0.2, net.base_mva());
    let mut transformer = powerio::Transformer3W::new(windings, [z; 3]);
    transformer.set_winding_in_service([true, false, true]);
    net.transformers_3w_mut().push(transformer);
    module_json(PioValue::BalancedNetwork(net))
}

#[test]
fn branch_ids_keep_the_positions_of_open_lines_and_windings() {
    let module = case3_with_open_winding();

    // Lines occupy rows 1–3 and the transformer adds rows 4–6.
    for request in [
        r#"{"formulation":"dcopf"}"#,
        #[cfg(feature = "sensitivity")]
        r#"{"formulation":"dcpf"}"#,
        #[cfg(feature = "sensitivity")]
        r#"{"formulation":"acpf"}"#,
        #[cfg(feature = "conic")]
        r#"{"formulation":"socwr"}"#,
        #[cfg(feature = "acopf")]
        r#"{"formulation":"acopf","limits":{"thermal":{"branches":[6]}}}"#,
    ] {
        let response = solved(&module, request);
        let flows = response["flows"].as_array().unwrap();
        let ids: Vec<_> = flows
            .iter()
            .map(|f| f["branch"].as_u64().unwrap())
            .collect();
        assert_eq!(ids, [1, 3, 4, 6], "{request}");
        if let Some(dispatch) = response["dispatch"].as_array() {
            let gens: Vec<_> = dispatch
                .iter()
                .map(|g| g["gen"].as_u64().unwrap())
                .collect();
            assert_eq!(gens, [1, 3], "{request}");
        }
    }
    #[cfg(feature = "acopf")]
    {
        let request = r#"{"formulation":"acopf","limits":{"thermal":{"branches":[5]}}}"#;
        let error = failure(&module, request);
        assert!(
            error.message.contains("unknown thermal limit branch 5"),
            "{error}"
        );
    }
}

#[cfg(feature = "sensitivity")]
#[test]
fn saved_studies_keep_winding_limits_and_distinguish_open_terminals_from_zero_flow() {
    let module = case3_with_open_winding();
    let settings = serde_json::from_value(serde_json::json!({
        "calculation": "dcopf",
        "overrides": { "thermal": { "branches": [6] } }
    }))
    .unwrap();
    let dc = crate::Study::new_with_settings(&module, &settings).unwrap();
    let saved = dc.save_instance_module().unwrap();
    crate::Study::new(&saved, Problem::DcOpf).expect("replay selected winding limit");

    let exact = crate::ir::deserialize_module(&dc.save_exact_module().unwrap()).unwrap();
    let PioValue::DcOpfSolution(solution) = exact.value() else {
        panic!("expected DC OPF solution")
    };
    let p = solution.three_winding_transformer_terminal_active_powers()[0].p_mw;
    assert!(p[1].is_nan());
    let flows = dc.solution().flows.as_ref().unwrap();
    for (winding, id) in [(0, 4), (2, 6)] {
        let flow = flows.iter().find(|f| f.branch == id).unwrap();
        assert!((p[winding] - flow.pf).abs() < 1e-9);
    }

    #[cfg(feature = "conic")]
    {
        let soc = crate::Study::new(&module, Problem::Socwr).unwrap();
        let exact = crate::ir::deserialize_module(&soc.save_exact_module().unwrap()).unwrap();
        let PioValue::SocwrOpfSolution(solution) = exact.value() else {
            panic!("expected SOCWR solution")
        };
        let terminal = &solution.values().three_winding_transformer_terminal_powers[0];
        assert!(terminal.p_mw[1].is_nan() && terminal.q_mvar[1].is_nan());
        let flows = soc.solution().flows.as_ref().unwrap();
        for (winding, id) in [(0, 4), (2, 6)] {
            let flow = flows.iter().find(|f| f.branch == id).unwrap();
            assert!((terminal.p_mw[winding] - flow.pf).abs() < 1e-9);
            assert!((terminal.q_mvar[winding] - flow.qf.unwrap()).abs() < 1e-9);
        }
    }
}

#[test]
fn deenergizing_an_island_preserves_the_other_transformers_star_and_windings() {
    let mut net = crate::model::parse_matpower(crate::model::CASE3_TWIN).unwrap();
    for generator in &mut net.generators_mut()[2..] {
        generator.in_service = false;
    }
    let base = net.base_mva();
    let transformer = |ids: [usize; 3]| {
        let windings = ids.map(|id| {
            let mut w = powerio::Winding::new(powerio::BusId(id));
            w.rate_a = base;
            w
        });
        let z = powerio::Impedance::new(0.02, 0.2, base);
        powerio::Transformer3W::new(windings, [z; 3])
    };
    let mut idle = transformer([1, 2, 3]);
    idle.in_service = false;
    net.transformers_3w_mut()
        .extend([idle, transformer([4, 5, 6]), transformer([1, 2, 3])]);
    let module = module_json(PioValue::BalancedNetwork(net));

    // The idle unit has no rows. The unsupplied island owns star 7 and
    // windings 7–9 in the input topology, even after the solve drops it.
    for formulation in [
        "dcopf",
        #[cfg(feature = "sensitivity")]
        "dcpf",
        #[cfg(feature = "sensitivity")]
        "acpf",
        #[cfg(feature = "conic")]
        "socwr",
    ] {
        let response = solved(&module, &format!(r#"{{"formulation":"{formulation}"}}"#));
        let ids = |table: &str, key: &str| {
            response[table]
                .as_array()
                .unwrap()
                .iter()
                .map(|row| row[key].as_u64().unwrap())
                .collect::<Vec<_>>()
        };
        let voltage = if formulation == "socwr" { "w" } else { "va" };
        assert_eq!(ids(voltage, "bus"), [1, 2, 3, 8], "{formulation}");
        assert_eq!(
            ids("flows", "branch"),
            [1, 2, 3, 10, 11, 12],
            "{formulation}"
        );
    }
}

#[test]
fn dc_opf_reports_cost_for_a_case_with_generator_costs() {
    let response = solved(&case3_module(), "");
    assert_eq!(response["formulation"], "dcopf");
    assert_eq!(response["objective_kind"], "cost");
    assert!(response["objective"].as_f64().unwrap() > 0.0);
    assert!(response["lmp"].is_array());
}

#[test]
fn dc_opf_reports_feasibility_when_the_instance_declares_no_cost() {
    let response = solved(&feasibility_dc_module(), "");
    assert_eq!(response["objective_kind"], "feasibility");
    assert_eq!(response["objective"], 0.0);
    assert!(response["lmp"].is_null());
}

#[test]
fn the_declared_kind_agrees_with_the_prepared_objective() {
    let cost = DcOpfInstance::from_network(case3()).expect("instance");
    let none = cost.clone().with_objective(powerio_prob::Objective::none());
    for (instance, kind) in [
        (cost, ObjectiveKind::Cost),
        (none, ObjectiveKind::Feasibility),
    ] {
        assert_eq!(ObjectiveKind::declared(instance.objective()), Some(kind));
        let model = DcNetwork::from_instance(&instance).expect("model");
        assert_eq!(ObjectiveKind::of(model.objective), Some(kind));
        let output = solve_instance_output(&instance, &SolveRequest::default()).expect("solve");
        assert_eq!(output.objective_kind, Some(kind));
        assert_eq!(kind.as_str(), serde_json::to_value(kind).unwrap());
    }
}

#[cfg(feature = "sensitivity")]
#[test]
fn power_flows_report_no_objective_kind() {
    for formulation in ["dcpf", "acpf"] {
        let response = solved(
            &case3_module(),
            &format!(r#"{{"formulation":"{formulation}"}}"#),
        );
        assert_eq!(response["formulation"], formulation);
        assert!(response.get("objective_kind").is_none(), "{formulation}");
    }
}

#[cfg(feature = "conic")]
#[test]
fn socwr_reports_the_objective_kind() {
    let response = solved(&case3_module(), r#"{"formulation":"socwr"}"#);
    assert_eq!(response["objective_kind"], "cost");

    let instance = AcOpfInstance::from_network(case3())
        .expect("instance")
        .with_objective(powerio_prob::Objective::none());
    let module = module_json(powerio::PioValue::AcOpfInstance(instance));
    let response = solved(&module, r#"{"formulation":"socwr"}"#);
    assert_eq!(response["objective_kind"], "feasibility");
    assert!(response["lmp"].is_null());
}

#[cfg(feature = "acopf")]
#[test]
fn ac_opf_reports_the_objective_kind() {
    let response = solved(&case3_module(), r#"{"formulation":"acopf"}"#);
    assert_eq!(response["objective_kind"], "cost");

    let instance = AcOpfInstance::from_network(case3())
        .expect("instance")
        .with_objective(powerio_prob::Objective::none());
    let module = module_json(powerio::PioValue::AcOpfInstance(instance));
    let response = solved(&module, r#"{"formulation":"acopf"}"#);
    assert_eq!(response["objective_kind"], "feasibility");
}

#[test]
fn a_solve_output_round_trips_and_reads_older_responses() {
    let text = solve_module_json(&case3_module(), "").expect("solve");
    let output: SolveOutput = serde_json::from_str(&text).expect("output");
    assert_eq!(output.objective_kind, Some(ObjectiveKind::Cost));
    let again: Value = serde_json::to_value(&output).expect("value");
    assert_eq!(again, serde_json::from_str::<Value>(&text).unwrap());

    // A response written before the field existed has no `objective_kind`,
    // and a reader of the plain response ignores the new field.
    let mut older = again.clone();
    older.as_object_mut().unwrap().remove("objective_kind");
    let read: SolveOutput = serde_json::from_value(older).expect("older output");
    assert_eq!(read.objective_kind, None);
    let plain: SolveResponse = serde_json::from_value(again).expect("plain response");
    assert_eq!(plain.objective, output.response.objective);
}

#[cfg(feature = "sensitivity")]
#[test]
fn a_study_reports_the_objective_kind_of_its_current_case() {
    let cost = crate::Study::new(&case3_module(), Problem::DcOpf).expect("study");
    assert_eq!(cost.objective_kind(), Some(ObjectiveKind::Cost));
    let output = serde_json::to_value(cost.solution_output()).expect("value");
    assert_eq!(output["objective_kind"], "cost");
    assert_eq!(output["formulation"], "dcopf");

    let feasibility = crate::Study::new(&feasibility_dc_module(), Problem::DcOpf).expect("study");
    assert_eq!(
        feasibility.objective_kind(),
        Some(ObjectiveKind::Feasibility)
    );

    let flow = crate::Study::new(&case3_module(), Problem::AcPf).expect("study");
    assert_eq!(flow.objective_kind(), None);
    let output = serde_json::to_value(flow.solution_output()).expect("value");
    assert!(output.get("objective_kind").is_none());
}

#[test]
fn input_and_request_errors_carry_their_codes() {
    let module = case3_module();
    let cases = [
        (
            "not a module".to_owned(),
            String::new(),
            ErrorCode::InvalidInput,
        ),
        (
            module.clone(),
            "{not json".to_owned(),
            ErrorCode::InvalidRequest,
        ),
        (
            module.clone(),
            r#"{"options":{"shed":true}}"#.to_owned(),
            ErrorCode::InvalidRequest,
        ),
        (
            module.clone(),
            r#"{"edits":{"deltas":{"99999":10.0}}}"#.to_owned(),
            ErrorCode::UnknownElement,
        ),
        (
            module.clone(),
            r#"{"edits":{"deltas":{"2":-1e9}}}"#.to_owned(),
            ErrorCode::OutOfRange,
        ),
        (
            module.clone(),
            r#"{"edits":{"rates":{"1":-1e9}}}"#.to_owned(),
            ErrorCode::OutOfRange,
        ),
        (
            module.clone(),
            r#"{"start":"case"}"#.to_owned(),
            ErrorCode::Unsupported,
        ),
        (
            module.clone(),
            r#"{"limits":{"thermal":{"branches":[99]}}}"#.to_owned(),
            ErrorCode::UnknownElement,
        ),
        (
            module.clone(),
            r#"{"limits":{"lazy":{"max_rounds":0}}}"#.to_owned(),
            ErrorCode::OutOfRange,
        ),
        (
            feasibility_dc_module(),
            r#"{"formulation":"socwr"}"#.to_owned(),
            ErrorCode::Unsupported,
        ),
    ];
    for (module, request, code) in cases {
        let error = failure(&module, &request);
        assert_eq!(error.code, code, "{request}: {error}");
    }
}

#[cfg(feature = "sensitivity")]
#[test]
fn power_flow_requests_the_formulation_cannot_honor_are_unsupported() {
    let module = case3_module();
    for request in [
        r#"{"formulation":"dcpf","edits":{"rates":{"1":5.0}}}"#,
        r#"{"formulation":"acpf","edits":{"rates":{"1":5.0}}}"#,
        r#"{"formulation":"acpf","limits":{}}"#,
        r#"{"formulation":"acpf","sensitivities":[{"operand":{"Price":"Active"},"parameter":{"Demand":"Active"}}]}"#,
    ] {
        let error = failure(&module, request);
        assert_eq!(error.code, ErrorCode::Unsupported, "{request}: {error}");
    }
}

#[cfg(feature = "sensitivity")]
#[test]
fn dc_power_flow_refuses_a_sensitivity_request() {
    let module = case3_module();
    let request = r#"{"formulation":"dcpf","sensitivities":[{"operand":{"Flow":{"power":"Active","end":"From"}},"parameter":{"Demand":"Active"}}]}"#;
    let error = failure(&module, request);
    assert_eq!(error.code, ErrorCode::Unsupported);
    assert!(
        error
            .message
            .contains("sensitivities are not supported by dcpf"),
        "{error}"
    );
    // Without the request the same power flow solves and lists none.
    let response = solved(&module, r#"{"formulation":"dcpf"}"#);
    assert!(response.get("sensitivities").is_none());
}

#[test]
fn solver_failures_carry_their_codes() {
    // Generation capacity below the load: no feasible dispatch.
    let mut network = case3();
    for generator in network.generators_mut() {
        generator.pmax = 40.0;
    }
    let instance = DcOpfInstance::from_network(network).expect("instance");
    let error = solve_instance_output(&instance, &SolveRequest::default()).expect_err("infeasible");
    assert_eq!(error.code, ErrorCode::Infeasible);
    assert!(error.message.contains("solve infeasible"), "{error}");
    assert_eq!(
        solve_instance(&instance, &SolveRequest::default()).unwrap_err(),
        error.message
    );

    let cancel = Arc::new(AtomicBool::new(true));
    let error = solve_module_output_json_cancellable(&case3_module(), "", Some(cancel))
        .expect_err("cancelled");
    assert_eq!(error.code, ErrorCode::Cancelled);
    assert_eq!(error.message, "calculation cancelled");
}

#[test]
fn a_typed_code_matches_the_code_read_from_its_message() {
    // Callers of the string entry points get the code from
    // `ErrorCode::from_message`; it must agree with the typed one for the
    // failures both can name.
    let module = case3_module();
    for request in [
        "{not json",
        r#"{"edits":{"deltas":{"99999":10.0}}}"#,
        r#"{"edits":{"deltas":{"2":-1e9}}}"#,
        r#"{"start":"case"}"#,
    ] {
        let error = failure(&module, request);
        assert_eq!(
            ErrorCode::from_message(&error.message),
            Some(error.code),
            "{error}"
        );
    }
}

#[cfg(feature = "sensitivity")]
#[test]
fn a_solution_from_another_model_is_refused_by_the_dc_sensitivity_system() {
    let text = CASE3
        .replace(" 2 0 0 3 0.11  5   0;", " 1 0 0 3 0 0 50 5 250 405;")
        .replace(" 2 0 0 3 0.085 1.2 0;", " 1 0 0 2 0 0 270 135;");
    let piecewise = DcNetwork::from_network(&crate::model::parse_matpower(&text).expect("parse"))
        .expect("piecewise model");
    let plain = DcNetwork::from_network(&case3()).expect("model");
    let plain_solution = dc_opf_cancellable(&plain, None).expect("solve");
    let piecewise_solution = dc_opf_cancellable(&piecewise, None).expect("solve");

    assert!(crate::sens::DcKkt::new(&piecewise, &piecewise_solution).is_ok());
    let error = match crate::sens::DcKkt::new(&piecewise, &plain_solution) {
        Ok(_) => panic!("a solution without piecewise values must be refused"),
        Err(error) => error,
    };
    assert!(
        error.to_string().contains("piecewise cost values"),
        "{error}"
    );
}

fn compare_prepared(module: &str, request: &str, prepared: &PreparedModule) {
    let cold = solve_module_controlled_json(module, request, SolveControl::new());
    let hot = prepared
        .solve_controlled(request, SolveControl::new())
        .map(|outcome| serde_json::to_string(&outcome).unwrap());
    assert_eq!(hot, cold, "{request}");
}

#[test]
fn prepared_module_reuses_an_unedited_base_and_separates_dc_conventions() {
    let module = case3_module();
    let prepared = PreparedModule::from_json(&module).unwrap();
    let current = || Arc::clone(prepared.current.lock().unwrap().as_ref().unwrap());
    compare_prepared(&module, "", &prepared);
    let original = current();
    assert!(original.models.dc.get().unwrap().is_ok());
    for request in [
        r#"{"edits":{"deltas":{"2":25},"rates":{"3":5}}}"#,
        r#"{"edits":{"deltas":{"2":-1e9}}}"#,
        r#"{"edits":{"deltas":{"9999":1}}}"#,
        r#"{"solver":{"max_iterations":1}}"#,
        "{",
        "{}",
    ] {
        compare_prepared(&module, request, &prepared);
        assert!(Arc::ptr_eq(&current(), &original));
    }
    let cancel = SolveControl::new().with_stop(Arc::new(AtomicBool::new(true)));
    let error = prepared.solve_controlled("", cancel).unwrap_err();
    assert_eq!(error.code, ErrorCode::Cancelled);
    let changed = r#"{"branch_susceptance_formula":"tap_adjusted_reactance"}"#;
    compare_prepared(&module, changed, &prepared);
    assert!(!Arc::ptr_eq(&current(), &original));
    compare_prepared(&module, "", &prepared);
}

#[test]
fn prepared_dc_instance_keeps_its_formula_and_objective() {
    let instance = DcOpfInstance::from_network(case3())
        .unwrap()
        .with_branch_susceptance_formula(powerio::BranchSusceptanceFormula::ReactanceOnly)
        .with_objective(powerio_prob::Objective::none());
    let module = module_json(PioValue::DcOpfInstance(instance));
    let prepared = PreparedModule::from_json(&module).unwrap();
    for request in [
        "",
        r#"{"edits":{"deltas":{"2":2}}}"#,
        r#"{"branch_susceptance_formula":"series_susceptance"}"#,
        r#"{"formulation":"dcpf"}"#,
        "{}",
    ] {
        compare_prepared(&module, request, &prepared);
    }
    let result = prepared.solve_controlled("", SolveControl::new()).unwrap();
    let json = serde_json::to_value(result).unwrap();
    assert_eq!(json["branch_susceptance_formula"], "reactance_only");
    assert_eq!(json["objective_kind"], "feasibility");
    assert!(json.get("lmp").is_none());
}

#[cfg(feature = "sensitivity")]
#[test]
fn prepared_ac_instance_reuses_its_model_across_starts_and_edits() {
    let instance = AcPfInstance::from_network(case3()).unwrap();
    let module = module_json(PioValue::AcPfInstance(instance));
    let prepared = PreparedModule::from_json(&module).unwrap();
    compare_prepared(&module, r#"{"formulation":"acpf"}"#, &prepared);
    let original = prepared.current.lock().unwrap().clone().unwrap();
    assert!(original.models.ac.get().unwrap().is_ok());
    for request in [
        r#"{"formulation":"acpf","start":"case"}"#,
        r#"{"formulation":"acpf","edits":{"deltas":{"2":5}}}"#,
        r#"{"formulation":"acpf","edits":{"rates":{"1":5}}}"#,
        r#"{"formulation":"acpf"}"#,
    ] {
        compare_prepared(&module, request, &prepared);
        let current = prepared.current.lock().unwrap();
        assert!(Arc::ptr_eq(current.as_ref().unwrap(), &original));
    }
    compare_prepared(&module, "", &prepared);
}

#[cfg(feature = "conic")]
#[test]
fn prepared_conic_instance_keeps_its_feasibility_objective() {
    let instance = AcOpfInstance::from_network(case3())
        .unwrap()
        .with_objective(powerio_prob::Objective::none());
    let module = module_json(PioValue::AcOpfInstance(instance));
    let prepared = PreparedModule::from_json(&module).unwrap();
    for request in [
        r#"{"formulation":"socwr"}"#,
        r#"{"formulation":"socwr","edits":{"rates":{"1":5}}}"#,
        r#"{"formulation":"acpf"}"#,
        r#"{"formulation":"socwr"}"#,
    ] {
        compare_prepared(&module, request, &prepared);
    }
}
