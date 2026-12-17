import { readFileSync } from "node:fs";
import { beforeAll, expect, it } from "vitest";
import { createStudy, ingestCase } from "../src/index.js";
import { initSync } from "../src/wasm-pkg/tellegen.js";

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
