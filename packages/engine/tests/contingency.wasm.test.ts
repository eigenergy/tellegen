import { readFileSync } from "node:fs";
import { afterAll, beforeAll, expect, it, vi } from "vitest";
import type {
  ContingencyOperation,
  ContingencyWorkerRequest,
  ContingencyWorkerResponse,
} from "../src/contingency-protocol.js";
import {
  contingency_protocol,
  ingest_case,
  initSync,
} from "../src/wasm-pkg/tellegen.js";

const example = `function mpc = three_lines
mpc.version = '2';
mpc.baseMVA = 100;
mpc.bus = [
 4  3 0  0 0 0 1 1 0 138 1 1.1 0.9;
 17 1 40 8 0 0 1 1 0 138 1 1.1 0.9;
 26 1 30 4 0 0 1 1 0 138 1 1.1 0.9;
];
mpc.gen = [
 4 70 0 80 -80 1 100 1 150 0;
];
mpc.branch = [
 4  17 0.01 0.12 0 45 55 75 0 0 1 -360 360;
 17 26 0.01 0.12 0 45 55 75 0 0 1 -360 360;
 26 4  0.01 0.12 0 45 55 75 0 0 1 -360 360;
];`;

let moduleJson: string;
let requestId = 0;
const received: ContingencyWorkerResponse[] = [];
const closed = vi.fn();

beforeAll(async () => {
  initSync({
    module: readFileSync(
      new URL("../src/wasm-pkg/tellegen_bg.wasm", import.meta.url),
    ),
  });
  moduleJson = JSON.parse(
    ingest_case(new TextEncoder().encode(example), "matpower"),
  ).module_json;
  vi.stubGlobal("onmessage", null);
  vi.stubGlobal("close", closed);
  vi.stubGlobal(
    "postMessage",
    (reply: ContingencyWorkerResponse, transfer: Transferable[] = []) => {
      received.push(structuredClone(reply, { transfer }));
      if ("ok" in reply && reply.ok) {
        expect(reply.bytes.byteLength).toBe(0);
        expect(reply.values?.byteLength ?? 0).toBe(0);
      }
    },
  );
  await import("../src/contingency-worker.js");
});

afterAll(() => vi.unstubAllGlobals());

async function send(op: ContingencyOperation, version = 1) {
  const data: ContingencyWorkerRequest = { ...op, id: ++requestId, version };
  received.length = 0;
  const worker = globalThis as unknown as {
    onmessage(event: { data: ContingencyWorkerRequest }): Promise<void>;
  };
  await worker.onmessage({ data });
  expect(received.every((r) => r.id === data.id && r.version === 1)).toBe(true);
  return received.at(-1)!;
}

async function call(op: ContingencyOperation) {
  const packet = await send(op);
  if (!("ok" in packet && packet.ok)) throw Error(JSON.stringify(packet));
  return {
    data: JSON.parse(new TextDecoder().decode(packet.bytes)),
    values: packet.values,
  };
}

function open(settings: unknown) {
  return call({
    op: "open",
    module: moduleJson,
    settings: JSON.stringify(settings),
  });
}

it("reads ordered cases and automatic rules before opening a network", async () => {
  const con = `COM weekend
CONTINGENCY 'east'
OPEN BRANCH FROM BUS 4 TO BUS 99 CIRCUIT 3
REMOVE MACHINE A FROM BUS 17
END
CONTINGENCY 'east'
OPEN BRANCH FROM BUS 4 TO BUS 17
END
SINGLE BRANCH IN SUBSYSTEM 'North'
SKIP
FROM BUS 4 TO BUS 26 CIRCUIT 1
END
END
`;
  const parse = async (input: unknown) =>
    (await call({ op: "parse_list", settings: JSON.stringify(input) })).data;
  const list = await parse({ con });
  expect(list).toEqual({
    header: ["COM weekend"],
    cases: [
      {
        name: "east",
        actions: [
          { kind: "open_branch", from: 4, to: 99, circuit: "3" },
          { kind: "remove_machine", bus: 17, id: "A" },
        ],
      },
      {
        name: "east",
        actions: [{ kind: "open_branch", from: 4, to: 17, circuit: "1" }],
      },
    ],
    automatic: [
      {
        order: "single",
        target: "branch",
        subsystem: "North",
        low_voltage_3w: false,
      },
    ],
    skips: [{ from: 4, to: 26, circuit: "1" }],
  });
  expect(await parse({ con, dialect: "psse" })).toEqual(list);
  const tara = await parse({
    dialect: "tara",
    con: "CONTINGENCY_TYPE 'weekday'\nEND\n" + con,
  });
  expect(tara).toMatchObject({
    ...list,
    dialect: "tara",
    notes: [{ code: "TARA.CON.BLOCK_DROPPED" }],
  });
  expect(await parse({ con: "END" })).toEqual({});
});

it("returns list errors without changing a prepared study", async () => {
  await open({ mode: "dc" });
  for (const [input, code] of [
    [{ con: "END", dialect: "typo" }, "invalid_request"],
    [{ con: "END", sub: "" }, "invalid_request"],
    [{ con: "CONTINGENCY 'missing end'" }, "invalid_input"],
    [{ con: "END\nBUSNUMBERS", dialect: "tara" }, "invalid_input"],
  ] as const) {
    const result = await send({
      op: "parse_list",
      settings: JSON.stringify(input),
    });
    expect(result).toMatchObject({ ok: false, fatal: false, code });
  }
  const { data } = await call({ op: "screen", start: 0, length: 3 });
  expect(data.coverage.solved).toBe(3);
});

it("loads the compiled study and transfers DC tables in branch order", async () => {
  expect(contingency_protocol()).toBe(1);
  expect((await call({ op: "support" })).data.available).toBe(true);
  const { data: info } = await open({
    mode: "dc",
    options: { rating: "a", flow_table: true },
  });
  expect(info).toMatchObject({ total: 3, mode: "dc", scope: "sweep" });
  expect(info.engine_version).toMatch(/^\d+\.\d+\.\d+/);
  expect(info.bring_up).toBeUndefined();
  expect(info).not.toHaveProperty("stated_check");
  expect(info.equipment[0]).toMatchObject({
    source_row: 0,
    branch: 1,
    from_bus: 4,
    to_bus: 17,
  });
  const { data, values } = await call({ op: "screen", start: 0, length: 3 });
  expect(received[0]).toMatchObject({ progress: { completed: 0, total: 3 } });
  expect(received.at(-2)).toMatchObject({
    progress: { completed: 3, total: 3 },
  });
  expect(data.coverage).toMatchObject({
    solved: 3,
    complete: true,
    thermal_limits: 3,
  });
  expect(data.report.violations.length).toBeGreaterThan(0);
  expect(data.flow_branches).toEqual([1, 2, 3]);
  expect(values).toBeInstanceOf(Float64Array);
  expect(values).toHaveLength(9);
  expect(values![6]).toBeCloseTo(-70, 6);
  const target = JSON.stringify({ branch: 1 });
  const { data: check } = await call({ op: "detail", target, verify: true });
  expect(
    check.flows.find((f: { branch: number }) => f.branch === 3).post_mw,
  ).toBeCloseTo(values![6], 6);
  const page = await call({ op: "screen", start: 1, length: 1 });
  expect(page.values).toHaveLength(3);
  expect(page.values![0]).toBeCloseTo(values![1], 6);
  expect(page.data.report.outages[0]).toEqual(data.report.outages[1]);
  expect(page.data.coverage.complete).toBe(false);
});

it("reports signed MW mismatches for stated flows and losses", async () => {
  // Flat voltages give zero terminal powers despite the 70 MW injection at bus 4.
  for (const setup of [{ flows: "stated_ac" }, { losses: "stated" }]) {
    const { data } = await open({ mode: "dc", setup });
    expect(data.stated_check).toEqual({
      ties: 0,
      loop_branches: [],
      star_points: 0,
      worst: { bus: 4, mismatch_mw: -70 },
    });
  }
});

it("identifies the retained tie that closes a loop by its study branch", async () => {
  const grid = JSON.parse(moduleJson);
  grid.value.data.solver = { zero_impedance_threshold: 1e-4 };
  // Balancing the two tree ties leaves a 10 MW deficit at the reference.
  grid.value.data.generators[0].pg = 60;
  for (const branch of grid.value.data.branches) {
    branch.r = 0;
    branch.x = 1e-5;
  }
  const { data } = await call({
    op: "open",
    module: JSON.stringify(grid),
    settings: JSON.stringify({ mode: "dc", setup: { flows: "stated_ac" } }),
  });
  expect(data.equipment[2]).toMatchObject({
    branch: 3,
    from_bus: 26,
    to_bus: 4,
  });
  expect(data.stated_check).toMatchObject({ ties: 2, loop_branches: [3] });
  expect(data.stated_check.worst.bus).toBe(4);
  expect(data.stated_check.worst.mismatch_mw).toBeCloseTo(10, 10);
});

it("retains all AC control stages when opening a stored base", async () => {
  const { data } = await open({
    mode: "ac",
    setup: { base: { kind: "stored", min_mva: 0.1 } },
  });
  expect(data.bring_up.closure.min_mva).toBe(0.1);
  expect(data).not.toHaveProperty("stated_check");
  const stages = data.bring_up.stages;
  expect(stages.map((s: { stage: string }) => s.stage)).toEqual([
    "stored state",
    "switched shunts",
    "taps",
  ]);
  for (const stage of stages) {
    expect(stage.status).toBe("converged");
    expect(stage.max_mismatch).toBeLessThan(1e-6);
  }
});

it("keeps AC case positions, returns errors and reuses the base after a bad request", async () => {
  await open({
    mode: "ac",
    options: { rating: "b" },
    deck: {
      con: `CONTINGENCY 'first'
OPEN BRANCH FROM BUS 4 TO BUS 99
END
CONTINGENCY 'second'
OPEN BRANCH FROM BUS 4 TO BUS 17
END
END
`,
    },
  });
  const invalid = await send({
    op: "detail",
    target: '{"case":99}',
    verify: true,
  });
  expect(invalid).toMatchObject({
    ok: false,
    fatal: false,
    code: "invalid_request",
  });
  const base = await call({ op: "operating_point" });
  expect(base.data.controls_settled).toBe(true);
  const { data, values } = await call({ op: "screen", start: 1, length: 1 });
  expect(data.coverage).toMatchObject({
    length: 1,
    start: 1,
    total: 2,
    complete: false,
  });
  expect(data.report.violations[0].outage).toBe(1);
  expect(data.report.cases[0]).toMatchObject({
    name: "second",
    status: "screened",
  });
  expect(values).toHaveLength(0);
  const { data: detail } = await call({
    op: "detail",
    target: '{"case":1}',
    verify: true,
  });
  expect(detail.status).toBe("screened");
  expect(detail.voltages).toHaveLength(3);
  expect((await call({ op: "operating_point" })).data).toEqual(base.data);
});

it("keeps worker details inside the selected sweep or named list", async () => {
  const mixed = example.replace(
    "26 1 30 4 0 0 1 1 0 138",
    "26 1 30 4 0 0 1 1 0 230",
  );
  const module = JSON.parse(
    ingest_case(new TextEncoder().encode(mixed), "matpower"),
  ).module_json;
  for (const mode of ["dc", "ac"]) {
    const selected = await call({
      op: "open",
      module,
      settings: JSON.stringify({
        mode,
        outages: { kv: { low: 100, high: 150 } },
      }),
    });
    expect(selected.data).toMatchObject({ total: 1, excluded: 2 });
    for (const verify of [false, true]) {
      const rejected = await send({
        op: "detail",
        target: '{"branch":2}',
        verify,
      });
      expect(rejected).toMatchObject({
        ok: false,
        code: "invalid_request",
        fatal: false,
      });
      const kept = await call({ op: "detail", target: '{"branch":1}', verify });
      expect(kept.data.status).toBe("screened");
    }
    await open({
      mode,
      deck: {
        con: "CONTINGENCY 'one'\nOPEN BRANCH FROM BUS 4 TO BUS 17\nEND\nEND\n",
      },
    });
    expect(
      await send({ op: "detail", target: '{"branch":1}', verify: true }),
    ).toMatchObject({ ok: false, code: "invalid_request", fatal: false });
    const kept = await call({
      op: "detail",
      target: '{"case":0}',
      verify: true,
    });
    expect(kept.data.status).toBe("screened");
  }
});

it("distinguishes a controlled opening from a partial trace", async () => {
  const deck = {
    con: "CONTINGENCY 'east'\nOPEN BRANCH FROM BUS 4 TO BUS 17\nEND\nEND",
  };
  const trace = (options: Record<string, number> = {}) => ({
    op: "continuation" as const,
    settings: JSON.stringify({ case: 0, options }),
  });
  await open({ mode: "ac", deck });
  const base = (await call({ op: "operating_point" })).data;
  const limited = (
    await call(trace({ max_controlled_steps: 1, max_arc_steps: 0 }))
  ).data;
  expect(limited.trace).toMatchObject({
    lambda: 0.25,
    controlled_stop: "step_limit",
    arclength: [],
  });
  expect(limited).not.toHaveProperty("detail");
  expect(await send(trace({ first_steps: 2 }))).toMatchObject({
    ok: false,
    fatal: false,
    code: "invalid_request",
  });
  const full = (await call(trace())).data;
  expect(full.trace).toMatchObject({
    lambda: 1,
    controlled_stop: "reached_target",
    weak_at: 1,
  });
  expect(full.detail.status).toBe("screened");
  const direct = (
    await call({ op: "detail", target: '{"case":0}', verify: true })
  ).data;
  expect(full.detail.vmin).toBeCloseTo(direct.vmin, 6);
  expect((await call({ op: "operating_point" })).data).toEqual(base);

  await open({ mode: "ac", deck, options: { pf: { slack: "distributed" } } });
  expect(await send(trace())).toMatchObject({ ok: false, fatal: false });
  await open({ mode: "dc", deck });
  expect(await send(trace())).toMatchObject({
    ok: false,
    fatal: false,
    code: "invalid_request",
  });
});

it("rejects a stale operation version before opening the supplied case", async () => {
  const reply = await send({ op: "open", module: "", settings: "" }, 0);
  expect(reply).toMatchObject({ ok: false, code: "unsupported", fatal: true });
  expect(closed).toHaveBeenCalledOnce();
});
