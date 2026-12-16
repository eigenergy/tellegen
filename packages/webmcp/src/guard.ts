import {
  TellegenToolError,
  type MaybePromise,
  type TellegenToolDefinition,
  type ToolExecuteOptions,
  type ToolPayload,
} from "./types.js";

export interface TellegenAuthorizationRequest {
  readonly toolName: string;
  /** Detached, deeply frozen wire arguments, shared by both checks. */
  readonly input: Readonly<ToolPayload>;
  readonly phase: "start" | "finish";
  /** Ends on cancellation, timeout, disposal or revocation. */
  readonly signal: AbortSignal;
}

/** Return the same live grant at both checks. Abort it when access ends. */
export type TellegenAuthorization = (
  request: TellegenAuthorizationRequest,
) => MaybePromise<AbortSignal | false | null>;

export interface RegisteredCall extends ToolExecuteOptions {
  scope?: {
    lifecycle: AbortSignal;
    registration: AbortSignal;
    authorize?: TellegenAuthorization;
    strict: boolean;
    inputSchema: TellegenToolDefinition["inputSchema"];
    outputSchema: TellegenToolDefinition["outputSchema"];
  };
}

export function denied(): TellegenToolError {
  return new TellegenToolError("APPROVAL_REQUIRED", "Host approval is required for this call.");
}

// A separate signal still aborts if another listener stops event propagation.
export function follow(signal: AbortSignal): AbortSignal;
export function follow(signal?: AbortSignal): AbortSignal | undefined;
export function follow(signal?: AbortSignal) {
  return signal && AbortSignal.any ? AbortSignal.any([signal]) : signal;
}

/** A failing observer cannot affect registration or execution. */
export async function observe<T>(listener: ((event: T) => void) | undefined, event: T) {
  try {
    await listener?.(event);
  } catch {
    // Hosts own diagnostics for their observers.
  }
}

/** Also interrupts an uncooperative adapter, policy prompt or registerTool. */
export async function interruptible<T>(signal: AbortSignal, work: MaybePromise<T>): Promise<T> {
  let abort!: () => void;
  const cancelled = new Promise<never>((_, reject) => {
    abort = () => reject(signal.reason);
    if (signal.aborted) abort();
    else signal.addEventListener("abort", abort, { once: true });
  });
  try {
    const value = await Promise.race([work, cancelled]);
    signal.throwIfAborted();
    return value;
  } finally {
    signal.removeEventListener("abort", abort);
  }
}

// Keep synchronous policies in the same turn as the access they authorize.
export function permission(
  authorize: TellegenAuthorization,
  request: TellegenAuthorizationRequest,
): MaybePromise<AbortSignal> {
  function refuse(): never {
    request.signal.throwIfAborted();
    throw denied();
  }
  function check(grant: AbortSignal | false | null) {
    request.signal.throwIfAborted();
    // A native brand check also accepts a same-origin frame's signal.
    if (!grant) return refuse();
    try {
      AbortSignal.prototype.throwIfAborted.call(grant);
      return grant;
    } catch {
      return refuse();
    }
  }
  request.signal.throwIfAborted();
  let decision: ReturnType<TellegenAuthorization>;
  try {
    decision = authorize(Object.freeze(request));
  } catch {
    return refuse();
  }
  if (!decision || decision instanceof AbortSignal) return check(decision);
  return interruptible(request.signal, decision).then(check, refuse);
}

/** Copy only JSON values. JSON.stringify would silently coerce NaN or omit fields. */
export function snapshot<T>(value: T, code: "INVALID_INPUT" | "INVALID_OUTPUT" | "INVALID_CONFIGURATION"): T {
  function copy(item: unknown): unknown {
    if (item === null || typeof item === "boolean" || typeof item === "string" || Number.isFinite(item))
      return item;
    if (!item || typeof item !== "object") throw new TypeError();
    const array = Array.isArray(item);
    const prototype = Object.getPrototypeOf(item);
    if (!array && prototype !== Object.prototype && prototype !== null) throw new TypeError();
    const keys = Reflect.ownKeys(item);
    if (array && keys.length !== item.length + 1) throw new TypeError();
    const pairs: [string, unknown][] = [];
    for (const key of keys) {
      if (array && key === "length") continue;
      const descriptor = Object.getOwnPropertyDescriptor(item, key);
      if (
        typeof key !== "string" ||
        !descriptor?.enumerable ||
        !("value" in descriptor) ||
        (array && key !== String(pairs.length))
      )
        throw new TypeError();
      pairs.push([key, copy(descriptor.value)]);
    }
    return Object.freeze(array ? pairs.map(([, child]) => child) : Object.fromEntries(pairs));
  }
  try {
    return copy(value) as T;
  } catch {
    throw new TellegenToolError(code, "Expected plain JSON data.");
  }
}
