import { afterEach, describe, expect, it } from "vitest";
import {
  parseWaterInp,
  probeWaterWorker,
  releaseWaterWorker,
  scheduleWaterPumps,
  simulateWater,
  type WaterProgress,
} from "./water.js";
import type {
  WaterWorkerRequest,
  WaterWorkerResponse,
} from "./water-protocol.js";

class FakeWorker {
  onmessage: ((event: MessageEvent<WaterWorkerResponse>) => void) | null = null;
  onerror: ((event: ErrorEvent) => void) | null = null;
  onmessageerror: ((event: MessageEvent) => void) | null = null;
  terminated = false;
  requests: WaterWorkerRequest[] = [];

  postMessage(request: WaterWorkerRequest) {
    this.requests.push(request);
  }

  terminate() {
    this.terminated = true;
  }

  reply(response: WaterWorkerResponse) {
    this.onmessage?.({ data: response } as MessageEvent<WaterWorkerResponse>);
  }
}

// The kept worker is module state; no test may leave one behind.
afterEach(() => {
  releaseWaterWorker();
});

describe("experimental water worker host", () => {
  it("sends the operation and its arguments, and keeps the worker", async () => {
    const worker = new FakeWorker();
    const factory = () => worker;
    const pending = parseWaterInp("/water.wasm", "[END]\n", {
      workerFactory: factory,
    });
    expect(worker.requests[0]).toEqual({
      type: "call",
      wasmUrl: "/water.wasm",
      op: "parse",
      args: { text: "[END]\n" },
    });
    worker.reply({ type: "result", value: { nodes: [] } });
    await expect(pending).resolves.toEqual({ nodes: [] });
    expect(worker.terminated).toBe(false);
    // The next call reuses the kept worker.
    const again = parseWaterInp("/water.wasm", "x", { workerFactory: factory });
    expect(worker.requests).toHaveLength(2);
    worker.reply({ type: "result", value: 1 });
    await again;
  });

  it("routes progress reports until the result", async () => {
    const worker = new FakeWorker();
    const reports: WaterProgress[] = [];
    const pending = scheduleWaterPumps(
      "/water.wasm",
      "x",
      {},
      "nc",
      {},
      {
        workerFactory: () => worker,
        onProgress: (r) => reports.push(r),
      },
    );
    worker.reply({
      type: "progress",
      report: '{"Phase":"POUNCE MPCC: 1 variables"}',
    });
    worker.reply({ type: "progress", report: "not json" });
    worker.reply({
      type: "progress",
      report:
        '{"Iteration":{"iteration":3,"objective":1,"primal_infeasibility":0.1,"dual_infeasibility":0.2,"barrier":0.01,"restoration":false}}',
    });
    worker.reply({ type: "result", value: { cost: 2 } });
    await expect(pending).resolves.toEqual({ cost: 2 });
    expect(reports).toHaveLength(2);
    expect("Phase" in reports[0]).toBe(true);
  });

  it("terminates the worker on abort and starts a fresh one next time", async () => {
    const first = new FakeWorker();
    const controller = new AbortController();
    const pending = parseWaterInp("/water.wasm", "x", {
      workerFactory: () => first,
      signal: controller.signal,
    });
    controller.abort();
    await expect(pending).rejects.toThrow(/cancelled/);
    expect(first.terminated).toBe(true);
    const second = new FakeWorker();
    const next = parseWaterInp("/water.wasm", "x", {
      workerFactory: () => second,
    });
    expect(second.requests).toHaveLength(1);
    second.reply({ type: "result", value: 0 });
    await next;
  });

  it("rejects with the reactor's error and keeps the worker", async () => {
    const worker = new FakeWorker();
    const pending = parseWaterInp("/water.wasm", "x", {
      workerFactory: () => worker,
    });
    worker.reply({ type: "error", message: "unknown water operation" });
    await expect(pending).rejects.toThrow("unknown water operation");
    expect(worker.terminated).toBe(false);
  });

  it("probes to true, and to false (releasing the worker) on failure", async () => {
    const ok = new FakeWorker();
    const yes = probeWaterWorker("/water.wasm", { workerFactory: () => ok });
    ok.reply({ type: "ready" });
    await expect(yes).resolves.toBe(true);
    releaseWaterWorker();
    const bad = new FakeWorker();
    const no = probeWaterWorker("/missing.wasm", { workerFactory: () => bad });
    bad.reply({ type: "error", message: "water wasm fetch failed (HTTP 404)" });
    await expect(no).resolves.toBe(false);
    expect(bad.terminated).toBe(true);
  });

  it("rebuilds a simulation's steps from its instant reports", async () => {
    const worker = new FakeWorker();
    const seen: WaterProgress[] = [];
    const pending = simulateWater(
      "/water.wasm",
      "[END]\n",
      {},
      { workerFactory: () => worker, onProgress: (r) => seen.push(r) },
    );
    expect(worker.requests[0]).toMatchObject({
      op: "simulate",
      args: { omit_steps: true },
    });
    const step = (time: number) => ({
      time,
      flows: [time],
      heads: [],
      emitter_flows: [],
      solver: "Gga",
      residuals: {},
      tank_closed: [],
    });
    for (const time of [0, 3600])
      worker.reply({
        type: "progress",
        report: JSON.stringify({
          Instant: {
            time,
            duration: 7200,
            solver: "Gga",
            events: 0,
            step: step(time),
          },
        }),
      });
    worker.reply({
      type: "result",
      value: {
        nodes: [],
        links: [],
        steps: [],
        events: [],
        notes: [],
        stopped: false,
        steps_streamed: 2,
      },
    });
    const sim = await pending;
    expect(sim.steps.map((s) => s.time)).toEqual([0, 3600]);
    expect("steps_streamed" in sim).toBe(false);
    // The caller's listener still sees every report.
    expect(seen).toHaveLength(2);
  });

  it("refuses a result whose streamed steps went missing", async () => {
    const worker = new FakeWorker();
    const pending = simulateWater(
      "/water.wasm",
      "[END]\n",
      {},
      { workerFactory: () => worker },
    );
    worker.reply({
      type: "result",
      value: {
        nodes: [],
        links: [],
        steps: [],
        events: [],
        notes: [],
        stopped: false,
        steps_streamed: 1,
      },
    });
    await expect(pending).rejects.toThrow("streamed 0 of 1");
  });
});
