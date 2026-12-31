import { acWorkerOperation, canUseLegacyAcOpf } from "./acopf-protocol.js";
import {
  engineError,
  errorCode,
  errorText,
  engineFailureContext,
  workerEvidence,
  type EngineFailureContext,
} from "./errors.js";
import type {
  AcOpfWorkerRequest,
  AcOpfWorkerResponse,
} from "./acopf-protocol.js";
import { createAcOpfWasi } from "./acopf-wasi.js";
import type {
  SolveEvent,
  SolveResponse,
  StoppedSolve,
} from "./generated/api-types.js";

interface AcOpfExports extends WebAssembly.Exports {
  memory: WebAssembly.Memory;
  tellegen_acopf_alloc(len: number): number;
  tellegen_acopf_dealloc(ptr: number, len: number): void;
  tellegen_acopf_free_payload(ptr: number): void;
  tellegen_acopf_solve(
    modulePtr: number,
    moduleLen: number,
    requestPtr: number,
    requestLen: number,
  ): number;
}

/** Older downloads expose only the original solve entry. */
type ControlledSolve = (
  ...args: [...Parameters<AcOpfExports["tellegen_acopf_solve"]>, withProgress: number]
) => number;

const scope = globalThis as unknown as {
  onmessage: ((event: MessageEvent<AcOpfWorkerRequest>) => void) | null;
  postMessage(message: AcOpfWorkerResponse): void;
  close(): void;
};

const encoder = new TextEncoder();
const decoder = new TextDecoder();

/** Compiled modules by URL, kept for the life of the worker so that only the
 * first solve pays for the fetch and the compile. */
const modules = new Map<string, Promise<WebAssembly.Module>>();

async function fetchAndCompile(url: string): Promise<WebAssembly.Module> {
  const response = await fetch(url);
  if (!response.ok) {
    throw new Error(`AC OPF wasm fetch failed (HTTP ${response.status})`);
  }
  try {
    return await WebAssembly.compileStreaming(
      Promise.resolve(response.clone()),
    );
  } catch {
    return await WebAssembly.compile(await response.arrayBuffer());
  }
}

function compiled(url: string): Promise<WebAssembly.Module> {
  let module = modules.get(url);
  if (!module) {
    module = fetchAndCompile(url);
    modules.set(url, module);
    // A failed fetch or compile is not remembered: the next request retries.
    module.catch(() => modules.delete(url));
  }
  return module;
}

/** A fresh instance of the compiled module. Each solve gets its own memory, so
 * a solve that trapped or grew the heap leaves nothing behind for the next. */
async function instantiate(url: string) {
  const wasi = createAcOpfWasi((text) =>
    console.debug("[acopf]", text.trimEnd()),
  );
  const instance = await WebAssembly.instantiate(
    await compiled(url),
    wasi.imports,
  );
  wasi.bind(instance);
  const exports = instance.exports as AcOpfExports;
  for (const name of [
    "tellegen_acopf_alloc",
    "tellegen_acopf_dealloc",
    "tellegen_acopf_free_payload",
    "tellegen_acopf_solve",
  ] as const) {
    if (typeof exports[name] !== "function") {
      throw new Error(`AC OPF wasm is missing its ${name} export`);
    }
  }
  return { exports, listen: wasi.listen };
}

// WebAssembly hands an i32 to JavaScript as signed, so an address above 2 GiB
// arrives negative; `>>> 0` reads it as the unsigned address it is.

function copyInput(exports: AcOpfExports, text: string): [number, number] {
  const bytes = encoder.encode(text);
  const ptr = exports.tellegen_acopf_alloc(bytes.length) >>> 0;
  if (!ptr) throw new Error("AC OPF wasm allocation failed");
  new Uint8Array(exports.memory.buffer, ptr, bytes.length).set(bytes);
  return [ptr, bytes.length];
}

function readPayload(exports: AcOpfExports, address: number): unknown {
  const ptr = address >>> 0;
  if (!ptr) throw new Error("AC OPF wasm returned no payload");
  const memory = new Uint8Array(exports.memory.buffer);
  if (ptr + 4 > memory.length)
    throw new Error("AC OPF wasm returned an invalid pointer");
  const len = new DataView(exports.memory.buffer).getUint32(ptr, true);
  if (ptr + 4 + len > memory.length) {
    throw new Error("AC OPF wasm returned an invalid payload length");
  }
  const text = decoder.decode(memory.subarray(ptr + 4, ptr + 4 + len));
  exports.tellegen_acopf_free_payload(ptr);
  return JSON.parse(text) as unknown;
}

scope.onmessage = async ({ data }: MessageEvent<AcOpfWorkerRequest>) => {
  const started = performance.now();
  let stage: EngineFailureContext["stage"] = "initialize";
  try {
    const { exports, listen } = await instantiate(data.wasmUrl);
    const distribution = data.operation === "mc_opf";
    const candidate = distribution
      ? exports.tellegen_mc_opf_solve_v1
      : exports.tellegen_acopf_solve_controlled;
    if (distribution && typeof candidate !== "function") {
      scope.postMessage({
        type: "error",
        code: "unsupported",
        message: "Update the AC OPF download to run distribution OPF.",
      });
      return;
    }
    if (data.type === "probe") {
      scope.postMessage(distribution ? { type: "ready", distribution: 1 } : { type: "ready" });
      return;
    }
    stage = "execute";
    const request = JSON.parse(data.requestJson) as Record<string, unknown>;
    const solveControlled =
      (distribution || data.progress !== undefined) && typeof candidate === "function"
        ? (candidate as ControlledSolve)
        : undefined;
    let requestJson = data.requestJson;
    if (typeof candidate !== "function" && request.formulation === "acopf" && request.settings) {
      const effective = request.settings as Record<string, unknown>;
      const defaults = effective.opf_start === undefined || effective.opf_start === "case";
      if (!defaults || effective.soft_limits || Object.keys(effective).some(
        (key) => !["opf_start", "soft_limits", "soft_limit_penalty"].includes(key)
      )) {
        scope.postMessage({ type: "error", code: "unsupported", message: "Update the AC OPF download to use these settings." });
        return;
      }
      delete request.settings;
      requestJson = JSON.stringify(request);
    }
    if (data.progress !== undefined && !solveControlled) {
      if (!canUseLegacyAcOpf(request)) {
        scope.postMessage({
          type: "error",
          code: "unsupported",
          message: "Update the AC OPF download to use these settings.",
        });
        return;
      }
      // Older assets reject the browser's iteration budget and log level.
      delete request.solver;
      requestJson = JSON.stringify(request);
    }
    const moduleInput = copyInput(exports, data.moduleJson);
    const requestInput = copyInput(exports, requestJson);
    try {
      if (solveControlled && data.progress) {
        listen((eventJson) => {
          scope.postMessage({
            type: "progress",
            event: JSON.parse(eventJson) as SolveEvent,
          });
        });
      }
      const mode = !data.progress ? 0 : data.everyIteration ? 2 : 1;
      const output = solveControlled
        ? solveControlled(...moduleInput, ...requestInput, mode)
        : exports.tellegen_acopf_solve(...moduleInput, ...requestInput);
      stage = "receive";
      const value = readPayload(exports, output) as { error?: unknown; outcome?: unknown };
      if (typeof value?.error === "string") {
        stage = "execute";
        const reason = engineError(value.error, errorCode(value));
        reason.failure = {
          kind: "engine",
          operation: acWorkerOperation(data),
          stage,
        };
        throw reason;
      }
      if (distribution) {
        stage = "send";
        scope.postMessage({
          type: "distribution",
          response: value as
            | import("./generated/dispatch-types.js").Inventory
            | import("./generated/dispatch-types.js").Report,
        });
        return;
      }
      if (solveControlled && value.outcome !== "solved" && value.outcome !== "stopped")
        throw new Error("AC OPF worker received an invalid solve outcome");
      stage = "send";
      if (solveControlled && value.outcome === "stopped") {
        const { outcome: _, ...stopped } = value;
        scope.postMessage({
          type: "stopped",
          stopped: stopped as unknown as StoppedSolve,
        });
        return;
      }
      if (solveControlled) delete value.outcome;
      if (request.scenario === "metrics") {
        scope.postMessage({
          type: "scenario_metrics",
          response: value as import("./index.js").ScenarioMetrics,
        });
      } else if (request.scenario === "solve") {
        const scenario = value as {
          response: SolveResponse;
          moduleJson: string;
        };
        scope.postMessage({
          type: "scenario_solve",
          response: scenario.response,
          moduleJson: scenario.moduleJson,
        });
      } else if (request.load_service) {
        scope.postMessage({
          type: "service_result",
          response: value as import("./load-service.js").LoadServiceReport,
        });
      } else if (request.ac_dc === true) {
        scope.postMessage({
          type: "joint_result",
          response: value as import("./dc-grid.js").AcDcSolution,
        });
      } else {
        scope.postMessage({ type: "result", response: value as SolveResponse });
      }
    } finally {
      listen(undefined);
      exports.tellegen_acopf_dealloc(...moduleInput);
      exports.tellegen_acopf_dealloc(...requestInput);
    }
  } catch (error) {
    scope.postMessage({
      type: "error",
      message: errorText(error),
      code: errorCode(error) ?? "internal",
      failure: {
        ...(engineFailureContext(error) ?? {
          kind: "worker",
          operation: acWorkerOperation(data),
          stage,
        }),
        evidence: {
          ...workerEvidence(error, started),
          ...(error instanceof WebAssembly.RuntimeError
            ? { event: "wasm_trap" }
            : {}),
        },
      },
    });
  }
};
