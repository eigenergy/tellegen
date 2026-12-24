import { readFileSync } from "node:fs";
import { beforeAll, expect, it, vi } from "vitest";
import {
  BrowserBalancedInput,
  createBrowserWasmTransport,
  createStudy,
  ingestCase,
  ingestCaseRetained,
} from "../src/index.js";
import * as wasm from "../src/wasm-pkg/tellegen.js";

beforeAll(() =>
  wasm.initSync({
    module: readFileSync(
      new URL("../src/wasm-pkg/tellegen_bg.wasm", import.meta.url),
    ),
  }),
);

const CASE3 = new TextEncoder().encode(`\
function mpc = case3retained
mpc.version = '2';
mpc.baseMVA = 100;
mpc.bus = [
 1 3 0 0 0 0 1 1 0 230 1 1.1 0.9;
 2 1 60 20 0 0 1 1 0 230 1 1.1 0.9;
 3 1 40 10 0 0 1 1 0 230 1 1.1 0.9;
];
mpc.gen = [
 1 100 0 300 -300 1 100 1 250 0 0 0 0 0 0 0 0 0 0 0 0;
];
mpc.branch = [
 1 2 0.01 0.1 0 250 0 0 0 0 1 -360 360;
 2 3 0.01 0.1 0 250 0 0 0 0 1 -360 360;
];
mpc.gencost = [
 2 0 0 3 0.1 20 0;
];
`);

it("retains balanced modules across geo updates and Study creation through createBrowserWasmTransport", async () => {
  const transport = createBrowserWasmTransport();
  expect(transport.ingestCaseRetained).toBeTypeOf("function");

  const retained = await transport.ingestCaseRetained!(CASE3, ".m");
  expect(retained.input_retained).toBe(true);
  expect(retained.module_json).toBeUndefined();
  expect(retained.input).toBeInstanceOf(BrowserBalancedInput);

  const serializeSpy = vi.spyOn(retained.input, "moduleJson");
  const stamped = await transport.applyLayout(
    retained.input,
    { 1: [-83.74, 42.28], 2: [-83.7, 42.3], 3: [-83.66, 42.32] },
    "manual",
  );
  expect(stamped.input_retained).toBe(true);
  expect(stamped.module_json).toBeUndefined();
  expect(stamped.view?.buses).toHaveLength(3);

  const geo = await transport.extractGeo(stamped.input);
  const applied = await transport.applyGeo(retained.input, geo);
  expect(applied.report.matched_buses).toBe(3);
  expect(applied.module_json).toBeUndefined();

  const appliedSpy = vi.spyOn(applied.input, "moduleJson");
  const study = await transport.createStudy(applied.input, "dcopf");
  const settingsStudy = await createStudy(applied.input, "dcopf", {
    settings: { calculation: "dcopf", overrides: {} },
  });
  try {
    const sol = await study.currentSolution();
    expect(sol.status).toBe("optimal");
    expect(sol.formulation).toBe("dcopf");
    const settingsSol = await settingsStudy.currentSolution();
    expect(settingsSol.status).toBe("optimal");
    expect(serializeSpy).not.toHaveBeenCalled();
    expect(appliedSpy).not.toHaveBeenCalled();
  } finally {
    study.free();
    settingsStudy.free();
  }

  const ir = await applied.input.moduleJson();
  expect(ir).toContain('"schema"');

  applied.input.free();
  stamped.input.free();
  retained.input.free();
});

it("matches no-options saveModule() between retained and JSON studies", async () => {
  const jsonCase = await ingestCase(CASE3, ".m");
  const retained = await ingestCaseRetained(CASE3, ".m");
  const jsonStudy = await createStudy(jsonCase.module_json, "dcopf");
  const retainedStudy = await createStudy(retained.input, "dcopf");
  try {
    const savedFromJson = JSON.parse(await jsonStudy.saveModule());
    const savedFromRetained = JSON.parse(await retainedStudy.saveModule());
    expect(savedFromJson.extensions?.["tellegen.calculation_settings"]).toBeUndefined();
    expect(savedFromRetained.extensions?.["tellegen.calculation_settings"]).toBeUndefined();
    expect(savedFromRetained.value).toEqual(savedFromJson.value);
  } finally {
    jsonStudy.free();
    retainedStudy.free();
    retained.input.free();
  }
});
