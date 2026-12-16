/** The water reactor itself (`npm run wasm:water`), run on the calling thread
 * through the same instantiation the water worker uses. Skipped when the
 * asset is not built, unless `TELLEGEN_WATER_ASSET_REQUIRED` is set (the JS
 * gate, which builds it): then a missing asset fails. */
import { existsSync, readFileSync } from "node:fs";
import { describe, expect, it, vi } from "vitest";
import type {
  WaterWorkerRequest,
  WaterWorkerResponse,
} from "../src/water-protocol.js";
import { instantiateWater } from "../src/water-wasi.js";
import type {
  PumpScheduleSolution,
  WaterCase,
  WaterSimulation,
} from "../src/water.js";

const asset = new URL(
  "../../../target/experimental-water/tellegen_water_wasi.wasm",
  import.meta.url,
);

/** A reservoir, a pump on tank-level controls, a demand, a tank. */
const NETWORK = `[JUNCTIONS]
J1  0  0
J2  0  100  d

[RESERVOIRS]
R   0

[TANKS]
T   40  5  1  10  20  0  *

[PIPES]
P1  J1  J2  500  300  130  0  Open
P2  J2  T   200  300  130  0  Open

[PUMPS]
PU  R  J1  HEAD C1

[CURVES]
C1  200  60

[PATTERNS]
d  1.0  1.5  0.5  1.0

[CONTROLS]
LINK PU CLOSED IF NODE T ABOVE 8
LINK PU OPEN IF NODE T BELOW 3

[COORDINATES]
R   0    0
J1  10   0
J2  20   0
T   30   0

[OPTIONS]
Units     CMH
Headloss  H-W

[TIMES]
Duration           4:00
Hydraulic Timestep 1:00
Pattern Timestep   1:00

[END]
`;

describe.skipIf(
  !existsSync(asset) && !process.env.TELLEGEN_WATER_ASSET_REQUIRED,
)("water reactor", () => {
  const water = async () =>
    instantiateWater(await WebAssembly.compile(readFileSync(asset)));

  it("retries stale reactors at the same URL and runs the replacement in the worker", async () => {
    const bytes = readFileSync(asset);
    const stale = Buffer.from(bytes);
    const index = stale.indexOf("tellegen_water_abi_version");
    expect(index).toBeGreaterThan(0);
    // A valid module without the expected ABI export.
    stale.write("tellegen_water_old_version", index);
    const fetchAsset = vi
      .fn()
      .mockResolvedValueOnce(new Response(null, { status: 404 }))
      .mockResolvedValueOnce(new Response("invalid"))
      .mockResolvedValueOnce(new Response(new Uint8Array(stale)))
      .mockImplementation(() =>
        Promise.resolve(
          new Response(new Uint8Array(bytes), {
            headers: { "content-type": "application/wasm" },
          }),
        ),
      );
    const replies: WaterWorkerResponse[] = [];
    vi.stubGlobal("fetch", fetchAsset);
    vi.stubGlobal("postMessage", (r: WaterWorkerResponse) => replies.push(r));
    vi.stubGlobal("onmessage", null);
    try {
      await import("../src/water-worker.js");
      const scope = globalThis as unknown as {
        onmessage(event: { data: WaterWorkerRequest }): Promise<void>;
      };
      const wasmUrl = "https://example.invalid/water.wasm";
      const probe = async (url = wasmUrl) => {
        await scope.onmessage({ data: { type: "probe", wasmUrl: url } });
        return replies.pop();
      };
      expect(await probe()).toMatchObject({
        type: "error",
        message: expect.stringContaining("404"),
      });
      expect(await probe()).toMatchObject({ type: "error" });
      expect(await probe()).toMatchObject({
        type: "error",
        message: expect.stringContaining("abi_version"),
      });
      expect(await probe()).toEqual({ type: "ready" });
      await scope.onmessage({
        data: {
          type: "call",
          wasmUrl,
          op: "simulate",
          args: { text: NETWORK },
        },
      });
      expect(replies.at(-1)).toMatchObject({ type: "result" });
      expect(
        replies.filter(
          (r) => r.type === "progress" && r.report.startsWith('{"Instant"'),
        ).length,
      ).toBeGreaterThan(1);
      expect(fetchAsset).toHaveBeenCalledTimes(4);
      expect(await probe(wasmUrl + "?next")).toEqual({ type: "ready" });
      expect(await probe()).toEqual({ type: "ready" });
      expect(fetchAsset).toHaveBeenCalledTimes(6);
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it("allows an older reactor to handle only original calls", async () => {
    const bytes = Buffer.from(readFileSync(asset));
    const exportName = "tellegen_water_control_version";
    const index = bytes.indexOf(exportName);
    expect(index).toBeGreaterThan(0);
    bytes.write("tellegen_water_unknown_version", index);
    const old = await instantiateWater(await WebAssembly.compile(bytes));
    expect(old.controlVersion).toBe(0);
    expect(old.call("simulate", { text: NETWORK })).toMatchObject({
      stopped: false,
    });
    expect(() => old.call("simulate", { text: NETWORK, control: {} })).toThrow(
      /control version/,
    );
  });

  it("checks the opt-in outcome, POUNCE diagnostics and a deadline against the reactor", async () => {
    const w = await water();
    expect(w.controlVersion).toBe(1);
    for (const op of ["simulate", "energy", "schedule"]) {
      const energy = { speeds: [{ pump: "PU", min: 0.5, max: 1.5 }] };
      const args = {
        text: NETWORK,
        ...(op === "simulate"
          ? { options: { method: "Nc" } }
          : { problem: op === "energy" ? energy : { energy } }),
      };
      const reports: string[] = [];
      const limited = w.call(
        op,
        { ...args, control: { max_iterations: 1, checkpoint_interval_s: 0 } },
        (json) => {
          reports.push(JSON.parse(json).event);
        },
      );
      expect(limited).toMatchObject({
        kind: "stopped",
        stopped: {
          reason: "iteration_limit",
          iterations: 1,
          feasible: null,
          response: null,
          max_violation: expect.any(Number),
        },
        partial: null,
      });
      expect(reports).toEqual(
        expect.arrayContaining(["phase", "iteration", "checkpoint"]),
      );
      const requested = w.call(
        op,
        { ...args, control: {} },
        (json) => JSON.parse(json).event !== "checkpoint",
      );
      expect(requested).toMatchObject({
        kind: "stopped",
        stopped: { reason: "requested" },
        partial: null,
      });
      const timed = w.call(op, { ...args, control: { time_limit_s: 1e-9 } });
      expect(timed).toMatchObject({
        kind: "stopped",
        stopped: { reason: "time_limit" },
        partial: null,
      });
    }
    const complete = w.call("simulate", { text: NETWORK, control: {} });
    expect(complete).toMatchObject({
      kind: "solved",
      result: { stopped: false },
    });
  });

  it("refuses empty networks and non-finite optional limits before a solve", async () => {
    const w = await water();
    for (const op of ["parse", "simulate", "energy", "energy_bound"]) {
      expect(() => w.call(op, { text: "[END]" })).toThrow(/no nodes/);
    }
    expect(() =>
      w.call("simulate", { text: NETWORK, options: { max_steps: NaN } }),
    ).toThrow(/finite numbers/);
    expect(() =>
      w.call("schedule", { text: NETWORK, problem: { periods: Infinity } }),
    ).toThrow(/finite numbers/);
  });

  it("parses, simulates with progress, and schedules", async () => {
    const w = await water();
    const parsed = w.call("parse", { text: NETWORK }) as WaterCase;
    expect(parsed.nodes.map((n) => n.id)).toEqual(["J1", "J2", "R", "T"]);
    expect(parsed.pumps).toEqual(["PU"]);
    expect(parsed.controls).toBe(2);
    expect(parsed.nodes.every((n) => n.x !== null)).toBe(true);

    const instants: string[] = [];
    const sim = w.call("simulate", { text: NETWORK }, (r) => {
      if (r.startsWith('{"Instant"')) instants.push(r);
    }) as WaterSimulation;
    expect(sim.steps.at(-1)?.time).toBe(14_400);
    expect(instants).toHaveLength(sim.steps.length);

    const phases: string[] = [];
    const sol = w.call(
      "schedule",
      {
        text: NETWORK,
        problem: { energy: { speeds: [{ pump: "PU", min: 0.5, max: 1.5 }] } },
      },
      (r) => {
        if (r.startsWith('{"Phase"')) phases.push(r);
      },
    ) as PumpScheduleSolution;
    expect(sol.periods).toHaveLength(4);
    expect(sol.max_tank_residual).toBeLessThan(1e-6);
    expect(phases.some((p) => p.includes("POUNCE MPCC"))).toBe(true);
  });

  it("prices pump work with file efficiencies and rejects peak charges", async () => {
    const w = await water();
    const text = `[JUNCTIONS]
J 0 10
[RESERVOIRS]
R 100
[PUMPS]
P R J HEAD C
[CURVES]
C 0 40
C 10 30
C 20 0
[ENERGY]
GLOBAL EFFIC 50
GLOBAL PRICE 0.20
[OPTIONS]
UNITS LPS
[TIMES]
DURATION 1:23
[END]`;
    const problem = { energy: { efficiency: "Network" }, prices: "Network" };
    const schedule = w.call("schedule", {
      text,
      problem,
    }) as PumpScheduleSolution;
    const kwh = (1000 * 9.80665 * 0.01 * 30 * 4980) / (0.5 * 3.6e6);
    expect(schedule.energy_kwh).toBeCloseTo(kwh, 6);
    expect(schedule.cost).toBeCloseTo(kwh * 0.2, 6);
    const peak = text.replace("[ENERGY]", "[ENERGY]\nDEMAND CHARGE 7");
    for (const op of ["schedule", "schedule_bound"]) {
      expect(() => w.call(op, { text: peak, problem })).toThrow(
        /DEMAND CHARGE/,
      );
    }
  });

  it("returns the exact final period through the reactor", async () => {
    const w = await water();
    const sol = w.call("schedule", {
      text: NETWORK.replace("4:00", "1:23"),
      problem: { energy: { speeds: [{ pump: "PU", min: 0.5, max: 1.5 }] } },
    }) as PumpScheduleSolution;
    expect(sol.duration).toBe(4980);
    expect(sol.periods.map((p) => [p.time, p.duration])).toEqual([
      [0, 3600],
      [3600, 1380],
    ]);
  });

  it("includes isolated nodes in the instant report and final state", async () => {
    const w = await water();
    const text =
      "[JUNCTIONS]\nJ 10 2\nK 10 1\n[RESERVOIRS]\nR 100\n[PIPES]\nP R J 300 200 100 0 Closed\nQ R K 300 200 100 0 Open\n[OPTIONS]\nUNITS LPS\n[END]";
    const reports: string[] = [];
    const sim = w.call("simulate", { text }, (r) => {
      if (r.startsWith('{"Instant"')) reports.push(r);
    }) as WaterSimulation;
    const expected = [sim.nodes.indexOf("J")];
    expect(sim.steps[0]?.undefined_heads).toEqual(expected);
    expect(JSON.parse(reports[0]!).Instant.step.undefined_heads).toEqual(
      expected,
    );
  });

  it("stops when the listener says so, and reports errors", async () => {
    const w = await water();
    expect(() =>
      w.call(
        "schedule",
        {
          text: NETWORK,
          problem: { energy: { speeds: [{ pump: "PU", min: 0.5, max: 1.5 }] } },
        },
        () => false,
      ),
    ).toThrow(/stopped on request/);
    expect(() => w.call("melt", { text: NETWORK })).toThrow(
      /unknown water operation/,
    );
  });
});
