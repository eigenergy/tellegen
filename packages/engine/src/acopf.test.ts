import { afterEach, describe, expect, it } from "vitest";
import {
  inspectMcOpf,
  probeMcOpfWorker,
  solveMcOpf,
  type McOpfInventory,
  type StoppedSolve,
} from "./index.js";
import {
  acOpfRequest,
  probeAcOpfWorker,
  optimizeAcLoadService,
  releaseAcOpfWorker,
  solveAcOpfModule,
  solveAcOpfModuleControlled,
  solveJointAcDcModule,
  type AcOpfWorkerFactory,
} from "./acopf.js";
import { canUseLegacyAcOpf } from "./acopf-protocol.js";
import type {
  AcOpfWorkerRequest,
  AcOpfWorkerResponse,
} from "./acopf-protocol.js";

class FakeWorker {
  onmessage: ((event: MessageEvent<AcOpfWorkerResponse>) => void) | null = null;
  onerror: ((event: ErrorEvent) => void) | null = null;
  onmessageerror: ((event: MessageEvent) => void) | null = null;
  terminated = false;
  request: AcOpfWorkerRequest | null = null;

  postMessage(request: AcOpfWorkerRequest) {
    this.request = request;
  }

  terminate() {
    this.terminated = true;
  }

  reply(response: AcOpfWorkerResponse) {
    this.onmessage?.({ data: response } as MessageEvent<AcOpfWorkerResponse>);
  }
}

const result: AcOpfWorkerResponse = {
  type: "result",
  response: { formulation: "acopf", status: "feasible" },
};

// The kept worker is module state; no test may leave one behind.
afterEach(() => {
  releaseAcOpfWorker();
});

describe("controlled AC OPF", () => {
  const point: StoppedSolve = {
    reason: "requested", iterations: 7, max_violation: 0.02, feasible: false,
    response: {
      formulation: "acopf", status: "stopped", objective: 250,
      vm: null, va: null, dispatch: null, injections: null, flows: null, residuals: null,
    },
  };

  it("maps settings to the request, with no iteration cap and a solver log", () => {
    const solver = { max_iterations: 2_147_483_647, print_level: 5 };
    expect(acOpfRequest({ opf_start: "dc_opf", soft_limits: true, soft_limit_penalty: 500 })).toEqual({
      formulation: "acopf",
      sensitivities: undefined,
      solver,
      opf_start: { from: "dc_opf" },
      soft_limits: { penalty: 500 },
    });
    // Every default leaves its field out.
    expect(acOpfRequest({
      opf_start: "case",
      soft_limits: false,
      angle_difference: true,
      thermal: "all",
      objective: "cost",
      accuracy: "standard",
      recovery: true,
    })).toEqual({ formulation: "acopf", sensitivities: undefined, solver });
  });

  it("sends a requested deadline without adding an iteration cap", () => {
    expect(acOpfRequest({ time_limit_s: null })).toEqual(acOpfRequest());
    expect(acOpfRequest({ time_limit_s: 0.125 }).solver).toEqual({
      max_iterations: 2_147_483_647, print_level: 5, time_limit_s: 0.125,
    });
    for (const value of [0, -1, NaN, Infinity, 1e-10, 1e60, "5"]) {
      expect(() => acOpfRequest({ time_limit_s: value })).toThrow(/time_limit_s/);
    }
  });

  it("maps limits, objective, accuracy and recovery", () => {
    expect(acOpfRequest({
      thermal: { branches: [] },
      angle_difference: false,
      objective: "losses",
      accuracy: "tight",
      recovery: false,
    })).toEqual({
      formulation: "acopf",
      sensitivities: undefined,
      solver: { max_iterations: 2_147_483_647, print_level: 5, accuracy: "tight", recovery: false },
      objective: "losses",
      limits: { angle_difference: false, thermal: { branches: [] } },
    });
    expect(acOpfRequest({ thermal: "rated" }).limits).toEqual({ angle_difference: true, thermal: "rated" });
  });

  it("only falls back to an older download for default solver settings", () => {
    expect(canUseLegacyAcOpf(acOpfRequest())).toBe(true);
    for (const setting of [
      { time_limit_s: 1 },
      { accuracy: "tight" },
      { recovery: false },
      { objective: "losses" },
      { thermal: "rated" },
      { angle_difference: false },
      { opf_start: "dc_opf" },
      { soft_limits: true },
    ]) {
      expect(canUseLegacyAcOpf(acOpfRequest(setting))).toBe(false);
    }
    expect(canUseLegacyAcOpf({ solver: { max_iterations: 2 } })).toBe(false);
  });

  it("delivers queued iterations before reporting a worker crash", async () => {
    const worker = new FakeWorker();
    const seen: number[] = [];
    const pending = solveAcOpfModuleControlled("/acopf.wasm", "{}", {
      workerFactory: () => worker,
      everyIteration: true,
      onProgress: (event) => {
        if (event.event === "iteration") seen.push(event.iteration);
      },
    });
    for (const iteration of [1, 2]) {
      worker.reply({ type: "progress", event: {
        event: "iteration", iteration, restoration: false, elapsed_s: 0.01,
        objective: 10, barrier: 0.01, primal_infeasibility: 1, dual_infeasibility: 2,
      } });
    }
    worker.onerror?.({} as ErrorEvent);
    await expect(pending).rejects.toThrow("AC OPF worker failed");
    expect(seen).toEqual([1, 2]);
  });

  it.each([false, true])("streams progress (every iteration: %s)", async (everyIteration) => {
    const worker = new FakeWorker();
    const events: string[] = [];
    const edits = { deltas: { 2: 10 }, rates: { 3: 5 } };
    const pending = solveAcOpfModuleControlled("/acopf.wasm", "{}", {
      workerFactory: () => worker,
      edits,
      everyIteration,
      onProgress: (event) => events.push(event.event),
    });
    expect(worker.request).toMatchObject({ type: "solve", progress: true, everyIteration });
    expect(worker.request?.type === "solve" && JSON.parse(worker.request.requestJson).edits).toEqual(edits);
    worker.reply({ type: "progress", event: { event: "phase", label: "base solve" } });
    worker.reply({ type: "progress", event: { event: "checkpoint", point } });
    worker.reply(result);
    await expect(pending).resolves.toEqual({ kind: "solved", response: result.response });
    expect(events).toEqual(["phase", "checkpoint"]);
    expect(worker.terminated).toBe(false);
  });

  it.each([point, { ...point, iterations: 0, response: null, feasible: null, max_violation: null }])(
    "distinguishes a stopped solve after $iterations iterations from a solution", async (stopped) => {
      const worker = new FakeWorker();
      const pending = solveAcOpfModuleControlled("/acopf.wasm", "{}", { workerFactory: () => worker });
      worker.reply({ type: "stopped", stopped: { ...stopped, reason: "time_limit" } });
      await expect(pending).resolves.toEqual({ kind: "stopped", stopped: { ...stopped, reason: "time_limit" } });
    },
  );

  it("stops by terminating the worker, after the last checkpoint arrived", async () => {
    const worker = new FakeWorker();
    const stop = new AbortController();
    let last: unknown = null;
    const pending = solveAcOpfModuleControlled("/acopf.wasm", "{}", {
      workerFactory: () => worker,
      signal: stop.signal,
      onProgress: (event) => {
        if (event.event === "checkpoint") last = event.point;
        stop.abort();
      },
    });
    worker.reply({ type: "progress", event: { event: "checkpoint", point } });
    worker.reply(result);
    await expect(pending).rejects.toMatchObject({ name: "AbortError" });
    expect(worker.terminated).toBe(true);
    expect(last).toEqual(point);
  });
});

describe("experimental AC OPF worker host", () => {
  it.each([null, 0.25])("omits only an unset deadline on diagnosis (%s)", async (limit) => {
    const worker = new FakeWorker();
    const settings = Object.freeze({ recovery: true, time_limit_s: limit });
    const pending = optimizeAcLoadService(
      "/acopf.wasm", "{}", { formulation: "acopf", settings },
      { mode: "minimum_unserved" }, undefined, () => worker,
    );
    const sent = worker.request?.type === "solve" && JSON.parse(worker.request.requestJson);
    expect(sent.settings).toEqual(limit === null ? { recovery: true } : settings);
    worker.reply({ type: "error", message: "unsupported settings", code: "unsupported" });
    await expect(pending).rejects.toMatchObject({ code: "unsupported" });
  });

  it("keeps diagnosis separate from the economic solve", async () => {
    const worker = new FakeWorker();
    const policy = { mode: "minimum_unserved" } as const;
    const pending = optimizeAcLoadService("/acopf.wasm", "{}", { formulation: "acopf" }, policy, undefined, () => worker);
    expect(worker.request?.type === "solve" && JSON.parse(worker.request.requestJson)).toEqual({
      formulation: "acopf", load_service: policy,
    });
    const report = { formulation: "acopf" as const, policy, qualification: "feasible_point" as const, requested_mw: 90,
      served_mw: 80, unserved_mw: 10, diagnostics: [], buses: [{bus: 2, unserved_mw: 10}] };
    worker.reply({ type: "service_result", response: report });
    await expect(pending).resolves.toEqual(report);
  });

  it("sends sensitivity requests to the separate solver", async () => {
    const worker = new FakeWorker();
    const cells = [{ operand: { Price: "Active" }, parameter: { Demand: "Active" } }] as const;
    const pending = solveAcOpfModule("/acopf.wasm", "{}", undefined, () => worker, [...cells]);
    expect(worker.request?.type).toBe("solve");
    if (worker.request?.type === "solve") {
      expect(JSON.parse(worker.request.requestJson)).toEqual({ formulation: "acopf", sensitivities: cells });
    }
    worker.reply(result);
    await expect(pending).resolves.toEqual(result.response);
  });

  it("keeps the engine error code after a worker failure", async () => {
    const worker = new FakeWorker();
    const pending = solveAcOpfModule("/acopf.wasm", "{}", undefined, () => worker);
    worker.reply({ type: "error", message: "unsupported sensitivity", code: "unsupported" });
    await expect(pending).rejects.toMatchObject({ message: "unsupported sensitivity", code: "unsupported" });
  });

  it("enables the capability only after the WASI worker probes successfully", async () => {
    const worker = new FakeWorker();
    const factory = () => worker;
    const pending = probeAcOpfWorker("/acopf.wasm", factory);
    expect(worker.request).toEqual({ type: "probe", wasmUrl: "/acopf.wasm" });
    worker.reply({ type: "ready" });
    await expect(pending).resolves.toBe(true);
    // The probed worker holds the compiled module and serves the first solve.
    expect(worker.terminated).toBe(false);
    const solve = solveAcOpfModule("/acopf.wasm", "{}", undefined, factory);
    expect(worker.request).toMatchObject({ type: "solve" });
    worker.reply(result);
    await expect(solve).resolves.toMatchObject({ formulation: "acopf" });
    expect(releaseAcOpfWorker()).toBe(true);
    expect(worker.terminated).toBe(true);
    expect(releaseAcOpfWorker()).toBe(false);
  });

  it("keeps the capability disabled when the asset or ABI probe fails", async () => {
    const worker = new FakeWorker();
    const pending = probeAcOpfWorker("/missing.wasm", () => worker);
    worker.reply({ type: "error", message: "HTTP 404" });
    await expect(pending).resolves.toBe(false);
    expect(worker.terminated).toBe(true);
  });

  it("terminates the isolated worker on cancellation and never falls back", async () => {
    const worker = new FakeWorker();
    const factory: AcOpfWorkerFactory = () => worker;
    const abort = new AbortController();
    const pending = solveAcOpfModule(
      "/acopf.wasm",
      "{}",
      abort.signal,
      factory,
    );
    abort.abort();
    await expect(pending).rejects.toMatchObject({ name: "AbortError" });
    expect(worker.terminated).toBe(true);
  });

  it("attributes a deadline to an unresponsive AC worker without reporting physical infeasibility", async () => {
    const worker = new FakeWorker();
    const abort = new AbortController();
    const pending = solveAcOpfModule("/acopf.wasm", "{}", abort.signal, () => worker);
    abort.abort(new DOMException("Deadline elapsed", "TimeoutError"));
    await expect(pending).rejects.toMatchObject({code: "internal", failure: {operation: "acopf", kind: "worker", stage: "receive", evidence: {event: "timeout"}}});
    expect(worker.terminated).toBe(true);
  });

  it("returns the typed solve response and keeps one worker across solves", async () => {
    const workers = [new FakeWorker(), new FakeWorker()];
    let index = 0;
    const factory = () => workers[index++];
    const first = solveAcOpfModule("/acopf.wasm", "{}", undefined, factory);
    workers[0].reply(result);
    await expect(first).resolves.toMatchObject({ formulation: "acopf" });
    const second = solveAcOpfModule("/acopf.wasm", "{}", undefined, factory);
    workers[0].reply(result);
    await expect(second).resolves.toMatchObject({ formulation: "acopf" });
    // A solve error is an answer; the worker stays.
    const failed = solveAcOpfModule("/acopf.wasm", "{}", undefined, factory);
    workers[0].reply({ type: "error", message: "did not converge" });
    await expect(failed).rejects.toThrow("did not converge");
    expect(index).toBe(1);
    expect(workers[0].terminated).toBe(false);
    expect(workers[0].onmessage).toBeNull();
  });

  it("ignores a result that arrives while a cancelled solve is validated", async () => {
    const workers = [new FakeWorker(), new FakeWorker()];
    let index = 0;
    const factory = () => workers[index++];
    const abort = new AbortController();
    const cancelled = solveAcOpfModule(
      "/acopf.wasm",
      "{}",
      abort.signal,
      factory,
    );
    // The reply starts validation, which awaits its validators; the abort
    // lands before validation ends.
    workers[0].reply(result);
    abort.abort();
    await expect(cancelled).rejects.toMatchObject({ name: "AbortError" });
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(workers[0].terminated).toBe(true);
    const next = solveAcOpfModule("/acopf.wasm", "{}", undefined, factory);
    expect(index).toBe(2);
    workers[1].reply(result);
    await expect(next).resolves.toMatchObject({ formulation: "acopf" });
  });

  it("starts a fresh worker after a cancelled solve", async () => {
    const workers = [new FakeWorker(), new FakeWorker()];
    let index = 0;
    const factory = () => workers[index++];
    const abort = new AbortController();
    const cancelled = solveAcOpfModule(
      "/acopf.wasm",
      "{}",
      abort.signal,
      factory,
    );
    abort.abort();
    await expect(cancelled).rejects.toMatchObject({ name: "AbortError" });
    expect(workers[0].terminated).toBe(true);
    const next = solveAcOpfModule("/acopf.wasm", "{}", undefined, factory);
    expect(workers[1].request).toMatchObject({ type: "solve" });
    workers[1].reply(result);
    await expect(next).resolves.toMatchObject({ formulation: "acopf" });
    expect(workers[1].terminated).toBe(false);
  });

  it("replaces a failed worker and gives an overlapping call its own", async () => {
    const workers = [new FakeWorker(), new FakeWorker(), new FakeWorker()];
    let index = 0;
    const factory = () => workers[index++];
    const crashed = solveAcOpfModule("/acopf.wasm", "{}", undefined, factory);
    workers[0].onerror?.({} as ErrorEvent);
    await expect(crashed).rejects.toThrow("AC OPF worker failed");
    expect(workers[0].terminated).toBe(true);

    const first = solveAcOpfModule("/acopf.wasm", "{}", undefined, factory);
    const overlapping = solveAcOpfModule(
      "/acopf.wasm",
      "{}",
      undefined,
      factory,
    );
    expect(index).toBe(3);
    workers[2].reply(result);
    await expect(overlapping).resolves.toMatchObject({ formulation: "acopf" });
    // The extra worker is not kept; the first one is.
    expect(workers[2].terminated).toBe(true);
    workers[1].reply(result);
    await expect(first).resolves.toMatchObject({ formulation: "acopf" });
    expect(workers[1].terminated).toBe(false);
  });
  it("terminates a pending probe when its owner is disposed", async () => {
    const worker = new FakeWorker();
    const abort = new AbortController();
    const pending = probeAcOpfWorker("/acopf.wasm", () => worker, abort.signal);
    abort.abort();
    await expect(pending).resolves.toBe(false);
    expect(worker.terminated).toBe(true);
    expect(worker.onmessage).toBeNull();
  });

  it("does not create a worker for an already cancelled probe", async () => {
    const abort = new AbortController();
    abort.abort();
    let created = false;
    await expect(
      probeAcOpfWorker(
        "/acopf.wasm",
        () => {
          created = true;
          return new FakeWorker();
        },
        abort.signal,
      ),
    ).resolves.toBe(false);
    expect(created).toBe(false);
  });

  it("disposes the worker if posting the request throws", async () => {
    const worker = new FakeWorker();
    worker.postMessage = () => {
      throw new Error("post failed");
    };
    await expect(
      solveAcOpfModule("/acopf.wasm", "{}", undefined, () => worker),
    ).rejects.toThrow("post failed");
    expect(worker.terminated).toBe(true);
  });
});

it("sends joint dispatch to the dedicated worker and rejects an ordinary result", async () => {
  const worker = new FakeWorker();
  const pending = solveJointAcDcModule(
    "/acopf.wasm",
    "{}",
    undefined,
    () => worker,
  );
  expect(worker.request).toMatchObject({
    type: "solve",
    requestJson: JSON.stringify({ formulation: "acopf", ac_dc: true }),
  });
  worker.reply({
    type: "result",
    response: { formulation: "acopf", status: "feasible" },
  });
  await expect(pending).rejects.toThrow("no joint result");
  // The worker answered, so it is kept until released.
  expect(worker.terminated).toBe(false);
  expect(releaseAcOpfWorker()).toBe(true);
  expect(worker.terminated).toBe(true);
});

for (const type of ["result", "joint_result"] as const) {
  it(`rejects malformed ${type} and replaces its worker`, async () => {
    const workers = [new FakeWorker(), new FakeWorker()];
    let created = 0;
    const factory = () => workers[created++];
    const pending = type === "result"
      ? solveAcOpfModule("/acopf.wasm", "{}", undefined, factory)
      : solveJointAcDcModule("/acopf.wasm", "{}", undefined, factory);
    workers[0].reply({ type, response: {} } as AcOpfWorkerResponse);
    await expect(pending).rejects.toThrow("Invalid engine");
    expect(workers[0].terminated).toBe(true);
    const next = solveAcOpfModule("/acopf.wasm", "{}", undefined, factory);
    expect(created).toBe(2);
    workers[1].reply(result);
    await expect(next).resolves.toMatchObject({ formulation: "acopf" });
  });
}

it("rejects invalid numeric sensitivity entries before exposing a solve", async () => {
  const worker = new FakeWorker();
  const pending = solveAcOpfModule("/acopf.wasm", "{}", undefined, () => worker);
  worker.reply({ type: "result", response: {
    formulation: "acopf", status: "feasible",
    sensitivities: [{
      rows: [{ operand: { Dispatch: "Active" }, element: { Generator: 1 }, index: 0 }],
      cols: [{ parameter: { Demand: "Active" }, element: { Bus: 2 }, index: 0 }],
      units: "MW/MW", values: [["bad"]],
    }],
  } } as unknown as AcOpfWorkerResponse);
  await expect(pending).rejects.toThrow("/sensitivities/0/values/0/0");
  expect(worker.terminated).toBe(true);
});
it("cancels joint dispatch by terminating its worker", async () => {
  const worker = new FakeWorker();
  const abort = new AbortController();
  const pending = solveJointAcDcModule(
    "/acopf.wasm",
    "{}",
    abort.signal,
    () => worker,
  );
  abort.abort();
  await expect(pending).rejects.toMatchObject({ name: "AbortError" });
  expect(worker.terminated).toBe(true);
});

describe("experimental distribution OPF", () => {
  const inventory: McOpfInventory = {
    calculation: "inspect",
    default_objective: "source_import",
    scope: null,
    selection_required: false,
    channels: [{
      target: { kind: "generator", device: "roof", channel: 0 },
      bus: "jetty", terminals: ["a"],
      active_w: [0, 1450], reactive_var: [null, 350],
      baseline_w: 340, baseline_var: 0, rating_a: null, rating_va: 1500,
    }],
  };

  it("requires a versioned reply from the optional solver", async () => {
    const worker = new FakeWorker();
    const factory = () => worker;
    const old = probeMcOpfWorker("old", factory);
    expect(worker.request).toEqual({type:"probe",operation:"mc_opf",wasmUrl:"old"});
    worker.reply({type:"ready"});
    expect(await old).toBe(false);
    const current = probeMcOpfWorker("new", factory);
    worker.reply({type:"ready", distribution:1});
    expect(await current).toBe(true);
    const read = inspectMcOpf("new", "module", {workerFactory:factory});
    expect(worker.request).toMatchObject({
      operation:"mc_opf",
      requestJson:'{"calculation":"inspect"}',
      progress:false,
    });
    worker.reply({type:"distribution",response:inventory});
    await expect(read).resolves.toEqual(inventory);
  });

  it("rejects non-finite controls and cancellation before starting a worker", async () => {
    let count = 0;
    const workerFactory = () => { count++; return new FakeWorker(); };
    const signal = AbortSignal.abort();
    await expect(inspectMcOpf("asset","module",{workerFactory,signal}))
      .rejects.toMatchObject({ name:"AbortError" });
    await expect(solveMcOpf("asset","module",{
      calculation:"mc_linear_opf",options:{tolerance:NaN},
    },{ workerFactory })).rejects.toThrow(/finite/);
    expect(count).toBe(0);
  });

  it("terminates a busy worker and ignores its stale response", async () => {
    const worker = new FakeWorker();
    const stop = new AbortController();
    const pending = inspectMcOpf("asset","module",{
      workerFactory:()=>worker,signal:stop.signal,
    });
    const stale = worker.onmessage;
    stop.abort();
    await expect(pending).rejects.toMatchObject({name:"AbortError"});
    expect(worker.terminated).toBe(true);
    stale?.({ data: { type:"distribution",response:inventory } } as MessageEvent<AcOpfWorkerResponse>);
    expect(worker.onmessage).toBeNull();
  });

  it("rejects malformed reports and duplicate channels before returning them", async () => {
    for(const bad of [
      { ...inventory, channels:[...inventory.channels,...inventory.channels] },
      { ...inventory, channels:[{...inventory.channels[0],rating_va:NaN}] },
    ]) {
      const worker = new FakeWorker();
      const pending = inspectMcOpf("asset","module",{workerFactory:()=>worker});
      worker.reply({type:"distribution",response:bad});
      await expect(pending).rejects.toThrow(/channel|rating_va/);
      expect(worker.terminated).toBe(true);
    }
  });
});
