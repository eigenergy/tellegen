import { expect, expectTypeOf, it, vi } from "vitest";
import {
  contingencySupport,
  openContingencyStudy,
  parseContingencyList,
  type ContingencyContinuation,
  type ContingencyDetail,
  type ContingencyWorkerLike,
  type ContingencyWorkerRequest,
  type ContingencyWorkerResponse,
} from "../src/index.js";

const bytes = (data: unknown) => new TextEncoder().encode(JSON.stringify(data));
const inspection = {
  mode: "dc",
  scope: "sweep",
  total: 3,
  excluded: 0,
  max_length: 2,
  base_mva: 50,
  equipment: [],
  preparation: {},
  notes: [],
  diagnostics: [],
};

class WorkerDouble implements ContingencyWorkerLike {
  onerror: ContingencyWorkerLike["onerror"] = null;
  onmessage: ContingencyWorkerLike["onmessage"] = null;
  terminate = vi.fn();
  requests: ContingencyWorkerRequest[] = [];
  inspection = inspection;
  hold = false;
  version = 1;

  reply(data: ContingencyWorkerResponse) {
    this.onmessage?.({ data } as MessageEvent<ContingencyWorkerResponse>);
  }

  postMessage(req: ContingencyWorkerRequest) {
    this.requests.push(req);
    if (this.hold) return;
    const response =
      req.op === "support"
        ? { available: true }
        : req.op === "detail"
          ? { flows: [], status: "screened" }
          : req.op === "operating_point"
            ? { branches: [], generators: [] }
            : this.inspection;
    this.reply({
      id: req.id,
      version: this.version,
      ok: true,
      bytes: bytes(response),
    });
  }
}

function host() {
  const workers: WorkerDouble[] = [];
  const workerFactory = () => {
    const worker = new WorkerDouble();
    workers.push(worker);
    return worker;
  };
  return { workers, workerFactory };
}

it("uses a short-lived worker for a file with no model", async () => {
  const worker = new WorkerDouble();
  worker.hold = true;
  const input = { con: "CONTINGENCY 'line'\nEND\nEND" };
  const pending = parseContingencyList(input, {
    workerFactory: () => worker,
    wasmUrl: "/local.wasm",
  });
  await vi.waitFor(() => expect(worker.requests).toHaveLength(1));
  expect(worker.requests[0]).toEqual({
    op: "parse_list",
    settings: JSON.stringify(input),
    wasmUrl: "/local.wasm",
    id: 1,
    version: 1,
  });
  const list = { cases: [{ name: "line" }] };
  worker.reply({ id: 1, version: 1, ok: true, bytes: bytes(list) });
  expect(await pending).toEqual(list);
  expect(worker.terminate).toHaveBeenCalledOnce();
});

it("bounds a list before transfer and closes the worker on bad data or abort", async () => {
  const h = host();
  await expect(
    parseContingencyList({ con: "€".repeat(6 * 1024 * 1024) }, h),
  ).rejects.toMatchObject({ code: "invalid_request" });
  expect(h.workers).toHaveLength(0);

  const input = { con: "END" };
  await expect(parseContingencyList(input, h)).rejects.toThrow(/list response/);
  expect(h.workers[0].terminate).toHaveBeenCalledOnce();

  const worker = new WorkerDouble();
  worker.hold = true;
  const stop = new AbortController();
  const pending = parseContingencyList(input, {
    workerFactory: () => worker,
    signal: stop.signal,
  });
  await vi.waitFor(() => expect(worker.requests).toHaveLength(1));
  stop.abort();
  await expect(pending).rejects.toMatchObject({ name: "AbortError" });
  expect(worker.terminate).toHaveBeenCalledOnce();
});

it("keeps the prepared study until a caller disposes it", async () => {
  const h = host();
  const study = await openContingencyStudy("{}", { mode: "dc" }, h);
  const first = study.inspect();
  first.total = 0;
  expect(study.inspect().total).toBe(3);
  expect((await study.operatingPoint()).mode).toBe("dc");
  expect((await study.detail({ branch: 2 }, { verify: true })).method).toBe(
    "rebuild",
  );
  await expect(study.screen()).rejects.toMatchObject({ code: "out_of_range" });
  await expect(study.screen({ start: -1 })).rejects.toMatchObject({
    code: "invalid_request",
  });
  await expect(study.detail({ branch: 0 })).rejects.toThrow();
  expect(h.workers[0].requests.map((r) => r.op)).toEqual([
    "open",
    "operating_point",
    "detail",
  ]);
  study.dispose();
  expect(h.workers[0].terminate).toHaveBeenCalledOnce();
  await expect(study.operatingPoint()).rejects.toThrow(/disposed/);
});

it("stops an opening trace and never turns an arc into a controlled result", async () => {
  const workers: WorkerDouble[] = [];
  const study = await openContingencyStudy(
    "{}",
    { mode: "ac", deck: { con: "END" } },
    {
      workerFactory() {
        const worker = new WorkerDouble();
        worker.inspection = { ...inspection, mode: "ac", scope: "list" };
        workers.push(worker);
        return worker;
      },
    },
  );
  const [first] = workers;
  first.hold = true;
  await expect(study.continuation({ case: 3 })).rejects.toMatchObject({
    code: "invalid_request",
  });
  await expect(
    study.continuation({ case: 0 }, { first_step: NaN }),
  ).rejects.toThrow();
  const cancel = new AbortController();
  const running = study.continuation(
    { case: 1 },
    { signal: cancel.signal, max_arc_steps: 0 },
  );
  expectTypeOf(running).toEqualTypeOf<Promise<ContingencyContinuation>>();
  expect(first.requests[1]).toMatchObject({
    op: "continuation",
    settings: JSON.stringify({ case: 1, options: { max_arc_steps: 0 } }),
  });
  cancel.abort();
  await expect(running).rejects.toMatchObject({ name: "AbortError" });
  expect(first.terminate).toHaveBeenCalledOnce();
  await study.operatingPoint();
  const second = workers[1];
  second.hold = true;
  const partial = study.continuation({ case: 1 });
  const trace = {
    controlled: [],
    arclength: [],
    weakest: [],
    weakest_ehv: [],
    stop: "reached_target",
    controlled_stop: "minimum_step",
    arc_reached_one: true,
    lambda: 0.75,
  };
  const reply = (data: unknown) =>
    second.reply({
      id: second.requests.at(-1)!.id,
      version: 1,
      ok: true,
      bytes: bytes(data),
    });
  reply({ trace });
  expect((await partial).detail).toBeUndefined();
  const malformed = study.continuation({ case: 1 });
  reply({ trace, detail: { flows: [], voltages: [] } });
  await expect(malformed).rejects.toThrow(/continuation result/);
  expect(second.terminate).toHaveBeenCalledOnce();
  study.dispose();
});

it("stops just one study and retries its original settings after stale replies", async () => {
  const h = host();
  const options = { threshold: 1 };
  const a = await openContingencyStudy("{}", { mode: "dc", options }, h);
  const b = await openContingencyStudy("{}", { mode: "dc" }, h);
  options.threshold = 2;
  const [first, other] = h.workers;
  first.hold = true;
  const abort = new AbortController();
  const onProgress = vi.fn();
  const running = a.screen({ length: 2, signal: abort.signal, onProgress });
  const stale = first.onmessage;
  await expect(a.operatingPoint()).rejects.toThrow(/already running/);
  first.reply({ version: 1, id: 1, progress: { completed: 0, total: 2 } });
  first.reply({ version: 1, id: 2, progress: { completed: 1, total: 2 } });
  abort.abort();
  await expect(running).rejects.toMatchObject({ name: "AbortError" });
  expect(first.terminate).toHaveBeenCalledOnce();
  expect(other.terminate).not.toHaveBeenCalled();
  stale?.({
    data: { version: 1, id: 2, progress: { completed: 2, total: 2 } },
  } as MessageEvent<ContingencyWorkerResponse>);
  expect(onProgress.mock.calls).toEqual([[1, 2]]);
  await a.operatingPoint();
  expect(h.workers[2].requests[0]).toMatchObject({
    op: "open",
    settings: JSON.stringify({ mode: "dc", options: { threshold: 1 } }),
  });
  a.dispose();
  b.dispose();
});

it("distinguishes stop, deadline and a recoverable solver error", async () => {
  const h = host();
  const study = await openContingencyStudy("{}", { mode: "dc" }, h);
  const [worker] = h.workers;
  worker.hold = true;
  const p = study.detail({ branch: 99 });
  worker.reply({
    id: 2,
    version: 1,
    ok: false,
    fatal: false,
    error: "invalid equipment",
    code: "invalid_input",
  });
  await expect(p).rejects.toMatchObject({
    code: "invalid_input",
    failure: { kind: "engine" },
  });
  expect(worker.terminate).not.toHaveBeenCalled();
  const ctrl = new AbortController();
  const slow = study.operatingPoint({ signal: ctrl.signal });
  ctrl.abort(new DOMException("deadline", "TimeoutError"));
  await expect(slow).rejects.toMatchObject({
    name: "TimeoutError",
    failure: { stage: "receive" },
  });
  await study.operatingPoint();
  h.workers[1].hold = true;
  const op = study.operatingPoint();
  study.stop();
  await expect(op).rejects.toMatchObject({ name: "AbortError" });
  study.dispose();
});

it("rejects unsupported workers and invalid transfer dimensions", async () => {
  const incompatible = new WorkerDouble();
  incompatible.version = 2;
  await expect(
    contingencySupport({ workerFactory: () => incompatible }),
  ).rejects.toMatchObject({ code: "unsupported" });
  expect(incompatible.terminate).toHaveBeenCalledOnce();
  const h = host();
  const study = await openContingencyStudy("{}", { mode: "dc" }, h);
  const [worker] = h.workers;
  worker.hold = true;
  const screen = study.screen({ length: 1 });
  const coverage = {
    start: 0,
    length: 1,
    total: 3,
    attempted: 1,
    solved: 1,
    excluded: 0,
    skipped: 0,
    invalid: 0,
    island_dropped: 0,
    splits_network: 0,
    system_loss: 0,
    unsettled: 0,
    failed: 0,
    incomplete: 2,
    thermal_limits: 1,
    rated_interfaces: 0,
    voltage_buses: 0,
    unmonitored: 0,
    trimmed_buses: 0,
    base_settled: true,
    complete: false,
  };
  const report = {
    basis: "dc",
    start: 0,
    len: 1,
    total: 3,
    lines: [],
    violations: [],
    outages: [{}],
  };
  worker.reply({
    id: 2,
    version: 1,
    ok: true,
    bytes: bytes({
      mode: "dc",
      scope: "sweep",
      coverage,
      report,
      flow_branches: [1],
    }),
    values: new Float64Array(),
  });
  await expect(screen).rejects.toThrow(/matrix dimensions/);
  expect(worker.terminate).toHaveBeenCalledOnce();
  study.dispose();
});

it("rejects aborted and nonfinite requests before allocating a worker", async () => {
  const h = host();
  await expect(
    openContingencyStudy(
      "{}",
      { mode: "dc" },
      { ...h, signal: AbortSignal.abort() },
    ),
  ).rejects.toMatchObject({ name: "AbortError" });
  await expect(
    openContingencyStudy("{}", { mode: "dc", options: { threshold: NaN } }, h),
  ).rejects.toMatchObject({ code: "invalid_request" });
  expect(h.workers).toHaveLength(0);
});

it("keeps the reported reactive bound numeric for one-sided limits", () => {
  type Detail = Extract<ContingencyDetail, { mode: "ac" }>;
  type Row = NonNullable<Detail["at_limits"]>[number];
  expectTypeOf<Detail["beyond_limits"]>().toEqualTypeOf<Detail["at_limits"]>();
  type Upper = Extract<Row, { limit: "max" }>;
  type Lower = Extract<Row, { limit: "min" }>;
  expectTypeOf<Upper["q_min_mvar"]>().toEqualTypeOf<number | null>();
  expectTypeOf<Upper["q_max_mvar"]>().toEqualTypeOf<number>();
  expectTypeOf<Lower["q_min_mvar"]>().toEqualTypeOf<number>();
  expectTypeOf<Lower["q_max_mvar"]>().toEqualTypeOf<number | null>();
});
