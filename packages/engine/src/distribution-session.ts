import type { BrowserMcInput } from "./index.js";
import type {
  DistributionDemand,
  DistributionProgress,
  DistributionReport,
  DistributionRequest,
} from "./generated/distribution-types.js";
import { engineHost, type EngineHost } from "./host.js";
import { assertEngineInputText } from "./input-limit.js";
import type { EngineRequest, EngineValue } from "./protocol.js";
import { parseApiResult } from "./result-validation.js";

type Call = (host: EngineHost, request: EngineRequest) => Promise<EngineValue>;
type Reserve = (host: EngineHost) => BrowserMcInput;

/** Caller-supplied Overpass extract and an optional balanced PowerIO module
 * providing station candidates. Aborting releases only this generation. */
export interface DistributionSessionOptions {
  osm: string | object;
  upstream?: string;
  signal?: AbortSignal;
}

/** A street feeder design session on the engine that owns its MC inputs.
 * Each advance runs one planning stage or one feeder operating point. */
export class BrowserDistributionSession {
  #progress: DistributionProgress = { stage: "inputs" };
  #busy = false;
  #freed = false;
  #abort = () => this.free();

  constructor(
    private readonly host: EngineHost,
    private readonly handle: number,
    private readonly call: Call,
    private readonly reserve: Reserve,
    private readonly signal?: AbortSignal,
  ) {
    signal?.addEventListener("abort", this.#abort, { once: true });
  }

  get hostKind(): "worker" | "direct" {
    return this.host.kind;
  }

  get progress(): DistributionProgress {
    return { ...this.#progress };
  }

  get done(): boolean {
    return this.#progress.stage === "done";
  }

  #check(): void {
    this.signal?.throwIfAborted();
    if (this.#freed) throw new Error("distribution session is freed");
  }

  async advance(): Promise<DistributionProgress> {
    this.#check();
    if (this.#busy || this.done)
      throw new Error("distribution session is busy or complete");
    this.#busy = true;
    try {
      const progress = await parseApiResult<DistributionProgress>(
        "distribution_progress",
        await this.call(this.host, {
          op: "distribution_session_advance",
          session: this.handle,
        }),
      );
      this.#check();
      this.#progress = progress;
      return this.progress;
    } catch (error) {
      this.#progress = { stage: "failed" };
      this.free();
      throw error;
    } finally {
      this.#busy = false;
    }
  }

  /** Read the completed checks, corrections and any rejected designs. */
  async report(): Promise<DistributionReport> {
    this.#check();
    if (!this.done) throw new Error("distribution session is incomplete");
    const report = await parseApiResult<DistributionReport>(
      "distribution_report",
      await this.call(this.host, {
        op: "distribution_session_report",
        session: this.handle,
      }),
    );
    this.#check();
    return report;
  }

  /** Own one passing design independently of this session. Power flow,
   * export and moduleJson use the same retained input as an imported case. */
  async feeder(
    feeder: number,
    demand: DistributionDemand = { fraction: 1 },
  ): Promise<BrowserMcInput> {
    this.#check();
    if (!this.done) throw new Error("distribution session is incomplete");
    if (!Number.isInteger(feeder) || feeder < 0 || feeder > 0xffffffff)
      throw new RangeError("invalid feeder index");
    const point = JSON.stringify(demand);
    assertEngineInputText(point);
    const input = this.reserve(this.host);
    try {
      await this.call(this.host, {
        op: "distribution_session_feeder",
        session: this.handle,
        feeder,
        demand: point,
        input: input.handle,
      });
      this.#check();
      return input;
    } catch (error) {
      input.free();
      throw error;
    }
  }

  /** Cancel between steps and release the planner. Returned inputs survive. */
  free(): void {
    if (this.#freed) return;
    this.#freed = true;
    this.signal?.removeEventListener("abort", this.#abort);
    void this.host
      .call({ op: "distribution_session_free", session: this.handle })
      .catch(() => {});
  }
}

/** Start a distribution design with local data. No places table is fetched. */
export async function openDistribution(
  request: DistributionRequest,
  options: DistributionSessionOptions,
  handle: number,
  call: Call,
  reserve: Reserve,
): Promise<BrowserDistributionSession> {
  const { signal, upstream } = options;
  signal?.throwIfAborted();
  if (!Number.isSafeInteger(request.seed) || request.seed < 0)
    throw new RangeError(
      "distribution seed must be a nonnegative safe integer",
    );
  const text = JSON.stringify(request);
  assertEngineInputText(text);
  if (upstream !== undefined) assertEngineInputText(upstream);
  const osm =
    typeof options.osm === "string" ? options.osm : JSON.stringify(options.osm);
  if (osm === undefined)
    throw new Error("distribution requires an Overpass extract");
  assertEngineInputText(osm, 8 * 1024 * 1024);
  const host = engineHost();
  try {
    await call(host, {
      op: "distribution_session_new",
      session: handle,
      request: text,
      osm,
      upstream,
    });
  } catch (error) {
    // A failed transport may have accepted the session before losing the reply.
    void host
      .call({ op: "distribution_session_free", session: handle })
      .catch(() => {});
    signal?.throwIfAborted();
    throw error;
  }
  const session = new BrowserDistributionSession(
    host,
    handle,
    call,
    reserve,
    signal,
  );
  if (signal?.aborted) {
    session.free();
    signal.throwIfAborted();
  }
  return session;
}
