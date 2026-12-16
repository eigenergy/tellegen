import { existsSync, readFileSync } from "node:fs";
import { afterEach, expect, it, vi } from "vitest";
import { validateApiResult } from "../src/result-validation.js";
import type {
  AcOpfWorkerRequest,
  AcOpfWorkerResponse,
} from "../src/acopf-protocol.js";
import {
  inspectMcOpf,
  probeMcOpfWorker,
  releaseAcOpfWorker,
  solveAcOpfModuleControlled,
  solveMcOpf,
  type AcOpfWorkerFactory,
  type McOpfRequest,
  type SolveEvent,
} from "../src/index.js";
import { validateDispatch } from "../src/mc-opf-validation.js";
import { ingest_case, initSync } from "../src/wasm-pkg/tellegen.js";

const root = new URL("../../../", import.meta.url);
const reactor = new URL(
  "target/experimental-acopf/tellegen_acopf_wasi.wasm",
  root,
);
afterEach(() => {
  releaseAcOpfWorker();
  vi.unstubAllGlobals();
});

// The optional WASI asset is built in website CI. Exercise its actual worker
// handler, using local bytes as fetch responses even in a Node test runner.
it.runIf(existsSync(reactor))(
  "solves the same feeder two ways and keeps balanced OPF available",
  async () => {
    vi.stubGlobal(
      "fetch",
      async () =>
        new Response(new Uint8Array(readFileSync(reactor)), {
          headers: { "Content-Type": "application/wasm" },
        }),
    );
    vi.stubGlobal("onmessage", null);
    vi.stubGlobal("postMessage", (data: AcOpfWorkerResponse) => {
      bridge.onmessage?.({ data } as MessageEvent<AcOpfWorkerResponse>);
    });
    await import("../src/acopf-worker.js");
    const deliver = globalThis.onmessage as unknown as (
      event: MessageEvent<AcOpfWorkerRequest>,
    ) => Promise<void>;
    const bridge: ReturnType<AcOpfWorkerFactory> = {
      onmessage: null,
      onerror: null,
      onmessageerror: null,
      postMessage(data: AcOpfWorkerRequest) {
        void deliver({ data } as MessageEvent<AcOpfWorkerRequest>);
      },
      terminate() {},
    };
    const workerFactory = () => bridge;
    const url = "local";
    expect(await probeMcOpfWorker(url, workerFactory)).toBe(true);
    const input = readFileSync(
      new URL("crates/tellegen-acopf-wasi/tests/fixtures/harbor.pio.json", root),
      "utf8",
    );
    const events: SolveEvent[] = [];
    const controls = {
      workerFactory,
      onProgress: (event: SolveEvent) => events.push(event),
    };
    const inventory = await inspectMcOpf(url, input, controls);
    expect(inventory.default_objective).toBe("source_import");
    const dispatch = {
      controls: [
        {
          target: inventory.channels[0].target,
          active_w: [75, 1100] as [number, number],
          reactive_var: [0, 0] as [number, number],
        },
      ],
    };
    const linear = await solveMcOpf(
      url,
      input,
      { calculation: "mc_linear_opf", dispatch },
      controls,
    );
    expect(linear.status).toBe("linear_estimate");
    await expect(validateApiResult("distribution_report", linear)).rejects.toThrow(
      "Invalid engine distribution_report result",
    );
    expect(linear.objective_value).toBeCloseTo(1.1, 7);
    expect(linear.checked?.source_kw).toBeCloseTo(1.113106688, 6);
    expect(events.some((e) => e.event === "iteration")).toBe(true);
    events.length = 0;
    const refine: McOpfRequest = {
      calculation: "mc_ac_opf",
      dispatch,
      options: { start: "refine", options: { collect_duals: true } },
    };
    const ac = await solveMcOpf(url, input, refine, controls);
    expect(ac.status).toBe("nonlinear_solution");
    expect(ac.objective_value).toBeCloseTo(1.113106688, 6);
    expect(events.some((e) => e.event === "iteration")).toBe(true);
    expect(ac.marginal_status).toBe("conditional");
    const stopped = await solveMcOpf(
      url,
      input,
      {
        calculation: "mc_ac_opf",
        dispatch,
        options: { solver: { max_iterations: 1 } },
      },
      controls,
    );
    expect(stopped.status).toBe("stopped");
    expect(stopped.objective_value).toBeNull();
    expect(stopped.checked).toBeNull();

    await expect(
      validateDispatch({ ...ac, marginal_status: "rank_deficient" }, refine),
    ).rejects.toThrow(/marginal/);
    await expect(
      validateDispatch(
        { ...ac, check_error: { code: "internal", message: "failed" } },
        refine,
      ),
    ).rejects.toThrow(/measurement/);
    await expect(
      validateDispatch({ ...ac, objective_value: null }, refine),
    ).rejects.toThrow(/stop/);
    await expect(
      validateDispatch({ ...ac, setpoints: [] }, refine),
    ).rejects.toThrow(/channel/);
    await expect(
      solveMcOpf(
        url,
        input,
        { calculation: "mc_linear_opf", options: { tolerance: 0 } },
        controls,
      ),
    ).rejects.toMatchObject({ code: "out_of_range" });

    const disconnected = JSON.parse(input);
    const network = disconnected.value.data;
    network.buses.push({ ...network.buses[0], id: "islet" });
    network.generators.push({
      ...network.generators[0],
      bus: "islet",
      name: "offshore",
    });
    const isolated = JSON.stringify(disconnected);
    const scoped = await inspectMcOpf(url, isolated, controls);
    expect(scoped.selection_required).toBe(true);
    expect(scoped.channels).toHaveLength(1);
    expect(scoped.scope?.excluded_bus_count).toBe(1);
    await expect(solveMcOpf(url, isolated, refine, controls)).rejects.toThrow(
      /energized_only/,
    );
    const selected = await solveMcOpf(
      url,
      isolated,
      { ...refine, energized_only: true },
      controls,
    );
    expect(selected.scope).toEqual(scoped.scope);
    expect(selected.point.nodes).toHaveLength(2);

    initSync({
      module: readFileSync(
        new URL("../src/wasm-pkg/tellegen_bg.wasm", import.meta.url),
      ),
    });
    const { module_json } = JSON.parse(
      ingest_case(
        readFileSync(new URL("validation/evidence/studies/case3.m", root)),
        "matpower",
      ),
    );
    const balanced = await solveAcOpfModuleControlled(url, module_json, {
      workerFactory,
    });
    expect(balanced.kind).toBe("solved");
  },
);
