/** Water networks in the browser (experimental).
 *
 * EPANET `.inp` files are read by PowerIO and simulated or optimised by
 * `tellegen-water`, compiled with POUNCE into a separate WASI reactor
 * (`tellegen-water-wasi`, built by `npm run wasm:water`). Like the AC OPF
 * reactor it runs in a dedicated worker kept between calls, so only the
 * first call pays for the fetch and the compile; there is deliberately no
 * main-thread fallback. Callers pass the asset's URL, which the host app
 * configures (`PUBLIC_TELLEGEN_WATER_WASM_URL`).
 *
 * Nothing limits a call's running time. Every call streams progress to
 * `onProgress` (phases, POUNCE iterations, simulation instants), and
 * aborting `signal` terminates the worker at once; the next call starts a
 * fresh one. The asset contains EPL-2.0 POUNCE code; unlike the AC OPF
 * asset, its distribution is not yet approved.
 *
 * The records are generated from `tellegen-water`'s Rust types
 * (`src/generated/water-types.ts`, checked by `npm run types:check`); the
 * names below keep the engine's own spellings for them. */

import { errorText } from "./errors.js";
import { assertEngineInputLength } from "./input-limit.js";
import type {
  WaterWorkerRequest,
  WaterWorkerResponse,
} from "./water-protocol.js";

import type {
  EnergyBound,
  GeoReport,
  Progress,
  PumpEnergyProblem,
  PumpEnergySolution,
  PumpScheduleProblem,
  PumpScheduleSolution,
  Simulation,
  SimulationOptions,
  SimulationStep,
  WaterCase,
  WaterLink,
  WaterNlpOptions,
  WaterNode,
} from "./generated/water-types.js";

export type {
  DarcyFriction,
  EfficiencyModel,
  EnergyBound,
  EnergyPrices,
  GgaOptions,
  HydraulicResiduals,
  InstantMethod,
  PeriodState,
  PumpEnergyProblem,
  PumpEnergySolution,
  PumpScheduleProblem,
  PumpScheduleSolution,
  PumpSpeedRange,
  SimulationEvent,
  SimulationOptions,
  SimulationStep,
  StatusOverride,
  StepSolver,
  TankTrajectory,
  WaterCase,
  WaterLink,
  WaterNlpOptions,
  WaterNlpSolution,
  WaterNode,
  WaterTank,
} from "./generated/water-types.js";

export type WaterNodeKind = WaterNode["kind"];
export type WaterLinkKind = WaterLink["kind"];
export type WaterMapUnits = WaterCase["map_units"];
/** What the geographic layers given to {@link parseWaterInp} matched. */
export type WaterGeoReport = GeoReport;
/** A simulation's result (`tellegen_water::Simulation`). */
export type WaterSimulation = Simulation;
/** One progress report (`tellegen_water::Progress`). */
export type WaterProgress = Progress;
/** The formulation an optimisation call names (`nc` or `ncd`). */
export type WaterFormulation = "nc" | "ncd";

export interface WaterRunOptions {
  /** Each progress report as it arrives (iterations at most every 100 ms). */
  onProgress?: (report: WaterProgress) => void;
  /** Aborting terminates the solve's worker. */
  signal?: AbortSignal;
  /** Tests substitute the worker. */
  workerFactory?: WaterWorkerFactory;
}

// ---------------------------------------------------------------------------
// The worker

interface WorkerLike {
  onmessage: ((event: MessageEvent<WaterWorkerResponse>) => void) | null;
  onerror: ((event: ErrorEvent) => void) | null;
  onmessageerror: ((event: MessageEvent) => void) | null;
  postMessage(message: WaterWorkerRequest): void;
  terminate(): void;
}

export type WaterWorkerFactory = () => WorkerLike;

const defaultWorkerFactory: WaterWorkerFactory = () =>
  new Worker(new URL("./water-worker.js", import.meta.url), { type: "module" });

/** The one worker kept alive between calls, holding the compiled module. */
interface KeptWorker {
  factory: WaterWorkerFactory;
  worker: WorkerLike;
  busy: boolean;
}

let keptWorker: KeptWorker | null = null;

function detach(worker: WorkerLike) {
  worker.onmessage = null;
  worker.onerror = null;
  worker.onmessageerror = null;
}

/** Terminate the kept worker if it is idle, freeing the compiled module.
 * Returns whether a worker was terminated. */
export function releaseWaterWorker(): boolean {
  const kept = keptWorker;
  if (!kept || kept.busy) return false;
  keptWorker = null;
  detach(kept.worker);
  kept.worker.terminate();
  return true;
}

function workerCall(
  request: WaterWorkerRequest,
  { onProgress, signal, workerFactory = defaultWorkerFactory }: WaterRunOptions,
): Promise<unknown> {
  signal?.throwIfAborted();
  if (typeof Worker === "undefined" && workerFactory === defaultWorkerFactory) {
    return Promise.reject(
      new Error("water requires a browser with dedicated Worker support"),
    );
  }
  return new Promise((resolve, reject) => {
    // Reuse the idle kept worker from the same factory; a call made while it
    // is busy runs in a worker of its own, terminated when that call ends.
    if (
      keptWorker &&
      !keptWorker.busy &&
      keptWorker.factory !== workerFactory
    ) {
      releaseWaterWorker();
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
        reject(error);
        return;
      }
      if (!keptWorker) {
        kept = { factory: workerFactory, worker, busy: false };
        keptWorker = kept;
      }
    }
    if (kept) kept.busy = true;

    /** End the call. A worker that answered stays for the next call; one
     * that was cancelled or failed is terminated, because a synchronous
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
      if (finish(false)) {
        reject(new DOMException("water calculation cancelled", "AbortError"));
      }
    };
    signal?.addEventListener("abort", abort, { once: true });
    if (signal?.aborted) {
      abort();
      return;
    }
    worker.onmessage = ({ data }) => {
      if (ended) return;
      if (!data || typeof data !== "object") {
        if (finish(false))
          reject(new Error("water worker returned an invalid message"));
        return;
      }
      switch (data.type) {
        case "progress":
          try {
            onProgress?.(JSON.parse(data.report) as WaterProgress);
          } catch {
            // A listener's failure or an unreadable report does not end the call.
          }
          return;
        case "ready":
          if (finish(true)) resolve(true);
          return;
        case "result":
          if (finish(true)) resolve(data.value);
          return;
        case "error":
          if (finish(true)) reject(new Error(errorText(data.message)));
          return;
        default:
          if (finish(false))
            reject(new Error("water worker returned an unknown message type"));
      }
    };
    worker.onerror = () => {
      if (finish(false)) reject(new Error("water worker failed"));
    };
    worker.onmessageerror = () => {
      if (finish(false))
        reject(new Error("water worker returned an unreadable message"));
    };
    try {
      worker.postMessage(request);
    } catch (error) {
      if (finish(false)) reject(error);
    }
  });
}

async function call<T>(
  wasmUrl: string,
  op: string,
  args: { text: string } & Record<string, unknown>,
  opts: WaterRunOptions = {},
): Promise<T> {
  assertEngineInputLength(args.text.length);
  return (await workerCall({ type: "call", wasmUrl, op, args }, opts)) as T;
}

/** Whether the water asset loads in the worker environment a call uses. A
 * successful probe leaves its worker, with the compiled module, ready. */
export async function probeWaterWorker(
  wasmUrl: string,
  opts: Pick<WaterRunOptions, "signal" | "workerFactory"> = {},
): Promise<boolean> {
  try {
    if ((await workerCall({ type: "probe", wasmUrl }, opts)) === true)
      return true;
  } catch {
    // Fall through: water stays unavailable.
  }
  releaseWaterWorker();
  return false;
}

/** Read an EPANET `.inp` file: elements, layout, tanks, controls, and the
 * reader's diagnostics. */
export function parseWaterInp(
  wasmUrl: string,
  text: string,
  opts?: WaterRunOptions & {
    /** EPSG code of the file's projected coordinates (`EPSG:7855`): node
     * and vertex coordinates come back as longitude and latitude. Codes
     * the engine cannot convert reject. */
    crs?: string;
    /** Geographic layers to join on: the canonical `.geo.json` documents
     * {@link parseGeo} returns. Points place nodes and routes links, by ID
     * (else a route's end nodes); a layer that matches nothing rejects. */
    layers?: string[];
  },
): Promise<WaterCase> {
  const args: { text: string; crs?: string; layers?: string[] } = { text };
  if (opts?.crs) args.crs = opts.crs;
  if (opts?.layers?.length) args.layers = opts.layers;
  return call(wasmUrl, "parse", args, opts);
}

/** Simulate the network over its duration (EPANET's stepping and simple
 * controls). */
export async function simulateWater(
  wasmUrl: string,
  text: string,
  options: SimulationOptions = {},
  opts: WaterRunOptions = {},
): Promise<WaterSimulation> {
  // Every instant's step arrives in its progress report; the reactor leaves
  // the steps out of the result (`omit_steps`) and they are put back here,
  // so a long run crosses the worker boundary once instead of twice.
  const streamed: SimulationStep[] = [];
  const onProgress = (report: WaterProgress) => {
    if ("Instant" in report) streamed.push(report.Instant.step);
    opts.onProgress?.(report);
  };
  const sim = await call<WaterSimulation & { steps_streamed?: number }>(
    wasmUrl,
    "simulate",
    { text, options, omit_steps: true },
    { ...opts, onProgress },
  );
  if (sim.steps_streamed !== undefined) {
    if (sim.steps_streamed !== streamed.length)
      throw new Error(
        `water worker streamed ${streamed.length} of ${sim.steps_streamed} simulation steps`,
      );
    delete sim.steps_streamed;
    sim.steps = streamed;
  }
  return sim;
}

/** Minimum pump power at `time` seconds. */
export function optimizeWaterEnergy(
  wasmUrl: string,
  text: string,
  time: number,
  problem: PumpEnergyProblem,
  formulation: WaterFormulation = "nc",
  options: WaterNlpOptions = {},
  opts?: WaterRunOptions,
): Promise<PumpEnergySolution> {
  return call(
    wasmUrl,
    "energy",
    { text, time, problem, formulation, options },
    opts,
  );
}

/** A pump schedule over the network's time steps. */
export function scheduleWaterPumps(
  wasmUrl: string,
  text: string,
  problem: PumpScheduleProblem,
  formulation: WaterFormulation = "nc",
  options: WaterNlpOptions = {},
  opts?: WaterRunOptions,
): Promise<PumpScheduleSolution> {
  return call(
    wasmUrl,
    "schedule",
    { text, problem, formulation, options },
    opts,
  );
}

/** A lower bound on the minimum pump power at `time` (convex relaxation). */
export function waterEnergyBound(
  wasmUrl: string,
  text: string,
  time: number,
  problem: PumpEnergyProblem,
  opts?: WaterRunOptions,
): Promise<EnergyBound> {
  return call(wasmUrl, "energy_bound", { text, time, problem }, opts);
}

/** A lower bound on a schedule's minimum cost (convex relaxation). */
export function waterScheduleBound(
  wasmUrl: string,
  text: string,
  problem: PumpScheduleProblem,
  opts?: WaterRunOptions,
): Promise<EnergyBound> {
  return call(wasmUrl, "schedule_bound", { text, problem }, opts);
}
