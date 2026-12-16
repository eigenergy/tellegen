import { afterEach, describe, expect, it, vi } from "vitest";
import {
  parseWaterInp,
  probeWaterWorker,
  releaseWaterWorker,
  scheduleWaterPumps,
  simulateWater,
  waterScheduleBound,
  type PumpScheduleProblem,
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

const parsed = { nodes: [], links: [], pumps: [], duration: 0 };
const schedule = {
  nodes: [],
  links: [],
  step: 3600,
  duration: 900,
  periods: [{ time: 0, duration: 900 }],
  cost: 2,
};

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
    worker.reply({ type: "result", value: parsed });
    await expect(pending).resolves.toEqual(parsed);
    expect(worker.terminated).toBe(false);
    // The next call reuses the kept worker.
    const again = parseWaterInp("/water.wasm", "x", { workerFactory: factory });
    expect(worker.requests).toHaveLength(2);
    worker.reply({ type: "result", value: parsed });
    await again;
  });

  it("keeps the same efficiency and price choices for the schedule and bound", async () => {
    const worker = new FakeWorker();
    const opts = { workerFactory: () => worker };
    const choices: PumpScheduleProblem[] = [
      { energy: { efficiency: "Network" }, prices: "Unit" },
      { energy: { efficiency: { Constant: 0.8 } }, prices: "Network" },
    ];
    for (const problem of choices) {
      const run = scheduleWaterPumps(
        "/water.wasm",
        "x",
        problem,
        "nc",
        {},
        opts,
      );
      expect(worker.requests.at(-1)).toMatchObject({
        op: "schedule",
        args: { problem },
      });
      worker.reply({ type: "result", value: schedule });
      await run;
      const bound = waterScheduleBound("/water.wasm", "x", problem, opts);
      expect(worker.requests.at(-1)).toMatchObject({
        op: "schedule_bound",
        args: { problem },
      });
      worker.reply({
        type: "result",
        value: { lower_bound: 1, tolerance: 1e-8, iterations: 4 },
      });
      await bound;
    }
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
    worker.reply({ type: "result", value: schedule });
    await expect(pending).resolves.toEqual(schedule);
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
    second.reply({ type: "result", value: parsed });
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
      {
        workerFactory: () => worker,
        onProgress: (r) => {
          seen.push(r);
          if ("Instant" in r) r.Instant.step.time = 555;
        },
      },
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
            duration: 3600,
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
        links: ["pipe"],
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

  it("rejects wrong replies and terminates an incompatible worker", async () => {
    for (const bad of [
      { type: "ready" },
      { type: "result", value: null },
      { type: "result", value: [] },
      { type: "result", value: schedule },
      { type: "other" },
      null,
    ]) {
      const worker = new FakeWorker();
      const run = parseWaterInp("/water.wasm", "x", {
        workerFactory: () => worker,
      });
      worker.reply(bad as WaterWorkerResponse);
      await expect(run).rejects.toThrow(/water worker/);
      expect(worker.terminated).toBe(true);
    }
    const worker = new FakeWorker();
    const probe = probeWaterWorker("/water.wasm", {
      workerFactory: () => worker,
    });
    worker.reply({ type: "result", value: parsed });
    await expect(probe).resolves.toBe(false);
    expect(worker.terminated).toBe(true);
  });

  it("starts no cancelled work and distinguishes a deadline", async () => {
    const worker = new FakeWorker();
    const factory = () => worker;
    await expect(
      parseWaterInp("/water.wasm", "x", {
        workerFactory: factory,
        signal: AbortSignal.abort(),
      }),
    ).rejects.toMatchObject({ name: "AbortError" });
    expect(worker.requests).toHaveLength(0);
    const controller = new AbortController();
    const run = parseWaterInp("/water.wasm", "x", {
      workerFactory: factory,
      signal: controller.signal,
    });
    controller.abort(new DOMException("deadline", "TimeoutError"));
    await expect(run).rejects.toThrow(/deadline/);
    expect(worker.terminated).toBe(true);
  });

  it("keeps a concurrent worker separate from the warm one", async () => {
    const idle = new FakeWorker();
    const extra = new FakeWorker();
    const first = parseWaterInp("one", "a", { workerFactory: () => idle });
    const second = parseWaterInp("two", "b", { workerFactory: () => extra });
    expect(releaseWaterWorker()).toBe(false);
    extra.reply({ type: "result", value: parsed });
    await second;
    expect(extra.terminated).toBe(true);
    expect(idle.terminated).toBe(false);
    idle.reply({ type: "result", value: parsed });
    await first;
    expect(releaseWaterWorker()).toBe(true);
  });

  it("rejects a schedule that extends or drops a partial period", async () => {
    for (const periods of [
      [{ time: 0, duration: 3600 }],
      [{ time: 1, duration: 899 }],
      [],
    ]) {
      const worker = new FakeWorker();
      const pending = scheduleWaterPumps(
        "x",
        "x",
        {},
        "nc",
        {},
        { workerFactory: () => worker },
      );
      worker.reply({ type: "result", value: { ...schedule, periods } });
      await expect(pending).rejects.toThrow(/invalid water worker result/);
    }
  });

  it("withholds a step whose disconnected nodes cannot be looked up", async () => {
    for (const mask of [[1, 0], [0, 0], [-1], [0.5], [2], "J"]) {
      const worker = new FakeWorker();
      const onProgress = vi.fn();
      const pending = simulateWater(
        "x",
        "x",
        {},
        { workerFactory: () => worker, onProgress },
      );
      const step = {
        time: 0,
        heads: [1, 0],
        flows: [],
        emitter_flows: [0, 0],
        solver: "Gga",
        undefined_heads: mask,
      };
      worker.reply({
        type: "progress",
        report: JSON.stringify({
          Instant: { step, time: 0, solver: "Gga", duration: 0 },
        }),
      });
      worker.reply({
        type: "result",
        value: {
          nodes: ["R", "J"],
          links: [],
          steps: [],
          steps_streamed: 1,
          stopped: false,
        },
      });
      await expect(pending).rejects.toThrow(/water simulation/);
      expect(onProgress).not.toHaveBeenCalled();
    }
  });

  it("rejects duplicate, reversed, incomplete or corrupt simulation steps", async () => {
    for (const times of [
      [0, 0, 2],
      [0, 2, 1],
      [0, 1],
      [1, 2],
      [0, 2.5],
      [0, 2],
      [],
    ]) {
      const worker = new FakeWorker();
      const run = simulateWater("x", "x", {}, { workerFactory: () => worker });
      for (const time of times) {
        const flows =
          times.length === 2 && times[0] === 0 && time === 2 ? [null] : [0];
        const step = {
          time,
          flows,
          heads: [],
          emitter_flows: [],
          solver: "Gga",
        };
        worker.reply({
          type: "progress",
          report: JSON.stringify({
            Instant: { time, duration: 2, solver: "Gga", step },
          }),
        });
      }
      worker.reply({
        type: "result",
        value: {
          links: ["p"],
          nodes: [],
          steps: [],
          steps_streamed: times.length,
          stopped: false,
        },
      });
      await expect(run).rejects.toThrow(/water simulation/);
    }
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
