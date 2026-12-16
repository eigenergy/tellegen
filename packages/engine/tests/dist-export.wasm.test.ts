import { readFileSync } from "node:fs";
import { gunzipSync } from "node:zlib";
import { beforeAll, expect, it, vi } from "vitest";
import {
  BrowserMcInput,
  createMcPfSession,
  exportDistCase,
  ingestDistCaseBytes,
  MAX_ENGINE_INPUT_BYTES,
  type DistExportOptions,
  type IngestedDistCase,
} from "../src/index.js";
import { emptyHandles, runRequest, transferables } from "../src/protocol.js";
import * as wasm from "../src/wasm-pkg/tellegen.js";

beforeAll(() =>
  wasm.initSync({
    module: readFileSync(
      new URL("../src/wasm-pkg/tellegen_bg.wasm", import.meta.url),
    ),
  }),
);
const fixture = () =>
  new Uint8Array(
    readFileSync(
      new URL(
        "../../../crates/tellegen-wasm/tests/fixtures/dist/micro_bmopf.json",
        import.meta.url,
      ),
    ),
  );
const text = (bytes: Uint8Array) => new TextDecoder().decode(bytes);

it("writes the same files from a retained feeder and its PowerIO text", async () => {
  const retained = await ingestDistCaseBytes(fixture(), "bmopf-json", {
    retain: true,
  });
  const input = retained.input!;
  try {
    const original = await input.moduleJson();
    const stringify = vi.spyOn(input, "moduleJson");
    for (const format of [
      "dss",
      "bmopf-json",
      "pmd-json",
      "pmd-math-json",
      "cim-dist",
      "ravens-json",
    ] as const) {
      const kept = await exportDistCase(retained, format);
      const fromText = await exportDistCase(original, format);
      expect(kept.format).toBe(format);
      expect(kept.fidelity).toBe("canonical");
      expect(kept.bytes).toBe(kept.files[0].bytes);
      expect(kept.files).toEqual(fromText.files);
      expect(kept.diagnostics).toEqual(fromText.diagnostics);
      expect(kept.provenance).toEqual(fromText.provenance);
      expect(kept.files[0].name).toBe("case." + kept.extension);
      if (format === "dss") {
        expect(kept.files[1].name).toBe("buscoords.csv");
        expect(text(kept.bytes).toLowerCase()).toContain(
          "buscoords buscoords.csv",
        );
        expect(text(kept.files[1].bytes)).toContain("-83.92");
      }
    }
    expect(stringify).not.toHaveBeenCalled();
    expect(await input.moduleJson()).toBe(original);
  } finally {
    input.free();
  }
  await expect(input.export("dss")).rejects.toThrow("freed");
});

it("returns every independent buffer through the worker transfer list", async () => {
  const handles = emptyHandles();
  runRequest(wasm, handles, {
    op: "ingest_dist_case_bytes",
    bytes: fixture(),
    format: "bmopf-json",
    input: 22,
  });
  try {
    const value = await runRequest(wasm, handles, {
      op: "mc_dist_export",
      input: 22,
      format: "dss",
      options: "{}",
    });
    if (
      !value ||
      typeof value !== "object" ||
      !("kind" in value) ||
      value.kind !== "mc_dist_export"
    )
      throw new Error("missing files");
    const transfer = transferables(value);
    expect(transfer).toHaveLength(2);
    const cloned = structuredClone(value, { transfer });
    expect(value.files.map((b) => b.byteLength)).toEqual([0, 0]);
    expect(text(cloned.files[1])).toContain("-83.92");
    expect(handles.mcInputs.has(22)).toBe(true);
  } finally {
    runRequest(wasm, handles, { op: "mc_input_free", input: 22 });
  }
});

it("keeps each gzip member reproducible and carries physical limits outside lossy formats", async () => {
  const opened = await ingestDistCaseBytes(fixture(), "bmopf-json");
  const planning = {
    buses: {
      load_bus: { vpn_min: [7000, 7001, 7002], vpp_max: [12600, 12601, 12602] },
    },
    lines: { l1: { i_max: [40, 30, 20] } },
  };
  const a = await exportDistCase(opened, "dss", { gzip: true });
  const b = await exportDistCase(opened, "dss", { gzip: true });
  const raw = await exportDistCase(opened, "dss");
  expect(a.files).toEqual(b.files);
  expect(a.extension).toBe("dss.gz");
  expect(a.files).toHaveLength(2);
  for (const [i, file] of a.files.entries()) {
    expect(file.name).toBe(raw.files[i].name + ".gz");
    expect(new Uint8Array(gunzipSync(file.bytes))).toEqual(raw.files[i].bytes);
    expect([...file.bytes.subarray(4, 8)]).toEqual([0, 0, 0, 0]);
  }
  const direct = await exportDistCase(opened, "bmopf-json", { planning });
  const doc = JSON.parse(text(direct.bytes));
  expect(doc.bus.load_bus.vpn_min).toEqual(planning.buses.load_bus.vpn_min);
  expect(doc.line.l1.i_max).toEqual(planning.lines.l1.i_max);
  const pmd = await exportDistCase(opened, "pmd-json", { planning });
  expect(pmd.provenance.planning).toMatchObject(planning);
  expect(
    pmd.diagnostics.some(
      (d) => d.code === "PARTNER.TELLEGEN.PMD_VOLTAGE_LIMITS",
    ),
  ).toBe(true);
  const math = await exportDistCase(opened, "pmd-math-json", { planning });
  expect(math.provenance.pmd_pair_buses).toEqual(["load_bus"]);
});

it("exports the current session edits and leaves the original case unchanged", async () => {
  const opened = await ingestDistCaseBytes(fixture(), "bmopf-json", {
    retain: true,
  });
  const original = opened.input!;
  try {
    const session = await createMcPfSession(original);
    try {
      const [base] = await session.loadBranches();
      const { load, branch, q_var } = base;
      const p_w = base.p_w / 2;
      await session.replaceLoadPowers([{ load, branch, p_w, q_var }]);
      await expect(
        session.export("dss", { max_file_bytes: 1 }),
      ).rejects.toThrow("file limit");
      const edited = await session.export("bmopf-json");
      const unchanged = await original.export("bmopf-json");
      expect(JSON.parse(text(edited.bytes)).load[load].p_nom[branch]).toBe(p_w);
      expect(JSON.parse(text(unchanged.bytes)).load[load].p_nom[branch]).toBe(
        base.p_w,
      );
      expect((await session.summary()).converged).toBe(true);
    } finally {
      session.free();
    }
  } finally {
    original.free();
  }
});

it("does not silently remove invalid limits and leaves an input usable after refusal", async () => {
  const opened = await ingestDistCaseBytes(fixture(), "bmopf-json", {
    retain: true,
  });
  const input = opened.input!;
  try {
    const options: DistExportOptions[] = [
      { max_file_bytes: MAX_ENGINE_INPUT_BYTES + 1 },
      { planning: { buses: { load_bus: { vpn_min: [NaN, 1, 2] } } } },
      { planning: { transformer_rating_factor: Infinity } },
      { planning: { lines: { bad: { i_max: [2] } } } },
    ];
    for (const opts of options)
      await expect(input.export("dss", opts)).rejects.toThrow();
    await expect(input.export("gridlabd")).rejects.toThrow(
      "EMIT.GLM.UNSUPPORTED",
    );
    expect((await input.export("dss")).files).toHaveLength(2);
  } finally {
    input.free();
  }
  await expect(exportDistCase({} as IngestedDistCase, "dss")).rejects.toThrow(
    "no retained input",
  );
});

it("refuses damaged manifest entries and releases temporary Wasm objects on transfer failure", async () => {
  const temporaryFree = vi.fn();
  const exportFree = vi.fn();
  const mod = {
    McInput: class {
      free = temporaryFree;
      export_dist() {
        return {
          file_count: () => 1,
          take_metadata: () => "{}",
          take_file() {
            throw new Error("copy failed");
          },
          free: exportFree,
        };
      }
    },
  } as unknown as typeof wasm;
  expect(() =>
    runRequest(mod, emptyHandles(), {
      op: "mc_dist_export",
      input: "ir",
      format: "dss",
      options: "{}",
    }),
  ).toThrow("copy failed");
  expect(exportFree).toHaveBeenCalledOnce();
  expect(temporaryFree).toHaveBeenCalledOnce();
  const opened = await ingestDistCaseBytes(fixture(), "bmopf-json");
  const input = new BrowserMcInput(
    {
      kind: "worker",
      call: async (req) => {
        if (req.op === "mc_input_free") return null;
        const value = await runRequest(wasm, emptyHandles(), {
          op: "mc_dist_export",
          input: opened.module_json!,
          format: "dss",
          options: "{}",
        });
        if (
          value &&
          typeof value === "object" &&
          "kind" in value &&
          value.kind === "mc_dist_export"
        ) {
          const manifest = JSON.parse(value.metadata);
          manifest.files[0].name = "../bad";
          value.metadata = JSON.stringify(manifest);
        }
        return value;
      },
    },
    1,
  );
  try {
    await expect(input.export("dss")).rejects.toThrow(
      "Invalid distribution export file",
    );
  } finally {
    input.free();
  }
});
