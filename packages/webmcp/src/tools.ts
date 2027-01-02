import { contingencyInput, contingencyTools } from "./contingency.js";
import { comparisons, comparisonInput, type ComparisonToolName } from "./comparisons.js";
import type {
  TellegenFileAdapter,
  TellegenPlanningAdapter,
  TellegenStudyAdapter,
  StudyToolName,
  TellegenToolDefinition,
  TellegenToolActivityEvent,
  TellegenDistributionTimeAdapter,
  TellegenWaterAdapter,
  TellegenWebMcpAdapter,
  ToolPayload,
  ToolResponse,
} from "./types.js";
import { TellegenToolError } from "./types.js";
import { responseSchema, schemaErrors } from "./output.js";
import { denied, follow, interruptible, observe, permission, snapshot, type RegisteredCall } from "./guard.js";
import {
  validateSettings,
  validateAnalyzeSensitivity,
  validateApplyCapacityPlan,
  validateEmpty,
  validateFocusNetwork,
  validatePreviewCaseUpdate,
  validateProposeCapacityPlan,
  validateQueryNetwork,
  validateListCases,
  validateSelectCase,
  validateSolveMulticonductor,
  validateSimulateDynamics,
  validateSimulateDistributionTime,
  validateQueryDistributionTime,
  validateResetCase,
  validateUpdateCase,
  validateExportCase,
  validateImportCase,
  validateInspectWater,
  validateQueryWater,
  validateScheduleWater,
  validateSelectWater,
  validateSimulateWater,
  IMPORT_EXTENSIONS,
  MAX_IMPORT_TEXT,
  MAX_TRACE_SAMPLES,
} from "./validation.js";

/** A tool before its output schema is attached. */
type ToolSpec = Omit<TellegenToolDefinition, "outputSchema">;

/** Attach the response envelope schema each tool resolves with. */
function withOutputSchema(tool: ToolSpec): TellegenToolDefinition {
  return { ...tool, outputSchema: responseSchema(tool.name) };
}

export const DEFAULT_OUTPUT_BUDGET = 1_450;
export const DEFAULT_TOOL_TIMEOUT_MS = 120_000;
const MAX_ERROR_LENGTH = 320;

const objectSchema = (
  properties: Record<string, unknown>,
  required: string[] = [],
): Record<string, unknown> => ({
  type: "object",
  properties,
  ...(required.length > 0 ? { required } : {}),
  additionalProperties: false,
});

const targetSchema = objectSchema(
  {
    kind: {
      type: "string",
      enum: ["bus", "branch"],
      description: "Element type.",
    },
    element_id: {
      type: "string",
      description: "Stable element ID returned by query_network.",
    },
  },
  ["kind", "element_id"],
);

const annotations = (readOnlyHint: boolean) => ({
  readOnlyHint,
  untrustedContentHint: true,
});
const ratingDeltaUnits = "Rating change in MW for DC OPF or MVA for SOCWR and AC OPF.";

function safeError(error: unknown, toolName: string): ToolResponse {
  try {
    return errorResponse(error, toolName);
  } catch {
    return { ok: false, error: { code: "TOOL_FAILED", message: "tool execution failed" } };
  }
}

function errorResponse(error: unknown, toolName: string): ToolResponse {
  if (error instanceof TellegenToolError && typeof error.code === "string") {
    return {
      ok: false,
      error: { code: error.code, message: cleanMessage(error.message) },
    };
  }
  if (error instanceof DOMException && error.name === "AbortError") {
    return {
      ok: false,
      error: { code: "CANCELLED", message: "tool execution was cancelled" },
    };
  }
  if (error instanceof DOMException && error.name === "TimeoutError") {
    return {
      ok: false,
      error: { code: "TIMEOUT", message: "tool execution timed out" },
    };
  }
  if (error instanceof Error) {
    const code =
      "code" in error && typeof error.code === "string"
        ? error.code
        : undefined;
    if (code && "stage" in error && typeof error.stage === "string") {
      return {
        ok: false,
        error: {
          code,
          message: cleanMessage(`${error.stage}: ${error.message}`),
        },
      };
    }
    if (Object.hasOwn(comparisons, toolName)) {
      const failure = "failure" in error ? error.failure : undefined;
      if (
        failure &&
        typeof failure === "object" &&
        "operation" in failure &&
        typeof failure.operation === "string" &&
        "stage" in failure &&
        typeof failure.stage === "string"
      ) {
        return {
          ok: false,
          error: {
            code: code ?? "STUDY_ENGINE_FAILURE",
            message: cleanMessage(
              `${failure.operation} (${failure.stage}): ${error.message}`,
            ),
          },
        };
      }
      if (code)
        return {
          ok: false,
          error: { code, message: cleanMessage(error.message) },
        };
    }
  }
  const message =
    error instanceof Error ? error.message : "tool execution failed";
  return {
    ok: false,
    error: { code: "TOOL_FAILED", message: cleanMessage(message) },
  };
}

function cleanMessage(message: string): string {
  const cleaned = message.replace(/[\u0000-\u001f\u007f]+/g, " ").trim();
  return cleaned.length <= MAX_ERROR_LENGTH
    ? cleaned
    : `${cleaned.slice(0, MAX_ERROR_LENGTH - 1)}…`;
}

function withinBudget(
  response: ToolResponse,
  outputBudget: number,
  detach = false,
): ToolResponse {
  let serialized: string;
  try {
    serialized = JSON.stringify(response);
  } catch {
    return {
      ok: false,
      error: {
        code: "INVALID_OUTPUT",
        message: "tool returned a value that is not JSON serializable",
      },
    };
  }
  if (serialized.length <= outputBudget)
    return detach ? JSON.parse(serialized) as ToolResponse : response;
  return {
    ok: false,
    error: {
      code: "OUTPUT_TOO_LARGE",
      message: `tool output exceeded ${outputBudget} characters; narrow the query or lower its limit`,
    },
  };
}

function copyPrimitive(
  target: ToolPayload,
  source: ToolPayload,
  key: string,
): void {
  const value = source[key];
  if (
    value === null ||
    typeof value === "string" ||
    typeof value === "boolean" ||
    (typeof value === "number" && Number.isFinite(value))
  ) {
    target[key] = value;
  }
}

/**
 * A mutation has already committed when an adapter marked `commit-aware`
 * resolves. If
 * its detailed payload is too large or not serializable, report a bounded
 * success instead of claiming that the mutation failed.
 */
function committedSuccess(
  toolName: string,
  result: ToolPayload,
  outputBudget: number,
): ToolResponse {
  const summary: ToolPayload = {
    completed: true,
    output_truncated: true,
  };
  if (toolName.includes("study")) {
    for (const key of [
      "id",
      "revision",
      "experiment",
      "active_goal",
      "inspected_state",
      "recommended_state",
      "applied_state",
    ])
      copyPrimitive(summary, result, key);
  } else if (toolName === "propose_capacity_plan") {
    copyPrimitive(summary, result, "proposal_id");
    copyPrimitive(summary, result, "revision");
    copyPrimitive(summary, result, "exact_solves");
  } else if (toolName === "apply_capacity_plan") {
    copyPrimitive(summary, result, "undo_job_id");
    copyPrimitive(summary, result, "proposal_id");
    copyPrimitive(summary, result, "revision");
    copyPrimitive(summary, result, "exact_phi");
    const applied = result.applied;
    if (Array.isArray(applied)) summary.applied_count = applied.length;
  } else if (toolName === "update_case" || toolName === "reset_case") {
    copyPrimitive(summary, result, "revision");
    copyPrimitive(summary, result, "formulation");
  } else if (toolName.includes("settings") || toolName === "run_calculation") {
    for (const key of [
      "settings_revision",
      "revision",
      "case_id",
      "calculation",
    ])
      copyPrimitive(summary, result, key);
  } else if (toolName === "focus_network" || toolName === "select_case") {
    copyPrimitive(summary, result, "revision");
    copyPrimitive(summary, result, "case_id");
    copyPrimitive(summary, result, "state_id");
  }
  const compact = withinBudget({ ok: true, data: summary }, outputBudget);
  if (compact.ok) return compact;
  if (toolName === "apply_capacity_plan" && typeof summary.undo_job_id === "string") {
    for (const field of ["proposal_id", "applied_count", "exact_phi", "revision"]) {
      delete summary[field];
      const receipt = withinBudget({ ok: true, data: summary }, outputBudget);
      if (receipt.ok) return receipt;
    }
  }
  return { ok: true, data: { completed: true, output_truncated: true } };
}

function snapshotResult(toolName: string, result: ToolPayload): ToolPayload {
  try {
    return snapshot(result, "INVALID_OUTPUT");
  } catch (error) {
    // Invalid optional details cannot erase a committed Undo ID.
    if (toolName !== "apply_capacity_plan" || !result ||
      ![Object.prototype, null].includes(Object.getPrototypeOf(result))) throw error;
    const field = (key: string) => {
      const entry = Object.getOwnPropertyDescriptor(result, key);
      return entry?.enumerable ? entry.value : undefined;
    };
    const undo = field("undo_job_id");
    if (typeof undo !== "string") throw error;
    const receipt: ToolPayload = { completed: true, output_truncated: true, undo_job_id: undo };
    const revision = field("revision");
    if (typeof revision === "string") receipt.revision = revision;
    return receipt;
  }
}

export function execute<T>(
  toolName: string,
  title: string,
  validate: (input: unknown) => T,
  run: (input: T, signal: AbortSignal) => Promise<ToolPayload> | ToolPayload,
  outputBudget: number,
  timeoutMs: number,
  onActivity: ((event: TellegenToolActivityEvent) => void) | undefined,
  nextActivityId: () => string,
  completion: "abortable" | "commit-aware" = "abortable",
  recordValidatedInput = false,
): TellegenToolDefinition["execute"] {
  return async (input, options?: RegisteredCall) => {
    const scope = options?.scope;
    const id = nextActivityId();
    const startedAt = Date.now();
    void observe(onActivity, { type: "started", id, toolName, title, startedAt });
    let response: ToolResponse;
    let recordedInput: ToolPayload | undefined;
    let grant: AbortSignal | undefined;
    let revocation: AbortSignal | undefined;
    let committed = false;
    const parentSignal = follow(options?.signal);
    const controller = new AbortController();
    const signal = controller.signal;
    // Caller cancellation alone cannot undo a committed mutation. Revocation,
    // teardown and deadlines must still interrupt a pending adapter or prompt.
    const stop = new AbortController();
    const cancel = () => {
      const reason = parentSignal?.reason;
      controller.abort(
        reason instanceof DOMException && reason.name === "TimeoutError"
          ? reason
          : new DOMException("tool execution was cancelled", "AbortError"),
      );
    };
    const interrupt = (error: Error) => {
      stop.abort(error);
      controller.abort(error);
    };
    const revoke = () => interrupt(denied());
    const dispose = () => interrupt(new DOMException("tool registration ended", "AbortError"));
    const mutation = completion === "commit-aware";
    const delivery = mutation && !scope?.authorize ? stop.signal : signal;
    let registration = scope?.registration !== scope?.lifecycle ? follow(scope?.registration) : undefined;
    if (parentSignal?.aborted) cancel();
    else parentSignal?.addEventListener("abort", cancel, { once: true });
    if (scope?.lifecycle.aborted || scope?.registration.aborted) dispose();
    else {
      scope?.lifecycle.addEventListener("abort", dispose, { once: true });
      registration?.addEventListener("abort", dispose, { once: true });
    }
    const timer = setTimeout(
      () => interrupt(new DOMException("tool execution timed out", "TimeoutError")),
      timeoutMs,
    );
    try {
      try {
        signal.throwIfAborted();
        if (scope?.authorize) {
          input = snapshot(input === undefined ? {} : input, "INVALID_INPUT");
          if (schemaErrors(scope.inputSchema, input).length)
            throw new TellegenToolError("INVALID_INPUT", "Arguments do not match the input schema.");
        }
        const validated = validate(input);
        if (scope?.authorize) {
          const start = permission(scope.authorize, {
            toolName,
            input: input as ToolPayload,
            phase: "start",
            signal,
          });
          grant = start instanceof AbortSignal ? start : await start;
          revocation = follow(grant);
          if (revocation.aborted) revoke();
          else revocation.addEventListener("abort", revoke, { once: true });
          if (scope.registration.aborted) dispose();
        }
        if (recordValidatedInput)
          try {
            const text = JSON.stringify(input);
            if (text.length <= 16_384) recordedInput = JSON.parse(text) as ToolPayload;
          } catch {
            // A non-JSON request to a legacy adapter is omitted from the journal.
          }
        if (parentSignal?.aborted) cancel();
        signal.throwIfAborted();
        // Withdrawal cancels approval. Once Apply starts it may consume its
        // own proposal. The grant, deadline and host lifetime still apply.
        if (mutation && (!scope?.authorize || toolName === "apply_capacity_plan")) {
          registration?.removeEventListener("abort", dispose);
          registration = undefined;
        }
        const work = run(validated, signal);
        const result = await interruptible(
          delivery,
          mutation && scope?.authorize
            ? Promise.resolve(work).then((value) => {
                committed = true;
                return value;
              })
            : work,
        );
        const data = scope?.strict ? snapshotResult(toolName, result) : result;
        response = withinBudget({ ok: true, data }, outputBudget, !!scope?.authorize);
        if (!response.ok && completion === "commit-aware")
          response = committedSuccess(toolName, data, outputBudget);
        if (scope?.strict && schemaErrors(scope.outputSchema, response).length)
          throw new TellegenToolError("INVALID_OUTPUT", "Result does not match the output schema.");
      } catch (error) {
        response = withinBudget(safeError(error, toolName), outputBudget);
      }
      if (grant && scope?.authorize) {
        const finish = permission(scope.authorize, {
          toolName,
          input: input as ToolPayload,
          phase: "finish",
          signal,
        });
        const current = finish instanceof AbortSignal ? finish : await finish;
        if (current !== grant || grant.aborted) throw denied();
      }
      if (parentSignal?.aborted) cancel();
      if (registration?.aborted || scope?.lifecycle.aborted) dispose();
      delivery.throwIfAborted();
    } catch (error) {
      recordedInput = undefined;
      response = withinBudget(safeError(error, toolName), outputBudget);
    } finally {
      clearTimeout(timer);
      parentSignal?.removeEventListener("abort", cancel);
      scope?.lifecycle.removeEventListener("abort", dispose);
      registration?.removeEventListener("abort", dispose);
      revocation?.removeEventListener("abort", revoke);
    }
    const callerCancelled = parentSignal?.aborted;
    if (!scope?.lifecycle.aborted)
      void observe(onActivity, {
        type: "finished",
        id,
        toolName,
        title,
        startedAt,
        finishedAt: Date.now(),
        ...(recordedInput ? { input: recordedInput } : {}),
        response: scope?.authorize ? snapshot(response, "INVALID_OUTPUT") : response,
        ...(callerCancelled ? { callerCancelled } : {}),
        ...(committed && callerCancelled && !grant?.aborted ? { committed: true } : {}),
      });
    // A synchronous activity observer can revoke access or cancel the call.
    const cancelledDuringActivity = !callerCancelled && parentSignal?.aborted && delivery === signal;
    if (scope?.lifecycle.aborted || registration?.aborted || cancelledDuringActivity)
      return safeError(new DOMException("registration ended", "AbortError"), toolName);
    return grant?.aborted ? safeError(denied(), toolName) : response;
  };
}

export interface CreateTellegenToolsOptions {
  outputBudget?: number;
  timeoutMs?: number;
  onActivity?: (event: TellegenToolActivityEvent) => void;
  /** Include a bounded copy of validated requests in completed activity events. */
  recordValidatedInput?: boolean;
}

export function executionLimits(options: CreateTellegenToolsOptions): {
  outputBudget: number;
  timeoutMs: number;
} {
  const outputBudget = options.outputBudget ?? DEFAULT_OUTPUT_BUDGET;
  const timeoutMs = options.timeoutMs ?? DEFAULT_TOOL_TIMEOUT_MS;
  if (
    !Number.isInteger(outputBudget) ||
    outputBudget < 256 ||
    outputBudget > 1_500
  ) {
    throw new TellegenToolError(
      "INVALID_CONFIGURATION",
      "outputBudget must be an integer from 256 to 1500",
    );
  }
  if (!Number.isInteger(timeoutMs) || timeoutMs < 1 || timeoutMs > 300_000) {
    throw new TellegenToolError(
      "INVALID_CONFIGURATION",
      "timeoutMs must be an integer from 1 to 300000",
    );
  }
  return { outputBudget, timeoutMs };
}

/** Build plain tool descriptors that can be registered in a tab or invoked by a headless test. */
export function createTellegenTools(
  adapter: TellegenWebMcpAdapter,
  options: CreateTellegenToolsOptions = {},
): TellegenToolDefinition[] {
  const { outputBudget, timeoutMs } = executionLimits(options);
  let activitySequence = 0;
  const nextActivityId = () => `tellegen-tool-${++activitySequence}`;
  const tracked = <T>(
    name: string,
    title: string,
    validate: (input: unknown) => T,
    run: (input: T, signal: AbortSignal) => Promise<ToolPayload> | ToolPayload,
    completion: "abortable" | "commit-aware" = "abortable",
    minTimeoutMs = 0,
  ) =>
    execute(
      name,
      title,
      validate,
      run,
      outputBudget,
      Math.max(timeoutMs, minTimeoutMs),
      options.onActivity,
      nextActivityId,
      completion,
      options.recordValidatedInput,
    );

  const caseTools: ToolSpec[] = adapter.cases
    ? [
        {
          name: "list_cases",
          title: "List available cases",
          description:
            "List configured and imported cases, including unavailable cases and their reported reasons. Returns stable case IDs, the displayed revision, and a pagination offset for select_case.",
          inputSchema: objectSchema({
            offset: {
              type: "integer",
              minimum: 0,
              maximum: 100000,
              description:
                "Pagination offset. Defaults to 0; use next_offset from the previous result.",
            },
            limit: {
              type: "integer",
              minimum: 1,
              maximum: 20,
              description: "Maximum cases. Defaults to 10.",
            },
          }),
          execute: tracked(
            "list_cases",
            "List available cases",
            validateListCases,
            (input, signal) => adapter.cases!.listCases(input, signal),
          ),
          annotations: annotations(true),
        },
        {
          name: "select_case",
          title: "Switch network case",
          description:
            "Show a case from list_cases using the same controls as the case tabs. Leaves saved Studies intact and exits historical inspection. Changes the view only; no proposal approval is required.",
          inputSchema: objectSchema(
            {
              case_id: {
                type: "string",
                description: "Case ID from list_cases.",
              },
              expected_revision: {
                type: "string",
                description:
                  "Optional revision from list_cases, checked before selection.",
              },
            },
            ["case_id"],
          ),
          execute: tracked(
            "select_case",
            "Switch network case",
            validateSelectCase,
            (input, signal) => adapter.cases!.selectCase(input, signal),
            "commit-aware",
          ),
          annotations: annotations(false),
        },
      ]
    : [];
  const mcTools: ToolSpec[] = adapter.solveMulticonductorPowerFlow
    ? [
        {
          name: "solve_multiconductor_pf",
          title: "Solve distribution",
          description:
            "Solve the displayed multiconductor power flow with prescribed demand and source voltages. Replaces the result without optimizing dispatch. Report convergence, KCL residual and any load model modification. On success use the new revision with query_network for bus terminal_values in V and A.",
          inputSchema: objectSchema(
            {
              case_id: {
                type: "string",
                description: "Case ID from inspect_case.",
              },
              expected_revision: {
                type: "string",
                description: "Displayed revision from inspect_case.",
              },
              max_iterations: {
                type: "integer",
                minimum: 1,
                maximum: 10000,
                description:
                  "Iteration limit; omitted uses the selected case defaults (engine default 100).",
              },
            },
            ["case_id", "expected_revision"],
          ),
          execute: tracked(
            "solve_multiconductor_pf",
            "Solve distribution",
            validateSolveMulticonductor,
            (input, signal) =>
              adapter.solveMulticonductorPowerFlow!(input, signal),
            "commit-aware",
          ),
          annotations: annotations(false),
        },
      ]
    : [];
  const settingsTitles = {
    inspect: "Inspect settings",
    update: "Update settings",
    reset: "Reset settings",
    run: "Run calculation",
  } as const;
  const settingsTools: ToolSpec[] = adapter.settings
    ? (["inspect", "update", "reset", "run"] as const).map((action) => ({
        name: action === "run" ? "run_calculation" : `${action}_settings`,
        title: settingsTitles[action],
        description:
          action === "inspect"
            ? "Inspect selected and accepted calculation settings or browser display preferences. Use field to inspect one setting descriptor. Returns settings_revision."
            : action === "run"
              ? "Run the selected calculation. Use case_id, revision (as expected_revision) and settings_revision from inspect_settings. Failure retains the preceding result."
              : "Validate all requested settings before updating or resetting any of them. Use run_calculation to calculate with the new case settings. Calculation settings belong to the case. Display preferences belong to this browser.",
        inputSchema: objectSchema(
          {
            scope: {
              type: "string",
              enum: action === "run" ? ["calculation"] : ["calculation", "display"],
              description: action === "run"
                ? "Use the selected calculation settings."
                : "Calculation settings for the selected case, or preferences for this browser. Defaults to calculation.",
            },
            case_id: {
              type: "string",
              description:
                "Case ID from inspect_settings; required for calculation mutations.",
            },
            expected_revision: {
              type: "string",
              description:
                "Current displayed case revision; required for calculation mutations.",
            },
            settings_revision: {
              type: "integer",
              minimum: 0,
              description:
                "Revision returned by inspect_settings; required for all mutations.",
            },
            ...(action === "update" || action === "reset"
              ? {
                  calculation: {
                    type: "string",
                    description: "Calculation to select.",
                  },
                }
              : {}),
            ...(action === "inspect"
              ? {
                  field: {
                    type: "string",
                    description: "Inspect one setting, including units, default and constraints.",
                  },
                }
              : {}),
            ...(action === "update"
              ? {
                  patch: {
                    type: "object",
                    maxProperties: 24,
                    description: "Values to change. Invalid input rejects the entire update.",
                  },
                }
              : {}),
          },
          action === "inspect"
            ? []
            : action === "update"
              ? ["settings_revision", "patch"]
              : action === "run"
                ? ["case_id", "expected_revision", "settings_revision"]
                : ["settings_revision"],
        ),
        execute: tracked(
          action === "run" ? "run_calculation" : `${action}_settings`,
          settingsTitles[action],
          (input) => validateSettings(input, action),
          (input, signal) => adapter.settings!(input, signal),
          action === "inspect" ? "abortable" : "commit-aware",
        ),
        annotations: annotations(action === "inspect"),
      }))
    : [];
  const dynamicsTools: ToolSpec[] = adapter.simulateDynamics
    ? [
        {
          name: "simulate_dynamics",
          title: "Simulate dynamics",
          description:
            "RMS (electromechanical) simulation of the displayed case with its PSS/E .dyr data after events: faults, line faults cleared by opening the line, trips and load steps. Returns a screening verdict (stable, loss_of_synchronism, island_runaway, not_settled) against tellegen's stated criteria, the centre-of-inertia frequency nadir and RoCoF, rotor angle separation and voltage recovery. Not a planning assessment: no protection or UFLS is modelled. Does not change the case. Buses are numbers, branches from-to#circuit, units bus#id.",
          inputSchema: objectSchema(
            {
              case_id: {
                type: "string",
                description: "Case ID from inspect_case.",
              },
              expected_revision: {
                type: "string",
                description: "Displayed revision from inspect_case.",
              },
              events: {
                type: "array",
                minItems: 1,
                maxItems: 16,
                items: {
                  type: "object",
                  required: ["kind", "at_s"],
                  properties: {
                    kind: {
                      type: "string",
                      enum: [
                        "bus_fault",
                        "line_fault",
                        "branch_trip",
                        "generator_trip",
                        "load_change",
                      ],
                    },
                    at_s: {
                      type: "number",
                      minimum: 0,
                      description: "Event time, s.",
                    },
                    bus: {
                      type: "integer",
                      description: "Bus number (bus_fault, load_change).",
                    },
                    branch: {
                      type: "string",
                      pattern: "^\\d+-\\d+(#\\w+)?$",
                      description:
                        "from-to or from-to#circuit (line_fault, branch_trip).",
                    },
                    near_bus: {
                      type: "integer",
                      description:
                        "line_fault: the end the fault sits next to.",
                    },
                    unit: {
                      type: "string",
                      pattern: "^\\d+(#\\w+)?$",
                      description: "bus or bus#id (generator_trip).",
                    },
                    clear_after_s: {
                      type: "number",
                      minimum: 0.001,
                      description: "Faults: clearing time, s (default 0.1).",
                    },
                    x_pu: {
                      type: "number",
                      minimum: 0,
                      description:
                        "bus_fault reactance, system pu (default 1e-4).",
                    },
                    r_pu: {
                      type: "number",
                      minimum: 0,
                      description:
                        "bus_fault resistance, system pu (default 0).",
                    },
                    scale: {
                      type: "number",
                      minimum: 0,
                      maximum: 10,
                      description: "load_change: factor on the bus load.",
                    },
                  },
                },
              },
              t_end_s: {
                type: "number",
                minimum: 0.1,
                maximum: 60,
                description: "Run length, s (default 20).",
              },
              dt_s: {
                type: "number",
                enum: [0.001, 0.0025, 0.005],
                description: "Integration step, s (default 0.0025).",
              },
              load_model: {
                type: "string",
                enum: [
                  "power_flow",
                  "constant_impedance",
                  "constant_current",
                  "constant_power",
                ],
              },
              channels: {
                type: "array",
                maxItems: 4,
                items: {
                  type: "string",
                  pattern:
                    "^(coi:f|f:\\d+|vm:\\d+|omega:\\d+(#\\w+)?|dcoi:\\d+(#\\w+)?|pl:\\d+)$",
                },
                description: "Traces to return (with trace_points > 0).",
              },
              trace_points: {
                type: "integer",
                minimum: 0,
                maximum: MAX_TRACE_SAMPLES,
                description: `Samples per trace (default 0); channels × trace_points at most ${MAX_TRACE_SAMPLES}. Each trace is {t_s, v}: its lowest and highest samples, the samples around each event and per-bucket min/max, at their own times.`,
              },
              show_in_app: {
                type: "boolean",
                description:
                  "Show the run in the Dynamics panel (default true).",
              },
            },
            ["case_id", "expected_revision", "events"],
          ),
          execute: tracked(
            "simulate_dynamics",
            "Simulate dynamics",
            validateSimulateDynamics,
            (input, signal) => adapter.simulateDynamics!(input, signal),
            "abortable",
          ),
          annotations: annotations(true),
        },
      ]
    : [];
  const timeTools: ToolSpec[] = adapter.distributionTime
    ? createDistributionTimeTools(adapter.distributionTime, tracked)
    : [];
  const fileTools: ToolSpec[] = adapter.files
    ? createFileTools(adapter.files, tracked)
    : [];
  const waterTools: ToolSpec[] = adapter.water
    ? createWaterTools(adapter.water, tracked)
    : [];
  const tools: ToolSpec[] = [
    ...settingsTools,
    ...caseTools,
    ...(Object.keys(comparisons) as ComparisonToolName[]).filter(name => name === "save_analysis" ? !!adapter.saveAnalysis : !!adapter.comparison).map(name => {
      const spec = comparisons[name];
      return {
        name, title:spec.title, description:spec.description, inputSchema:spec.schema,
        execute:tracked(name,spec.title,input=>comparisonInput(name,input),(input,signal)=>
          name === "save_analysis" ? adapter.saveAnalysis!(input,signal) : adapter.comparison!(name,input,signal),
          spec.readOnly ? "abortable" : "commit-aware"),
        annotations:annotations(spec.readOnly)
      };
    }),
    ...fileTools,
    ...mcTools,
    ...dynamicsTools,
    ...timeTools,
    ...waterTools,
    {
      name: "inspect_case",
      title: "Inspect network",
      description:
        "Inspect the displayed network, including a saved Study state when one is shown. Returns case, state, formulation, units, and revision. Saved states are read-only; select_case returns to the editable case.",
      inputSchema: objectSchema({}),
      execute: tracked(
        "inspect_case",
        "Inspect network",
        validateEmpty,
        (_input, signal) => adapter.inspectCase(signal),
      ),
      annotations: annotations(true),
    },
    {
      name: "query_network",
      title: "Query network elements",
      description:
        "Read the displayed case or saved state. Use inspect_case for case_id and revision. For balanced branches rank by loading and request loading_state and rating_source. Only violation means overloaded. At-limit includes rounding tolerance. For multiconductor buses request terminal_values. Use element_ids and fields for details. If next_offset is present, pass it as offset with the same query and expected_revision.",
      inputSchema: objectSchema(
        {
          case_id: {
            type: "string",
            description: "Active case ID from inspect_case.",
          },
          element_kind: {
            type: "string",
            enum: ["bus", "branch"],
            description: "Element type.",
          },
          offset: {type:"integer",minimum:0,description:"Use next_offset to continue."},
          expected_revision: {type:"string",description:"Pass the previous page's revision to guard the ordering."},
          fields: {type:"array",items:{type:"string"},maxItems:24,description:"Return these plus element_id. Try flow_mw, loading, loading_state and rating_source on balanced branches, or terminal_values on distribution buses."},
          element_ids: {
            type: "array",
            items: { type: "string" },
            maxItems: 10,
            description:
              "Specific stable IDs to return. Omit to rank elements.",
          },
          sort_by: {
            type: "string",
            enum: [
              "id",
              "demand_mw",
              "generation_mw",
              "price",
              "voltage_pu",
              "voltage_v",
              "loading",
              "flow_mw",
              "rating_mw",
            ],
            description:
              "Defaults to demand_mw for buses, loading for balanced branches and id for distribution branches. voltage_v ranks peak terminal voltage per bus.",
          },
          direction: {
            type: "string",
            enum: ["asc", "desc"],
            description: "Sort direction. Defaults to desc.",
          },
          limit: {
            type: "integer",
            minimum: 1,
            maximum: 10,
            description: "Maximum rows. Defaults to 5.",
          },
        },
        ["case_id", "element_kind"],
      ),
      execute: tracked(
        "query_network",
        "Query network elements",
        validateQueryNetwork,
        (input, signal) => adapter.queryNetwork(input, signal),
      ),
      annotations: annotations(true),
    },
    ...(adapter.contingency
      ? contingencyTools.map((tool) => ({
          ...tool,
          execute: tracked(
            tool.name,
            tool.title,
            (input) => contingencyInput(tool, input),
            (input, signal) => adapter.contingency!(input, signal),
          ),
          annotations: annotations(true),
        }))
      : []),
    {
      name: "analyze_sensitivity",
      title: "Analyze sensitivity",
      description:
        "Compute the displayed formulation's LMP sensitivity for one bus demand or branch rating and return the largest responses. Leaves the visible selection unchanged.",
      inputSchema: objectSchema(
        {
          case_id: {
            type: "string",
            description: "Active case ID from inspect_case.",
          },
          target: targetSchema,
          limit: {
            type: "integer",
            minimum: 1,
            maximum: 8,
            description: "Maximum response rows. Defaults to 5.",
          },
        },
        ["case_id", "target"],
      ),
      execute: tracked(
        "analyze_sensitivity",
        "Analyze sensitivity",
        validateAnalyzeSensitivity,
        (input, signal) => adapter.analyzeSensitivity(input, signal),
      ),
      annotations: annotations(true),
    },
    {
      name: "focus_network",
      title: "Focus network element",
      description:
        "Focus a bus or branch in the tellegen interface and load its computed sensitivity view. The returned result reflects the interface after the selection has settled.",
      inputSchema: objectSchema(
        {
          case_id: {
            type: "string",
            description: "Active case ID from inspect_case.",
          },
          target: targetSchema,
        },
        ["case_id", "target"],
      ),
      execute: tracked(
        "focus_network",
        "Focus network element",
        validateFocusNetwork,
        (input, signal) => adapter.focusNetwork(input, signal),
        "commit-aware",
      ),
      annotations: annotations(false),
    },
    {
      name: "preview_case_update",
      title: "Preview case update",
      description:
        "Predict objective and locational marginal price (LMP) changes for bounded demand or branch rating edits at the current formulation. Leaves the case and visible interface unchanged and requires the current revision.",
      inputSchema: objectSchema(
        {
          case_id: {
            type: "string",
            description: "Active case ID from inspect_case.",
          },
          expected_revision: {
            type: "string",
            description:
              "Current revision from inspect_case; protects against stale analysis.",
          },
          mode: {
            type: "string",
            enum: ["set", "increment"],
            description:
              "Set final deltas or add to existing deltas. Defaults to set.",
          },
          demand: {
            type: "array",
            maxItems: 24,
            description: "Bus demand delta edits in MW from the base case.",
            items: objectSchema(
              {
                bus_id: {
                  type: "string",
                  description: "Stable bus ID from query_network.",
                },
                delta_mw: {
                  type: "number",
                  description: "Demand delta in MW.",
                },
              },
              ["bus_id", "delta_mw"],
            ),
          },
          ratings: {
            type: "array",
            maxItems: 24,
            description: "Branch rating edits relative to the base case.",
            items: objectSchema(
              {
                branch_id: {
                  type: "string",
                  description: "Stable branch ID from query_network.",
                },
                delta_mw: {
                  type: "number",
                  description: ratingDeltaUnits,
                },
              },
              ["branch_id", "delta_mw"],
            ),
          },
          limit: {
            type: "integer",
            minimum: 1,
            maximum: 8,
            description:
              "Maximum predicted locational marginal price (LMP) changes. Defaults to 5.",
          },
        },
        ["case_id", "expected_revision"],
      ),
      execute: tracked(
        "preview_case_update",
        "Preview case update",
        validatePreviewCaseUpdate,
        (input, signal) => adapter.previewCaseUpdate(input, signal),
      ),
      annotations: annotations(true),
    },
    {
      name: "update_case",
      title: "Apply case edits",
      description:
        "Set or increment demand and branch-rating changes together, optionally choose a formulation, and recalculate the operating point. The app displays the edits and result together after the calculation succeeds. Requires the current case revision.",
      inputSchema: objectSchema(
        {
          case_id: {
            type: "string",
            description: "Active case ID from inspect_case.",
          },
          expected_revision: {
            type: "string",
            description:
              "Current revision from inspect_case. The tool rejects edits if the case has changed.",
          },
          mode: {
            type: "string",
            enum: ["set", "increment"],
            description:
              "Set final deltas or add to existing deltas. Defaults to set.",
          },
          demand: {
            type: "array",
            maxItems: 24,
            description: "Bus demand delta edits in MW from the base case.",
            items: objectSchema(
              {
                bus_id: {
                  type: "string",
                  description: "Stable bus ID from query_network.",
                },
                delta_mw: {
                  type: "number",
                  description: "Demand delta in MW.",
                },
              },
              ["bus_id", "delta_mw"],
            ),
          },
          ratings: {
            type: "array",
            maxItems: 24,
            description: "Branch rating edits relative to the base case.",
            items: objectSchema(
              {
                branch_id: {
                  type: "string",
                  description: "Stable branch ID from query_network.",
                },
                delta_mw: {
                  type: "number",
                  description: ratingDeltaUnits,
                },
              },
              ["branch_id", "delta_mw"],
            ),
          },
          formulation: {
            type: "string",
            description: "Available formulation ID shown by inspect_case.",
          },
        },
        ["case_id", "expected_revision"],
      ),
      execute: tracked(
        "update_case",
        "Apply case edits",
        validateUpdateCase,
        (input, signal) => adapter.updateCase(input, signal),
        "commit-aware",
      ),
      annotations: annotations(false),
    },
    {
      name: "reset_case",
      title: "Clear case edits",
      description:
        "Clear demand and branch-rating edits, recalculate the operating point with the current formulation, and display the result. Requires the current case revision.",
      inputSchema: objectSchema(
        {
          case_id: {
            type: "string",
            description: "Active case ID from inspect_case.",
          },
          expected_revision: {
            type: "string",
            description:
              "Current revision from inspect_case. The tool rejects edits if the case has changed.",
          },
        },
        ["case_id", "expected_revision"],
      ),
      execute: tracked(
        "reset_case",
        "Clear case edits",
        validateResetCase,
        (input, signal) => adapter.resetCase(input, signal),
        "commit-aware",
      ),
      annotations: annotations(false),
    },
  ];
  return tools.map(withOutputSchema);
}

type Tracked = <T>(
  name: string,
  title: string,
  validate: (input: unknown) => T,
  run: (input: T, signal: AbortSignal) => Promise<ToolPayload> | ToolPayload,
  completion?: "abortable" | "commit-aware",
  /** A floor on the call's timeout, for runs that take minutes. */
  minTimeoutMs?: number,
) => TellegenToolDefinition["execute"];

/** Water simulations and schedules on large networks take minutes: they
 * get the longest call the tool contract allows, as Study tools do. A run
 * cut off there is stopped, not lost: the app keeps what it computed. */
const WATER_RUN_TIMEOUT_MS = 300_000;

const MAX_IMPORT_TEXT_LENGTH = MAX_IMPORT_TEXT;

/** The water tools' names: registered together, and only while the host's
 * water adapter says water is available. */
/** The tools that come and go with OpenDSS time simulation. */
export const DISTRIBUTION_TIME_TOOL_NAMES: readonly string[] = [
  "simulate_distribution_time",
  "query_distribution_time",
];

function createDistributionTimeTools(
  time: TellegenDistributionTimeAdapter,
  tracked: Tracked,
): ToolSpec[] {
  const caseId = { type: "string", description: "Case ID from inspect_case." };
  const revision = {
    type: "string",
    description: "Displayed revision from inspect_case.",
  };
  const limit = {
    type: "number",
    exclusiveMinimum: 0,
    exclusiveMaximum: 2,
  };
  return [
    {
      name: "simulate_distribution_time",
      title: "Simulate distribution over time",
      description:
        "Run the OpenDSS daily, yearly, duty-cycle or time study of the displayed distribution case: loads follow their schedules, everything else stays fixed. Reads the original script, so edited loads are ignored. Returns load voltage extremes, energy, feeder losses and time outside the limits. A call after a shortened run goes on from its last step; after a finished run it starts again.",
      inputSchema: objectSchema(
        {
          case_id: caseId,
          expected_revision: revision,
          max_steps: {
            type: "integer",
            minimum: 1,
            description: "Most steps to solve in this call. Defaults to all that remain.",
          },
          lower_limit_pu: {
            ...limit,
            description:
              "Lower voltage limit, per unit of rated. Limits stay set in the panel. Defaults to those set there.",
          },
          upper_limit_pu: {
            ...limit,
            description: "Upper voltage limit, per unit of rated.",
          },
          controls_off: {
            type: "boolean",
            description:
              "Run a script that leaves its automatic controls on without them. Tell the person, since results can differ from OpenDSS.",
          },
        },
        ["case_id", "expected_revision"],
      ),
      execute: tracked(
        "simulate_distribution_time",
        "Simulate distribution over time",
        validateSimulateDistributionTime,
        (input, signal) => time.simulate(input, signal),
        "abortable",
      ),
      annotations: annotations(false),
    },
    {
      name: "query_distribution_time",
      title: "Query a distribution time run",
      description:
        "Read bus voltages from the displayed case's time simulation, per unit of rated, each phase to its neutral. Without time_s, each bus's lowest and highest over the run and when. With time_s, every phase at the last step at or before it. Ranks buses, lowest voltage first, unless bus_ids names them.",
      inputSchema: objectSchema(
        {
          case_id: caseId,
          expected_revision: revision,
          bus_ids: {
            type: "array",
            items: { type: "string" },
            minItems: 1,
            maxItems: 10,
            description: "Buses to read. Omit to rank all.",
          },
          time_s: {
            type: "number",
            minimum: 0,
            description: "Simulated time, s.",
          },
          sort_by: {
            type: "string",
            enum: ["lowest_pu", "highest_pu", "outside_s"],
            description:
              "Worst first: lowest or highest voltage, or the time outside the limits over the whole run.",
          },
          limit: {
            type: "integer",
            minimum: 1,
            maximum: 10,
            description: "Maximum rows. Defaults to 5.",
          },
        },
        ["case_id"],
      ),
      execute: tracked(
        "query_distribution_time",
        "Query a distribution time run",
        validateQueryDistributionTime,
        (input, signal) => time.query(input, signal),
      ),
      annotations: annotations(true),
    },
  ];
}

export const WATER_TOOL_NAMES: readonly string[] = [
  "inspect_water_network",
  "query_water_network",
  "simulate_water",
  "optimize_pump_schedule",
  "select_water_element",
];

function createWaterTools(
  water: TellegenWaterAdapter,
  tracked: Tracked,
): ToolSpec[] {
  const caseId = {
    type: "string",
    description: "Water case ID from inspect_water_network.",
  };
  return [
    {
      name: "inspect_water_network",
      title: "Inspect water network",
      description:
        "Describe the displayed EPANET network after the user allows water access. Returns its case ID, element counts, demand, duration and available results.",
      inputSchema: objectSchema({ case_id: caseId }),
      execute: tracked(
        "inspect_water_network",
        "Inspect water network",
        validateInspectWater,
        (input, signal) => water.inspect(input, signal),
      ),
      annotations: { ...annotations(true), untrustedContentHint: true },
    },
    {
      name: "query_water_network",
      title: "Query water network",
      description:
        "Query up to ten nodes or links in the shared network. Read pressure and head in metres, flow in L/s, speed in m/s and electrical power in kW. A missing pressure is null. demand_lps is initial demand, independent of the selected time.",
      inputSchema: objectSchema(
        {
          case_id: caseId,
          element_kind: { type: "string", enum: ["node", "link"] },
          kinds: {
            type: "array",
            maxItems: 3,
            items: {
              type: "string",
              enum: ["junction", "reservoir", "tank", "pipe", "pump", "valve"],
            },
            description: "Element kinds to keep.",
          },
          element_ids: {
            type: "array",
            maxItems: 10,
            items: { type: "string" },
          },
          sort_by: {
            type: "string",
            enum: [
              "id",
              "pressure_m",
              "head_m",
              "demand_lps",
              "flow_lps",
              "velocity_mps",
              "power_kw",
            ],
            description:
              "Nodes: id, pressure_m, head_m, demand_lps. Links: id, flow_lps (absolute), velocity_mps, power_kw.",
          },
          direction: { type: "string", enum: ["asc", "desc"] },
          limit: { type: "integer", minimum: 1, maximum: 10 },
          time_h: {
            type: "number",
            minimum: 0,
            description:
              "Hours from the start; the instant at or before it. Default: the instant shown.",
          },
          run: {
            type: "string",
            enum: ["simulation", "schedule"],
            description: "Default: the run shown.",
          },
        },
        ["case_id", "element_kind"],
      ),
      execute: tracked(
        "query_water_network",
        "Query water network",
        validateQueryWater,
        (input, signal) => water.query(input, signal),
      ),
      annotations: { ...annotations(true), untrustedContentHint: true },
    },
    {
      name: "simulate_water",
      title: "Simulate water network",
      description:
        "Ask the user to confirm a simulation of the shared network. Returns event counts, minimum pressure, maximum flow and tank ranges. Uses the selected method unless overridden. After five minutes the app stops the run and retains completed instants.",
      inputSchema: objectSchema(
        {
          case_id: caseId,
          method: {
            type: "string",
            enum: ["auto", "gga", "content", "nc"],
            description:
              "gga: the global gradient method alone (fastest); auto: with the content model and NC as fallbacks; content (convex, no active control valves) or nc (POUNCE) alone. Omitted: as the app's panel is set.",
          },
        },
        ["case_id"],
      ),
      execute: tracked(
        "simulate_water",
        "Simulate water network",
        validateSimulateWater,
        (input, signal) => water.simulate(input, signal),
        "abortable",
        WATER_RUN_TIMEOUT_MS,
      ),
      // Not read only: it replaces the simulation the app shows.
      annotations: annotations(false),
    },
    {
      name: "optimize_pump_schedule",
      title: "Optimize pump schedule",
      description:
        "Ask the user to confirm a pump schedule for the shared network. NC and NCD use file efficiencies to minimise energy or its cost at the file’s prices per kWh. Cost scheduling rejects peak demand charges. Returns a local solution, per-pump energy and an optional lower bound. Tank recovery requires final levels at or above the initial levels.",
      inputSchema: objectSchema(
        {
          case_id: caseId,
          variable_speed_pumps: {
            type: "array",
            maxItems: 32,
            items: {
              type: "object",
              required: ["pump", "min", "max"],
              properties: {
                pump: { type: "string" },
                min: { type: "number", exclusiveMinimum: 0, maximum: 3 },
                max: { type: "number", exclusiveMinimum: 0, maximum: 3 },
              },
            },
            description:
              "Multipliers of each pump's speed at the start of a period. Defaults to 0.5 through 1.2 on all pumps. Unlisted pumps keep that period's speed. Scheduling samples timed controls at period starts and skips pressure and tank-level switches and [RULES].",
          },
          minimize: { type: "string", enum: ["energy", "cost"] },
          min_pressure_m: {
            type: "number",
            description:
              "Pressure floor at every junction drawing water, m (default 0). Junctions without demand have none.",
          },
          tanks_recover: {
            type: "boolean",
            description: "Tanks finish at or above their initial levels (default true).",
          },
          formulation: { type: "string", enum: ["nc", "ncd"] },
          lower_bound: {
            type: "boolean",
            description: "Also compute the relaxation's bound (default true).",
          },
        },
        ["case_id"],
      ),
      execute: tracked(
        "optimize_pump_schedule",
        "Optimize pump schedule",
        validateScheduleWater,
        (input, signal) => water.schedule(input, signal),
        "abortable",
        WATER_RUN_TIMEOUT_MS,
      ),
      // Not read only: it replaces the schedule the app shows.
      annotations: annotations(false),
    },
    {
      name: "select_water_element",
      title: "Select water element",
      description:
        "Ask the user to select a node or link of the shared network on the map or diagram.",
      inputSchema: objectSchema(
        {
          case_id: caseId,
          element_kind: { type: "string", enum: ["node", "link"] },
          element_id: { type: "string" },
        },
        ["case_id", "element_kind", "element_id"],
      ),
      execute: tracked(
        "select_water_element",
        "Select water element",
        validateSelectWater,
        (input, signal) => water.select(input, signal),
      ),
      // Not read only, as select_case: it changes the selection shown.
      annotations: annotations(false),
    },
  ];
}

function createFileTools(
  files: TellegenFileAdapter,
  tracked: Tracked,
): ToolSpec[] {
  const formats = files.exportFormats.map((format) => format.token);
  const exportCase: ToolSpec[] =
    formats.length > 0
      ? [
          {
            name: "export_case",
            title: "Export case file",
            description: `Write the displayed live case, with its committed edits, to a grid exchange format through PowerIO and download the file to the user's computer. Returns the file name, size and PowerIO's conversion findings (what the target cannot represent); the file text is not returned. Formats: ${files.exportFormats
              .map((format) => `${format.token} (${format.label})`)
              .join(", ")}.`,
            inputSchema: objectSchema(
              {
                case_id: {
                  type: "string",
                  description: "Active case ID from inspect_case.",
                },
                expected_revision: {
                  type: "string",
                  description:
                    "Current revision from inspect_case; the exported file is that revision.",
                },
                format: {
                  type: "string",
                  enum: formats,
                  description: "PowerIO target format token.",
                },
              },
              ["case_id", "expected_revision", "format"],
            ),
            execute: tracked(
              "export_case",
              "Export case file",
              (input) => validateExportCase(input, formats),
              (input, signal) => files.exportCase(input, signal),
            ),
            // Changes no case state, but saves a file for the user.
            annotations: annotations(false),
          },
        ]
      : [];
  return [
    ...exportCase,
    {
      name: "import_case",
      title: "Open case text",
      description: `Open case file text the way a dropped file opens. PowerIO reads it by the file name's extension (${IMPORT_EXTENSIONS.map((ext) => `.${ext}`).join(", ")}; .json covers the JSON case formats PowerIO detects and saved .pio.json modules), and the new case becomes the displayed case. Returns the opened case IDs and PowerIO's parse findings. Text is limited to ${MAX_IMPORT_TEXT_LENGTH.toLocaleString("en-US")} characters; binary formats, archives and geographic sidecars need the file picker.`,
      inputSchema: objectSchema(
        {
          file_name: {
            type: "string",
            maxLength: 128,
            pattern: "^[^/\\\\]+\\.[A-Za-z0-9]+$",
            description:
              "File name with the extension that names its format, such as case14.m.",
          },
          text: {
            type: "string",
            maxLength: MAX_IMPORT_TEXT_LENGTH,
            description: "Complete file text.",
          },
          replace_dynamics: {
            type: "boolean",
            description:
              "For .dyr text only: replace the dynamic data the displayed case already has. Without it, a case that has dynamic data refuses a second .dyr; ask the user first.",
          },
        },
        ["file_name", "text"],
      ),
      execute: tracked(
        "import_case",
        "Open case text",
        validateImportCase,
        (input, signal) => files.importCase(input, signal),
        "commit-aware",
      ),
      annotations: annotations(false),
    },
  ];
}

/** Build the two capacity planning tools. They are registered dynamically so
 * proposal is available only when the active case supports it, and apply is
 * available only while a matching proposal is staged. */
export function createTellegenPlanningTools(
  planning: TellegenPlanningAdapter,
  options: CreateTellegenToolsOptions = {},
): {
  planning: TellegenToolDefinition[];
  proposal: TellegenToolDefinition[];
} {
  const { outputBudget, timeoutMs } = executionLimits(options);
  let activitySequence = 0;
  const nextActivityId = () => `tellegen-plan-${++activitySequence}`;
  const tracked = <T>(
    name: string,
    title: string,
    validate: (input: unknown) => T,
    run: (input: T, signal: AbortSignal) => Promise<ToolPayload> | ToolPayload,
    completion: "abortable" | "commit-aware" = "abortable",
  ) =>
    execute(
      name,
      title,
      validate,
      run,
      outputBudget,
      timeoutMs,
      options.onActivity,
      nextActivityId,
      completion,
      options.recordValidatedInput,
    );

  const proposeCapacityPlan: ToolSpec = {
    name: "propose_capacity_plan",
    title: "Propose capacity increases",
    description:
      "Use price sensitivities to choose branch capacity increases within the specified limits. Run DC optimal power flow to verify each trial and return a proposal for review.",
    inputSchema: objectSchema(
      {
        case_id: {
          type: "string",
          description: "Active case ID from inspect_case.",
        },
        expected_revision: {
          type: "string",
          description:
            "Current revision from inspect_case. The tool rejects the request if the case has changed.",
        },
        study_id: {
          type: "string",
          description: "ID of the saved Study linked to this case. Omit to keep the capacity goal and trials in memory.",
        },
        objective: {
          ...objectSchema(
            {
              kind: {
                type: "string",
                enum: ["weighted_lmp"],
                description: "Minimize the weighted sum of locational marginal prices.",
              },
              weights: {
                type: "array",
                minItems: 1,
                maxItems: 16,
                description:
                  "Weighted LMP terms defining the minimized objective.",
                items: objectSchema(
                  {
                    bus_id: {
                      type: "string",
                      description: "Stable bus ID from query_network.",
                    },
                    weight: {
                      type: "number",
                      description: "Coefficient applied to this bus LMP.",
                    },
                  },
                  ["bus_id", "weight"],
                ),
              },
            },
            ["kind", "weights"],
          ),
          description: "Objective evaluated at each exact OPF solution.",
        },
        candidates: {
          type: "array",
          minItems: 1,
          maxItems: 12,
          items: { type: "string" },
          description: "Candidate branches whose capacities may increase.",
        },
        max_increase_per_branch_mw: {
          type: "number",
          exclusiveMinimum: 0,
          description: "Largest proposed increase for one branch, MW.",
        },
        budget_mw: {
          type: "number",
          exclusiveMinimum: 0,
          description: "Maximum sum of proposed capacity increases, MW.",
        },
        increment_mw: {
          type: "number",
          exclusiveMinimum: 0,
          description: "Capacity increment used to construct trials, MW.",
        },
        max_changed_lines: {
          type: "integer",
          minimum: 1,
          maximum: 12,
          description: "Maximum branches changed in the final proposal.",
        },
        exact_solve_budget: {
          type: "integer",
          minimum: 2,
          maximum: 32,
          description:
            "Maximum number of DC OPF runs for the starting point and all trials combined.",
        },
      },
      [
        "case_id",
        "expected_revision",
        "objective",
        "candidates",
        "max_increase_per_branch_mw",
        "budget_mw",
        "increment_mw",
        "max_changed_lines",
        "exact_solve_budget",
      ],
    ),
    execute: tracked(
      "propose_capacity_plan",
      "Propose capacity increases",
      validateProposeCapacityPlan,
      (input, signal) => planning.proposeCapacityPlan(input, signal),
      "commit-aware",
    ),
    annotations: { readOnlyHint: false, untrustedContentHint: true },
  };

  const applyCapacityPlan: ToolSpec = {
    name: "apply_capacity_plan",
    title: "Apply capacity proposal",
    description:
      "Check the current case revision, verify the proposed changes with DC OPF, and apply them together. Use the returned undo_job_id with control_comparison to undo. An embedding host may require its own approval.",
    inputSchema: objectSchema(
      {
        case_id: {
          type: "string",
          description: "Active case ID from inspect_case.",
        },
        expected_revision: {
          type: "string",
          description:
            "Current revision from inspect_case. The tool rejects the proposal if the case has changed.",
        },
        proposal_id: {
          type: "string",
          description: "Proposal ID returned by propose_capacity_plan.",
        },
      },
      ["case_id", "expected_revision", "proposal_id"],
    ),
    execute: tracked(
      "apply_capacity_plan",
      "Apply capacity proposal",
      validateApplyCapacityPlan,
      (input, signal) => planning.applyCapacityPlan(input, signal),
      "commit-aware",
    ),
    annotations: { readOnlyHint: false, untrustedContentHint: true },
  };

  return {
    planning: [withOutputSchema(proposeCapacityPlan)],
    proposal: [withOutputSchema(applyCapacityPlan)],
  };
}

/** Persistent Study tools use host schemas generated from the Rust numerical types. */
export function createTellegenStudyTools(
  adapter: TellegenStudyAdapter,
  options: CreateTellegenToolsOptions = {},
): TellegenToolDefinition[] {
  return selectedStudyTools(adapter, options);
}

export function selectedStudyTools(
  adapter: TellegenStudyAdapter,
  options: CreateTellegenToolsOptions,
  selection?: ReadonlySet<string>,
): TellegenToolDefinition[] {
  const { outputBudget, timeoutMs } = executionLimits(options);
  let sequence = 0;
  const descriptions: Record<StudyToolName, string> = {
    create_study:
      "Save the current case and its results as a Study. Add a planning goal now or later.",
    inspect_study:
      "Inspect the open Study, read a bounded page of goals, states or evidence, or open a saved Study. Saved candidates remain unapplied.",
    revise_study_goal:
      "Save a new goal revision without changing historical goals. The revision invalidates the current recommendation and approvals.",
    branch_study:
      "Select a saved state as the starting point for further analysis. The live network keeps its current state.",
    compare_study_states:
      "Compare two saved network states, optionally under a selected goal revision. Results include operating-point changes and goal progress when a goal is selected.",
    propose_study:
      "Use implicit gradients to select capacity or demand changes, then run the solver to check each trial. Every trial counts toward the maximum number of solver runs. Save the best verified recommendation for the user to apply in the Studies panel.",
    edit_demand:
      "Add signed MW increments at permitted buses to the selected saved state. Edits accumulate across calls and persist after reload. Individual bounds and the total change budget apply to every step; incomplete demand totals stay unapplied. Read the resulting state's evidence for the cumulative demand vector.",
    restore_base_case:
      "Recalculate the original network and save the result as a reset candidate. The user can apply it in the Studies panel. Report an error if the original network data is unavailable.",
    record_study_evidence:
      "Attach a stated rationale and evidence to a saved state without creating an electrical state. Do not record private agent reasoning.",
  };
  const titles: Record<StudyToolName, string> = {
    create_study: "Save the current case",
    inspect_study: "Read saved goals, states and evidence",
    revise_study_goal: "Revise the objective and permitted changes",
    branch_study: "Continue from a saved network state",
    compare_study_states: "Compare network operating points",
    propose_study: "Find capacity or demand improvements",
    edit_demand: "Adjust bus demand",
    restore_base_case: "Restore the original network base case",
    record_study_evidence: "Record an observation or sensitivity result",
  };
  const entries = Object.entries(descriptions) as [StudyToolName, string][];
  const selected = entries.filter(([name]) => !selection || selection.has(name));
  const inputSchema = (name: StudyToolName) => {
    const schema = adapter.inputSchema(name);
    const type = schema?.type;
    if (selection && (!schema || typeof schema !== "object" || Array.isArray(schema) ||
      (type !== undefined && type !== "object" && !(Array.isArray(type) && type.includes("object")))))
      throw new TellegenToolError("INVALID_CONFIGURATION", `Expected an object input schema for ${name}.`);
    return schema;
  };
  return selected.map(
    ([name, description]) =>
      withOutputSchema({
        name,
        title: titles[name],
        description,
        inputSchema: inputSchema(name),
        annotations: annotations(name === "inspect_study"),
        execute: execute(
          name,
          titles[name],
          (input) => {
            if (
              !input ||
              typeof input !== "object" ||
              Array.isArray(input) ||
              JSON.stringify(input).length > 1_048_576
            )
              throw new TellegenToolError(
                "INVALID_INPUT",
                "Study input must be an object no larger than 1 MiB",
              );
            return input as Record<string, unknown>;
          },
          (input, signal) => adapter.execute(name, input, signal),
          outputBudget,
          selection ? timeoutMs : Math.max(timeoutMs, 300_000),
          options.onActivity,
          () => `tellegen-study-${++sequence}`,
          "commit-aware",
          options.recordValidatedInput,
        ),
      }),
  );
}

/**
 * The read-only `inspect_webmcp_registration` tool, annotated `debugging` so
 * agents for end users can leave it out. `status` reads the live registration.
 */
export function createTellegenDebugTool(
  status: () => ToolPayload,
  options: CreateTellegenToolsOptions = {},
): TellegenToolDefinition {
  const { outputBudget, timeoutMs } = executionLimits(options);
  let sequence = 0;
  return withOutputSchema({
    name: "inspect_webmcp_registration",
    title: "Inspect WebMCP registration",
    description:
      "Developer check of this tab's WebMCP integration: the tellegen tools registered now, the last dynamic registration error, the origins the tools are exposed to, the output budget and timeout, and the optional WebMCP features the browser offers. Changes nothing.",
    inputSchema: objectSchema({}),
    execute: execute(
      "inspect_webmcp_registration",
      "Inspect WebMCP registration",
      validateEmpty,
      () => status(),
      outputBudget,
      timeoutMs,
      options.onActivity,
      () => `tellegen-debug-${++sequence}`,
    ),
    annotations: { readOnlyHint: true, debugging: true },
  });
}
