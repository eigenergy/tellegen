/** Water networks in the browser (experimental).
 *
 * EPANET `.inp` files are read by PowerIO and simulated or optimised by
 * `tellegen-water`, compiled with POUNCE into a separate WASI reactor
 * (`tellegen-water-wasi`, built by `npm run wasm:water`). Like the AC OPF
 * reactor it runs in a dedicated worker kept between calls, so only the
 * first call pays for the fetch and the compile; there is deliberately no
 * main-thread fallback. Callers pass the asset's URL, which the host app
 * configures.
 *
 * Calls are unlimited by default. Every call
 * streams progress to `onProgress` (phases, POUNCE iterations, simulation
 * instants), and aborting `signal` terminates the worker at once; the next
 * call starts a fresh one. Distribute this separate asset with its
 * POUNCE source manifest, EPL-2.0 license and notice.
 *
 * The records are generated from `tellegen-water`'s Rust types
 * (`src/generated/water-types.ts`, checked by `npm run types:check`); the
 * names below keep the engine's own spellings for them. */

import { errorText, interruption } from "./errors.js";
import type {
  ControlledRun,
  WaterControlledOptions,
  WaterOutcome,
  WaterSolveEvent,
} from "./water-control.js";
export type {
  WaterControlledOptions,
  WaterOutcome,
  WaterSolveEvent,
} from "./water-control.js";
export type {
  WaterSolveControl,
  WaterStopped,
} from "./generated/water-types.js";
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

function coversHorizon({
  step,
  duration,
  periods,
}: Record<string, unknown>): boolean {
  if (
    typeof step !== "number" ||
    !Number.isSafeInteger(step) ||
    step <= 0 ||
    typeof duration !== "number" ||
    !Number.isSafeInteger(duration) ||
    duration <= 0 ||
    !Array.isArray(periods) ||
    periods.length !== Math.ceil(duration / step)
  )
    return false;
  return periods.every(
    (p, i) =>
      p?.time === i * step &&
      p.duration === Math.min(step, duration - i * step),
  );
}

function validHeadMask(step: SimulationStep): boolean {
  const ids = step.undefined_heads;
  return (
    ids === undefined ||
    (Array.isArray(step.heads) &&
      Array.isArray(ids) &&
      ids.every(
        (i, k) =>
          Number.isSafeInteger(i) &&
          i >= 0 &&
          i < step.heads.length &&
          (k === 0 || i > ids[k - 1]!),
      ))
  );
}

// Reject an unrelated or stale reply before reusing the worker. These are
// the distinguishing fields of each operation, not a second schema.
function matchesOperation(op: string, value: unknown): boolean {
  if (!value || typeof value !== "object" || Array.isArray(value)) return false;
  const v = value as Record<string, unknown>;
  const topology = Array.isArray(v.nodes) && Array.isArray(v.links);
  switch (op) {
    case "parse":
      return (
        topology && Array.isArray(v.pumps) && Number.isSafeInteger(v.duration)
      );
    case "simulate":
      return (
        topology &&
        Array.isArray(v.steps) &&
        v.steps.length === 0 &&
        Number.isSafeInteger(v.steps_streamed) &&
        typeof v.stopped === "boolean"
      );
    case "schedule":
      return topology && coversHorizon(v) && Number.isFinite(v.cost);
    case "energy":
      return (
        Number.isFinite(v.total_power) && Array.isArray(v.speeds) && !!v.state
      );
    case "energy_bound":
    case "schedule_bound":
      return Number.isFinite(v.lower_bound) && Number.isFinite(v.tolerance);
    default:
      return false;
  }
}

function workerCall(
  request: WaterWorkerRequest,
  { onProgress, signal, workerFactory = defaultWorkerFactory }: WaterRunOptions,
  run?: ControlledRun,
): Promise<unknown> {
  const started = performance.now();
  const cancelled = () =>
    interruption(
      signal,
      request.type === "call" ? request.op : "probe",
      started,
      "water calculation cancelled",
    );
  if (signal?.aborted)
    return run ? Promise.resolve(run.abort()) : Promise.reject(cancelled());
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
        if (run) resolve(run.abort());
        else reject(cancelled());
      }
    };
    signal?.addEventListener("abort", abort, { once: true });
    if (signal?.aborted) {
      abort();
      return;
    }
    // Confirm support in this worker before sending it the case. An older
    // worker answers a probe with just { type: "ready" }.
    let awaitingControl = !!run;
    let wasmUrl = request.wasmUrl;
    worker.onmessage = ({ data }) => {
      if (ended) return;
      if (!data || typeof data !== "object") {
        if (finish(false))
          reject(new Error("water worker returned an invalid message"));
        return;
      }
      if (awaitingControl && data.type !== "ready" && data.type !== "error") {
        if (finish(false))
          reject(new Error("missing water solve control confirmation"));
        return;
      }
      switch (data.type) {
        case "progress":
          try {
            if (run) run.report(JSON.parse(data.report));
            else onProgress?.(JSON.parse(data.report) as WaterProgress);
          } catch (error) {
            if (run && finish(false)) reject(error);
            // A listener's failure or an unreadable report does not end the call.
          }
          return;
        case "ready":
          if (
            (awaitingControl ||
              (request.type === "probe" && request.control)) &&
            data.controlVersion !== 1
          ) {
            if (finish(false))
              reject(
                new Error(
                  "water worker requires solve control version 1. Update the water worker and asset.",
                ),
              );
          } else if (awaitingControl) {
            awaitingControl = false;
            try {
              worker.postMessage({ ...request, wasmUrl });
            } catch (error) {
              if (finish(false)) reject(error);
            }
          } else if (request.type !== "probe") {
            if (finish(false))
              reject(new Error("unexpected water worker readiness reply"));
          } else if (finish(true)) resolve(true);
          return;
        case "result":
          if (
            request.type !== "call" ||
            !(run
              ? run.validOutcome(request.op, data.value, matchesOperation)
              : matchesOperation(request.op, data.value))
          ) {
            if (finish(false)) reject(new Error("invalid water worker result"));
          } else if (finish(true)) resolve(data.value);
          return;
        case "error":
          if (finish(request.type !== "probe" && !awaitingControl))
            reject(new Error(errorText(data.message)));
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
      // Resolve a host's relative URL against its document. Worker chunks
      // can live in another directory or on a different origin.
      wasmUrl =
        typeof document === "undefined" ||
        workerFactory !== defaultWorkerFactory
          ? request.wasmUrl
          : new URL(request.wasmUrl, document.baseURI).href;
      worker.postMessage(
        awaitingControl
          ? { type: "probe", wasmUrl, control: true }
          : { ...request, wasmUrl },
      );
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
  if ("control" in opts)
    throw new Error("this water operation does not support solve controls");
  return (await workerCall({ type: "call", wasmUrl, op, args }, opts)) as T;
}

async function solve<T>(
  wasmUrl: string,
  op: "simulate" | "energy" | "schedule",
  args: { text: string } & Record<string, unknown>,
  opts: WaterRunOptions | WaterControlledOptions = {},
): Promise<T | WaterOutcome<T>> {
  if (!("control" in opts)) return call<T>(wasmUrl, op, args, opts);
  // Snapshot the caller's limits before handing off to the optional chunk.
  const config = { ...opts, control: structuredClone(opts.control) };
  const { ControlledRun } = await import("./water-control.js");
  const run = new ControlledRun(config);
  return (await workerCall(
    {
      type: "call",
      wasmUrl,
      op,
      args: { ...args, control: run.control },
    },
    { signal: config.signal, workerFactory: config.workerFactory },
    run,
  )) as WaterOutcome<T>;
}

/** Whether the water asset loads in the worker environment a call uses. A
 * successful probe leaves its worker, with the compiled module, ready.
 * Pass `control: true` to require support for controlled outcomes. */
export async function probeWaterWorker(
  wasmUrl: string,
  opts: Pick<WaterRunOptions, "signal" | "workerFactory"> & {
    control?: boolean;
  } = {},
): Promise<boolean> {
  try {
    if (
      (await workerCall(
        { type: "probe", wasmUrl, ...(opts.control ? { control: true } : {}) },
        opts,
      )) === true
    )
      return true;
  } catch {
    // Fall through: water stays unavailable.
  }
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
export function simulateWater(
  wasmUrl: string,
  text: string,
  options: SimulationOptions | undefined,
  opts: WaterControlledOptions,
): Promise<WaterOutcome<WaterSimulation>>;
export function simulateWater(
  wasmUrl: string,
  text: string,
  options?: SimulationOptions,
  opts?: WaterRunOptions,
): Promise<WaterSimulation>;
export async function simulateWater(
  wasmUrl: string,
  text: string,
  options: SimulationOptions = {},
  opts: WaterRunOptions | WaterControlledOptions = {},
): Promise<WaterSimulation | WaterOutcome<WaterSimulation>> {
  // Every instant's step arrives in its progress report; the reactor leaves
  // the steps out of the result (`omit_steps`) and they are put back here,
  // so a long run crosses the worker boundary once instead of twice.
  const streamed: SimulationStep[] = [];
  let duration: number | undefined;
  let malformed = false;
  const forward = <P extends WaterProgress | WaterSolveEvent>(
    report: P,
    notify?: (event: P) => void,
  ) => {
    if ("Instant" in report) {
      const instant = report.Instant;
      const step = instant?.step;
      duration ??= instant?.duration;
      if (
        !step ||
        !validHeadMask(step) ||
        !Number.isSafeInteger(instant.duration) ||
        duration !== instant.duration ||
        instant.time !== step.time ||
        instant.solver !== step.solver ||
        instant.time > duration
      ) {
        malformed = true;
        return;
      }
      streamed.push(step);
      // The caller may mutate its progress objects.
      if (notify) notify(structuredClone(report));
    } else notify?.(report);
  };
  const outcome = await solve<WaterSimulation & { steps_streamed?: number }>(
    wasmUrl,
    "simulate",
    { text, options, omit_steps: true },
    "control" in opts
      ? {
          ...opts,
          onProgress: (report: WaterSolveEvent) =>
            forward(report, opts.onProgress),
        }
      : {
          ...opts,
          onProgress: (report: WaterProgress) =>
            forward(report, opts.onProgress),
        },
  );
  const sim =
    "kind" in outcome
      ? outcome.kind === "solved"
        ? outcome.result
        : outcome.partial
      : outcome;
  if (sim === null) return outcome;
  if (malformed) throw new Error("inconsistent water simulation report");
  if (sim.steps_streamed !== streamed.length)
    throw new Error(
      `water worker streamed ${streamed.length} of ${sim.steps_streamed} simulation steps`,
    );
  const vector = (values: number[], length: number) =>
    Array.isArray(values) &&
    values.length === length &&
    values.every(Number.isFinite);
  let previous = -1;
  for (const step of streamed) {
    if (
      !Number.isSafeInteger(step.time) ||
      step.time <= previous ||
      (previous < 0 && step.time !== 0) ||
      !vector(step.flows, sim.links.length) ||
      !vector(step.heads, sim.nodes.length) ||
      !vector(step.emitter_flows, sim.nodes.length)
    ) {
      throw new Error("invalid or out-of-order water simulation step");
    }
    previous = step.time;
  }
  if (!sim.stopped && (previous < 0 || previous !== duration))
    throw new Error("incomplete water simulation");
  delete sim.steps_streamed;
  sim.steps = streamed;
  return outcome;
}

/** Minimum pump power at `time` seconds. */
export function optimizeWaterEnergy(
  wasmUrl: string,
  text: string,
  time: number,
  problem: PumpEnergyProblem,
  formulation: WaterFormulation | undefined,
  options: WaterNlpOptions | undefined,
  opts: WaterControlledOptions,
): Promise<WaterOutcome<PumpEnergySolution>>;
export function optimizeWaterEnergy(
  wasmUrl: string,
  text: string,
  time: number,
  problem: PumpEnergyProblem,
  formulation?: WaterFormulation,
  options?: WaterNlpOptions,
  opts?: WaterRunOptions,
): Promise<PumpEnergySolution>;
export function optimizeWaterEnergy(
  wasmUrl: string,
  text: string,
  time: number,
  problem: PumpEnergyProblem,
  formulation: WaterFormulation = "nc",
  options: WaterNlpOptions = {},
  opts?: WaterRunOptions | WaterControlledOptions,
): Promise<PumpEnergySolution | WaterOutcome<PumpEnergySolution>> {
  return solve<PumpEnergySolution>(
    wasmUrl,
    "energy",
    { text, time, problem, formulation, options },
    opts,
  );
}

/** A pump schedule using the file conditions at each period start.
 * Set `problem.energy.efficiency` to "Network" for file efficiencies,
 * independently of `problem.prices`. Network prices require a zero peak
 * demand charge. Pass the same problem to {@link waterScheduleBound}. */
export function scheduleWaterPumps(
  wasmUrl: string,
  text: string,
  problem: PumpScheduleProblem,
  formulation: WaterFormulation | undefined,
  options: WaterNlpOptions | undefined,
  opts: WaterControlledOptions,
): Promise<WaterOutcome<PumpScheduleSolution>>;
export function scheduleWaterPumps(
  wasmUrl: string,
  text: string,
  problem: PumpScheduleProblem,
  formulation?: WaterFormulation,
  options?: WaterNlpOptions,
  opts?: WaterRunOptions,
): Promise<PumpScheduleSolution>;
export function scheduleWaterPumps(
  wasmUrl: string,
  text: string,
  problem: PumpScheduleProblem,
  formulation: WaterFormulation = "nc",
  options: WaterNlpOptions = {},
  opts?: WaterRunOptions | WaterControlledOptions,
): Promise<PumpScheduleSolution | WaterOutcome<PumpScheduleSolution>> {
  return solve<PumpScheduleSolution>(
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
