// Generated from Rust by study_schema and generate-study-types.mjs.

export type AcOpfResiduals = { "active_balance_mw": number; "active_generation_bounds_mw": number; "angle_limits_rad": number; "objective_relative_error": number; "piecewise_epigraph_cost": number; "reactive_balance_mvar": number; "reactive_generation_bounds_mvar": number; "reference_angles_rad": number; "thermal_limits_mva": number; "voltage_bounds_pu": number; };

export type AcPfInitialization = { "attempts": number; "requested": PowerFlowStart; "restart"?: number | null; "used": AcPfStartStrategy; };

export type AcPfQLimit = { "bus": number; "qg_mvar": number; "side": AcPfQLimitSide; "vm_pu": number; "vm_set_pu": number; };

export type AcPfQLimitSide = "lower" | "upper";

export type AcPfReferencePolicy = ("designate") | ("stated");

export type AcPfStartStrategy = "case" | "flat" | "perturbed";

export type ArtifactKind = "powerio_ir" | "geo_layer" | "evidence";

export type Bound = "Min" | "Max";

export type BranchConstraintResult = { "binding": boolean; "branch": number; "enforced": boolean; "relief_per_mw"?: number | null; };

export type BranchFlow = { "branch": number; "loading": number; "loading_info"?: (BranchLoading) | (null); "pf": number; "pt"?: number | null; "qf"?: number | null; "qt"?: number | null; "uid"?: string | null; };

export type BranchLoading = { "basis": LoadingBasis; "limiting_end"?: (LoadingEnd) | (null); "rating"?: number | null; "rating_source"?: (RatingSource) | (null); };

export type BranchScalar = { "branch": number; "value": number; };

export type BusInjection = { "bus": number; "p": number; "q": number; "uid"?: string | null; };

export type BusScalar = { "bus": number; "uid"?: string | null; "value": number; };

export type Camera = { "bearing": number; "center": Array<number>; "pitch": number; "zoom": number; };

export type ColMeta = { "element": ElementId; "index": number; "parameter": Parameter; };

export type Comparison = { "goal"?: string | null; "improvement"?: number | null; "left": string; "left_value"?: number | null; "left_view"?: (SolveOutput) | (null); "right": string; "right_value"?: number | null; "right_view"?: (SolveOutput) | (null); };

export type ConstraintResult = { "binding": boolean; "branches"?: Array<number>; "id": string; "lower"?: number | null; "shadow_price"?: number | null; "upper"?: number | null; "value": number; };

export type CostApproximation = { "bus": number; "generator": number; "max_breakpoint_error": number; "model_cost": GenCost; "rms_breakpoint_error": number; "source_cost": GenCost; };

export type CostPreparation = "exact" | "convex_quadratic_fit";

export type CostTerm = "Quadratic" | "Linear";

export type CreateDisplay = { "camera"?: (Camera) | (null); "case_id": string; "diagram_camera"?: (DiagramCamera) | (null); "geo_layer": string; "layers"?: Array<string>; };

export type CreateStudy = { "base_input"?: string | null; "branch_susceptance_formula"?: (DcFormula) | (null); "decisions"?: (DecisionSpace) | (null); "display"?: (CreateDisplay) | (null); "formulation": "dcopf" | "acpf" | "socwr"; "id": string; "input": string; "interpretation"?: string; "model_details"?: (ModelDetails) | (null); "objective"?: (StudyObjective) | (null); "request"?: string; "solution"?: string | null; "success_value"?: number | null; "title": string; "view"?: (SolveResponse) | (null); };

export type DcFormula = ("series_susceptance") | ("tap_adjusted_reactance") | ("reactance_only") | ("tap_adjusted_series_susceptance") | ("series_susceptance_no_phase_shift");

export type DecisionKind = "retain" | "reject" | "recommend" | "apply";

export type DecisionRecord = { "choice": DecisionKind; "evidence": Array<string>; "experiment": string; "rationale": string; "state"?: string | null; };

export type DecisionSpace = { "demand"?: (DemandConstraint) | (null); "max_changed_elements": number; "total_budget": number; "variables": Array<DecisionVariable>; };

export type DecisionVariable = { "budget_weight": number; "element": ElementKey; "id": string; "increment": number; "intervention": Intervention; "lower": number; "upper": number; };

export type DemandAdjustment = { "bus": ElementKey; "delta_mw": number; };

export type DemandChange = { "base_mw": number; "bus": ElementKey; "delta_mw": number; "demand_mw": number; };

export type DemandConstraint = ({ "increase_mw": number; "kind": "placement"; }) | ({ "kind": "redistribution"; });

export type DiagramCamera = { "center": Array<number>; "scale": number; };

export type DisplayContext = { "camera"?: (Camera) | (null); "case_id": string; "diagram_camera"?: (DiagramCamera) | (null); "geography": string; "layers"?: Array<string>; };

export type ElementId = ({ "Bus": number; }) | ({ "Branch": number; }) | ({ "Generator": number; }) | ({ "Constraint": number; });

export type ElementKey = (number) | (string);

export type End = "From" | "To";

export type ExperimentKind = "inspection" | "sensitivity" | "planning" | "counterfactual" | "challenge" | "historical_import";

export type ExperimentRecord = { "assessed_recommendation"?: string | null; "evidence": Array<string>; "goal"?: string | null; "kind": ExperimentKind; "rationale": string; "result_states": Array<string>; "solve_count": number; "start_state"?: string | null; "termination": string; "trials": Array<TrialRecord>; };

export type ExperimentSummary = { "goal"?: string | null; "id": string; "kind": ExperimentKind; "rationale": string; "result_states": Array<string>; "solve_count": number; "start_state"?: string | null; "termination": string; "trial_count": number; };

export type GB = "Conductance" | "Susceptance";

export type GenCost = { "coeffs": Array<number>; "model": number; "ncost": number; "shutdown": number; "startup": number; };

export type GenDispatch = { "bus"?: number | null; "gen": number; "pg": number; "qg"?: number | null; };

export type GoalRevision = { "anchor_state": string; "decisions": DecisionSpace; "interpretation": string; "objective": StudyObjective; "parent"?: string | null; "request": string; "success_value"?: number | null; };

export type Intervention = "branch_rating" | "active_demand";

export type Iterations = (Array<SolveIteration>) | ({ "count": number; "residual": number; }) | ({ "base_restoration_calls"?: number | null; "base_solver_status"?: string | null; "model_fingerprint": string; "nlp_iterations": number; "primal_residual": number; "recovered_by"?: string | null; "recovery_attempts"?: Array<string>; "residuals"?: (AcOpfResiduals) | (null); "restoration_calls"?: number | null; "solver_constraint_violation": number; "solver_kkt_error": number; "solver_status": string; "total_nlp_iterations"?: number | null; });

export type LimitKind = ("thermal") | ("voltage_min") | ("voltage_max") | ("angle_min") | ("angle_max");

export type LimitRound = { "added": number; "enforced": number; "ipm_iterations": number; "max_loading": number; "rows": number; "variables": number; "violated": number; };

export type LimitViolation = { "amount": number; "branch"?: number | null; "bus"?: number | null; "kind": LimitKind; "limit": number; "uid"?: string | null; "value": number; };

export type LoadingBasis = "mw" | "mva";

export type LoadingEnd = "from" | "to" | "both";

export type ModelDetails = { "approximations": Array<CostApproximation>; "method": CostPreparation; "model": string; "quantity": string; "source": string; "units": string; };

export type ObjectiveKind = ("cost") | ("feasibility") | ("losses");

export type ObservableWeight = { "element": ElementKey; "weight": number; };

export type Operand = ({ "Price": Power; }) | ({ "Dispatch": Power; }) | ({ "Flow": { "end": End; "power": Power; }; }) | ({ "Voltage": VoltageKind; });

export type Parameter = ({ "Demand": Power; }) | ({ "Cost": CostTerm; }) | ("LineLimit") | ({ "SeriesAdmittance": GB; }) | ({ "ShuntAdmittance": GB; }) | ({ "VoltageBound": Bound; }) | ({ "GenBound": { "bound": Bound; "power": Power; }; }) | ({ "Transformer": TapKind; }) | ("Switching") | ("ConstraintLimit");

export type Power = "Active" | "Reactive";

export type PowerFlowStart = ("flat") | ("case");

export type Problem = ("dcpf") | ("dcopf") | ("acpf") | ("socwr") | ("acopf");

export type RatingSource = "stated" | "synthesized";

export type RowMeta = { "element": ElementId; "index": number; "operand": Operand; };

export type SearchOptions = { "beam_width": number; "max_iterations": number; "max_solves": number; "min_improvement": number; };

export type SensitivityMatrix = { "cols": Array<ColMeta>; "rows": Array<RowMeta>; "units": string; "values": Array<Array<number>>; };

export type SolveDiagnostic = { "buses": Array<number>; "code": string; "message": string; "unserved_mw"?: number | null; };

export type SolveIteration = { "inf_du": number; "inf_pr": number; "iter": number; "objective": number; };

export type SolveOutput = { "branch_constraints"?: Array<BranchConstraintResult> | null; "branch_susceptance_formula"?: (DcFormula) | (null); "constraints"?: Array<ConstraintResult> | null; "diagnostics"?: Array<SolveDiagnostic>; "dispatch"?: Array<GenDispatch> | null; "flows"?: Array<BranchFlow> | null; "formulation": Problem; "initialization"?: (AcPfInitialization) | (null); "injections"?: Array<BusInjection> | null; "iterations"?: (Iterations) | (null); "limit_rounds"?: Array<LimitRound> | null; "limit_violations"?: Array<LimitViolation> | null; "lmp"?: Array<BusScalar> | null; "lmp_q"?: Array<BusScalar> | null; "objective"?: number | null; "objective_kind"?: (ObjectiveKind) | (null); "pounce_options"?: { [key: string]: string; } | null; "q_limits"?: Array<AcPfQLimit> | null; "reference_policy"?: (AcPfReferencePolicy) | (null); "sensitivities"?: Array<SensitivityMatrix>; "solver_log"?: string | null; "status": SolveStatus; "va"?: Array<BusScalar> | null; "violation_cost"?: number | null; "vm"?: Array<BusScalar> | null; "w"?: Array<BusScalar> | null; "wi"?: Array<BranchScalar> | null; "wr"?: Array<BranchScalar> | null; };

export type SolveResponse = { "branch_constraints"?: Array<BranchConstraintResult> | null; "branch_susceptance_formula"?: (DcFormula) | (null); "constraints"?: Array<ConstraintResult> | null; "diagnostics"?: Array<SolveDiagnostic>; "dispatch"?: Array<GenDispatch> | null; "flows"?: Array<BranchFlow> | null; "formulation": Problem; "initialization"?: (AcPfInitialization) | (null); "injections"?: Array<BusInjection> | null; "iterations"?: (Iterations) | (null); "limit_rounds"?: Array<LimitRound> | null; "lmp"?: Array<BusScalar> | null; "lmp_q"?: Array<BusScalar> | null; "objective"?: number | null; "sensitivities"?: Array<SensitivityMatrix>; "status": SolveStatus; "va"?: Array<BusScalar> | null; "vm"?: Array<BusScalar> | null; "w"?: Array<BusScalar> | null; "wi"?: Array<BranchScalar> | null; "wr"?: Array<BranchScalar> | null; };

export type SolveStatus = ("optimal") | ("feasible");

export type StateNode = { "formulation": Problem; "input": string; "label": string; "parent"?: string | null; "solution"?: string | null; "view"?: string | null; };

export type StudyArtifact = { "kind": ArtifactKind; "text": string; };

export type StudyBundle = { "artifacts": { [key: string]: StudyArtifact; }; "document": StudyDocument; };

export type StudyDocument = { "active_goal"?: string | null; "applied_state"?: string | null; "base_input"?: string | null; "decisions": { [key: string]: DecisionRecord; }; "display"?: (DisplayContext) | (null); "experiment_order": Array<string>; "experiments": { [key: string]: ExperimentRecord; }; "goals": { [key: string]: GoalRevision; }; "id": string; "inspected_state"?: string | null; "model_details"?: (ModelDetails) | (null); "recommended_state"?: string | null; "revision": number; "schema": string; "states": { [key: string]: StateNode; }; "title": string; "version": number; };

export type StudyObjective = ({ "kind": "weighted_observable"; "operand": Operand; "weights": Array<ObservableWeight>; }) | ({ "kind": "sum"; "terms": Array<StudyObjective>; }) | ({ "expression": StudyObjective; "factor": number; "kind": "scale"; }) | ({ "expression": StudyObjective; "kind": "squared_target"; "target": number; }) | ({ "decision": string; "kind": "intervention_penalty"; "linear": number; "quadratic": number; });

export type StudyOperation = ({ "kind": "inspect"; "state": string; }) | ({ "kind": "branch"; "rationale": string; "state": string; }) | ({ "goal": GoalRevision; "kind": "revise_goal"; }) | ({ "goal"?: string | null; "kind": "compare"; "left": string; "right": string; }) | ({ "goal": string; "kind": "propose"; "options": SearchOptions; "rationale": string; "state": string; }) | ({ "changes": Array<DemandAdjustment>; "constrain_to_goal"?: boolean; "goal"?: string | null; "kind": "edit_demand"; "rationale": string; "state": string; }) | ({ "goal"?: string | null; "kind": "restore_base"; "rationale": string; "state": string; }) | ({ "assessed_recommendation"?: string | null; "evidence": unknown; "goal"?: string | null; "kind": "record_evidence"; "rationale": string; "sensitivity": boolean; "state": string; }) | ({ "base_state": string; "goal"?: string | null; "kind": "apply"; "proposal": string; "state": string; });

export type StudyOperationResult = { "comparison"?: (Comparison) | (null); "demand_changes"?: Array<DemandChange> | null; "experiment"?: string | null; "inspected_view"?: (SolveOutput) | (null); "summary": StudySummary; };

export type StudyRequest = { "expected_revision": number; "operation": StudyOperation; };

export type StudySummary = { "active_goal"?: [string, GoalRevision] | null; "applied_state"?: string | null; "experiment_count": number; "id": string; "inspected_state"?: string | null; "recent_experiments": Array<ExperimentSummary>; "recommended_state"?: string | null; "revision": number; "state_count": number; "title": string; "unavailable_historical_states": number; };

export type TapKind = "Ratio" | "PhaseShift";

export type TrialRecord = { "accepted": boolean; "changes": Array<number>; "evidence": Array<string>; "exact_value"?: number | null; "failure"?: string | null; "predicted_value"?: number | null; "state"?: string | null; };

export type VoltageKind = "Magnitude" | "Angle" | "Squared" | "ProductReal" | "ProductImag";
