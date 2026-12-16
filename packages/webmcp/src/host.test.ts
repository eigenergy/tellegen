import { describe, expect, it, vi } from "vitest";
import {
  registerDocumentTellegenWebMcp,
  registerTellegenHost,
  registerTellegenWebMcp,
  schemaErrors,
  TellegenToolError,
  type ModelContextLike,
  type TellegenAuthorizationRequest,
  type TellegenHostOptions,
  type TellegenHostTool,
  type TellegenToolActivityEvent,
  type TellegenToolDefinition,
  type TellegenWebMcpAdapter,
  type ToolPayload,
} from "./index.js";

function pending<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((finish) => {
    resolve = finish;
  });
  return { promise, resolve };
}

function browser() {
  const all: TellegenToolDefinition[] = [];
  const live = new Map<string, TellegenToolDefinition>();
  const context: ModelContextLike = {
    async registerTool(tool, options) {
      all.push(tool);
      if (live.has(tool.name)) throw new DOMException("duplicate", "InvalidStateError");
      live.set(tool.name, tool);
      options!.signal!.addEventListener("abort", () => live.delete(tool.name));
    },
  };
  return { all, live, context };
}

const object = (properties: Record<string, unknown>) => ({
  type: "object",
  properties,
  required: Object.keys(properties),
  additionalProperties: false,
});
const custom: TellegenHostTool = {
  name: "load_total",
  description: "Sum selected loads.",
  annotations: { readOnlyHint: true },
  inputSchema: object({ ids: { type: "array", minItems: 1, items: { type: "integer", minimum: 1 } } }),
  dataSchema: object({ mw: { type: "number" } }),
  run: () => ({ mw: 12 }),
};
const allowed = new AbortController().signal;
const baseAdapter = {
  inspectCase: vi.fn(), queryNetwork: vi.fn(), analyzeSensitivity: vi.fn(),
  focusNetwork: vi.fn(), previewCaseUpdate: vi.fn(), updateCase: vi.fn(), resetCase: vi.fn(),
} satisfies TellegenWebMcpAdapter;

async function setup(options: Partial<TellegenHostOptions> = {}) {
  const fake = browser();
  const handle = await registerTellegenHost(fake.context, {
    builtins: [],
    customTools: [custom],
    authorize: () => allowed,
    ...options,
  });
  return { ...fake, handle, call: fake.live.get(custom.name)!.execute };
}

const error = (code: string) => ({ ok: false, error: { code } });
const denied = error("APPROVAL_REQUIRED");
const cancelled = error("CANCELLED");

describe("explicit host selection", () => {
  it("publishes only selected tools and validates custom results against the advertised schema", async () => {
    const { live, handle } = await setup({
      adapter: {
        inspectCase: () => ({ case_id: "public" }), resetCase: vi.fn(),
        get files(): never { throw Error("Unselected capability"); },
      },
      builtins: ["inspect_case"],
    });
    expect(handle.toolNames).toEqual(["inspect_case", "load_total"]);
    const tool = live.get("load_total")!;
    expect(tool.annotations).toEqual({ readOnlyHint: true, untrustedContentHint: true });
    const result = await tool.execute({ ids: [1] });
    expect(result).toEqual({ ok: true, data: { mw: 12 } });
    expect(schemaErrors(tool.outputSchema, result)).toEqual([]);
    handle.dispose();
    handle.dispose();
    expect(handle.toolNames).toEqual([]);
    expect(live.size).toBe(0);
    await expect(tool.execute({ ids: [1] })).resolves.toMatchObject(cancelled);
    expect(await registerTellegenHost(null, { builtins: [], authorize: () => false })).toMatchObject({
      supported: false,
      toolNames: [],
    });
  });

  it("uses partial case and file adapters with their original receivers", async () => {
    class Files {
      #id = "new";
      importCase() { return { case_id: this.#id }; }
      get exportFormats(): never { throw Error("Unselected export"); }
    }
    const { live, handle } = await setup({
      builtins: ["import_case", "list_cases"],
      adapter: { files: new Files(), cases: { listCases: () => ({ total: 1 }) } },
    });
    const result = await live.get("import_case")!.execute({ file_name: "a.json", text: "{}" });
    expect(result).toEqual({ ok: true, data: { case_id: "new" } });
    expect(await live.get("list_cases")!.execute({})).toMatchObject({ data: { total: 1 } });
    handle.dispose();
  });

  it("preflights malformed and duplicate definitions before registering anything", async () => {
    const fake = browser();
    const overrides = [
      { customTools: [custom, custom] },
      { builtins: ["inspect_case", "inspect_case"] },
      { builtins: ["query_network"] },
      { builtins: ["unknown"] },
      { authorize: undefined },
      { builtins: undefined },
      { builtins: ["inspect_study"], adapter: { studies: { execute: vi.fn(), inputSchema: () => ({ type: "bad" }) } } },
      ...[["json", "json"], [""], ["a b"], [42]].map(tokens => ({
        builtins: ["export_case"],
        adapter: { files: { exportCase: vi.fn(), exportFormats: tokens.map(token => ({ token, label: "JSON" })) } },
      })),
      ...[
        { name: "reset_case" },
        { name: "invalid name" },
        { annotations: {} },
        { inputSchema: { type: "string" } },
        { dataSchema: object({ mw: { type: "float" } }) },
        { inputSchema: object({ a: { $ref: "http://example.invalid" } }) },
        { inputSchema: object({ a: { pattern: "[" } }) },
        { inputSchema: object({ a: { required: ["a", "a"] } }) },
        { dataSchema: object({ mw: { maximum: Infinity } }) },
      ].map((change) => ({ customTools: [{ ...custom, ...change }] })),
    ];
    for (const override of overrides)
      await expect(
        registerTellegenHost(fake.context, {
          builtins: ["inspect_case"],
          adapter: { inspectCase: () => ({}) },
          authorize: () => allowed,
          ...override,
        } as TellegenHostOptions),
      ).rejects.toMatchObject({ code: "INVALID_CONFIGURATION" });
    expect(fake.all).toEqual([]);
  });

  it("rejects undeclared, inherited and malformed arguments before policy or adapter access", async () => {
    const authorize = vi.fn(() => allowed);
    const run = vi.fn(custom.run);
    const { call } = await setup({ authorize, customTools: [{ ...custom, run }] });
    for (const input of [
      {},
      { ids: [0] },
      { ids: [NaN] },
      { ids: [] },
      { ids: [1], extra: undefined },
      { ids: [1], constructor: 1 },
      Object.create({ ids: [1] }),
      JSON.parse('{"ids":[1],"__proto__":42}'),
    ])
      await expect(call(input)).resolves.toMatchObject(error("INVALID_INPUT"));
    expect(authorize).not.toHaveBeenCalled();
    expect(run).not.toHaveBeenCalled();
  });

  it("bounds serialized success and errors, including schema mismatches and non-JSON data", async () => {
    const run = vi
      .fn(custom.run)
      .mockReturnValueOnce({ mw: "bad" })
      .mockReturnValueOnce({ mw: NaN })
      .mockReturnValueOnce({ mw: 1, private: "x" })
      .mockReturnValueOnce({ mw: "x".repeat(400) })
      .mockRejectedValueOnce(new TellegenToolError(undefined as unknown as string, "oops"))
      .mockRejectedValueOnce(new TellegenToolError(42 as unknown as string, "oops"))
      .mockRejectedValueOnce(Object.assign(new Error(), { message: 42 }))
      .mockImplementationOnce(() => {
        throw new Error("x".repeat(500));
      });
    const { call } = await setup({ customTools: [{ ...custom, run }], outputBudget: 256 });
    for (const code of [
      "INVALID_OUTPUT",
      "INVALID_OUTPUT",
      "INVALID_OUTPUT",
      "OUTPUT_TOO_LARGE",
      "TOOL_FAILED",
      "TOOL_FAILED",
      "TOOL_FAILED",
      "OUTPUT_TOO_LARGE",
    ]) {
      const result = await call({ ids: [1] });
      expect(result).toMatchObject(error(code));
      expect(JSON.stringify(result).length).toBeLessThanOrEqual(256);
    }
  });

  it("counts Unicode code points for custom input and output lengths", async () => {
    const inputSchema = object({ label: { type: "string", maxLength: 1 } });
    const dataSchema = object({ label: { type: "string", minLength: 2 } });
    const { call } = await setup({ customTools: [{ ...custom, inputSchema, dataSchema, run: () => ({ label: "💡" }) }] });
    await expect(call({ label: "💡" })).resolves.toMatchObject(error("INVALID_OUTPUT"));
    await expect(call({ label: "💡a" })).resolves.toMatchObject(error("INVALID_INPUT"));
  });
});

describe("grant identity and cancellation", () => {
  it("checks one immutable request twice, even when the caller changes it during confirmation", async () => {
    const approval = pending<AbortSignal>();
    const requests: TellegenAuthorizationRequest[] = [];
    const run = vi.fn(custom.run);
    const { call } = await setup({
      authorize(request) {
        requests.push(request);
        return approval.promise;
      },
      customTools: [{ ...custom, run }],
    });
    const args = { ids: [1] };
    const result = call(args);
    expect(run).not.toHaveBeenCalled();
    args.ids[0] = 99;
    approval.resolve(allowed);
    expect(await result).toMatchObject({ ok: true });
    expect(requests.map((r) => r.phase)).toEqual(["start", "finish"]);
    expect(requests[0].input).toBe(requests[1].input);
    expect(requests[0].signal).toBe(requests[1].signal);
    expect(Object.isFrozen(requests[0].input.ids)).toBe(true);
    expect(run).toHaveBeenCalledWith({ ids: [1] }, requests[0].signal);
  });

  it("never runs the adapter on refusal, a thrown policy or an expired grant", async () => {
    const run = vi.fn(custom.run);
    const authorize = vi
      .fn<NonNullable<TellegenHostOptions["authorize"]>>()
      .mockReturnValueOnce(false)
      .mockReturnValueOnce(null)
      .mockReturnValueOnce(AbortSignal.abort())
      .mockRejectedValueOnce(new Error("private detail"));
    const { call } = await setup({ authorize, customTools: [{ ...custom, run }] });
    for (let i = 0; i < 4; i++) {
      const result = await call({ ids: [1] });
      expect(result).toMatchObject(denied);
      expect(JSON.stringify(result)).not.toContain("private");
    }
    expect(run).not.toHaveBeenCalled();
  });

  it("withholds successes, failures and journal input if the grant changes before return", async () => {
    const events: TellegenToolActivityEvent[] = [];
    const run = vi.fn(custom.run).mockImplementationOnce(() => {
      throw new Error("hidden");
    });
    const { call } = await setup({
      authorize: ({ phase }) => (phase === "start" ? allowed : new AbortController().signal),
      onActivity: (e) => events.push(e),
      recordValidatedInput: true,
      customTools: [{ ...custom, run }],
    });
    for (let i = 0; i < 2; i++) await expect(call({ ids: [1] })).resolves.toMatchObject(denied);
    expect(JSON.stringify(events)).not.toMatch(/hidden|ids|mw/);
    expect(events.at(-1)).toMatchObject({ type: "finished", response: denied });
  });

  it("revokes a pending built-in without waiting for a late reply and permits a fresh grant", async () => {
    let grant = new AbortController();
    grant.signal.addEventListener("abort", e => e.stopImmediatePropagation());
    const started = pending<AbortSignal>();
    const work = pending<ToolPayload>();
    const inspectCase = vi
      .fn<(signal: AbortSignal) => Promise<ToolPayload>>()
      .mockImplementationOnce((signal) => {
        started.resolve(signal);
        return work.promise;
      })
      .mockResolvedValue({ case_id: "new" });
    const { live } = await setup({
      builtins: ["inspect_case"],
      adapter: { inspectCase },
      authorize: () => grant.signal,
    });
    const inspect = live.get("inspect_case")!;
    const old = inspect.execute({});
    const signal = await started.promise;
    grant.abort("private");
    grant = new AbortController();
    expect(signal.aborted).toBe(true);
    await expect(old).resolves.toMatchObject(denied);
    work.resolve({ case_id: "old" });
    expect(await inspect.execute({})).toMatchObject({ data: { case_id: "new" } });
  });

  it("stops stalled authorization on caller abort, timeout or host teardown", async () => {
    const run = vi.fn(custom.run);
    const { call, handle } = await setup({
      authorize: () => new Promise(() => {}),
      timeoutMs: 10,
      customTools: [{ ...custom, run }],
    });
    const caller = new AbortController();
    const first = call({ ids: [1] }, { signal: caller.signal });
    caller.abort("private");
    await expect(first).resolves.toMatchObject(cancelled);
    await expect(call({ ids: [1] })).resolves.toMatchObject(error("TIMEOUT"));
    const last = call({ ids: [1] });
    handle.dispose();
    await expect(last).resolves.toMatchObject(cancelled);
    expect(run).not.toHaveBeenCalled();
  });

  it("protects the full document helper, including late adapter errors and retained descriptors", async () => {
    const { context, live } = browser();
    const grant = new AbortController();
    const started = pending<void>();
    const work = pending<ToolPayload>();
    const inspectCase = vi.fn(() => {
      started.resolve();
      return work.promise;
    });
    const adapter = { ...baseAdapter, inspectCase };
    const handle = await registerDocumentTellegenWebMcp(
      { modelContext: context } as unknown as Document,
      adapter,
      { authorize: () => grant.signal, debugTool: true },
    );
    const inspect = live.get("inspect_case")!;
    const call = inspect.execute({});
    await started.promise;
    grant.abort();
    work.resolve({ case_id: "private" });
    await expect(call).resolves.toMatchObject(denied);
    await expect(live.get("inspect_webmcp_registration")!.execute({})).resolves.toMatchObject(denied);
    handle.dispose();
    await expect(inspect.execute({})).resolves.toMatchObject(cancelled);
    expect(inspectCase).toHaveBeenCalledTimes(1);
  });
});

describe("registration ownership", () => {
  it.each(["selected", "full", "large", "malformed", "changed"])("protects Apply's receipt and cancels competing approval (%s)", async (mode) => {
    const { context, live } = browser();
    let active = true, pulse!: () => void, prompt!: AbortSignal;
    const receipt = { revision: "r2", undo_job_id: "undo" };
    const planning = {
      planningAvailable: () => true, proposalAvailable: () => active,
      onAvailabilityChange(fn: () => void) { pulse = fn; return () => {}; },
      applyCapacityPlan: vi.fn(() => {
        active = false;
        pulse();
        if (mode === "large") return { ...receipt, proposal_id: "x".repeat(220) };
        if (mode === "malformed") return { ...receipt, detail: NaN };
        return receipt;
      }),
    };
    const authorize = vi.fn<TellegenHostOptions["authorize"]>(({ phase }) =>
      phase === "finish" && mode === "changed" ? new AbortController().signal : allowed)
      .mockImplementationOnce(({ signal }) => { prompt = signal; return new Promise(() => {}); });
    const handle = mode !== "full"
      ? await registerTellegenHost(context, { builtins: ["apply_capacity_plan"], adapter: { planning }, authorize, outputBudget: 256 })
      : await registerTellegenWebMcp(context, {
          ...baseAdapter, planning: { ...planning, proposeCapacityPlan: vi.fn() },
        }, { authorize });
    const apply = live.get("apply_capacity_plan")!;
    const args = { case_id: "c", expected_revision: "r1", proposal_id: "p" };
    const blocked = apply.execute(args);
    const data = mode === "large" || mode === "malformed"
      ? { ...receipt, completed: true, output_truncated: true } : receipt;
    expect(await apply.execute(args)).toMatchObject(mode === "changed" ? denied : { ok: true, data });
    expect(prompt.aborted).toBe(true);
    await expect(blocked).resolves.toMatchObject(cancelled);
    await expect(apply.execute(args)).resolves.toMatchObject(cancelled);
    expect(planning.applyCapacityPlan).toHaveBeenCalledOnce();
    expect(authorize.mock.calls.map(([r]) => r.phase)).toEqual(["start", "start", "finish"]);
    handle.dispose();
  });

  it("rolls back a partial batch without disturbing the original owner of a duplicate name", async () => {
    const fake = browser();
    const first = await registerTellegenHost(fake.context, {
      builtins: [],
      authorize: () => allowed,
      customTools: [custom],
    });
    const inspectCase = vi.fn(() => ({}));
    const before = fake.context.registerTool;
    fake.context.registerTool = async (tool, options) => {
      await before(tool, options);
      await expect(tool.execute({})).resolves.toMatchObject(cancelled);
    };
    await expect(
      registerTellegenHost(fake.context, {
        builtins: ["inspect_case"],
        adapter: { inspectCase },
        authorize: () => allowed,
        customTools: [custom],
      }),
    ).rejects.toMatchObject({ toolName: "load_total", reason: "InvalidStateError" });
    expect([...fake.live.keys()]).toEqual(["load_total"]);
    await expect(fake.all[1].execute({})).resolves.toMatchObject(cancelled);
    expect(inspectCase).not.toHaveBeenCalled();
    first.dispose();
  });

  it("skips pre-aborted setup and interrupts a stalled registerTool before the next tool", async () => {
    const fake = browser();
    const before = fake.context.registerTool;
    const controller = new AbortController();
    const blocked = pending<void>();
    const options: TellegenHostOptions = {
      builtins: ["inspect_case"],
      adapter: { inspectCase: () => ({}) },
      customTools: [custom],
      authorize: () => allowed,
      signal: controller.signal,
    };
    fake.context.registerTool = async (tool, options) => {
      await before(tool, options);
      await blocked.promise;
    };
    const setup = registerTellegenHost(fake.context, options);
    controller.abort();
    expect((await setup).toolNames).toEqual([]);
    expect((await registerTellegenHost(fake.context, options)).toolNames).toEqual([]);
    expect(fake.live.size).toBe(0);
    expect(fake.all).toHaveLength(1);
    blocked.resolve();
    await expect(fake.all[0].execute({})).resolves.toMatchObject(cancelled);
  });

  it("withdraws dynamic descriptors during registration and never revives a retained copy", async () => {
    let enabled = true;
    let pulse!: () => void;
    const remove = vi.fn();
    const fake = browser();
    const before = fake.context.registerTool;
    const blocked = pending<void>();
    const started = pending<void>();
    fake.context.registerTool = async (tool, options) => {
      await before(tool, options);
      if (fake.all.length === 1) {
        started.resolve();
        await blocked.promise;
      }
    };
    const attached = registerTellegenHost(fake.context, {
      builtins: ["simulate_dynamics"],
      onToolsChange() { throw Error("Observer failure"); },
      authorize: () => allowed,
      adapter: {
        simulateDynamics: vi.fn(),
        dynamicsAvailable: () => enabled,
        onDynamicsAvailabilityChange: (listener) => {
          pulse = listener;
          return remove;
        },
      },
    });
    await started.promise;
    enabled = false;
    pulse();
    const handle = await attached;
    expect(handle.toolNames).toEqual([]);
    enabled = true;
    pulse();
    pulse();
    blocked.resolve();
    await vi.waitFor(() => expect(handle.toolNames).toEqual(["simulate_dynamics"]));
    expect(fake.all).toHaveLength(2);
    await expect(fake.all[0].execute({})).resolves.toMatchObject(cancelled);
    await expect(fake.all[1].execute({})).resolves.toMatchObject(error("INVALID_INPUT"));
    handle.dispose();
    pulse();
    expect(remove).toHaveBeenCalledTimes(1);
    expect(fake.live.size).toBe(0);
  });
});

it("checks only selected Study schemas and applies the host timeout to the handler", async () => {
  const inputSchema = vi.fn(() => object({ evidence: true, entries: { type: "array", items: false } }));
  const execute = vi.fn(() => new Promise<ToolPayload>(() => {}));
  const { live, handle } = await setup({
    builtins: ["inspect_study"],
    adapter: { studies: { inputSchema, execute } },
    timeoutMs: 10,
  });
  expect(inputSchema).toHaveBeenCalledExactlyOnceWith("inspect_study");
  const inspect = live.get("inspect_study")!;
  await expect(inspect.execute({})).resolves.toMatchObject(error("INVALID_INPUT"));
  await expect(inspect.execute({ evidence: null, entries: [1] })).resolves.toMatchObject(error("INVALID_INPUT"));
  await expect(inspect.execute({ evidence: null, entries: [] })).resolves.toMatchObject(error("TIMEOUT"));
  expect(execute).toHaveBeenCalledTimes(1);
  handle.dispose();
});

it("cancels a stalled finish check and never copies the adapter result into the journal", async () => {
  const grant = new AbortController();
  const finishing = pending<void>();
  const events: TellegenToolActivityEvent[] = [];
  const { call } = await setup({
    onActivity: (event) => events.push(event),
    recordValidatedInput: true,
    authorize({ phase }) {
      if (phase === "start") return grant.signal;
      finishing.resolve();
      return new Promise(() => {});
    },
  });
  const result = call({ ids: [1] });
  await finishing.promise;
  grant.abort();
  await expect(result).resolves.toMatchObject(denied);
  expect(JSON.stringify(events)).not.toMatch(/ids|mw/);
});

it.each(["disposal", "revocation"])("%s aborts a running mutation even when its adapter ignores the signal", async (mode) => {
  const started = pending<AbortSignal>();
  const grant = new AbortController();
  const { live, handle } = await setup({
    builtins: ["reset_case"],
    authorize: () => grant.signal,
    adapter: {
      resetCase(_, signal) {
        started.resolve(signal);
        return new Promise(() => {});
      },
    },
  });
  const edit = live.get("reset_case")!.execute({ case_id: "c", expected_revision: "r" });
  const signal = await started.promise;
  if (mode === "disposal") handle.dispose();
  else grant.abort();
  expect(signal.aborted).toBe(true);
  await expect(edit).resolves.toMatchObject(mode === "disposal" ? cancelled : denied);
  handle.dispose();
});

it("checks caller cancellation at every asynchronous finish boundary", async () => {
  let observed = 0;
  for (let delay = 1; delay <= 8; delay++) {
    const caller = new AbortController();
    caller.signal.addEventListener("abort", e => e.stopImmediatePropagation());
    const events: TellegenToolActivityEvent[] = [];
    const { call, handle } = await setup({
      onActivity: e => events.push(e), recordValidatedInput: true,
      authorize({ phase }) {
        let remaining = delay;
        const cancel = () => remaining-- ? queueMicrotask(cancel) : caller.abort();
        if (phase === "finish") cancel();
        return Promise.resolve(allowed);
      },
    });
    const result = await call({ ids: [1] }, { signal: caller.signal });
    const event = events.at(-1)!;
    if (event.type === "finished" && event.callerCancelled) {
      observed++;
      expect(result).toMatchObject(cancelled);
      expect(event.response).toMatchObject(cancelled);
      expect(event.input).toBeUndefined();
    }
    handle.dispose();
  }
  expect(observed).toBeGreaterThan(0);
});

it("keeps a local commit flag without exposing a cancelled mutation's input or receipt", async () => {
  const caller = new AbortController();
  const events: TellegenToolActivityEvent[] = [];
  const { live } = await setup({
    builtins: ["reset_case"], recordValidatedInput: true, onActivity: e => events.push(e),
    adapter: { resetCase() { caller.abort(); return { revision: "secret" }; } },
  });
  const args = { case_id: "c", expected_revision: "r1" };
  await expect(live.get("reset_case")!.execute(args, { signal: caller.signal })).resolves.toMatchObject(cancelled);
  expect(events.at(-1)).toMatchObject({ committed: true, callerCancelled: true, response: cancelled });
  expect(JSON.stringify(events)).not.toMatch(/secret|case_id/);
});
