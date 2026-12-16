import { readFileSync } from "node:fs";
import { beforeAll, expect, it } from "vitest";
import {
  createStudy,
  ingestCase,
  solveModule,
  solveResponseToSolution,
  validateApiResult,
  type DemandDeltas,
} from "../src/index.js";
import { initSync } from "../src/wasm-pkg/tellegen.js";

// Two generators at each regulated bus, with an offline source row between them.
// The 50 MVA base differs from both the scheduled MW and the MVAr limits.
async function network(demandMvar: number) {
  const source = `function mpc = dispatch
mpc.version = '2';
mpc.baseMVA = 50;
mpc.bus = [
 11  3 8  2  0 0 1 1 0 230 1 1.1 0.9;
 22  1 90 ${demandMvar} 0 0 1 1 0 230 1 1.1 0.9;
 303 2 0  0  0 0 1 1 0 230 1 1.1 0.9;
];
mpc.gen = [
 11  0  0 300 -300 1 50 1 250 0;
 303 9  0 999 -999 1 50 0  50 0;
 303 40 0   5  -10 1 50 1  50 0;
 11  7  0   3    3 1 50 1  50 0;
 303 20 0  12  -18 1 50 1  50 0;
];
mpc.branch = [
 11 22  0.005 0.05 0 250 250 250 0 0 1 -360 360;
 11 303 0.005 0.05 0 250 250 250 0 0 1 -360 360;
 22 303 0.005 0.05 0 250 250 250 0 0 1 -360 360;
];`;
  const result = await ingestCase(new TextEncoder().encode(source), "matpower");
  return result.module_json;
}

let input: string;
beforeAll(async () => {
  initSync({
    module: readFileSync(
      new URL("../src/wasm-pkg/tellegen_bg.wasm", import.meta.url),
    ),
  });
  input = await network(30);
});

const request = { formulation: "acpf", report_q_limits: true } as const;

it("preserves source identities and shares reactive generation in MVAr", async () => {
  const base = await solveModule(input, request);
  expect(base.q_limits).toEqual([]);
  expect(solveResponseToSolution(base).q_limits).toEqual([]);
  expect(base.dispatch?.map(({ gen, bus }) => [gen, bus])).toEqual([
    [1, 11],
    [3, 303],
    [4, 11],
    [5, 303],
  ]);
  const [slack, a, fixed, b] = base.dispatch!;
  const slackBus = base.injections!.find((row) => row.bus === 11)!;
  const pv = base.injections!.find((row) => row.bus === 303)!;
  expect(fixed.pg).toBeCloseTo(7, 6);
  expect(fixed.qg).toBeCloseTo(3, 6);
  expect(slack.pg + fixed.pg).toBeCloseTo(slackBus.p + 8, 6);
  expect(slack.qg! + fixed.qg!).toBeCloseTo(slackBus.q + 2, 6);
  expect(a.pg).toBeCloseTo(40, 6);
  expect(b.pg).toBeCloseTo(20, 6);
  expect(a.qg! + b.qg!).toBeCloseTo(pv.q, 6);
  expect((a.qg! + 10) / 15).toBeCloseTo((b.qg! + 18) / 30, 6);
});

it("reports only final, enforced PV switches on request", async () => {
  const edits = { deltas: { 22: 100 } };
  const limited = await solveModule(input, { ...request, edits });
  const voltage = limited.vm!.find((row) => row.bus === 303)!.value;
  expect(voltage).toBeLessThan(1);
  expect(limited.q_limits).toEqual([
    { bus: 303, side: "upper", qg_mvar: 17, vm_set_pu: 1, vm_pu: voltage },
  ]);
  expect(solveResponseToSolution(limited).q_limits).toEqual(limited.q_limits);
  expect(limited.dispatch![1].qg).toBeCloseTo(5, 6);
  expect(limited.dispatch![3].qg).toBeCloseTo(12, 6);
  const plain = await solveModule(input, { formulation: "acpf", edits });
  expect(plain).not.toHaveProperty("q_limits");
  expect(plain.dispatch).toEqual(limited.dispatch);
  const free = await solveModule(input, {
    ...request,
    edits,
    ac_options: { enforce_q_limits: false },
  });
  expect(free.q_limits).toEqual([]);
  expect(free.dispatch![1].qg).toBeGreaterThan(5);
  expect(free.dispatch![3].qg).toBeGreaterThan(12);
  await expect(
    validateApiResult("solve", {
      ...limited,
      q_limits: [{ ...limited.q_limits![0], side: "invalid" }],
    }),
  ).rejects.toThrow("/q_limits/0/side");
  await expect(
    solveModule(input, { ...request, formulation: "dcopf" }),
  ).rejects.toThrow("report_q_limits applies only to acpf");
});

it("preserves the sign of reactive absorption at a lower limit", async () => {
  const solved = await solveModule(await network(-95), request);
  expect(solved.q_limits).toMatchObject([{ bus: 303, side: "lower" }]);
  const limit = solved.q_limits![0];
  expect(limit.qg_mvar).toBeCloseTo(-28, 6);
  expect(limit.vm_pu).toBeGreaterThan(limit.vm_set_pu);
  expect(solved.dispatch![1].qg).toBeCloseTo(-10, 6);
  expect(solved.dispatch![3].qg).toBeCloseTo(-18, 6);
});

it("updates retained dispatch when edits bind and release reactive limits", async () => {
  const study = await createStudy(input, "acpf");
  try {
    for (const mw of [0, 100, -45, 100, 0]) {
      const deltas: DemandDeltas = mw ? { 22: mw } : {};
      const exact = await solveModule(input, { ...request, edits: { deltas } });
      expect(exact.q_limits).toHaveLength(mw === 100 ? 1 : 0);
      const { solution } = await study.commit("test", deltas, {}, null);
      expect((await study.currentSolution()).dispatch).toEqual(
        solution.dispatch,
      );
      const view = await study.currentView();
      expect(solution).not.toHaveProperty("q_limits");
      expect(view).not.toHaveProperty("q_limits");
      expect(await study.acPfQLimits()).toEqual(exact.q_limits);
      expect(solution.dispatch).toHaveLength(exact.dispatch!.length);
      for (const [index, { gen, bus, pg, qg }] of exact.dispatch!.entries()) {
        const row = solution.dispatch[index];
        expect(row).toMatchObject({ gen, bus });
        expect(row.mw).toBeCloseTo(pg, 5);
        expect(row.mvar).toBeCloseTo(qg!, 5);
        expect(view.dispatch![index]).toEqual({
          gen,
          bus,
          pg: row.mw,
          qg: row.mvar,
        });
      }
    }
  } finally {
    study.free();
  }
});

it("reads the last exact limits after a rejected edit, then releases the handle", async () => {
  const study = await createStudy(await network(-95), "acpf");
  try {
    const lower = await study.acPfQLimits();
    expect(lower).toMatchObject([{ bus: 303, side: "lower" }]);
    expect(lower[0].qg_mvar).toBeCloseTo(-28, 10);
    await expect(study.commit("test", { 999: 1 }, {}, null)).rejects.toThrow(
      "unknown demand delta bus 999",
    );
    expect(await study.acPfQLimits()).toEqual(lower);
    await expect(
      validateApiResult("ac_pf_q_limits", [{ ...lower[0], side: "other" }]),
    ).rejects.toThrow("/0/side");
  } finally {
    study.free();
  }
  await expect(study.acPfQLimits()).rejects.toThrow("unknown study handle");
});

it("distinguishes an unenforced violation from an active limit", async () => {
  const study = await createStudy(input, "acpf", {
    settings: { calculation: "acpf", overrides: { enforce_q_limits: false } },
  });
  try {
    const { solution } = await study.commit("test", { 22: 100 }, {}, null);
    expect(solution.dispatch[1].mvar).toBeGreaterThan(5);
    expect(solution.dispatch[3].mvar).toBeGreaterThan(12);
    expect(await study.acPfQLimits()).toEqual([]);
  } finally {
    study.free();
  }
});

it("rejects a request for reactive limits on a DC study", async () => {
  const dc = await createStudy(input, "dcopf");
  try {
    await expect(dc.acPfQLimits()).rejects.toThrow("only to acpf");
  } finally {
    dc.free();
  }
});

it("keeps legacy and DC output distinct from zero reactive generation", () => {
  expect(solveResponseToSolution({}).dispatch).toEqual([]);
  const unit = { gen: 2, bus: 11, pg: 7 };
  const dc = solveResponseToSolution({ dispatch: [unit] });
  expect(dc.dispatch[0]).not.toHaveProperty("mvar");
  expect(dc).not.toHaveProperty("q_limits");
  const ac = solveResponseToSolution({ dispatch: [{ ...unit, qg: 0 }] });
  expect(ac.dispatch[0].mvar).toBe(0);
});
