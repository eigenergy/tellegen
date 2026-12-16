import { describe, expect, it, vi } from "vitest";
import { registerTellegenWebMcp } from "./register.js";
import { createTellegenTools, WATER_TOOL_NAMES } from "./tools.js";
import type {
  ModelContextLike,
  TellegenWaterAdapter,
  TellegenWebMcpAdapter,
} from "./types.js";
import {
  validateQueryWater,
  validateScheduleWater,
  validateInspectWater,
} from "./validation.js";

const base: TellegenWebMcpAdapter = {
  inspectCase: () => ({}),
  queryNetwork: () => ({}),
  analyzeSensitivity: () => ({}),
  focusNetwork: () => ({}),
  previewCaseUpdate: () => ({}),
  updateCase: () => ({}),
  resetCase: () => ({}),
};

function waterAdapter(available: () => boolean): TellegenWaterAdapter & {
  listeners: Set<() => void>;
} {
  const listeners = new Set<() => void>();
  return {
    listeners,
    available,
    onAvailabilityChange(listener) {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    inspect: (input) => ({ case_id: input.caseId ?? "water-1" }),
    query: (input) => ({ rows: [], sort_by: input.sortBy ?? null }),
    simulate: () => ({ status: "done" }),
    schedule: (input) => ({ minimize: input.minimize }),
    select: (input) => ({ selected: input.elementId }),
  };
}

const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

describe("water tool registration", () => {
  it("registers the water tools only while water is available", async () => {
    let available = false;
    const registrations = new Map<string, AbortSignal>();
    const context: ModelContextLike = {
      async registerTool(tool, options) {
        registrations.set(tool.name, options?.signal as AbortSignal);
      },
    };
    const live = () =>
      [...registrations.entries()]
        .filter(([, s]) => !s.aborted)
        .map(([n]) => n);
    const water = waterAdapter(() => available);
    const handle = await registerTellegenWebMcp(context, { ...base, water });
    expect(live().filter((n) => WATER_TOOL_NAMES.includes(n))).toEqual([]);
    expect(handle.toolNames).toHaveLength(7);

    available = true;
    for (const l of water.listeners) l();
    await settle();
    expect(live()).toEqual(expect.arrayContaining([...WATER_TOOL_NAMES]));
    expect(handle.toolNames).toHaveLength(7 + WATER_TOOL_NAMES.length);

    available = false;
    for (const l of water.listeners) l();
    await settle();
    expect(live().filter((n) => WATER_TOOL_NAMES.includes(n))).toEqual([]);
    handle.dispose();
    expect(water.listeners.size).toBe(0);
  });

  it("passes validated, camel-cased input to the adapter", async () => {
    const water = waterAdapter(() => true);
    const schedule = vi.spyOn(water, "schedule");
    const tools = createTellegenTools({ ...base, water });
    const tool = tools.find((t) => t.name === "optimize_pump_schedule")!;
    const response = await tool.execute({
      case_id: "water-1",
      minimize: "cost",
      variable_speed_pumps: [{ pump: "9", min: 0.5, max: 1.2 }],
    });
    expect(response).toEqual({ ok: true, data: { minimize: "cost" } });
    expect(schedule.mock.calls[0]![0]).toEqual({
      caseId: "water-1",
      variableSpeedPumps: [{ pump: "9", min: 0.5, max: 1.2 }],
      minimize: "cost",
      minPressureM: 0,
      tanksRecover: true,
      formulation: "nc",
      lowerBound: true,
    });
    const bad = await tool.execute({ case_id: "water-1", formulation: "milp" });
    expect(bad.ok).toBe(false);
  });
});

describe("water validation", () => {
  it("defaults a query and keeps sorts to the element kind", () => {
    expect(
      validateQueryWater({ case_id: "w", element_kind: "node" }),
    ).toMatchObject({ direction: "desc", limit: 5 });
    expect(() =>
      validateQueryWater({
        case_id: "w",
        element_kind: "node",
        sort_by: "flow_lps",
      }),
    ).toThrow("sort_by for nodes");
    expect(() =>
      validateQueryWater({
        case_id: "w",
        element_kind: "link",
        kinds: ["junction"],
      }),
    ).toThrow("kinds[0]");
    expect(() =>
      validateQueryWater({ case_id: "w", element_kind: "node", time_h: -1 }),
    ).toThrow("time_h");
  });

  it("rejects duplicate speed limits for a single pump", () => {
    const range = { pump: "9", min: 0.5, max: 1.2 };
    expect(() =>
      validateScheduleWater({
        case_id: "water-1",
        variable_speed_pumps: [range, range],
      }),
    ).toThrow("Specify each pump only once");
  });

  it.each([
    { minimize: null },
    { formulation: null },
    { variable_speed_pumps: [{ pump: "9", min: 0, max: 1 }] },
  ])("rejects unsupported schedule options %j", (options) => {
    expect(() => validateScheduleWater({ case_id: "water-1", ...options })).toThrow();
  });

  it("checks speed ranges and accepts an empty inspect", () => {
    expect(() =>
      validateScheduleWater({
        case_id: "w",
        variable_speed_pumps: [{ pump: "9", min: 1.3, max: 1.2 }],
      }),
    ).toThrow("min <= max");
    expect(validateInspectWater({})).toEqual({});
    expect(validateInspectWater(undefined)).toEqual({});
  });
});
