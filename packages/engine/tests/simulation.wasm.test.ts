import { readFileSync } from "node:fs";
import { beforeAll, beforeEach, expect, it, vi } from "vitest";
import type { EngineHost } from "../src/host.js";
import {
  BrowserMcSimulation,
  createMcSimulation,
  type McSimulationProgress,
  type McSimulationRequest,
} from "../src/simulation.js";
import {
  emptyHandles,
  runRequest,
  type EngineRequest,
} from "../src/protocol.js";
import * as wasm from "../src/wasm-pkg/tellegen.js";

/** A stand-in for the isolated worker: real engine, and `cancel` ends it. */
const worker = vi.hoisted(() => ({
  requests: [] as EngineRequest[],
  cancelled: [] as string[],
  create: (): EngineHost => {
    throw new Error("not ready");
  },
}));
vi.mock("../src/host.js", async (original) => ({
  ...(await original<object>()),
  isolatedEngineHost: () => worker.create(),
}));

beforeAll(() => {
  wasm.initSync({
    module: readFileSync(
      new URL("../src/wasm-pkg/tellegen_bg.wasm", import.meta.url),
    ),
  });
  worker.create = () => {
    const handles = emptyHandles();
    let ended: Error | null = null;
    return {
      kind: "worker",
      async call(request) {
        worker.requests.push(request);
        await new Promise((resolve) => setTimeout(resolve, 0));
        if (ended) throw ended;
        // No time budget: one step per batch.
        const value = await runRequest(
          wasm,
          handles,
          request.op === "mc_simulation_advance"
            ? { ...request, budget_ms: 0 }
            : request,
        );
        if (ended) throw ended;
        return value;
      },
      cancel(reason) {
        worker.cancelled.push(reason.name);
        ended ??= reason;
        return true;
      },
    };
  };
});
beforeEach(() => {
  worker.requests = [];
  worker.cancelled = [];
});

const master = `clear
new circuit.c basekv=0.4 pu=1 phases=3 bus1=sourcebus
redirect ../shared/shape.dss
new linecode.z nphases=4 r1=0.3 x1=0.1 r0=0.9 x0=0.3 c1=0 c0=0 units=km
new line.Main bus1=sourcebus.1.2.3.0 bus2=b1.1.2.3.4 phases=4 linecode=z length=0.2 units=km
new load.house bus1=b1.1.4 phases=1 kv=0.23094 kw=6 kvar=1 daily=day model=1
set mode=daily stepsize=1h number=4
set controlmode=off
solve
`;
function open(
  request: McSimulationRequest = {},
  signal?: AbortSignal,
  shape = "0.2 1.0 0.5 0.1",
) {
  const text = (value: string) => new TextEncoder().encode(value);
  return createMcSimulation(
    [
      { path: "feeder/Master.dss", bytes: text(master) },
      {
        path: "shared/shape.dss",
        bytes: text(`new loadshape.day npts=4 interval=1 mult=(${shape})\n`),
      },
    ],
    "feeder/Master.dss",
    request,
    signal,
  );
}

it("reports progress and keeps every step's values", async () => {
  const simulation = await open({
    record: { voltages: ["B1"], flows: ["load.house"] },
  });
  const { info } = simulation;
  expect(info.step_count).toBe(4);
  expect(info.step_s).toBe(3600);
  expect(info.channels).toHaveLength(16);
  const seen: number[] = [];
  const end = await simulation.run({
    onProgress: (progress) => seen.push(progress.completed_steps),
  });
  expect(seen).toEqual([1, 2, 3, 4]);
  expect(end.status).toBe("finished");
  expect([...simulation.series("time_s")]).toEqual([3600, 7200, 10800, 14400]);

  const load = simulation.series("load_p_w");
  const sum = load.reduce((a, b) => a + b, 0);
  expect(end.totals.load_energy_wh.re).toBeCloseTo(sum, 6);
  const balance =
    end.totals.load_energy_wh.re + end.totals.loss_energy_wh.re;
  expect(end.totals.source_energy_wh.re / balance).toBeCloseTo(1, 5);
  expect(end.totals.source_impedance_loss_wh.re).toBeGreaterThan(0);

  const powers = info.channels.flatMap((channel, k) =>
    channel.element === "load.house" && channel.quantity === "p_w" ? [k] : [],
  );
  expect(powers).toHaveLength(2);
  for (let step = 0; step < 4; step++) {
    const total = powers.reduce((a, k) => a + simulation.channelsAt(step)[k], 0);
    expect(total).toBeCloseTo(load[step], 6);
    expect(simulation.series(powers[0])[step]).toBe(
      simulation.channelsAt(step)[powers[0]],
    );
  }
  expect(() => simulation.series(16)).toThrow("no column 16");
  expect(() => simulation.series(-1)).toThrow("no column -1");
  expect(() => simulation.channelsAt(4)).toThrow("not complete");
  simulation.free();
  expect(worker.cancelled).toHaveLength(1);
  expect(simulation.series("load_p_w")).toEqual(load);
});

it("stops between batches, keeps the steps and goes on", async () => {
  const whole = await open();
  await whole.run();

  const simulation = await open();
  const stopped = await simulation.run({
    onProgress: (progress) => {
      if (progress.completed_steps === 2) simulation.stop();
    },
  });
  expect(stopped.status).toBe("running");
  expect(simulation.completedSteps).toBe(2);
  expect(simulation.series("load_p_w")).toHaveLength(2);
  for (const maxSteps of [0.5, NaN, -1])
    await expect(simulation.run({ maxSteps })).rejects.toThrow("whole number");
  expect((await simulation.run({ maxSteps: 1 })).completed_steps).toBe(3);
  const end = await simulation.run();
  expect(end).toEqual(whole.progress);
  expect(simulation.series("loss_p_w")).toEqual(whole.series("loss_p_w"));
  expect(worker.cancelled).toEqual([]);
});

it("ends the worker when its signal aborts and keeps the completed steps", async () => {
  const abort = new AbortController();
  const simulation = await open({}, abort.signal);
  const run = simulation.run({
    onProgress: (progress: McSimulationProgress) => {
      if (progress.completed_steps === 2) abort.abort();
    },
  });
  await expect(run).rejects.toMatchObject({ name: "AbortError" });
  expect(worker.cancelled).toEqual(["AbortError"]);
  expect(simulation.series("load_p_w")).toHaveLength(2);
  await expect(simulation.run()).rejects.toMatchObject({ name: "AbortError" });

  const early = new AbortController();
  const opening = open({}, early.signal);
  early.abort();
  await expect(opening).rejects.toMatchObject({ name: "AbortError" });
  const before = worker.requests.length;
  await expect(open({}, early.signal)).rejects.toMatchObject({
    name: "AbortError",
  });
  expect(worker.requests).toHaveLength(before);
});

it("returns a failed step with the steps before it", async () => {
  const simulation = await open(
    { solver: { power_flow: { max_iterations: 3 } } },
    undefined,
    "0.0001 100 1 1",
  );
  const end = await simulation.run();
  expect(end.status).toMatchObject({ failed: { step_index: 1 } });
  expect(end.totals.steps).toBe(1);
  expect(simulation.series("time_s")).toHaveLength(1);
});

it("refuses a second run, an unknown name and too much data", async () => {
  const simulation = await open();
  const run = simulation.run();
  await expect(simulation.run()).rejects.toThrow("already running");
  await run;

  await expect(open({ record: { flows: ["line.z"] } })).rejects.toThrow(
    "no line `z`",
  );
  expect(worker.cancelled).toHaveLength(1);

  const info = { ...simulation.info, step_count: 35_040 };
  const channels = Array.from({ length: 20_000 }, () => info.channels[0]);
  expect(
    () => new BrowserMcSimulation(worker.create(), { ...info, channels }),
  ).toThrow("record fewer");
});
