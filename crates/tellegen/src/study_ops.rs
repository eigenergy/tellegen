//! Shared application operations for browser, CLI, and agent adapters.

use crate::document::*;
use crate::exploration::{decision_edits, ExactCandidate, SearchOptions};
use crate::objective::{DecisionSpace, Intervention, StudyObjective};
use crate::{ElementKey, Problem, Study};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct CreateStudy {
    pub id: String,
    pub title: String,
    pub input: String,
    /// Original network data before interactive edits, when available.
    #[serde(default)]
    pub base_input: Option<String>,
    #[cfg_attr(feature = "schema", schemars(schema_with = "study_formulation_schema"))]
    pub formulation: Problem,
    #[serde(default)]
    pub branch_susceptance_formula: Option<crate::DcFormula>,
    #[serde(default)]
    pub request: String,
    #[serde(default)]
    pub interpretation: String,
    pub objective: Option<StudyObjective>,
    pub decisions: Option<DecisionSpace>,
    pub success_value: Option<f64>,
    /// A saved solution must belong to the supplied instance.
    pub solution: Option<String>,
    pub view: Option<crate::SolveResponse>,
    pub display: Option<CreateDisplay>,
    pub model_details: Option<crate::preparation::ModelDetails>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct CreateDisplay {
    pub case_id: String,
    pub geo_layer: String,
    #[serde(default)]
    pub layers: Vec<String>,
    pub camera: Option<Camera>,
    #[serde(default)]
    pub diagram_camera: Option<DiagramCamera>,
}

#[cfg(feature = "schema")]
fn study_formulation_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    let formulations = if cfg!(feature = "conic") {
        vec!["dcopf", "acpf", "socwr"]
    } else {
        vec!["dcopf", "acpf"]
    };
    schemars::json_schema!({ "type": "string", "enum": formulations })
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct StudyRequest {
    pub expected_revision: u64,
    pub operation: StudyOperation,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum StudyOperation {
    Inspect {
        state: String,
    },
    Branch {
        state: String,
        rationale: String,
    },
    ReviseGoal {
        goal: GoalRevision,
    },
    Compare {
        left: String,
        right: String,
        goal: Option<String>,
    },
    Propose {
        state: String,
        goal: String,
        options: SearchOptions,
        rationale: String,
    },
    EditDemand {
        state: String,
        goal: Option<String>,
        #[serde(default = "default_true")]
        constrain_to_goal: bool,
        #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 65536)))]
        changes: Vec<DemandAdjustment>,
        rationale: String,
    },
    RestoreBase {
        state: String,
        goal: Option<String>,
        rationale: String,
    },
    RecordEvidence {
        state: String,
        goal: Option<String>,
        sensitivity: bool,
        assessed_recommendation: Option<String>,
        rationale: String,
        evidence: serde_json::Value,
    },
    /// The calling UI or native user action must authorize this exact binding.
    Apply {
        proposal: String,
        state: String,
        goal: Option<String>,
        base_state: String,
    },
}

fn default_true() -> bool {
    true
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct DemandAdjustment {
    pub bus: ElementKey,
    /// Signed increment to the selected state's demand, in MW.
    pub delta_mw: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct DemandChange {
    pub bus: ElementKey,
    pub base_mw: f64,
    pub demand_mw: f64,
    pub delta_mw: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Comparison {
    pub goal: Option<String>,
    pub left: String,
    pub right: String,
    pub left_value: Option<f64>,
    pub right_value: Option<f64>,
    pub improvement: Option<f64>,
    pub left_view: Option<crate::SolveResponse>,
    pub right_view: Option<crate::SolveResponse>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct StudyOperationResult {
    pub summary: StudySummary,
    pub experiment: Option<String>,
    pub inspected_view: Option<crate::SolveResponse>,
    pub comparison: Option<Comparison>,
    #[serde(default)]
    pub demand_changes: Option<Vec<DemandChange>>,
}

/// Study results for JSON callers, including the objective declared by each state.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "schema", schemars(rename = "StudyOperationResult"))]
pub struct StudyOperationOutput {
    pub summary: StudySummary,
    pub experiment: Option<String>,
    pub inspected_view: Option<crate::SolveOutput>,
    pub comparison: Option<ComparisonOutput>,
    pub demand_changes: Option<Vec<DemandChange>>,
}

/// Two saved results with their respective objective declarations.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "schema", schemars(rename = "Comparison"))]
pub struct ComparisonOutput {
    pub goal: Option<String>,
    pub left: String,
    pub right: String,
    pub left_value: Option<f64>,
    pub right_value: Option<f64>,
    pub improvement: Option<f64>,
    pub left_view: Option<crate::SolveOutput>,
    pub right_view: Option<crate::SolveOutput>,
}

impl StudyOperationResult {
    /// Prepare JSON output without changing the stored bundle or public result fields.
    pub fn output(&self, bundle: &StudyBundle) -> Result<StudyOperationOutput, String> {
        let inspected_view = self
            .inspected_view
            .clone()
            .map(|view| {
                let state = self
                    .summary
                    .inspected_state
                    .as_deref()
                    .ok_or("inspected state is unavailable")?;
                bundle.state_output(state, view)
            })
            .transpose()?;
        let comparison = self
            .comparison
            .as_ref()
            .map(|comparison| {
                Ok::<_, String>(ComparisonOutput {
                    goal: comparison.goal.clone(),
                    left: comparison.left.clone(),
                    right: comparison.right.clone(),
                    left_value: comparison.left_value,
                    right_value: comparison.right_value,
                    improvement: comparison.improvement,
                    left_view: comparison
                        .left_view
                        .clone()
                        .map(|view| bundle.state_output(&comparison.left, view))
                        .transpose()?,
                    right_view: comparison
                        .right_view
                        .clone()
                        .map(|view| bundle.state_output(&comparison.right, view))
                        .transpose()?,
                })
            })
            .transpose()?;
        Ok(StudyOperationOutput {
            summary: self.summary.clone(),
            experiment: self.experiment.clone(),
            inspected_view,
            comparison,
            demand_changes: self.demand_changes.clone(),
        })
    }
}

pub fn create_study(request: CreateStudy) -> Result<StudyBundle, String> {
    Ok(try_create_study(request)?)
}

/// [`create_study`] with the error's code and, for a reference policy refusal
/// of the starting solve, the islands it names.
pub fn try_create_study(mut request: CreateStudy) -> Result<StudyBundle, crate::EngineError> {
    crate::dc_formula::validate(request.formulation, request.branch_susceptance_formula)?;
    if request.branch_susceptance_formula.is_some() {
        let module = crate::ir::deserialize_module(&request.input).map_err(|e| e.to_string())?;
        let module = crate::dc_formula::apply_study_options(
            module,
            request.formulation,
            request.branch_susceptance_formula,
        )?;
        request.input = crate::ir::serialize_module(&module).map_err(|e| e.to_string())?;
    }
    let base_input = request.base_input.as_deref().unwrap_or(&request.input);
    if base_input != request.input {
        same_bus_identities(&input_network(base_input)?, &input_network(&request.input)?)?;
    }
    let mut bundle = StudyBundle::empty(request.id, request.title)?;
    bundle.document.base_input = Some(
        bundle.insert_artifact(StudyArtifact {
            kind: ArtifactKind::PowerioIr,
            text: request
                .base_input
                .take()
                .unwrap_or_else(|| request.input.clone()),
        })?,
    );
    if let Some(display) = request.display {
        let geography = bundle.insert_artifact(StudyArtifact {
            kind: ArtifactKind::GeoLayer,
            text: display.geo_layer,
        })?;
        let layers = display
            .layers
            .into_iter()
            .map(|text| {
                bundle.insert_artifact(StudyArtifact {
                    kind: ArtifactKind::GeoLayer,
                    text,
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        bundle.document.display = Some(DisplayContext {
            case_id: display.case_id,
            geography,
            layers,
            camera: display.camera,
            diagram_camera: display.diagram_camera,
        });
    }
    bundle.document.model_details = request.model_details;
    let goal = match (request.objective, request.decisions) {
        (Some(objective), Some(decisions)) => {
            decisions.validate(request.formulation)?;
            objective.validate(&decisions)?;
            Some((objective, decisions))
        }
        (None, None) => None,
        _ => Err("A planning goal requires both an objective and permitted changes".to_owned())?,
    };
    let mut solve_count = 0;
    let root = match (request.solution, request.view) {
        (Some(solution), Some(view)) => {
            let formulation = view.formulation;
            let output = crate::SolveOutput::new(
                view,
                crate::api::module_objective_kind(&request.input, request.formulation)?,
            );
            let evidence = serde_json::to_string(&output).map_err(|e| e.to_string())?;
            drop(output);
            let input = bundle.insert_artifact(StudyArtifact {
                kind: ArtifactKind::PowerioIr,
                text: request.input,
            })?;
            let solution = bundle.insert_artifact(StudyArtifact {
                kind: ArtifactKind::PowerioIr,
                text: solution,
            })?;
            let view = bundle.insert_artifact(StudyArtifact {
                kind: ArtifactKind::Evidence,
                text: evidence,
            })?;
            bundle.add_state(StateNode {
                parent: None,
                formulation,
                input,
                solution: Some(solution),
                view: Some(view),
                label: "Starting point".into(),
            })?
        }
        (None, None) if goal.is_some() => {
            let study = Study::try_new(&request.input, request.formulation)?;
            solve_count = 1;
            let (objective, decisions) = goal.as_ref().unwrap();
            let changes = vec![0.0; decisions.variables.len()];
            study.check_decision_state(decisions, &changes)?;
            let value = study.objective_value(objective, decisions, &changes)?;
            bundle.capture_state(
                &ExactCandidate::capture(&study, changes, value)?,
                None,
                "Starting point".into(),
            )?
        }
        (None, None) => {
            let input = bundle.insert_artifact(StudyArtifact {
                kind: ArtifactKind::PowerioIr,
                text: request.input,
            })?;
            bundle.add_state(StateNode {
                parent: None,
                formulation: request.formulation,
                input,
                solution: None,
                view: None,
                label: "Starting point".into(),
            })?
        }
        _ => Err("A saved result requires both its solution and display values".to_owned())?,
    };
    bundle.document.applied_state = Some(root.clone());
    bundle.document.inspected_state = Some(root.clone());
    if let Some((objective, decisions)) = goal {
        bundle.revise_goal(GoalRevision {
            parent: None,
            anchor_state: root.clone(),
            request: request.request,
            interpretation: request.interpretation,
            objective,
            decisions,
            success_value: request.success_value,
        })?;
    }
    if solve_count > 0 {
        let evidence = bundle.add_artifact(
            ArtifactKind::Evidence,
            serde_json::json!({"operation":"solve", "solve_count":solve_count}).to_string(),
        )?;
        bundle.add_experiment(ExperimentRecord {
            start_state: Some(root),
            goal: bundle.document.active_goal.clone(),
            kind: ExperimentKind::Counterfactual,
            rationale: "Solve the starting case".into(),
            evidence: vec![evidence],
            trials: vec![],
            result_states: vec![],
            assessed_recommendation: None,
            solve_count,
            termination: "completed".into(),
        })?;
    }
    Ok(bundle.finish_creation()?)
}

/// Apply one operation to a validated copy. Persistence adapters save the updated
/// document before making it the current Study.
pub fn execute_study(
    bundle: &mut StudyBundle,
    request: StudyRequest,
    mut cancelled: impl FnMut() -> bool,
) -> Result<StudyOperationResult, String> {
    bundle.check_revision(request.expected_revision)?;
    bundle.validate()?;
    let (experiment, comparison) =
        bundle.transaction(request.expected_revision, |next| match request.operation {
            StudyOperation::Inspect { state } => {
                next.inspect(&state)?;
                Ok((None, None))
            }
            StudyOperation::Branch { state, rationale } => {
                next.inspect(&state)?;
                let goal = next.document.active_goal.clone();
                let experiment = next.add_experiment(ExperimentRecord {
                    start_state: Some(state),
                    goal,
                    kind: ExperimentKind::Inspection,
                    rationale,
                    evidence: vec![],
                    trials: vec![],
                    result_states: vec![],
                    assessed_recommendation: None,
                    solve_count: 0,
                    termination: "branch_selected".into(),
                })?;
                Ok((Some(experiment), None))
            }
            StudyOperation::ReviseGoal { goal } => {
                next.revise_goal(goal)?;
                Ok((None, None))
            }
            StudyOperation::Compare { left, right, goal } => {
                let comparison = compare_states_optional(next, &left, &right, goal.as_deref())?;
                let evidence = next.add_artifact(
                    ArtifactKind::Evidence,
                    serde_json::to_string(&comparison).map_err(|e| e.to_string())?,
                )?;
                let experiment = next.add_experiment(ExperimentRecord {
                    start_state: Some(left),
                    goal,
                    kind: ExperimentKind::Inspection,
                    rationale: "Compare exact saved candidates under the selected goal revision"
                        .into(),
                    evidence: vec![evidence],
                    trials: vec![],
                    result_states: vec![],
                    assessed_recommendation: None,
                    solve_count: 0,
                    termination: "completed".into(),
                })?;
                Ok((Some(experiment), Some(comparison)))
            }
            StudyOperation::EditDemand {
                state,
                goal,
                changes,
                constrain_to_goal,
                rationale,
            } => {
                let id = counterfactual(
                    next,
                    &state,
                    goal.as_deref(),
                    Some(changes),
                    constrain_to_goal,
                    rationale,
                    &mut cancelled,
                )?;
                Ok((Some(id), None))
            }
            StudyOperation::RestoreBase {
                state,
                goal,
                rationale,
            } => {
                let id = counterfactual(
                    next,
                    &state,
                    goal.as_deref(),
                    None,
                    false,
                    rationale,
                    &mut cancelled,
                )?;
                Ok((Some(id), None))
            }
            StudyOperation::RecordEvidence {
                state,
                goal,
                sensitivity,
                assessed_recommendation,
                rationale,
                evidence,
            } => {
                let artifact = next.add_artifact(ArtifactKind::Evidence, evidence.to_string())?;
                let experiment = next.add_experiment(ExperimentRecord {
                    start_state: Some(state),
                    goal,
                    kind: if assessed_recommendation.is_some() {
                        ExperimentKind::Challenge
                    } else if sensitivity {
                        ExperimentKind::Sensitivity
                    } else {
                        ExperimentKind::Inspection
                    },
                    rationale,
                    evidence: vec![artifact],
                    trials: vec![],
                    result_states: vec![],
                    assessed_recommendation,
                    solve_count: 0,
                    termination: "completed".into(),
                })?;
                Ok((Some(experiment), None))
            }
            StudyOperation::Propose {
                state,
                goal,
                options,
                rationale,
            } => {
                options.validate()?;
                let experiment = propose(next, &state, &goal, &options, rationale, &mut cancelled)?;
                Ok((Some(experiment), None))
            }
            StudyOperation::Apply {
                proposal,
                state,
                goal,
                base_state,
            } => {
                let record = next
                    .document
                    .experiments
                    .get(&proposal)
                    .ok_or("proposal is unavailable")?;
                if !matches!(
                    record.kind,
                    ExperimentKind::Planning | ExperimentKind::Counterfactual
                ) || record.goal != goal
                    || record.start_state.as_ref() != Some(&base_state)
                    || next.document.active_goal != goal
                    || next.document.recommended_state.as_ref() != Some(&state)
                    || !record.result_states.contains(&state)
                {
                    return Err(
                        "proposal approval no longer matches the goal, base and recommended state"
                            .into(),
                    );
                }
                next.add_decision(DecisionRecord {
                    experiment: proposal.clone(),
                    state: Some(state.clone()),
                    choice: DecisionKind::Apply,
                    rationale: "Explicitly applied the proposal bound to this goal and base state"
                        .into(),
                    evidence: record.evidence.clone(),
                })?;
                next.document.applied_state = Some(state.clone());
                next.inspect(&state)?;
                Ok((Some(proposal), None))
            }
        })?;
    operation_result(bundle, experiment, comparison)
}

fn operation_result(
    bundle: &StudyBundle,
    experiment: Option<String>,
    comparison: Option<Comparison>,
) -> Result<StudyOperationResult, String> {
    let inspected_view = bundle
        .document
        .inspected_state
        .as_ref()
        .filter(|state| bundle.document.states[*state].view.is_some())
        .map(|state| bundle.state_view(state))
        .transpose()?;
    Ok(StudyOperationResult {
        summary: bundle.summary(8),
        experiment,
        inspected_view,
        comparison,
        demand_changes: bundle
            .document
            .inspected_state
            .as_deref()
            .map(|state| demand_changes(bundle, state))
            .transpose()?
            .flatten(),
    })
}

/// Check for cancellation between solver runs. If cancelled, record the completed
/// trials and the best candidate found so far.
pub async fn execute_study_async<F: std::future::Future<Output = bool>>(
    bundle: &mut StudyBundle,
    request: StudyRequest,
    checkpoint: impl FnMut() -> F,
) -> Result<StudyOperationResult, String> {
    let StudyOperation::Propose {
        state,
        goal,
        options,
        rationale,
    } = request.operation
    else {
        return execute_study(bundle, request, || false);
    };
    bundle.check_revision(request.expected_revision)?;
    bundle.validate()?;
    options.validate()?;
    let mut candidate = bundle.clone();
    let experiment = propose_async(
        &mut candidate,
        &state,
        &goal,
        &options,
        rationale,
        checkpoint,
    )
    .await?;
    bundle.transaction(request.expected_revision, |next| {
        *next = candidate;
        Ok(())
    })?;
    operation_result(bundle, Some(experiment), None)
}

pub fn compare_states(
    bundle: &StudyBundle,
    left: &str,
    right: &str,
    goal_id: &str,
) -> Result<Comparison, String> {
    let goal = bundle
        .document
        .goals
        .get(goal_id)
        .ok_or("goal revision is unavailable")?;
    let evaluate = |state: &str| -> Result<(f64, crate::SolveResponse), String> {
        let view = bundle.state_view(state)?;
        let network = state_network(bundle, state)?;
        let changes = state_changes(bundle, &goal.anchor_state, state, &goal.decisions)?;
        let values = goal
            .decisions
            .variables
            .iter()
            .zip(changes)
            .map(|(v, x)| (v.id.clone(), x))
            .collect();
        let value = goal.objective.evaluate(&view, &network, &values)?.value;
        Ok((value, view))
    };
    let (left_value, left_view) = evaluate(left)?;
    let (right_value, right_view) = evaluate(right)?;
    Ok(Comparison {
        goal: Some(goal_id.into()),
        left: left.into(),
        right: right.into(),
        left_value: Some(left_value),
        right_value: Some(right_value),
        improvement: Some(left_value - right_value),
        left_view: Some(left_view),
        right_view: Some(right_view),
    })
}

fn compare_states_optional(
    bundle: &StudyBundle,
    left: &str,
    right: &str,
    goal: Option<&str>,
) -> Result<Comparison, String> {
    if let Some(goal) = goal {
        return compare_states(bundle, left, right, goal);
    }
    let view = |id: &str| -> Result<Option<crate::SolveResponse>, String> {
        let state = bundle
            .document
            .states
            .get(id)
            .ok_or("state is unavailable")?;
        state
            .view
            .as_ref()
            .map(|_| bundle.state_view(id))
            .transpose()
    };
    Ok(Comparison {
        goal: None,
        left: left.into(),
        right: right.into(),
        left_value: None,
        right_value: None,
        improvement: None,
        left_view: view(left)?,
        right_view: view(right)?,
    })
}

pub(crate) fn state_network(
    bundle: &StudyBundle,
    id: &str,
) -> Result<powerio::BalancedNetwork, String> {
    let state = bundle
        .document
        .states
        .get(id)
        .ok_or("state is unavailable")?;
    input_network(
        &bundle
            .artifacts
            .get(&state.input)
            .ok_or("state input is unavailable")?
            .text,
    )
}

pub(crate) fn input_network(text: &str) -> Result<powerio::BalancedNetwork, String> {
    network_from_value(crate::ir::deserialize_module(text)?.value())
}

fn network_from_value(value: &powerio::PioValue) -> Result<powerio::BalancedNetwork, String> {
    match value {
        powerio::PioValue::BalancedNetwork(n) => Ok(n.clone()),
        powerio::PioValue::DcOpfInstance(i) => Ok(i.network().clone()),
        powerio::PioValue::AcPfInstance(i) => Ok(i.network().clone()),
        powerio::PioValue::AcOpfInstance(i) => Ok(i.network().clone()),
        _ => Err("input must contain a balanced network or supported problem instance".into()),
    }
}

/// Materialize the edit before solving so a failed state can be repaired.
fn edited_input(text: &str, edits: &[crate::NetworkEdit]) -> Result<String, String> {
    use powerio::PioValue as V;
    let module = crate::ir::deserialize_module(text)?;
    let mut network = network_from_value(module.value())?;
    crate::study::apply_network_edits(&mut network, edits)?;
    let edited = match module.value() {
        V::AcPfInstance(pf) => {
            V::AcPfInstance(crate::study::edited_ac_pf_instance(pf, network, edits)?)
        }
        V::AcOpfInstance(opf) => V::AcOpfInstance(
            opf.clone()
                .with_network(network)
                .map_err(|e| e.to_string())?,
        ),
        V::DcOpfInstance(opf) => V::DcOpfInstance(
            opf.clone()
                .with_network(network)
                .map_err(|e| e.to_string())?,
        ),
        V::BalancedNetwork(_) => V::BalancedNetwork(network),
        _ => return Err("unsupported saved Study input".into()),
    };
    let mut module = module.map_value(|_| edited).sever_source();
    module.sever_value_targets();
    crate::ir::serialize_module(&module)
}

fn same_bus_identities(
    base: &powerio::BalancedNetwork,
    current: &powerio::BalancedNetwork,
) -> Result<(), String> {
    let ids = |net: &powerio::BalancedNetwork| {
        net.buses()
            .iter()
            .map(|b| (b.id.0, b.uid.clone()))
            .collect::<std::collections::BTreeSet<_>>()
    };
    if ids(base) != ids(current) {
        return Err("base case and selected state have different bus identities".into());
    }
    Ok(())
}

/// Sparse cumulative MW changes relative to the retained network data.
pub fn demand_changes(
    bundle: &StudyBundle,
    state: &str,
) -> Result<Option<Vec<DemandChange>>, String> {
    let Some(base) = &bundle.document.base_input else {
        return Ok(None);
    };
    let base = input_network(
        &bundle
            .artifacts
            .get(base)
            .ok_or("base case input is unavailable")?
            .text,
    )?;
    let current = state_network(bundle, state)?;
    same_bus_identities(&base, &current)?;
    let demand = |net: &powerio::BalancedNetwork| {
        let mut values = std::collections::BTreeMap::<usize, f64>::new();
        let scale = net.base_mva() / net.per_unit_base();
        for load in net.loads().iter().filter(|l| l.in_service) {
            *values.entry(load.bus.0).or_default() += load.p * scale;
        }
        values
    };
    let original = demand(&base);
    let selected = demand(&current);
    Ok(Some(
        current
            .buses()
            .iter()
            .filter_map(|b| {
                let base_mw = original.get(&b.id.0).copied().unwrap_or_default();
                let demand_mw = selected.get(&b.id.0).copied().unwrap_or_default();
                let delta_mw = demand_mw - base_mw;
                (delta_mw.abs() > 1e-9).then(|| DemandChange {
                    bus: b
                        .uid
                        .clone()
                        .map(ElementKey::Uid)
                        .unwrap_or(ElementKey::Id(b.id.0 as i64)),
                    base_mw,
                    demand_mw,
                    delta_mw,
                })
            })
            .collect(),
    ))
}

pub fn state_changes(
    bundle: &StudyBundle,
    anchor: &str,
    state: &str,
    space: &DecisionSpace,
) -> Result<Vec<f64>, String> {
    let base = state_network(bundle, anchor)?;
    let current = state_network(bundle, state)?;
    network_changes(&base, &current, space)
}

fn network_changes(
    base: &powerio::BalancedNetwork,
    current: &powerio::BalancedNetwork,
    space: &DecisionSpace,
) -> Result<Vec<f64>, String> {
    let value = |network: &powerio::BalancedNetwork,
                 v: &crate::objective::DecisionVariable|
     -> Result<f64, String> {
        let id = crate::objective::source_element_id(
            network,
            v.intervention.parameter().axis(),
            &v.element,
        )?;
        let scale = network.base_mva() / network.per_unit_base();
        match v.intervention {
            Intervention::BranchRating => network
                .branches()
                .get(id.checked_sub(1).ok_or("branch ids start at 1")?)
                .map(|b| b.rate_a * scale)
                .ok_or("branch is unavailable".into()),
            Intervention::ActiveDemand => {
                if !network.buses().iter().any(|b| b.id.0 == id) {
                    return Err("bus is unavailable".into());
                }
                Ok(network
                    .loads()
                    .iter()
                    .filter(|load| load.in_service && load.bus.0 == id)
                    .map(|load| load.p * scale)
                    .sum())
            }
        }
    };
    space
        .variables
        .iter()
        .map(|v| Ok(value(current, v)? - value(base, v)?))
        .collect()
}

/// Goal edits run on the anchor's equation set. Compare controls before
/// stripping the PowerIO module records to reconcile edited network columns.
fn check_goal_controls(formulation: Problem, anchor: &str, selected: &str) -> Result<(), String> {
    if formulation == Problem::AcPf && anchor != selected {
        let controls =
            |text| crate::study::saved_ac_controls(&crate::ir::deserialize_module(text)?);
        if controls(anchor)? != controls(selected)? {
            return Err(
                "selected state and goal anchor use different AC power flow settings".into(),
            );
        }
    }
    Ok(())
}

/// All three inputs are canonical PowerIO modules. Compare the complete
/// problem after reconciling the edited power and rating columns.
fn matches_goal_edits(anchor_input: &str, expected: &str, selected: &str) -> Result<bool, String> {
    let parse =
        |text: &str| serde_json::from_str::<serde_json::Value>(text).map_err(|e| e.to_string());
    let anchor = parse(anchor_input)?;
    let mut expected = parse(expected)?;
    let selected = parse(selected)?;
    let base = &anchor["value"]["data"];
    let target = &selected["value"]["data"];
    let data = &mut expected["value"]["data"];
    if let Some(network) = data.get_mut("network") {
        crate::network_edit::align_edited_network(
            base.get("network").unwrap_or(base),
            network,
            &target["network"],
        );
        // An AC PF instance also states the net active injection at each PQ
        // and PV bus. All other specification and initial-point fields stay exact.
        let source_specifications;
        let original = if data.get("specifications").is_some() && base.get("network").is_none() {
            // A captured starting case may retain the bare network that supplied
            // the PF controls, while later states store a typed PF instance.
            let pf = crate::model::AcNetwork::infer_pf_instance(input_network(anchor_input)?)
                .map_err(|e| e.to_string())?;
            source_specifications = serde_json::json!({"specifications": pf.specifications()});
            &source_specifications
        } else {
            base
        };
        crate::network_edit::align_edited_column(original, data, target, "specifications", "p");
    } else {
        crate::network_edit::align_edited_network(base, data, target);
    }
    Ok(expected == selected)
}

fn edit_saved_case(
    bundle: &mut StudyBundle,
    state_id: &str,
    goal: Option<&str>,
    adjustments: Option<Vec<DemandAdjustment>>,
    rationale: String,
    cancelled: &mut impl FnMut() -> bool,
) -> Result<String, String> {
    if cancelled() {
        return Err("cancelled".into());
    }
    let state = bundle
        .document
        .states
        .get(state_id)
        .ok_or("state is unavailable")?
        .clone();
    let restore = adjustments.is_none();
    let (input, label) = if let Some(adjustments) = adjustments {
        if adjustments.is_empty() || adjustments.len() > 65536 {
            return Err("Choose between 1 and 65536 demand changes".into());
        }
        let edits = adjustments
            .iter()
            .map(|a| crate::NetworkEdit::AddLoad {
                bus: a.bus.clone(),
                p_mw: a.delta_mw,
            })
            .collect::<Vec<_>>();
        let input = edited_input(&bundle.artifacts[&state.input].text, &edits)?;
        let label = if adjustments.len() == 1 {
            format!(
                "Bus {}: {:+} MW",
                adjustments[0].bus, adjustments[0].delta_mw
            )
        } else {
            format!("Demand changes at {} buses", adjustments.len())
        };
        (input, label)
    } else {
        let base = bundle
            .document
            .base_input
            .as_ref()
            .ok_or("The base case is unavailable")?;
        (bundle.artifacts[base].text.clone(), "Base case".into())
    };
    if cancelled() {
        return Err("cancelled".into());
    }
    let solved = Study::new(&input, state.formulation);
    let (result_state, failure) = match solved {
        Ok(study) => (
            bundle.capture_state(
                &ExactCandidate::capture(&study, vec![], 0.0)?,
                Some(state_id.into()),
                label,
            )?,
            None,
        ),
        Err(error) => {
            let input = bundle.add_artifact(ArtifactKind::PowerioIr, input)?;
            (
                bundle.add_state(StateNode {
                    parent: Some(state_id.into()),
                    formulation: state.formulation,
                    input,
                    solution: None,
                    view: None,
                    label,
                })?,
                Some(error),
            )
        }
    };
    let evidence = bundle.add_artifact(
        ArtifactKind::Evidence,
        serde_json::json!({
            "operation": if restore { "restore_base" } else { "edit_demand" },
            "cumulative_demand_changes": demand_changes(bundle, &result_state)?, "solve_count": 1,
            "solve_error": failure,
        })
        .to_string(),
    )?;
    let id = bundle.add_experiment(ExperimentRecord {
        start_state: Some(state_id.into()),
        goal: goal.map(String::from),
        kind: ExperimentKind::Counterfactual,
        rationale,
        evidence: vec![evidence],
        trials: vec![],
        result_states: vec![result_state.clone()],
        assessed_recommendation: None,
        solve_count: 1,
        termination: if failure.is_some() {
            "solve_failed"
        } else {
            "completed"
        }
        .into(),
    })?;
    bundle.inspect(&result_state)?;
    bundle.document.recommended_state = Some(result_state);
    Ok(id)
}

fn counterfactual(
    bundle: &mut StudyBundle,
    state_id: &str,
    goal_id: Option<&str>,
    adjustments: Option<Vec<DemandAdjustment>>,
    constrain_to_goal: bool,
    rationale: String,
    cancelled: &mut impl FnMut() -> bool,
) -> Result<String, String> {
    if bundle.document.active_goal.as_deref() != goal_id {
        return Err("operation requires the active goal revision".into());
    }
    if goal_id.is_none() || !constrain_to_goal {
        return edit_saved_case(bundle, state_id, goal_id, adjustments, rationale, cancelled);
    }
    let goal_id = goal_id.unwrap();
    let goal = bundle
        .document
        .goals
        .get(goal_id)
        .ok_or("goal is unavailable")?
        .clone();
    let state = bundle
        .document
        .states
        .get(state_id)
        .ok_or("state is unavailable")?
        .clone();
    if bundle.document.states[&goal.anchor_state].formulation != state.formulation {
        return Err("goal and selected state use different formulations".into());
    }
    let anchor = state_network(bundle, &goal.anchor_state)?;
    let current = state_network(bundle, state_id)?;
    let mut changes = network_changes(&anchor, &current, &goal.decisions)?;
    let restore = adjustments.is_none();
    let mut edits = vec![];
    let label;
    let input;
    if let Some(adjustments) = adjustments {
        if adjustments.is_empty() || adjustments.len() > 65536 {
            return Err("demand edits require between 1 and 65536 adjustments".into());
        }
        check_goal_controls(
            state.formulation,
            &bundle.artifacts[&bundle.document.states[&goal.anchor_state].input].text,
            &bundle.artifacts[&state.input].text,
        )?;
        let mut expected = anchor.clone();
        crate::study::apply_network_edits(
            &mut expected,
            &decision_edits(&goal.decisions, &changes),
        )?;
        let canonical = |network| {
            crate::ir::serialize_module(&powerio::PioModule::new(
                powerio::PioValue::BalancedNetwork(network),
            ))
        };
        let expected = canonical(expected)?;
        let selected = canonical(current.clone())?;
        if expected != selected
            && !matches_goal_edits(&canonical(anchor.clone())?, &expected, &selected)?
        {
            return Err("selected state contains changes outside the goal's permitted interventions; revise the goal first".into());
        }
        label = if adjustments.len() == 1 {
            format!(
                "Bus {}: {:+} MW",
                adjustments[0].bus, adjustments[0].delta_mw
            )
        } else {
            format!("Demand edits at {} buses", adjustments.len())
        };
        for adjustment in adjustments {
            if !adjustment.delta_mw.is_finite() {
                return Err("demand increments must be finite".into());
            }
            let bus =
                crate::objective::source_element_id(&current, crate::Axis::Bus, &adjustment.bus)?;
            let index = goal
                .decisions
                .variables
                .iter()
                .position(|v| {
                    v.intervention == Intervention::ActiveDemand
                        && crate::objective::source_element_id(
                            &current,
                            crate::Axis::Bus,
                            &v.element,
                        )
                        .ok()
                            == Some(bus)
                })
                .ok_or("demand edit is outside the goal's permitted buses")?;
            changes[index] += adjustment.delta_mw;
        }
        if !goal.decisions.within_limits(&changes, 1e-7) {
            return Err("cumulative demand edits exceed the declared bounds, increments, budget or bus count".into());
        }
        edits = decision_edits(&goal.decisions, &changes);
        input = bundle.artifacts[&bundle.document.states[&goal.anchor_state].input]
            .text
            .clone();
    } else {
        let base = bundle
            .document
            .base_input
            .as_ref()
            .ok_or("original base case is unavailable in this Study")?;
        input = bundle.artifacts[base].text.clone();
        let base = input_network(&input)?;
        same_bus_identities(&base, &current)?;
        changes = network_changes(&anchor, &base, &goal.decisions)?;
        label = "Original network base case".into();
    }
    let permitted_total = goal.decisions.feasible(&changes, 1e-7);
    let mut solve_count = 0;
    let run = (|| {
        if cancelled() {
            return Err("cancelled".into());
        }
        solve_count += 1;
        let mut study = Study::new(&input, state.formulation)?;
        if !restore {
            if cancelled() {
                return Err("cancelled".into());
            }
            solve_count += 1;
            study.commit(&edits)?;
        }
        let value = study.objective_value(&goal.objective, &goal.decisions, &changes)?;
        ExactCandidate::capture(&study, changes.clone(), value)
    })();
    let mut record = ExperimentRecord {
        start_state: Some(state_id.into()),
        goal: Some(goal_id.into()),
        kind: ExperimentKind::Counterfactual,
        rationale,
        evidence: vec![],
        trials: vec![],
        result_states: vec![],
        assessed_recommendation: None,
        solve_count,
        termination: "completed".into(),
    };
    let mut candidate = None;
    match run {
        Ok(exact) => {
            let state = bundle.capture_state(&exact, Some(state_id.into()), label)?;
            let evidence = bundle.add_artifact(
                ArtifactKind::Evidence,
                serde_json::json!({
                    "operation": if restore { "restore_base" } else { "edit_demand" },
                    "exact_value": exact.value, "goal_constraints_satisfied": permitted_total,
                    "cumulative_demand_changes": demand_changes(bundle, &state)?,
                    "solve_count": solve_count,
                })
                .to_string(),
            )?;
            record.evidence.push(evidence);
            record.result_states.push(state.clone());
            record.termination = if restore {
                "base_case_ready"
            } else if permitted_total {
                "completed"
            } else {
                "demand_total_incomplete"
            }
            .into();
            bundle.inspect(&state)?;
            if restore || permitted_total {
                candidate = Some(state);
            }
        }
        Err(error) => record.termination = error,
    }
    let evidence = record.evidence.clone();
    let id = bundle.add_experiment(record)?;
    bundle.document.recommended_state = candidate.clone();
    if let Some(state) = candidate {
        bundle.add_decision(DecisionRecord {
            experiment: id.clone(), state: Some(state), choice: DecisionKind::Recommend,
            rationale: if restore { "Exact restoration of the retained network data, awaiting explicit application" }
                else { "Demand edits satisfy the declared intervention limits and total, awaiting explicit application" }.into(),
            evidence,
        })?;
    }
    Ok(id)
}

fn propose(
    bundle: &mut StudyBundle,
    state_id: &str,
    goal_id: &str,
    options: &SearchOptions,
    rationale: String,
    cancelled: &mut impl FnMut() -> bool,
) -> Result<String, String> {
    crate::exploration::finish_synchronous(propose_async(
        bundle,
        state_id,
        goal_id,
        options,
        rationale,
        || std::future::ready(cancelled()),
    ))
}

async fn propose_async<F: std::future::Future<Output = bool>>(
    bundle: &mut StudyBundle,
    state_id: &str,
    goal_id: &str,
    options: &SearchOptions,
    rationale: String,
    mut checkpoint: impl FnMut() -> F,
) -> Result<String, String> {
    if bundle.document.active_goal.as_deref() != Some(goal_id) {
        return Err("proposal requires the active goal revision".into());
    }
    let goal = bundle
        .document
        .goals
        .get(goal_id)
        .ok_or("goal is unavailable")?
        .clone();
    let state = bundle
        .document
        .states
        .get(state_id)
        .ok_or("starting state is unavailable")?
        .clone();
    let anchor = bundle
        .document
        .states
        .get(&goal.anchor_state)
        .ok_or("goal anchor is unavailable")?;
    if state.formulation != anchor.formulation {
        return Err("goal and starting state use different formulations".into());
    }
    let changes = state_changes(bundle, &goal.anchor_state, state_id, &goal.decisions)?;
    let input = bundle
        .artifacts
        .get(&anchor.input)
        .ok_or("goal input is unavailable")?
        .text
        .clone();
    let start_input = bundle
        .artifacts
        .get(&state.input)
        .ok_or("starting input is unavailable")?
        .text
        .clone();
    let mut solve_count = 0;
    let run = async {
        if checkpoint().await {
            return Err("cancelled".into());
        }
        if options.max_solves == 0 {
            return Err("solve_budget".into());
        }
        check_goal_controls(state.formulation, &input, &start_input)?;
        solve_count += 1;
        let mut study = Study::new(&input, state.formulation)?;
        if changes.iter().any(|x| x.abs() > 1e-10) {
            if checkpoint().await {
                return Err("cancelled".into());
            }
            if solve_count >= options.max_solves {
                return Err("solve_budget".into());
            }
            solve_count += 1;
            study.replace_edits(&decision_edits(&goal.decisions, &changes))?;
        }
        let canonical = |text: &str| -> Result<String, String> {
            let module = crate::ir::deserialize_module(text)?;
            crate::ir::serialize_module(&powerio::PioModule::new(module.into_value()))
        };
        let expected = canonical(&study.save_instance_module()?)?;
        let selected = canonical(&start_input)?;
        if expected != selected && !matches_goal_edits(&canonical(&input)?, &expected, &selected)? {
            return Err(
                "starting state contains changes outside the selected goal's decisions".into(),
            );
        }
        let remaining = SearchOptions {
            max_solves: options.max_solves - solve_count,
            ..options.clone()
        };
        crate::exploration::explore_async(
            &study,
            &goal.objective,
            &goal.decisions,
            &changes,
            &remaining,
            checkpoint,
        )
        .await
    }
    .await;
    let mut record = ExperimentRecord {
        start_state: Some(state_id.into()),
        goal: Some(goal_id.into()),
        kind: ExperimentKind::Planning,
        rationale,
        evidence: vec![],
        trials: vec![],
        result_states: vec![],
        assessed_recommendation: None,
        solve_count,
        termination: "completed".into(),
    };
    let mut recommendation = None;
    match run {
        Err(error) => {
            record.termination = error;
        }
        Ok(search) => {
            record.solve_count += search.solve_count;
            record.termination = search.termination;
            let evidence = bundle.add_artifact(ArtifactKind::Evidence, serde_json::json!({ "directions": search.directions,
                "baseline_value": search.baseline_value, "solve_count": record.solve_count, "termination": record.termination }).to_string())?;
            record.evidence.push(evidence);
            let mut trial_states: Vec<Option<String>> = Vec::new();
            for (index, trial) in search.trials.into_iter().enumerate() {
                let parent = trial
                    .parent_trial
                    .and_then(|i| trial_states.get(i).cloned().flatten())
                    .unwrap_or_else(|| state_id.into());
                let exact_value = trial.exact.as_ref().map(|e| e.value);
                let saved = trial
                    .exact
                    .as_ref()
                    .map(|exact| {
                        bundle.capture_state(exact, Some(parent), format!("Trial {}", index + 1))
                    })
                    .transpose()?;
                if let Some(saved) = &saved {
                    record.result_states.push(saved.clone());
                }
                if trial.accepted {
                    recommendation = saved.clone();
                }
                trial_states.push(saved.clone());
                let evidence = bundle.add_artifact(ArtifactKind::Evidence, serde_json::json!({
                    "iteration": trial.iteration, "active_constraints_added": trial.active_constraints_added,
                    "active_constraints_removed": trial.active_constraints_removed,
                    "prediction_error": exact_value.map(|v| v - trial.predicted_value), "failure": trial.failure }).to_string())?;
                record.trials.push(TrialRecord {
                    changes: trial.changes,
                    predicted_value: Some(trial.predicted_value),
                    exact_value,
                    state: saved,
                    accepted: trial.accepted,
                    failure: trial.failure,
                    evidence: vec![evidence],
                });
            }
            if recommendation.is_none() && search.best.is_some() {
                recommendation = Some(state_id.into());
                record.result_states.push(state_id.into());
            }
        }
    }
    let evidence = record.evidence.clone();
    let id = bundle.add_experiment(record)?;
    if let Some(state) = recommendation {
        bundle.add_decision(DecisionRecord {
            experiment: id.clone(),
            state: Some(state.clone()),
            choice: DecisionKind::Recommend,
            rationale: "Best feasible candidate among the trials evaluated by the solver".into(),
            evidence,
        })?;
        bundle.document.recommended_state = Some(state);
    }
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::objective::{DecisionVariable, ObservableWeight};
    use crate::NetworkEdit;
    use crate::{Operand, Power};

    fn fixture() -> StudyBundle {
        let mut net = crate::model::parse_matpower(crate::model::CASE3).unwrap();
        net.branches_mut()[0].rate_a = 35.0;
        let input = crate::ir::serialize_module(&powerio::PioModule::new(
            powerio::PioValue::BalancedNetwork(net),
        ))
        .unwrap();
        create_study(CreateStudy {
            id: "study".into(),
            title: "Price study".into(),
            input,
            base_input: None,
            formulation: Problem::DcOpf,
            branch_susceptance_formula: None,
            request: "Lower bus 2 price".into(),
            interpretation: "Minimize bus 2 LMP with a 10 MW line upgrade budget".into(),
            objective: Some(StudyObjective::WeightedObservable {
                operand: Operand::Price(Power::Active),
                weights: vec![ObservableWeight {
                    element: 2.into(),
                    weight: 1.0,
                }],
            }),
            decisions: Some(DecisionSpace {
                variables: vec![DecisionVariable {
                    id: "line1".into(),
                    element: 1.into(),
                    intervention: Intervention::BranchRating,
                    lower: 0.0,
                    upper: 10.0,
                    increment: 1.0,
                    budget_weight: 1.0,
                }],
                total_budget: 10.0,
                max_changed_elements: 1,
                demand: None,
            }),
            success_value: None,
            display: None,
            model_details: None,
            solution: None,
            view: None,
        })
        .unwrap()
    }

    fn demand_fixture(edited_start: bool) -> StudyBundle {
        demand_fixture_with_initial_load(edited_start, 20.0, false)
    }

    fn demand_fixture_with_initial_load(
        edited_start: bool,
        bus3_mw: f64,
        normalized: bool,
    ) -> StudyBundle {
        let mut bundle = fixture();
        let root = bundle.document.applied_state.clone().unwrap();
        let input = bundle.artifacts[&bundle.document.states[&root].input]
            .text
            .clone();
        let mut network = input_network(&input).unwrap();
        for branch in network.branches_mut() {
            branch.rate_a = 1000.0;
        }
        if bus3_mw > 0.0 {
            crate::study::apply_network_edits(
                &mut network,
                &[NetworkEdit::AddLoad {
                    bus: 3.into(),
                    p_mw: bus3_mw,
                }],
            )
            .unwrap();
        }
        if normalized {
            network = network.to_normalized().unwrap();
        }
        let input = crate::ir::serialize_module(&powerio::PioModule::new(
            powerio::PioValue::BalancedNetwork(network),
        ))
        .unwrap();
        let mut original = Study::new(&input, Problem::DcOpf).unwrap();
        let base_input = original.save_instance_module().unwrap();
        if edited_start {
            original
                .commit(&[NetworkEdit::AddLoad {
                    bus: 2.into(),
                    p_mw: 3.0,
                }])
                .unwrap();
        }
        let mut goal = bundle.document.goals[&bundle.document.active_goal.clone().unwrap()].clone();
        goal.decisions = DecisionSpace {
            variables: [2, 3]
                .into_iter()
                .map(|bus| DecisionVariable {
                    id: format!("bus{bus}"),
                    element: bus.into(),
                    intervention: Intervention::ActiveDemand,
                    lower: -10.0,
                    upper: 10.0,
                    increment: 1.0,
                    budget_weight: 1.0,
                })
                .collect(),
            total_budget: 20.0,
            max_changed_elements: 2,
            demand: Some(crate::objective::DemandConstraint::Redistribution),
        };
        bundle = create_study(CreateStudy {
            id: "demand".into(),
            title: "Demand transfers".into(),
            input: original.save_instance_module().unwrap(),
            base_input: Some(base_input),
            formulation: Problem::DcOpf,
            branch_susceptance_formula: None,
            request: "Move demand between buses 2 and 3".into(),
            interpretation: "Preserve total demand with at most 10 MW per bus".into(),
            objective: Some(goal.objective),
            decisions: Some(goal.decisions),
            success_value: None,
            display: None,
            model_details: None,
            solution: None,
            view: None,
        })
        .unwrap();
        bundle
    }

    #[test]
    fn generated_study_keys_are_checked_on_import() {
        let mut bundle = demand_fixture(true);
        let saved = bundle.serialize_validated().unwrap();
        assert_eq!(
            StudyBundle::import(&saved).unwrap().export().unwrap(),
            saved
        );
        let base = bundle.document.base_input.as_ref().unwrap();
        bundle.artifacts.get_mut(base).unwrap().text.push(' ');
        let changed = serde_json::to_string(&bundle).unwrap();
        assert!(StudyBundle::import(&changed)
            .unwrap_err()
            .contains("hash mismatch"));
    }

    #[test]
    fn a_solution_cannot_serve_as_a_base_or_unsolved_input() {
        let mut bundle = demand_fixture(true);
        let root = bundle.document.applied_state.as_ref().unwrap();
        let solution = bundle.document.states[root].solution.clone().unwrap();
        bundle.document.base_input = Some(solution.clone());
        assert!(bundle
            .validate()
            .unwrap_err()
            .contains("input must contain"));
        let request = serde_json::from_value(serde_json::json!({
            "id": "unsolved", "title": "Saved case", "formulation": "dcopf",
            "input": bundle.artifacts[&solution].text,
        }))
        .unwrap();
        assert!(create_study(request)
            .unwrap_err()
            .contains("input must contain"));
    }

    #[test]
    fn output_includes_each_saved_states_declared_objective() {
        let bundle = fixture();
        let state = bundle.document.inspected_state.clone().unwrap();
        let result = StudyOperationResult {
            summary: bundle.summary(8),
            experiment: None,
            inspected_view: Some(bundle.state_view(&state).unwrap()),
            comparison: Some(Comparison {
                goal: None,
                left: state.clone(),
                right: state.clone(),
                left_value: None,
                right_value: None,
                improvement: None,
                left_view: Some(bundle.state_view(&state).unwrap()),
                right_view: Some(bundle.state_view(&state).unwrap()),
            }),
            demand_changes: None,
        };
        let before = bundle.export().unwrap();
        let json = serde_json::to_value(result.output(&bundle).unwrap()).unwrap();
        assert_eq!(json["inspected_view"]["objective_kind"], "cost");
        assert_eq!(json["comparison"]["left_view"]["objective_kind"], "cost");
        assert_eq!(json["comparison"]["right_view"]["objective_kind"], "cost");
        assert_eq!(before, bundle.export().unwrap());
    }

    #[test]
    fn demand_can_be_added_repeatedly_at_a_bus_without_an_existing_load() {
        let mut bundle = demand_fixture_with_initial_load(false, 0.0, false);
        for (bus, delta_mw) in [
            (3, 2.0),
            (3, -2.0),
            (3, 2.0),
            (2, -2.0),
            (3, 1.0),
            (2, -1.0),
        ] {
            let result = edit_demand(&mut bundle, bus, delta_mw);
            let record = &bundle.document.experiments[&result.experiment.unwrap()];
            assert_eq!(record.result_states.len(), 1);
        }
        let state = bundle.document.inspected_state.as_deref().unwrap();
        let changes = demand_changes(&bundle, state).unwrap().unwrap();
        assert_eq!(
            changes
                .iter()
                .map(|change| change.delta_mw)
                .collect::<Vec<_>>(),
            [-3.0, 3.0]
        );
    }

    fn edit_demand(bundle: &mut StudyBundle, bus: i64, delta_mw: f64) -> StudyOperationResult {
        let request = StudyRequest {
            expected_revision: bundle.document.revision,
            operation: StudyOperation::EditDemand {
                constrain_to_goal: true,
                state: bundle.document.inspected_state.clone().unwrap(),
                goal: bundle.document.active_goal.clone(),
                changes: vec![DemandAdjustment {
                    bus: bus.into(),
                    delta_mw,
                }],
                rationale: format!("Adjust bus {bus} demand by {delta_mw} MW"),
            },
        };
        execute_study(bundle, request, || false).unwrap()
    }

    #[test]
    fn normalized_saved_study_reports_physical_mw_across_edits() {
        for (bus, base, edits) in [
            (2, 90.0, [8.0, -3.0]),
            (2, 90.0, [-6.0, 1.0]),
            (3, 20.0, [1.0, 1.0]),
        ] {
            let mut bundle = demand_fixture_with_initial_load(false, 20.0, true);
            let mut expected = 0.0;
            for edit in edits {
                expected += edit;
                let result = edit_demand(&mut bundle, bus, edit);
                let changes = result.demand_changes.unwrap();
                assert_eq!(changes.len(), 1);
                let change = &changes[0];
                assert!((change.base_mw - base).abs() < 1e-9);
                assert!((change.demand_mw - (base + expected)).abs() < 1e-9);
                assert!((change.delta_mw - expected).abs() < 1e-9);
                let state = bundle.document.inspected_state.clone().unwrap();
                let goal = bundle.document.active_goal.clone().unwrap();
                let proposal = propose(
                    &mut bundle,
                    &state,
                    &goal,
                    &SearchOptions {
                        max_iterations: 0,
                        ..Default::default()
                    },
                    "Check the saved starting point".into(),
                    &mut || false,
                )
                .unwrap();
                assert_eq!(
                    bundle.document.experiments[&proposal].termination,
                    "iteration_limit"
                );
            }
            let goal = &bundle.document.goals[bundle.document.active_goal.as_ref().unwrap()];
            let state = bundle.document.inspected_state.as_ref().unwrap();
            let changes =
                state_changes(&bundle, &goal.anchor_state, state, &goal.decisions).unwrap();
            assert!((changes[(bus - 2) as usize] - expected).abs() < 1e-9);
        }
    }

    #[test]
    fn edited_pf_specification_can_be_checked_against_a_bare_network_anchor() {
        let net = crate::model::parse_matpower(crate::model::CASE3)
            .unwrap()
            .to_normalized()
            .unwrap();
        let anchor = crate::ir::serialize_module(&powerio::PioModule::new(
            powerio::PioValue::BalancedNetwork(net),
        ))
        .unwrap();
        let mut study = Study::new(&anchor, Problem::AcPf).unwrap();
        study
            .commit(&[crate::NetworkEdit::AddLoad {
                bus: 2.into(),
                p_mw: -6.0,
            }])
            .unwrap();
        let expected = study.save_instance_module().unwrap();
        let mut selected: serde_json::Value = serde_json::from_str(&expected).unwrap();
        let pq = &mut selected["value"]["data"]["specifications"][1];
        pq["p"] = pq["p"].as_f64().unwrap().next_up().into();
        assert!(matches_goal_edits(&anchor, &expected, &selected.to_string()).unwrap());
        let pq = &mut selected["value"]["data"]["specifications"][1];
        pq["q"] = pq["q"].as_f64().unwrap().next_up().into();
        assert!(!matches_goal_edits(&anchor, &expected, &selected.to_string()).unwrap());
    }

    #[test]
    fn old_goal_edits_can_retain_only_the_anchors_original_flow_fields() {
        let anchor = serde_json::json!({"value":{"data":{"branches":[
            {"rate_a":80,"solution":{"pf":3.,"pt":-3.},"extras":{"circuit":"A"}},
            {"rate_a":65,"solution":null,"extras":{"qf":1.}}
        ]}}});
        let mut old = anchor.clone();
        old["value"]["data"]["branches"][0]["rate_a"] = 90.into();
        let mut current = old.clone();
        current["value"]["data"]["branches"][0]["solution"] = serde_json::Value::Null;
        current["value"]["data"]["branches"][1]["extras"] = serde_json::json!({});
        let matches = |saved: &serde_json::Value| {
            matches_goal_edits(
                &anchor.to_string(),
                &current.to_string(),
                &saved.to_string(),
            )
            .unwrap()
        };
        assert!(matches(&current));
        assert!(matches(&old));
        for path in [
            "/0/solution/pf",
            "/1/extras/qf",
            "/0/extras/circuit",
            "/0/rate_a",
        ] {
            let mut changed = old.clone();
            *changed["value"]["data"]["branches"]
                .pointer_mut(path)
                .unwrap() = 5.into();
            assert!(!matches(&changed));
        }
        old["value"]["data"]["branches"][1]["extras"] = serde_json::json!({});
        assert!(!matches(&old));
    }

    #[test]
    fn goal_edits_require_exact_unedited_equipment_and_controls() {
        let anchor = serde_json::json!({"value":{"data":{
            "network":{"loads":[{"bus":1,"p":0.2,"q":0.1},{"bus":1,"p":-0.1,"q":0.0}],"branches":[{"rate_a":2.5,"x":0.1}]},
            "specifications":[{"kind":"pv","vm":1.0,"p":0.4}],
            "initial_point":{"vm":1.0}
        }}});
        let mut expected = anchor.clone();
        let changed = [
            ("/value/data/network/loads/0/p", 0.21_f64),
            ("/value/data/network/branches/0/rate_a", 2.6),
            ("/value/data/specifications/0/p", 0.39),
        ];
        for (path, v) in changed {
            *expected.pointer_mut(path).unwrap() = v.into();
        }
        let mut selected = expected.clone();
        for (path, v) in changed {
            *selected.pointer_mut(path).unwrap() = v.next_up().into();
        }
        let matches = |value: &serde_json::Value| {
            matches_goal_edits(
                &anchor.to_string(),
                &expected.to_string(),
                &value.to_string(),
            )
            .unwrap()
        };
        assert!(matches(&selected));
        for path in [
            "/value/data/network/loads/0/q",
            "/value/data/network/loads/1/p",
            "/value/data/network/branches/0/x",
            "/value/data/specifications/0/vm",
            "/value/data/initial_point/vm",
        ] {
            let mut different = selected.clone();
            let scalar = different.pointer_mut(path).unwrap();
            *scalar = scalar.as_f64().unwrap().next_up().into();
            assert!(!matches(&different), "{path}");
        }
        selected["value"]["data"]["network"]["loads"][0]["bus"] = 2.into();
        assert!(!matches(&selected));
    }

    #[test]
    fn demand_edits_accumulate_across_buses_reload_and_return_to_original_base() {
        let mut bundle = demand_fixture(true);
        let root = bundle.document.applied_state.clone().unwrap();
        let first = edit_demand(&mut bundle, 2, 2.0);
        assert_eq!(first.demand_changes.as_ref().unwrap()[0].delta_mw, 5.0);
        assert!(bundle.document.recommended_state.is_none());
        assert_eq!(
            bundle.document.experiments[&first.experiment.unwrap()].termination,
            "demand_total_incomplete"
        );
        bundle = StudyBundle::import(&bundle.export().unwrap()).unwrap();
        edit_demand(&mut bundle, 3, -2.0);
        edit_demand(&mut bundle, 2, 1.0);
        let last = edit_demand(&mut bundle, 3, -1.0);
        let changes = last.demand_changes.unwrap();
        assert_eq!(
            changes.iter().map(|c| c.delta_mw).collect::<Vec<_>>(),
            vec![6.0, -3.0]
        );
        let adjusted = bundle.document.inspected_state.clone().unwrap();
        assert_eq!(bundle.document.applied_state.as_ref(), Some(&root));
        let saved_count = bundle.document.states.len();
        let request = StudyRequest {
            expected_revision: bundle.document.revision,
            operation: StudyOperation::RestoreBase {
                state: adjusted.clone(),
                goal: bundle.document.active_goal.clone(),
                rationale: "Return to the original network data".into(),
            },
        };
        let restored = execute_study(&mut bundle, request, || false).unwrap();
        assert!(restored.demand_changes.unwrap().is_empty());
        assert_eq!(bundle.document.states.len(), saved_count + 1);
        assert!(bundle.document.states.contains_key(&adjusted));
        assert_eq!(bundle.document.applied_state.as_ref(), Some(&root));
        let reset = bundle.document.recommended_state.clone().unwrap();
        assert_ne!(reset, root);
        let operation = StudyOperation::Apply {
            proposal: restored.experiment.unwrap(),
            state: reset.clone(),
            goal: bundle.document.active_goal.clone(),
            base_state: adjusted,
        };
        let revision = bundle.document.revision;
        execute_study(
            &mut bundle,
            StudyRequest {
                expected_revision: revision,
                operation,
            },
            || false,
        )
        .unwrap();
        assert_eq!(bundle.document.applied_state.as_ref(), Some(&reset));
        bundle.validate().unwrap();
    }

    #[test]
    fn cumulative_demand_bounds_unknown_buses_and_missing_base_are_atomic() {
        let mut bundle = demand_fixture(false);
        edit_demand(&mut bundle, 2, 8.0);
        for (bus, delta_mw) in [(2, 3.0), (1, 1.0), (2, f64::NAN)] {
            let before = bundle.export().unwrap();
            let operation = StudyOperation::EditDemand {
                constrain_to_goal: true,
                state: bundle.document.inspected_state.clone().unwrap(),
                goal: bundle.document.active_goal.clone(),
                changes: vec![DemandAdjustment {
                    bus: bus.into(),
                    delta_mw,
                }],
                rationale: "Probe rejected edit".into(),
            };
            let revision = bundle.document.revision;
            assert!(execute_study(
                &mut bundle,
                StudyRequest {
                    expected_revision: revision,
                    operation
                },
                || false
            )
            .is_err());
            assert_eq!(before, bundle.export().unwrap());
        }
        bundle.document.base_input = None;
        let before = bundle.export().unwrap();
        let operation = StudyOperation::RestoreBase {
            state: bundle.document.inspected_state.clone().unwrap(),
            goal: bundle.document.active_goal.clone(),
            rationale: "Restore unavailable source".into(),
        };
        let revision = bundle.document.revision;
        assert!(execute_study(
            &mut bundle,
            StudyRequest {
                expected_revision: revision,
                operation
            },
            || false
        )
        .unwrap_err()
        .contains("unavailable"));
        assert_eq!(before, bundle.export().unwrap());
        assert!(StudyBundle::import(&before)
            .unwrap()
            .document
            .base_input
            .is_none());
    }

    #[test]
    fn cancellation_preserves_completed_trials_and_best_candidate() {
        let mut bundle = fixture();
        let base = bundle.document.applied_state.clone().unwrap();
        let goal = bundle.document.active_goal.clone().unwrap();
        let mut checkpoints = 0;
        let result = execute_study(
            &mut bundle,
            StudyRequest {
                expected_revision: 0,
                operation: StudyOperation::Propose {
                    state: base.clone(),
                    goal,
                    options: SearchOptions::default(),
                    rationale: "Explore upgrades".into(),
                },
            },
            || {
                checkpoints += 1;
                checkpoints >= 4
            },
        )
        .unwrap();
        let record = &bundle.document.experiments[&result.experiment.unwrap()];
        assert_eq!(record.termination, "cancelled");
        assert_eq!(record.solve_count, 2);
        assert_eq!(record.trials.len(), 1);
        assert!(record.trials[0].exact_value.is_some());
        assert!(record.trials[0].accepted);
        assert_ne!(bundle.document.recommended_state.as_ref(), Some(&base));
        assert_eq!(bundle.document.applied_state.as_ref(), Some(&base));
        let restored = StudyBundle::import(&bundle.export().unwrap()).unwrap();
        assert_eq!(restored.document.revision, 1);
        assert_eq!(
            restored.document.recommended_state,
            bundle.document.recommended_state
        );
    }

    #[test]
    fn asynchronous_checkpoints_preserve_synchronous_search_results() {
        struct YieldOnce(bool);
        impl std::future::Future for YieldOnce {
            type Output = bool;
            fn poll(
                mut self: std::pin::Pin<&mut Self>,
                context: &mut std::task::Context<'_>,
            ) -> std::task::Poll<bool> {
                if self.0 {
                    std::task::Poll::Ready(false)
                } else {
                    self.0 = true;
                    context.waker().wake_by_ref();
                    std::task::Poll::Pending
                }
            }
        }
        let mut asynchronous = fixture();
        let mut synchronous = asynchronous.clone();
        let request = StudyRequest {
            expected_revision: 0,
            operation: StudyOperation::Propose {
                state: asynchronous.document.applied_state.clone().unwrap(),
                goal: asynchronous.document.active_goal.clone().unwrap(),
                options: SearchOptions {
                    max_solves: 5,
                    ..Default::default()
                },
                rationale: "Explore upgrades".into(),
            },
        };
        execute_study(&mut synchronous, request.clone(), || false).unwrap();
        {
            let future = execute_study_async(&mut asynchronous, request, || YieldOnce(false));
            let mut future = std::pin::pin!(future);
            let mut context = std::task::Context::from_waker(std::task::Waker::noop());
            loop {
                if let std::task::Poll::Ready(result) =
                    std::future::Future::poll(future.as_mut(), &mut context)
                {
                    result.unwrap();
                    break;
                }
            }
        }
        assert_eq!(
            asynchronous.export().unwrap(),
            synchronous.export().unwrap()
        );
    }

    #[test]
    fn proposal_compare_branch_and_explicit_apply_share_one_document() {
        let mut bundle = fixture();
        let base = bundle.document.applied_state.clone().unwrap();
        let goal = bundle.document.active_goal.clone().unwrap();
        let result = execute_study(
            &mut bundle,
            StudyRequest {
                expected_revision: 0,
                operation: StudyOperation::Propose {
                    state: base.clone(),
                    goal: goal.clone(),
                    options: SearchOptions {
                        max_solves: 5,
                        ..Default::default()
                    },
                    rationale: "Test gradient-ranked upgrades".into(),
                },
            },
            || false,
        )
        .unwrap();
        let proposal = result.experiment.unwrap();
        let recommended = bundle.document.recommended_state.clone().unwrap();
        assert_ne!(recommended, base);
        assert_eq!(bundle.document.applied_state.as_ref(), Some(&base));
        assert!(bundle.document.experiments[&proposal].solve_count <= 5);
        let comparison = compare_states(&bundle, &base, &recommended, &goal).unwrap();
        assert!(comparison.improvement.unwrap() > 0.0);
        let count = bundle.document.states.len();
        execute_study(
            &mut bundle,
            StudyRequest {
                expected_revision: 1,
                operation: StudyOperation::Branch {
                    state: recommended.clone(),
                    rationale: "Continue this candidate".into(),
                },
            },
            || false,
        )
        .unwrap();
        assert_eq!(bundle.document.states.len(), count);
        let serialized = bundle.export().unwrap();
        bundle = StudyBundle::import(&serialized).unwrap();
        assert!(execute_study(
            &mut bundle,
            StudyRequest {
                expected_revision: 1,
                operation: StudyOperation::Apply {
                    proposal: proposal.clone(),
                    state: recommended.clone(),
                    goal: Some(goal.clone()),
                    base_state: base.clone()
                }
            },
            || false
        )
        .is_err());
        execute_study(
            &mut bundle,
            StudyRequest {
                expected_revision: 2,
                operation: StudyOperation::Apply {
                    proposal,
                    state: recommended.clone(),
                    goal: Some(goal),
                    base_state: base,
                },
            },
            || false,
        )
        .unwrap();
        assert_eq!(bundle.document.applied_state, Some(recommended));
    }

    #[test]
    fn goal_revision_invalidates_proposal_and_failed_search_is_recorded() {
        let mut bundle = fixture();
        let base = bundle.document.applied_state.clone().unwrap();
        let goal = bundle.document.active_goal.clone().unwrap();
        let result = execute_study(
            &mut bundle,
            StudyRequest {
                expected_revision: 0,
                operation: StudyOperation::Propose {
                    state: base.clone(),
                    goal: goal.clone(),
                    options: SearchOptions {
                        max_solves: 0,
                        ..Default::default()
                    },
                    rationale: "Zero budget".into(),
                },
            },
            || false,
        )
        .unwrap();
        let experiment = &bundle.document.experiments[&result.experiment.unwrap()];
        assert_eq!(experiment.solve_count, 0);
        assert_eq!(experiment.termination, "solve_budget");
        let result = execute_study(
            &mut bundle,
            StudyRequest {
                expected_revision: 1,
                operation: StudyOperation::Propose {
                    state: base.clone(),
                    goal: goal.clone(),
                    options: SearchOptions {
                        max_solves: 4,
                        ..Default::default()
                    },
                    rationale: "Upgrade".into(),
                },
            },
            || false,
        )
        .unwrap();
        let state = bundle.document.recommended_state.clone().unwrap();
        let proposal = result.experiment.unwrap();
        let mut revised = bundle.document.goals[&goal].clone();
        revised.parent = Some(goal.clone());
        revised.interpretation = "Revised target".into();
        execute_study(
            &mut bundle,
            StudyRequest {
                expected_revision: 2,
                operation: StudyOperation::ReviseGoal { goal: revised },
            },
            || false,
        )
        .unwrap();
        let before = bundle.export().unwrap();
        assert!(execute_study(
            &mut bundle,
            StudyRequest {
                expected_revision: 3,
                operation: StudyOperation::Apply {
                    proposal,
                    state,
                    goal: Some(goal),
                    base_state: base
                }
            },
            || false
        )
        .is_err());
        assert_eq!(bundle.export().unwrap(), before);
    }
}

#[cfg(test)]
mod saved_case_tests {
    use super::*;

    fn save_ac_pf(input: String, study: &Study) -> Result<StudyBundle, String> {
        create_study(
            serde_json::from_value(serde_json::json!({
                "id":"review", "title":"AC power flow", "input":input, "formulation":"acpf",
                "solution": study.save_solution_module()?, "view":study.solution()
            }))
            .unwrap(),
        )
    }

    #[test]
    fn ac_pf_results_require_matching_effective_controls() {
        let input = crate::ir::serialize_module(&powerio::PioModule::new(
            powerio::PioValue::BalancedNetwork(
                crate::model::parse_matpower(crate::model::CASE3QLIM).unwrap(),
            ),
        ))
        .unwrap();
        let legacy = Study::new(&input, Problem::AcPf).unwrap();
        let configured = |overrides| {
            let request = serde_json::from_value(serde_json::json!({
                "calculation":"acpf", "overrides":overrides
            }))
            .unwrap();
            Study::new_with_settings(&input, &request).unwrap()
        };
        let defaults = configured(serde_json::json!({"start":"flat","enforce_q_limits":true}));
        let legacy_input = legacy.save_instance_module().unwrap();
        check_goal_controls(
            Problem::AcPf,
            &legacy_input,
            &defaults.save_instance_module().unwrap(),
        )
        .unwrap();
        let bundle = save_ac_pf(legacy_input.clone(), &defaults).unwrap();
        StudyBundle::import(&bundle.export().unwrap()).unwrap();
        for overrides in [
            serde_json::json!({"start":"case"}),
            serde_json::json!({"enforce_q_limits":false}),
            serde_json::json!({"max_iterations":15}),
        ] {
            let study = configured(overrides);
            assert!(check_goal_controls(
                Problem::AcPf,
                &legacy_input,
                &study.save_instance_module().unwrap()
            )
            .is_err());
            assert!(save_ac_pf(study.save_instance_module().unwrap(), &legacy)
                .unwrap_err()
                .contains("different problem instance"));
            assert!(save_ac_pf(defaults.save_instance_module().unwrap(), &study).is_err());
        }
    }

    #[test]
    fn saved_ac_pf_edits_retain_explicit_controls_and_can_repair_a_failed_state() {
        use powerio::{AcPfInstance, BusId, BusType, PioModule, PioValue};
        let mut net = crate::model::parse_matpower(crate::model::CASE3QLIM).unwrap();
        let specs = AcPfInstance::from_network(net.clone())
            .unwrap()
            .specifications()
            .to_vec();
        // Only the typed specifications state the reference.
        net.buses_mut()[0].kind = BusType::Pq;
        let point = powerio_prob::BalancedOperatingPointBuilder::for_point(net.clone())
            .bus_voltage_magnitudes(vec![1.0, 1.05, 0.98])
            .bus_voltage_angles(vec![0.0, 0.01, -0.05])
            .build_point()
            .unwrap();
        let pf = AcPfInstance::new(net, specs)
            .unwrap()
            .with_initial_point(point);
        let input =
            crate::ir::serialize_module(&PioModule::new(PioValue::AcPfInstance(pf))).unwrap();
        let settings = serde_json::from_value(serde_json::json!({
            "calculation":"acpf", "overrides":{"start":"case", "enforce_q_limits":false, "restarts":0}
        })).unwrap();
        let mut retained = Study::new_with_settings(&input, &settings).unwrap();
        let mut bundle = save_ac_pf(retained.save_instance_module().unwrap(), &retained).unwrap();
        let original = retained.solution().clone();
        let edited = retained
            .commit(&[crate::NetworkEdit::AddLoad {
                bus: 3.into(),
                p_mw: 1.0,
            }])
            .unwrap();
        for text in [
            retained.save_instance_module().unwrap(),
            retained.save_solution_module().unwrap(),
        ] {
            let module = crate::ir::deserialize_module(&text).unwrap();
            let instance = match module.value() {
                PioValue::AcPfInstance(pf) => pf,
                PioValue::AcPfSolution(s) => s.instance(),
                _ => panic!("missing AC PF instance"),
            };
            let point = instance.initial_point().unwrap();
            assert_eq!(point.bus_voltage_magnitude(BusId(3)), Some(0.98));
            assert_eq!(point.bus_voltage_angle(BusId(3)), Some(-0.05));
            assert_eq!(point.network().loads()[1].p, 81.0);
            assert_eq!(instance.network().buses()[0].kind, BusType::Pq);
        }
        for (delta, expected) in [
            (Some(1.0), Some(&edited)),
            (Some(5000.0), None),
            (Some(-5000.0), Some(&edited)),
            (None, Some(&original)),
        ] {
            let state = bundle.document.inspected_state.clone().unwrap();
            let operation = match delta {
                Some(delta_mw) => StudyOperation::EditDemand {
                    state,
                    goal: None,
                    constrain_to_goal: false,
                    changes: vec![DemandAdjustment {
                        bus: 3.into(),
                        delta_mw,
                    }],
                    rationale: "Change demand".into(),
                },
                None => StudyOperation::RestoreBase {
                    state,
                    goal: None,
                    rationale: "Reset demand".into(),
                },
            };
            let request = StudyRequest {
                operation,
                expected_revision: bundle.document.revision,
            };
            let view = execute_study(&mut bundle, request, || false)
                .unwrap()
                .inspected_view;
            bundle = StudyBundle::import(&bundle.export().unwrap()).unwrap();
            let state = &bundle.document.states[bundle.document.inspected_state.as_ref().unwrap()];
            let Some(expected) = expected else {
                assert!(view.is_none() && state.solution.is_none());
                continue;
            };
            let reopened = Study::new(&bundle.artifacts[&state.input].text, Problem::AcPf).unwrap();
            assert_eq!(
                reopened.calculation_options(),
                retained.calculation_options()
            );
            let preview = reopened
                .preview(
                    &[crate::NetworkEdit::AddLoad {
                        bus: 3.into(),
                        p_mw: 1.0,
                    }],
                    &[crate::Operand::Voltage(crate::VoltageKind::Magnitude)],
                )
                .unwrap();
            // Only bus 3 is PQ in the final equations. Bus 2 still regulates.
            let rows = &preview.operands[0].values;
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].element, crate::ElementId::Bus(3));
            for actual in [&view.unwrap(), reopened.solution()] {
                assert_eq!(actual.initialization, expected.initialization);
                assert_eq!(actual.vm.as_ref().unwrap()[1].value, 1.05);
                for (a, b) in actual
                    .vm
                    .as_ref()
                    .unwrap()
                    .iter()
                    .zip(expected.vm.as_ref().unwrap())
                {
                    assert!((a.value - b.value).abs() < 1e-9);
                }
                assert_eq!(
                    serde_json::to_value(&actual.dispatch).unwrap(),
                    serde_json::to_value(&expected.dispatch).unwrap()
                );
            }
        }
    }

    #[test]
    fn cached_voltage_results_save_without_a_goal_or_another_solve() {
        #[cfg(not(feature = "conic"))]
        let cases = [Problem::AcPf];
        #[cfg(feature = "conic")]
        let cases = [Problem::AcPf, Problem::Socwr];
        for calculation in cases {
            let net = crate::model::parse_matpower(crate::model::CASE3).unwrap();
            let input = crate::ir::serialize_module(&powerio::PioModule::new(
                powerio::PioValue::BalancedNetwork(net),
            ))
            .unwrap();
            let mut study = Study::new(&input, calculation).unwrap();
            study
                .commit(&[crate::NetworkEdit::AddLoad {
                    bus: 2.into(),
                    p_mw: 1.0,
                }])
                .unwrap();
            let request: CreateStudy = serde_json::from_value(serde_json::json!({
                "id":"voltage", "title":"Voltage results", "formulation":calculation,
                "input":study.save_instance_module().unwrap(),
                "base_input":input, "solution":study.save_solution_module().unwrap(),
                "view":study.solution()
            }))
            .unwrap();
            let bundle = create_study(request).unwrap();
            assert!(bundle.document.goals.is_empty());
            assert!(bundle.document.experiments.is_empty());
            let restored = StudyBundle::import(&bundle.export().unwrap()).unwrap();
            let state = restored.document.states.values().next().unwrap();
            assert_eq!(state.formulation, calculation);
            assert!(state.solution.is_some());
        }
    }

    #[test]
    fn unsolved_save_observations_edits_and_reset_do_not_require_a_goal() {
        let net = crate::model::parse_matpower(crate::model::CASE3).unwrap();
        let input = crate::ir::serialize_module(&powerio::PioModule::new(
            powerio::PioValue::BalancedNetwork(net),
        ))
        .unwrap();
        let request: CreateStudy=serde_json::from_value(serde_json::json!({"id":"saved", "title":"Saved case", "input":input, "formulation":"dcopf"})).unwrap();
        let mut bundle = create_study(request).unwrap();
        let root = bundle.document.inspected_state.clone().unwrap();
        assert!(bundle.document.active_goal.is_none());
        assert!(bundle.document.states[&root].solution.is_none());
        assert!(bundle.document.experiments.is_empty());
        let observe = StudyOperation::RecordEvidence {
            state: root.clone(),
            goal: None,
            sensitivity: false,
            assessed_recommendation: None,
            rationale: "Inspect bus demand".into(),
            evidence: serde_json::json!({"bus":2}),
        };
        execute_study(
            &mut bundle,
            StudyRequest {
                expected_revision: 0,
                operation: observe,
            },
            || false,
        )
        .unwrap();
        assert_eq!(bundle.document.states.len(), 1);
        for delta in [5.0, -2.0] {
            let operation = StudyOperation::EditDemand {
                state: bundle.document.inspected_state.clone().unwrap(),
                goal: None,
                constrain_to_goal: false,
                changes: vec![DemandAdjustment {
                    bus: 2.into(),
                    delta_mw: delta,
                }],
                rationale: "Adjust demand".into(),
            };
            let revision = bundle.document.revision;
            execute_study(
                &mut bundle,
                StudyRequest {
                    expected_revision: revision,
                    operation,
                },
                || false,
            )
            .unwrap();
        }
        assert_eq!(bundle.document.states.len(), 3);
        let edited = bundle.document.inspected_state.clone().unwrap();
        let operation = StudyOperation::RestoreBase {
            state: edited,
            goal: None,
            rationale: "Reset to base case".into(),
        };
        let revision = bundle.document.revision;
        execute_study(
            &mut bundle,
            StudyRequest {
                expected_revision: revision,
                operation,
            },
            || false,
        )
        .unwrap();
        assert_eq!(bundle.document.states.len(), 4);
        assert_eq!(bundle.document.applied_state.as_ref(), Some(&root));
        let restored = bundle.document.inspected_state.clone().unwrap();
        let original =
            input_network(&bundle.artifacts[&bundle.document.states[&root].input].text).unwrap();
        let final_network =
            input_network(&bundle.artifacts[&bundle.document.states[&restored].input].text)
                .unwrap();
        assert_eq!(original.loads(), final_network.loads());
        StudyBundle::import(&bundle.export().unwrap()).unwrap();
    }
}
