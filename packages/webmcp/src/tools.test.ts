/// <reference types="webmcp-types" />

import { describe, expect, it, vi } from "vitest";
import {
  createTellegenPlanningTools,
  createTellegenStudyTools,
  createTellegenTools,
  DEFAULT_OUTPUT_BUDGET,
  DEFAULT_TOOL_TIMEOUT_MS,
} from "./tools.js";
import type {
  ModelContextLike,
  TellegenWebMcpAdapter,
  ToolPayload,
  TellegenToolActivityEvent,
} from "./types.js";

const payload = (operation: string): ToolPayload => ({ operation });

function adapter(
  overrides: Partial<TellegenWebMcpAdapter> = {},
): TellegenWebMcpAdapter {
  return {
    inspectCase: () => payload("inspect"),
    queryNetwork: (input) => ({ operation: "query", limit: input.limit }),
    analyzeSensitivity: () => payload("sensitivity"),
    focusNetwork: () => payload("focus"),
    previewCaseUpdate: () => payload("preview"),
    updateCase: () => payload("update"),
    resetCase: () => payload("reset"),
    ...overrides,
  };
}

const signal = () => new AbortController().signal;

it("records a detached validated request and omits rejected input", async () => {
  const events: TellegenToolActivityEvent[] = [];
  const tools = createTellegenTools(adapter(), {
    recordValidatedInput: true,
    onActivity: (event) => events.push(event),
  });
  const query = tools.find((tool) => tool.name === "query_network")!;
  const request = { case_id: "case", element_kind: "bus", limit: 2 };
  await query.execute(request);
  request.limit = 8;
  expect(events.at(-1)).toMatchObject({
    type: "finished",
    input: { limit: 2 },
  });
  await query.execute({ ...request, unwanted: "do not retain" });
  expect(events.at(-1)).not.toHaveProperty("input");
});

function schemaDescriptions(value: unknown): string[] {
  if (!value || typeof value !== "object") return [];
  if (Array.isArray(value)) return value.flatMap(schemaDescriptions);
  const record = value as Record<string, unknown>;
  return [
    ...(typeof record.description === "string" ? [record.description] : []),
    ...Object.values(record).flatMap(schemaDescriptions),
  ];
}

describe("createTellegenTools", () => {
  it("creates a compact official WebMCP descriptor set with security annotations", () => {
    const tools = createTellegenTools(adapter());
    expect(tools.map((tool) => tool.name)).toEqual([
      "inspect_case",
      "query_network",
      "analyze_sensitivity",
      "focus_network",
      "preview_case_update",
      "update_case",
      "reset_case",
    ]);
    for (const tool of tools) {
      const official: WebMCP.ModelContextTool = tool;
      expect(official.name.length).toBeLessThanOrEqual(30);
      expect(official.description.length).toBeLessThanOrEqual(500);
      expect(official.annotations?.untrustedContentHint).toBe(true);
      expect(
        schemaDescriptions(tool.inputSchema).every(
          (text) => text.length <= 150,
        ),
      ).toBe(true);
    }
    expect(
      tools.find((tool) => tool.name === "inspect_case")?.annotations
        .readOnlyHint,
    ).toBe(true);
    expect(
      tools.find((tool) => tool.name === "preview_case_update")?.annotations
        .readOnlyHint,
    ).toBe(true);
    expect(
      tools.find((tool) => tool.name === "update_case")?.annotations
        .readOnlyHint,
    ).toBe(false);
  });

  it("accepts the official model context type at the registration boundary", () => {
    const compatible = (context: WebMCP.ModelContext): ModelContextLike =>
      context;
    expect(compatible).toBeTypeOf("function");
  });

  it("applies defaults and converts public schema names at the adapter boundary", async () => {
    const queryNetwork = vi.fn(() => payload("query"));
    const tool = createTellegenTools(adapter({ queryNetwork })).find(
      (candidate) => candidate.name === "query_network",
    );
    if (!tool) throw new Error("query tool missing");
    const response = await tool.execute(
      { case_id: "case9", element_kind: "branch" },
      { signal: signal() },
    );
    expect(response.ok).toBe(true);
    expect(queryNetwork).toHaveBeenCalledWith(
      {
        caseId: "case9",
        elementKind: "branch",
        elementIds: undefined,
        sortBy: undefined,
        direction: "desc",
        limit: 5,
      },
      expect.any(AbortSignal),
    );
  });

  it("accepts a native-shaped call with no execution options", async () => {
    const inspectCase = vi.fn(() => payload("inspect"));
    const tool = createTellegenTools(adapter({ inspectCase }))[0];
    await expect(tool.execute({})).resolves.toEqual({
      ok: true,
      data: { operation: "inspect" },
    });
    expect(inspectCase).toHaveBeenCalledWith(expect.any(AbortSignal));
  });

  it("preserves the engine code and worker operation when a comparison diagnosis fails", async () => {
    const comparison = vi
      .fn()
      .mockRejectedValueOnce(
        Object.assign(new Error("worker could not initialize"), {
          code: "internal",
          failure: {
            kind: "worker",
            operation: "diagnose_load_service",
            stage: "initialize",
          },
        }),
      )
      .mockRejectedValueOnce(
        Object.assign(new Error("optimizer unavailable"), {
          code: "unsupported",
        }),
      )
      .mockRejectedValueOnce(new DOMException("cancelled", "AbortError"));
    const tool = createTellegenTools(adapter({ comparison })).find(
      (t) => t.name === "diagnose_scenario",
    )!;
    await expect(tool.execute({ cost_per_mwh: 0 })).resolves.toMatchObject({
      error: { code: "INVALID_INPUT" },
    });
    expect(comparison).not.toHaveBeenCalled();
    await expect(tool.execute({})).resolves.toEqual({
      ok: false,
      error: {
        code: "internal",
        message:
          "diagnose_load_service (initialize): worker could not initialize",
      },
    });
    await expect(tool.execute({})).resolves.toMatchObject({
      error: { code: "unsupported" },
    });
    await expect(tool.execute({})).resolves.toMatchObject({
      error: { code: "CANCELLED" },
    });
  });

  it("validates the advertised comparison alternatives and geographic coordinates before starting a job", async () => {
    const comparison = vi.fn().mockResolvedValue({ job_id: "job" });
    const tool = createTellegenTools(adapter({ comparison })).find(
      (t) => t.name === "compare_scenarios",
    )!;
    const sweep = { kind: "bus", delta_mw: 10 };
    const base = { case_id: "case", expected_revision: "revision" };
    for (const spec of [
      {},
      { scenarios: [] },
      { scenarios: [{ id: "a" }], sweep },
      {
        sweep: {
          ...sweep,
          polygon: [
            [1, 2],
            [3, 4],
          ],
        },
      },
      { sweep: { ...sweep, polygon: [[1], [3, 4], [5, 6]] } },
    ]) {
      await expect(tool.execute({ ...base, spec })).resolves.toMatchObject({
        error: { code: "INVALID_INPUT" },
      });
    }
    expect(comparison).not.toHaveBeenCalled();
    await expect(
      tool.execute({ ...base, spec: { sweep, max_lmp_stddev_ratio: 0 } }),
    ).resolves.toMatchObject({ ok: true });
  });

  it("rejects unknown fields and duplicate edits at runtime", async () => {
    const updateCase = vi.fn(() => payload("update"));
    const tool = createTellegenTools(adapter({ updateCase })).find(
      (candidate) => candidate.name === "update_case",
    );
    if (!tool) throw new Error("update tool missing");
    const unknown = await tool.execute(
      { case_id: "case9", expected_revision: "r1", surprise: true },
      { signal: signal() },
    );
    expect(unknown).toMatchObject({
      ok: false,
      error: { code: "INVALID_INPUT" },
    });

    const duplicate = await tool.execute(
      {
        case_id: "case9",
        expected_revision: "r1",
        demand: [
          { bus_id: "bus-1", delta_mw: 5 },
          { bus_id: "bus-1", delta_mw: 7 },
        ],
      },
      { signal: signal() },
    );
    expect(duplicate).toMatchObject({
      ok: false,
      error: { code: "INVALID_INPUT" },
    });
    expect(updateCase).not.toHaveBeenCalled();
  });

  it("requires a revision and at least one bounded edit for a preview", async () => {
    const previewCaseUpdate = vi.fn(() => payload("preview"));
    const tool = createTellegenTools(adapter({ previewCaseUpdate })).find(
      (candidate) => candidate.name === "preview_case_update",
    );
    if (!tool) throw new Error("preview tool missing");
    const empty = await tool.execute(
      { case_id: "case9", expected_revision: "r1" },
      { signal: signal() },
    );
    expect(empty).toMatchObject({
      ok: false,
      error: { code: "INVALID_INPUT" },
    });
    expect(previewCaseUpdate).not.toHaveBeenCalled();

    await tool.execute(
      {
        case_id: "case9",
        expected_revision: "r1",
        ratings: [{ branch_id: "branch-7", delta_mw: 5 }],
      },
      { signal: signal() },
    );
    expect(previewCaseUpdate).toHaveBeenCalledWith(
      {
        caseId: "case9",
        expectedRevision: "r1",
        mode: "set",
        demand: [],
        ratings: [{ branchId: "branch-7", deltaMw: 5 }],
        limit: 5,
      },
      expect.any(AbortSignal),
    );
  });

  it("does not call an adapter when execution was already cancelled", async () => {
    const inspectCase = vi.fn(() => payload("inspect"));
    const tool = createTellegenTools(adapter({ inspectCase }))[0];
    const controller = new AbortController();
    controller.abort();
    const response = await tool.execute({}, { signal: controller.signal });
    expect(response).toMatchObject({ ok: false, error: { code: "CANCELLED" } });
    expect(inspectCase).not.toHaveBeenCalled();
  });

  it("returns a definite success when abort arrives after a mutation commits", async () => {
    const controller = new AbortController();
    let committed = false;
    const updateCase = vi.fn(() => {
      committed = true;
      controller.abort();
      return { committed: true };
    });
    const tool = createTellegenTools(adapter({ updateCase })).find(
      (candidate) => candidate.name === "update_case",
    );
    if (!tool) throw new Error("update tool missing");

    const response = await tool.execute(
      {
        case_id: "case9",
        expected_revision: "r1",
        demand: [{ bus_id: "buses:1", delta_mw: 5 }],
      },
      { signal: controller.signal },
    );
    expect(committed).toBe(true);
    expect(response).toEqual({ ok: true, data: { committed: true } });
  });

  it("marks a committed call the caller cancelled in the activity record", async () => {
    const controller = new AbortController();
    const events: TellegenToolActivityEvent[] = [];
    const tool = createTellegenTools(
      adapter({
        updateCase: () => {
          controller.abort();
          return { revision: "r2" };
        },
      }),
      { onActivity: (event) => events.push(event) },
    ).find((candidate) => candidate.name === "update_case")!;
    const edit = { demand: [{ bus_id: "buses:1", delta_mw: 5 }] };
    await tool.execute(
      { case_id: "case9", expected_revision: "r1", ...edit },
      { signal: controller.signal },
    );
    expect(events.at(-1)).toMatchObject({
      type: "finished",
      callerCancelled: true,
      response: { ok: true },
    });
    await tool.execute({ case_id: "case9", expected_revision: "r2", ...edit });
    expect(events.at(-1)).not.toHaveProperty("callerCancelled");
  });

  it("validates export and import requests before the host runs", async () => {
    const exportCase = vi.fn(() => ({ file_name: "case.m" }));
    const importCase = vi.fn(() => ({ case_id: "local-1" }));
    const tools = createTellegenTools(
      adapter({
        files: {
          exportFormats: [{ token: "matpower", label: "MATPOWER (.m)" }],
          exportCase,
          importCase,
        },
      }),
    );
    const exporter = tools.find((tool) => tool.name === "export_case")!;
    const importer = tools.find((tool) => tool.name === "import_case")!;
    expect(exporter.description).toContain("matpower (MATPOWER (.m))");
    expect(exporter.inputSchema).toMatchObject({
      properties: { format: { enum: ["matpower"] } },
    });
    expect(
      await exporter.execute({
        case_id: "c",
        expected_revision: "r1",
        format: "psse",
      }),
    ).toMatchObject({ ok: false, error: { code: "INVALID_INPUT" } });
    expect(exportCase).not.toHaveBeenCalled();
    expect(
      await exporter.execute({
        case_id: "c",
        expected_revision: "r1",
        format: "matpower",
      }),
    ).toEqual({ ok: true, data: { file_name: "case.m" } });
    expect(exportCase).toHaveBeenCalledWith(
      { caseId: "c", expectedRevision: "r1", format: "matpower" },
      expect.any(AbortSignal),
    );

    for (const bad of [
      { file_name: "case14", text: "x" },
      { file_name: "dir/case14.m", text: "x" },
      { file_name: "layer.geojson", text: "{}" },
      { file_name: "case.pwb", text: "x" },
      { file_name: "case14.m", text: "   " },
      { file_name: "case14.m", text: "x", activate: true },
    ])
      expect(await importer.execute(bad), JSON.stringify(bad)).toMatchObject({
        ok: false,
        error: { code: "INVALID_INPUT" },
      });
    expect(importCase).not.toHaveBeenCalled();
    expect(
      await importer.execute({ file_name: "CASE14.M", text: "mpc = struct;" }),
    ).toEqual({ ok: true, data: { case_id: "local-1" } });
    expect(importCase).toHaveBeenCalledWith(
      { fileName: "CASE14.M", text: "mpc = struct;", replaceDynamics: false },
      expect.any(AbortSignal),
    );
  });

  it("omits export_case when the host offers no formats", () => {
    const names = createTellegenTools(
      adapter({
        files: { exportFormats: [], exportCase: vi.fn(), importCase: vi.fn() },
      }),
    ).map((tool) => tool.name);
    expect(names).toContain("import_case");
    expect(names).not.toContain("export_case");
  });

  it("returns a definite success when abort arrives after focus commits", async () => {
    const controller = new AbortController();
    const focusNetwork = vi.fn(() => {
      controller.abort();
      return { focused: true };
    });
    const tool = createTellegenTools(adapter({ focusNetwork })).find(
      (candidate) => candidate.name === "focus_network",
    );
    if (!tool) throw new Error("focus tool missing");

    const response = await tool.execute(
      {
        case_id: "case9",
        target: { kind: "bus", element_id: "buses:1" },
      },
      { signal: controller.signal },
    );
    expect(response).toEqual({ ok: true, data: { focused: true } });
  });

  it("aborts and reports a bounded timeout", async () => {
    const observed: { signal: AbortSignal | null } = { signal: null };
    const inspectCase = vi.fn((_signal: AbortSignal) => {
      observed.signal = _signal;
      return new Promise<ToolPayload>(() => {});
    });
    const tool = createTellegenTools(adapter({ inspectCase }), {
      timeoutMs: 5,
    })[0];

    await expect(tool.execute({})).resolves.toMatchObject({
      ok: false,
      error: { code: "TIMEOUT" },
    });
    expect(observed.signal?.aborted).toBe(true);
    expect(DEFAULT_TOOL_TIMEOUT_MS).toBeGreaterThan(5);
  });

  it("reports tool lifecycle activity without exposing raw input", async () => {
    const events: unknown[] = [];
    const tool = createTellegenTools(adapter(), {
      onActivity: (event) => events.push(event),
    })[0];
    await tool.execute({}, { signal: signal() });
    expect(events).toMatchObject([
      { type: "started", toolName: "inspect_case" },
      { type: "finished", toolName: "inspect_case", response: { ok: true } },
    ]);
    expect(JSON.stringify(events)).not.toContain("input");
  });

  it("replaces oversized and unserializable output with bounded safe errors", async () => {
    const oversized = createTellegenTools(
      adapter({
        inspectCase: () => ({ content: "x".repeat(DEFAULT_OUTPUT_BUDGET) }),
      }),
    )[0];
    const response = await oversized.execute({}, { signal: signal() });
    expect(response).toMatchObject({
      ok: false,
      error: { code: "OUTPUT_TOO_LARGE" },
    });
    expect(JSON.stringify(response).length).toBeLessThanOrEqual(
      DEFAULT_OUTPUT_BUDGET,
    );

    const circular: Record<string, unknown> = {};
    circular.self = circular;
    const invalid = createTellegenTools(
      adapter({ inspectCase: () => circular as ToolPayload }),
    )[0];
    await expect(
      invalid.execute({}, { signal: signal() }),
    ).resolves.toMatchObject({
      ok: false,
      error: { code: "INVALID_OUTPUT" },
    });
  });

  it("never reports a completed mutation as an output-size failure", async () => {
    let committed = false;
    const update = createTellegenTools(
      adapter({
        updateCase: () => {
          committed = true;
          return { revision: "revision-2", detail: "x".repeat(1_500) };
        },
      }),
      { outputBudget: 256 },
    ).find((tool) => tool.name === "update_case")!;
    const response = await update.execute(
      {
        case_id: "case-1",
        expected_revision: "revision-1",
        demand: [{ bus_id: "buses:1", delta_mw: 5 }],
      },
      { signal: signal() },
    );
    expect(committed).toBe(true);
    expect(response).toMatchObject({
      ok: true,
      data: { revision: "revision-2", output_truncated: true },
    });
    expect(JSON.stringify(response).length).toBeLessThanOrEqual(256);
  });
});

describe("planning tool surface", () => {
  const capability = {
    proposeCapacityPlan: () => ({ proposal_id: "proposal-1" }),
    applyCapacityPlan: () => ({ applied: true }),
    planningAvailable: () => true,
    proposalAvailable: () => true,
    onAvailabilityChange: () => () => {},
  };

  it("classifies the planning tools honestly", () => {
    const groups = createTellegenPlanningTools(capability);
    const byName = new Map(
      [...groups.planning, ...groups.proposal].map((tool) => [tool.name, tool]),
    );
    expect(byName.get("propose_capacity_plan")?.annotations.readOnlyHint).toBe(
      false,
    );
    expect(byName.get("apply_capacity_plan")?.annotations.readOnlyHint).toBe(
      false,
    );
    expect([...byName.keys()].sort()).toEqual([
      "apply_capacity_plan",
      "propose_capacity_plan",
    ]);
    for (const tool of byName.values()) {
      expect(tool.annotations.untrustedContentHint).toBe(true);
      expect(tool.description.length).toBeLessThanOrEqual(500);
    }
  });

  it("rejects malformed propose_capacity_plan input before the adapter runs", async () => {
    const proposeCapacityPlan = vi.fn(() => ({}));
    const groups = createTellegenPlanningTools({
      ...capability,
      proposeCapacityPlan,
    });
    const tool = groups.planning.find(
      (entry) => entry.name === "propose_capacity_plan",
    )!;
    const run = (input: unknown) =>
      tool.execute(input as Record<string, unknown>, {
        signal: new AbortController().signal,
      });

    const base = {
      case_id: "case-1",
      expected_revision: "r-1",
      objective: {
        kind: "weighted_lmp",
        weights: [{ bus_id: "buses:1", weight: 1 }],
      },
      candidates: ["branches:0"],
      max_increase_per_branch_mw: 15,
      budget_mw: 20,
      increment_mw: 5,
      max_changed_lines: 2,
      exact_solve_budget: 6,
    };
    for (const bad of [
      { ...base, objective: { kind: "weighted_lmp", weights: [] } },
      {
        ...base,
        objective: {
          kind: "weighted_lmp",
          weights: [{ bus_id: "b", weight: Number.NaN }],
        },
      },
      { ...base, candidates: [] },
      { ...base, max_changed_lines: 2 },
      { ...base, increment_mw: 30 },
      { ...base, budget_mw: -1 },
      { ...base, surprise: true },
      {
        ...base,
        objective: {
          kind: "weighted_lmp",
          weights: [
            { bus_id: "buses:1", weight: 1 },
            { bus_id: "buses:1", weight: 2 },
          ],
        },
      },
    ]) {
      const response = await run(bad);
      expect(response.ok).toBe(false);
      if (!response.ok) expect(response.error.code).toBe("INVALID_INPUT");
    }
    expect(proposeCapacityPlan).not.toHaveBeenCalled();

    const good = await run({ ...base, max_changed_lines: 1 });
    expect(good.ok).toBe(true);
    expect(proposeCapacityPlan).toHaveBeenCalledTimes(1);
    const [input] = proposeCapacityPlan.mock.calls[0] as unknown[];
    expect(input).toMatchObject({
      caseId: "case-1",
      maxIncreasePerBranchMw: 15,
      incrementMw: 5,
      maxChangedLines: 1,
      exactSolveBudget: 6,
    });
  });

  it("returns bounded success receipts after oversized planning mutations", async () => {
    let staged = false;
    let applied = false;
    const escapedId = `branch-${'"\\n'.repeat(28)}`;
    const rows = Array.from({ length: 12 }, (_, index) => ({
      branch_id: `${escapedId}-${index}`,
      delta_mw: 5,
    }));
    const groups = createTellegenPlanningTools(
      {
        ...capability,
        proposeCapacityPlan: () => {
          staged = true;
          return {
            proposal_id: "proposal-1",
            revision: "revision-2",
            exact_solves: 14,
            proposal: rows,
          };
        },
        applyCapacityPlan: () => {
          applied = true;
          return {
            proposal_id: "proposal-1",
            revision: "revision-3",
            applied: rows,
            after: { detail: "x".repeat(1_500) },
          };
        },
      },
      { outputBudget: 256 },
    );
    const proposal = groups.planning[0];
    const proposed = await proposal.execute(
      {
        case_id: "case-1",
        expected_revision: "revision-1",
        objective: {
          kind: "weighted_lmp",
          weights: [{ bus_id: "buses:1", weight: 1 }],
        },
        candidates: Array.from(
          { length: 12 },
          (_, index) => `branches:${index}`,
        ),
        max_increase_per_branch_mw: 5,
        budget_mw: 60,
        increment_mw: 5,
        max_changed_lines: 12,
        exact_solve_budget: 14,
      },
      { signal: signal() },
    );
    expect(staged).toBe(true);
    expect(proposed).toMatchObject({
      ok: true,
      data: {
        proposal_id: "proposal-1",
        revision: "revision-2",
        output_truncated: true,
      },
    });
    expect(JSON.stringify(proposed).length).toBeLessThanOrEqual(256);

    const apply = groups.proposal[0];
    const committed = await apply.execute(
      {
        case_id: "case-1",
        expected_revision: "revision-2",
        proposal_id: "proposal-1",
      },
      { signal: signal() },
    );
    expect(applied).toBe(true);
    expect(committed).toMatchObject({
      ok: true,
      data: {
        proposal_id: "proposal-1",
        revision: "revision-3",
        applied_count: 12,
        output_truncated: true,
      },
    });
    expect(JSON.stringify(committed).length).toBeLessThanOrEqual(256);
  });
});

describe("persistent Study tool completion", () => {
  it("uses the host's generated schema and retains a saved result after cancellation", async () => {
    const cancel = new AbortController();
    const schema = {
      type: "object" as const,
      properties: { expected_revision: { type: "integer" } },
    };
    const tools = createTellegenStudyTools({
      inputSchema: () => schema,
      execute: async () => {
        cancel.abort();
        return {
          id: "s",
          revision: 3,
          experiment: "e",
          termination: "cancelled",
        };
      },
    });
    expect(tools).toHaveLength(9);
    expect(tools.every((tool) => tool.inputSchema === schema)).toBe(true);
    expect(tools.some((tool) => tool.name.includes("apply"))).toBe(false);
    const proposal = tools.find((tool) => tool.name === "propose_study")!;
    const response = await proposal.execute(
      { expected_revision: 2 },
      { signal: cancel.signal },
    );
    expect(response).toMatchObject({
      ok: true,
      data: { id: "s", revision: 3, experiment: "e", termination: "cancelled" },
    });
  });
  it("rejects oversized input before invoking the Study controller", async () => {
    const run = vi.fn();
    const tools = createTellegenStudyTools({
      inputSchema: () => ({ type: "object" }),
      execute: run,
    });
    const response = await tools[0].execute({ text: "x".repeat(1_048_576) });
    expect(response.ok).toBe(false);
    expect(run).not.toHaveBeenCalled();
  });
});

describe("case navigation capability", () => {
  it("registers and validates discovery and display selection only when implemented", async () => {
    const listCases = vi.fn((_input: import("./types.js").ListCasesInput) => ({
      cases: [],
      next_offset: null,
    }));
    const selectCase = vi.fn((input: import("./types.js").SelectCaseInput) => ({
      case_id: input.caseId,
      revision: "new",
    }));
    const tools = createTellegenTools(
      adapter({ cases: { listCases, selectCase } }),
    );
    const list = tools.find((t) => t.name === "list_cases")!;
    const select = tools.find((t) => t.name === "select_case")!;
    expect(list.annotations.readOnlyHint).toBe(true);
    expect(select.annotations.readOnlyHint).toBe(false);
    expect(await list.execute({})).toMatchObject({ ok: true });
    expect(listCases.mock.calls[0][0]).toEqual({ offset: 0, limit: 10 });
    expect(
      await select.execute({ case_id: "case-a", expected_revision: "old" }),
    ).toMatchObject({ ok: true, data: { case_id: "case-a" } });
    expect(selectCase.mock.calls[0][0]).toEqual({
      caseId: "case-a",
      expectedRevision: "old",
    });
    expect(await list.execute({ limit: 50 })).toMatchObject({
      ok: false,
      error: { code: "INVALID_INPUT" },
    });
    expect(
      await select.execute({ case_id: "case-a", approval: true }),
    ).toMatchObject({ ok: false, error: { code: "INVALID_INPUT" } });
  });
});

it("validates bounded multiconductor solves and forwards cancellation", async () => {
  const solve = vi.fn(() => ({ converged: true }));
  const tool = createTellegenTools(
    adapter({ solveMulticonductorPowerFlow: solve }),
  ).find((tool) => tool.name === "solve_multiconductor_pf")!;
  expect(tool).toBeDefined();
  expect(tool.name.length).toBeLessThanOrEqual(30);
  const rejected = await tool.execute({
    case_id: "mc",
    max_iterations: 100000,
  });
  expect(rejected).toMatchObject({ ok: false });
  expect(solve).not.toHaveBeenCalled();
  const result = await tool.execute({
    case_id: "mc",
    expected_revision: "mc:1:0",
  });
  expect(result).toMatchObject({ ok: true });
  expect(solve).toHaveBeenCalledWith(
    { caseId: "mc", expectedRevision: "mc:1:0", maxIterations: undefined },
    expect.any(AbortSignal),
  );
});

it("settings tools require revisions for writes, keep inspect read-only, and dispatch without an engine dependency", async () => {
  const settings = vi.fn(() => ({
    settings_revision: 2,
    selected: { damping: 0.8 },
  }));
  const tools = createTellegenTools(adapter({ settings }));
  const inspect = tools.find((t) => t.name === "inspect_settings")!;
  const update = tools.find((t) => t.name === "update_settings")!;
  expect(inspect.annotations.readOnlyHint).toBe(true);
  expect(update.annotations.readOnlyHint).toBe(false);
  await expect(
    update.execute({ patch: { damping: 0.8 } }),
  ).resolves.toMatchObject({ ok: false });
  expect(settings).not.toHaveBeenCalled();
  await expect(
    update.execute({
      case_id: "case",
      expected_revision: "r1",
      settings_revision: 1,
      patch: { damping: 0.8 },
    }),
  ).resolves.toMatchObject({ ok: true });
  expect(settings).toHaveBeenCalledWith(
    expect.objectContaining({
      action: "update",
      settingsRevision: 1,
      patch: { damping: 0.8 },
    }),
    expect.any(AbortSignal),
  );
  await expect(inspect.execute({ scope: "display" })).resolves.toMatchObject({
    ok: true,
  });
});

it("reports every tool's own title in its activity events", async () => {
  const events: TellegenToolActivityEvent[] = [];
  const tools = createTellegenTools(
    adapter({ settings: () => ({ settings_revision: 1 }) }),
    { onActivity: (event) => events.push(event) },
  );
  for (const tool of tools) await tool.execute({});
  for (const tool of tools) {
    const started = events.find(
      (event) => event.type === "started" && event.toolName === tool.name,
    );
    expect(started?.title).toBe(tool.title);
    expect(tool.title).toMatch(/^[A-Z]/);
  }
});
