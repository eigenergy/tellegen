/** The experimental water reactor (`tellegen-water-wasi`, built for
 * `wasm32-wasip1`): instantiation under the minimal WASI host the AC OPF
 * reactor uses, plus the `tellegen_water.progress` import, and the call
 * helper that moves JSON in and out of linear memory. The water worker runs
 * it; tests can run it on the calling thread. */

import { createAcOpfWasi } from "./acopf-wasi.js";

interface WaterExports extends WebAssembly.Exports {
  memory: WebAssembly.Memory;
  tellegen_water_abi_version(): number;
  tellegen_water_has_pounce(): number;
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
  /** Zero for an older reactor without the optional control contract. */
  readonly controlVersion: number;
  /** Run `op` on `args`; the result value, or a thrown error. */
  call(op: string, args: unknown, onProgress?: WaterProgressListener): unknown;
}

/** Characters of stderr kept to explain a trap. */
const STDERR_TAIL = 2000;

// WebAssembly hands an i32 to JavaScript as signed, so an address above 2 GiB
// arrives negative; `>>> 0` reads it as the unsigned address it is.

const encoder = new TextEncoder();
const decoder = new TextDecoder("utf-8", { fatal: true });

/** A fresh instance of the compiled reactor, with its own memory. */
export async function instantiateWater(
  module: WebAssembly.Module,
): Promise<WaterInstance> {
  // The reactor's stderr: a Rust panic or a failed allocation prints its
  // message there before the module traps (`wasm32-wasip1` aborts on
  // panic), so a trap is reported with the tail of what it printed.
  let stderr = "";
  const wasi = createAcOpfWasi((text) => {
    stderr = (stderr + text).slice(-STDERR_TAIL);
  }, "water");
  let exports: WaterExports | null = null;
  let listener: WaterProgressListener | undefined;
  const tellegen_water = {
    progress(ptr: number, len: number): number {
      if (!exports) return 1;
      const report = decoder.decode(
        new Uint8Array(exports.memory.buffer, ptr >>> 0, len),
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
    "tellegen_water_abi_version",
    "tellegen_water_has_pounce",
    "tellegen_water_alloc",
    "tellegen_water_dealloc",
    "tellegen_water_free_payload",
    "tellegen_water_call",
  ] as const) {
    if (typeof bound[name] !== "function") {
      throw new Error(`water wasm is missing its ${name} export`);
    }
  }
  if (bound.tellegen_water_abi_version() !== 1)
    throw new Error("incompatible water wasm ABI, expected version 1");
  if (bound.tellegen_water_has_pounce() !== 1)
    throw new Error("water wasm requires a build with POUNCE");
  exports = bound;
  const controlVersion =
    typeof bound.tellegen_water_control_version === "function"
      ? Number(bound.tellegen_water_control_version())
      : 0;

  const copy = (value: string): [number, number] => {
    const bytes = encoder.encode(value);
    const ptr = bound.tellegen_water_alloc(bytes.length) >>> 0;
    if (!ptr) throw new Error("water wasm allocation failed");
    new Uint8Array(bound.memory.buffer, ptr, bytes.length).set(bytes);
    return [ptr, bytes.length];
  };
  const read = (address: number): unknown => {
    const ptr = address >>> 0;
    if (!ptr) throw new Error("water wasm returned no payload");
    const buffer = bound.memory.buffer;
    if (ptr + 4 > buffer.byteLength)
      throw new Error("water wasm returned an invalid pointer");
    const len = new DataView(buffer).getUint32(ptr, true);
    if (ptr + 4 + len > buffer.byteLength) {
      throw new Error("water wasm returned an invalid payload length");
    }
    try {
      const text = decoder.decode(new Uint8Array(buffer, ptr + 4, len));
      return JSON.parse(text) as unknown;
    } finally {
      bound.tellegen_water_free_payload(ptr);
    }
  };

  return {
    controlVersion,
    call(op, args, onProgress) {
      if (
        args &&
        typeof args === "object" &&
        "control" in args &&
        controlVersion !== 1
      )
        throw new Error("water wasm requires solve control version 1");
      // JSON.stringify normally maps non-finite numbers to null, which
      // would silently clear optional limits and period counts.
      const serialized = JSON.stringify(args, (_key, value: unknown) => {
        if (typeof value === "number" && !Number.isFinite(value))
          throw new Error("water arguments require finite numbers");
        return value;
      });
      if (!serialized) throw new Error("water arguments are missing");
      const opInput = copy(op);
      let argsInput: [number, number] | undefined;
      listener = onProgress;
      stderr = "";
      try {
        argsInput = copy(serialized);
        const payload = read(
          bound.tellegen_water_call(
            ...opInput,
            ...argsInput,
            onProgress ? 1 : 0,
          ),
        ) as { ok?: unknown; error?: unknown };
        if (
          payload &&
          typeof payload === "object" &&
          Object.keys(payload).length === 1
        ) {
          if (typeof payload.error === "string") throw new Error(payload.error);
          if (
            payload.ok &&
            typeof payload.ok === "object" &&
            !Array.isArray(payload.ok)
          )
            return payload.ok;
        }
        throw new Error("invalid water wasm result envelope");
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
          if (argsInput) bound.tellegen_water_dealloc(...argsInput);
        } catch {
          // The instance is discarded with the call.
        }
      }
    },
  };
}
