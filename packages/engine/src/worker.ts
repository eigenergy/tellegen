/** Dedicated worker entry: owns the wasm instance and the live Study handles,
 * so solver runs, sensitivity calculations, and previews run off the main thread. The
 * message handler attaches synchronously at module evaluation, so requests
 * posted while the wasm still loads queue instead of dropping. Handlers all
 * await the same init promise, so requests execute in arrival order.
 *
 * The wasm glue is imported statically: the worker only spawns on first
 * engine use, so laziness buys nothing here, and a static graph keeps the
 * worker a single chunk (Vite's default worker format cannot code-split). */

import {
  errorCode,
  islandReferences,
  errorText,
  engineFailureContext,
  workerEvidence,
  isPermanentWasmLoadFailure,
  type EngineFailureContext,
} from "./errors.js";
import type { WasmModule } from "./module.js";
import {
  emptyHandles,
  runRequest,
  transferables,
  type WorkerRequest,
  type WorkerResponse,
} from "./protocol.js";
import * as wasm from "./wasm-pkg/tellegen.js";

// Only the hosted build pins the public engine. Other deployments keep their
// own loader URL and credential policy.
declare const __TELLEGEN_ENGINE_INTEGRITY__: string | null;

let wasmReady: Promise<WasmModule> | null = null;
let wasmUnsupported: string | null = null;

function wasmModule(): Promise<WasmModule> {
  if (wasmUnsupported) return Promise.reject(new Error(wasmUnsupported));
  const wasmUrl = new URL("./wasm-pkg/tellegen_bg.wasm", import.meta.url).href;
  wasmReady ??= wasm
    .default({
      // Match the offline install request so WebKit can share the in-flight
      // download. Both requests must specify the same integrity metadata.
      module_or_path:
        typeof __TELLEGEN_ENGINE_INTEGRITY__ === "string"
          ? new Request(wasmUrl, {
              credentials: "omit",
              redirect: "error",
              referrerPolicy: "no-referrer",
              integrity: __TELLEGEN_ENGINE_INTEGRITY__,
            })
          : wasmUrl,
    })
    .then(() => wasm)
    .catch((e) => {
      const message = errorText(e);
      // Don't cache a rejected init: a transient failure must not disable the
      // engine for the whole session. A capability failure is permanent.
      wasmReady = null;
      if (isPermanentWasmLoadFailure(message, e)) wasmUnsupported = message;
      throw e;
    });
  return wasmReady;
}

const handles = emptyHandles();

// Typed view of the dedicated worker global; the package compiles against the
// DOM lib, so DedicatedWorkerGlobalScope is not in scope.
const scope = globalThis as unknown as {
  onmessage: ((ev: MessageEvent<WorkerRequest>) => void) | null;
  postMessage(msg: WorkerResponse, transfer?: Transferable[]): void;
  close(): void;
};

const cancelledOperations = new Set<number>();

/** Milliseconds since the Unix epoch on this thread's high-resolution clock,
 * comparable with the same expression on the page. */
const wallClock = () => performance.timeOrigin + performance.now();

scope.onmessage = async (ev: MessageEvent<WorkerRequest>) => {
  const req = ev.data;
  if (req.op === "cancel_study_operation") {
    cancelledOperations.add(req.id);
    return;
  }
  const received_at = wallClock();
  const began = performance.now();
  let stage: EngineFailureContext["stage"] = "initialize";
  try {
    const mod = await wasmModule();
    stage = "execute";
    const started = performance.now();
    const value = await runRequest(mod, handles, req, () =>
      cancelledOperations.has(req.id),
    );
    const worker_ms = performance.now() - started;
    // Numeric arrays and every preview buffer move to the caller instead of
    // being copied.
    stage = "send";
    scope.postMessage(
      {
        id: req.id,
        ok: true,
        value,
        worker_ms,
        received_at,
        posted_at: wallClock(),
      },
      transferables(value),
    );
  } catch (e) {
    // A Rust panic or a failed allocation is a wasm trap, and a trapped
    // instance is not recoverable: linear memory, the allocator, and every
    // live Study are undefined afterwards. Reporting it as an ordinary error
    // would leave the next solve running against that state and returning
    // numbers that look fine. Answer this request, then take the worker down
    // so the host spawns a clean one.
    const fatal = e instanceof WebAssembly.RuntimeError;
    const kind = fatal || stage !== "execute" ? "worker" : "engine";
    const failure: EngineFailureContext = engineFailureContext(e) ?? {
      kind,
      operation: req.op,
      stage,
      evidence: {
        ...workerEvidence(e, began),
        ...(fatal ? { event: "wasm_trap" } : {}),
      },
    };
    const code =
      errorCode(e) ?? (failure.kind === "worker" ? "internal" : undefined);
    const islands = islandReferences(e);
    scope.postMessage({
      id: req.id,
      ok: false,
      error: errorText(e),
      ...(code !== undefined ? { code } : {}),
      ...(islands !== undefined ? { island_references: islands } : {}),
      failure,
      fatal,
    });
    if (fatal) {
      handles.studies.clear();
      handles.mcPfSessions.clear();
      handles.mcInputs.clear();
      handles.distributionSessions.clear();
      handles.synthSessions.clear();
      wasmReady = null;
      scope.close();
    }
  } finally {
    cancelledOperations.delete(req.id);
  }
};

// Distinguish a script the browser could never start from a crash during the
// first request. The transport can fall back only in the former case.
scope.postMessage({ type: "ready" });
