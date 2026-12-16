/** One worker owns one prepared study. Its termination stops a synchronous
 * solve without disturbing any other study or the static engine worker. */
import * as wasm from "./wasm-pkg/tellegen.js";
import {
  engineError,
  errorCode,
  errorText,
  isPermanentWasmLoadFailure,
} from "./errors.js";
import {
  CONTINGENCY_PROTOCOL as version,
  type ContingencyWorkerRequest,
  type ContingencyWorkerResponse,
} from "./contingency-protocol.js";

const scope = globalThis as unknown as {
  onmessage(event: MessageEvent<ContingencyWorkerRequest>): void;
  postMessage(
    message: ContingencyWorkerResponse,
    transfer?: Transferable[],
  ): void;
  close(): void;
};

// Custom builds can omit contingency screening. Check the class and the
// loaded binary independently before passing any case to the adapter.
interface Handle {
  inspect(): Uint8Array;
  operating_point(): Uint8Array;
  continuation?(settings: string): Uint8Array;
  detail(target: string, verify: boolean): Uint8Array;
  screen(
    start: number,
    length: number,
    progress: (done: number, total: number) => void,
  ): Uint8Array;
  take_flows(): Float64Array;
  free(): void;
}
type Constructor = new (module: string, settings: string) => Handle;
let study: Handle | undefined;
let canTrace = false;
let busy = false;

scope.onmessage = async ({ data: req }) => {
  const { id, op } = req;
  if (busy || req.version !== version) {
    scope.postMessage({
      id,
      version,
      ok: false,
      fatal: true,
      code: "unsupported",
      error: "Incompatible contingency worker or concurrent operation",
    });
    scope.close();
    return;
  }
  busy = true;
  const loadsWasm = op === "open" || op === "support" || op === "parse_list";
  try {
    let bytes: Uint8Array;
    let values: Float64Array | undefined;
    if (loadsWasm) {
      const binary = await wasm.default({
        module_or_path:
          req.wasmUrl ??
          new URL("./wasm-pkg/tellegen_bg.wasm", import.meta.url).href,
      });
      const Study = Reflect.get(wasm, "ContingencyStudy") as
        Constructor | undefined;
      const available =
        typeof Study === "function" &&
        typeof binary.contingency_protocol === "function" &&
        wasm.contingency_protocol() === version;
      if (op === "support") {
        bytes = new TextEncoder().encode(JSON.stringify({ available }));
      } else if (op === "parse_list") {
        // Older study builds have the same wire format but no list reader.
        const parse = Reflect.get(wasm, "parse_contingency_list");
        if (
          !available ||
          typeof parse !== "function" ||
          typeof Reflect.get(binary, "parse_contingency_list") !== "function"
        )
          throw engineError(
            "The configured engine lacks the contingency list reader",
            "unsupported",
          );
        bytes = parse(req.settings);
      } else {
        if (!available || !Study)
          throw engineError(
            "The configured engine lacks compatible contingency support",
            "unsupported",
          );
        study?.free();
        study = new Study(req.module, req.settings);
        canTrace =
          typeof Reflect.get(binary, "contingencystudy_continuation") ===
          "function";
        bytes = study.inspect();
      }
    } else {
      if (!study)
        throw engineError("Contingency study is not open", "invalid_request");
      switch (op) {
        case "operating_point":
          bytes = study.operating_point();
          break;
        case "continuation":
          if (!canTrace || typeof study.continuation !== "function")
            throw engineError(
              "The configured engine lacks AC continuation",
              "unsupported",
            );
          bytes = study.continuation(req.settings);
          break;
        case "detail":
          bytes = study.detail(req.target, req.verify);
          break;
        case "screen":
          bytes = study.screen(
            req.start,
            req.length,
            (completed: number, total: number) => {
              scope.postMessage({
                id,
                version,
                progress: { completed, total },
              });
            },
          );
          values = study.take_flows();
          break;
        default:
          throw engineError("Unknown contingency operation", "invalid_request");
      }
    }
    const transfer: Transferable[] = [bytes.buffer];
    if (values) transfer.push(values.buffer);
    scope.postMessage({ id, version, ok: true, bytes, values }, transfer);
  } catch (err) {
    const unavailable =
      loadsWasm &&
      errorCode(err) === undefined &&
      isPermanentWasmLoadFailure(errorText(err), err);
    const code = unavailable ? "unsupported" : errorCode(err);
    // A trap or failed module load invalidates this instance.
    const fatal =
      code === undefined ||
      unavailable ||
      (typeof WebAssembly !== "undefined" &&
        err instanceof WebAssembly.RuntimeError) ||
      op === "open";
    scope.postMessage({
      id,
      version,
      ok: false,
      fatal,
      error: unavailable
        ? "This WebAssembly asset is incompatible with the engine"
        : errorText(err),
      code,
    });
    if (fatal) scope.close();
  } finally {
    busy = false;
  }
};
