import { snapshot, type TellegenAuthorization } from "./guard.js";
import { toolResponseSchema } from "./output.js";
import type { RegisterOptions } from "./register.js";
import { execute, executionLimits } from "./tools.js";
import {
  TellegenToolError,
  type MaybePromise,
  type StudyToolName,
  type TellegenToolDefinition,
  type TellegenWebMcpAdapter,
  type ToolAnnotations,
  type ToolPayload,
} from "./types.js";

type Schema = Record<string, unknown>;

export interface TellegenHostTool {
  name: string;
  title?: string;
  description: string;
  annotations: ToolAnnotations & { readOnlyHint: boolean };
  inputSchema: Schema;
  /** Describes the success payload. The SDK supplies the response envelope. */
  dataSchema: Schema;
  run(input: Readonly<ToolPayload>, signal: AbortSignal): MaybePromise<ToolPayload>;
}

const methods = {
  inspect_case: "inspectCase",
  query_network: "queryNetwork",
  analyze_sensitivity: "analyzeSensitivity",
  screen_contingencies: "contingency",
  inspect_contingency: "contingency",
  focus_network: "focusNetwork",
  preview_case_update: "previewCaseUpdate",
  update_case: "updateCase",
  reset_case: "resetCase",
  list_cases: "cases.listCases",
  select_case: "cases.selectCase",
  solve_multiconductor_pf: "solveMulticonductorPowerFlow",
  simulate_dynamics: "simulateDynamics",
  simulate_distribution_time: "distributionTime.simulate",
  query_distribution_time: "distributionTime.query",
  inspect_settings: "settings",
  update_settings: "settings",
  reset_settings: "settings",
  run_calculation: "settings",
  compare_scenarios: "comparison",
  scenario_results: "comparison",
  diagnose_scenario: "comparison",
  control_comparison: "comparison",
  save_analysis: "saveAnalysis",
  export_case: "files.exportCase",
  import_case: "files.importCase",
  propose_capacity_plan: "planning.proposeCapacityPlan",
  apply_capacity_plan: "planning.applyCapacityPlan",
  create_study: "studies.execute",
  inspect_study: "studies.execute",
  revise_study_goal: "studies.execute",
  branch_study: "studies.execute",
  compare_study_states: "studies.execute",
  propose_study: "studies.execute",
  record_study_evidence: "studies.execute",
  edit_demand: "studies.execute",
  restore_base_case: "studies.execute",
} satisfies Record<StudyToolName, string> & Record<string, string>;

export interface TellegenHostOptions extends Omit<RegisterOptions, "debugTool"> {
  adapter?: {
    [K in keyof TellegenWebMcpAdapter]?: K extends "cases" | "files" | "planning"
      ? Partial<TellegenWebMcpAdapter[K]>
      : TellegenWebMcpAdapter[K];
  };
  builtins: readonly (keyof typeof methods)[];
  customTools?: readonly TellegenHostTool[];
  authorize: TellegenAuthorization;
}

function check(condition: unknown, message: string): asserts condition {
  if (!condition) throw new TellegenToolError("INVALID_CONFIGURATION", message);
}

const record = (value: unknown): value is Schema =>
  !!value && typeof value === "object" && !Array.isArray(value);
const scalar = (value: unknown) => value === null || ["string", "number", "boolean"].includes(typeof value);
const distinct = (value: unknown): value is unknown[] =>
  Array.isArray(value) && value.length > 0 && value.length === new Set(value).size;

// Refuse unsupported schema constraints instead of silently ignoring them.
function checkSchema(schema: unknown, root = true): void {
  if (!root && typeof schema === "boolean") return;
  const error = "Invalid or unsupported host tool schema.";
  check(record(schema), error);
  if (root) check(schema.type === "object" && schema.additionalProperties === false, error);
  for (const [key, value] of Object.entries(schema)) {
    switch (key) {
      case "type": {
        const types = Array.isArray(value) ? value : [value];
        const valid = ["object", "string", "array", "boolean", "number", "integer", "null"];
        check(distinct(types) && types.every(t => typeof t === "string" && valid.includes(t)), error);
        break;
      }
      case "properties":
        check(record(value), error);
        for (const child of Object.values(value)) checkSchema(child, false);
        break;
      case "required":
        check(Array.isArray(value) && new Set(value).size === value.length, error);
        for (const k of value) {
          check(typeof k === "string", error);
          if (schema.additionalProperties === false) check(Object.hasOwn(schema.properties ?? {}, k), error);
        }
        break;
      case "items":
        checkSchema(value, false);
        break;
      case "oneOf":
        check(Array.isArray(value) && value.length > 0, error);
        for (const branch of value) checkSchema(branch, false);
        break;
      case "enum":
        check(distinct(value) && value.every(scalar), error);
        break;
      case "const":
        check(scalar(value), error);
        break;
      case "additionalProperties":
        check(typeof value === "boolean", error);
        break;
      case "description":
        check(typeof value === "string", error);
        break;
      case "pattern":
        check(typeof value === "string", error);
        try {
          new RegExp(value, "u");
        } catch {
          check(false, error);
        }
        break;
      case "minimum":
      case "maximum":
      case "exclusiveMinimum":
        check(typeof value === "number", error);
        break;
      case "minLength":
      case "maxLength":
      case "minItems":
      case "maxItems":
      case "maxProperties":
        check(typeof value === "number" && Number.isSafeInteger(value) && value >= 0, error);
        break;
      default:
        check(false, error);
    }
  }
}

export function hostTools(options: TellegenHostOptions) {
  const { outputBudget, timeoutMs } = executionLimits(options);
  const { adapter, builtins, customTools = [], authorize } = options;
  check(typeof authorize === "function", "Provide a host authorization policy.");
  check(Array.isArray(options.builtins) && Array.isArray(customTools), "Select tools explicitly.");
  // Bind only the selected methods. Capability getters may initialize
  // unrelated features, and class methods can require their original receiver.
  const selected: Schema = {};
  const groups: Record<string, Schema> = {};
  function include(path: string, optional = false) {
    const [key, member] = path.split(".");
    const target = member ? ((selected[key] ??= {}) as Schema) : selected;
    const method = member ?? key;
    if (Object.hasOwn(target, method)) return;
    const source = adapter as Schema | undefined;
    const owner = member ? (groups[key] ??= source?.[key] as Schema) : source;
    const handler = owner?.[method];
    if (optional && handler === undefined) return;
    check(typeof handler === "function", `Missing adapter method ${path}.`);
    target[method] = handler.bind(owner);
  }
  const names = new Set<string>();
  for (const name of builtins) {
    check(typeof name === "string" && Object.hasOwn(methods, name) && !names.has(name), "Unknown or duplicate built-in.");
    names.add(name);
    include(methods[name]);
    if (methods[name].startsWith("planning.")) {
      include("planning.planningAvailable");
      include("planning.onAvailabilityChange");
      if (name === "apply_capacity_plan") include("planning.proposalAvailable");
    }
    if (methods[name] === "studies.execute") include("studies.inputSchema");
    if (methods[name].startsWith("distributionTime.")) {
      include("distributionTime.available");
      include("distributionTime.onAvailabilityChange", true);
    }
    if (name === "simulate_dynamics") {
      include("dynamicsAvailable", true);
      if (selected.dynamicsAvailable) include("onDynamicsAvailabilityChange", true);
    }
  }
  if (names.has("export_case")) {
    const formats = snapshot(groups.files.exportFormats, "INVALID_CONFIGURATION");
    check(Array.isArray(formats) && distinct(formats.map((f) => f?.token)), "Provide distinct export tokens.");
    for (const format of formats) {
      check(typeof format?.token === "string" && /^\S{1,128}$/.test(format.token), "Invalid export token.");
      check(typeof format.label === "string" && format.label.trim(), "Provide an export label.");
    }
    (selected.files as Schema).exportFormats = formats;
  } else if (selected.files) {
    (selected.files as Schema).exportFormats = [];
  }
  const selection = new Set(names);
  let sequence = 0;
  const custom = Array.from(customTools, (definition: TellegenHostTool): TellegenToolDefinition => {
    check(record(definition), "Provide a tool definition.");
    const { name, title, description, run } = definition;
    let { annotations, inputSchema, dataSchema } = definition;
    check(
      typeof name === "string" &&
        /^[a-z][a-z0-9_]{0,29}$/.test(name) &&
        !names.has(name) &&
        !Object.hasOwn(methods, name) &&
        name !== "inspect_webmcp_registration",
      "Invalid, reserved or duplicate tool name.",
    );
    names.add(name);
    check(
      typeof description === "string" &&
        description.trim() &&
        description.length <= 500 &&
        (title === undefined || (typeof title === "string" && title.trim())) &&
        typeof run === "function",
      "Provide a tool description and handler.",
    );
    annotations = snapshot(annotations, "INVALID_CONFIGURATION");
    check(
      typeof annotations?.readOnlyHint === "boolean" &&
        Object.entries(annotations).every(
          ([key, value]) =>
            typeof value === "boolean" &&
            ["readOnlyHint", "untrustedContentHint", "consequentialHint", "debugging"].includes(key),
        ),
      "Invalid tool annotations.",
    );
    inputSchema = snapshot(inputSchema, "INVALID_CONFIGURATION");
    dataSchema = snapshot(dataSchema, "INVALID_CONFIGURATION");
    checkSchema(inputSchema);
    checkSchema(dataSchema);
    return {
      name,
      title: title ?? name,
      description,
      inputSchema,
      annotations: { untrustedContentHint: true, ...annotations },
      outputSchema: toolResponseSchema(name, dataSchema),
      execute: execute(
        name,
        title ?? name,
        (input) => input as ToolPayload,
        run,
        outputBudget,
        timeoutMs,
        options.onActivity,
        () => `tellegen-host-${++sequence}`,
        "abortable",
        options.recordValidatedInput,
      ),
    };
  });
  return { adapter: selected as unknown as TellegenWebMcpAdapter, selection, custom };
}
