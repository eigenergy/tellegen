/** Where engine requests execute. The worker host is the default in browsers:
 * the wasm instance lives in a dedicated module worker, so a multi-second
 * solve never blocks the page. The direct host runs the same requests on the
 * calling thread; it serves environments without workers (SSR, Node) and is
 * the replay target when the worker errors before its first response — the
 * failure mode of a browser that cannot run module workers. */

import {
  engineError,
  engineFailureContext,
  failureError,
  workerEvidence,
  type EngineFailureContext,
} from "./errors.js";
import { directEngine } from "./module.js";
import type {
  EngineHandles,
  EngineRequest,
  EngineValue,
  WorkerRequest,
  WorkerResponse,
} from "./protocol.js";

/** An engine answer with the time the executing thread spent producing it.
 * `engineMs` is null when the host cannot separate it from transfer time. */
export interface TimedEngineValue {
  value: EngineValue;
  engineMs: number | null;
}

export interface EngineHost {
  /** Where requests execute: a dedicated worker, or the calling thread. A
   * worker host that had to fall back to the calling thread reports
   * `"direct"` from then on, so a caller can say the page may pause. */
  readonly kind: "worker" | "direct";
  call(req: EngineRequest): Promise<EngineValue>;
  /** `call`, also reporting engine-side time for latency breakdowns. */
  callTimed?(req: EngineRequest): Promise<TimedEngineValue>;
  /** Finish the current exact trial, then preserve a cancelled planning record. */
  requestStop?(): void;
  /** Stop this host's current work. Returns false for the direct host, whose
   * synchronous wasm call cannot be interrupted. Callers still check the
   * signal when the call returns and discard an aborted result. */
  cancel?(reason: Error): boolean;
}

// Module initialization is shared. Each host owns its own handle table.
interface DirectState {
  handles?: EngineHandles;
}
const sharedState: DirectState = {};

/** Run a request and report engine time, on any host. */
export async function callTimed(
  host: EngineHost,
  req: EngineRequest,
): Promise<TimedEngineValue> {
  if (host.callTimed) return host.callTimed(req);
  return { value: await host.call(req), engineMs: null };
}

async function runTimed(
  state: DirectState,
  req: EngineRequest,
  cancelled?: () => boolean,
): Promise<TimedEngineValue> {
  const began = performance.now();
  let stage: EngineFailureContext["stage"] = "initialize";
  try {
    const { mod, protocol } = await directEngine();
    const handles = (state.handles ??= protocol.emptyHandles());
    stage = "execute";
    const started = performance.now();
    const value = await protocol.runRequest(mod, handles, req, cancelled);
    return { value, engineMs: performance.now() - started };
  } catch (error) {
    throw failureError(
      error,
      engineFailureContext(error) ?? {
        kind: "engine",
        operation: req.op,
        stage,
        evidence: workerEvidence(error, began),
      },
    );
  }
}

export const directHost: EngineHost = {
  kind: "direct",
  async call(req) {
    return (await runTimed(sharedState, req)).value;
  },
  callTimed(req) {
    return runTimed(sharedState, req);
  },
  cancel() {
    return false;
  },
};

interface PendingCall {
  started: number;
  req: EngineRequest;
  resolve: (value: TimedEngineValue) => void;
  reject: (error: Error) => void;
}

/** Called when a worker host stops serving: `replacement` is the host its
 * requests moved to, or null when callers should build a fresh one. */
type Retire = (host: EngineHost, replacement: EngineHost | null) => void;

class WorkerHost implements EngineHost {
  #worker: Worker;
  #seq = 0;
  #pending = new Map<number, PendingCall>();
  #answered = false;
  /** Set once the worker is unusable: with a forward host when it never
   * answered (requests reroute there), without one when it crashed mid
   * session (requests reject; the next engineHost() spawns a fresh worker). */
  #failed: { forward: EngineHost | null; error: Error } | null = null;

  constructor(
    worker: Worker,
    private readonly fallback: EngineHost = directHost,
    private readonly retire: Retire = retireShared,
  ) {
    this.#worker = worker;
    worker.onmessage = (ev: MessageEvent<WorkerResponse>) => {
      this.#answered = true;
      if (ev.data && typeof ev.data === "object" && "type" in ev.data) {
        if (ev.data.type !== "ready") {
          this.#fail(
            new Error("Engine worker returned an unknown message"),
            "receive",
            { event: "invalid_message" },
            false,
          );
        }
        return;
      }
      if (
        !ev.data ||
        typeof ev.data.ok !== "boolean" ||
        !Number.isSafeInteger(ev.data.id) ||
        (!ev.data.ok && typeof ev.data.error !== "string")
      ) {
        this.#fail(
          new Error("Engine worker returned an invalid response"),
          "receive",
          { event: "invalid_message" },
          false,
        );
        return;
      }
      const pending = this.#pending.get(ev.data.id);
      if (pending) {
        this.#pending.delete(ev.data.id);
        if (ev.data.ok)
          pending.resolve({
            value: ev.data.value,
            engineMs: ev.data.worker_ms ?? null,
          });
        else {
          const cause = engineError(ev.data.error, ev.data.code);
          if (ev.data.island_references !== undefined)
            cause.island_references = ev.data.island_references;
          const failure: EngineFailureContext = engineFailureContext(
            ev.data,
          ) ?? {
            kind: ev.data.fatal ? "worker" : "engine",
            operation: pending.req.op,
            stage: "execute",
          };
          pending.reject(
            failureError(cause, {
              ...failure,
              evidence: {
                request_id: ev.data.id,
                ...workerEvidence(cause, pending.started),
                ...failure.evidence,
              },
            }),
          );
        }
      }
      // The worker closes itself after a trap, so no error event follows.
      // Fail here instead, which rejects the rest of the queue and drops the
      // host so the next call builds a fresh worker.
      if (!ev.data.ok && ev.data.fatal) {
        this.#fail(
          new Error(ev.data.error),
          "execute",
          { event: "wasm_trap", triggering_request_id: ev.data.id },
          false,
        );
      }
    };
    worker.onerror = (event) =>
      this.#fail(
        event.error ?? new Error(event.message || "engine worker failed"),
        this.#answered ? "execute" : "start",
        {
          event: "error",
          ...(event.lineno ? { line: event.lineno, column: event.colno } : {}),
        },
        true,
      );
    worker.onmessageerror = () =>
      this.#fail(
        new Error("engine worker message failed"),
        "receive",
        { event: "messageerror" },
        false,
      );
  }

  get kind(): "worker" | "direct" {
    return this.#failed?.forward?.kind ?? "worker";
  }

  #fail(
    cause: Error,
    stage: EngineFailureContext["stage"],
    evidence: EngineFailureContext["evidence"],
    startupFallback: boolean,
  ) {
    const error = failureError(cause, {
      kind: "worker",
      operation: "worker",
      stage,
      evidence,
    });
    if (this.#failed) return;
    const pending = [...this.#pending.values()];
    this.#pending.clear();
    this.#worker.terminate();
    if (!this.#answered && startupFallback) {
      // The worker never started (module workers unsupported, script blocked):
      // everything moves to the main thread, including the pending requests —
      // their study handles stay valid because the caller allocated them.
      this.#failed = { forward: this.fallback, error };
      this.retire(this, this.fallback);
      for (const p of pending)
        callTimed(this.fallback, p.req).then(p.resolve, (error) => {
          const failure: EngineFailureContext = engineFailureContext(error) ?? {
            kind: "engine",
            operation: p.req.op,
            stage: "execute",
          };
          p.reject(
            failureError(error, {
              ...failure,
              evidence: {
                ...failure.evidence,
                startup_worker_error: cause.message,
              },
            }),
          );
        });
      return;
    }
    // A crash mid session loses the worker's studies; callers see their next
    // call fail, drop the study handle, and rebuild against a fresh worker.
    this.#failed = { forward: null, error };
    this.retire(this, null);
    for (const p of pending)
      p.reject(
        failureError(cause, {
          kind: "worker",
          operation: p.req.op,
          stage,
          evidence: { ...workerEvidence(cause, p.started), ...evidence },
        }),
      );
  }

  async call(req: EngineRequest): Promise<EngineValue> {
    return (await this.callTimed(req)).value;
  }

  callTimed(req: EngineRequest): Promise<TimedEngineValue> {
    const failed = this.#failed;
    if (failed) {
      if (failed.forward) return callTimed(failed.forward, req);
      const context = engineFailureContext(failed.error);
      return Promise.reject(
        context
          ? failureError(failed.error, { ...context, operation: req.op })
          : failed.error,
      );
    }
    return new Promise((resolve, reject) => {
      const id = ++this.#seq;
      const started = performance.now();
      this.#pending.set(id, { req, resolve, reject, started });
      const msg: WorkerRequest = { ...req, id };
      try {
        this.#worker.postMessage(msg);
      } catch (error) {
        this.#pending.delete(id);
        reject(
          failureError(error, {
            kind: "worker",
            operation: req.op,
            stage: "send",
            evidence: { ...workerEvidence(error, started), request_id: id },
          }),
        );
      }
    });
  }

  requestStop(): void {
    for (const [id, pending] of this.#pending) {
      if (
        pending.req.op === "study_document_run" ||
        pending.req.op === "saved_document_run"
      ) {
        try {
          this.#worker.postMessage({ op: "cancel_study_operation", id });
        } catch (cause) {
          this.#fail(
            cause instanceof Error ? cause : new Error(String(cause)),
            "send",
            { event: "cancel_post_failed", request_id: id },
            false,
          );
          return;
        }
      }
    }
    this.#failed?.forward?.requestStop?.();
  }

  cancel(reason: Error): boolean {
    if (this.#failed) return false;
    const pending = [...this.#pending.values()];
    this.#pending.clear();
    this.#worker.terminate();
    this.#failed = { forward: null, error: reason };
    this.retire(this, null);
    for (const call of pending) call.reject(reason);
    return true;
  }
}

let activeHost: EngineHost | null = null;

function retireShared(host: EngineHost, replacement: EngineHost | null): void {
  if (activeHost === host) activeHost = replacement;
}

export function engineHost(): EngineHost {
  activeHost ??= createHost();
  return activeHost;
}

/** A separate worker host for interruptible long running work. Terminating it
 * does not invalidate the interactive studies held by the shared host. A
 * runtime without Worker falls back to synchronous wasm: cancellation then
 * discards the result when the call returns. */
export function isolatedEngineHost(): EngineHost {
  const fallback = isolatedDirectHost();
  return createHost(fallback);
}

let activeSynthHost: EngineHost | null = null;

/** The long-lived host for synthetic grid generation: a third worker, so
 * cancelling a generation (which terminates it) never touches the studies of
 * the interactive host, and the places table loads once per worker rather
 * than once per run. Created on first use, dropped by `cancel` or a crash,
 * and created again for the next session. Without Worker support it runs on
 * the calling thread, where a stop takes effect between stages. */
export function synthEngineHost(): EngineHost {
  activeSynthHost ??= createHost(isolatedDirectHost(), (host, replacement) => {
    if (activeSynthHost === host) activeSynthHost = replacement;
  });
  return activeSynthHost;
}

function isolatedDirectHost(): EngineHost {
  const state: DirectState = {};
  let stopGeneration = 0;
  function run(req: EngineRequest) {
    const generation = stopGeneration;
    return runTimed(state, req, () => generation !== stopGeneration);
  }
  return {
    kind: "direct",
    async call(req) {
      return (await run(req)).value;
    },
    callTimed: run,
    requestStop() {
      stopGeneration++;
    },
    cancel() {
      stopGeneration++;
      return false;
    },
  };
}

function createHost(
  fallback: EngineHost = directHost,
  retire: Retire = retireShared,
): EngineHost {
  if (typeof Worker === "undefined") return fallback;
  try {
    return new WorkerHost(
      new Worker(new URL("./worker.js", import.meta.url), { type: "module" }),
      fallback,
      retire,
    );
  } catch {
    return fallback;
  }
}
