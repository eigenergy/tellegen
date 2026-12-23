import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import {
  engineError,
  errorCode,
  failureError,
  islandReferences,
} from "../src/errors.js";
import {
  ENGINE_ERROR_CODES,
  OBJECTIVE_KINDS,
} from "../src/generated/api-types.js";
import {
  SavedStudySession,
  Study,
  calculate_with_settings,
  ingest_case,
  initSync,
  solve_module,
  study_document_create,
} from "../src/wasm-pkg/tellegen.js";

initSync({
  module: readFileSync(
    new URL("../src/wasm-pkg/tellegen_bg.wasm", import.meta.url),
  ),
});

const case3 = readFileSync(
  new URL("../../../validation/evidence/studies/case3.m", import.meta.url),
);
const moduleJson = (
  JSON.parse(ingest_case(case3, "matpower")) as { module_json: string }
).module_json;

function thrown(run: () => unknown): unknown {
  try {
    run();
  } catch (error) {
    return error;
  }
  throw new Error("expected the engine to throw");
}

describe("engine errors carry a code", () => {
  it("names the class of a one-shot solve failure and keeps the message", () => {
    const cases: [string, string, RegExp][] = [
      ["{not json", "invalid_request", /^bad request JSON: /],
      [
        '{"edits":{"deltas":{"99999":10}}}',
        "unknown_element",
        /^unknown demand delta bus 99999$/,
      ],
      [
        '{"edits":{"deltas":{"2":-1e9}}}',
        "out_of_range",
        /would make demand negative$/,
      ],
      [
        '{"formulation":"dcpf","edits":{"rates":{"1":5}}}',
        "unsupported",
        /^branch rating edits are not supported by dcpf$/,
      ],
    ];
    for (const [request, code, message] of cases) {
      const error = thrown(() => solve_module(moduleJson, request));
      expect(error).toBeInstanceOf(Error);
      expect((error as Error).message).toMatch(message);
      expect(errorCode(error)).toBe(code);
    }
    const input = thrown(() => solve_module("not a module", ""));
    expect(errorCode(input)).toBe("invalid_input");
  });

  it("names each island the stated reference policy refuses", () => {
    // Bus 1, the only reference, has its generator out of service.
    const outage = new TextEncoder().encode(
      new TextDecoder()
        .decode(case3)
        .replace(" 1 0  0 300 -300 1 100 1 250", " 1 0  0 300 -300 1 100 0 250"),
    );
    const json = (
      JSON.parse(ingest_case(outage, "matpower")) as { module_json: string }
    ).module_json;
    const request = (policy: string) =>
      JSON.stringify({ formulation: "acpf", ac_options: { reference_policy: policy } });
    const designated = JSON.parse(solve_module(json, request("designate"))) as {
      reference_policy: string;
      diagnostics: { code: string; buses: number[] }[];
    };
    expect(designated.reference_policy).toBe("designate");
    expect(designated.diagnostics.map((d) => [d.code, d.buses])).toEqual([
      ["island_reference_designated", [3]],
    ]);
    const error = thrown(() => solve_module(json, request("stated")));
    expect(errorCode(error)).toBe("island_reference");
    expect((error as Error).message).toMatch(/^the stated reference policy refuses/);
    expect(islandReferences(error)).toEqual([
      { reason: "out_of_service", island: [1, 2, 3], buses: [1] },
    ]);
    const solved = JSON.parse(solve_module(moduleJson, request("stated"))) as {
      reference_policy: string;
    };
    expect(solved.reference_policy).toBe("stated");
    // A Study keeps the islands, and its results record the policy.
    const settings = JSON.stringify({
      calculation: "acpf",
      overrides: { reference_policy: "stated" },
    });
    const refused = thrown(() => Study.with_settings(json, settings));
    expect(errorCode(refused)).toBe("island_reference");
    expect(islandReferences(refused)).toEqual(islandReferences(error));
    const study = Study.with_settings(moduleJson, settings);
    const result = JSON.parse(study.solution()) as { reference_policy: string };
    expect(result.reference_policy).toBe("stated");
    study.free();
    // A durable Study whose saved settings state the policy refuses its
    // starting solve the same way.
    const module = JSON.parse(json) as Record<string, unknown>;
    module.extensions = {
      "tellegen.calculation_settings": {
        version: 1,
        calculation: "acpf",
        overrides: { reference_policy: "stated" },
      },
    };
    const create = JSON.stringify({
      id: "s",
      title: "S",
      formulation: "acpf",
      input: JSON.stringify(module),
      objective: {
        kind: "weighted_observable",
        operand: { Price: "Active" },
        weights: [{ element: 2, weight: 1 }],
      },
      decisions: {
        variables: [
          {
            id: "d",
            element: 2,
            intervention: "active_demand",
            lower: 0,
            upper: 10,
            increment: 1,
            budget_weight: 1,
          },
        ],
        total_budget: 10,
        max_changed_elements: 1,
        demand: { kind: "placement", increase_mw: 5 },
      },
    });
    for (const run of [
      () => study_document_create(create),
      () => SavedStudySession.create(create),
    ]) {
      const durable = thrown(run);
      expect(errorCode(durable)).toBe("island_reference");
      expect(islandReferences(durable)).toEqual(islandReferences(error));
    }
  });

  it("refuses a sensitivity request on the DC power flow", () => {
    const request = JSON.stringify({
      formulation: "dcpf",
      sensitivities: [
        { operand: { Price: "Active" }, parameter: { Demand: "Active" } },
      ],
    });
    const error = thrown(() => solve_module(moduleJson, request));
    expect(errorCode(error)).toBe("unsupported");
    expect((error as Error).message).toContain(
      "sensitivities are not supported by dcpf",
    );
  });

  it("codes a failure from the settings calculation and from a Study", () => {
    const calculation = thrown(() =>
      calculate_with_settings(
        JSON.stringify({
          module_json: moduleJson,
          settings: { calculation: "dcopf" },
          edits: { deltas: { 2: -1e9 } },
        }),
      ),
    );
    expect(errorCode(calculation)).toBe("out_of_range");

    const study = new Study(moduleJson, "dcopf");
    try {
      const edit = thrown(() =>
        study.replace_edits(
          JSON.stringify([{ kind: "add_load", bus: 2, p_mw: -1e9 }]),
          "",
        ),
      );
      expect(errorCode(edit)).toBe("out_of_range");
      const edits = thrown(() => study.replace_edits("{not json", ""));
      expect(errorCode(edits)).toBe("invalid_request");
    } finally {
      study.free();
    }
  });

  it("rebuilds a coded error and ignores codes it does not know", () => {
    const rebuilt = engineError("DC OPF solve infeasible", "infeasible");
    expect(rebuilt.message).toBe("DC OPF solve infeasible");
    expect(errorCode(rebuilt)).toBe("infeasible");
    expect(errorCode(engineError("plain"))).toBeUndefined();
    expect(errorCode(new Error("plain"))).toBeUndefined();
    expect(errorCode({ code: "ENOENT" })).toBeUndefined();
    expect(errorCode("text")).toBeUndefined();
    expect(ENGINE_ERROR_CODES).toContain("internal");
    // A worker failure keeps the islands a reference policy refusal names.
    const islands = [{ reason: "none" as const, island: [7, 8], buses: [] }];
    const refusal = engineError("refused", "island_reference");
    refusal.island_references = islands;
    const relayed = failureError(refusal, {
      kind: "engine",
      operation: "solve_module",
      stage: "execute",
    });
    expect(errorCode(relayed)).toBe("island_reference");
    expect(islandReferences(relayed)).toEqual(islands);
    expect(islandReferences(rebuilt)).toBeUndefined();
  });
});

describe("objective_kind on OPF results", () => {
  it("is on the one-shot solve, the Study solution, and the Study commit", () => {
    expect(OBJECTIVE_KINDS).toEqual(["cost", "feasibility", "losses"]);
    const solved = JSON.parse(solve_module(moduleJson, "")) as {
      objective_kind?: string;
    };
    expect(solved.objective_kind).toBe("cost");

    const flow = JSON.parse(
      solve_module(moduleJson, '{"formulation":"acpf"}'),
    ) as object;
    expect(flow).not.toHaveProperty("objective_kind");

    const calculated = JSON.parse(
      calculate_with_settings(
        JSON.stringify({
          module_json: moduleJson,
          settings: { calculation: "dcopf" },
        }),
      ),
    ) as { result: { objective_kind?: string } };
    expect(calculated.result.objective_kind).toBe("cost");

    const study = new Study(moduleJson, "dcopf");
    try {
      expect(JSON.parse(study.solution()).objective_kind).toBe("cost");
      const commit = JSON.parse(
        study.replace_edits(
          JSON.stringify([{ kind: "add_load", bus: 2, p_mw: 5 }]),
          "",
        ),
      ) as { solution: { objective_kind?: string } };
      expect(commit.solution.objective_kind).toBe("cost");
    } finally {
      study.free();
    }
  });
});
