import { expect, it, vi } from "vitest";
import {
  registerTellegenHost,
  schemaErrors,
  type ContingencyInput,
  type TellegenAuthorization,
  type TellegenAuthorizationRequest,
  type TellegenToolDefinition,
  type ToolPayload,
} from "./index.js";

const request = { case_id: "grid", expected_revision: "r1", mode: "ac" };

async function register(
  run: (
    input: ContingencyInput,
    signal: AbortSignal,
  ) => ToolPayload | Promise<ToolPayload>,
  authorize: TellegenAuthorization,
  names: ("screen_contingencies" | "inspect_contingency")[] = [
    "screen_contingencies",
    "inspect_contingency",
  ],
) {
  const tools = new Map<string, TellegenToolDefinition>();
  const handle = await registerTellegenHost(
    {
      async registerTool(tool, options) {
        tools.set(tool.name, tool);
        options?.signal?.addEventListener("abort", () =>
          tools.delete(tool.name),
        );
      },
    },
    {
      adapter: { contingency: run },
      authorize,
      builtins: names,
    },
  );
  return {
    tools,
    handle,
    screen: tools.get("screen_contingencies")!,
    detail: tools.get("inspect_contingency")!,
  };
}

const failure = (code: string) => ({ ok: false, error: { code } });

it("exposes only selected read tools and sends a detached request to both grant checks", async () => {
  const grant = new AbortController();
  const authorize = vi.fn(
    (_request: TellegenAuthorizationRequest) => grant.signal,
  );
  const run = vi.fn((input: ContingencyInput) => ({
    mode: input.mode,
    rows: [],
    coverage: { total: 1, complete: false },
  }));
  const { screen, tools, handle } = await register(run, authorize, [
    "screen_contingencies",
  ]);
  expect([...tools.keys()]).toEqual(["screen_contingencies"]);
  expect(screen.annotations).toMatchObject({
    readOnlyHint: true,
    untrustedContentHint: true,
  });
  const input = {
    ...request,
    mode: "ac",
    base_start: "solved",
    monitor_kv: { low: 30, high: 400 },
  };
  const result = await screen.execute(input);
  expect(result.ok).toBe(true);
  expect(schemaErrors(screen.outputSchema, result)).toEqual([]);
  expect(run.mock.calls[0][0]).toMatchObject({
    ...input,
    action: "screen",
    rank_by: "violations",
    start: 0,
    offset: 0,
    limit: 3,
  });
  expect(run.mock.calls[0][0].monitor_kv).not.toBe(input.monitor_kv);
  expect(authorize.mock.calls.map(([request]) => request.phase)).toEqual([
    "start",
    "finish",
  ]);
  handle.dispose();
  expect(tools.size).toBe(0);
  await expect(screen.execute(request)).resolves.toMatchObject(
    failure("CANCELLED"),
  );
});

it("rejects unknown fields, side channels and invalid selections before the adapter or policy", async () => {
  const run = vi.fn(() => ({}));
  const allow = vi.fn(() => new AbortController().signal);
  const { screen, detail, handle } = await register(run, allow);
  for (const invalid of [
    {},
    { ...request, case_id: "" },
    { ...request, expected_revision: undefined },
    { ...request, deck: { con: "sensitive" } },
    { ...request, file: "../test" },
    { ...request, threshold: NaN },
    { ...request, monitor_kv: { low: 100, high: 50 } },
    { ...request, outage_areas: [1, 1] },
    { ...request, filter: "pass" },
    { ...request, limit: 7 },
    { ...request, length: 513 },
    { ...request, start: 2 ** 32 },
    { ...request, mode: "dc", prefilter: 1 },
    { ...request, mode: "dc", base_rating: "a" },
    { ...request, mode: "dc", base_start: "solved" },
    { ...request, mode: "ac", base_start: "unknown" },
    { ...request, action: "detail", branch: 1 },
  ])
    await expect(screen.execute(invalid)).resolves.toMatchObject(
      failure("INVALID_INPUT"),
    );
  for (const invalid of [
    request,
    { ...request, case: 0 },
    { ...request, case: 1, branch: 2, deck_revision: "d" },
    { ...request, mode: "dc", section: "voltages", branch: 1 },
    { ...request, branch: 0 },
    { ...request, branch: 2, verify: "true" },
    { ...request, case: -1, deck_revision: "d" },
  ])
    await expect(detail.execute(invalid)).resolves.toMatchObject(
      failure("INVALID_INPUT"),
    );
  expect(run).not.toHaveBeenCalled();
  expect(allow).not.toHaveBeenCalled();
  handle.dispose();
});

it("keeps the case index and verification choice and rejects a different grant on completion", async () => {
  const run = vi.fn((input: ContingencyInput) => ({
    mode: input.mode,
    rows: [{ protected: 1 }],
  }));
  const grants = [new AbortController(), new AbortController()];
  const { detail, handle } = await register(
    run,
    ({ phase }) => grants[phase === "start" ? 0 : 1].signal,
  );
  const result = await detail.execute({
    ...request,
    deck_revision: "d",
    case: 0,
    verify: true,
  });
  expect(run.mock.calls[0][0]).toMatchObject({
    action: "detail",
    case: 0,
    verify: true,
    section: "flows",
  });
  expect(result).toMatchObject(failure("APPROVAL_REQUIRED"));
  expect(JSON.stringify(result)).not.toContain("protected");
  handle.dispose();
});

it("aborts pending reads on cancellation, revocation and disposal", async () => {
  for (const cause of ["cancel", "revoke", "dispose"]) {
    let started!: AbortSignal;
    const grant = new AbortController();
    const caller = new AbortController();
    const { screen, handle } = await register(
      (_input, signal) => {
        started = signal;
        return new Promise<ToolPayload>(() => {});
      },
      () => grant.signal,
    );
    const pending = screen.execute(request, { signal: caller.signal });
    if (cause === "revoke") grant.abort();
    if (cause === "cancel") caller.abort();
    if (cause === "dispose") handle.dispose();
    await expect(pending).resolves.toMatchObject(
      failure(cause === "revoke" ? "APPROVAL_REQUIRED" : "CANCELLED"),
    );
    expect(started.aborted).toBe(true);
    handle.dispose();
  }
});

it("does not call a denied handler and enforces the output budget on successful adapters", async () => {
  const run = vi.fn(() => ({ rows: [{ untrusted: "A".repeat(2000) }] }));
  const grant = new AbortController();
  let allowed = false;
  const { screen, handle } = await register(run, () => allowed && grant.signal);
  await expect(screen.execute(request)).resolves.toMatchObject(
    failure("APPROVAL_REQUIRED"),
  );
  expect(run).not.toHaveBeenCalled();
  allowed = true;
  await expect(screen.execute(request)).resolves.toMatchObject(
    failure("OUTPUT_TOO_LARGE"),
  );
  expect(run).toHaveBeenCalledOnce();
  handle.dispose();
});
