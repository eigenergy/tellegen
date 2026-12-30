// Generated from Rust by water_schema and generate-water-types.mjs.

/** How a fixed resistance is derived where EPANET's own depends on flow. */
export type DarcyFriction = ("FullyTurbulent") | ({ "ReferenceVelocity": number; });

/** Where pump efficiencies come from. */
export type EfficiencyModel = ({ "Constant": number; }) | ("Network");

/** A lower bound from the relaxation. */
export type EnergyBound = { "iterations": number; "lower_bound": number; "tolerance": number; };

/** The energy prices of a schedule. */
export type EnergyPrices = ("Unit") | ({ "PerPeriod": Array<number>; }) | ("Network");

/** What a join matched, for the import log. */
export type GeoReport = { "crs_adopted": string | null; "matched_links": number; "matched_nodes": number; "notes": Array<string>; "unlocated_nodes": number; "unmatched_features": number; };

/** Solver options. */
export type GgaOptions = { "balance_tolerance"?: number; "check_freq"?: number; "damp_limit"?: number; "head_tolerance"?: number; "max_check"?: number; "max_iterations"?: number; "unbalanced_continue"?: number | null; };

/** The largest violations of a hydraulic state. */
export type HydraulicResiduals = { "max_balance_residual": number; "max_emitter_residual": number; "max_head_residual": number; "worst_link": string | null; };

/** How a simulation solves each instant. */
export type InstantMethod = ("Automatic") | ("Gga") | ("Content") | ("Nc");

/** The initial or fixed status of a link. */
export type LinkStatus = ("Open" | "Closed") | ("CheckValve");

/** Which nonconvex formulation to build. */
export type NlpFormulation = ("Nc") | ("Ncd");

/** The hydraulic state of one period. */
export type PeriodState = { "duration": number; "emitter_flows": Array<number>; "flows": Array<number>; "heads": Array<number>; "pump_power": Array<[string, number]>; "residuals": HydraulicResiduals; "speeds": Array<[string, number]>; "time": number; };

/** One progress report. */
export type Progress = ({ "Phase": string; }) | ({ "Iteration": { "barrier": number; "dual_infeasibility": number; "iteration": number; "objective": number; "primal_infeasibility": number; "restoration": boolean; }; }) | ({ "Refit": { "refit": number; }; }) | ({ "Layout": { "links": Array<string>; "nodes": Array<string>; }; }) | ({ "Instant": { "duration": number; "events": number; "solver": StepSolver; "step": SimulationStep; "time": number; }; });

/** Minimum pump power at one instant: the pump speeds listed in `speeds`
 * are decisions (for the pumps running at that instant; a closed pump
 * stays closed and reports speed zero), every other pump runs at the
 * snapshot's speed, and every junction keeps at least `min_pressure`. */
export type PumpEnergyProblem = { "efficiency"?: EfficiencyModel; "floor_at_demand_only"?: boolean; "min_pressure"?: number; "pressure_overrides"?: Array<[string, number]>; "speeds"?: Array<PumpSpeedRange>; };

/** A minimum-power operating point. */
export type PumpEnergySolution = { "fit_errors": Array<[string, number]>; "pump_power": Array<[string, number]>; "refits": number; "speeds": Array<[string, number]>; "state": WaterNlpSolution; "total_power": number; };

/** A pump schedule over the network's hydraulic time steps. */
export type PumpScheduleProblem = { "energy"?: PumpEnergyProblem; "periods"?: number | null; "prices"?: EnergyPrices; "resistance"?: ResistanceOptions; "tanks_recover"?: boolean; "water_costs"?: Array<[string, number]>; };

/** An optimised schedule. */
export type PumpScheduleSolution = { "cost": number; "duration": number; "energy_kwh": number; "fit_errors": Array<[string, number]>; "formulation": NlpFormulation; "iterations": number; "links": Array<string>; "max_tank_residual": number; "nodes": Array<string>; "pairs": number; "periods": Array<PeriodState>; "refits": number; "stage": string | null; "step": number; "tanks": Array<TankTrajectory>; "water_cost": number; };

/** Speed multipliers relative to the snapshot's pump speed. A speed
 * pattern replaces the stated speed before timed controls apply. */
export type PumpSpeedRange = { "max": number; "min": number; "pump": string; };

/** Options for [`HydraulicSnapshot::build`]. */
export type ResistanceOptions = { "darcy_friction": DarcyFriction; };

/** An extended period simulation. */
export type Simulation = { "events": Array<SimulationEvent>; "links": Array<string>; "max_tank_residual": number; "nodes": Array<string>; "notes": Array<string>; "steps": Array<SimulationStep>; "stopped": boolean; };

/** Something that changed the network's operation. */
export type SimulationEvent = ({ "Control": { "action": StatusOverride; "index": number; "link": string; "time": number; }; }) | ({ "TankLimit": { "full": boolean; "links": Array<string>; "tank": string; "time": number; }; });

/** Options for [`simulate`]. */
export type SimulationOptions = { "content"?: WaterFlowOptions; "duration"?: number | null; "gga"?: GgaOptions; "max_steps"?: number | null; "method"?: InstantMethod; "nlp"?: WaterNlpOptions; "resistance"?: ResistanceOptions; };

/** The hydraulic state at one instant. */
export type SimulationStep = { "emitter_flows": Array<number>; "flows": Array<number>; "heads": Array<number>; "residuals": HydraulicResiduals; "solver": StepSolver; "tank_closed": Array<string>; "time": number; "undefined_heads"?: Array<number>; };

/** An initial status or setting override from `[STATUS]`. */
export type StatusOverride = ({ "Status": LinkStatus; }) | ({ "Setting": number; });

/** Which solver produced an instant's state. */
export type StepSolver = ("Gga") | ("Content") | ("Nc");

/** Why a solve stopped before it converged. */
export type StopReason = ("requested") | ("time_limit") | ("iteration_limit");

/** One tank's head at the start of every period and at the end. */
export type TankTrajectory = { "heads": Array<number>; "tank": string; };

/** What the browser shows of a network before any solve. */
export type WaterCase = { "controls": number; "crs": (WaterCrs) | (null); "diagnostics": Array<WaterDiagnostic>; "duration": number; "flow_units": "CFS" | "GPM" | "MGD" | "IMGD" | "AFD" | "LPS" | "LPM" | "MLD" | "CMH" | "CMD" | "CMS"; "geo": (GeoReport) | (null); "headloss": "H-W" | "D-W" | "C-M"; "hydraulic_step": number; "links": Array<WaterLink>; "map_units": "none" | "feet" | "meters" | "degrees"; "nodes": Array<WaterNode>; "pattern_step": number; "pumps": Array<string>; "rules": boolean; "tanks": Array<WaterTank>; "title": Array<string>; "unsupported": string | null; };

/** A coordinate system by EPSG code and name. */
export type WaterCrs = { "code": string; "name": string; "source": "caller" | "file" | "layer"; };

export type WaterDiagnostic = { "code": string; "message": string; };

/** Solver options. */
export type WaterFlowOptions = { "max_iter"?: number; "tolerance"?: number; };

export type WaterLink = { "check_valve": boolean; "closed": boolean; "curve": string | null; "diameter": number | null; "from": string; "id": string; "kind": "pipe" | "pump" | "valve"; "length": number | null; "minor_loss": number | null; "power": number | null; "roughness": number | null; "setting": string | null; "speed": number | null; "to": string; "valve": "PRV" | "PSV" | "FCV" | "TCV" | "PBV" | "GPV" | null; "vertices": Array<Array<number>>; };

/** Solver options. */
export type WaterNlpOptions = { "max_iter"?: number | null; "print_level"?: number; "tolerance"?: number; };

/** A solution of NC or NCD. */
export type WaterNlpSolution = { "emitter_flows": Array<number>; "flows": Array<number>; "formulation": NlpFormulation; "heads": Array<number>; "iterations": number; "max_abs_product": number; "pairs": number; "residuals": HydraulicResiduals; "stage": string | null; };

export type WaterNode = { "demand": number; "elevation": number; "fixed_head": number | null; "id": string; "kind": "junction" | "reservoir" | "tank"; "x": number | null; "y": number | null; };

/** Optional controls for a complete water run. */
export type WaterSolveControl = { "checkpoint_interval_s"?: number; "max_iterations"?: number; "time_limit_s"?: number; };

/** Last available diagnostics. A checkpoint uses the reason a caller would
 * get by requesting a stop at that point. */
export type WaterStopped = { "elapsed_s": number; "feasible": boolean | null; "iterations": number; "max_violation": number | null; "phase": string; "reason": StopReason; "response": null; };

export type WaterTank = { "area": number | null; "id": string; "initial_head": number; "max_head": number; "min_head": number; };
