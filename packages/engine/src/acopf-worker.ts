import { engineError, errorCode, errorText } from "./errors.js";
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

/** The controlled solve export; absent from assets built before progress
 * reporting, which then solve through \`tellegen_acopf_solve\`. */
type ControlledSolve = (
  modulePtr: number,
  moduleLen: number,
  requestPtr: number,
  requestLen: number,
  withProgress: number,
) => number;

/** A request for an asset built before progress reporting, whose engine
 * refuses the newer fields: the iteration limit is dropped (that engine keeps
 * its own), and a start or soft limits it cannot honour are refused. */
function legacyRequest(request: Record<string, unknown>): string {
  if (request.opf_start !== undefined || request.soft_limits !== undefined) {
    throw new Error(
      "This AC OPF download predates starting points and soft limits; update it, or clear those settings",
    );
  }
  const { solver: _, ...rest } = request;
  return JSON.stringify(rest);
}

function controlledSolve(exports: AcOpfExports): ControlledSolve | undefined {
  const candidate = exports["tellegen_acopf_solve_controlled"];
  return typeof candidate === "function"
    ? (candidate as ControlledSolve)
    : undefined;
}

interface Instantiated {
  exports: AcOpfExports;
  listen(next: ((eventJson: string) => boolean | void) | undefined): void;
}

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
async function instantiate(url: string): Promise<Instantiated> {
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

function copyInput(exports: AcOpfExports, text: string): [number, number] {
  const bytes = encoder.encode(text);
  const ptr = exports.tellegen_acopf_alloc(bytes.length);
  if (!ptr) throw new Error("AC OPF wasm allocation failed");
  new Uint8Array(exports.memory.buffer, ptr, bytes.length).set(bytes);
  return [ptr, bytes.length];
}

function readPayload(exports: AcOpfExports, ptr: number): unknown {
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
  try {
    const { exports, listen } = await instantiate(data.wasmUrl);
    if (data.type === "probe") {
      scope.postMessage({ type: "ready" });
      return;
    }
    const request = JSON.parse(data.requestJson) as Record<string, unknown>;
    const jointRequest = request.ac_dc === true;
    const solveControlled = jointRequest ? undefined : controlledSolve(exports);
    const controlled = solveControlled !== undefined;
    const requestJson =
      controlled || jointRequest ? data.requestJson : legacyRequest(request);
    const moduleInput = copyInput(exports, data.moduleJson);
    const requestInput = copyInput(exports, requestJson);
    try {
      if (controlled && data.progress) {
        listen((eventJson) => {
          scope.postMessage({
            type: "progress",
            event: JSON.parse(eventJson) as SolveEvent,
          });
        });
      }
      const value = readPayload(
        exports,
        solveControlled
          ? solveControlled(
              ...moduleInput,
              ...requestInput,
              data.progress ? 1 : 0,
            )
          : exports.tellegen_acopf_solve(...moduleInput, ...requestInput),
      ) as { error?: unknown; outcome?: unknown };
      listen(undefined);
      if (typeof value?.error === "string")
        throw engineError(value.error, errorCode(value));
      if (controlled && value.outcome === "stopped") {
        const { outcome: _, ...stopped } = value;
        scope.postMessage({
          type: "stopped",
          stopped: stopped as unknown as StoppedSolve,
        });
        return;
      }
      if (controlled) delete value.outcome;
      if (jointRequest) {
        scope.postMessage({
          type: "joint_result",
          response: value as import("./dc-grid.js").AcDcSolution,
        });
      } else {
        scope.postMessage({ type: "result", response: value as SolveResponse });
      }
    } finally {
      exports.tellegen_acopf_dealloc(...moduleInput);
      exports.tellegen_acopf_dealloc(...requestInput);
    }
  } catch (error) {
    scope.postMessage({
      type: "error",
      message: errorText(error),
      code: errorCode(error),
    });
  }
};
