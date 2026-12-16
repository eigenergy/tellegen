import { readFileSync } from "node:fs";
import { beforeAll, expect, it, vi } from "vitest";
import { validateApiResult } from "../src/result-validation.js";
import {
  createDistributionSession,
  createMcPfSession,
  type BrowserDistributionSession,
  type DistributionRequest,
  SynthEngineError,
} from "../src/index.js";
import { emptyHandles, runRequest } from "../src/protocol.js";
import * as wasm from "../src/wasm-pkg/tellegen.js";

beforeAll(() =>
  wasm.initSync({
    module: readFileSync(
      new URL("../src/wasm-pkg/tellegen_bg.wasm", import.meta.url),
    ),
  }),
);

const streets = readFileSync(
  new URL(
    "../../../crates/tellegen-synth/src/distribution/circuit/synthetic-streets.json",
    import.meta.url,
  ),
  "utf8",
);
const weak = readFileSync(
  new URL(
    "../../../crates/tellegen-synth/src/distribution/design/weak-street.json",
    import.meta.url,
  ),
  "utf8",
);
const request: DistributionRequest = {
  region: {
    geometry: {
      type: "Polygon",
      coordinates: [
        [
          [-0.1, -0.1],
          [0.1, -0.1],
          [0.1, 0.1],
          [-0.1, 0.1],
          [-0.1, -0.1],
        ],
      ],
    },
  },
  seed: 73,
};

async function finish(s: BrowserDistributionSession) {
  const steps = [s.progress.stage];
  while (!s.done) {
    steps.push((await s.advance()).stage);
    expect(steps.length).toBeLessThan(25);
  }
  return steps;
}

it("steps through three feeders and opens a retained input after freeing the design", async () => {
  const s = await createDistributionSession(
    { ...request, settings: { feeder_kw: 100 } },
    { osm: streets },
  );
  await expect(s.report()).rejects.toThrow("incomplete");
  await expect(s.feeder(0)).rejects.toThrow("incomplete");
  expect(await finish(s)).toEqual([
    "inputs",
    "territories",
    "route",
    "route",
    "route",
    "peak",
    "light",
    "peak",
    "light",
    "peak",
    "light",
    "done",
  ]);
  const r = await s.report();
  await expect(validateApiResult("dispatch_report", r)).rejects.toThrow(
    "Invalid engine dispatch_report result",
  );
  expect(r.passed).toBe(true);
  expect(r.feeders.map((f) => f.checks.length)).toEqual([2, 2, 2]);
  await expect(s.feeder(2 ** 32)).rejects.toThrow("index");
  await expect(s.feeder(3)).rejects.toBeInstanceOf(SynthEngineError);
  await expect(s.feeder(0, { hour: 24 })).rejects.toBeInstanceOf(
    SynthEngineError,
  );
  const kept = await s.feeder(0);
  const text = vi.spyOn(kept, "moduleJson");
  s.free();
  s.free();
  await expect(s.report()).rejects.toThrow("freed");
  const pf = await createMcPfSession(kept);
  try {
    expect(pf.initialSummary.converged).toBe(true);
    expect(text).not.toHaveBeenCalled();
    expect(await kept.moduleJson()).toContain("MulticonductorNetwork");
  } finally {
    pf.free();
    kept.free();
  }
});

it("replays an independently corrected weak service and keeps its hourly load profile", async () => {
  const s = await createDistributionSession(request, { osm: JSON.parse(weak) });
  expect(await finish(s)).toEqual([
    "inputs",
    "territories",
    "route",
    "peak",
    "peak",
    "light",
    "done",
  ]);
  const [f] = (await s.report()).feeders;
  expect(f.corrections).toEqual([
    {
      after_check: 0,
      bus: "meter_0",
      reason: "low_voltage",
      lines: 2,
      transformer: "xf_0",
    },
  ]);
  expect(f.checks[0].min_service.pu).toBeCloseTo(0.9238035, 6);
  expect(f.checks[1].min_service.pu).toBeCloseTo(0.9621402, 6);
  const peak = await s.feeder(0);
  const hour = await s.feeder(0, { hour: 0 });
  const idle = await s.feeder(0, { fraction: 0 });
  s.free();
  for (const [input, k] of [
    [peak, 1],
    [hour, 0.302077],
    [idle, 0],
  ] as const) {
    const pf = await createMcPfSession(input);
    const result = await pf.result();
    const drawn = result.element_ports
      .filter((p) => p.kind === "load")
      .reduce((a, p) => a + p.power_into_element.re, 0);
    expect(drawn / 1000).toBeCloseTo(f.peak_kw * k, 4);
    pf.free();
    input.free();
  }
});

it("aborts one generation between steps while another stays live", async () => {
  const stop = new AbortController();
  const a = await createDistributionSession(request, {
    osm: streets,
    signal: stop.signal,
  });
  const b = await createDistributionSession(request, { osm: streets });
  const current = a.advance();
  await expect(a.advance()).rejects.toThrow("busy");
  await current;
  stop.abort(new Error("closed generation"));
  await expect(a.advance()).rejects.toThrow("closed generation");
  await finish(b);
  expect((await b.report()).passed).toBe(true);
  b.free();
});

it("rejects invalid and oversized inputs before planning", async () => {
  await expect(
    createDistributionSession({ ...request, seed: 2 ** 53 }, { osm: streets }),
  ).rejects.toThrow("seed");
  await expect(
    createDistributionSession(request, {
      osm: "é".repeat(4 * 1024 * 1024 + 1),
    }),
  ).rejects.toThrow("8 MiB");
  await expect(
    createDistributionSession(request, { osm: streets, upstream: "{}" }),
  ).rejects.toBeInstanceOf(SynthEngineError);
  const s = await createDistributionSession(request, { osm: "{}" });
  await expect(s.advance()).rejects.toBeInstanceOf(SynthEngineError);
  expect(s.progress.stage).toBe("failed");
  await expect(s.advance()).rejects.toThrow("freed");
});

it("keeps ownership separate in the worker handle table", async () => {
  const h = emptyHandles();
  await runRequest(wasm, h, {
    op: "distribution_session_new",
    session: 4,
    request: JSON.stringify(request),
    osm: streets,
  });
  for (let i = 0; i < 5; i++)
    await runRequest(wasm, h, {
      op: "distribution_session_advance",
      session: 4,
    });
  await runRequest(wasm, h, {
    op: "distribution_session_feeder",
    session: 4,
    input: 5,
    feeder: 0,
    demand: '{"fraction":1}',
  });
  await runRequest(wasm, h, { op: "distribution_session_free", session: 4 });
  expect(h.distributionSessions.size).toBe(0);
  expect(h.mcInputs.size).toBe(1);
  await runRequest(wasm, h, { op: "mc_input_free", input: 5 });
  expect(h.mcInputs.size).toBe(0);
});
