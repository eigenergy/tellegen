import { readFileSync } from "node:fs";
import { afterAll, beforeAll, describe, expect, it, vi } from "vitest";
import {
  InitHydOption,
  LinkProperty,
  NodeProperty,
  Project,
  Workspace,
} from "epanet-js";
import * as wasm from "../src/wasm-pkg/tellegen.js";
import {
  createPowerWaterStudy,
  type PowerWaterResult,
} from "../src/power-water.js";

// Node has no browser URL loader. Keep the real engine, protocol, study and both WASM solvers.
vi.mock("../src/module.js", async () => ({
  engineModule: async () => import("../src/wasm-pkg/tellegen.js"),
}));
const assets = new URL(
  "../../../apps/web/static/examples/power-water/",
  import.meta.url,
);
const grid = readFileSync(new URL("./fixtures/texas2000.m", import.meta.url));
const waterInp = readFileSync(new URL("municipal.inp", assets), "utf8");
const sites = [
  { id: "austin", bus: 6098, junction: "3" },
  { id: "round-rock", bus: 6353, junction: "6" },
];
const pumpBuses: Record<string, number> = { "1": 6061, "2": 6123, "5": 6132 };
const siting = (siteId: string, itMw: number, wet = true) => ({
  siteId,
  itMw,
  pue: wet ? 1.25 : 1.4,
  wueLitersPerKwh: wet ? 1.2 : 0,
});

describe("Texas power-water benchmark", () => {
  let session: Awaited<ReturnType<typeof createPowerWaterStudy>>;
  let stressed: PowerWaterResult;
  beforeAll(async () => {
    wasm.initSync({
      module: readFileSync(
        new URL("../src/wasm-pkg/tellegen_bg.wasm", import.meta.url),
      ),
    });
    session = await createPowerWaterStudy({ grid, waterInp, sites, pumpBuses });
    stressed = await session.run(siting("round-rock", 320));
  }, 30_000);
  afterAll(() => session?.free());

  it("balances every hydraulic hour including net reservoir supply and tank storage", () => {
    for (const series of ["baseline", "scenario"] as const) {
      let previous = 25;
      for (const hour of stressed.hours) {
        const h = hour[series];
        expect(h.tankStartM).toBeCloseTo(previous, 9);
        previous = h.tankEndM;
        const delivered = h.deliveredCoolingM3 + h.municipalDeliveredM3;
        // The input has a cylindrical tank of diameter 25 m.
        expect(h.storageChangeM3).toBeCloseTo(
          (h.tankEndM - h.tankStartM) * Math.PI * 12.5 ** 2,
          2,
        );
        expect(
          Math.abs(h.reservoirSupplyM3 - h.storageChangeM3 - delivered),
        ).toBeLessThan(0.005);
      }
    }
    expect(stressed.hours.some((h) => h.conditional)).toBe(true);
    expect(
      Math.min(...stressed.hours.map((h) => h.scenario.minimumPressureM["6"])),
    ).toBeCloseTo(14.46, 1);
    const unmet = stressed.hours.reduce(
      (sum, h) => sum + 384 - h.scenario.deliveredCoolingM3,
      0,
    );
    expect(unmet).toBeCloseTo(255.84, 1);
    expect(
      stressed.hours.every((h) => h.scenario.requestedCoolingM3 === 384),
    ).toBe(true);
    expect(
      stressed.hours.some(
        (h) =>
          h.scenario.municipalRequestedM3 - h.scenario.municipalDeliveredM3 > 1,
      ),
    ).toBe(true);
  });

  it("matches independently integrated hydraulic power including off-hour pump switching", async () => {
    const w = new Workspace();
    await w.loadModule();
    w.writeFile("test.inp", waterInp);
    const p = new Project(w);
    p.open("test.inp", "report", "output");
    const expectedKwh = Array.from({ length: 24 }, () => [0, 0, 0]);
    const pumpIds = ["1", "2", "5"];
    let offClock = false;
    try {
      p.openH();
      p.initH(InitHydOption.InitFlow);
      for (;;) {
        const t = p.runH();
        if (t === 86400) break;
        if (t % 1800 !== 0) offClock = true;
        const kw = pumpIds.map((id) => {
          const link = p.getLinkIndex(id);
          const { node1, node2 } = p.getLinkNodes(link);
          const head =
            p.getNodeValue(node2, NodeProperty.Head) -
            p.getNodeValue(node1, NodeProperty.Head);
          const flow = p.getLinkValue(link, LinkProperty.Flow);
          return Math.max(0, (9.80665 * flow * head) / (1000 * 0.8075));
        });
        const dt = p.nextH();
        kw.forEach((power, i) => {
          expectedKwh[Math.floor(t / 3600)][i] += (power * dt) / 3600;
        });
      }
      p.closeH();
    } finally {
      p.close();
    }
    expect(offClock).toBe(true);
    for (const [hour, energies] of expectedKwh.entries()) {
      energies.forEach((reference, i) => {
        const reported = stressed.hours[hour].baseline.pumpKwh[pumpIds[i]];
        // EPANET uses its own US customary hydraulic horsepower conversion.
        expect(Math.abs(reported - reference)).toBeLessThan(
          Math.max(0.01, reference * 0.005),
        );
      });
    }
  });

  it("reproduces the coupled nodal price with an independent exact OPF and preserves full IT demand", () => {
    const ir = JSON.parse(wasm.ingest_case(grid, "matpower")).module_json;
    const ref = new wasm.Study(ir, "dcopf");
    try {
      for (const h of [
        stressed.hours[0],
        stressed.hours[12],
        stressed.hours[23],
      ]) {
        const edits = [{ kind: "add_load", bus: 6353, p_mw: 400 }];
        for (const [id, bus] of Object.entries(pumpBuses)) {
          const p_mw = (h.scenario.pumpKwh[id] - h.baseline.pumpKwh[id]) / 1000;
          if (p_mw !== 0) edits.push({ kind: "add_load", bus, p_mw });
        }
        const refPrice = (e: typeof edits) =>
          JSON.parse(
            ref.replace_edits(JSON.stringify(e), "[]"),
          ).solution.lmp.find((r: { bus: number }) => r.bus === 6353).value;
        expect(h.lmp).toBeCloseTo(refPrice(edits), 4);
        expect(h.baselineLmp).toBeCloseTo(refPrice([]), 4);
      }
    } finally {
      ref.free();
    }
  });

  it("resets tank state and electrical edits across dry, zero and wet placements", async () => {
    const dry = await session.run(siting("round-rock", 320, false));
    expect(dry.facilityMw).toBe(448);
    expect(dry.hours.every((h) => h.lmp === null)).toBe(true);
    for (const h of dry.hours) {
      expect(h.scenario).toEqual(h.baseline);
      expect(h.conditional).toBe(false);
    }
    const zero = await session.run(siting("austin", 0));
    for (const h of zero.hours) {
      expect(h.lmp).toBe(h.baselineLmp);
      expect(h.scenario).toEqual(h.baseline);
    }
    const wet = await session.run(siting("austin", 50));
    expect(wet.facilityMw).toBe(62.5);
    expect(wet.coolingRequestM3h).toBe(60);
    for (const h of wet.hours) {
      expect(h.scenario.deliveredCoolingM3).toBeCloseTo(60, 4);
      expect(h.scenario.municipalRequestedM3).toBeCloseTo(
        h.baseline.municipalRequestedM3,
        6,
      );
      expect(h.conditional).toBe(false);
    }
  }, 30_000);

  it("replaces hourly bus loads in both OPFs and publishes price vectors keyed by external bus IDs", async () => {
    const ir = JSON.parse(wasm.ingest_case(grid, "matpower"));
    const bus = 6098;
    const base = JSON.parse(ir.module_json)
      .value.data.loads.filter(
        (load: { bus: number; in_service: boolean }) =>
          load.bus === bus && load.in_service,
      )
      .reduce((sum: number, load: { p: number }) => sum + load.p, 0);
    const profile = Array.from({ length: 24 }, (_, hour) => [base + hour]);
    const day = await createPowerWaterStudy({
      grid: { moduleJson: ir.module_json, snapshotDemandMw: ir.load_mw },
      background: { busIds: [bus], snapshotMw: [base], mw: profile },
      waterInp,
      sites,
      pumpBuses,
    });
    const reference = new wasm.Study(ir.module_json, "dcopf");
    try {
      let count = 0;
      const wet = await day.run(siting("austin", 50), {
        onHour(row, ids) {
          expect(row.hour).toBe(count++);
          expect(row.baselinePrices[ids.indexOf(bus)]).toBe(row.baselineLmp);
        },
      });
      expect(count).toBe(24);
      const index = wet.busIds.indexOf(6353);
      for (const hour of [0, 15, 23]) {
        const h = wet.hours[hour];
        expect(h.backgroundDemandMw).toBeCloseTo(ir.load_mw + hour, 4);
        const deltas = new Map<number, number>([[bus, hour]]);
        const otherBusPrice = () => {
          const edits = [...deltas].map(([bus, p_mw]) => ({
            kind: "add_load",
            bus,
            p_mw,
          }));
          return JSON.parse(
            reference.replace_edits(JSON.stringify(edits), "[]"),
          ).solution.lmp.find((r: { bus: number }) => r.bus === 6353).value;
        };
        expect(h.baselinePrices[index]).toBeCloseTo(otherBusPrice(), 5);
        deltas.set(bus, hour + 62.5);
        for (const [pump, pumpBus] of Object.entries(pumpBuses)) {
          deltas.set(
            pumpBus,
            (h.scenario.pumpKwh[pump] - h.baseline.pumpKwh[pump]) / 1000,
          );
        }
        expect(h.prices?.[index]).toBeCloseTo(otherBusPrice(), 5);
      }
    } finally {
      day.free();
      reference.free();
    }
  }, 60_000);

  it("rejects invalid assumptions and can run again after cancellation", async () => {
    await expect(session.run(siting("unknown", 50))).rejects.toThrow("site");
    await expect(session.run(siting("austin", -1))).rejects.toThrow(
      "nonnegative",
    );
    const controller = new AbortController();
    await expect(
      session.run(siting("austin", 0), {
        signal: controller.signal,
        onProgress: () => controller.abort(),
      }),
    ).rejects.toThrow();
    expect((await session.run(siting("austin", 0))).hours).toHaveLength(24);
  });
});
