/** Experimental multiconductor OPF in the isolated AC worker. */
import { workerCall, type AcOpfWorkerFactory } from "./acopf.js";
import { assertEngineInputLength, assertJson } from "./input-limit.js";
import type { SolveEvent, SolverSettings } from "./generated/api-types.js";
import type {
  ChannelId,
  Inventory,
  NonlinearStart,
  Objective,
  Report,
} from "./generated/dispatch-types.js";

export interface McDispatchBounds {
  target: ChannelId;
  active_w: [number, number];
  reactive_var: [number, number];
}

export interface McDispatch {
  /** Auto uses stated dispatch costs or, in their absence, net source kW. */
  objective?: Objective;
  /** Every omitted channel stays at its baseline P and Q. */
  controls?: McDispatchBounds[];
}

export interface McLinearOpfOptions {
  preparation?: "reject" | "lower" | "approximate" | "permissive";
  reference?: "baseline" | "explicit" | "auto" | "source_propagated";
  require_neutral_provenance?: boolean;
  tolerance?: number;
  max_iterations?: number;
}

export interface McNonlinearOpfOptions {
  start?: NonlinearStart;
  /** Only for refinement. The AC replay of the linear point seeds IVR. */
  linear?: McLinearOpfOptions;
  solver?: Pick<
    SolverSettings,
    | "tolerance"
    | "acceptable_tolerance"
    | "constraint_tolerance"
    | "max_iterations"
    | "time_limit_s"
  >;
  options?: {
    voltage_base_v?: number;
    power_base_va?: number;
    acceptance_tolerance?: number;
    objective_scale?: number;
    collect_duals?: boolean;
  };
}

export type McOpfRequest =
  | {
      calculation: "mc_linear_opf";
      /** Required if inspection found unselected islands without a voltage source. */
      energized_only?: boolean;
      dispatch?: McDispatch;
      options?: McLinearOpfOptions;
    }
  | {
      calculation: "mc_ac_opf";
      /** Required if inspection found unselected islands without a voltage source. */
      energized_only?: boolean;
      dispatch?: McDispatch;
      options?: McNonlinearOpfOptions;
    };

export interface McOpfControls {
  signal?: AbortSignal;
  onProgress?: (event: SolveEvent) => void;
  workerFactory?: AcOpfWorkerFactory;
}

/** A balanced-only asset or an older worker cannot satisfy this probe. */
export async function probeMcOpfWorker(
  wasmUrl: string,
  workerFactory?: AcOpfWorkerFactory,
  signal?: AbortSignal,
): Promise<boolean> {
  try {
    const reply = await workerCall(
      { type: "probe", operation: "mc_opf", wasmUrl },
      signal,
      workerFactory,
    );
    return reply.type === "ready" && reply.distribution === 1;
  } catch {
    signal?.throwIfAborted();
    return false;
  }
}

async function dispatch(
  wasmUrl: string,
  moduleJson: string,
  request: McOpfRequest | { calculation: "inspect" },
  { signal, workerFactory, onProgress }: McOpfControls,
): Promise<Inventory | Report> {
  signal?.throwIfAborted();
  assertJson(request);
  const requestJson = JSON.stringify(request);
  for (const text of [moduleJson, requestJson]) {
    assertEngineInputLength(text.length);
    if (/[^\x00-\x7f]/.test(text))
      assertEngineInputLength(new TextEncoder().encode(text).byteLength);
  }
  const answer = await workerCall(
    {
      type: "solve",
      operation: "mc_opf",
      wasmUrl,
      moduleJson,
      requestJson,
      progress: onProgress !== undefined,
    },
    signal,
    workerFactory,
    onProgress,
  );
  if (answer.type !== "distribution")
    throw new Error("The AC OPF worker returned no distribution report");
  return answer.response;
}

/** Obtain coil identities and physical capability without running a solver. */
export async function inspectMcOpf(
  wasmUrl: string,
  moduleJson: string,
  controls: McOpfControls = {},
): Promise<Inventory> {
  const answer = await dispatch(
    wasmUrl,
    moduleJson,
    { calculation: "inspect" },
    controls,
  );
  if (answer.calculation !== "inspect")
    throw new Error("Expected a dispatch inventory");
  return answer;
}

/** Use a canonical module or the current edited PF session's inputModule().
 * Aborting terminates the worker. A solver limit may return a stopped point.
 * Check status, check_error and the analysis before using a dispatch. */
export async function solveMcOpf(
  wasmUrl: string,
  moduleJson: string,
  request: McOpfRequest,
  controls: McOpfControls = {},
): Promise<Report> {
  const answer = await dispatch(wasmUrl, moduleJson, request, controls);
  if (answer.calculation === "inspect")
    throw new Error("Expected a dispatch result");
  return answer;
}
