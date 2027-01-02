/** The `@tellegen/engine/simulation` entry: OpenDSS time simulations in their
 * own worker. The worker solves short batches of steps, so a run reports
 * progress and stops between them while the shared engine keeps answering.
 * Apart from the main entry, which every page loads. */
import { boundedJson, packFiles, type CollectionFile } from "./collection.js";
import { isolatedEngineHost, type EngineHost } from "./host.js";
import type { McComplex, McPfOptions } from "./index.js";
import { parseApiResult } from "./result-validation.js";

export type { CollectionFile };

/** What to record at every step, by the names in the case. Letter case is
 * ignored. */
export interface McRecording {
  /** Buses whose terminal voltages to record; `all` takes every bus. */
  voltages?: string[];
  /** Equipment whose terminal currents and powers to record, as `KIND.NAME`
   * with the kind `line`, `transformer`, `load` or `source`. */
  flows?: string[];
}

export interface McSimulationRequest {
  solver?: {
    power_flow?: McPfOptions;
    /** How often a step that does not converge is tried again with half the
     * damping factor. */
    max_retries?: number;
  };
  record?: McRecording;
  /** Run a case whose script leaves controls on, without them. */
  controls_off?: boolean;
}

/** One recorded number per step. Currents and powers are positive into a
 * line, transformer or load, and out of a source. */
export interface McChannel {
  quantity:
    | "voltage_v"
    | "voltage_deg"
    | "current_a"
    | "current_deg"
    | "p_w"
    | "q_var";
  /** `kind.name`, or null for a voltage. */
  element: string | null;
  bus: string;
  terminal: string;
  /** Set only if the equipment has several ports at this terminal. */
  port: number | null;
}

export type McStepColumn =
  | "time_s"
  | "retried"
  | "damping"
  | "iterations"
  | "min_load_voltage_pu"
  | "max_load_voltage_pu"
  | "source_p_w"
  | "source_q_var"
  | "load_p_w"
  | "load_q_var"
  | "loss_p_w"
  | "loss_q_var"
  | "source_impedance_loss_p_w"
  | "source_impedance_loss_q_var";

export interface McSimulationInfo {
  step_count: number;
  step_s: number;
  step_columns: McStepColumn[];
  channels: McChannel[];
  /** What the import changed or left out. */
  warnings: string[];
}

export interface McVoltageExtreme {
  voltage_pu: number;
  load: string;
  branch: number;
  bus: string;
  step_index: number;
  sample_time_s: number;
}

/** Totals over the completed steps. Energies are in watt-hours (`re`) and
 * var-hours (`im`). */
export interface McSimulationTotals {
  steps: number;
  duration_s: number;
  retried_steps: number;
  source_energy_wh: McComplex;
  load_energy_wh: McComplex;
  loss_energy_wh: McComplex;
  /** Lost in the impedance of OpenDSS sources, in neither figure above. */
  source_impedance_loss_wh: McComplex;
  peak_source_power: {
    p_w: number;
    step_index: number;
    sample_time_s: number;
  } | null;
  lowest_load_voltage: McVoltageExtreme | null;
  highest_load_voltage: McVoltageExtreme | null;
  outside_voltage_band_s: number;
}

export interface McStepFailure {
  step_index: number;
  sample_time_s: number;
  damping: number[];
  message: string;
}

export interface McSimulationProgress {
  completed_steps: number;
  /** `running` while steps remain, also after a stop. */
  status: "running" | "finished" | { failed: McStepFailure };
  totals: McSimulationTotals;
}

export interface McSimulationRunOptions {
  /** Called after every batch, some twenty times a second. */
  onProgress?: (progress: McSimulationProgress) => void;
  /** Stop after this many further steps. */
  maxSteps?: number;
}

/** Solving time between progress reports. A stop waits at most this long and
 * one step more. */
const BATCH_MS = 50;
/** Recorded numbers live in the page, apart from the engine's own memory. */
const MAX_RECORDED_BYTES = 512 * 1024 * 1024;

const abortError = () =>
  new DOMException("Simulation cancelled", "AbortError");

/** A prepared time simulation and the steps completed so far.
 *
 * `run` solves steps until the end, a failed step or a {@link stop}, and can
 * be called again to go on. The completed steps stay readable after a stop, a
 * failure, a cancellation and {@link free}. */
export class BrowserMcSimulation {
  readonly #host: EngineHost;
  readonly #width: number;
  readonly #rows: Float64Array;
  #completed = 0;
  #progress: McSimulationProgress | null = null;
  #running = false;
  #stop = false;
  #closed: Error | null = null;
  #detach: () => void;

  /** @internal Use {@link createMcSimulation}. */
  constructor(
    host: EngineHost,
    readonly info: McSimulationInfo,
    signal?: AbortSignal,
  ) {
    this.#host = host;
    this.#width = info.step_columns.length + info.channels.length;
    const bytes = info.step_count * this.#width * 8;
    if (bytes > MAX_RECORDED_BYTES)
      throw new Error(
        `recording ${info.channels.length} values over ${info.step_count} steps needs ${Math.ceil(bytes / 2 ** 20)} MiB, more than the ${MAX_RECORDED_BYTES / 2 ** 20} MiB limit; record fewer buses or less equipment`,
      );
    this.#rows = new Float64Array(info.step_count * this.#width);
    const abort = () => this.#close(abortError());
    signal?.addEventListener("abort", abort, { once: true });
    this.#detach = () => signal?.removeEventListener("abort", abort);
  }

  get completedSteps(): number {
    return this.#completed;
  }

  /** The latest progress, or null before the first batch. */
  get progress(): McSimulationProgress | null {
    return this.#progress;
  }

  /** Solve further steps. Resolves with the progress at the end, at a step
   * that failed, or after a stop. Rejects with an `AbortError` if the
   * simulation's signal is aborted. */
  async run(
    options: McSimulationRunOptions = {},
  ): Promise<McSimulationProgress> {
    if (this.#running) throw new Error("the simulation is already running");
    const { maxSteps } = options;
    if (maxSteps !== undefined && !(Number.isInteger(maxSteps) && maxSteps >= 0))
      throw new Error("maxSteps must be a whole number of steps");
    this.#running = true;
    this.#stop = false;
    const end = this.#completed + (maxSteps ?? Infinity);
    try {
      for (;;) {
        if (this.#closed) throw this.#closed;
        const progress = await this.#advance(
          Math.min(end - this.#completed, this.info.step_count),
        );
        try {
          options.onProgress?.(progress);
        } catch (error) {
          console.error("simulation progress listener failed", error);
        }
        if (
          progress.status !== "running" ||
          this.#stop ||
          this.#completed >= end
        )
          return progress;
        // Without a worker the steps run on this thread: let it draw.
        if (this.#host.kind === "direct")
          await new Promise((resolve) => setTimeout(resolve, 0));
      }
    } finally {
      this.#running = false;
    }
  }

  async #advance(maxSteps: number): Promise<McSimulationProgress> {
    const value = await this.#host.call({
      op: "mc_simulation_advance",
      simulation: HANDLE,
      max_steps: maxSteps,
      budget_ms: BATCH_MS,
    });
    if (this.#closed) throw this.#closed;
    if (
      value === null ||
      typeof value !== "object" ||
      !("kind" in value) ||
      value.kind !== "mc_simulation_batch"
    )
      throw new Error("Engine returned an invalid simulation batch");
    const progress = await parseApiResult<McSimulationProgress>(
      "mc_simulation_progress",
      value.progress,
    );
    const added = progress.completed_steps - this.#completed;
    if (
      added < 0 ||
      progress.completed_steps > this.info.step_count ||
      value.rows.length !== added * this.#width
    )
      throw new Error("Engine returned a simulation batch of the wrong size");
    this.#rows.set(value.rows, this.#completed * this.#width);
    this.#completed = progress.completed_steps;
    this.#progress = progress;
    return progress;
  }

  /** End the current run after its batch. Its steps are kept, and `run` can go
   * on from there. */
  stop(): void {
    this.#stop = true;
  }

  /** One value over the completed steps: a step column by name, or a channel
   * by its position in `info.channels`. */
  series(column: McStepColumn | number): Float64Array {
    const steps = this.info.step_columns;
    const at =
      typeof column === "number"
        ? steps.length + column
        : steps.indexOf(column);
    if (!Number.isInteger(at) || at < 0 || at >= this.#width ||
      (typeof column === "number" && column < 0))
      throw new Error(`the simulation has no column ${column}`);
    const values = new Float64Array(this.#completed);
    for (let step = 0; step < values.length; step++)
      values[step] = this.#rows[step * this.#width + at];
    return values;
  }

  /** Every channel at one completed step, in the order of `info.channels`.
   * This is a view, not a copy. */
  channelsAt(step: number): Float64Array {
    if (!Number.isInteger(step) || step < 0 || step >= this.#completed)
      throw new Error(`step ${step} is not complete`);
    const start = step * this.#width;
    return this.#rows.subarray(
      start + this.info.step_columns.length,
      start + this.#width,
    );
  }

  #close(reason: Error): void {
    if (this.#closed) return;
    this.#closed = reason;
    this.#detach();
    // The worker holds nothing else, so ending it frees everything.
    if (!this.#host.cancel?.(reason))
      void this.#host
        .call({ op: "mc_simulation_free", simulation: HANDLE })
        .catch(() => {});
  }

  /** End the worker. */
  free(): void {
    this.#close(new Error("the simulation was closed"));
  }
}

/** A host serves one simulation. */
const HANDLE = 1;

/** Import an OpenDSS script with the files it reads, factor the network and
 * solve the first step. `main` is the path of the script in `files`. Aborting
 * `signal` ends the worker at once, during this call or a later run. */
export async function createMcSimulation(
  files: readonly CollectionFile[],
  main: string,
  request: McSimulationRequest = {},
  signal?: AbortSignal,
): Promise<BrowserMcSimulation> {
  if (signal?.aborted) throw abortError();
  const packed = packFiles(files);
  const text = boundedJson(request);
  const host = isolatedEngineHost();
  const abort = () => void host.cancel?.(abortError());
  signal?.addEventListener("abort", abort, { once: true });
  try {
    const info = await parseApiResult<McSimulationInfo>(
      "mc_simulation_info",
      await host.call({
        op: "mc_simulation_new",
        simulation: HANDLE,
        ...packed,
        main,
        request: text,
      }),
    );
    if (signal?.aborted) throw abortError();
    return new BrowserMcSimulation(host, info, signal);
  } catch (error) {
    // Without a worker the prepared simulation would stay in the shared engine.
    if (!host.cancel?.(new Error("the simulation was closed")))
      void host
        .call({ op: "mc_simulation_free", simulation: HANDLE })
        .catch(() => {});
    throw error;
  } finally {
    signal?.removeEventListener("abort", abort);
  }
}
