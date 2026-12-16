/** A dedicated worker owns each study. Stopping a solve discards that
 * worker. The next operation reopens the same immutable input snapshot. */
import { engineError, failureError, interruption } from "./errors.js";
import { MAX_ENGINE_INPUT_BYTES } from "./input-limit.js";
import {
  CONTINGENCY_PROTOCOL as version,
  type ContingencyOperation,
  type ContingencyPacket,
  type ContingencyWorkerLike,
} from "./contingency-protocol.js";
import type {
  ContingencyContinuation,
  ContingencyContinuationOptions,
  ContingencyDetail,
  ContingencyInspection,
  ContingencyList,
  ContingencyListInput,
  ContingencyOperatingPoint,
  ContingencyResult,
  ContingencySettings,
  ContingencyTarget,
} from "./contingency-types.js";

export interface ContingencyCall {
  signal?: AbortSignal;
}
export interface ContingencyHostOptions extends ContingencyCall {
  wasmUrl?: string;
  workerFactory?: () => ContingencyWorkerLike;
}
export interface ContingencyRange extends ContingencyCall {
  start?: number;
  length?: number;
  onProgress?: (completed: number, total: number) => void;
}
export interface BrowserContingencyStudy {
  inspect(): ContingencyInspection;
  screen(options?: ContingencyRange): Promise<ContingencyResult>;
  detail(
    target: ContingencyTarget,
    options?: ContingencyCall & { verify?: boolean },
  ): Promise<ContingencyDetail>;
  /** Trace a connected, branch-only AC case with single slack. */
  continuation(
    target: { case: number },
    options?: ContingencyCall & ContingencyContinuationOptions,
  ): Promise<ContingencyContinuation>;
  operatingPoint(options?: ContingencyCall): Promise<ContingencyOperatingPoint>;
  stop(): void;
  dispose(): void;
}

function defaultWorker(): ContingencyWorkerLike {
  if (typeof Worker === "undefined")
    throw engineError(
      "Contingency screening requires a dedicated worker",
      "unsupported",
    );
  return new Worker(new URL("./contingency-worker.js", import.meta.url), {
    type: "module",
  }) as unknown as ContingencyWorkerLike;
}

const invalid = (message: string) => engineError(message, "invalid_request");
function json(value: unknown): string {
  return JSON.stringify(value, (_key, item: unknown) => {
    if (typeof item === "number" && !Number.isFinite(item))
      throw invalid("Expected finite contingency settings");
    return item;
  });
}

function bounded(input: string, bytes: number): void {
  if (
    typeof input !== "string" ||
    input.length > bytes ||
    (input.length > Math.floor(bytes / 3) && new Blob([input]).size > bytes)
  )
    throw invalid(`Contingency input exceeds ${bytes / 1048576} MiB`);
}

const MAX_SETTINGS_BYTES = 16 * 1024 * 1024;

function settingsJson(value: unknown): string {
  const input = json(value);
  bounded(input, MAX_SETTINGS_BYTES);
  return input;
}

function object(value: unknown): value is Record<string, unknown> {
  return !!value && typeof value === "object" && !Array.isArray(value);
}
function count(value: unknown): value is number {
  return (
    typeof value === "number" &&
    Number.isSafeInteger(value) &&
    value >= 0 &&
    value <= 0xffff_ffff
  );
}

class Channel {
  #worker?: ContingencyWorkerLike;
  #cancel?: (reason?: Error) => void;
  #next = 0;
  constructor(readonly create: () => ContingencyWorkerLike) {}
  get live() {
    return this.#worker !== undefined;
  }
  close() {
    const w = this.#worker;
    this.#worker = undefined;
    if (w) {
      w.onmessage = null;
      w.onerror = null;
      w.onmessageerror = null;
      w.terminate();
    }
    this.#cancel?.();
  }
  async send(
    op: ContingencyOperation,
    signal?: AbortSignal,
    progress?: ContingencyRange["onProgress"],
  ): Promise<ContingencyPacket> {
    const started = performance.now();
    const stop = () =>
      interruption(signal, op.op, started, "Contingency operation stopped");
    if (signal?.aborted) throw stop();
    if (this.#cancel)
      throw invalid("An operation is already running on this study");
    let w: ContingencyWorkerLike;
    try {
      w = this.#worker ??= this.create();
    } catch (error) {
      throw failureError(error, {
        kind: "worker",
        operation: op.op,
        stage: "start",
      });
    }
    const id = ++this.#next;
    return new Promise((resolve, reject) => {
      let finished = false;
      const finish = () => {
        finished = true;
        this.#cancel = undefined;
        signal?.removeEventListener("abort", abort);
        w.onmessage = null;
        w.onerror = null;
        w.onmessageerror = null;
      };
      const fail = (cause: unknown, fatal = true) => {
        if (finished) return;
        finish();
        if (fatal) this.close();
        reject(cause);
      };
      const abort = () => fail(stop());
      this.#cancel = abort;
      signal?.addEventListener("abort", abort, { once: true });
      w.onerror = (e) => {
        e.preventDefault?.();
        fail(
          failureError(
            e.error ?? new Error(e.message || "Contingency worker failed"),
            { kind: "worker", operation: op.op, stage: "execute" },
          ),
        );
      };
      w.onmessageerror = () =>
        fail(engineError("Unreadable contingency worker response", "internal"));
      w.onmessage = ({ data }) => {
        if (finished) return;
        if (!data || data.version !== version) {
          fail(
            engineError(
              "Incompatible contingency worker version",
              "unsupported",
            ),
          );
          return;
        }
        if (!count(data.id)) {
          fail(invalid("Missing contingency operation identifier"));
          return;
        }
        if (data.id !== id) return;
        if ("progress" in data) {
          try {
            const { completed, total } = data.progress;
            if (
              op.op !== "screen" ||
              !count(completed) ||
              !count(total) ||
              completed > total ||
              total !== op.length
            )
              throw invalid("Invalid contingency progress");
            progress?.(completed, total);
          } catch (e) {
            fail(e);
          }
        } else if (
          data.ok === false &&
          typeof data.error === "string" &&
          typeof data.fatal === "boolean"
        ) {
          fail(
            failureError(engineError(data.error, data.code), {
              kind: data.fatal ? "worker" : "engine",
              operation: op.op,
              stage: "execute",
            }),
            data.fatal,
          );
        } else if (data.ok === true) {
          finish();
          resolve(data);
        } else {
          fail(invalid("Malformed contingency worker response"));
        }
      };
      try {
        w.postMessage({ ...op, id, version });
      } catch (e) {
        fail(
          failureError(e, { kind: "worker", operation: op.op, stage: "send" }),
        );
      }
    });
  }
}

function response(packet: ContingencyPacket): Record<string, unknown> {
  if (
    !(packet.bytes instanceof Uint8Array) ||
    packet.bytes.byteLength > 32 * 1024 * 1024
  )
    throw invalid("Invalid contingency response size");
  const data: unknown = JSON.parse(
    new TextDecoder("utf-8", { fatal: true }).decode(packet.bytes),
  );
  if (!object(data)) throw invalid("Expected a contingency response object");
  return data;
}

function unpack(
  packet: ContingencyPacket,
  inspection: ContingencyInspection,
  start: number,
  length: number,
): ContingencyResult {
  const {
    mode,
    scope,
    coverage,
    report,
    flow_branches: ids,
  } = response(packet);
  if (
    mode !== inspection.mode ||
    scope !== inspection.scope ||
    !object(coverage) ||
    !object(report) ||
    ![
      "excluded",
      "attempted",
      "solved",
      "skipped",
      "invalid",
      "island_dropped",
      "splits_network",
      "system_loss",
      "unsettled",
      "failed",
      "incomplete",
      "thermal_limits",
      "rated_interfaces",
      "voltage_buses",
      "unmonitored",
      "trimmed_buses",
    ].every((field) => count(coverage[field])) ||
    typeof coverage.complete !== "boolean" ||
    typeof coverage.base_settled !== "boolean" ||
    coverage.start !== start ||
    coverage.length !== length ||
    coverage.total !== inspection.total ||
    report.start !== start ||
    report.len !== length ||
    report.total !== inspection.total ||
    report.basis !== mode ||
    !Array.isArray(report.lines) ||
    !Array.isArray(report.violations) ||
    !Array.isArray(ids) ||
    !ids.every(count)
  )
    throw invalid("Inconsistent contingency report");
  const rows = scope === "list" ? report.cases : report.outages;
  if (!Array.isArray(rows) || rows.length !== length)
    throw invalid("Wrong contingency row count");
  const { values } = packet;
  if (
    !(values instanceof Float64Array) ||
    values.length !== ids.length * length ||
    values.length > 1_000_000 ||
    (mode === "ac" && ids.length !== 0)
  )
    throw invalid("Inconsistent contingency matrix dimensions");
  const flowTable = ids.length
    ? { branches: ids, columns: length, values }
    : undefined;
  return {
    mode,
    scope,
    coverage,
    report,
    flowTable,
  } as unknown as ContingencyResult;
}

type Source = Extract<ContingencyOperation, { op: "open" }>;
class Session implements BrowserContingencyStudy {
  #source?: Source;
  #channel: Channel;
  #inspection?: ContingencyInspection;
  #busy = false;
  constructor(
    source: Source,
    host: ContingencyHostOptions,
    private readonly mode: ContingencySettings["mode"],
  ) {
    this.#source = source;
    this.#channel = new Channel(host.workerFactory ?? defaultWorker);
  }
  async ready(signal?: AbortSignal): Promise<void> {
    if (!this.#source) throw invalid("Contingency study is disposed");
    if (this.#channel.live) return;
    try {
      const packet = await this.#channel.send(this.#source, signal);
      const data = response(packet);
      if (
        (data.mode !== "dc" && data.mode !== "ac") ||
        data.mode !== this.mode ||
        (data.scope !== "sweep" && data.scope !== "list") ||
        !count(data.total) ||
        !count(data.excluded) ||
        !count(data.max_length) ||
        data.max_length === 0 ||
        data.max_length > 16384 ||
        typeof data.base_mva !== "number" ||
        !Number.isFinite(data.base_mva) ||
        data.base_mva <= 0 ||
        !object(data.preparation) ||
        !Array.isArray(data.diagnostics) ||
        !Array.isArray(data.notes) ||
        !Array.isArray(data.equipment)
      )
        throw invalid("Invalid contingency study description");
      if (
        this.#inspection &&
        (this.#inspection.mode !== data.mode ||
          this.#inspection.total !== data.total ||
          this.#inspection.scope !== data.scope)
      ) {
        throw invalid("The prepared study changed after restarting the worker");
      }
      this.#inspection = data as unknown as ContingencyInspection;
    } catch (e) {
      this.#channel.close();
      throw e;
    }
  }
  inspect() {
    if (!this.#source || !this.#inspection)
      throw invalid("Contingency study is disposed");
    return structuredClone(this.#inspection);
  }
  async #call<T>(
    op: ContingencyOperation,
    options: ContingencyRange,
    read: (packet: ContingencyPacket) => T,
  ): Promise<T> {
    if (this.#busy)
      throw invalid("An operation is already running on this study");
    this.#busy = true;
    try {
      if (!this.#channel.live) await this.ready(options.signal);
      if (!this.#source || !this.#channel.live)
        throw new DOMException("Contingency operation stopped", "AbortError");
      const packet = await this.#channel.send(
        op,
        options.signal,
        options.onProgress,
      );
      try {
        return read(packet);
      } catch (e) {
        this.#channel.close();
        throw failureError(e, {
          kind: "worker",
          operation: op.op,
          stage: "validate",
        });
      }
    } finally {
      this.#busy = false;
    }
  }
  async screen(options: ContingencyRange = {}) {
    const info = this.#inspection;
    if (!info) throw invalid("Contingency study is disposed");
    const start = options.start ?? 0;
    const requested = options.length ?? info.total;
    if (!count(start) || !count(requested) || start > info.total)
      throw invalid("Invalid contingency range");
    const length = Math.min(requested, info.total - start);
    if (length > info.max_length)
      throw engineError(
        `Request at most ${info.max_length} cases per range`,
        "out_of_range",
      );
    return this.#call({ op: "screen", start, length }, options, (packet) =>
      unpack(packet, info, start, length),
    );
  }
  async detail(
    target: ContingencyTarget,
    options: ContingencyCall & { verify?: boolean } = {},
  ) {
    if (
      !object(target) ||
      Object.keys(target).length !== 1 ||
      ("branch" in target
        ? !count(target.branch) || target.branch === 0
        : !("case" in target) || !count(target.case))
    )
      throw invalid(
        "Expected a positive branch row or a zero-based named case position",
      );
    const verify = options.verify ?? false;
    return this.#call(
      { op: "detail", target: json(target), verify },
      options,
      (packet) => {
        const data = response(packet);
        if (!Array.isArray(data.flows))
          throw invalid("Missing contingency detail flows");
        return {
          ...data,
          mode: this.#inspection?.mode,
          method: verify ? "rebuild" : "screen",
        } as ContingencyDetail;
      },
    );
  }
  async continuation(
    target: { case: number },
    options: ContingencyCall & ContingencyContinuationOptions = {},
  ) {
    if (this.mode !== "ac" || this.#inspection?.scope !== "list")
      throw invalid("Continuation requires an AC study with a named case list");
    if (
      !object(target) ||
      Object.keys(target).length !== 1 ||
      !count(target.case) ||
      target.case >= this.#inspection.total
    )
      throw invalid("Expected a zero-based named case position");
    const { signal, ...cpf } = options;
    const settings = settingsJson({ case: target.case, options: cpf });
    return this.#call(
      { op: "continuation", settings },
      { signal },
      (packet) => {
        const data = response(packet);
        const { trace, detail } = data;
        if (
          !object(trace) ||
          typeof trace.lambda !== "number" ||
          trace.lambda < 0 ||
          trace.lambda > 1 ||
          typeof trace.stop !== "string" ||
          typeof trace.controlled_stop !== "string" ||
          !Array.isArray(trace.controlled) ||
          !Array.isArray(trace.arclength) ||
          !Array.isArray(trace.weakest) ||
          !Array.isArray(trace.weakest_ehv) ||
          (trace.lambda === 1) !==
            (trace.controlled_stop === "reached_target") ||
          (trace.lambda === 1
            ? !object(detail) ||
              !Array.isArray(detail.flows) ||
              !Array.isArray(detail.voltages)
            : detail !== undefined)
        )
          throw invalid("Invalid AC continuation result");
        return data as unknown as ContingencyContinuation;
      },
    );
  }
  async operatingPoint(options: ContingencyCall = {}) {
    return this.#call({ op: "operating_point" }, options, (packet) => {
      const data = response(packet);
      if (!Array.isArray(data.branches) || !Array.isArray(data.generators))
        throw invalid("Missing contingency operating point");
      return {
        ...data,
        mode: this.#inspection?.mode,
      } as ContingencyOperatingPoint;
    });
  }
  stop() {
    this.#channel.close();
  }
  dispose() {
    this.#source = undefined;
    this.#inspection = undefined;
    this.stop();
  }
}

async function oneShot(
  op: ContingencyOperation,
  host: ContingencyHostOptions,
): Promise<Record<string, unknown>> {
  const channel = new Channel(host.workerFactory ?? defaultWorker);
  try {
    return response(await channel.send(op, host.signal));
  } finally {
    channel.close();
  }
}

/** Check worker and binary compatibility without opening a case. */
export async function contingencySupport(
  host: ContingencyHostOptions = {},
): Promise<{ available: boolean }> {
  if (!host.workerFactory && typeof Worker === "undefined")
    return { available: false };
  const result = await oneShot({ op: "support", wasmUrl: host.wasmUrl }, host);
  return { available: result.available === true };
}

function validListCase(row: unknown): boolean {
  if (!object(row) || typeof row.name !== "string") return false;
  const { actions } = row;
  return (
    actions === undefined ||
    (Array.isArray(actions) &&
      actions.every((a) => object(a) && typeof a.kind === "string"))
  );
}

/** Read a local .con file before choosing a network. */
export async function parseContingencyList(
  input: ContingencyListInput,
  host: ContingencyHostOptions = {},
): Promise<ContingencyList> {
  if (typeof input?.con !== "string")
    throw invalid("Expected contingency file contents");
  bounded(input.con, MAX_SETTINGS_BYTES);
  const settings = settingsJson(input);
  const data = await oneShot(
    { op: "parse_list", settings, wasmUrl: host.wasmUrl },
    host,
  );
  const arrays = ["header", "cases", "automatic", "skips", "retained", "notes"];
  if (
    !Object.entries(data).every(([key, value]) =>
      key === "dialect"
        ? value === "tara"
        : arrays.includes(key) && Array.isArray(value),
    ) ||
    (Array.isArray(data.cases) && !data.cases.every(validListCase))
  )
    throw invalid("Invalid contingency list response");
  return data as ContingencyList;
}

/** Prepare a stored balanced PowerIO module for repeated local study calls. */
export async function openContingencyStudy(
  moduleJson: string,
  settings: ContingencySettings,
  host: ContingencyHostOptions = {},
): Promise<BrowserContingencyStudy> {
  if (host.signal?.aborted)
    throw interruption(
      host.signal,
      "open",
      performance.now(),
      "Contingency operation stopped",
    );
  if (settings?.mode !== "dc" && settings?.mode !== "ac")
    throw invalid("Expected a DC or AC study");
  bounded(moduleJson, MAX_ENGINE_INPUT_BYTES);
  const input = settingsJson(settings);
  const session = new Session(
    { op: "open", module: moduleJson, settings: input, wasmUrl: host.wasmUrl },
    host,
    settings.mode,
  );
  try {
    await session.ready(host.signal);
    return session;
  } catch (e) {
    session.dispose();
    throw e;
  }
}
