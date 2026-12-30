import { errorCode, failureError, interruption, workerEvidence } from "./errors.js";
export { diagnoseLoadService, optimizeLoadService, type LoadServiceReport, type LoadServicePolicy } from "./load-service.js";
import { parseApiResult, parseResultText, validateApiResult } from "./result-validation.js";
export {
  parseApiResult,
  preloadValidators,
  validateApiResult,
  type ResultName,
} from "./result-validation.js";
import type { DcFormula, Operand, SensitivityMatrix } from "./generated/api-types.js";
export type { DcFormula, StudyOptions } from "./generated/api-types.js";
import type { DcGrid, DcGridSolution } from "./dc-grid.js";
export type { DcGrid, DcGridSolution } from "./dc-grid.js";
export * from "./settings.js";
export type {
  BrowserContingencyStudy,
  ContingencyCall,
  ContingencyHostOptions,
  ContingencyRange,
} from "./contingency.js";
export type * from "./contingency-types.js";
export type {
  ContingencyWorkerLike,
  ContingencyWorkerRequest,
  ContingencyWorkerResponse,
} from "./contingency-protocol.js";
/** Probe the dedicated worker and its WebAssembly asset without loading a case. */
export async function contingencySupport(
  host?: import("./contingency.js").ContingencyHostOptions,
): Promise<{ available: boolean }> {
  return (await import("./contingency.js")).contingencySupport(host);
}

/** Read named cases, automatic rules and reader notes without a network. */
export async function parseContingencyList(
  input: import("./contingency-types.js").ContingencyListInput,
  host?: import("./contingency.js").ContingencyHostOptions,
): Promise<import("./contingency-types.js").ContingencyList> {
  return (await import("./contingency.js")).parseContingencyList(input, host);
}

/** Reuse one solved base for local branch and named contingency studies. */
export async function openContingencyStudy(
  moduleJson: string,
  settings: import("./contingency-types.js").ContingencySettings,
  host?: import("./contingency.js").ContingencyHostOptions,
): Promise<import("./contingency.js").BrowserContingencyStudy> {
  return (await import("./contingency.js")).openContingencyStudy(moduleJson, settings, host);
}

import { settingsCatalog } from "./generated/settings-types.js";
/** The browser engine API. Requests run in a dedicated Web Worker when the
 * browser allows one — a solve never blocks the page — and on the calling
 * thread otherwise (see host.ts). Nothing downloads until the first engine
 * call; dropped files are parsed locally and never leave the machine. */
import {
  callTimed,
  engineHost,
  isolatedEngineHost,
  synthEngineHost,
  type EngineHost,
} from "./host.js";
import type { EngineRequest, EngineValue } from "./protocol.js";
import {
  requestDistExport,
  type DistExportFormat,
  type DistExportOptions,
  type ExportedDistCase,
} from "./dist-export.js";
export type {
  DistExportFormat,
  DistExportOptions,
  DistExportProvenance,
  ExportedDistCase,
} from "./dist-export.js";
export {
  BrowserCaseCollection,
  collectionSupported,
  COLLECTION_UNAVAILABLE,
  MAX_COLLECTION_BYTES,
  MAX_COLLECTION_FILES,
  type CollectionCandidate,
  type CollectionEntry,
  type CollectionFile,
  type CollectionInspection,
  type CollectionSelection,
  type ImportedCollectionCase,
} from "./collection.js";
export {
  BrowserRmsCase,
  ExperimentalUnavailable,
  RMS_RUN_DEFAULTS,
  buildRunRequest,
  looksLikeDyr,
  openRmsCase,
  rmsDynamize,
  rmsLibrary,
  rmsSupport,
  setRmsWorkerFactory,
  unpackRun,
  type AngleScreen,
  type FrequencyScreen,
  type IslandScreen,
  type LoadModel as RmsLoadModel,
  type LowVoltageLoad,
  type PoleSlip,
  type Reason as RmsReason,
  type RmsCaseOptions,
  type RmsEvent,
  type RmsFlatCheck,
  type RmsGenerator,
  type RmsInspection,
  type RmsLinearRequest,
  type RmsLinearResult,
  type RmsMode,
  type RmsOptions,
  type RmsRequest,
  type RmsRun,
  type RmsRunMeta,
  type RmsRunRequest,
  type RmsScreening,
  type RmsWorkerFactory,
  type RmsWorkerLike,
  type ScreeningCriteria,
  type ScreeningVerdict,
  type SwingTrend,
  type VoltageScreen,
} from "./rms.js";
export type {
  RmsRunValue,
  RmsWorkerRequest,
  RmsWorkerResponse,
} from "./rms-protocol.js";
export {
  inspectMcOpf,
  probeMcOpfWorker,
  solveMcOpf,
  type McDispatch,
  type McDispatchBounds,
  type McLinearOpfOptions,
  type McNonlinearOpfOptions,
  type McOpfAmpacityBases,
  type McOpfControls,
  type McOpfRequest,
  type McOpfScaling,
} from "./mc-opf.js";
export type {
  Channel as McDispatchChannel,
  ChannelId as McDispatchTarget,
  Inventory as McOpfInventory,
  Limit as McOpfLimit,
  Point as McOpfPoint,
  Report as McOpfReport,
  Setpoint as McOpfSetpoint,
} from "./generated/dispatch-types.js";
export {
  acScenarioMetrics,
  solveAcScenario,
  optimizeAcLoadService,
  acOpfRequest,
  probeAcOpfWorker,
  releaseAcOpfWorker,
  solveAcOpfModule,
  solveAcOpfModuleControlled,
  type AcOpfOutcome,
  type AcOpfSolveOptions,
  type AcOpfWorkerFactory,
} from "./acopf.js";
import { isPermanentWasmLoadFailure } from "./errors.js";
import {
  assertEngineInputBytes,
  assertEngineInputLength,
  assertEngineInputText,
} from "./input-limit.js";
import type {
  BranchFlow,
  AcPfInitialization,
  BranchRatingDeltas,
  BrowserFormulation,
  DemandDeltas,
  NetworkBranch,
  NetworkBus,
  NetworkSubstation,
  NetworkEquipment,
  NodeBreakerDrawing,
  ObjectiveKind,
  ProblemCaps,
  SensitivityColumn,
  Solution,
  SolveDiagnostic,
  SolveRequest,
  SolveResponse,
  SolveIteration,
} from "./generated/api-types.js";
import type {
  BrowserDistributionSession,
  DistributionSessionOptions,
} from "./distribution-session.js";
import type {
  DistributionDemand,
  DistributionProgress,
  DistributionReport,
  DistributionRequest,
} from "./generated/distribution-types.js";
import type {
  ErrorPayload as SynthErrorPayload,
  GenerationReport,
  Stage as SynthStage,
  StepOutcome,
  SynthRequest,
} from "./generated/synth-types.js";
export {
  API_SOURCE_SHA256,
  ENGINE_ERROR_CODES,
  ENGINE_VERSION,
  FORMULATION_IDS,
  OBJECTIVE_KINDS,
  SOLVE_STATUSES,
} from "./generated/api-types.js";
export { MAX_ENGINE_INPUT_BYTES } from "./input-limit.js";

export type {
  BranchConstraintResult,
  BranchFlow,
  BranchLoading,
  SolutionFlow,
  AcPfInitialization,
  AcPfOptions,
  AcPfQLimit,
  AcPfQLimitSide,
  AcPfStartStrategy,
  BranchRatingDeltas,
  BrowserFormulation,
  CaseSummary,
  ConstraintResult,
  ConstraintTerm,
  ConstraintTermKind,
  DemandDeltas,
  Edits,
  EngineErrorCode,
  GenDispatch,
  LazyLimits,
  LimitKind,
  LimitOptions,
  LimitRound,
  LimitViolation,
  LinearConstraint,
  Network,
  NetworkTransformer,
  NetworkShunt,
  NetworkHvdc,
  NetworkBranch,
  NetworkBus,
  NetworkSubstation,
  NetworkEquipment,
  NodeBreakerDrawing,
  ObjectiveKind,
  PowerFlowStart,
  ProblemCaps,
  SensRequest,
  SensitivityColumn,
  SensitivityMatrix,
  Solution,
  SolveDiagnostic,
  SolveEvent,
  SolveIteration,
  SolveOutcome,
  SolveRequest,
  SolveResponse,
  SolverSettings,
  SoftLimits,
  OpfStart,
  StoppedPoint,
  StoppedSolve,
  StopReason,
  ThermalLimits,
} from "./generated/api-types.js";

/** One structured PowerIO finding. */
export interface PowerIoDiagnostic {
  code: string;
  severity: "note" | "remark" | "warning" | "error";
  message: string;
  id?: string;
  target?: string;
  spans?: { source: string; byte_start: number; byte_end: number }[];
  related?: string[];
  details?: Record<string, unknown>;
  suggested_action?: string;
}

/** Compact display spelling for a structured PowerIO finding. */
export function formatPowerIoDiagnostic(diagnostic: PowerIoDiagnostic): string {
  return `${diagnostic.code}: ${diagnostic.message}`;
}

export interface CaseFileSummary {
  name: string;
  base_mva: number;
  /** Canonical typed PowerIO bus rows. */
  n_bus: number;
  /** Canonical typed PowerIO branch rows. */
  n_branch: number;
  /** Rendered buses after analysis lowering; absent on older engine builds. */
  n_analysis_bus?: number;
  /** Rendered branches after analysis lowering; absent on older engine builds. */
  n_analysis_branch?: number;
  n_gen: number;
  load_mw: number;
  gen_mw: number;
  has_coords: boolean;
  /** Coordinate source: `file` for coordinates the case (or a geographic
   * sidecar) carried, `synthetic`/`manual` for a stamped layout (a restored
   * package echoes the kind it was saved with), `synthetic_pending` when the
   * case awaits placement. */
  coords_kind: "file" | "synthetic_pending" | "synthetic" | "manual";
  /** How `synthetic` coordinates were made, when the module records it:
   * `generated` for a grid a generator sited on real geography (the module's
   * history holds `tellegen-synth.generate`). Absent for a stamped topology
   * layout. */
  coords_method?: "generated";
  /** Findings produced while PowerIO parsed the retained module. */
  diagnostics: PowerIoDiagnostic[];
  /** Tellegen display notes, such as omitted unlocated analysis rows. */
  warnings: string[];
}

export interface TopologyBus {
  id: number;
  name?: string | null;
  area?: number;
  zone?: number;
  /** PowerIO row uid when the source carries one. */
  uid: string | null;
  /** False for a display-only row synthesized by analysis lowering. */
  editable?: boolean;
  demand_mw: number;
  gen_mw: number;
  /** Nominal voltage in kV; 0 when the source gives none. */
  base_kv?: number;
  /** Source operating voltage bounds in per unit. */
  vmin_pu?: number;
  vmax_pu?: number;
  /** Index into `Topology.substations`. */
  substation?: number;
}

export interface TopologyBranch {
  id: number;
  /** PowerIO row uid when the source carries one. */
  uid: string | null;
  /** False for a display-only row synthesized by analysis lowering. */
  editable?: boolean;
  from: number;
  to: number;
  rate_mw: number;
  status: number;
  /** Joins two voltage levels. */
  transformer?: boolean;
}

export interface Topology {
  buses: TopologyBus[];
  branches: TopologyBranch[];
  /** Substations for transmission diagrams, grouped without coordinates. */
  substations?: NetworkSubstation[];
  equipment?: NetworkEquipment;
}

/** One parse per dropped file: summary stats, plus map geometry when the
 * file carries coordinates and topology for synthetic placement otherwise. */
export interface IngestedCase extends CaseFileSummary {
  /** Calculation declared by a typed problem instance. */
  formulation?: Formulation;
  /** PowerIO IR used for display edits and every solver Study. */
  module_json: string;
  topology: Topology;
  view: {
    coordinate_space?: "geographic" | "diagram";
    buses: NetworkBus[];
    branches: NetworkBranch[];
    /** Substations for transmission diagrams; `NetworkBus.substation` indexes this list. */
    substations?: NetworkSubstation[];
    equipment?: NetworkEquipment;
  } | null;
}

/** A balanced case retained in the engine: `input` stays in WebAssembly so
 * geo updates and Study creation avoid serializing and round-tripping large
 * PowerIO IR strings across the worker boundary. */
export interface RetainedBalancedCase extends Omit<IngestedCase, "module_json"> {
  module_json?: string;
  input_retained: true;
  input: BrowserBalancedInput;
}

/** Edge family in the collapsed distribution graph. */
export type DistEdgeKind = "line" | "switch" | "transformer";

/** Terminal attachment family. */
export type DistAttachmentKind =
  "load" | "generator" | "ibr" | "shunt" | "source";

/** One element connected to a bus terminal. */
export interface DistGraphAttachment {
  kind: DistAttachmentKind;
  id: string;
}

/** How a load or generator is connected; an IBR's inverter topology. */
export type DistConnection =
  "wye" | "delta" | "single_phase" | "three_leg" | "four_leg" | "other";

/** An attachment with its terminals in its own order and, where the model states it, its
 * connection. */
export interface DistAttachmentDetail extends DistGraphAttachment {
  terminals: string[];
  connection?: DistConnection;
}

/** One transformer winding: its bus, wye or delta, its terminals, rated volts and volt-amperes. */
export interface DistWindingDetail {
  bus: string;
  connection: "wye" | "delta" | "other";
  terminals: string[];
  v_ref: number;
  s_rating: number;
}

/** One bus node in the collapsed distribution graph. `xy` is present when the
 * source carried a position (`[x, y]`, longitude/latitude when the case is
 * geographic); `terminal_attachments` maps each terminal name to the elements
 * on it. */
export interface DistGraphBus {
  id: string;
  terminals: string[];
  grounded: string[];
  /** Declared or conservative conventional neutral terminal, when present. */
  neutral_terminal?: string | null;
  xy?: [number, number];
  load_kw: number;
  gen_kw: number;
  has_source: boolean;
  terminal_attachments?: Record<string, DistGraphAttachment[]>;
  /** Declared voltage magnitude bounds in volts, present only when the model declares them.
   * Phase–neutral bounds list one value per phase terminal; phase–phase bounds one per pair;
   * phase-to-ground bounds are keyed by terminal; sequence and neutral bounds are one value each. */
  voltage_limits?: DistVoltageLimits;
  /** Declared rated voltage in volts where a transformer winding or a source connects: a
   * polyphase winding's line-to-line rating, a single-phase winding's own, a polyphase source's
   * line-to-line magnitude. For telling voltage levels apart, not a base for calculation. */
  nominal_voltage?: number;
  /** The bus's attachments with their terminals and connections. */
  attachments?: DistAttachmentDetail[];
}

export interface DistVoltageLimits {
  vpn_min?: number[];
  vpn_max?: number[];
  vpp_min?: number[];
  vpp_max?: number[];
  /** The phase-terminal pairs the phase–phase bounds are ordered by: (1,2), (2,3), (3,1) of the
   * phase terminals (BMOPF 0.2.0). Present with phase–phase bounds on a bus with two or three
   * phase terminals. */
  vpp_pairs?: [string, string][];
  /** Phase-to-ground magnitude bounds (PowerIO's `v_min`/`v_max`: BMOPF `v_min`/`v_max`, PMD
   * `vm_lb`/`vm_ub`), keyed by the phase terminal they bound. A terminal without a finite bound is
   * absent. */
  v_min_by_terminal?: Record<string, number>;
  v_max_by_terminal?: Record<string, number>;
  /** Positive-sequence magnitude bounds. */
  vpos_min?: number;
  vpos_max?: number;
  /** Negative- and zero-sequence magnitude caps. */
  vneg_max?: number;
  vzero_max?: number;
  /** Neutral-to-ground magnitude cap. */
  vn_max?: number;
}

/** A declared branch rating: per-conductor ampacity in conductor order for lines and switches, or
 * for a transformer the largest winding apparent-power rating (volt-amperes) at each bus it
 * connects, keyed by graph bus id. Every edge of a multi-winding transformer carries the same one. */
export interface DistEdgeRating {
  i_max?: number[];
  s_rating_by_bus?: Record<string, number>;
}

/** One edge in the collapsed distribution graph. `conductors` pairs the
 * `[from_terminal, to_terminal]` names in conductor order; `closed` is false
 * for an open switch. */
export interface DistGraphEdge {
  kind: DistEdgeKind;
  id: string;
  from: string;
  to: string;
  conductors: [string, string][];
  closed: boolean;
  n_phases: number;
  /** Present only when the model declares a rating. */
  rating?: DistEdgeRating;
  /** For a transformer: all its windings. Every winding-pair edge of it carries the same list. */
  windings?: DistWindingDetail[];
}

/** The render-ready bus/terminal projection of a distribution network. */
export interface DistGraph {
  buses: DistGraphBus[];
  edges: DistGraphEdge[];
}

/** Multiconductor case data, terminal graph, and the retained electrical
 * input: PowerIO IR text, or with `{ retain: true }` the module kept in the
 * engine. */
export interface IngestedDistCase {
  /** Explicit solve selection, not merely import-time detection. */
  mc_energized_only?: boolean;
  /** Source-less islands detected on import; retained in the full graph. */
  mc_excluded_islands?: McExcludedIsland[];
  module_json?: string;
  /** The parsed module kept in the engine, in place of `module_json`. Present
   * only when the ingest asked to retain it; the caller owns and frees it. */
  input?: BrowserMcInput;
  /** Set by the engine when it kept the module rather than serializing it. */
  input_retained?: boolean;
  geo_layer?: string;
  mc_pf_enabled?: boolean;
  mc_pf_unavailable_reason?: string | null;
  name: string | null;
  model: "multiconductor";
  n_bus: number;
  n_edge: number;
  n_line: number;
  n_switch: number;
  n_transformer: number;
  n_load: number;
  n_generator: number;
  n_ibr: number;
  n_source: number;
  n_shunt: number;
  /** Capacitor banks read as their own type, which only the BMOPF reader does.
   * A `.dss` or PMD capacitor counts in `n_shunt` instead. Optional because an
   * older compatible engine payload can omit it. */
  n_capacitor?: number;
  load_kw: number;
  gen_kw: number;
  base_frequency: number;
  has_coords: boolean;
  placed_buses: number;
  coords_space: "geographic" | "projected" | "diagram" | "unknown" | "none";
  coords_kind: "geographic" | "planar" | "synthetic";
  diagnostics: PowerIoDiagnostic[];
  graph: DistGraph;
  /** Explicit capability from the reader; absent means inspection only. */
  mc_pf_supported?: boolean;
  /** Whether explicitly holding written taps/capacitor states passes qualification. */
  mc_fixed_controls_available?: boolean;
  /** This independent case records the choice to hold equipment settings fixed. */
  mc_fixed_controls?: boolean;
  /** Reader explanation for an inspection-only distribution payload. */
  mc_pf_reason?: string;
}

/** A materialized case written to a target format: the serialized case text,
 * this output operation's diagnostics, and the format token and file extension. */
export interface ExportedCase {
  text: string;
  diagnostics: PowerIoDiagnostic[];
  format: string;
  extension: string;
}

/** One weighted LMP objective term, addressed by its PowerIO bus id. */
export interface CapacityPlanBusWeightJson {
  bus: number;
  weight: number;
}

export type ImplicitObjectiveJson = {
  kind: "weighted_lmp";
  weights: CapacityPlanBusWeightJson[];
};

/** Capacity increases considered by the bounded planning search. */
export interface CapacityPlanSpecJson {
  objective: ImplicitObjectiveJson;
  candidates: string[];
  max_increase_per_branch_mw: number;
  budget_mw: number;
  increment_mw: number;
  max_changed_lines: number;
  exact_solve_budget: number;
}

export interface CapacityPlanRatingChangeJson {
  branch: string;
  delta_mw: number;
}

/** One recorded search step: the gradient direction, the trial, the first
 * order prediction, the exact outcome, and whether the step was kept. */
export interface CapacityPlanIterationJson {
  gradient: Array<{ branch: string; value: number }>;
  delta_mw: CapacityPlanRatingChangeJson[];
  predicted_phi_delta: number;
  exact_phi_delta: number | null;
  first_order_error: number | null;
  first_order_error_rel: number | null;
  accepted: boolean;
  reason: string;
}

export interface CapacityPlanResultSummaryJson {
  phi: number;
  declared_objective: number;
  /** One-based position in this planning operation's exact solve budget. */
  exact_solve: number;
}

/** The outcome of one bounded planning search and its unapplied
 * proposal. */
export interface CapacityPlanOutcomeJson {
  baseline: CapacityPlanResultSummaryJson;
  exact_verified_result: CapacityPlanResultSummaryJson;
  baseline_phi: number;
  final_phi: number;
  proposal: CapacityPlanRatingChangeJson[];
  spent_budget_mw: number;
  exact_solves: number;
  iterations: CapacityPlanIterationJson[];
}

export async function preloadEngine(): Promise<void> {
  await engineHost().call({ op: "preload" });
}

export type JsonDropKind =
  "module" | "transmission" | "distribution" | "ambiguous" | "unknown";

export interface JsonDropClassification {
  kind: JsonDropKind;
  format: string | null;
}

/** A JSON drop classified and ingested in one engine request. Unknown and
 * ambiguous documents carry no payload; every recognized family carries the
 * same typed payload returned by its dedicated ingest API. */
export type IngestedJsonDrop =
  | {
      /** A PowerIO IR (`pio-ir`) document; the payload family follows the
       * network family carried by the module value. */
      kind: "module";
      format: null;
      payload: IngestedCase | IngestedDistCase;
    }
  | { kind: "transmission"; format: string; payload: IngestedCase }
  | { kind: "distribution"; format: string; payload: IngestedDistCase }
  | { kind: "ambiguous" | "unknown"; format: null; payload: null };

/** Classify JSON bytes through powerio's Rust routing table. A stored module
 * passes the strict module reader so the payload family is authoritative. */
export async function classifyJson(
  bytes: Uint8Array,
): Promise<JsonDropClassification> {
  assertEngineInputBytes(bytes);
  return parseApiResult("classifier",
    expectText(await engineHost().call({ op: "classify_json", bytes })),
  );
}

/** Ingest options for a multiconductor case. */
export interface IngestRetainOptions {
  /** Keep the parsed multiconductor module in the engine as `payload.input`
   * instead of returning it as `module_json`. A whole-city model's IR text is
   * hundreds of megabytes; a retained module never crosses the boundary as
   * text, and calculations start from it directly. */
  retain?: boolean;
}

/** Classify and ingest one dropped JSON document in the same engine request.
 * This avoids parsing a recognized package once to classify it and again to
 * consume it. */
export async function ingestJsonDrop(
  bytes: Uint8Array,
  options: IngestRetainOptions = {},
): Promise<IngestedJsonDrop> {
  assertEngineInputBytes(bytes);
  if (!options.retain) {
    return parseApiResult("json_drop",
      expectText(await engineHost().call({ op: "ingest_json_drop", bytes })),
    );
  }
  const host = engineHost();
  const input = ++mcInputSeq;
  const drop = await readRetainedResult<IngestedJsonDrop>(host, input, "json_drop",
    host.call({ op: "ingest_json_drop", bytes, input }),
  );
  const payload = drop.payload;
  if (payload && "model" in payload && payload.input_retained) attachInput(payload, host, input);
  else await releaseUnownedInput(host, input);
  return drop;
}

/** Asserts a request that must carry a text payload actually did. */
function expectText(value: EngineValue): string {
  if (typeof value !== "string")
    throw new Error("engine returned no text payload");
  return value;
}

/** Asserts a request that must carry a numeric array actually did. */
function expectFloat64(value: EngineValue): Float64Array {
  if (!(value instanceof Float64Array))
    throw new Error("engine returned no numeric array");
  return value;
}

/** Legacy filename hints. For a local case, pass its extension including
 * the leading dot to ingestCase so PowerIO chooses the reader. */
export function formatOf(name: string): string | null {
  const ext = name.split(".").pop()?.toLowerCase();
  switch (ext) {
    case "m":
    case "raw":
    case "aux":
    case "pwb":
      return ext;
    case "epc":
      return "pslf";
    default:
      return null;
  }
}

function clampLayer(layer?: string): string | undefined {
  if (layer === undefined) return undefined;
  try {
    assertEngineInputText(layer);
    return layer;
  } catch {
    // Apply separately so an oversized layer cannot hide a valid network.
    return undefined;
  }
}

/** Parse a balanced case with PowerIO. Supply the original bytes and a file
 * extension such as ".m" or an explicit reader name such as "matpower".
 * A single geographic layer can be attached while the parsed module is
 * still in the engine. Keep the source topology and notes distinct from
 * the placed view. Only the final module needs to cross the worker boundary. */
export async function ingestCase(
  bytes: Uint8Array,
  format: string,
  layer?: string,
): Promise<IngestedCase & { applied?: AppliedGeoCase }> {
  assertEngineInputBytes(bytes);
  layer = clampLayer(layer);
  const raw = expectText(await engineHost().call({
    op: "ingest_case", bytes, format, ...(layer !== undefined && { layer }),
  }));
  const result = parseResultText("ingest_balanced", raw);
  if (layer !== undefined && Array.isArray(result)) {
    const applied = await validateApiResult<AppliedGeoCase>("ingest_balanced", result[1]);
    const source = await validateApiResult<IngestedCase>("ingest_balanced", {
      ...result[0], module_json: applied.module_json,
    });
    return { ...source, applied };
  }
  return validateApiResult<IngestedCase>("ingest_balanced", result);
}

/** Parse a balanced case and keep the `PioModule` inside the engine as a
 * {@link BrowserBalancedInput} instead of serializing `module_json`. */
export async function ingestCaseRetained(
  bytes: Uint8Array,
  format: string,
  layer?: string,
): Promise<RetainedBalancedCase & { applied?: RetainedAppliedGeoCase }> {
  assertEngineInputBytes(bytes);
  layer = clampLayer(layer);
  const host = engineHost();
  const handle = ++balancedInputSeq;
  try {
    const raw = expectText(
      await host.call({
        op: "ingest_case",
        bytes,
        format,
        ...(layer !== undefined && { layer }),
        input: handle,
      }),
    );
    const result = parseResultText("ingest_balanced_view", raw);
    const input = new BrowserBalancedInput(host, handle);
    if (layer !== undefined && Array.isArray(result)) {
      const applied = await validateApiResult<RetainedAppliedGeoCase>(
        "ingest_balanced_view",
        result[1],
      );
      const source = await validateApiResult<RetainedBalancedCase>(
        "ingest_balanced_view",
        result[0],
      );
      applied.input = input;
      source.input = input;
      return { ...source, applied };
    }
    const source = await validateApiResult<RetainedBalancedCase>(
      "ingest_balanced_view",
      result,
    );
    source.input = input;
    return source;
  } catch (error) {
    await releaseUnownedInput(host, handle, "balanced_input_free");
    throw error;
  }
}

let balancedInputSeq = 0;

/** A parsed balanced transmission module kept in the engine. */
export class BrowserBalancedInput {
  #freed = false;

  constructor(
    readonly host: EngineHost,
    readonly handle: number,
  ) {
    inputCleanup?.register(
      this,
      { host, handle, op: "balanced_input_free" },
      this,
    );
  }

  #ensureActive(): void {
    if (this.#freed) throw new Error("balanced input was freed");
  }

  async #callText(
    op: "balanced_input_module_json" | "balanced_input_extract_geo",
  ): Promise<string> {
    this.#ensureActive();
    return expectText(await this.host.call({ op, input: this.handle }));
  }

  async #transform<T extends RetainedBalancedCase>(
    buildReq: (output: number) => EngineRequest,
  ): Promise<T> {
    this.#ensureActive();
    const output = ++balancedInputSeq;
    try {
      const result = await parseApiResult<T>(
        "ingest_balanced_view",
        expectText(await this.host.call(buildReq(output))),
      );
      result.input = new BrowserBalancedInput(this.host, output);
      return result;
    } catch (error) {
      await releaseUnownedInput(this.host, output, "balanced_input_free");
      throw error;
    }
  }

  moduleJson(): Promise<string> {
    return this.#callText("balanced_input_module_json");
  }

  extractGeo(): Promise<string> {
    return this.#callText("balanced_input_extract_geo");
  }

  applyGeo(layer: string): Promise<RetainedAppliedGeoCase> {
    this.#ensureActive();
    assertEngineInputText(layer);
    return this.#transform((output) => ({
      op: "balanced_input_apply_geo",
      input: this.handle,
      output,
      layer,
    }));
  }

  applyLayout(
    coords: Record<number, [number, number]>,
    kind: "synthetic" | "manual",
  ): Promise<RetainedStampedLayoutCase> {
    return this.#transform((output) => ({
      op: "balanced_input_apply_layout",
      input: this.handle,
      output,
      coords: JSON.stringify(coords),
      kind,
    }));
  }

  applyDisplayGeo(bytes: Uint8Array): Promise<RetainedAppliedGeoCase> {
    this.#ensureActive();
    assertEngineInputBytes(bytes);
    return this.#transform((output) => ({
      op: "balanced_input_apply_display_geo",
      input: this.handle,
      output,
      bytes,
    }));
  }

  free(): void {
    if (this.#freed) return;
    this.#freed = true;
    inputCleanup?.unregister(this);
    void this.host
      .call({ op: "balanced_input_free", input: this.handle })
      .catch(() => {});
  }
}

/** A balanced calculation input: PowerIO IR text, or a module kept in the engine. */
export type BalancedModuleInput = string | BrowserBalancedInput;

/** Parse a multiconductor distribution case for viewing. `format` is a
 * distribution reader token (`dss`, `bmopf`, `pmd`) or `pio` for a `.pio.json`
 * package carrying a multiconductor payload. Rejects on malformed input or a
 * balanced package (which the study-restore path handles). */
export async function ingestDistCase(
  text: string,
  format: string,
): Promise<IngestedDistCase> {
  assertEngineInputLength(text.length);
  return parseApiResult("ingest_distribution",
    expectText(
      await engineHost().call({ op: "ingest_dist_case", text, format }),
    ),
  );
}

/** Byte entry point for a dropped distribution case or package. */
export async function ingestDistCaseBytes(
  bytes: Uint8Array,
  format: string,
  options: IngestRetainOptions = {},
): Promise<IngestedDistCase> {
  assertEngineInputBytes(bytes);
  if (!options.retain) {
    return parseApiResult("ingest_distribution",
      expectText(
        await engineHost().call({
          op: "ingest_dist_case_bytes",
          bytes,
          format,
        }),
      ),
    );
  }
  const host = engineHost();
  const input = ++mcInputSeq;
  const payload = await readRetainedResult<IngestedDistCase>(host, input, "ingest_distribution",
    host.call({ op: "ingest_dist_case_bytes", bytes, format, input }),
  );
  if (payload.input_retained) attachInput(payload, host, input);
  else await releaseUnownedInput(host, input);
  return payload;
}

/** Release a new input when no browser object takes ownership. */
async function releaseUnownedInput(
  host: EngineHost,
  input: number,
  op: "mc_input_free" | "balanced_input_free" = "mc_input_free",
): Promise<void> {
  await host.call({ op, input }).catch(() => {});
}

async function readRetainedResult<T>(
  host: EngineHost,
  input: number,
  name: Parameters<typeof parseApiResult>[0],
  response: Promise<EngineValue>,
): Promise<T> {
  try {
    return await parseApiResult<T>(name, await response);
  } catch (error) {
    await releaseUnownedInput(host, input);
    throw error;
  }
}

/** Wrap the module the engine kept for `payload` under `handle`. */
function attachInput(
  payload: IngestedDistCase,
  host: EngineHost,
  handle: number,
) {
  if (payload.input_retained) payload.input = new BrowserMcInput(host, handle);
}

let mcInputSeq = 0;

/** Release a stored network when its browser object is collected. */
const inputCleanup =
  typeof FinalizationRegistry === "undefined"
    ? null
    : new FinalizationRegistry<{
        host: EngineHost;
        handle: number;
        op: "mc_input_free" | "balanced_input_free";
      }>(({ host, handle, op }) => {
        void host.call({ op, input: handle }).catch(() => {});
      });

/** A parsed multiconductor module kept in the engine. Calculations start
 * from it without the module crossing the worker boundary; its PowerIO IR
 * text is built only on request. Valid until {@link free}, or until the
 * engine worker that holds it is lost. */
export class BrowserMcInput {
  #freed = false;

  constructor(
    /** The engine holding the module; a session from it runs there too. */
    readonly host: EngineHost,
    /** The engine-side handle. */
    readonly handle: number,
  ) {
    inputCleanup?.register(this, { host, handle, op: "mc_input_free" }, this);
  }

  /** The module as PowerIO IR text, for saving, exporting, or attaching
   * coordinates. */
  async moduleJson(): Promise<string> {
    if (this.#freed) throw new Error("multiconductor input was freed");
    return expectText(
      await this.host.call({ op: "mc_input_module_json", input: this.handle }),
    );
  }

  /** Write one feeder on the host that holds it. */
  async export(
    format: DistExportFormat,
    options: DistExportOptions = {},
  ): Promise<ExportedDistCase> {
    if (this.#freed) throw new Error("multiconductor input was freed");
    return requestDistExport(this.host, this.handle, format, options);
  }

  /** Select energized islands on this input's host. The caller owns the new input. */
  async prepareEnergized(): Promise<McRetainedEnergizedPreparation> {
    if (this.#freed) throw new Error("multiconductor input was freed");
    const output = ++mcInputSeq;
    const prepared = await readRetainedResult<{
      input_retained: boolean;
      network_scope: McRetainedEnergizedPreparation["network_scope"];
      excluded_islands: McRetainedEnergizedPreparation["excluded_islands"];
    }>(this.host, output, "energized_retained",
      this.host.call({
        op: "mc_input_prepare_energized",
        input: this.handle,
        output,
      }),
    );
    if (!prepared.input_retained) {
      await releaseUnownedInput(this.host, output);
      throw new Error("Engine did not retain the prepared multiconductor input");
    }
    return {
      input: new BrowserMcInput(this.host, output),
      network_scope: prepared.network_scope,
      excluded_islands: prepared.excluded_islands,
    };
  }

  free(): void {
    if (this.#freed) return;
    this.#freed = true;
    inputCleanup?.unregister(this);
    void this.host
      .call({ op: "mc_input_free", input: this.handle })
      .catch(() => {});
  }
}

/** A multiconductor calculation input: PowerIO IR text, or a module the
 * engine keeps. */
export type McModuleInput = string | BrowserMcInput;

/** Write an opened distribution case or a single PowerIO module.
 * Keep all returned files together and inspect the writer diagnostics. */
export async function exportDistCase(
  source: IngestedDistCase | McModuleInput,
  format: DistExportFormat,
  options: DistExportOptions = {},
): Promise<ExportedDistCase> {
  const input = typeof source === "string" || source instanceof BrowserMcInput
    ? source
    : source.input ?? source.module_json;
  if (input instanceof BrowserMcInput) return input.export(format, options);
  if (typeof input !== "string")
    throw new Error("Distribution case has no retained input or PowerIO module");
  return requestDistExport(engineHost(), input, format, options);
}

/** A PowerWorld drawing decoded in its declared diagram coordinate system. */
export type DisplayPreview = ParsedGeoLayer;

/** True for binary display files (PowerWorld .pwd), read via parseDisplay.
 * Kept separate from formatOf: a .pwd is display data, not a case format. */
export function isDisplayFile(name: string): boolean {
  return name.split(".").pop()?.toLowerCase() === "pwd";
}

export async function parseDisplay(bytes: Uint8Array): Promise<DisplayPreview> {
  assertEngineInputBytes(bytes);
  return parseApiResult("parsed_geo",
    expectText(
      await engineHost().call({ op: "parse_display", bytes, format: "pwd" }),
    ),
  );
}

/** A parsed geographic sidecar: the layer as its canonical `.geo.json`
 * document (hand it to {@link applyGeo} or `BrowserStudy.applyGeoLayer`),
 * the reader's structured diagnostics, and the feature counts. */
export interface ParsedGeoLayer {
  layer: string;
  diagnostics: PowerIoDiagnostic[];
  n_points: number;
  n_routes: number;
}

/** Result of applying a geographic layer onto a case network. */
export interface GeoApplyReport {
  matched_buses: number;
  matched_branches: number;
  unmatched_features: number;
  notes: string[];
}

/** The refreshed ingest payload after a geo apply: `module_json`, the view,
 * and the summary all reflect the applied coordinates, and `report` carries
 * the matched/unmatched counts for the warnings panel. */
export interface AppliedMcGeoCase extends IngestedDistCase {
  report: GeoApplyReport;
}

export interface AppliedGeoCase extends IngestedCase {
  report: GeoApplyReport;
}

export interface RetainedAppliedGeoCase extends RetainedBalancedCase {
  report: GeoApplyReport;
}

/** The refreshed ingest payload after stamping a layout, plus `layer`, the
 * stamped layout as a canonical `.geo.json` document (ready to download or
 * to sync onto a live study). */
export interface StampedLayoutCase extends IngestedCase {
  layer: string;
}

export interface RetainedStampedLayoutCase extends RetainedBalancedCase {
  layer: string;
}

/** Parse a geographic sidecar (buscoords CSV, aliased CSV/JSON records,
 * GeoJSON) from raw dropped bytes through powerio's tolerant reader. `hint`
 * is the file name (picks CSV against JSON; "" sniffs). Rejects input with
 * no usable coordinates. */
export async function parseGeo(
  bytes: Uint8Array,
  hint: string,
): Promise<ParsedGeoLayer> {
  assertEngineInputBytes(bytes);
  return parseApiResult("parsed_geo",
    expectText(await engineHost().call({ op: "parse_geo", bytes, hint })),
  );
}

/** Apply a parsed layer onto a case network (matching by uid, external id,
 * name, and the unordered branch endpoint pair). Rejects when nothing
 * matched. */
export async function applyGeo(
  moduleInput: string,
  layer: string,
): Promise<AppliedGeoCase>;
export async function applyGeo(
  moduleInput: BrowserBalancedInput,
  layer: string,
): Promise<RetainedAppliedGeoCase>;
export async function applyGeo(
  moduleInput: BalancedModuleInput,
  layer: string,
): Promise<AppliedGeoCase | RetainedAppliedGeoCase>;
export async function applyGeo(
  moduleInput: BalancedModuleInput,
  layer: string,
): Promise<AppliedGeoCase | RetainedAppliedGeoCase> {
  if (moduleInput instanceof BrowserBalancedInput) {
    return moduleInput.applyGeo(layer);
  }
  assertEngineInputLength(moduleInput.length);
  return parseApiResult("ingest_balanced",
    expectText(
      await engineHost().call({
        op: "apply_geo",
        module_json: moduleInput,
        layer,
      }),
    ),
  );
}

/** Apply geographic or drawing coordinates to a multiconductor case. */
export async function applyMcGeo(
  moduleJson: string,
  layer: string,
): Promise<AppliedMcGeoCase> {
  assertEngineInputLength(moduleJson.length);
  const result = await parseApiResult<AppliedMcGeoCase>("ingest_distribution",
    expectText(
      await engineHost().call({
        op: "apply_geo",
        module_json: moduleJson,
        layer,
      }),
    ),
  );
  if (result.model !== "multiconductor")
    throw new Error("Expected a multiconductor case");
  return result;
}

/** Stamp a computed layout (bus id => [lon, lat]) onto a case network with
 * its provenance, so saves and exports carry it. */
export async function applyLayout(
  moduleInput: string,
  coords: Record<number, [number, number]>,
  kind: "synthetic" | "manual",
): Promise<StampedLayoutCase>;
export async function applyLayout(
  moduleInput: BrowserBalancedInput,
  coords: Record<number, [number, number]>,
  kind: "synthetic" | "manual",
): Promise<RetainedStampedLayoutCase>;
export async function applyLayout(
  moduleInput: BalancedModuleInput,
  coords: Record<number, [number, number]>,
  kind: "synthetic" | "manual",
): Promise<StampedLayoutCase | RetainedStampedLayoutCase>;
export async function applyLayout(
  moduleInput: BalancedModuleInput,
  coords: Record<number, [number, number]>,
  kind: "synthetic" | "manual",
): Promise<StampedLayoutCase | RetainedStampedLayoutCase> {
  if (moduleInput instanceof BrowserBalancedInput) {
    return moduleInput.applyLayout(coords, kind);
  }
  assertEngineInputLength(moduleInput.length);
  return parseApiResult("ingest_balanced",
    expectText(
      await engineHost().call({
        op: "apply_layout",
        module_json: moduleInput,
        coords: JSON.stringify(coords),
        kind,
      }),
    ),
  );
}

/** A case's coordinates as a canonical `.geo.json` document. Rejects when the
 * case carries none. */
export async function extractGeo(
  moduleInput: BalancedModuleInput,
): Promise<string> {
  if (moduleInput instanceof BrowserBalancedInput) {
    return moduleInput.extractGeo();
  }
  assertEngineInputLength(moduleInput.length);
  return expectText(
    await engineHost().call({ op: "extract_geo", module_json: moduleInput }),
  );
}

export type SchematicStrategy = "tidy" | "leaf-order";

export interface SchematicOptions {
  /** `tidy` packs subtrees by their per-depth contours; `leaf-order` gives every leaf a row. */
  strategy?: SchematicStrategy;
  /** Horizontal distance per branch step. */
  dx?: number;
  /** Minimum vertical distance between rows. */
  dy?: number;
  /** Vertical room reserved below a bus per kind of attached equipment; 0 disables. */
  attachment_gap?: number;
}

/** Columnar schematic geometry in graph order; y grows downwards. Edge roles: 0 tree route,
 * 1 closed branch outside the display tree (a loop), 2 open or unreachable. */
export interface SchematicLayout {
  version: number;
  strategy: SchematicStrategy;
  /** `x, y` per bus. */
  positions: number[];
  /** `x0, y0, x1, y1` per segment; a routed edge has several. */
  segments: number[];
  segment_edge: number[];
  role: number[];
  parent: number[];
  parent_edge: number[];
  depth: number[];
  roots: number[];
  bounds: [number, number, number, number];
  /** Attachment symbol `i` of a bus sits `(i + 1) * attachment_gap` below it. */
  attachment_gap: number;
  /** Distinct attachment kinds per bus: the reserved symbol slots. */
  attachment_slots: number[];
}

/** Lay out a multiconductor graph as a schematic in the engine: a breadth-first forest from the
 * source buses (matching the browser's display tree), with right-angled tree routes. */
export async function mcSchematicLayout(
  graph: DistGraph,
  options: SchematicOptions = {},
): Promise<SchematicLayout> {
  const graphJson = JSON.stringify(graph);
  assertEngineInputLength(graphJson.length);
  return parseApiResult("mc_layout",
    expectText(
      await engineHost().call({
        op: "mc_schematic_layout",
        graph_json: graphJson,
        options_json: JSON.stringify(options),
      }),
    ),
  );
}

/** A balanced network as columns for the substation overview layout, in payload order. */
export interface TxLayoutInput {
  /** Substation index per bus (`NetworkBus.substation`). */
  bus_substation: number[];
  /** Nominal kV per bus; 0 when unknown. */
  kv: number[];
  /** Bus row of each branch end; -1 when the bus is not drawn. */
  from: number[];
  to: number[];
  /** 1 in service, 0 out. */
  in_service: number[];
  /** `x, y` per bus (y down): the seeds, usually Web Mercator metres. */
  xy: number[];
}

export interface TxLayoutOptions {
  /** `given` starts substations at their buses' positions; `stress` lays them out by their
   * connections (sparse stress), fitted into the same frame, for synthetic positions. */
  seeding?: "given" | "stress";
  /** Typical substation box size as a fraction of the median spacing between neighbouring
   * substations. */
  fill?: number;
  /** Density tiers: radius in median spacings, neighbour counts and the scale for each tier. */
  tier_radius?: number;
  tier_counts?: [number, number];
  tier_scales?: [number, number];
  /** Candidate offsets either side of the seed, per axis. */
  search?: number;
  /** Rounds of channel spacing in line routing (default 10); 0 draws straight lines. */
  route_iterations?: number;
}

/** Columnar substation overview in the units of the seeds; y grows downwards. Edge roles: 0 line
 * between substations, 1 inside a substation (a transformer or coupler), 2 out of service. */
export interface TxLayout {
  version: number;
  /** `x, y` per bus: the middle of its busbar. */
  positions: number[];
  /** `x0, y0, x1, y1` per bus. */
  busbars: number[];
  /** `x0, y0, x1, y1` per substation. */
  boxes: number[];
  /** `x0, y0, x1, y1` per segment; a routed branch has several. */
  segments: number[];
  segment_edge: number[];
  role: number[];
  /** Drawing units per interior grid block, before tier scaling. */
  unit: number;
  /** Tier scale per substation. */
  scale: number[];
  bounds: [number, number, number, number];
}

/** Solve the explicit DC grid only. AC converter powers are outputs for a subsequent
 * AC calculation; this call does not claim a coupled AC/DC solution. */
export async function solveDcGrid(grid: DcGrid): Promise<DcGridSolution> {
  const input = JSON.stringify(grid);
  assertEngineInputLength(input.length);
  return parseApiResult("dc_grid",
    expectText(
      await engineHost().call({ op: "solve_dc_grid", input_json: input }),
    ),
  );
}

/** Detailed AC/DC power flow with converter Q/voltage controls and optional
 * source regulators. DC OPF optimizes AC generation with fixed DC transfers. */
export async function solveAcDc(
  moduleJson: string,
  formulation: "acpf" | "dcpf" | "dcopf" = "acpf",
  automaticRegulators = false,
): Promise<import("./dc-grid.js").AcDcSolution> {
  assertEngineInputLength(moduleJson.length);
  return parseApiResult("ac_dc",
    expectText(
      await engineHost().call({
        op: "solve_ac_dc",
        module_json: moduleJson,
        formulation,
        automatic_regulators: automaticRegulators,
      }),
    ),
  );
}

/** Lay out a balanced network as a substation overview in the engine: substations placed greedily
 * near their seeds, one busbar per bus inside each, lines between busbar slots. */
export async function txSchematicLayout(
  input: TxLayoutInput,
  options: TxLayoutOptions = {},
): Promise<TxLayout> {
  const inputJson = JSON.stringify(input);
  assertEngineInputLength(inputJson.length);
  return parseApiResult("tx_layout",
    expectText(
      await engineHost().call({
        op: "tx_schematic_layout",
        input_json: inputJson,
        options_json: JSON.stringify(options),
      }),
    ),
  );
}

/** Fill case coordinates from a PowerWorld `.pwd` sibling: substation symbols
 * project to approximate longitude/latitude and join onto buses through the
 * `SubNum` extras key. Rejects when no bus joined. */
export async function applyDisplayGeo(
  moduleInput: string,
  bytes: Uint8Array,
): Promise<AppliedGeoCase>;
export async function applyDisplayGeo(
  moduleInput: BrowserBalancedInput,
  bytes: Uint8Array,
): Promise<RetainedAppliedGeoCase>;
export async function applyDisplayGeo(
  moduleInput: BalancedModuleInput,
  bytes: Uint8Array,
): Promise<AppliedGeoCase | RetainedAppliedGeoCase>;
export async function applyDisplayGeo(
  moduleInput: BalancedModuleInput,
  bytes: Uint8Array,
): Promise<AppliedGeoCase | RetainedAppliedGeoCase> {
  if (moduleInput instanceof BrowserBalancedInput) {
    return moduleInput.applyDisplayGeo(bytes);
  }
  assertEngineInputLength(moduleInput.length);
  assertEngineInputBytes(bytes);
  return parseApiResult("ingest_balanced",
    expectText(
      await engineHost().call({
        op: "apply_display_geo",
        module_json: moduleInput,
        bytes,
      }),
    ),
  );
}

export async function capabilities(): Promise<ProblemCaps[]> {
  return parseApiResult("capabilities",
    expectText(await engineHost().call({ op: "capabilities" })),
  );
}

export async function solveModule(
  moduleJson: string,
  request: SolveRequest = {},
): Promise<SolveResponse> {
  return parseApiResult(
    "solve",
    expectText(
      await engineHost().call({
        op: "solve_module",
        module_json: moduleJson,
        request: JSON.stringify(request),
      }),
    ),
  );
}

/** Multiconductor fixed-point power-flow settings. Engine solve/session entry
 * points fill omitted fields from {@link DEFAULT_MC_PF_OPTIONS}; controller
 * reruns first merge overrides into the selected case settings. Load-envelope
 * thresholds change load equations, independently of numerical convergence.
 * Effective settings are retained in the result's load-model assessment. */
export interface McPfOptions {
  /** Maximum absolute complex-voltage change between iterations, in volts;
   * positive, default 1e-4. Convergence also requires the KCL check. */
  tolerance?: number;
  /** Maximum fixed-point iterations; positive integer, default 100. */
  max_iterations?: number;
  /** Dimensionless voltage-update factor in (0, 1]; default 1 (full update). */
  damping?: number;
  /** Positive near-zero voltage guard for load-current evaluation, in volts;
   * default 1e-9. This is not a convergence tolerance. */
  zero_voltage_tolerance?: number;
  /** Positive absolute physical KCL floor in amperes; default 1e-4.
   * At each unknown terminal, |residual| <= absolute + relative * I_scale. */
  absolute_kcl_tolerance?: number;
  /** Nonnegative dimensionless KCL tolerance; default 1e-5. I_scale is the
   * larger of summed incident-current magnitudes and net load-current magnitude. */
  relative_kcl_tolerance?: number;
  /** Apply the legacy OpenDSS-style envelope to unbounded laws; default true.
   * Explicit source bounds, cutoff and current limits always take precedence.
   * False uses original load equations at every voltage. Thresholds must still
   * satisfy 0 < v_low_pu < v_min_pu < v_max_pu when the envelope is disabled. */
  voltage_envelope?: boolean;
  /** Per-unit voltage below which loads use nominal constant impedance;
   * default 0.5. Envelope thresholds are not engineering voltage limits. */
  v_low_pu?: number;
  /** Lower edge of the original load-law band, in per unit; default 0.85.
   * Below it, the envelope transitions toward the low-voltage impedance law. */
  v_min_pu?: number;
  /** Upper edge of the original load-law band, in per unit; default 1.15.
   * Above it, the envelope uses impedance matched to the original law here. */
  v_max_pu?: number;
}

/** Effective defaults shared by settings controls and programmatic reruns. */
export const DEFAULT_MC_PF_OPTIONS: Readonly<Required<McPfOptions>> =
  Object.freeze({
    ...settingsCatalog.calculations.find((c) => c.calculation === "mc_ac_pf")!
      .defaults,
  } as Required<McPfOptions>);

export function validateMcPfOptions(options: McPfOptions): string | null {
  const o = { ...DEFAULT_MC_PF_OPTIONS, ...options };
  if (
    Object.entries(o).some(
      ([key, value]) => key !== "voltage_envelope" && !Number.isFinite(value),
    )
  )
    return "Every solver setting must be a finite number.";
  if (typeof o.voltage_envelope !== "boolean")
    return "Select whether to use the load-model envelope.";
  if (!Number.isSafeInteger(o.max_iterations) || o.max_iterations < 1)
    return "Maximum iterations must be a positive integer.";
  if (o.damping <= 0 || o.damping > 1)
    return "Damping must be greater than 0 and at most 1.";
  if (
    o.tolerance <= 0 ||
    o.zero_voltage_tolerance <= 0 ||
    o.absolute_kcl_tolerance <= 0 ||
    o.relative_kcl_tolerance < 0
  )
    return "Tolerances must be positive; relative KCL tolerance may be zero.";
  if (!(0 < o.v_low_pu && o.v_low_pu < o.v_min_pu && o.v_min_pu < o.v_max_pu))
    return "Load-model thresholds must satisfy 0 < Vlow < Vmin < Vmax.";
  return null;
}

export interface McLoadModelAssessment {
  status: "original" | "modified" | "unverified";
  modified_branch_count: number;
  original_kcl_residual: number | null;
  original_scaled_kcl_residual: number | null;
  options: Required<McPfOptions>;
}

export interface McLoadModelChange {
  load: string;
  branch: number;
  bus: string;
  voltage_pu: number;
  solved_power: McComplex;
  original_power: McComplex | null;
}

/** Missing qualification on legacy results never implies original-model success. */
export function mcLoadModelLabel(
  model: McLoadModelAssessment | null | undefined,
): string {
  if (model?.status === "original") return "Original load model verified";
  if (model?.status === "modified")
    return "Modified load model — non-canonical result";
  return "Original load model not verified";
}

export interface McComplex {
  re: number;
  im: number;
}

export interface McElementPort {
  element: string;
  kind: string;
  branch: number;
  bus: string;
  terminal: string;
  current_into_element: McComplex;
  power_into_element: McComplex;
}

export interface McSourceReaction {
  source: string;
  terminal: string;
  current_into_network: McComplex;
  power_into_network: McComplex;
}

/** Source-less bus islands explicitly left out of the calculation, not solved at zero voltage. */
export interface McExcludedIsland {
  buses: string[];
  equipment: { kind: string; name: string }[];
}
export interface McNetworkScope {
  excluded_island_count: number;
  excluded_bus_count: number;
  excluded_equipment_count: number;
  excluded_load_count: number;
}
export interface McRetainedEnergizedPreparation {
  input: BrowserMcInput;
  network_scope: McNetworkScope | null;
  excluded_islands: McExcludedIsland[];
}
export interface McEnergizedPreparation {
  module_json: string;
  network_scope: McNetworkScope | null;
  excluded_islands: McExcludedIsland[];
}
export function summarizeMcExcludedIslands(
  islands: McExcludedIsland[],
): McNetworkScope | null {
  if (!islands.length) return null;
  const equipment = new Set(
    islands.flatMap((i) =>
      i.equipment.map((e) => JSON.stringify([e.kind, e.name])),
    ),
  );
  const loads = new Set(
    islands.flatMap((i) =>
      i.equipment.filter((e) => e.kind === "load").map((e) => e.name),
    ),
  );
  return {
    excluded_island_count: islands.length,
    excluded_bus_count: islands.reduce((n, i) => n + i.buses.length, 0),
    excluded_equipment_count: equipment.size,
    excluded_load_count: loads.size,
  };
}
export function mcNetworkScopeLabel(scope?: McNetworkScope | null): string {
  return scope
    ? `Energized network only: ${scope.excluded_island_count} unpowered ${scope.excluded_island_count === 1 ? "island" : "islands"} excluded`
    : "Full network";
}

export interface McPfResult {
  network_scope?: McNetworkScope | null;
  excluded_islands?: McExcludedIsland[];
  converged: boolean;
  /** Absent only for legacy producers; never assume model fidelity when absent. */
  load_model?: McLoadModelAssessment | null;
  load_model_changes?: McLoadModelChange[];
  voltage_valid: boolean;
  min_voltage_pu: number | null;
  max_voltage_pu: number | null;
  voltage_violations: Array<{
    load: string;
    branch: number;
    bus: string;
    voltage: number;
    nominal_voltage: number;
    voltage_pu: number;
    bound: "minimum" | "maximum";
  }>;
  iterations: number;
  factorization_count: number;
  matrix_dimension: number;
  matrix_nonzeros: number;
  voltage_change: number;
  physical_kcl_residual: number;
  scaled_kcl_residual: number;
  terminals: McTerminalResult[];
  element_ports: McElementPort[];
  source_reactions: McSourceReaction[];
}

export interface McTerminalResult {
  bus: string;
  terminal: string;
  voltage: McComplex;
  /** Current injected into the network at this terminal, amperes. */
  current_into_network: McComplex;
  power_into_network: McComplex;
}

/** The constant-size view of one converged operating point. Scalar fields
 * match {@link McPfResult}; the aggregates are what a results summary shows.
 * Interactive edits return this instead of the full result. */
export interface McPfSummary {
  network_scope?: McNetworkScope | null;
  converged: boolean;
  load_model?: McLoadModelAssessment | null;
  voltage_valid: boolean;
  min_voltage_pu: number | null;
  max_voltage_pu: number | null;
  voltage_violation_count: number;
  iterations: number;
  factorization_count: number;
  matrix_dimension: number;
  matrix_nonzeros: number;
  voltage_change: number;
  physical_kcl_residual: number;
  scaled_kcl_residual: number;
  terminal_count: number;
  element_port_count: number;
  /** Sum of the source reactions' `V * conj(I)`, VA. */
  source_power_into_network: McComplex;
  /** Sum of `V * conj(I)` over passive equipment ports, VA. */
  passive_loss: McComplex;
  /** Solves performed by the producing session (0 for a stored result). */
  solve_count: number;
}

/** Where one solve spent its time, in milliseconds. */
export interface McPfProfile {
  timed: boolean;
  parse_ms: number;
  prepare_ms: number;
  factor_ms: number;
  load_evaluation_ms: number;
  kcl_and_matvec_ms: number;
  linear_solve_ms: number;
  summary_ms: number;
  total_ms: number;
  iterations: number;
  linear_solves: number;
}

/** A bounded request for one bus's terminals and a page of equipment ports. */
export interface McPfDetailQuery {
  bus?: string | null;
  element?: string | null;
  port_offset?: number;
  /** At most 500; 0 or omitted selects 20. */
  port_limit?: number;
}

export interface McPfDetail {
  /** The session solve this page describes; compare with the summary. */
  solve_count: number;
  terminals: McTerminalResult[];
  element_ports: McElementPort[];
  element_port_total: number;
}

/** Engine heap accounting: live and peak allocator bytes (peak since the last
 * reset) and the WASM linear memory size, which only grows. */
export interface EngineMemoryStats {
  heap_live_bytes: number;
  heap_peak_bytes: number;
  linear_memory_bytes: number;
}

/** Latency breakdown of the most recent session call, milliseconds. */
export interface McPfCallTiming {
  /** Time inside the engine thread: solve plus its own serialization. */
  engine_ms: number | null;
  /** Request to response on the calling thread, including transfer. */
  round_trip_ms: number;
  /** JSON parsing on the calling thread. */
  parse_ms: number;
  /** Characters of JSON received. */
  payload_chars: number;
}

/** Reduce a stored full result to the summary an interactive edit returns.
 * Sums run in result order, matching the engine's own aggregation. */
export function summarizeMcPfResult(
  result: McPfResult,
  solveCount = 0,
): McPfSummary {
  const sourcePower = { re: 0, im: 0 };
  for (const reaction of result.source_reactions) {
    sourcePower.re += reaction.power_into_network.re;
    sourcePower.im += reaction.power_into_network.im;
  }
  const passiveLoss = { re: 0, im: 0 };
  for (const port of result.element_ports) {
    if (
      port.kind === "load" ||
      port.kind === "generator" ||
      port.kind === "ibr"
    )
      continue;
    passiveLoss.re += port.power_into_element.re;
    passiveLoss.im += port.power_into_element.im;
  }
  return {
    ...(result.network_scope ? { network_scope: result.network_scope } : {}),
    converged: result.converged,
    load_model: result.load_model ?? null,
    voltage_valid: result.voltage_valid,
    min_voltage_pu: result.min_voltage_pu,
    max_voltage_pu: result.max_voltage_pu,
    voltage_violation_count: result.voltage_violations.length,
    iterations: result.iterations,
    factorization_count: result.factorization_count,
    matrix_dimension: result.matrix_dimension,
    matrix_nonzeros: result.matrix_nonzeros,
    voltage_change: result.voltage_change,
    physical_kcl_residual: result.physical_kcl_residual,
    scaled_kcl_residual: result.scaled_kcl_residual,
    terminal_count: result.terminals.length,
    element_port_count: result.element_ports.length,
    source_power_into_network: sourcePower,
    passive_loss: passiveLoss,
    solve_count: solveCount,
  };
}

/** The terminals, equipment ports, and source reactions of an
 * {@link McPfResult} as columns, row for row in the same order. Names are
 * indices into `strings`, each stored once; complex values are interleaved
 * `[re, im]` (volts, amperes, VA). A whole-city operating point is a few
 * typed arrays this way, where the object form holds an object and several
 * strings per port. */
export interface McPfResultTables {
  load_model?: McLoadModelAssessment | null;
  network_scope?: McNetworkScope | null;
  excluded_islands?: McExcludedIsland[];
  iterations: number;
  strings: string[];
  terminalBus: Uint32Array;
  terminalName: Uint32Array;
  terminalVoltage: Float64Array;
  /** Current injected into the network. */
  terminalCurrent: Float64Array;
  terminalPower: Float64Array;
  portElement: Uint32Array;
  portKind: Uint32Array;
  portBranch: Uint32Array;
  portBus: Uint32Array;
  portTerminal: Uint32Array;
  /** Current into the element. */
  portCurrent: Float64Array;
  portPower: Float64Array;
  sourceName: Uint32Array;
  sourceTerminal: Uint32Array;
  /** Current injected into the network. */
  sourceCurrent: Float64Array;
  sourcePower: Float64Array;
}

/** The tables of a stored full result, with names interned in row order as
 * the engine does, so both describe one operating point identically. */
export function mcPfResultTables(result: McPfResult): McPfResultTables {
  const strings: string[] = [];
  const index = new Map<string, number>();
  const name = (value: string) => {
    let at = index.get(value);
    if (at === undefined) {
      at = strings.push(value) - 1;
      index.set(value, at);
    }
    return at;
  };
  const complex = (column: Float64Array, row: number, value: McComplex) => {
    column[2 * row] = value.re;
    column[2 * row + 1] = value.im;
  };
  const t = result.terminals.length;
  const p = result.element_ports.length;
  const s = result.source_reactions.length;
  const tables: McPfResultTables = {
    iterations: result.iterations,
    load_model: result.load_model ?? null,
    network_scope: result.network_scope ?? null,
    excluded_islands: result.excluded_islands ?? [],
    strings,
    terminalBus: new Uint32Array(t),
    terminalName: new Uint32Array(t),
    terminalVoltage: new Float64Array(2 * t),
    terminalCurrent: new Float64Array(2 * t),
    terminalPower: new Float64Array(2 * t),
    portElement: new Uint32Array(p),
    portKind: new Uint32Array(p),
    portBranch: new Uint32Array(p),
    portBus: new Uint32Array(p),
    portTerminal: new Uint32Array(p),
    portCurrent: new Float64Array(2 * p),
    portPower: new Float64Array(2 * p),
    sourceName: new Uint32Array(s),
    sourceTerminal: new Uint32Array(s),
    sourceCurrent: new Float64Array(2 * s),
    sourcePower: new Float64Array(2 * s),
  };
  result.terminals.forEach((row, k) => {
    tables.terminalBus[k] = name(row.bus);
    tables.terminalName[k] = name(row.terminal);
    complex(tables.terminalVoltage, k, row.voltage);
    complex(tables.terminalCurrent, k, row.current_into_network);
    complex(tables.terminalPower, k, row.power_into_network);
  });
  result.element_ports.forEach((port, k) => {
    tables.portElement[k] = name(port.element);
    tables.portKind[k] = name(port.kind);
    tables.portBranch[k] = port.branch;
    tables.portBus[k] = name(port.bus);
    tables.portTerminal[k] = name(port.terminal);
    complex(tables.portCurrent, k, port.current_into_element);
    complex(tables.portPower, k, port.power_into_element);
  });
  result.source_reactions.forEach((source, k) => {
    tables.sourceName[k] = name(source.source);
    tables.sourceTerminal[k] = name(source.terminal);
    complex(tables.sourceCurrent, k, source.current_into_network);
    complex(tables.sourcePower, k, source.power_into_network);
  });
  return tables;
}

/** Views into the engine's packed columns, in the order its
 * `McPfResultBuffers` documents. No values are copied. */
async function unpackResultTables(
  value: EngineValue,
): Promise<McPfResultTables> {
  if (
    value === null ||
    typeof value !== "object" ||
    value instanceof Float64Array ||
    value instanceof Uint8Array ||
    value.kind !== "mc_pf_result_buffers"
  ) {
    throw new Error("engine returned no result tables");
  }
  if (!(value.counts instanceof Uint32Array) || value.counts.length !== 4 ||
      !(value.indices instanceof Uint32Array) || !(value.values instanceof Float64Array))
    throw new Error("Invalid engine result table buffers");
  const [iterations, t, p, s] = value.counts;
  if (value.indices.length !== 2 * t + 5 * p + 2 * s ||
      value.values.length !== 6 * t + 4 * p + 4 * s)
    throw new Error("Engine result table lengths do not match counts");
  const strings = await parseApiResult<string[]>("mc_strings", value.strings);
  const metadata = await parseApiResult<Pick<McPfResultTables, "load_model" | "network_scope" | "excluded_islands">>("mc_metadata", value.metadata);
  let at = 0;
  const indices = (rows: number) => value.indices.subarray(at, (at += rows));
  const terminalBus = indices(t);
  const terminalName = indices(t);
  const portElement = indices(p);
  const portKind = indices(p);
  const portBranch = indices(p);
  const portBus = indices(p);
  const portTerminal = indices(p);
  const sourceName = indices(s);
  const sourceTerminal = indices(s);
  for (const column of [terminalBus, terminalName, portElement, portKind, portBus, portTerminal, sourceName, sourceTerminal])
    for (const index of column)
      if (index >= strings.length) throw new Error("Engine result table string index is out of range");
  at = 0;
  const values = (rows: number) => value.values.subarray(at, (at += 2 * rows));
  const terminalVoltage = values(t);
  const terminalCurrent = values(t);
  const terminalPower = values(t);
  const portCurrent = values(p);
  const portPower = values(p);
  const sourceCurrent = values(s);
  const sourcePower = values(s);
  return {
    ...metadata,
    iterations,
    strings,
    terminalBus,
    terminalName,
    terminalVoltage,
    terminalCurrent,
    terminalPower,
    portElement,
    portKind,
    portBranch,
    portBus,
    portTerminal,
    portCurrent,
    portPower,
    sourceName,
    sourceTerminal,
    sourceCurrent,
    sourcePower,
  };
}

/** The detail page {@link BrowserMcPfSession.detail} would return, read from
 * a stored full result (a saved Study, or a solve without a session). */
export function mcPfResultDetail(
  result: McPfResult,
  query: McPfDetailQuery,
  solveCount = 0,
): McPfDetail {
  const limit = query.port_limit || 20;
  const offset = query.port_offset ?? 0;
  const ports = query.element
    ? result.element_ports.filter((port) => port.element === query.element)
    : result.element_ports;
  return {
    solve_count: solveCount,
    terminals: query.bus
      ? result.terminals.filter((terminal) => terminal.bus === query.bus)
      : [],
    element_ports: ports.slice(offset, offset + limit),
    element_port_total: ports.length,
  };
}

/** Self-contained saved Study result for a supported distribution AC PF.
 * The input, options and qualified result make this replayable. Only a verified
 * original-model result also includes a canonical PowerIO solution module. */
export interface McStudySnapshot {
  schema: "tellegen-mc-pf-study";
  version: 1 | 2;
  id: string;
  title: string;
  formulation: "mc_ac_pf";
  input_module: string;
  /** Version 2 omits a canonical solution for modified or unverified models. */
  solution_module: string | null;
  options: McPfOptions;
  result: McPfResult;
}

export interface McLoadPowerEdit {
  load: string;
  branch: number;
  p_w: number;
  q_var: number;
}

export interface McLoadBranchState extends McLoadPowerEdit {
  bus: string;
  base_p_w: number;
  base_q_var: number;
}

/** A live fixed-point current-injection solver retained in the shared engine
 * worker. Load edits reuse its sparse LU and previous converged phasors and
 * answer with the constant-size {@link McPfSummary}; terminal and equipment
 * detail is fetched on demand, as bounded pages or numeric arrays. */
export class BrowserMcPfSession {
  #terminalIds: Promise<Array<[string, string]>> | null = null;
  /** Breakdown of the most recent {@link replaceLoadPowers} call. */
  lastTiming: McPfCallTiming | null = null;

  constructor(
    private readonly host: EngineHost,
    private readonly handle: number,
    /** Summary of the operating point solved when the session was created. */
    readonly initialSummary: McPfSummary,
  ) {}

  async summary(): Promise<McPfSummary> {
    return parseApiResult(
      "mc_summary",
      expectText(
        await this.host.call({
          op: "mc_pf_session_summary",
          session: this.handle,
        }),
      ),
    );
  }

  /** The complete terminal and equipment result as columns: what
   * {@link result} holds, moved as a few typed arrays instead of JSON. A
   * whole-network view of a large case reads the operating point this way. */
  async resultTables(): Promise<McPfResultTables> {
    return unpackResultTables(
      await this.host.call({
        op: "mc_pf_session_result_tables",
        session: this.handle,
      }),
    );
  }

  /** The complete terminal and equipment result. Its size grows with the
   * network, so interactive views use {@link detail} instead. */
  async result(): Promise<McPfResult> {
    return parseApiResult(
      "mc_result",
      expectText(
        await this.host.call({
          op: "mc_pf_session_result",
          session: this.handle,
        }),
      ),
    );
  }

  async loadBranches(): Promise<McLoadBranchState[]> {
    return parseApiResult(
      "mc_load_branches",
      expectText(
        await this.host.call({
          op: "mc_pf_session_load_branches",
          session: this.handle,
        }),
      ),
    );
  }

  /** Replace the absolute edit set and re-solve warm. Returns the summary
   * and records its latency breakdown in {@link lastTiming}. */
  async replaceLoadPowers(edits: McLoadPowerEdit[]): Promise<McPfSummary> {
    const started = performance.now();
    const answer = await callTimed(this.host, {
      op: "mc_pf_session_replace_load_powers",
      session: this.handle,
      edits: JSON.stringify(edits),
    });
    const received = performance.now();
    const text = expectText(answer.value);
    const summary = await parseApiResult("mc_summary", text) as McPfSummary;
    this.lastTiming = {
      engine_ms: answer.engineMs,
      round_trip_ms: received - started,
      parse_ms: performance.now() - received,
      payload_chars: text.length,
    };
    return summary;
  }

  /** One bus's terminals and a page of equipment ports. */
  async detail(query: McPfDetailQuery): Promise<McPfDetail> {
    return parseApiResult(
      "mc_detail",
      expectText(
        await this.host.call({
          op: "mc_pf_session_detail",
          session: this.handle,
          query: JSON.stringify(query),
        }),
      ),
    );
  }

  /** `[bus, terminal]` identities in the order of the terminal arrays. They
   * are fixed for the session, so they are fetched once. */
  terminalIds(): Promise<Array<[string, string]>> {
    this.#terminalIds ??= this.host
      .call({ op: "mc_pf_session_terminal_ids", session: this.handle })
      .then((value) => parseApiResult<Array<[string, string]>>("mc_terminal_ids", value));
    return this.#terminalIds;
  }

  /** Terminal voltages as interleaved `[re, im]` volts. */
  async terminalVoltages(): Promise<Float64Array> {
    return expectFloat64(
      await this.host.call({
        op: "mc_pf_session_terminal_voltages",
        session: this.handle,
      }),
    );
  }

  /** Currents injected into the network as interleaved `[re, im]` amperes. */
  async terminalCurrents(): Promise<Float64Array> {
    return expectFloat64(
      await this.host.call({
        op: "mc_pf_session_terminal_currents",
        session: this.handle,
      }),
    );
  }

  /** Engine phase timings of the latest solve, or of the cold start. */
  async profile(cold = false): Promise<McPfProfile> {
    return parseApiResult(
      "mc_profile",
      expectText(
        await this.host.call({
          op: "mc_pf_session_profile",
          session: this.handle,
          cold,
        }),
      ),
    );
  }

  /** Edited networks built for portable output; ordinary edits build none. */
  async materializationCount(): Promise<number> {
    return Number(
      expectText(
        await this.host.call({
          op: "mc_pf_session_materialization_count",
          session: this.handle,
        }),
      ),
    );
  }

  async inputModule(): Promise<string> {
    return expectText(
      await this.host.call({
        op: "mc_pf_session_input_module",
        session: this.handle,
      }),
    );
  }

  /** The current edited input kept in the engine, without writing it as IR
   * text. The caller owns the returned input. */
  async input(): Promise<BrowserMcInput> {
    const input = ++mcInputSeq;
    await this.host.call({
      op: "mc_pf_session_input",
      session: this.handle,
      input,
    });
    return new BrowserMcInput(this.host, input);
  }

  /** Write the current edited feeder. The session remains available. */
  async export(
    format: DistExportFormat,
    options: DistExportOptions = {},
  ): Promise<ExportedDistCase> {
    const current = await this.input();
    try {
      return await current.export(format, options);
    } finally {
      current.free();
    }
  }

  async snapshot(
    studyId: string,
    studyTitle: string,
  ): Promise<McStudySnapshot> {
    return parseApiResult("mc_study",
      expectText(
        await this.host.call({
          op: "mc_pf_session_snapshot",
          session: this.handle,
          study_id: studyId,
          study_title: studyTitle,
        }),
      ),
    );
  }

  free(): void {
    void this.host
      .call({ op: "mc_pf_session_free", session: this.handle })
      .catch(() => {});
  }
}

let mcPfSessionSeq = 0;

/** Prepare, factor, and solve a persistent multiconductor PF session, from
 * PowerIO IR text or from a module the engine already keeps. */
export async function createMcPfSession(
  input: McModuleInput,
  options: McPfOptions = {},
  signal?: AbortSignal,
): Promise<BrowserMcPfSession> {
  if (typeof input === "string") assertEngineInputLength(input.length);
  signal?.throwIfAborted();
  // A kept module lives in one engine worker; its session must too.
  const host = typeof input === "string" ? engineHost() : input.host;
  const handle = ++mcPfSessionSeq;
  const summary = await parseApiResult(
    "mc_summary",
    expectText(
      await host.call(
        typeof input === "string"
          ? {
              op: "mc_pf_session_new",
              session: handle,
              module_json: input,
              options: JSON.stringify(options),
            }
          : {
              op: "mc_pf_session_from_input",
              session: handle,
              input: input.handle,
              options: JSON.stringify(options),
            },
      ),
    ),
  ) as McPfSummary;
  const session = new BrowserMcPfSession(host, handle, summary);
  if (signal?.aborted) {
    session.free();
    signal.throwIfAborted();
  }
  return session;
}

/** Live and peak heap of the shared engine, with its linear memory size. */
export async function engineMemoryStats(): Promise<EngineMemoryStats> {
  return parseApiResult("memory_stats",
    expectText(await engineHost().call({ op: "memory_stats" })),
  );
}

/** Start a new peak-heap window in the shared engine. */
export async function resetEngineMemoryPeak(): Promise<void> {
  await engineHost().call({ op: "reset_peak_memory" });
}

/** Parse and solve a raw BMOPF multiconductor case in the wasm module. */
export async function solveMcBmopf(
  text: string,
  options: McPfOptions = {},
): Promise<McPfResult> {
  assertEngineInputLength(text.length);
  return parseApiResult(
    "mc_result",
    expectText(
      await engineHost().call({
        op: "solve_mc_bmopf",
        text,
        options: JSON.stringify(options),
      }),
    ),
  );
}

/** Create an independent distribution case using its written equipment settings. */
export async function prepareMcFixedControls(
  moduleJson: string,
): Promise<IngestedDistCase> {
  assertEngineInputLength(moduleJson.length);
  return parseApiResult("ingest_distribution",
    expectText(
      await engineHost().call({
        op: "prepare_mc_fixed_controls",
        module_json: moduleJson,
      }),
    ),
  );
}

/** Explicit preparation; preserves the full network and records excluded islands. */
export function prepareMcEnergizedNetwork(
  input: string,
): Promise<McEnergizedPreparation>;
export function prepareMcEnergizedNetwork(
  input: BrowserMcInput,
): Promise<McRetainedEnergizedPreparation>;
export function prepareMcEnergizedNetwork(
  input: McModuleInput,
): Promise<McEnergizedPreparation | McRetainedEnergizedPreparation>;
export async function prepareMcEnergizedNetwork(
  input: McModuleInput,
): Promise<McEnergizedPreparation | McRetainedEnergizedPreparation> {
  if (typeof input !== "string") return input.prepareEnergized();
  assertEngineInputLength(input.length);
  return parseApiResult("energized",
    expectText(
      await engineHost().call({
        op: "prepare_mc_energized_network",
        module_json: input,
      }),
    ),
  );
}

/** Solve a stored PowerIO multiconductor module through the same PF engine. */
export async function solveMcModule(
  moduleJson: string,
  options: McPfOptions = {},
  signal?: AbortSignal,
): Promise<McPfResult> {
  assertEngineInputLength(moduleJson.length);
  signal?.throwIfAborted();
  const host = isolatedEngineHost();
  const abort = () =>
    host.cancel?.(new Error("Multiconductor calculation cancelled"));
  signal?.addEventListener("abort", abort, { once: true });
  try {
    const result = await host.call({
      op: "solve_mc_module",
      module_json: moduleJson,
      options: JSON.stringify(options),
    });
    signal?.throwIfAborted();
    return await parseApiResult("mc_result", expectText(result));
  } finally {
    signal?.removeEventListener("abort", abort);
    host.cancel?.(new Error("Multiconductor calculation finished"));
  }
}

/** Solve a supported multiconductor Study input and return a replayable
 * snapshot containing the typed input, PowerIO solution, and rich result. */
export async function solveMcStudy(
  moduleJson: string,
  studyId: string,
  studyTitle: string,
  options: McPfOptions = {},
  signal?: AbortSignal,
): Promise<McStudySnapshot> {
  assertEngineInputLength(moduleJson.length);
  signal?.throwIfAborted();
  const host = isolatedEngineHost();
  const abort = () =>
    host.cancel?.(new Error("Multiconductor calculation cancelled"));
  signal?.addEventListener("abort", abort, { once: true });
  try {
    const result = await host.call({
      op: "solve_mc_study",
      module_json: moduleJson,
      study_id: studyId,
      study_title: studyTitle,
      options: JSON.stringify(options),
    });
    signal?.throwIfAborted();
    return await parseApiResult("mc_study", expectText(result));
  } finally {
    signal?.removeEventListener("abort", abort);
    host.cancel?.(new Error("Multiconductor calculation finished"));
  }
}

/** Validate and canonicalize a saved multiconductor Study snapshot without
 * running the solver again. */
export async function replayMcStudy(
  snapshotJson: string,
): Promise<McStudySnapshot> {
  assertEngineInputLength(snapshotJson.length);
  return parseApiResult(
    "mc_study",
    expectText(
      await engineHost().call({
        op: "replay_mc_study",
        snapshot: snapshotJson,
      }),
    ),
  );
}

/** Update both saved modules with matching positions while retaining the solved values. */
export async function applyMcStudyGeo(
  snapshot: McStudySnapshot,
  layer: string,
): Promise<McStudySnapshot> {
  const text = JSON.stringify(snapshot);
  assertEngineInputLength(text.length);
  assertEngineInputLength(layer.length);
  return parseApiResult(
    "mc_study",
    expectText(
      await engineHost().call({
        op: "apply_mc_study_geo",
        snapshot: text,
        layer,
      }),
    ),
  );
}

export { errorCode, errorText, engineFailureContext, type EngineError, type EngineFailureContext } from "./errors.js";

/** True when the engine wasm module has failed to load in a way it can never
 * recover from in this browser. Nothing solves client side when this is true;
 * the caller decides whether a server fallback exists. Pass the thrown value
 * as `error` when it is at hand, so its type decides before the message text. */
export function isPermanentEngineFailure(
  message: string,
  error?: unknown,
): boolean {
  return isPermanentWasmLoadFailure(message, error);
}

/** One in-place network mutation for the Study handle: a demand delta in MW, or a
 * thermal rating delta in MW. The element key is the original numeric id or the
 * powerio row uid string (e.g. "buses:1"). */
type NetworkEdit =
  | { kind: "add_load"; bus: number | string; p_mw: number }
  | { kind: "adjust_branch_rating"; branch: number | string; delta_mw: number };

/** A safely representable all-digit key uses the numeric wire form. Larger IDs
 * remain strings so serde can parse the exact integer without JS rounding. */
function toElementKey(key: string): number | string {
  if (!/^\d+$/.test(key)) return key;
  const numeric = Number(key);
  return Number.isSafeInteger(numeric) ? numeric : key;
}

/** A `NetworkEdit[]` for the wasm Study, dropping zero deltas so an unchanged
 * element is never sent. */
function toEdits(
  deltas: DemandDeltas,
  rates: BranchRatingDeltas,
): NetworkEdit[] {
  const edits: NetworkEdit[] = Object.entries(deltas)
    .filter(([, mw]) => mw !== 0)
    .map(([bus, p_mw]) => ({ kind: "add_load", bus: toElementKey(bus), p_mw }));
  for (const [branch, delta_mw] of Object.entries(rates)) {
    if (delta_mw !== 0) {
      edits.push({
        kind: "adjust_branch_rating",
        branch: toElementKey(branch),
        delta_mw,
      });
    }
  }
  return edits;
}

/** The sensitivity selection target: a bus (the nodal-value/demand column at that bus) or a
 * branch (the nodal-value/rating column at that branch). Ids are the external element
 * ids; `BrowserStudy` translates them to the engine's dense indices. */
export type SensTarget = { bus: number } | { branch: number };

/** For an economic OPF, the browser can request the derivative of a bus price
 * with respect to active demand or a branch's thermal limit. The nonlinear AC
 * calculation uses its own WASI solver. */
const STUDY_CAPABILITY = {
  /** The watched operand: locational marginal price (active power). */
  operand: { Price: "Active" },
  /** The varied bus parameter: bus demand (active power). */
  parameter: { Demand: "Active" },
  /** The varied branch parameter: the thermal rating (serde unit variant). */
  ratingParameter: "LineLimit",
} as const;

/** Calculation names accepted by the browser engine. Power flow returns voltages
 * and flows; OPF calculations also return an objective and LMPs. */
export type Formulation = BrowserFormulation;

/** UI-facing formulation menu: tag, a short label, and a one-line description. The order
 * is the menu order; `dcopf` is first and is the default. */
export const FORMULATIONS: ReadonlyArray<{
  id: Formulation;
  label: string;
  hint: string;
  disabled?: boolean;
}> = [
  { id: "dcopf", label: "DC OPF", hint: "DC optimal power flow (the default)" },
  { id: "acpf", label: "AC power flow", hint: "Balanced AC power flow" },
  {
    id: "socwr",
    label: "Relaxed AC OPF",
    hint: "Second-order-cone relaxation of AC OPF",
  },
  {
    id: "acopf",
    label: "AC OPF",
    hint: "full nonlinear AC optimal power flow",
    disabled: true,
  },
];

/** What decides which calculations a case can run. Leave out what does not apply. */
export interface CalculationContext {
  /** The one calculation the case file declares, when it declares one. */
  declared?: Formulation | null;
  /** A demand or a rating is edited. */
  edited?: boolean;
  /** A line rating is edited. */
  ratingsEdited?: boolean;
  /** The optional AC OPF solver can run here. */
  acOpf?: boolean;
}

/** Whether a case can run calculation `id`: the one rule behind every
 * calculation menu. A case file that declares a calculation runs only that
 * one; AC power flow has no line limits, so it cannot solve edited ratings;
 * AC OPF needs its optional nonlinear solver. */
export function calculationAvailable(
  id: Formulation,
  context: CalculationContext = {},
): boolean {
  if (context.declared && context.declared !== id) return false;
  if (id === "acpf" && context.ratingsEdited) return false;
  if (id === "acopf") return !!context.acOpf;
  return FORMULATIONS.some((entry) => entry.id === id && !entry.disabled);
}

/** DC OPF is the default calculation. */
export const DEFAULT_FORMULATION: Formulation = "dcopf";

/** The `Operand[]` JSON `Study.preview` watches (the active nodal value column). */
const PREVIEW_OPERANDS_JSON = JSON.stringify([STUDY_CAPABILITY.operand]);

/** The first-order response to 1 MW more demand at `bus`, in MW per MW.
 * Empty lists and no bounds mean the operating point does not support an
 * estimate. Use only steps strictly inside the interval, relative to the
 * committed demand. The edited demand must also be nonnegative. */
export interface DemandResponse {
  bus: number;
  flows: { branch: number; value: number }[];
  dispatch: { gen: number; value: number }[];
  minimumStepMw?: number;
  maximumStepMw?: number;
}

type PreviewColumn = StudyPreview["operands"][number];
interface StudyDemandSensitivity {
  bus: number;
  prices: PreviewColumn;
  response?: {
    flows: PreviewColumn;
    dispatch: PreviewColumn;
    minimum_step_mw: number;
    maximum_step_mw: number;
  } | null;
}

interface PendingRead<T> {
  key?: number | string;
  result?: Promise<T>;
}

interface CommittedPoint {
  edits: string;
  demand?: PendingRead<StudyDemandSensitivity | null>;
  preview?: PendingRead<StudyPreview>;
}

// The same absolute edits can arrive in a different order. Compare a
// snapshot of what went over the wire, including both ratings and demand.
function editKey(edits: NetworkEdit[]): string {
  return edits.map((edit) => JSON.stringify(edit)).sort().join("\n");
}

function solutionAxes(sol: StudySolveResponse) {
  // A feasibility solve can return flows without economic prices.
  const prices = sol.objective_kind === "feasibility" ? [] : sol.lmp ?? [];
  return {
    buses: new Map(prices.map((p, i) => [p.bus, i])),
    branches: new Map((prices.length ? sol.flows ?? [] : []).map((f, i) => [f.branch, i])),
    generators: new Map((sol.dispatch ?? []).map((g, i) => [g.gen, i])),
  };
}

function matchesAxis(
  column: PreviewColumn,
  element: "Bus" | "Branch" | "Generator",
  axis: Map<number, number>,
): boolean {
  return (
    (element !== "Bus" || ("Price" in column.operand && column.operand.Price === "Active")) &&
    column.values.length === axis.size &&
    column.values.every((row, i) => {
      const id = row.element[element];
      return id !== undefined && row.index === i && axis.get(id) === i;
    })
  );
}

function priceValues(column: PreviewColumn) {
  return column.values
    .filter((v) => v.element.Bus !== undefined)
    .map((v) => ({ bus: v.element.Bus!, value: v.value }));
}

/** A commit takes at most one price column. Its index is the zero-based
 * position of the bus or branch in the solver, not the equipment ID. */
function sensitivitiesJson(
  target: { kind: "bus" | "branch"; index: number } | null,
): string {
  if (target === null) return "[]";
  return JSON.stringify([
    {
      operand: STUDY_CAPABILITY.operand,
      parameter:
        target.kind === "bus"
          ? STUDY_CAPABILITY.parameter
          : STUDY_CAPABILITY.ratingParameter,
      indices: [target.index],
    },
  ]);
}

/** The SolveResponse JSON the Study returns from commit/solution. A superset of
 * formulations; DC fills objective/lmp/flows/dispatch/iterations. */
interface StudySolveResponse {
  initialization?: AcPfInitialization;
  formulation: string;
  status: string;
  objective: number | null;
  objective_kind?: ObjectiveKind;
  iterations?: SolveIteration[];
  lmp?: { bus: number; value: number }[];
  vm?: { bus: number; value: number }[];
  va?: { bus: number; value: number }[];
  w?: { bus: number; value: number }[];
  flows?: BranchFlow[];
  dispatch?: SolveResponse["dispatch"];
  diagnostics?: SolveDiagnostic[];
}

/** The Preview JSON the Study returns: first-order operand changes plus the
 * predicted objective change, with no re-solve. */
interface StudyPreview {
  operands: {
    operand: Operand;
    values: {
      element: { Bus?: number; Branch?: number; Generator?: number };
      index: number;
      value: number;
    }[];
    units: string;
  }[];
  objective_delta: number | null;
  local_only: boolean;
}

/** One `SensitivityMatrix` from the engine: `values[r][c] = d(rows[r])/d(cols[c])`,
 * with row/column metadata naming the source element (`element` is an externally
 * tagged `ElementId`, e.g. `{ Bus: id }` / `{ Branch: id }`). */
type SensitivityMatrixJson = SensitivityMatrix;

/** The `{ solution, iterations, sensitivities }` JSON the Study's `commit` returns:
 * the committed `SolveResponse`, its convergence trace, and the watched ∂operand/∂param
 * columns — so the selected nodal value column comes back in the same solve. */
interface StudyCommitOutput {
  solution: StudySolveResponse;
  iterations: SolveIteration[] | null;
  sensitivities: SensitivityMatrixJson[];
}

/** Read the first price column by bus ID. Its source is a bus demand (d)
 * or a branch rating (fmax). Return null for an absent or incomplete column. */
export function sensitivityColumn(
  caseId: string,
  matrices: SensitivityMatrixJson[],
): SensitivityColumn | null {
  const m = matrices[0];
  const el = m?.cols[0]?.element;
  if (!m || !el || !m.rows.length || m.values.length !== m.rows.length) return null;
  const values = [];
  for (const [i, row] of m.rows.entries()) {
    const value = m.values[i]?.[0];
    if (!("Bus" in row.element) || !Number.isFinite(value)) return null;
    values.push({ bus: row.element.Bus, value });
  }
  const shared = { case: caseId, operand: "price", units: m.units, values };
  if ("Bus" in el) {
    return { ...shared, parameter: "d", bus: el.Bus };
  }
  if ("Branch" in el) {
    return { ...shared, parameter: "fmax", branch: el.Branch };
  }
  return null;
}

export interface SolutionResponseProjection {
  branch_susceptance_formula?: DcFormula | null;
  formulation?: string;
  status?: string;
  initialization?: AcPfInitialization | null;
  objective?: number | null;
  objective_kind?: ObjectiveKind | null;
  lmp?: { bus: number; value: number }[] | null;
  vm?: { bus: number; value: number }[] | null;
  va?: { bus: number; value: number }[] | null;
  w?: { bus: number; value: number }[] | null;
  flows?: BranchFlow[] | null;
  dispatch?: import("./generated/study-types.js").GenDispatch[] | null;
  q_limits?: SolveResponse["q_limits"] | null;
  diagnostics?: SolveDiagnostic[] | null;
  constraints?: Solution["constraints"] | null;
  branch_constraints?: Solution["branch_constraints"] | null;
  limit_violations?: Solution["limit_violations"] | null;
  violation_cost?: number | null;
  solver_log?: string | null;
  pounce_options?: Record<string, string> | null;
}

/** Project the formulation-agnostic wire response onto the compact map result. */
export function solveResponseToSolution(
  out: SolutionResponseProjection,
): Solution {
  return {
    branch_susceptance_formula: out.branch_susceptance_formula ?? undefined,
    ...(out.formulation !== undefined ? { formulation: out.formulation } : {}),
    ...(out.status !== undefined ? { status: out.status } : {}),
    objective: out.objective ?? null,
    ...(out.objective_kind != null
      ? { objective_kind: out.objective_kind }
      : {}),
    // Keep serialized compact results equal across direct struct responses
    // and commit envelopes, whose nested JSON keys arrive in sorted order.
    ...(out.initialization
      ? {
          initialization: {
            requested: out.initialization.requested,
            used: out.initialization.used,
            attempts: out.initialization.attempts,
            ...(out.initialization.restart == null
              ? {}
              : { restart: out.initialization.restart }),
          },
        }
      : {}),
    prices: (out.lmp ?? []).map((e) => ({ bus: e.bus, value: e.value })),
    vm: out.vm ?? undefined,
    va: out.va ?? [],
    w: out.w ?? [],
    flows: (out.flows ?? []).map((f) => ({
      branch: f.branch,
      mw: f.pf,
      loading: f.loading,
      ...(f.uid !== undefined ? { uid: f.uid } : {}),
      ...(f.loading_info !== undefined ? { loading_info: f.loading_info } : {}),
      ...(f.qf !== undefined ? { qf: f.qf } : {}),
      ...(f.pt !== undefined ? { pt: f.pt } : {}),
      ...(f.qt !== undefined ? { qt: f.qt } : {}),
    })),
    dispatch: (out.dispatch ?? []).map((d) => ({
      gen: d.gen,
      bus: d.bus ?? undefined,
      mw: d.pg,
      ...(d.qg != null ? { mvar: d.qg } : {}),
    })),
    ...(out.limit_violations != null ? { limit_violations: out.limit_violations } : {}),
    ...(out.violation_cost != null ? { violation_cost: out.violation_cost } : {}),
    ...(out.solver_log != null ? { solver_log: out.solver_log } : {}),
    ...(out.pounce_options != null ? { pounce_options: out.pounce_options } : {}),
    ...(out.q_limits != null ? { q_limits: out.q_limits } : {}),
    ...(out.diagnostics?.length ? { diagnostics: out.diagnostics } : {}),
    ...(out.constraints != null ? { constraints: out.constraints } : {}),
    ...(out.branch_constraints != null
      ? { branch_constraints: out.branch_constraints }
      : {}),
  };
}

/** Export demand and rating edits. Accepted settings replace the calculation
 * record in a PowerIO module. For a DC OPF solution, pass empty edits and omit
 * settings to export its embedded network unchanged. */
export async function exportNetworkCase(
  moduleJson: string,
  edits: import("./generated/api-types.js").Edits,
  format: string,
  settings?: import("./settings.js").ResolvedSettings,
): Promise<ExportedCase> {
  assertEngineInputLength(moduleJson.length);
  return parseApiResult("exported_case", await engineHost().call({
    op: "export_network_case", module_json: moduleJson, edits: JSON.stringify(edits), format,
    ...(settings && { settings: JSON.stringify({
      calculation: settings.calculation, overrides: settings.effective,
    }) }),
  }));
}

export interface ScenarioMetrics {
  solver_termination?: "Solved" | "AlmostSolved";
  generation_cost_per_hour: number | null;
  lmp_stddev: number | null;
  lmp_mean: number | null;
  lmp_min: number | null;
  lmp_max: number | null;
  bus_count: number;
  price_count: number;
  fully_served: boolean;
  max_loading: number | null;
  min_voltage: number | null;
}

/** A retained network and its current operating point. Edits are absolute
 * changes from the original network. A commit solves at those inputs, while
 * a preview estimates changes from the last committed solution. */
export class BrowserStudy {
  #host: EngineHost;
  /** The caller-allocated handle naming the wasm Study on the host. */
  #handle: number;
  #formulation: Formulation;
  #planningHost: () => EngineHost;
  /** External equipment IDs in the solver's sensitivity column order. */
  #priceAxes: ReturnType<typeof solutionAxes> | null = null;
  // The constructor has already solved the unedited case. No response is
  // current while a replacement is pending or after one fails.
  #point: CommittedPoint | null = { edits: "" };
  #revision = 0;

  constructor(
    host: EngineHost,
    handle: number,
    formulation: Formulation = DEFAULT_FORMULATION,
    planningHost: () => EngineHost = isolatedEngineHost,
    private ownedHost = false,
  ) {
    this.#host = host;
    this.#handle = handle;
    this.#formulation = formulation;
    this.#planningHost = planningHost;
  }

  /** The formulation this Study was built for. */
  get formulation(): Formulation {
    return this.#formulation;
  }

  async #readText(op:
    | "study_solution"
    | "study_ac_pf_q_limits"
    | "study_save_module"
    | "study_save_instance_module"
    | "study_save_solution_module"
  ) {
    return expectText(await this.#host.call({ op, study: this.#handle }));
  }

  async #solution(): Promise<StudySolveResponse> {
    return parseApiResult("solve", await this.#readText("study_solution"));
  }

  // Index the displayed result once so selection needs no second transfer.
  #indexSolution(solution: StudySolveResponse) {
    if (this.#formulation === "dcopf") this.#priceAxes ??= solutionAxes(solution);
  }

  #cancelOwnedHost(reason: Error) {
    if (this.ownedHost && this.#host.cancel?.(reason)) {
      this.ownedHost = false;
      this.#revision++;
      this.#point = null;
    }
  }

  async #replaceEdits(
    deltas: DemandDeltas,
    rates: BranchRatingDeltas,
    target: SensTarget | null,
    signal?: AbortSignal,
  ): Promise<StudyCommitOutput> {
    signal?.throwIfAborted();
    const edits = toEdits(deltas, rates);
    const atBase = this.#point?.edits === "";
    const revision = ++this.#revision;
    this.#point = null;
    const checkCurrent = () => {
      signal?.throwIfAborted();
      if (revision !== this.#revision)
        throw new DOMException("Study solve superseded", "AbortError");
    };
    const sense = await this.#senseTarget(target);
    checkCurrent();
    // Without edits or a requested column, reuse the original base solve.
    if (atBase && edits.length === 0 && sense === null) {
      const solution = await this.#solution();
      checkCurrent();
      this.#point = { edits: "" };
      this.#indexSolution(solution);
      return {
        solution,
        iterations: solution.iterations ?? [],
        sensitivities: [],
      };
    }
    const cancel = () => {
      // Terminating a shared worker would invalidate every study it owns.
      // An old signal must also leave a newer replacement alone.
      if (revision === this.#revision)
        this.#cancelOwnedHost(new DOMException("solve cancelled", "AbortError"));
    };
    signal?.addEventListener("abort", cancel, { once: true });
    try {
      const result = await this.#host.call({
        op: "study_replace_edits",
        study: this.#handle,
        edits: JSON.stringify(edits),
        sensitivities: sensitivitiesJson(sense),
      });
      const out = await parseApiResult<StudyCommitOutput>("commit", expectText(result));
      checkCurrent();
      this.#point = { edits: editKey(edits) };
      this.#indexSolution(out.solution);
      return out;
    } catch (error) {
      signal?.throwIfAborted();
      throw error;
    } finally {
      signal?.removeEventListener("abort", cancel);
    }
  }

  /** Translate a selection to the dense order of the committed solution. */
  async #senseTarget(
    target: SensTarget | null,
  ): Promise<{ kind: "bus" | "branch"; index: number } | null> {
    if (target === null || this.#formulation === "acpf") return null;
    this.#priceAxes ??= solutionAxes(await this.#solution());
    if ("bus" in target) {
      const index = this.#priceAxes.buses.get(target.bus);
      return index === undefined ? null : { kind: "bus", index };
    }
    const index = this.#priceAxes.branches.get(target.branch);
    return index === undefined ? null : { kind: "branch", index };
  }

  /** Replace demand and rating edits and solve. A bus or branch target
   * requests its price sensitivity in the same solve. */
  async commit(
    caseId: string,
    deltas: DemandDeltas,
    rates: BranchRatingDeltas,
    target: SensTarget | null,
    signal?: AbortSignal,
  ): Promise<{
    solution: Solution;
    iterations: SolveIteration[];
    sensitivity: SensitivityColumn | null;
  }> {
    const out = await this.#replaceEdits(deltas, rates, target, signal);
    return {
      solution: solveResponseToSolution(out.solution),
      iterations: out.iterations ?? [],
      sensitivity:
        target === null ? null : sensitivityColumn(caseId, out.sensitivities),
    };
  }

  /** Solve against the retained base; neither successful nor failed trials mutate it. */
  async scenarioMetrics(demand: DemandDeltas, ratings: BranchRatingDeltas, signal?: AbortSignal): Promise<ScenarioMetrics> {
    signal?.throwIfAborted();
    const started = performance.now();
    const revision = this.#revision;
    const stop = () => {
      if (revision === this.#revision)
        this.#cancelOwnedHost(interruption(signal, "study_scenario", started, "Comparison cancelled"));
    };
    signal?.addEventListener("abort", stop, {once: true});
    try {
      const value = await this.#host.call({op: "study_scenario", study: this.#handle, edits: JSON.stringify(toEdits(demand, ratings))});
      signal?.throwIfAborted();
      try {
        return await parseApiResult<ScenarioMetrics>("scenario_metrics", value);
      } catch (cause) {
        throw failureError(cause, {kind:this.#host.kind === "worker" ? "worker" : "engine", operation:"study_scenario", stage:"validate", evidence:workerEvidence(cause, started)});
      }
    } finally {
      signal?.removeEventListener("abort", stop);
    }
  }

  /** Share the last read of each kind, including requests in flight. */
  async #read<T>(
    point: CommittedPoint,
    entry: PendingRead<T>,
    key: number | string,
    request: () => Promise<T>,
  ): Promise<T | null> {
    if (!entry.result || entry.key !== key) {
      entry.key = key;
      entry.result = request();
    }
    const pending = entry.result;
    try {
      const value = await pending;
      return this.#point === point ? value : null;
    } catch (error) {
      if (entry.result === pending) entry.result = undefined;
      if (this.#point !== point) return null;
      throw error;
    }
  }

  #pricePreview(point: CommittedPoint, target: NetworkEdit[]) {
    const edits = JSON.stringify(target);
    return this.#read(point, point.preview ??= {}, edits, async () =>
      parseApiResult<StudyPreview>("preview", await this.#host.call({
        op: "study_preview",
        study: this.#handle,
        edits,
        operands: PREVIEW_OPERANDS_JSON,
      })),
    );
  }

  #demandColumn(point: CommittedPoint, bus: number) {
    return this.#read(point, point.demand ??= {}, bus, async () => {
      if (!(await this.#senseTarget({ bus })) || point !== this.#point) return null;
      const out = await parseApiResult<StudyDemandSensitivity | null>(
        "demand_sensitivity",
        await this.#host.call({
          op: "study_demand_sensitivity",
          study: this.#handle,
          bus,
        }),
      );
      const axes = this.#priceAxes;
      if (
        !out || out.bus !== bus || !axes ||
        !matchesAxis(out.prices, "Bus", axes.buses)
      ) return null;
      const r = out.response;
      if (r && (
        r.minimum_step_mw >= 0 ||
        r.maximum_step_mw <= 0 ||
        !("Flow" in r.flows.operand) ||
        r.flows.operand.Flow.power !== "Active" ||
        r.flows.operand.Flow.end !== "From" ||
        !("Dispatch" in r.dispatch.operand) ||
        r.dispatch.operand.Dispatch !== "Active" ||
        !matchesAxis(r.flows, "Branch", axes.branches) ||
        !matchesAxis(r.dispatch, "Generator", axes.generators)
      )) return null;
      return out;
    });
  }

  /** Price sensitivity to demand or rating reuses the current DC OPF solve.
   * Other requests commit the supplied edits. Check `demandResponse` for a
   * valid demand interval before using the derivative to estimate prices. */
  async sensitivity(
    caseId: string,
    deltas: DemandDeltas,
    rates: BranchRatingDeltas,
    target: SensTarget,
  ): Promise<SensitivityColumn | null> {
    if (this.#formulation === "acpf") return null;
    if (this.#formulation === "dcopf") {
      const point = this.#point;
      if (!point) return null;
      if (point.edits === editKey(toEdits(deltas, rates))) {
        if ("branch" in target) {
          // Restore the denominator of the one-unit rating preview.
          const { branch } = target;
          const next = toEdits(deltas, {
            ...rates,
            [branch]: (rates[branch] ?? 0) + 1,
          });
          if (!(await this.#senseTarget({ branch })) || point !== this.#point) return null;
          let price;
          try {
            price = (await this.#pricePreview(point, next))?.operands[0];
          } catch (error) {
            // Three-winding transformer legs can appear in the solution
            // without a corresponding branch in the source network.
            if (errorCode(error) === "unknown_element") return null;
            throw error;
          }
          if (
            !price || point !== this.#point || !this.#priceAxes ||
            !matchesAxis(price, "Bus", this.#priceAxes.buses)
          ) return null;
          return {
            case: caseId,
            operand: "price",
            parameter: "fmax",
            branch,
            units: `(${price.units})/MVA`,
            values: priceValues(price),
          };
        }
        const col = await this.#demandColumn(point, target.bus);
        if (!col || point !== this.#point) return null;
        return {
          case: caseId,
          operand: "price",
          parameter: "d",
          bus: col.bus,
          units: col.prices.units,
          values: priceValues(col.prices),
        };
      }
    }
    const out = await this.#replaceEdits(deltas, rates, target);
    return sensitivityColumn(caseId, out.sensitivities);
  }

  /** Estimate nodal price and objective changes without committing the edits. */
  async preview(
    deltas: DemandDeltas,
    rates: BranchRatingDeltas = {},
  ): Promise<{
    prices: { bus: number; value: number }[];
    objectiveDelta: number | null;
    units: string | null;
  }> {
    const point = this.#point;
    const out = point && this.#formulation !== "acpf"
      ? await this.#pricePreview(point, toEdits(deltas, rates))
      : null;
    if (!out || point !== this.#point) return { prices: [], objectiveDelta: null, units: null };
    return {
      prices: out.operands[0] ? priceValues(out.operands[0]) : [],
      objectiveDelta: out.objective_delta,
      units: out.operands[0]?.units ?? null,
    };
  }

  /** Signed active flow at the from terminal and generator dispatch per
   * MW of added demand. The absolute edits must match the current DC OPF
   * point. Returns empty lists for a stale or unsupported estimate, including
   * ambiguous dispatch and changes of binding constraints. */
  async demandResponse(
    deltas: DemandDeltas,
    rates: BranchRatingDeltas,
    bus: number,
  ): Promise<DemandResponse> {
    const empty = { bus, flows: [], dispatch: [] };
    const point = this.#point;
    if (this.#formulation !== "dcopf" || !point ||
        point.edits !== editKey(toEdits(deltas, rates))) return empty;
    const response = (await this.#demandColumn(point, bus))?.response;
    if (!response || point !== this.#point) return empty;
    return {
      bus,
      minimumStepMw: response.minimum_step_mw,
      maximumStepMw: response.maximum_step_mw,
      flows: response.flows.values.map((v) => ({ branch: v.element.Branch!, value: v.value })),
      dispatch: response.dispatch.values.map((v) => ({ gen: v.element.Generator!, value: v.value })),
    };
  }

  /** Read the full solution, including formulation-specific quantities. */
  async currentView(): Promise<import("./generated/study-types.js").SolveResponse> {
    return parseApiResult("solve", await this.#readText("study_solution"));
  }

  async currentSolution(): Promise<Solution> {
    const solution = await this.#solution();
    this.#indexSolution(solution);
    return solveResponseToSolution(solution);
  }

  /** PV buses at reactive limits in the last AC power flow. */
  async acPfQLimits(): Promise<import("./generated/api-types.js").AcPfQLimit[]> {
    return parseApiResult("ac_pf_q_limits", await this.#readText("study_ac_pf_q_limits"));
  }

  /** Save the committed network in PowerIO IR. */
  saveModule(): Promise<string> {
    return this.#readText("study_save_module");
  }

  /** Include the objective and constraints in a PowerIO problem instance. */
  saveInstanceModule(): Promise<string> {
    return this.#readText("study_save_instance_module");
  }

  /** Save the committed DC OPF solution and the instance that produced it. */
  async saveSolutionModule(): Promise<string> {
    const point = this.#point;
    if (!point) throw new Error("Solve the case before saving a solution");
    const result = await this.#readText("study_save_solution_module");
    if (point !== this.#point)
      throw new Error("The operating point changed while saving the solution");
    return result;
  }

  /** Write the current materialized case to one PowerIO target format. */
  async export(format: string): Promise<ExportedCase> {
    return parseApiResult("exported_case",
      expectText(
        await this.#host.call({
          op: "study_export",
          study: this.#handle,
          format,
        }),
      ),
    );
  }

  /** Plan from live-case inputs and replacement edits on a disposable worker.
   * The accepted formulation settings and current operating point stay together. */
  static async planCapacity(
    moduleJson: string,
    deltas: DemandDeltas,
    rates: BranchRatingDeltas,
    settings: import("./settings.js").SettingsRequest,
    spec: CapacityPlanSpecJson,
    signal: AbortSignal,
  ): Promise<CapacityPlanOutcomeJson> {
    const study = await createStudy(moduleJson, "dcopf", { isolated: true, settings, signal });
    try {
      if (Object.keys(deltas).length || Object.keys(rates).length)
        await study.#replaceEdits(deltas, rates, null, signal);
      return await study.#planInPlace(spec, signal);
    } finally {
      study.free();
    }
  }

  /** Run a bounded differentiable planning search over the committed
   * operating point. Read only: the committed case, edits, and revision are
   * untouched; the returned outcome carries the unapplied proposal and the
   * search trace (gradient, per step prediction, exact result, first
   * order error, accept or reject reason). Rejects on a non-DC formulation
   * or an unknown element key. Worker hosts stop the solve on cancellation;
   * the synchronous fallback finishes the wasm call but rejects its result. */
  async plan(
    spec: CapacityPlanSpecJson,
    signal?: AbortSignal,
  ): Promise<CapacityPlanOutcomeJson> {
    signal?.throwIfAborted();
    const moduleJson = await this.saveModule();
    signal?.throwIfAborted();
    const planningStudy = await createStudyOnHost(
      moduleJson,
      this.#formulation,
      this.#planningHost(),
      signal,
      undefined,
      true,
    );
    try {
      return await planningStudy.#planInPlace(spec, signal);
    } finally {
      planningStudy.free();
    }
  }

  /** Run planning on this disposable Study. Public callers go through
   * `plan`, which first clones the committed PowerIO module onto an isolated
   * host so cancellation cannot invalidate the interactive Study. */
  async #planInPlace(
    spec: CapacityPlanSpecJson,
    signal?: AbortSignal,
  ): Promise<CapacityPlanOutcomeJson> {
    signal?.throwIfAborted();
    const cancel = () => {
      this.#cancelOwnedHost(new DOMException("planning cancelled", "AbortError"));
    };
    signal?.addEventListener("abort", cancel, { once: true });
    try {
      const result = await this.#host.call({
        op: "study_plan",
        study: this.#handle,
        spec: JSON.stringify(spec),
      });
      signal?.throwIfAborted();
      return await parseApiResult("plan", expectText(result));
    } catch (error) {
      signal?.throwIfAborted();
      throw error;
    } finally {
      signal?.removeEventListener("abort", cancel);
    }
  }

  /** Apply a parsed geographic layer (the canonical `.geo.json` from
   * `parseGeo` or `applyLayout`) onto this study's base network, so the next
   * `saveModule` or export carries the coordinates on screen. Locations are
   * metadata the model never reads; nothing re-solves. */
  async applyGeoLayer(layer: string): Promise<GeoApplyReport> {
    return parseApiResult("geo_report",
      expectText(
        await this.#host.call({
          op: "study_apply_geo",
          study: this.#handle,
          layer,
        }),
      ),
    );
  }

  /** Release the wasm Study; call when discarding it (e.g. the case's
   * module input changed, or the case was removed). Fire and forget: the
   * handle is invalid from this call on. */
  free() {
    this.#revision++;
    this.#point = null;
    void this.#host
      .call({ op: "study_free", study: this.#handle })
      .catch(() => {})
      .finally(() => {
        this.#cancelOwnedHost(new Error("Study released"));
      });
  }
}

/** Construct a Study from a retained PowerIO module for `formulation`, parsing its
 * problem instance and solving the base case once. `formulation` is a browser Study tag
 * (`dcopf`/`acpf`/`socwr`, defaulting to DC OPF). Experimental `acopf` is deliberately
 * served by `solveAcOpfModule` in a separate WASI worker, not this retained Study.
 * Throws if the engine module can't load (or the formulation is unknown/not built); the
 * caller must catch and fall back (see `isPermanentEngineFailure`). */
let studySeq = 0;

export async function createStudy(
  moduleInput: BalancedModuleInput,
  formulation: Formulation = DEFAULT_FORMULATION,
  options: {
    isolated?: boolean;
    signal?: AbortSignal;
    branch_susceptance_formula?: DcFormula;
    settings?: import("./settings.js").SettingsRequest;
  } = {},
): Promise<BrowserStudy> {
  if (options.settings && options.settings.calculation !== formulation)
    throw new Error("Settings calculation must match the Study formulation");
  let settings = options.settings;
  if (options.branch_susceptance_formula !== undefined) {
    const explicit = settings?.overrides?.branch_susceptance_formula;
    if (explicit != null && explicit !== options.branch_susceptance_formula)
      throw new Error(
        "Conflicting DC conventions in Study options and settings",
      );
    settings = {
      ...settings,
      calculation: formulation,
      overrides: {
        ...settings?.overrides,
        branch_susceptance_formula: options.branch_susceptance_formula,
      },
    };
  }
  options.signal?.throwIfAborted();
  if (moduleInput instanceof BrowserBalancedInput && options.isolated) {
    moduleInput = await moduleInput.moduleJson();
    options.signal?.throwIfAborted();
  }
  const host =
    moduleInput instanceof BrowserBalancedInput
      ? moduleInput.host
      : options.isolated
        ? isolatedEngineHost()
        : engineHost();
  return createStudyOnHost(
    moduleInput,
    formulation,
    host,
    options.signal,
    settings,
    !!options.isolated,
  );
}

async function createStudyOnHost(
  moduleInput: BalancedModuleInput,
  formulation: Formulation,
  host: EngineHost,
  signal?: AbortSignal,
  settings?: import("./settings.js").SettingsRequest,
  ownedHost = false,
): Promise<BrowserStudy> {
  // Handles are allocated here, not by the host, so a pending build replayed
  // onto the fallback host keeps naming the same study.
  const handle = ++studySeq;
  signal?.throwIfAborted();
  const cancel = () => {
    if (ownedHost)
      host.cancel?.(new DOMException("study creation cancelled", "AbortError"));
  };
  signal?.addEventListener("abort", cancel, { once: true });
  try {
    const base = {
      ...(settings ? { settings: JSON.stringify(settings) } : {}),
      study: handle,
      formulation,
    };
    await host.call(
      moduleInput instanceof BrowserBalancedInput
        ? { op: "study_from_input", ...base, input: moduleInput.handle }
        : { op: "study_new", ...base, module_json: moduleInput },
    );
    signal?.throwIfAborted();
  } catch (error) {
    // A late cancellation on the direct fallback can leave an allocated handle;
    // an isolated worker that rejects construction otherwise has no owner to free it.
    void host.call({ op: "study_free", study: handle }).catch(() => {});
    if (ownedHost && !signal?.aborted)
      host.cancel?.(
        error instanceof Error ? error : new Error("Study creation failed"),
      );
    signal?.throwIfAborted();
    throw error;
  } finally {
    signal?.removeEventListener("abort", cancel);
  }
  return new BrowserStudy(host, handle, formulation, undefined, ownedHost);
}

// ---- Synthetic grid generation --------------------------------------------

export type {
  DistributionDemand,
  DistributionProgress,
  DistributionReport,
  DistributionRequest,
  GenerationReport,
  StepOutcome,
  SynthRequest,
  SynthStage,
  SynthErrorPayload,
};

/** One `advance()`: the stage that ran, the next one, progress, warnings,
 * and whether the preview changed. */
export type SynthAdvance = StepOutcome;

/** A synthetic generation preview, ready for binary map attributes: bus
 * `[lon, lat]` pairs, kinds (0 load, 1 substation, 2 generator, 3 converter)
 * and kV in bus order (bus id = index + 1); concatenated branch route points,
 * the point index where each route starts (one entry more than there are
 * branches, the path layer's binary layout), and branch kV. */
export interface SynthPreview {
  busPositions: Float64Array;
  busKinds: Uint8Array;
  busKv: Float32Array;
  branchPositions: Float64Array;
  branchStartIndices: Uint32Array;
  branchKv: Float32Array;
}

/** Summary of a loaded places table. */
export interface SynthPlacesInfo {
  count: number;
  sha256: string;
}

/** A refusal from the generator, with the code a caller switches on:
 * `invalid_request`, `region`, `places`, `osm`, `osm_insufficient` (an
 * Overpass document too thin to build from, with its bus and branch counts),
 * `build`, `engine`, `state`, `cancelled`. */
export class SynthEngineError extends Error {
  readonly code: string;
  readonly buses?: number;
  readonly branches?: number;

  constructor(payload: SynthErrorPayload) {
    super(payload.message);
    this.name = "SynthEngineError";
    this.code = payload.code;
    if (payload.buses != null) this.buses = payload.buses;
    if (payload.branches != null) this.branches = payload.branches;
  }
}

/** The engine reports generator refusals as their JSON payload. */
function synthError(error: unknown): unknown {
  const message = error instanceof Error ? error.message : String(error);
  try {
    const payload = JSON.parse(message) as Partial<SynthErrorPayload>;
    if (
      typeof payload?.code === "string" &&
      typeof payload.message === "string"
    ) {
      return new SynthEngineError(payload as SynthErrorPayload);
    }
  } catch {
    // Not a generator payload: a host or transport failure.
  }
  return error;
}

async function callSynth(
  host: EngineHost,
  req: EngineRequest,
): Promise<EngineValue> {
  try {
    return await host.call(req);
  } catch (error) {
    throw synthError(error);
  }
}

/** URL of the places table shipped beside this module (GeoNames cities5000
 * populated places, CC BY 4.0). Resolved on use, like the wasm asset. */
export function syntheticPlacesUrl(): string {
  return new URL("./data/populated_places.json", import.meta.url).href;
}

let placesBytes: Promise<Uint8Array> | null = null;

/** Fetch the shipped places table, once per page. */
export function fetchSyntheticPlaces(): Promise<Uint8Array> {
  placesBytes ??= fetch(syntheticPlacesUrl())
    .then(async (response) => {
      if (!response.ok)
        throw new Error(`places table: HTTP ${response.status}`);
      return new Uint8Array(await response.arrayBuffer());
    })
    .catch((error) => {
      // A failed fetch must not disable generation for the whole session.
      placesBytes = null;
      throw error;
    });
  return placesBytes;
}

/** Hosts holding a places table, with the thread kind they loaded it on (a
 * worker that fell back to the page needs it loaded again there). */
const placesLoaded = new WeakMap<EngineHost, EngineHost["kind"]>();

async function loadPlacesOn(
  host: EngineHost,
  bytes: Uint8Array,
): Promise<SynthPlacesInfo> {
  assertEngineInputBytes(bytes);
  const info = await parseApiResult<SynthPlacesInfo>("synth_places",
    expectText(await callSynth(host, { op: "synth_load_places", bytes })),
  );
  placesLoaded.set(host, host.kind);
  return info;
}

/** Load a places table onto the synthetic generation host. Sessions load the
 * shipped table on their own; call this to warm the host up or to use
 * another table of `{n, lo, la, p, c}` rows. */
export async function loadSyntheticPlaces(
  bytes: Uint8Array,
): Promise<SynthPlacesInfo> {
  return loadPlacesOn(synthEngineHost(), bytes);
}

/** The Overpass QL queries for a request's region, one per bounding box (two
 * when it crosses the antimeridian). The caller fetches them and passes the
 * documents as the `osm` option. */
export async function syntheticOverpassQueries(
  request: SynthRequest,
): Promise<string[]> {
  const text = JSON.stringify(request);
  assertEngineInputLength(text.length);
  return parseApiResult<string[]>("synth_queries",
    expectText(
      await callSynth(synthEngineHost(), {
        op: "synth_overpass_queries",
        request: text,
      }),
    ),
  );
}

function expectSynthPreview(value: EngineValue): SynthPreview {
  if (
    value === null ||
    typeof value !== "object" ||
    value instanceof Float64Array ||
    value instanceof Uint8Array ||
    value.kind !== "synth_preview"
  ) {
    throw new Error("engine returned no synthetic preview");
  }
  if (!(value.busPositions instanceof Float64Array) ||
      !(value.busKinds instanceof Uint8Array) || !(value.busKv instanceof Float32Array) ||
      !(value.branchPositions instanceof Float64Array) ||
      !(value.branchStartIndices instanceof Uint32Array) || !(value.branchKv instanceof Float32Array) ||
      value.busPositions.length !== value.busKinds.length * 2 ||
      value.busKv.length !== value.busKinds.length || value.branchPositions.length % 2 !== 0 ||
      value.branchStartIndices.length !== value.branchKv.length + 1 ||
      value.branchStartIndices[0] !== 0 ||
      value.branchStartIndices[value.branchStartIndices.length - 1] !== value.branchPositions.length / 2)
    throw new Error("Engine synthetic preview buffers do not match");
  for (let i = 1; i < value.branchStartIndices.length; i++)
    if (value.branchStartIndices[i] < value.branchStartIndices[i - 1])
      throw new Error("Engine synthetic preview branch offsets are out of order");
  return {
    busPositions: value.busPositions,
    busKinds: value.busKinds,
    busKv: value.busKv,
    branchPositions: value.branchPositions,
    branchStartIndices: value.branchStartIndices,
    branchKv: value.branchKv,
  };
}

/** A staged synthetic grid generation on the dedicated synthetic host. Each
 * `advance()` runs one bounded stage (`context`, `site_buses`, `topology`,
 * `electrify`, `dc_opf`, `calibrate` once per iteration, `ac_pf`, `finalize`),
 * so a caller can show progress and a map preview between stages. */
export class BrowserSynthSession {
  #done = false;
  #freed = false;
  #stopped: unknown = null;

  constructor(
    private readonly host: EngineHost,
    private readonly handle: number,
  ) {}

  /** Where the session runs: `"direct"` means the page's own thread, which
   * can pause while a stage runs. */
  get hostKind(): "worker" | "direct" {
    return this.host.kind;
  }

  /** True once `finalize` has run. */
  get done(): boolean {
    return this.#done;
  }

  #check(): void {
    if (this.#stopped !== null) throw this.#stopped;
    if (this.#freed) throw new Error("synthetic generation session is freed");
  }

  /** Run one stage. With `withPreview`, a stage that changed the preview
   * also returns it. */
  async advance(
    options: { withPreview?: boolean } = {},
  ): Promise<SynthAdvance & { preview?: SynthPreview }> {
    this.#check();
    const outcome = await parseApiResult<SynthAdvance>("synth_step",
      expectText(
        await callSynth(this.host, {
          op: "synth_session_advance",
          session: this.handle,
        }),
      ),
    );
    this.#done = outcome.done;
    if (options.withPreview && outcome.preview_changed) {
      return { ...outcome, preview: await this.preview() };
    }
    return outcome;
  }

  /** Advance to the end, calling `onStep` after each stage (with the preview
   * when it changed). An abort cancels the session; the promise rejects with
   * the abort reason. */
  async run(
    onStep?: (outcome: SynthAdvance, preview?: SynthPreview) => void,
    signal?: AbortSignal,
  ): Promise<GenerationReport> {
    signal?.throwIfAborted();
    const abort = () => this.cancel(signal?.reason);
    signal?.addEventListener("abort", abort, { once: true });
    try {
      while (!this.#done) {
        const { preview, ...outcome } = await this.advance({
          withPreview: onStep !== undefined,
        });
        signal?.throwIfAborted();
        onStep?.(outcome, preview);
      }
      return await this.report();
    } catch (error) {
      signal?.throwIfAborted();
      throw error;
    } finally {
      signal?.removeEventListener("abort", abort);
    }
  }

  async preview(): Promise<SynthPreview> {
    this.#check();
    return expectSynthPreview(
      await callSynth(this.host, {
        op: "synth_session_preview",
        session: this.handle,
      }),
    );
  }

  /** The generation report, partial until the session is done. */
  async report(): Promise<GenerationReport> {
    this.#check();
    return parseApiResult<GenerationReport>("synth_report",
      expectText(
        await callSynth(this.host, {
          op: "synth_session_report",
          session: this.handle,
        }),
      ),
    );
  }

  /** The module as PowerIO IR text, with bus locations and
   * branch routes. Available from `electrify` on; does not free the session. */
  async takeModule(): Promise<string> {
    this.#check();
    return expectText(
      await callSynth(this.host, {
        op: "synth_session_module",
        session: this.handle,
      }),
    );
  }

  /** The module's drop-panel payload, the same {@link IngestedCase} a
   * dropped `.pio.json` produces, so it opens without a second parse. */
  async ingest(): Promise<IngestedCase> {
    this.#check();
    return await parseApiResult("ingest_balanced",
      expectText(
        await callSynth(this.host, {
          op: "synth_session_ingest",
          session: this.handle,
        }),
      ),
    ) as IngestedCase;
  }

  /** The drop-panel payload of {@link ingest}, with a Study of the same
   * module already building. The module text goes to the study worker first,
   * so the Study parses it and solves its base case there while the
   * synthetic worker prepares the rest of the payload and the page parses
   * it. The module is serialized once and its text is not parsed on the
   * page. `study` settles on its own; a caller that drops it must free it:
   * `void study.then((s) => s.free(), () => {})`. */
  async ingestWithStudy(
    formulation: Formulation = DEFAULT_FORMULATION,
  ): Promise<{ payload: IngestedCase; study: Promise<BrowserStudy> }> {
    const moduleJson = await this.takeModule();
    const study = createStudy(moduleJson, formulation);
    // A build failure reaches whoever awaits `study`; do not also report it
    // as unhandled while the payload is on its way.
    study.catch(() => {});
    try {
      const view = await parseApiResult("ingest_balanced_view",
        expectText(
          await callSynth(this.host, {
            op: "synth_session_ingest_view",
            session: this.handle,
          }),
        ),
      ) as Omit<IngestedCase, "module_json">;
      return { payload: { ...view, module_json: moduleJson }, study };
    } catch (error) {
      void study.then(
        (built) => built.free(),
        () => {},
      );
      throw error;
    }
  }

  /** The network as GridFM graphkit JSON: per-unit bus, branch and
   * generator feature matrices on a 0-based bus index, with the edge index
   * in both directions. Available from `electrify` on. */
  async exportGridfm(): Promise<string> {
    this.#check();
    return expectText(
      await callSynth(this.host, {
        op: "synth_session_export_gridfm",
        session: this.handle,
      }),
    );
  }

  /** Stop the generation. On a worker host this terminates the synthetic
   * generation worker: interactive studies live on another worker and are
   * untouched, and the next session starts a fresh one. On the page's own
   * thread it takes effect before the next stage. Later calls reject with
   * `reason`. */
  cancel(
    reason: unknown = new DOMException(
      "synthetic generation cancelled",
      "AbortError",
    ),
  ): void {
    if (this.#stopped !== null || this.#freed) return;
    this.#stopped = reason;
    const error = reason instanceof Error ? reason : new Error(String(reason));
    if (this.host.cancel?.(error)) {
      this.#freed = true; // the worker and its sessions are gone
    } else {
      this.free();
    }
  }

  /** Release the session's engine state. */
  free(): void {
    if (this.#freed) return;
    this.#freed = true;
    void this.host
      .call({ op: "synth_session_free", session: this.handle })
      .catch(() => {});
  }
}

let synthSessionSeq = 0;

export type {
  BrowserDistributionSession,
  DistributionSessionOptions,
} from "./distribution-session.js";

/** Start a street-feeder design with local data. No places table is fetched. */
export async function createDistributionSession(
  request: DistributionRequest,
  options: DistributionSessionOptions,
): Promise<BrowserDistributionSession> {
  options.signal?.throwIfAborted();
  const { openDistribution } = await import("./distribution-session.js");
  return openDistribution(
    request,
    options,
    ++synthSessionSeq,
    callSynth,
    (host) => new BrowserMcInput(host, ++mcInputSeq),
  );
}

export interface SynthSessionOptions {
  /** Overpass document(s) for `source: "osm"`: JSON text, or the parsed
   * document or array of documents. Kept out of the request, which is hashed
   * for provenance. */
  osm?: string | object;
  /** A places table to use instead of the shipped one. */
  places?: Uint8Array;
  signal?: AbortSignal;
}

function osmText(osm: SynthSessionOptions["osm"]): string | null {
  if (osm === undefined) return null;
  const text = typeof osm === "string" ? osm : JSON.stringify(osm);
  assertEngineInputLength(text.length);
  return text;
}

/** Open a staged generation on the synthetic host, loading the places table
 * there first when the host has none. */
export async function createSynthSession(
  request: SynthRequest,
  options: SynthSessionOptions = {},
): Promise<BrowserSynthSession> {
  const { signal } = options;
  signal?.throwIfAborted();
  const requestText = JSON.stringify(request);
  assertEngineInputLength(requestText.length);
  const osm = osmText(options.osm);
  const host = synthEngineHost();
  if (options.places) await loadPlacesOn(host, options.places);
  else if (placesLoaded.get(host) !== host.kind)
    await loadPlacesOn(host, await fetchSyntheticPlaces());
  signal?.throwIfAborted();
  // Handles are allocated here, so a pending request replayed onto the
  // fallback host keeps naming the same session.
  const handle = ++synthSessionSeq;
  await callSynth(host, {
    op: "synth_session_new",
    session: handle,
    request: requestText,
    osm,
  });
  const session = new BrowserSynthSession(host, handle);
  if (signal?.aborted) {
    session.free();
    signal.throwIfAborted();
  }
  return session;
}

/** Run every stage in one engine request and return the module, the report
 * and the drop-panel payload. An abort cancels the run. */
export async function generateSynthetic(
  request: SynthRequest,
  options: SynthSessionOptions = {},
): Promise<{
  moduleJson: string;
  report: GenerationReport;
  ingest: IngestedCase;
}> {
  const { signal } = options;
  signal?.throwIfAborted();
  const requestText = JSON.stringify(request);
  assertEngineInputLength(requestText.length);
  const osm = osmText(options.osm);
  const host = synthEngineHost();
  if (options.places) await loadPlacesOn(host, options.places);
  else if (placesLoaded.get(host) !== host.kind)
    await loadPlacesOn(host, await fetchSyntheticPlaces());
  signal?.throwIfAborted();
  const cancel = () => {
    host.cancel?.(
      new DOMException("synthetic generation cancelled", "AbortError"),
    );
  };
  signal?.addEventListener("abort", cancel, { once: true });
  try {
    const out = await parseApiResult<{
      module_json: string;
      report: GenerationReport;
      ingest: IngestedCase;
    }>("synth_generated",
      expectText(
        await callSynth(host, {
          op: "synth_generate",
          request: requestText,
          osm,
        }),
      ),
    );
    signal?.throwIfAborted();
    return {
      moduleJson: out.module_json,
      report: out.report,
      ingest: out.ingest,
    };
  } catch (error) {
    signal?.throwIfAborted();
    throw error;
  } finally {
    signal?.removeEventListener("abort", cancel);
  }
}

export interface EngineTransport {
  preloadEngine(): Promise<void>;
  classifyJson(bytes: Uint8Array): Promise<JsonDropClassification>;
  ingestJsonDrop(
    bytes: Uint8Array,
    options?: IngestRetainOptions,
  ): Promise<IngestedJsonDrop>;
  ingestCase: typeof ingestCase;
  ingestCaseRetained?: typeof ingestCaseRetained;
  ingestDistCase(text: string, format: string): Promise<IngestedDistCase>;
  ingestDistCaseBytes(
    bytes: Uint8Array,
    format: string,
    options?: IngestRetainOptions,
  ): Promise<IngestedDistCase>;
  parseDisplay(bytes: Uint8Array): Promise<DisplayPreview>;
  parseGeo(bytes: Uint8Array, hint: string): Promise<ParsedGeoLayer>;
  applyGeo(moduleJson: string, layer: string): Promise<AppliedGeoCase>;
  applyMcGeo?(moduleJson: string, layer: string): Promise<AppliedMcGeoCase>;
  applyLayout(
    moduleJson: string,
    coords: Record<number, [number, number]>,
    kind: "synthetic" | "manual",
  ): Promise<StampedLayoutCase>;
  extractGeo(moduleJson: string): Promise<string>;
  mcSchematicLayout(
    graph: DistGraph,
    options?: SchematicOptions,
  ): Promise<SchematicLayout>;
  txSchematicLayout?(
    input: TxLayoutInput,
    options?: TxLayoutOptions,
  ): Promise<TxLayout>;
  applyDisplayGeo(
    moduleJson: string,
    bytes: Uint8Array,
  ): Promise<AppliedGeoCase>;
  capabilities(): Promise<ProblemCaps[]>;
  solveModule(
    moduleJson: string,
    request?: SolveRequest,
  ): Promise<SolveResponse>;
  prepareMcFixedControls?(moduleJson: string): Promise<IngestedDistCase>;
  prepareMcEnergizedNetwork?(
    input: McModuleInput,
  ): Promise<McEnergizedPreparation | McRetainedEnergizedPreparation>;
  solveMcBmopf(text: string, options?: McPfOptions): Promise<McPfResult>;
  solveMcModule(
    moduleJson: string,
    options?: McPfOptions,
    signal?: AbortSignal,
  ): Promise<McPfResult>;
  solveMcStudy(
    moduleJson: string,
    studyId: string,
    studyTitle: string,
    options?: McPfOptions,
    signal?: AbortSignal,
  ): Promise<McStudySnapshot>;
  createMcPfSession(
    input: McModuleInput,
    options?: McPfOptions,
    signal?: AbortSignal,
  ): Promise<BrowserMcPfSession>;
  replayMcStudy(snapshotJson: string): Promise<McStudySnapshot>;
  applyMcStudyGeo?(
    snapshot: McStudySnapshot,
    layer: string,
  ): Promise<McStudySnapshot>;
  createStudy(
    moduleJson: string,
    formulation?: Formulation,
    options?: { isolated?: boolean; signal?: AbortSignal },
  ): Promise<BrowserStudy>;
  loadSyntheticPlaces?(bytes: Uint8Array): Promise<SynthPlacesInfo>;
  syntheticOverpassQueries?(request: SynthRequest): Promise<string[]>;
  createSynthSession?(
    request: SynthRequest,
    options?: SynthSessionOptions,
  ): Promise<BrowserSynthSession>;
  generateSynthetic?(
    request: SynthRequest,
    options?: SynthSessionOptions,
  ): Promise<{
    moduleJson: string;
    report: GenerationReport;
    ingest: IngestedCase;
  }>;
}

/**
 * The browser wasm transport. Beyond `EngineTransport`, it accepts a retained
 * `BrowserBalancedInput` wherever a balanced module is expected. Other
 * transports keep the string-only `EngineTransport` methods.
 */
export interface BrowserWasmTransport extends EngineTransport {
  ingestCaseRetained: typeof ingestCaseRetained;
  applyGeo: typeof applyGeo;
  applyLayout: typeof applyLayout;
  extractGeo: typeof extractGeo;
  applyDisplayGeo: typeof applyDisplayGeo;
  createStudy: typeof createStudy;
}

export const browserWasmTransport: BrowserWasmTransport = {
  preloadEngine,
  classifyJson,
  ingestJsonDrop,
  ingestCase,
  ingestCaseRetained,
  ingestDistCase,
  ingestDistCaseBytes,
  parseDisplay,
  parseGeo,
  applyGeo,
  applyMcGeo,
  applyLayout,
  extractGeo,
  mcSchematicLayout,
  txSchematicLayout,
  applyDisplayGeo,
  capabilities,
  solveModule,
  solveMcBmopf,
  prepareMcEnergizedNetwork,
  prepareMcFixedControls,
  solveMcModule,
  solveMcStudy,
  createMcPfSession,
  replayMcStudy,
  applyMcStudyGeo,
  createStudy,
  loadSyntheticPlaces,
  syntheticOverpassQueries,
  createSynthSession,
  generateSynthetic,
};

export function createBrowserWasmTransport(): BrowserWasmTransport {
  return browserWasmTransport;
}

export { BrowserStudy as Study };

export {
  IndexedDbStudyStore,
  StudyDocumentController,
  studyBackend,
} from "./study-document.js";
export { studyDiagnostics } from "./saved-study-session.js";
export { StudyFailure } from "./analysis-storage.js";
export type { ComparisonArchive, SavedComparisonData } from "./analysis-storage.js";
export type { StudyBackend, StudyStore } from "./study-document.js";
export type {
  CreateStudy,
  StudyBundle,
  StudyDocument,
  StudyRequest,
  StudyOperation,
  StudyOperationResult,
  GoalRevision,
  DecisionSpace,
  StudyObjective,
  StateNode,
  Comparison,
} from "./generated/study-types.js";

export type {
  ModelDetails,
  SolveResponse as StudyView,
  SearchOptions,
  StudySummary,
} from "./generated/study-types.js";
export { studySchema } from "./generated/study-schema.js";
export { synthSchema } from "./generated/synth-schema.js";

export type {
  AcDcSolution,
  ControlResult,
  RegulatedSolution,
} from "./dc-grid.js";
export { solveJointAcDcModule } from "./acopf.js";
// Experimental water networks: a separate WASI worker (see water.ts).
export * from "./water.js";
export async function solveRegulated(
  moduleJson: string,
): Promise<import("./dc-grid.js").RegulatedSolution> {
  assertEngineInputLength(moduleJson.length);
  return parseApiResult("regulated",
    expectText(
      await engineHost().call({
        op: "solve_regulated",
        module_json: moduleJson,
      }),
    ),
  );
}
