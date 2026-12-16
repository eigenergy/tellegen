import type { SolveEvent } from "./generated/api-types.js";
import type {
  WaterSolveControl,
  WaterStopped,
} from "./generated/water-types.js";
import type { WaterProgress, WaterRunOptions } from "./water.js";

export type WaterSolveEvent =
  | Exclude<SolveEvent, { event: "checkpoint" }>
  | { event: "checkpoint"; point: WaterStopped }
  | Extract<
      WaterProgress,
      { Layout: unknown } | { Instant: unknown } | { Refit: unknown }
    >;

export type WaterOutcome<T> =
  | { kind: "solved"; result: T }
  | { kind: "stopped"; stopped: WaterStopped; partial: T | null };

export interface WaterControlledOptions extends Omit<
  WaterRunOptions,
  "onProgress"
> {
  /** Opt into a stopped outcome and the common solve events. */
  control: WaterSolveControl;
  onProgress?: (event: WaterSolveEvent) => void;
}

function record(value: unknown): value is Record<string, unknown> {
  return !!value && typeof value === "object" && !Array.isArray(value);
}

function nonnegative(value: unknown): value is number {
  return typeof value === "number" && Number.isFinite(value) && value >= 0;
}

function count(value: unknown): value is number {
  return nonnegative(value) && Number.isSafeInteger(value);
}

function stopped(value: unknown): value is WaterStopped {
  return (
    record(value) &&
    (value.reason === "requested" ||
      value.reason === "time_limit" ||
      value.reason === "iteration_limit") &&
    count(value.iterations) &&
    nonnegative(value.elapsed_s) &&
    typeof value.phase === "string" &&
    (value.max_violation === null || nonnegative(value.max_violation)) &&
    value.feasible === null &&
    value.response === null
  );
}

function validEvent(value: unknown): value is WaterSolveEvent {
  if (!record(value)) return false;
  switch (value.event) {
    case "phase":
      return typeof value.label === "string";
    case "iteration":
      return (
        count(value.iteration) &&
        nonnegative(value.elapsed_s) &&
        Number.isFinite(value.objective) &&
        typeof value.restoration === "boolean" &&
        nonnegative(value.primal_infeasibility) &&
        nonnegative(value.dual_infeasibility) &&
        nonnegative(value.barrier)
      );
    case "checkpoint":
      return stopped(value.point);
    case undefined:
      return (
        (record(value.Layout) &&
          Array.isArray(value.Layout.nodes) &&
          Array.isArray(value.Layout.links)) ||
        (record(value.Instant) && record(value.Instant.step)) ||
        (record(value.Refit) && count(value.Refit.refit))
      );
    default:
      return false;
  }
}

/** A terminated worker cannot send its final event. Retain just the latest
 * diagnostics, without retaining or fabricating a hydraulic solution. */
export class ControlledRun {
  private readonly started = performance.now();
  private phase = "Loading water worker";
  private iterations = 0;
  private violation: number | null = null;
  readonly control: WaterSolveControl;

  constructor(private readonly opts: WaterControlledOptions) {
    const control = opts.control;
    if (
      !record(control) ||
      Object.keys(control).some(
        (key) =>
          !["time_limit_s", "max_iterations", "checkpoint_interval_s"].includes(
            key,
          ),
      )
    )
      throw new Error("invalid water solve control");
    const {
      time_limit_s: time,
      max_iterations: limit,
      checkpoint_interval_s: interval,
    } = control;
    if (time !== undefined && (!nonnegative(time) || time === 0))
      throw new Error("time_limit_s must be finite and positive");
    if (
      limit !== undefined &&
      (!count(limit) || limit < 1 || limit > 2147483647)
    )
      throw new Error("max_iterations must be an integer from 1 to 2147483647");
    if (interval !== undefined && !nonnegative(interval))
      throw new Error("checkpoint_interval_s must be finite and nonnegative");
    this.control = { ...control };
  }

  validOutcome(
    op: string,
    value: unknown,
    validResult: (op: string, result: unknown) => boolean,
  ): boolean {
    if (!record(value)) return false;
    if (value.kind === "solved")
      return (
        validResult(op, value.result) &&
        (op !== "simulate" ||
          (record(value.result) && value.result.stopped === false))
      );
    return (
      value.kind === "stopped" &&
      stopped(value.stopped) &&
      (value.partial === null ||
        (op === "simulate" &&
          validResult(op, value.partial) &&
          record(value.partial) &&
          value.partial.stopped === true &&
          count(value.partial.steps_streamed) &&
          value.partial.steps_streamed > 0))
    );
  }

  report(value: unknown): void {
    if (!validEvent(value)) throw new Error("invalid water solve event");
    if ("event" in value) {
      switch (value.event) {
        case "phase":
          this.phase = value.label;
          break;
        case "iteration":
          this.iterations = value.iteration;
          this.violation = value.primal_infeasibility;
          break;
        case "checkpoint":
          this.phase = value.point.phase;
          this.iterations = value.point.iterations;
          this.violation = value.point.max_violation;
          break;
      }
    }
    try {
      this.opts.onProgress?.(value);
    } catch {
      // A listener cannot interrupt a solve by throwing.
    }
  }

  abort(): WaterOutcome<never> {
    const reason = this.opts.signal?.reason;
    return {
      kind: "stopped",
      stopped: {
        reason:
          reason instanceof Error && reason.name === "TimeoutError"
            ? "time_limit"
            : "requested",
        iterations: this.iterations,
        max_violation: this.violation,
        elapsed_s: (performance.now() - this.started) / 1000,
        phase: this.phase,
        feasible: null,
        response: null,
      },
      partial: null,
    };
  }
}
