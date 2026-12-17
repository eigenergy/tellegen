import { readFileSync } from "node:fs";
import { beforeAll, expect, it, vi } from "vitest";
import { directHost } from "../src/host.js";
import { createStudy, ingestCase } from "../src/index.js";
import { initSync, Study } from "../src/wasm-pkg/tellegen.js";

// A triangle with the cheap unit at bus 1, the dear one at bus 2 and the load
// at bus 3. Every limit is slack at the base point.
const source = `function mpc = triangle
mpc.version = '2';
mpc.baseMVA = 100;
mpc.bus = [
 1 3 0   0 0 0 1 1 0 230 1 1.1 0.9;
 2 2 0   0 0 0 1 1 0 230 1 1.1 0.9;
 3 1 100 0 0 0 1 1 0 230 1 1.1 0.9;
];
mpc.gen = [
 1 60 0 100 -100 1 100 1 300 0;
 2 40 0 100 -100 1 100 1 300 0;
];
mpc.branch = [
 1 2 0 0.1 0 200 200 200 0 0 1 -360 360;
 1 3 0 0.1 0 200 200 200 0 0 1 -360 360;
 2 3 0 0.1 0 200 200 200 0 0 1 -360 360;
];
mpc.gencost = [
 2 0 0 3 0.02 10 0;
 2 0 0 3 0.04 12 0;
];`;

let input: string;
beforeAll(async () => {
  initSync({
    module: readFileSync(
      new URL("../src/wasm-pkg/tellegen_bg.wasm", import.meta.url),
    ),
  });
  input = (await ingestCase(new TextEncoder().encode(source), "matpower"))
    .module_json;
});

it("predicts the flows and dispatch of an exact re-solve", async () => {
  const study = await createStudy(input, "dcopf");
  try {
    const base = (await study.commit("test", {}, {}, null)).solution;
    const response = await study.demandResponse({}, {}, 3);
    expect(response.bus).toBe(3);
    expect(response.flows).toHaveLength(3);
    // The marginal units share each added megawatt.
    expect(response.dispatch.reduce((sum, g) => sum + g.value, 0)).toBeCloseTo(
      1,
      6,
    );

    const step = 25;
    const exact = (await study.commit("test", { 3: step }, {}, null)).solution;
    for (const { branch, value } of response.flows) {
      const before = base.flows.find((f) => f.branch === branch)!.mw;
      const after = exact.flows.find((f) => f.branch === branch)!.mw;
      expect(before + step * value).toBeCloseTo(after, 3);
    }
    for (const { gen, value } of response.dispatch) {
      const before = base.dispatch.find((g) => g.gen === gen)!.mw;
      const after = exact.dispatch.find((g) => g.gen === gen)!.mw;
      expect(before + step * value).toBeCloseTo(after, 3);
    }

    // From an edited point the response is the step beyond the committed edits.
    const edited = await study.demandResponse({ 3: step }, {}, 3);
    for (const { branch, value } of edited.flows)
      expect(value).toBeCloseTo(
        response.flows.find((f) => f.branch === branch)!.value,
        4,
      );
  } finally {
    study.free();
  }
});

it("answers nothing for a calculation without the linear response", async () => {
  const study = await createStudy(input, "acpf");
  try {
    expect(await study.demandResponse({}, {}, 3)).toEqual({
      bus: 3,
      flows: [],
      dispatch: [],
    });
  } finally {
    study.free();
  }
});

const linear = source
  .replaceAll("300 0;", "100 0;")
  .replace("0.02 10", "0 10")
  .replace("0.04 12", "0 12");
const piecewise = linear
  .replace("3 1 100", "3 1 50")
  .replace("2 0 0 3 0 10 0;", "1 0 0 3 0 0 50 500 100 1200;");
const unsupported = { bus: 3, flows: [], dispatch: [] };

async function triangle(text: string) {
  const { module_json } = await ingestCase(
    new TextEncoder().encode(text),
    "matpower",
  );
  return createStudy(module_json, "dcopf");
}

it.each([
  ["quadratic costs", source, {}, -50, 250],
  ["binding rating", source, { 2: -160 }, -38, 20],
  ["distinct linear costs and congestion", linear, { 2: -160 }, -40, 10],
  ["binding output limit", linear.replace("1 100 0;", "1 60 0;"), {}, -40, 60],
  [
    "piecewise cost segment",
    piecewise.replace("3 1 50", "3 1 40"),
    {},
    -40,
    10,
  ],
] as const)(
  "matches both directions of an exact change with %s",
  async (_, text, ratings, low, high) => {
    const study = await triangle(text);
    try {
      const { solution: base, sensitivity } = await study.commit(
        "test",
        {},
        ratings,
        { bus: 3 },
      );
      const [prices, response] = await Promise.all([
        study.sensitivity("test", {}, ratings, { bus: 3 }),
        study.demandResponse({}, ratings, 3),
      ]);
      expect(prices).toEqual(sensitivity);
      expect(response.minimumStepMw).toBeGreaterThan(low);
      expect(response.minimumStepMw).toBeCloseTo(low, 1);
      expect(response.maximumStepMw).toBeLessThan(high);
      expect(response.maximumStepMw).toBeCloseTo(high, 1);
      expect(response.dispatch).toHaveLength(base.dispatch.length);
      expect(response.flows).toHaveLength(base.flows.length);
      expect(prices!.values).toHaveLength(base.prices.length);
      for (const step of [-5, 5]) {
        const { solution } = await study.commit(
          "test",
          { 3: step },
          ratings,
          null,
        );
        for (const [i, g] of response.dispatch.entries()) {
          expect(g.gen).toBe(solution.dispatch[i].gen);
          expect(base.dispatch[i].mw + step * g.value).toBeCloseTo(
            solution.dispatch[i].mw,
            3,
          );
        }
        for (const [i, f] of response.flows.entries()) {
          expect(f.branch).toBe(solution.flows[i].branch);
          expect(base.flows[i].mw + step * f.value).toBeCloseTo(
            solution.flows[i].mw,
            3,
          );
        }
        for (const [i, p] of prices!.values.entries()) {
          expect(p.bus).toBe(solution.prices[i].bus);
          expect(base.prices[i].value + step * p.value).toBeCloseTo(
            solution.prices[i].value,
            3,
          );
        }
      }
    } finally {
      study.free();
    }
  },
);

it("checks flow on a binding phase-angle limit even with a small angular residual", async () => {
  // Fixing theta13 fixes F13. With X12 twice X23, holding F13 fixed
  // requires -0.5 MW from unit 1 and +1.5 MW from unit 2 per MW.
  // A regularized column can move the angle by less than 1e-4 radians
  // per unit and still miss this redispatch by several MW.
  const text = source
    .replace("1 2 0 0.1", "1 2 0 0.006")
    .replaceAll("0 0.1 0 200", "0 0.003 0 200")
    .replace(
      "1 3 0 0.003 0 200 200 200 0 0 1 -360 360",
      "1 3 0 0.003 0 200 200 200 0 0 1 -360 0.10025901978096709",
    )
    .replace("0.04 12", "0.04 10");
  const study = await triangle(text);
  try {
    const { solution: base } = await study.commit("test", {}, {}, null);
    const response = await study.demandResponse({}, {}, 3);
    const { solution: next } = await study.commit("test", { 3: 100 }, {}, null);
    expect(next.flows[1].mw).toBeCloseTo(base.flows[1].mw, 2);
    expect(next.dispatch[0].mw - base.dispatch[0].mw).toBeCloseTo(-50, 2);
    await expect(study.commit("test", { 3: 134 }, {}, null)).rejects.toThrow(
      /infeasible/i,
    );
    expect(response).toEqual(unsupported);
  } finally {
    study.free();
  }
});

it.each([
  ["thermal", "0.003", "0.006", "58.32333333333333", "360", "2", "4"],
  ["angle", "0.01", "0.02", "200", "0.33416808471346715", "0.5", "1"],
])(
  "leaves numerical headroom before a generator reaches zero under a binding %s limit",
  async (_, x, twiceX, rating, angle, q1, q2) => {
    const text = source
      .replace("1 2 0 0.1", "1 2 0 " + twiceX)
      .replace("2 3 0 0.1", "2 3 0 " + x)
      .replace(
        "1 3 0 0.1 0 200 200 200 0 0 1 -360 360",
        "1 3 0 " + x + " 0 " + rating + " 200 200 0 0 1 -360 " + angle,
      )
      .replace("0.02 10", q1 + " 10")
      .replace("0.04 12", q2 + " 10");
    const study = await triangle(text);
    try {
      // Both constraints fix F13 at 58.32333 MW. With X12 twice X23,
      // PG1 = 2 F13 - 0.5 D3. It reaches zero at D3 = 4 F13.
      const boundary = 4 * 58.32333333333333 - 100;
      const response = await study.demandResponse({}, {}, 3);
      expect(response.maximumStepMw).toBeGreaterThan(133);
      expect(response.maximumStepMw).toBeLessThan(boundary);
      const { solution } = await study.commit("test", { 3: 133 }, {}, null);
      expect(solution.dispatch[0].mw).toBeCloseTo((boundary - 133) / 2, 2);
      await expect(
        study.commit("test", { 3: 133.31 }, {}, null),
      ).rejects.toThrow(/infeasible/i);
    } finally {
      study.free();
    }
  },
);

it("stops the estimate when congestion clears or the marginal unit reaches zero", async () => {
  const study = await triangle(source);
  try {
    const ratings = { 2: -160 };
    const { solution: base } = await study.commit("test", {}, ratings, null);
    const r = await study.demandResponse({}, ratings, 3);
    // Holding branch 2 at 40 MW requires unit 1 to back down by 1 MW
    // while unit 2 increases by 2 MW for each additional MW of demand.
    expect(r.dispatch[0].value).toBeCloseTo(-1, 4);
    expect(r.dispatch[1].value).toBeCloseTo(2, 4);
    expect(r.flows[1].value).toBeCloseTo(0, 4);
    const lower = await study.commit("test", { 3: -39 }, ratings, null);
    expect(lower.solution.flows[1].mw).toBeLessThan(40);
    expect(r.minimumStepMw).toBeGreaterThan(-39);
    expect(base.dispatch[0].mw + 21 * r.dispatch[0].value).toBeLessThan(0);
    expect(r.maximumStepMw).toBeLessThan(21);
  } finally {
    study.free();
  }
});

it.each([
  ["generator breakpoint", linear, 1, 0],
  ["piecewise cost breakpoint", piecewise, 1, 0],
  [
    "weakly binding output limit",
    source.replace("300 0;", "83.333333333333 0;"),
    2 / 3,
    0,
  ],
  [
    "weakly binding line",
    source.replace("1 3 0 0.1 0 200", "1 3 0 0.1 0 61.111111111"),
    2 / 3,
    -1,
  ],
] as const)("requires an exact solve at a %s", async (_, text, left, right) => {
  const study = await triangle(text);
  try {
    const { solution: base } = await study.commit("test", {}, {}, null);
    expect(await study.demandResponse({}, {}, 3)).toEqual(unsupported);
    for (const step of [-1, 1]) {
      const { solution } = await study.commit("test", { 3: step }, {}, null);
      const slope = (solution.dispatch[0].mw - base.dispatch[0].mw) / step;
      expect(slope).toBeCloseTo(step < 0 ? left : right, 2);
    }
  } finally {
    study.free();
  }
});

it.each(["0", "1e-11"])(
  "withholds a balanced but ambiguous dispatch with tied costs and curvature %s",
  async (cost) => {
    const text = linear
      .replace("0 12 0;", "0 10 0;")
      .replaceAll("0 10 0;", cost + " 10 0;")
      .replace("2 40 0 100 -100 1 100 1 100", "2 40 0 100 -100 1 100 1 80");
    const { module_json } = await ingestCase(
      new TextEncoder().encode(text),
      "matpower",
    );
    const study = await createStudy(module_json, "dcopf");
    const raw = new Study(module_json, "dcopf");
    try {
      const { solution: base } = await study.commit("test", {}, {}, null);
      const preview = raw.preview_replacement(
        JSON.stringify([{ kind: "add_load", bus: 3, p_mw: 1 }]),
        JSON.stringify([{ Dispatch: "Active" }]),
      );
      const [a, b] = JSON.parse(preview).operands[0].values;
      expect(a.value + b.value).toBeCloseTo(1, 4);
      expect(await study.demandResponse({}, {}, 3)).toEqual(unsupported);
      for (const step of [-1, 1]) {
        const { solution } = await study.commit("test", { 3: step }, {}, null);
        const actual = (solution.dispatch[0].mw - base.dispatch[0].mw) / step;
        expect(Math.abs(actual - a.value)).toBeGreaterThan(0.01);
      }
    } finally {
      raw.free();
      study.free();
    }
  },
);

it("requires identical committed edits, including ratings, and a successful solve", async () => {
  const study = await triangle(source);
  try {
    const deltas = { 3: 10 };
    const ratings = { 2: -160 };
    await study.commit("test", deltas, ratings, null);
    expect(await study.demandResponse({}, ratings, 3)).toEqual(unsupported);
    expect(await study.demandResponse(deltas, {}, 3)).toEqual(unsupported);
    expect(
      (await study.demandResponse(deltas, { 1: 0, ...ratings }, 3))
        .maximumStepMw,
    ).toBeCloseTo(10, 1);
    expect((await study.demandResponse(deltas, ratings, 99)).dispatch).toEqual(
      [],
    );
    await expect(
      study.commit("test", { 3: -200 }, ratings, null),
    ).rejects.toThrow();
    expect(await study.demandResponse(deltas, ratings, 3)).toEqual(unsupported);
    expect(
      await study.sensitivity("test", deltas, ratings, { bus: 3 }),
    ).toBeNull();
    await expect(study.saveSolutionModule()).rejects.toThrow();
    await study.commit("test", {}, {}, null);
    expect((await study.demandResponse({}, {}, 3)).dispatch).toHaveLength(2);
    await expect(study.saveSolutionModule()).resolves.toContain("solution");
  } finally {
    study.free();
  }
});

it("uses the displayed base solution to index demand and rating sensitivities", async () => {
  const study = await createStudy(input, "dcopf");
  const call = vi.spyOn(directHost, "call");
  try {
    const base = await study.currentSolution();
    expect(base.prices).toHaveLength(3);
    const column = await study.sensitivity("test", {}, {}, { bus: 3 });
    expect(column?.values).toHaveLength(3);
    expect((await study.demandResponse({}, {}, 3)).dispatch).toHaveLength(2);
    const rating = await study.sensitivity("test", {}, {}, { branch: 1 });
    expect(rating?.branch).toBe(1);
    expect(call.mock.calls.map(([req]) => req.op)).toEqual([
      "study_solution",
      "study_demand_sensitivity",
      "study_preview",
    ]);
  } finally {
    call.mockRestore();
    study.free();
  }
});

it("shares one column per selection and never mutates the committed point", async () => {
  const study = await createStudy(input, "dcopf");
  const call = vi.spyOn(directHost, "call");
  try {
    await study.commit("test", {}, {}, null);
    call.mockClear();
    const [prices, response] = await Promise.all([
      study.sensitivity("test", {}, {}, { bus: 3 }),
      study.demandResponse({}, {}, 3),
    ]);
    expect(prices!.values).toHaveLength(3);
    response.dispatch[0].value = 99;
    expect(
      (await study.demandResponse({}, {}, 3)).dispatch[0].value,
    ).toBeCloseTo(2 / 3, 5);
    expect(call.mock.calls.map(([req]) => req.op)).toEqual([
      "study_demand_sensitivity",
    ]);
    await study.demandResponse({}, {}, 2);
    await study.commit("test", { 3: 5 }, {}, null);
    await study.demandResponse({ 3: 5 }, {}, 2);
    expect(
      call.mock.calls.filter(([req]) => req.op === "study_demand_sensitivity"),
    ).toHaveLength(3);
  } finally {
    call.mockRestore();
    study.free();
  }
});

it.each([
  "partial list",
  "duplicate id",
  "wrong bus",
  "wrong terminal",
  "bad interval",
])("rejects a column with a %s", async (defect) => {
  const study = await createStudy(input, "dcopf");
  const direct = directHost.call;
  const call = vi
    .spyOn(directHost, "call")
    .mockImplementation(async (request) => {
      const value = await direct(request);
      if (request.op !== "study_demand_sensitivity") return value;
      const out = JSON.parse(value as string);
      const { dispatch, flows } = out.response;
      if (defect === "partial list") dispatch.values.pop();
      if (defect === "duplicate id")
        dispatch.values[1].element = dispatch.values[0].element;
      if (defect === "wrong bus") out.bus = 1;
      if (defect === "wrong terminal") flows.operand.Flow.end = "To";
      if (defect === "bad interval") out.response.maximum_step_mw = -1;
      return JSON.stringify(out);
    });
  try {
    expect(await study.demandResponse({}, {}, 3)).toEqual(unsupported);
    expect(await study.sensitivity("test", {}, {}, { bus: 3 })).toBeNull();
  } finally {
    call.mockRestore();
    study.free();
  }
});

it("drops a late response and prevents exporting a superseded solution", async () => {
  const study = await createStudy(input, "dcopf");
  const direct = directHost.call;
  let resume!: () => void;
  let started!: () => void;
  const held = new Promise<void>((resolve) => (resume = resolve));
  const requested = new Promise<void>((resolve) => (started = resolve));
  const call = vi
    .spyOn(directHost, "call")
    .mockImplementation(async (request) => {
      const value = await direct(request);
      if (request.op === "study_demand_sensitivity") started();
      if (
        request.op === "study_demand_sensitivity" ||
        request.op === "study_save_solution_module"
      )
        await held;
      return value;
    });
  try {
    const saving = study.saveSolutionModule();
    const response = study.demandResponse({}, {}, 3);
    const prices = study.sensitivity("test", {}, {}, { bus: 3 });
    await requested;
    await study.commit("test", { 3: 5 }, {}, null);
    resume();
    await expect(saving).rejects.toThrow("operating point changed");
    await expect(response).resolves.toEqual(unsupported);
    await expect(prices).resolves.toBeNull();
    expect((await study.demandResponse({ 3: 5 }, {}, 3)).dispatch).toHaveLength(
      2,
    );
  } finally {
    resume();
    call.mockRestore();
    study.free();
  }
});

it.each([
  ["unit", 1e-6, 10, 10.00021, 200, 50],
  ["branch", 3e-6, 100, 100, 55, -5],
  ["branch with scaled costs", 3e-5, 1000, 1000, 55, -5],
] as const)(
  "detects ambiguous %s limits even when price changes are small",
  async (_, q, c1, c2, rating, step) => {
    const text = source
      .replace("0.02 10", q + " " + c1)
      .replace("0.04 12", 2 * q + " " + c2)
      .replace("1 3 0 0.1 0 200", "1 3 0 0.1 0 " + rating);
    const study = await triangle(text);
    try {
      const { solution: base } = await study.commit("test", {}, {}, null);
      expect(await study.demandResponse({}, {}, 3)).toEqual(unsupported);
      const { solution: exact } = await study.commit(
        "test",
        { 3: step },
        {},
        null,
      );
      const change = exact.dispatch[1].mw - base.dispatch[1].mw;
      // Above 105 MW the second unit starts supplying demand. In the line
      // cases 5 MW less demand releases the limit and both units back down.
      if (step > 0) expect(change).toBeCloseTo(15, 1);
      else {
        expect(change).toBeLessThan(0);
        expect(change).toBeGreaterThan(step);
      }
    } finally {
      study.free();
    }
  },
);

it.each([
  ["generator", 200, 10.000402],
  ["line", 4.75, 10.0003],
] as const)(
  "does not let a steep supplier mask a weak %s constraint elsewhere",
  async (_, rating, cost) => {
    // Bus 4 feeds bus 1 over a spur. The unit at bus 2 has far greater
    // curvature than either supplier upstream of the congested line 1 to 3.
    const text = source
      .replace("mpc.bus = [", "mpc.bus = [\n 4 2 0 0 0 0 1 1 0 230 1 1.1 0.9;")
      .replace(" 2 40 0", " 4 0 0 100 -100 1 100 1 300 0;\n 2 40 0")
      .replace(
        "mpc.branch = [",
        "mpc.branch = [\n 4 1 0 0.1 0 " + rating + " 200 200 0 0 1 -360 360;",
      )
      .replace("1 3 0 0.1 0 200", "1 3 0 0.1 0 55")
      .replace("0.02 10", "0.000003 10")
      .replace("0.04 12 0;", "0.000006 " + cost + " 0;\n 2 0 0 3 1 50 0;");
    const study = await triangle(text);
    try {
      expect(await study.demandResponse({}, {}, 3)).toEqual(unsupported);
    } finally {
      study.free();
    }
  },
);
