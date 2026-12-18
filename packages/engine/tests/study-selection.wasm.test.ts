import { readFileSync } from "node:fs";
import { beforeAll, expect, it, vi } from "vitest";
import { directHost } from "../src/host.js";
import { createStudy, ingestCase } from "../src/index.js";
import { initSync } from "../src/wasm-pkg/tellegen.js";

let input: string;
beforeAll(async () => {
  initSync({
    module: readFileSync(
      new URL("../src/wasm-pkg/tellegen_bg.wasm", import.meta.url),
    ),
  });
  const source = readFileSync(
    new URL("../../../validation/evidence/studies/case3.m", import.meta.url),
  );
  input = (await ingestCase(source, "matpower")).module_json;
});

// Defer delivery after WASM has actually evaluated the request.
function holdReply() {
  let waiting = true;
  let started!: () => void;
  let release!: () => void;
  const ready = new Promise<void>((resolve) => (started = resolve));
  const held = new Promise<void>((resolve) => (release = resolve));
  const direct = directHost.call;
  const call = vi
    .spyOn(directHost, "call")
    .mockImplementation(async (request) => {
      const result = await direct(request);
      if (
        waiting &&
        (request.op === "study_preview" || request.op === "study_replace_edits")
      ) {
        waiting = false;
        started();
        await held;
      }
      return result;
    });
  return { call, ready, release };
}

it.each([
  ["base", {}, {}],
  // Reducing the branch 1 rating to 38 MW makes it bind.
  ["congested", { 2: 5 }, { 1: -212 }],
] as const)(
  "keeps bus selection and export live during a %s branch read",
  async (_, demand, ratings) => {
    const study = await createStudy(input);
    const branch = { branch: 1 };
    const { sensitivity } = await study.commit("case", demand, ratings, branch);
    const saved = await study.saveSolutionModule();
    const { call, ready, release } = holdReply();
    try {
      const selected = study.sensitivity("case", demand, ratings, branch);
      await ready;
      const step = { 1: ("1" in ratings ? ratings[1] : 0) + 1 };
      const drag = study.preview(demand, step);
      const [price, response, exported] = await Promise.all([
        study.sensitivity("case", demand, ratings, { bus: 2 }),
        study.demandResponse(demand, ratings, 2),
        study.saveSolutionModule(),
      ]);
      expect(price?.values).toHaveLength(3);
      expect(response.dispatch).toHaveLength(2);
      expect(exported).toEqual(saved);
      release();
      const column = await selected;
      expect(column).toEqual(sensitivity);
      expect(column?.units).toBe("(objective_unit/MW)/MVA");
      const preview = await drag;
      expect(preview.prices).toEqual(column!.values);
      expect(preview.units).toBe("objective_unit/MW");
      preview.prices[0].value = 999;
      expect((await study.preview(demand, step)).prices).toEqual(
        column!.values,
      );
      const ops = call.mock.calls.map(([request]) => request.op);
      expect(ops.filter((op) => op === "study_preview")).toHaveLength(1);
      expect(ops).not.toContain("study_replace_edits");
    } finally {
      release();
      call.mockRestore();
      study.free();
    }
  },
);

it("drops a late branch read after an exact edit and refreshes the same target", async () => {
  const study = await createStudy(input);
  await study.commit("case", {}, {}, null);
  const { call, ready, release } = holdReply();
  try {
    const pending = study.sensitivity("case", {}, {}, { branch: 1 });
    await ready;
    await study.commit("case", { 2: 5 }, { 1: -212 }, null);
    release();
    await expect(pending).resolves.toBeNull();
    // The same absolute target now represents a different step.
    const preview = await study.preview({}, { 1: 1 });
    expect(preview.prices).toHaveLength(3);
    expect(
      call.mock.calls.filter(([req]) => req.op === "study_preview"),
    ).toHaveLength(2);
  } finally {
    release();
    call.mockRestore();
    study.free();
  }
});

it("cannot read, save or replace a pending edit through selection", async () => {
  const study = await createStudy(input);
  const { call, ready, release } = holdReply();
  try {
    const edit = study.commit("case", { 2: 5 }, {}, null);
    await ready;
    expect(await study.sensitivity("case", {}, {}, { branch: 1 })).toBeNull();
    expect(
      await study.sensitivity("case", { 2: 5 }, {}, { bus: 2 }),
    ).toBeNull();
    expect((await study.demandResponse({}, {}, 2)).dispatch).toEqual([]);
    await expect(study.saveSolutionModule()).rejects.toThrow();
    expect(call).toHaveBeenCalledOnce();
    release();
    await edit;
    expect(
      await study.sensitivity("case", { 2: 5 }, {}, { branch: 999 }),
    ).toBeNull();
    expect(
      (await study.sensitivity("case", { 2: 5 }, {}, { branch: 1 }))?.values,
    ).toHaveLength(3);
  } finally {
    release();
    call.mockRestore();
    study.free();
  }
});

it("retries a failed preview without abandoning the committed solve", async () => {
  const study = await createStudy(input);
  await study.commit("case", {}, {}, null);
  const call = vi
    .spyOn(directHost, "call")
    .mockRejectedValueOnce(new Error("read failed"));
  try {
    const branch = { branch: 1 };
    await expect(study.sensitivity("case", {}, {}, branch)).rejects.toThrow(
      "read failed",
    );
    expect(
      (await study.sensitivity("case", {}, {}, branch))?.values,
    ).toHaveLength(3);
    await expect(study.saveSolutionModule()).resolves.toContain("solution");
  } finally {
    call.mockRestore();
    study.free();
  }
});

it("keeps a solution available when a three-winding leg has no source branch", async () => {
  const network = JSON.parse(input);
  const branches = network.value.data.branches.length;
  network.value.data.transformers_3w = [
    {
      windings: [1, 2, 3].map((bus) => ({
        bus,
        tap: 1,
        shift: 0,
        nominal_kv: 230,
        rate_a: 100,
        rate_b: 100,
        rate_c: 100,
      })),
      z: Array.from({ length: 3 }, () => ({ r: 0.02, x: 0.2, base_mva: 100 })),
      star_vm: 1,
      star_va: 0,
      mag_g: 0,
      mag_b: 0,
      in_service: true,
      extras: {},
    },
  ];
  const study = await createStudy(JSON.stringify(network));
  try {
    const { solution } = await study.commit("case", {}, {}, null);
    const branch = branches + 1;
    expect(solution.flows.some((f) => f.branch === branch)).toBe(true);
    const saved = await study.saveSolutionModule();
    expect(await study.sensitivity("case", {}, {}, { branch })).toBeNull();
    await expect(study.preview({}, { [branch]: 1 })).rejects.toMatchObject({
      code: "unknown_element",
    });
    expect(await study.saveSolutionModule()).toEqual(saved);
  } finally {
    study.free();
  }
});
