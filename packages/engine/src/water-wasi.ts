/** The experimental water reactor (`tellegen-water-wasi`, built for
 * `wasm32-wasip1`): instantiation under the minimal WASI host the AC OPF
 * reactor uses, plus the `tellegen_water.progress` import, and the call
 * helper that moves JSON in and out of linear memory. The water worker runs
 * it; tests can run it on the calling thread. */

import { createAcOpfWasi } from "./acopf-wasi.js";

interface WaterExports extends WebAssembly.Exports {
  memory: WebAssembly.Memory;
  tellegen_water_alloc(len: number): number;
  tellegen_water_dealloc(ptr: number, len: number): void;
  tellegen_water_free_payload(ptr: number): void;
  tellegen_water_call(
    opPtr: number,
    opLen: number,
    argsPtr: number,
    argsLen: number,
    withProgress: number,
  ): number;
}

/** Receives one progress report (JSON); `false` asks the solve to stop. */
export type WaterProgressListener = (report: string) => boolean | void;

/** One instantiated reactor. */
export interface WaterInstance {
  /** Run `op` on `args`; the result value, or a thrown error. */
  call(op: string, args: unknown, onProgress?: WaterProgressListener): unknown;
}

/** Characters of stderr kept to explain a trap. */
const STDERR_TAIL = 2000;

const encoder = new TextEncoder();
const decoder = new TextDecoder();

/** A fresh instance of the compiled reactor, with its own memory. */
export async function instantiateWater(
  module: WebAssembly.Module,
): Promise<WaterInstance> {
  // The reactor's stderr: a Rust panic or a failed allocation prints its
  // message there before the module traps (`wasm32-wasip1` aborts on
  // panic), so a trap is reported with the tail of what it printed.
  let stderr = "";
  const wasi = createAcOpfWasi((text) => {
    console.debug("[water]", text.trimEnd());
    stderr = (stderr + text).slice(-STDERR_TAIL);
  }, "water");
  let exports: WaterExports | null = null;
  let listener: WaterProgressListener | undefined;
  const tellegen_water = {
    progress(ptr: number, len: number): number {
      if (!exports) return 1;
      const report = decoder.decode(
        new Uint8Array(exports.memory.buffer, ptr, len),
      );
      return listener?.(report) === false ? 0 : 1;
    },
  };
  const instance = await WebAssembly.instantiate(module, {
    ...wasi.imports,
    tellegen_water,
  });
  wasi.bind(instance);
  const bound = instance.exports as WaterExports;
  for (const name of [
    "tellegen_water_alloc",
    "tellegen_water_dealloc",
    "tellegen_water_free_payload",
    "tellegen_water_call",
  ] as const) {
    if (typeof bound[name] !== "function") {
      throw new Error(`water wasm is missing its ${name} export`);
    }
  }
  exports = bound;

  const copy = (value: string): [number, number] => {
    const bytes = encoder.encode(value);
    const ptr = bound.tellegen_water_alloc(bytes.length);
    if (!ptr) throw new Error("water wasm allocation failed");
    new Uint8Array(bound.memory.buffer, ptr, bytes.length).set(bytes);
    return [ptr, bytes.length];
  };
  const read = (ptr: number): unknown => {
    if (!ptr) throw new Error("water wasm returned no payload");
    const buffer = bound.memory.buffer;
    if (ptr + 4 > buffer.byteLength)
      throw new Error("water wasm returned an invalid pointer");
    const len = new DataView(buffer).getUint32(ptr, true);
    if (ptr + 4 + len > buffer.byteLength) {
      throw new Error("water wasm returned an invalid payload length");
    }
    const text = decoder.decode(new Uint8Array(buffer, ptr + 4, len));
    bound.tellegen_water_free_payload(ptr);
    return JSON.parse(text) as unknown;
  };

  return {
    call(op, args, onProgress) {
      const opInput = copy(op);
      const argsInput = copy(JSON.stringify(args));
      listener = onProgress;
      stderr = "";
      try {
        const payload = read(
          bound.tellegen_water_call(
            ...opInput,
            ...argsInput,
            onProgress ? 1 : 0,
          ),
        ) as { ok?: unknown; error?: unknown };
        if (typeof payload?.error === "string") throw new Error(payload.error);
        return payload.ok;
      } catch (error) {
        if (!(error instanceof WebAssembly.RuntimeError)) throw error;
        const said = stderr.trim();
        throw new Error(
          `water solve trapped (${error.message})${said ? `: ${said}` : ""}`,
          { cause: error },
        );
      } finally {
        listener = undefined;
        // After a trap the instance is spent (each call has its own), and
        // freeing into it must not hide the trap's error.
        try {
          bound.tellegen_water_dealloc(...opInput);
          bound.tellegen_water_dealloc(...argsInput);
        } catch {
          // The instance is discarded with the call.
        }
      }
    },
  };
}
