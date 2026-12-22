/** Error helpers shared by the main-thread loader and the worker entry. Kept
 * separate from module.ts so the worker bundle never touches the dynamic
 * import there: the worker must stay a single chunk (Vite's default worker
 * format cannot code-split). */

import {
  ENGINE_ERROR_CODES,
  type EngineErrorCode,
} from "./generated/api-types.js";

export function errorText(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}

/** One island the AC power flow's `stated` reference policy refused: why
 * (`none`, `all_reference` or `out_of_service`), its buses in ascending order, and
 * the reference buses concerned (empty for `none`). */
export interface IslandReferenceViolation {
  reason: "none" | "all_reference" | "out_of_service";
  island: number[];
  buses: number[];
}

/** An error thrown by the engine. `code` names the class of failure when the
 * engine knows it; branch on it instead of matching the message text. An
 * `island_reference` error lists the islands it refused in
 * `island_references`. */
export interface EngineError extends Error {
  code?: EngineErrorCode;
  island_references?: IslandReferenceViolation[];
  failure?: EngineFailureContext;
}

export interface EngineFailureContext {
  kind: "worker" | "engine";
  operation: string;
  stage: "start" | "initialize" | "send" | "execute" | "receive" | "validate";
  evidence?: Record<string, string | number | boolean>;
}

/** Plain data that survives worker messages and diagnostic downloads. */
export function engineFailureContext(
  e: unknown,
): EngineFailureContext | undefined {
  if (typeof e !== "object" || e === null) return undefined;
  const context = (e as EngineError).failure;
  if (
    !context ||
    (context.kind !== "worker" && context.kind !== "engine") ||
    typeof context.operation !== "string" ||
    !["start", "initialize", "send", "execute", "receive", "validate"].includes(
      context.stage,
    )
  )
    return undefined;
  return context;
}

/** Keep the solver's status and message, and separately describe the boundary
 * where the failure was observed. Never infer unserved load from an exception. */
export function failureError(
  cause: unknown,
  context: EngineFailureContext,
): EngineError {
  const error = engineError(
    errorText(cause),
    errorCode(cause) ?? (context.kind === "worker" ? "internal" : undefined),
    { cause },
  );
  const islands = islandReferences(cause);
  if (islands !== undefined) error.island_references = islands;
  if (cause instanceof Error) error.name = cause.name;
  error.failure = context;
  return error;
}

export function workerEvidence(
  error: unknown,
  started: number,
): EngineFailureContext["evidence"] {
  return {
    elapsed_ms: Math.max(0, performance.now() - started),
    ...(error instanceof Error ? { error_name: error.name } : {}),
  };
}

/** A caller may impose a deadline with AbortSignal.timeout. Ordinary
 * cancellation stays distinguishable from a worker that exceeded a deadline. */
export function interruption(
  signal: AbortSignal | undefined,
  operation: string,
  started: number,
  message: string,
): Error {
  const reason = signal?.reason;
  return reason instanceof Error && reason.name === "TimeoutError"
    ? failureError(reason, {
        kind: "worker",
        operation,
        stage: "receive",
        evidence: { ...workerEvidence(reason, started), event: "timeout" },
      })
    : new DOMException(message, "AbortError");
}

/** The engine's code on a thrown value, or undefined when it carries none
 * (an error raised outside the engine, or a failure the engine does not
 * classify). */
export function errorCode(e: unknown): EngineErrorCode | undefined {
  if (typeof e !== "object" || e === null) return undefined;
  const code = (e as { code?: unknown }).code;
  return (ENGINE_ERROR_CODES as readonly unknown[]).includes(code)
    ? (code as EngineErrorCode)
    : undefined;
}

/** The islands an `island_reference` error refused, or undefined when the
 * thrown value carries none. */
export function islandReferences(
  e: unknown,
): IslandReferenceViolation[] | undefined {
  if (typeof e !== "object" || e === null) return undefined;
  const islands = (e as { island_references?: unknown }).island_references;
  return Array.isArray(islands) ? (islands as IslandReferenceViolation[]) : undefined;
}

/** An Error with `message` and, when given, the engine's `code`. Used to
 * rebuild an engine error on the far side of a worker message. */
export function engineError(
  message: string,
  code?: EngineErrorCode,
  options?: ErrorOptions,
): EngineError {
  const error: EngineError = new Error(message, options);
  if (code !== undefined) error.code = code;
  return error;
}

/** True for a load failure the engine module can never recover from in this
 * browser. Pass the thrown value as `error` when it is at hand: its type
 * decides first, and the message text is read only when the type says nothing. */
export function isPermanentWasmLoadFailure(
  message: string,
  error?: unknown,
): boolean {
  // Latch only genuine browser-capability failures the engine module can
  // never recover from in this browser: no WebAssembly, or an opcode the
  // engine rejects. Transient fetch or
  // instantiate failures (offline, 503, aborted navigation) routinely carry
  // the .wasm URL or "Failed to fetch" in their message, so keying on the bare
  // word "wasm"/"compile" wrongly disables the engine for the whole session.
  // Those stay retryable.
  if (typeof WebAssembly === "undefined") return true;
  if (
    error instanceof WebAssembly.CompileError ||
    error instanceof WebAssembly.LinkError
  )
    return true;
  if (/Failed to fetch|NetworkError|load failed|aborted|ERR_/i.test(message))
    return false;
  return /CompileError|LinkError|invalid opcode|unsupported|relaxed|WebAssembly is not defined/i.test(
    message,
  );
}
