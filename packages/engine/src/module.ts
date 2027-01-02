/** Lazy loader for the powerio wasm module on the calling thread, used by the
 * main-thread fallback host. The worker entry has its own loader (static
 * imports keep the worker a single chunk). Nothing downloads until the first
 * engine call; dropped files are parsed locally and never leave the machine. */

import { errorText, isPermanentWasmLoadFailure } from "./errors.js";

export type WasmModule = typeof import("./wasm-pkg/tellegen.js");
export type WasmStudy = InstanceType<WasmModule["Study"]>;
export type WasmBalancedInput = InstanceType<WasmModule["BalancedInput"]>;
export type WasmRetainedBalancedIngest = WasmModule["RetainedBalancedIngest"]["prototype"];
export type WasmMcPfSession = InstanceType<WasmModule["McPfSession"]>;
export type WasmMcSimulation = InstanceType<WasmModule["McSimulation"]>;
export type WasmMcInput = InstanceType<WasmModule["McInput"]>;
export type WasmRetainedIngest = WasmModule["RetainedIngest"]["prototype"];
export type WasmDistributionSession = InstanceType<WasmModule["DistributionSession"]>;
export type WasmSynthSession = InstanceType<WasmModule["SynthSession"]>;
export type WasmCaseCollection = WasmModule["CaseCollection"]["prototype"];
export type WasmRmsCase = InstanceType<WasmModule["RmsCase"]>;
export type WasmRmsRunBuffers = WasmModule["RmsRunBuffers"]["prototype"];

// The worker has its own dispatcher. Download this copy only for direct execution.
async function loadDirectEngine() {
  const wasmUrl = new URL("./wasm-pkg/tellegen_bg.wasm", import.meta.url).href;
  const wasm = import("./wasm-pkg/tellegen.js").then(async (mod) => {
    await mod.default({ module_or_path: wasmUrl });
    return mod;
  });
  const [mod, protocol] = await Promise.all([wasm, import("./protocol.js")]);
  return { mod, protocol };
}

type DirectEngine = ReturnType<typeof loadDirectEngine>;
let engineReady: DirectEngine | null = null;
let engineUnsupported: string | null = null;

/** The one wasm module (Study, all formulations, sensitivities). Resolve the
 * wasm asset only when the engine is used: SvelteKit's dev mode SSR pass can
 * evaluate this module without touching the wasm loader. */
export function directEngine(): DirectEngine {
  if (engineUnsupported) return Promise.reject(new Error(engineUnsupported));
  engineReady ??= loadDirectEngine().catch((e) => {
    const message = errorText(e);
    // A transient failure must not disable this host for the whole session.
    engineReady = null;
    if (isPermanentWasmLoadFailure(message, e)) engineUnsupported = message;
    throw e;
  });
  return engineReady;
}
