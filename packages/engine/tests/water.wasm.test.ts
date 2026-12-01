/** The water reactor itself (`npm run wasm:water`), run on the calling thread
 * through the same instantiation the water worker uses. Skipped when the
 * asset is not built, unless `TELLEGEN_WATER_ASSET_REQUIRED` is set (the JS
 * gate, which builds it): then a missing asset fails. */
import { existsSync, readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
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
