/** Browser contingency requests keep the Rust report names and units. */
export type ContingencyMode = "dc" | "ac";
export type ContingencyRating = "a" | "b" | "c";
export type ContingencyStatus =
  | "screened"
  | "island_dropped"
  | "splits_network"
  | "system_loss"
  | "near_singular"
  | "not_converged"
  | "prefiltered";

export interface ContingencyDeck {
  dialect?: "psse" | "tara";
  con?: string;
  sub?: string;
  mon?: string;
  exc?: string;
  /** File contents keyed by relative virtual names, case sensitive. */
  includes?: Record<string, string>;
}

/** Contents of one .con file. Equipment resolution needs an open study. */
export interface ContingencyListInput {
  con: string;
  dialect?: ContingencyDeck["dialect"];
}

/** Source records in file order. Empty collections are omitted. */
export interface ContingencyList {
  dialect?: "tara";
  header?: string[];
  cases?: {
    name: string;
    actions?: { kind: string; [field: string]: unknown }[];
  }[];
  automatic?: {
    order: "single" | "double";
    target: "branch" | "unit" | "tie";
    subsystem: string;
    low_voltage_3w: boolean;
  }[];
  skips?: { from: number; to: number; circuit: string }[];
  retained?: { line: number; text: string; after_end: boolean }[];
  notes?: ContingencyNote[];
}

export interface ContingencyFilter {
  kv?: { low: number; high: number };
  areas?: number[];
}

export interface ContingencyPreparation {
  merge?:
    | { kind: "none" | "exact" | "psse" }
    | { kind: "psse_threshold"; threshold: number };
  island?:
    | { kind: "reference" | "whole" | "largest" }
    | { kind: "containing"; bus: number };
  hvdc?: "inject" | "ignore";
  impedance_correction?: boolean;
  stated_outputs?: boolean;
  repair_switched_shunts?: boolean;
}

type Adjustment = "case" | "locked" | "enabled" | "continuous";
export interface ContingencyPowerFlow {
  tolerance?: number;
  max_iterations?: number;
  start?: "auto" | "case" | "flat" | "solved";
  q_limits?:
    | { kind: "ignore" | "immediately" }
    | { kind: "after_mismatch"; mismatch: number };
  q_switching?: "all" | "one_at_a_time";
  controls?: {
    taps?: Adjustment;
    phase_shifters?: Adjustment;
    switched_shunts?: Adjustment;
  };
  step?: "halving" | "optimal_multiplier";
  slack?: "single" | "distributed";
}

interface Options {
  rating?: ContingencyRating;
  threshold?: number;
  islands?: "drop" | "report";
  monitor?: ContingencyFilter;
}

export interface AcContingencyOptions extends Options {
  pf?: ContingencyPowerFlow;
  base_rating?: ContingencyRating;
  voltage?:
    | { kind: "normal" | "emergency" | "off" }
    | { kind: "fixed"; low: number; high: number };
  max_voltage_change?: number;
  min_voltage_change?: number;
  min_flow_change?: { mva: number; of_rating: number };
  line_loading?: "power" | "current";
  transformer_loading?: "power" | "current";
  /** A DC estimate below this multiple can skip the AC solve. */
  prefilter?: number;
}

interface CommonSettings {
  basis?:
    { kind: "setpoints" } | { kind: "dispatch"; dispatch: [number, number][] };
  deck?: ContingencyDeck;
  /** Select automatic branch outages independently of monitored equipment. */
  outages?: ContingencyFilter;
}

export type ContingencySettings = CommonSettings &
  (
    | {
        mode: "dc";
        setup?: {
          prepare?: ContingencyPreparation;
          susceptance?: "nominal" | "stated";
          flows?: "dc" | "stated_ac";
          losses?: "none" | "stated";
        };
        options?: Options & { flow_table?: boolean };
      }
    | {
        mode: "ac";
        setup?: {
          prepare?: ContingencyPreparation;
          base?: { kind: "case" } | { kind: "stored"; min_mva?: number };
          /** Override the power flow settings used for the base solve. */
          pf?: ContingencyPowerFlow;
        };
        options?: AcContingencyOptions;
      }
  );

export interface ContingencyIdentity {
  from_bus: number;
  to_bus: number;
  circuit: string;
  three_winding_buses?: [number, number, number];
  three_winding_circuit?: string;
  winding?: number;
  switch_row?: number;
}

export interface ContingencyEquipment extends ContingencyIdentity {
  /** One-based study row used by a branch detail request. */
  branch: number;
  uid: string | null;
  /** Zero-based original branch row, absent on projected equipment. */
  source_row: number | null;
}

export interface ContingencyNote {
  code: string;
  message: string;
}

export interface ContingencyInspection {
  /** Version of the Rust solver that prepared this study. */
  engine_version: string;
  /** Active power balance when a DC study uses stated AC flows or losses. */
  stated_check?: {
    /** Closed ties whose transfers were recovered from bus balances. */
    ties: number;
    /** One-based study branches with indeterminate tie transfers set to zero. */
    loop_branches: number[];
    star_points: number;
    /** Largest imbalance. Positive means the network draws more than the stated injection. */
    worst: { bus: number; mismatch_mw: number } | null;
  };
  /** Held injections and control stages for a stored AC base only. */
  bring_up?: {
    closure: {
      min_mva: number;
      base_mva: number;
      buses: { bus: number; p: number; q: number }[];
    };
    stages: {
      stage: string;
      status: string;
      iterations: number;
      max_mismatch: number;
      rms_dv: number;
      max_dv: number;
      max_dtheta_deg: number;
      unsettled?: Control[];
    }[];
  };
  mode: ContingencyMode;
  scope: "sweep" | "list";
  total: number;
  excluded: number;
  max_length: number;
  base_mva: number;
  preparation: {
    bus_numbering: "source" | "survivor" | "unknown";
    reference_bus: number;
    buses: number;
    merged_buses: number;
    merged_branches: number;
    trimmed_buses: number;
    trimmed_load_mw: number;
    trimmed_generation_mw: number;
    islands: number[];
    island: number;
    notes: string[];
    [key: string]: unknown;
  };
  notes: ContingencyNote[];
  diagnostics: Record<string, unknown>[];
  equipment: ContingencyEquipment[];
}

/** Solved includes dropped islands. Incomplete counts each selected
 * position once, including any outside this range. */
export interface ContingencyCoverage {
  start: number;
  length: number;
  total: number;
  excluded: number;
  attempted: number;
  solved: number;
  skipped: number;
  invalid: number;
  island_dropped: number;
  splits_network: number;
  system_loss: number;
  unsettled: number;
  failed: number;
  incomplete: number;
  thermal_limits: number;
  rated_interfaces: number;
  voltage_buses: number;
  unmonitored: number;
  base_settled: boolean;
  trimmed_buses: number;
  /** Coverage says which checks ran. A complete screen can still find violations. */
  complete: boolean;
}

export interface ContingencyRow {
  status: ContingencyStatus;
  worst_line?: number;
  worst_loading?: number;
  island_buses?: number;
  island_mw?: number;
}

type Control = "limits" | "shares" | "devices" | "frozen";
export interface AcContingencyRow extends ContingencyRow {
  iterations: number;
  max_mismatch_mva?: number;
  controls_settled: boolean;
  unsettled?: Control[];
  vmin?: number;
  vmin_bus?: number;
  vmax?: number;
  vmax_bus?: number;
  island_mvar?: number;
  island_bus_ids?: number[];
  island_star_buses?: number;
}

interface NamedCase {
  name: string;
  kind: string;
  elements: number;
  branches?: number[];
  generators?: number[];
  added_generators?: number[];
  buses?: number[];
  loads?: number[];
  unresolved?: string;
}

export interface ContingencyViolation {
  line: number;
  post_mw: number;
  post_loading: number | null;
}

interface Branch {
  branch: number;
  uid?: string;
}
interface Line extends Branch {
  pre_loading: number | null;
  worst_loading: number | null;
}
interface DcLine extends Line {
  pre_mw: number;
  rate_mw: number;
}
interface AcLine extends Line, ContingencyIdentity {
  pre_mva: number;
  base_rate_mva?: number;
  rate_mva: number;
  worst_outage?: number;
}

export interface ContingencyVoltage {
  bus: number;
  vm: number;
  issue: "low" | "high" | "change";
  limit: number;
  comment?: string;
}

interface FlowInterface {
  name: string;
  rate_mw?: number;
  pre_mw: number;
  pre_loading?: number | null;
  worst_mw?: number;
  worst_loading?: number | null;
}
interface InterfaceViolation {
  interface: number;
  post_loading: number | null;
  post_mw: number;
}
interface Report {
  start: number;
  len: number;
  total: number;
  threshold: number;
  rating: ContingencyRating;
  screened: number;
  splits_network: number;
  island_dropped: number;
  system_loss: number;
  unmonitored?: string[];
  notes?: ContingencyNote[];
}
interface AcBase {
  status: string;
  iterations: number;
  max_mismatch_mva: number;
  losses_mw: number;
  losses_mvar: number;
  controls_settled: boolean;
  unsettled?: Control[];
}
interface AcReport extends Report {
  basis: "ac";
  base_rating: ContingencyRating;
  base: AcBase & { limited_buses: number };
  unsettled: number;
  prefiltered: number;
  not_converged: number;
  monitored: number;
  dead_bus_ids?: number[];
  lines: AcLine[];
  violations: (ContingencyViolation &
    ContingencyIdentity & {
      outage: number;
      measured_mva: number;
      loading_kind: "power" | "current";
      comment?: string;
    })[];
  voltage_violations: (ContingencyVoltage & { outage: number })[];
  base_voltage_violations?: ContingencyVoltage[];
}
interface DcReport extends Report {
  basis: "dc";
  near_singular: number;
  factor: string;
}
interface Sweep {
  interfaces?: (FlowInterface & { worst_outage?: number })[];
  interface_violations?: (InterfaceViolation & { outage: number })[];
}
interface List {
  unresolved: number;
  dialect?: string;
  interfaces?: (FlowInterface & { worst_case?: number })[];
  interface_violations?: (InterfaceViolation & { case: number })[];
}

export interface ContingencyFlowTable {
  branches: number[];
  columns: number;
  /** Branch-major MW. Unavailable cells are NaN. */
  values: Float64Array;
}

export type ContingencyResult = { coverage: ContingencyCoverage } & (
  | {
      mode: "dc";
      scope: "sweep";
      report: DcReport &
        Sweep & {
          outages: (ContingencyRow & Branch)[];
          lines: (DcLine & { worst_outage?: number })[];
          violations: (ContingencyViolation & { outage: number })[];
        };
      flowTable?: ContingencyFlowTable;
    }
  | {
      mode: "dc";
      scope: "list";
      report: DcReport &
        List & {
          cases: (NamedCase & Partial<ContingencyRow>)[];
          lines: (DcLine & { worst_case?: number })[];
          violations: (ContingencyViolation & { case: number })[];
        };
      flowTable?: ContingencyFlowTable;
    }
  | {
      mode: "ac";
      scope: "sweep";
      report: AcReport & Sweep & { outages: (AcContingencyRow & Branch)[] };
    }
  | {
      mode: "ac";
      scope: "list";
      report: AcReport &
        List & { cases: (NamedCase & Partial<AcContingencyRow>)[] };
    }
);

/** Branch rows are one-based. Named cases use their zero-based position in the expanded list. */
export type ContingencyTarget = { branch: number } | { case: number };

interface BusVoltage {
  bus: number;
  vm: number;
  va_deg: number;
}
interface AcFlow extends Branch {
  p_from_mw: number;
  q_from_mvar: number;
  p_to_mw: number;
  q_to_mvar: number;
  loading: number | null;
}
/** A null opposite bound is unbounded. The reported side always has a finite limit. */
type LimitRow = { bus: number; q_mvar: number } & (
  | { limit: "max"; q_min_mvar: number | null; q_max_mvar: number }
  | { limit: "min"; q_min_mvar: number; q_max_mvar: number | null }
);
export type ContingencyDetail = { method: "screen" | "rebuild" } & (
  | {
      mode: "dc";
      branch?: number;
      name?: string;
      status?: ContingencyStatus;
      unresolved?: string;
      flows: (Branch & {
        pre_mw: number;
        post_mw: number;
        post_loading: number | null;
      })[];
    }
  | (AcContingencyRow & {
      mode: "ac";
      flows: AcFlow[];
      voltages: BusVoltage[];
      at_limits?: LimitRow[];
      beyond_limits?: LimitRow[];
      moves?: {
        kind: string;
        bus: number;
        to_bus?: number;
        watched?: number;
        from: number;
        to: number;
        at_limit: boolean;
      }[];
    })
);
/** Step lengths are fractions of an opening on the controlled path. */
export interface ContingencyContinuationOptions {
  first_step?: number;
  min_step?: number;
  max_step?: number;
  step_iterations?: number;
  max_controlled_steps?: number;
  arc_step?: number;
  min_arc_step?: number;
  max_arc_step?: number;
  /** Set to zero to stop at the last controlled point. */
  max_arc_steps?: number;
  past_fold?: number;
  weakest?: number;
  ehv_kv?: number;
}

type ContinuationStop =
  | "unknown"
  | "reached_target"
  | "fold"
  | "step_limit"
  | "minimum_step"
  | "singular";
type PowerFlowStatus =
  "converged" | "iteration_limit" | "diverged" | "singular" | "slack_limit";
interface ContinuationPoint {
  lambda: number;
  iterations: number;
  vmin: number;
  vmin_bus: number;
}
interface WeakBus {
  bus: number;
  base_kv: number;
  vm: number;
  /** Signed pu voltage change per unit of opening fraction at weak_at. */
  dv_dlambda: number;
}

export interface ContingencyContinuation {
  trace: {
    bus_numbering: ContingencyInspection["preparation"]["bus_numbering"];
    /** Last active-control fraction. The diagnostic arc can advance farther. */
    lambda: number;
    stop: ContinuationStop;
    controlled_stop: ContinuationStop;
    controlled_status: PowerFlowStatus | null;
    controlled_iterations: number;
    arc_iterations: number;
    arc_status: PowerFlowStatus | null;
    controlled: ContinuationPoint[];
    unsettled?: Control[];
    arclength: ContinuationPoint[];
    fold: number | null;
    arc_reached_one: boolean;
    weak_at: number | null;
    weakest: WeakBus[];
    weakest_ehv: WeakBus[];
    beyond_limits: number;
  };
  /** Present only when active controls reached a full opening. */
  detail?: Omit<
    Extract<ContingencyDetail, { mode: "ac" }>,
    "mode" | "method"
  > & {
    bus_numbering: ContingencyInspection["preparation"]["bus_numbering"];
  };
}

export type ContingencyOperatingPoint = { base_mva: number } & (
  | {
      mode: "dc";
      ref_bus: number;
      branches: (Branch & { pre_mw: number; rate_mw: number | null })[];
      generators: { gen: number; bus: number; pg: number }[];
    }
  | (AcBase & {
      mode: "ac";
      branches: (AcFlow & { rate_mva: number | null })[];
      generators: {
        gen: number;
        bus: number;
        pg_mw: number;
        qg_mvar: number;
      }[];
      buses: BusVoltage[];
      switched_shunts?: { bus: number; b_mvar: number }[];
    })
);
