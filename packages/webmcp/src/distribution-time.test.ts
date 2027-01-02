import { describe, expect, it, vi } from "vitest";
import { registerTellegenHost, registerTellegenWebMcp } from "./register.js";
import { responseSchema, schemaErrors } from "./output.js";
import { createTellegenTools, DISTRIBUTION_TIME_TOOL_NAMES } from "./tools.js";
import type {
  TellegenDistributionTimeAdapter,
  TellegenWebMcpAdapter,
} from "./types.js";
import {
  validateQueryDistributionTime,
  validateSimulateDistributionTime,
} from "./validation.js";

const base = { case_id: "f", expected_revision: "mc:f:1" };

function setup(on = true) {
  let listener = () => {};
  const time = {
    available: () => on,
    onAvailabilityChange: (changed: () => void) => {
      listener = changed;
      return () => {};
    },
    simulate: vi.fn(() => ({ status: "finished", completed_steps: 288 })),
    query: vi.fn(() => ({ status: "finished", rows: [] })),
  } satisfies TellegenDistributionTimeAdapter;
  const tools = new Map<string, AbortSignal>();
  const context = {
    registerTool(tool: { name: string }, options?: { signal?: AbortSignal }) {
      tools.set(tool.name, options!.signal!);
    },
  };
  return {
    time,
    context,
    adapter: { distributionTime: time } as unknown as TellegenWebMcpAdapter,
    live: () => [...tools].filter(([, s]) => !s.aborted).map(([name]) => name),
    turn(value: boolean) {
      on = value;
      listener();
    },
  };
}

describe("distribution time simulation tools", () => {
  it("come and go with the setting", async () => {
    const { adapter, context, live, turn } = setup(false);
    const ours = () =>
      live().filter((n) => DISTRIBUTION_TIME_TOOL_NAMES.includes(n));
    const handle = await registerTellegenWebMcp(context as never, adapter);
    expect(ours()).toEqual([]);
    turn(true);
    await vi.waitFor(() =>
      expect(ours()).toEqual([...DISTRIBUTION_TIME_TOOL_NAMES]),
    );
    turn(false);
    await vi.waitFor(() => expect(ours()).toEqual([]));
    handle.dispose();
  });

  it("can be selected by a host", async () => {
    const { adapter, context, live } = setup();
    const handle = await registerTellegenHost(context as never, {
      adapter,
      builtins: ["query_distribution_time"],
      authorize: (request) => request.signal,
    });
    await vi.waitFor(() => expect(live()).toEqual(["query_distribution_time"]));
    handle.dispose();
  });

  it("pass validated input on and answer within their schemas", async () => {
    const { adapter, time } = setup();
    const tools = createTellegenTools(adapter);
    const call = (name: string, input: unknown) =>
      tools.find((t) => t.name === name)!.execute(input as never);
    const ran = await call("simulate_distribution_time", {
      ...base,
      max_steps: 12,
    });
    expect(time.simulate).toHaveBeenCalledWith(
      expect.objectContaining({
        caseId: "f",
        maxSteps: 12,
        lowerLimitPu: undefined,
      }),
      expect.anything(),
    );
    expect(
      schemaErrors(responseSchema("simulate_distribution_time"), ran),
    ).toEqual([]);
    await call("query_distribution_time", {
      case_id: "f",
      bus_ids: ["b1"],
      time_s: 300,
    });
    expect(time.query).toHaveBeenCalledWith(
      expect.objectContaining({ busIds: ["b1"], timeS: 300, limit: 5 }),
      expect.anything(),
    );
  });

  it.each([
    [{ max_steps: 0 }, /max_steps/],
    [{ lower_limit_pu: 95 }, /per unit/],
    [{ lower_limit_pu: 1.05, upper_limit_pu: 0.95 }, /below/],
    [{ controls_off: "yes" }, /boolean/],
    [{ steps: 3 }, /unknown field/],
  ])("refuse to simulate with %j", (patch, message) => {
    expect(() =>
      validateSimulateDistributionTime({ ...base, ...patch }),
    ).toThrow(message);
  });

  it.each([
    [{ bus_ids: [] }, /1 to 10/],
    [{ sort_by: "price" }, /sort_by/],
    [{ time_s: -1 }, /time_s/],
    [{ limit: 11 }, /limit/],
  ])("refuse to query with %j", (patch, message) => {
    expect(() =>
      validateQueryDistributionTime({ case_id: "f", ...patch }),
    ).toThrow(message);
  });
});
