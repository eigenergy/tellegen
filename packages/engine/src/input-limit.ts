/** Maximum size accepted by one public byte buffer API. A buffer crosses the
 * worker boundary and is then copied into WebAssembly memory, so reject it on
 * the calling thread before either copy begins. */
export const MAX_ENGINE_INPUT_BYTES = 128 * 1024 * 1024;

const INPUT_TOO_LARGE = "input exceeds 128 MiB limit";

/** Length-only form keeps the boundary test allocation-free. */
export function assertEngineInputLength(byteLength: number): void {
  if (byteLength > MAX_ENGINE_INPUT_BYTES) throw new Error(INPUT_TOO_LARGE);
}

export function assertEngineInputBytes(bytes: Uint8Array): void {
  assertEngineInputLength(bytes.byteLength);
}

/** Bound an incoming UTF-8 document before the worker copy without allocating
 * a second encoded copy. A UTF-16 code unit needs at most three bytes. */
export function assertEngineInputText(
  text: string,
  limit = MAX_ENGINE_INPUT_BYTES,
): void {
  if (text.length * 3 <= limit) return;
  let bytes = 0;
  if (text.length <= limit) {
    for (const c of text) {
      const code = c.charCodeAt(0);
      bytes += c.length === 2 ? 4 : code < 128 ? 1 : code < 2048 ? 2 : 3;
      if (bytes > limit) break;
    }
    if (bytes <= limit) return;
  }
  throw new RangeError(`input exceeds ${limit / 1024 / 1024} MiB limit`);
}

/** Reject non-JSON settings before serialization can change their meaning. */
export function assertJson(value: unknown): void {
  if (value === null || typeof value === "string" || typeof value === "boolean")
    return;
  if (typeof value === "number" && Number.isFinite(value)) return;
  if (Array.isArray(value)) {
    value.forEach(assertJson);
    return;
  }
  if (typeof value === "object" && value) {
    Object.values(value).forEach(assertJson);
    return;
  }
  throw new Error("Every setting must have a valid finite JSON value");
}
