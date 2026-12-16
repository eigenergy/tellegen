/** The experimental water worker. It compiles the reactor once per URL,
 * runs each call in a fresh instance, streams progress to the page while the
 * (synchronous) solve runs, and answers. The page terminates it to stop a
 * solve at once. */

import { errorText } from "./errors.js";
import type {
  WaterWorkerRequest,
  WaterWorkerResponse,
} from "./water-protocol.js";
import { instantiateWater } from "./water-wasi.js";

const scope = globalThis as unknown as {
  onmessage: ((event: MessageEvent<WaterWorkerRequest>) => void) | null;
  postMessage(message: WaterWorkerResponse): void;
};

/** Iteration reports at most this often, ms; every other report (a phase, a
 * refit, a simulation instant) goes at once. POUNCE can iterate thousands of
 * times a second, more than a page wants to redraw. */
const ITERATION_INTERVAL_MS = 100;

/** One idle worker holds at most one compiled asset across changes of URL. */
const modules = new Map<string, Promise<WebAssembly.Module>>();

async function fetchAndCompile(url: string): Promise<WebAssembly.Module> {
  const response = await fetch(url);
  if (!response.ok) {
    throw new Error(`water wasm fetch failed (HTTP ${response.status})`);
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
    modules.clear();
    module = fetchAndCompile(url);
    modules.set(url, module);
    // A failed fetch or compile is not remembered: the next request retries.
    module.catch(() => {
      if (modules.get(url) === module) modules.delete(url);
    });
  }
  return module;
}

scope.onmessage = async ({ data }: MessageEvent<WaterWorkerRequest>) => {
  try {
    const pending = compiled(data.wasmUrl);
    const water = await instantiateWater(await pending).catch(
      (error: unknown) => {
        // A compatible asset may replace a stale response at this URL.
        if (modules.get(data.wasmUrl) === pending) modules.delete(data.wasmUrl);
        throw error;
      },
    );
    if (data.type === "probe") {
      if (data.control) {
        if (water.controlVersion !== 1) {
          if (modules.get(data.wasmUrl) === pending)
            modules.delete(data.wasmUrl);
          throw new Error(
            "water wasm requires solve control version 1. Update the water asset.",
          );
        }
        scope.postMessage({
          type: "ready",
          controlVersion: water.controlVersion,
        });
      } else scope.postMessage({ type: "ready" });
      return;
    }
    let last = 0;
    const value = water.call(data.op, data.args, (report) => {
      if (report.startsWith('{"Iteration"')) {
        const now = Date.now();
        if (now - last < ITERATION_INTERVAL_MS) return true;
        last = now;
      }
      scope.postMessage({ type: "progress", report });
      return true;
    });
    scope.postMessage({ type: "result", value });
  } catch (error) {
    scope.postMessage({ type: "error", message: errorText(error) });
  }
};
