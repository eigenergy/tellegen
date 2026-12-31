import {
  engineError,
  errorCode,
  engineFailureContext,
  failureError,
  interruption,
  workerEvidence,
  type EngineFailureContext,
} from "./errors.js";
import { acWorkerOperation, APP_PRINT_LEVEL, UNCAPPED_ITERATIONS } from "./acopf-protocol.js";
import { validateApiResult } from "./result-validation.js";
import type {
  Edits,
  SensRequest,
  SolveEvent,
  SolveResponse,
  StoppedSolve,
} from "./generated/api-types.js";
import type {
  AcOpfWorkerRequest,
  AcOpfWorkerResponse,
} from "./acopf-protocol.js";
import { assertEngineInputLength } from "./input-limit.js";

interface WorkerLike {
  onmessage: ((event: MessageEvent<AcOpfWorkerResponse>) => void) | null;
  onerror: ((event: ErrorEvent) => void) | null;
  onmessageerror: ((event: MessageEvent) => void) | null;
  postMessage(message: AcOpfWorkerRequest): void;
  terminate(): void;
}

export type AcOpfWorkerFactory = () => WorkerLike;

const defaultWorkerFactory: AcOpfWorkerFactory = () =>
  new Worker(new URL("./acopf-worker.js", import.meta.url), { type: "module" });

/** The one worker kept alive between calls. It holds the compiled wasm module,
 * so a later solve skips the worker start, the fetch and the compile. `busy`
 * is true while it answers a request. */
interface KeptWorker {
  factory: AcOpfWorkerFactory;
  worker: WorkerLike;
  busy: boolean;
}

let keptWorker: KeptWorker | null = null;

function detach(worker: WorkerLike) {
  worker.onmessage = null;
  worker.onerror = null;
  worker.onmessageerror = null;
}

/** Terminate the kept worker if it is idle, freeing the compiled module. The
 * next call starts a fresh one. Returns whether a worker was terminated. */
export function releaseAcOpfWorker(): boolean {
  const kept = keptWorker;
  if (!kept || kept.busy) return false;
  keptWorker = null;
  detach(kept.worker);
  kept.worker.terminate();
  return true;
}

export function workerCall(
  request: AcOpfWorkerRequest,
  signal?: AbortSignal,
  workerFactory: AcOpfWorkerFactory = defaultWorkerFactory,
  onProgress?: (event: SolveEvent) => void,
): Promise<AcOpfWorkerResponse> {
  const operation = acWorkerOperation(request);
  const started = performance.now();
  const workerError = (
    e: unknown,
    stage: EngineFailureContext["stage"],
    event?: string,
  ) =>
    failureError(e, {
      kind: "worker",
      operation,
      stage,
      evidence: { ...workerEvidence(e, started), ...(event ? { event } : {}) },
    });
  signal?.throwIfAborted();
  if (typeof Worker === "undefined" && workerFactory === defaultWorkerFactory) {
    return Promise.reject(
      workerError(
        engineError(
          "AC OPF requires a browser with dedicated Worker support",
          "unsupported",
        ),
        "start",
      ),
    );
  }
  return new Promise((resolve, reject) => {
    // Reuse the idle kept worker when it came from the same factory, and
    // replace it when it came from another. A call made while it is busy runs
    // in a worker of its own, which is terminated when that call ends.
    if (
      keptWorker &&
      !keptWorker.busy &&
      keptWorker.factory !== workerFactory
    ) {
      releaseAcOpfWorker();
    }
    let kept: KeptWorker | null = null;
    let worker: WorkerLike;
    if (keptWorker && !keptWorker.busy) {
      kept = keptWorker;
      worker = kept.worker;
    } else {
      try {
        worker = workerFactory();
      } catch (error) {
        reject(workerError(error, "start"));
        return;
      }
      if (!keptWorker) {
        kept = { factory: workerFactory, worker, busy: false };
        keptWorker = kept;
      }
    }
    if (kept) kept.busy = true;

    /** End the call. A worker that answered stays alive for the next call;
     * one that was cancelled or failed is terminated, because a synchronous
     * solve cannot be interrupted any other way. */
    let ended = false;
    const finish = (keep: boolean): boolean => {
      if (ended) return false;
      ended = true;
      signal?.removeEventListener("abort", abort);
      detach(worker);
      if (kept && keep) {
        kept.busy = false;
        return true;
      }
      if (kept && keptWorker === kept) keptWorker = null;
      worker.terminate();
      return true;
    };
    const abort = () => {
      finish(false);
      reject(
        interruption(signal, operation, started, "AC OPF solve cancelled"),
      );
    };
    signal?.addEventListener("abort", abort, { once: true });
    if (signal?.aborted) {
      abort();
      return;
    }
    // Validation may first import its validators, so a cancellation can
    // arrive while it runs; `finish` then reports that the call has ended.
    const settle = async (data: AcOpfWorkerResponse) => {
      try {
        if (!data || typeof data !== "object")
          throw new Error("AC OPF worker returned an invalid message");
        switch (data.type) {
          case "progress":
            await validateApiResult("solve_event", data.event);
            if (ended) return;
            try {
              onProgress?.(data.event);
            } catch (error) {
              console.error("AC OPF progress listener failed", error);
            }
            return;
          case "distribution": {
            if (request.type !== "solve" || request.operation !== "mc_opf")
              throw new Error("Unexpected distribution OPF reply");
            const { validateDispatch } = await import("./mc-opf-validation.js");
            await validateDispatch(data.response, JSON.parse(request.requestJson));
            break;
          }
          case "result":
            await validateApiResult<SolveResponse>("solve", data.response);
            break;
          case "scenario_solve":
            if (typeof data.moduleJson !== "string" || !data.moduleJson.length)
              throw new Error("AC worker returned no case module");
            await validateApiResult("solve", data.response);
            break;
          case "scenario_metrics":
            await validateApiResult("scenario_metrics", data.response);
            break;
          case "service_result":
            await validateApiResult("load_service", data.response);
            break;
          case "stopped":
            await validateApiResult("solve_outcome", {
              ...data.stopped,
              outcome: "stopped",
            });
            break;
          case "joint_result":
            await validateApiResult("ac_dc", data.response);
            break;
          case "ready":
            break;
          case "error":
            if (
              typeof data.message !== "string" ||
              (data.code !== undefined && errorCode(data) === undefined)
            )
              throw new Error("AC OPF worker returned an invalid error");
            break;
          default:
            throw new Error("AC OPF worker returned an unknown message type");
        }
      } catch (error) {
        if (finish(false)) reject(workerError(error, "validate"));
        return;
      }
      const failure =
        data.type === "error" ? engineFailureContext(data) : undefined;
      if (!finish(failure?.kind !== "worker")) return;
      if (data.type === "error") {
        const context: EngineFailureContext = failure ?? {
          kind: "engine",
          operation,
          stage: "execute",
        };
        reject(
          failureError(engineError(data.message, data.code), {
            ...context,
            evidence: {
              elapsed_ms: performance.now() - started,
              ...context.evidence,
            },
          }),
        );
      } else resolve(data);
    };
    // A terminal reply must not overtake an event awaiting its validator.
    let messages = Promise.resolve();
    worker.onmessage = ({ data }) => {
      messages = messages.then(() => (ended ? undefined : settle(data)));
    };
    // Drain reports already received before finalizing a crashed worker.
    const failAfterReports = (error: Error) => {
      messages = messages.then(() => {
        if (finish(false)) reject(error);
      });
    };
    worker.onerror = (ev) => {
      failAfterReports(workerError(
        ev.error ?? new Error(ev.message || "AC OPF worker failed"),
        "execute",
        "error",
      ));
    };
    worker.onmessageerror = () => {
      failAfterReports(workerError(
        new Error("AC OPF worker returned an unreadable message"),
        "receive",
        "messageerror",
      ));
    };
    try {
      worker.postMessage(request);
    } catch (error) {
      finish(false);
      reject(workerError(error, "send"));
    }
  });
}

/** Probe the optional solver asset in the same worker/WASI environment a
 * solve uses. A missing asset, unsupported browser, or instantiation failure
 * returns false and leaves the formulation disabled. A successful probe leaves
 * its worker, with the compiled module, ready for the first solve. */
export async function probeAcOpfWorker(
  wasmUrl: string,
  workerFactory?: AcOpfWorkerFactory,
  signal?: AbortSignal,
): Promise<boolean> {
  try {
    const response = await workerCall(
      { type: "probe", wasmUrl },
      signal,
      workerFactory,
    );
    if (response.type === "ready") return true;
  } catch {
    // Fall through: the formulation stays disabled.
  }
  releaseAcOpfWorker();
  return false;
}

/** A stopped solve can end before the first usable iterate. */
export type AcOpfOutcome =
  | { kind: "solved"; response: SolveResponse }
  | { kind: "stopped"; stopped: StoppedSolve };

export interface AcOpfSolveOptions {
  signal?: AbortSignal;
  workerFactory?: AcOpfWorkerFactory;
  sensitivities?: SensRequest[];
  edits?: Edits;
  /** Effective AC OPF settings from the settings catalogue. */
  settings?: Record<string, unknown>;
  /** Request every iteration from a supporting reactor. Requires onProgress. */
  everyIteration?: boolean;
  /** Receive phases, iterations and periodic checkpoints until the call ends. */
  onProgress?: (event: SolveEvent) => void;
}

// Earlier reactors resolve settings on scenarios and load-service requests.
// Leave out the new default so the old catalog can read those requests.
// Never let JSON convert a non-finite deadline to that default.
function wireAcSettings(settings?: Record<string, unknown>) {
  const limit = settings?.time_limit_s;
  if (limit === null) {
    const copy = { ...settings };
    delete copy.time_limit_s;
    return copy;
  }
  if (limit !== undefined && !(typeof limit === "number" && limit >= 1e-9 && limit < 2 ** 64))
    throw new Error("time_limit_s must be a duration of at least one nanosecond");
  return settings;
}

/** The AC OPF request for resolved \`settings\`. A setting at its default is
 * left out of the request. */
export function acOpfRequest(
  settings: Record<string, unknown> = {},
  sensitivities?: SensRequest[],
  edits?: Edits,
): Record<string, unknown> {
  // No iteration cap in the browser: the user watches progress and stops a
  // solve that runs too long, so it is never cut short behind their back.
  const solver: Record<string, unknown> = {
    max_iterations: UNCAPPED_ITERATIONS,
    print_level: APP_PRINT_LEVEL,
  };
  const limit = wireAcSettings(settings)?.time_limit_s;
  if (limit !== undefined) solver.time_limit_s = limit;
  if (settings.accuracy === "tight") solver.accuracy = "tight";
  if (settings.recovery === false) solver.recovery = false;
  const request: Record<string, unknown> = {
    formulation: "acopf",
    sensitivities,
    edits,
    solver,
  };
  const objective = settings.objective;
  if (typeof objective === "string" && objective !== "cost")
    request.objective = objective;
  const thermal = settings.thermal ?? "all";
  const angle = settings.angle_difference !== false;
  if (thermal !== "all" || !angle)
    request.limits = { angle_difference: angle, thermal };
  const start = settings.opf_start;
  if (typeof start === "string" && start !== "case")
    request.opf_start = { from: start };
  if (settings.soft_limits === true) {
    const penalty = settings.soft_limit_penalty;
    request.soft_limits = typeof penalty === "number" ? { penalty } : {};
  }
  return request;
}

/** Aborting terminates the worker and rejects with AbortError. A caller
 * can retain the last checkpoint delivered through onProgress. */
export async function solveAcOpfModuleControlled(
  wasmUrl: string,
  moduleJson: string,
  options: AcOpfSolveOptions = {},
): Promise<AcOpfOutcome> {
  assertEngineInputLength(moduleJson.length);
  const response = await workerCall(
    {
      type: "solve",
      wasmUrl,
      moduleJson,
      requestJson: JSON.stringify(
        acOpfRequest(options.settings, options.sensitivities, options.edits),
      ),
      progress: options.onProgress !== undefined,
      everyIteration: options.everyIteration,
    },
    options.signal,
    options.workerFactory,
    options.onProgress,
  );
  if (response.type === "stopped")
    return { kind: "stopped", stopped: response.stopped };
  if (response.type !== "result")
    throw new Error("AC OPF worker returned no solve result");
  return { kind: "solved", response: response.response };
}

/** Run nonlinear AC OPF in a dedicated worker and reuse it across calls.
 * Cancellation terminates the worker. The next call starts another worker. */
export async function solveAcOpfModule(
  wasmUrl: string,
  moduleJson: string,
  signal?: AbortSignal,
  workerFactory?: AcOpfWorkerFactory,
  sensitivities?: SensRequest[],
  edits?: import("./generated/api-types.js").Edits,
): Promise<SolveResponse> {
  assertEngineInputLength(moduleJson.length);
  const response = await workerCall(
    {
      type: "solve",
      wasmUrl,
      moduleJson,
      requestJson: JSON.stringify({
        formulation: "acopf",
        sensitivities,
        edits,
      }),
    },
    signal,
    workerFactory,
  );
  if (response.type !== "result") {
    throw new Error("AC OPF worker returned no solve result");
  }
  return response.response;
}

/** Joint AC/DC economic dispatch in the separate optional nonlinear worker. */
export async function solveJointAcDcModule(
  wasmUrl: string,
  moduleJson: string,
  signal?: AbortSignal,
  workerFactory?: AcOpfWorkerFactory,
): Promise<import("./dc-grid.js").AcDcSolution> {
  assertEngineInputLength(moduleJson.length);
  const response = await workerCall(
    {
      type: "solve",
      operation: "ac_dc",
      wasmUrl,
      moduleJson,
      requestJson: JSON.stringify({ formulation: "acopf", ac_dc: true }),
    },
    signal,
    workerFactory,
  );
  if (response.type !== "joint_result")
    throw new Error("AC/DC worker returned no joint result");
  return response.response;
}

/** Use the optional nonlinear AC worker for a physically checked load-service
 * solve. The edited case and the ordinary solve's economic outputs stay intact. */
export async function optimizeAcLoadService(
  wasmUrl: string,
  moduleJson: string,
  request: import("./load-service.js").LoadServiceRequest,
  policy: import("./load-service.js").LoadServicePolicy,
  signal?: AbortSignal,
  workerFactory?: AcOpfWorkerFactory,
): Promise<import("./load-service.js").LoadServiceReport> {
  assertEngineInputLength(moduleJson.length);
  const response = await workerCall(
    {
      type: "solve",
      operation: "load_service",
      wasmUrl,
      moduleJson,
      requestJson: JSON.stringify({
        ...request,
        settings: request.formulation === "acopf"
          ? wireAcSettings(request.settings)
          : request.settings,
        load_service: policy,
      }),
    },
    signal,
    workerFactory,
  );
  if (response.type !== "service_result")
    throw new Error("AC optimizer returned no load-service result");
  return response.response;
}

async function acScenario(
  scenario: "metrics" | "solve",
  wasmUrl: string,
  moduleJson: string,
  edits: import("./generated/api-types.js").Edits,
  settings: import("./generated/settings-types.js").ResolvedSettings,
  signal?: AbortSignal,
) {
  assertEngineInputLength(moduleJson.length);
  if (settings.calculation !== "acopf")
    throw engineError(
      "The settings belong to a different calculation",
      "invalid_request",
    );
  return workerCall(
    {
      type: "solve",
      operation:
        scenario === "metrics" ? "ac_scenario_metrics" : "ac_scenario_solve",
      wasmUrl,
      moduleJson,
      requestJson: JSON.stringify({
        formulation: "acopf",
        scenario,
        edits,
        settings: wireAcSettings(settings.effective),
      }),
    },
    signal,
  );
}

/** Exact full-network metrics, reduced in the nonlinear solver worker. */
export async function acScenarioMetrics(
  wasmUrl: string,
  moduleJson: string,
  edits: import("./generated/api-types.js").Edits,
  settings: import("./generated/settings-types.js").ResolvedSettings,
  signal?: AbortSignal,
): Promise<import("./index.js").ScenarioMetrics> {
  const result = await acScenario(
    "metrics",
    wasmUrl,
    moduleJson,
    edits,
    settings,
    signal,
  );
  if (result.type !== "scenario_metrics")
    throw new Error("AC optimizer returned no scenario metrics");
  return result.response;
}

/** Solve and materialize exactly the requested edits, preserving typed case constraints. */
export async function solveAcScenario(
  wasmUrl: string,
  moduleJson: string,
  edits: import("./generated/api-types.js").Edits,
  settings: import("./generated/settings-types.js").ResolvedSettings,
  signal?: AbortSignal,
): Promise<{ response: SolveResponse; moduleJson: string }> {
  const result = await acScenario(
    "solve",
    wasmUrl,
    moduleJson,
    edits,
    settings,
    signal,
  );
  if (result.type !== "scenario_solve")
    throw new Error("AC optimizer returned no scenario result");
  return { response: result.response, moduleJson: result.moduleJson };
}
