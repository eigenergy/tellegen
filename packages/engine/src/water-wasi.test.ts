import { afterEach, describe, expect, it, vi } from "vitest";
import { createAcOpfWasi } from "./acopf-wasi.js";
import { instantiateWater } from "./water-wasi.js";

/** Pages untouched take no real memory, so 2.5 GiB costs a test nothing. */
const memory = () => new WebAssembly.Memory({ initial: 40_000 });
const HIGH = 0x9000_0000;
/** An address as WebAssembly hands it to JavaScript: a signed i32. */
const i32 = (address: number) => address | 0;
const encoder = new TextEncoder();

afterEach(() => vi.restoreAllMocks());

describe("addresses above 2 GiB", () => {
  it("reach the water reactor's arguments, progress and result", async () => {
    const mem = memory();
    const bytes = new Uint8Array(mem.buffer);
    const decode = (ptr: number, len: number) =>
      new TextDecoder().decode(bytes.slice(ptr >>> 0, (ptr >>> 0) + len));
    let next = HIGH;
    const alloc = (len: number) => {
      const ptr = next;
      next += len;
      return i32(ptr);
    };
    const seen: string[] = [];
    vi.spyOn(WebAssembly, "instantiate").mockImplementation((async (
      _module: WebAssembly.Module,
      imports: {
        tellegen_water: { progress(ptr: number, len: number): number };
      },
    ) => ({
      exports: {
        memory: mem,
        tellegen_water_abi_version: () => 1,
        tellegen_water_has_pounce: () => 1,
        tellegen_water_alloc: alloc,
        tellegen_water_dealloc: () => {},
        tellegen_water_free_payload: () => {},
        tellegen_water_call: (
          op: number,
          opLen: number,
          args: number,
          argsLen: number,
        ) => {
          seen.push(decode(op, opLen), decode(args, argsLen));
          const report = encoder.encode('{"step":1}');
          const at = alloc(report.length);
          bytes.set(report, at >>> 0);
          expect(imports.tellegen_water.progress(at, report.length)).toBe(1);
          const result = encoder.encode('{"ok":{"cost":7}}');
          const payload = alloc(4 + result.length);
          new DataView(mem.buffer).setUint32(payload >>> 0, result.length, true);
          bytes.set(result, (payload >>> 0) + 4);
          return payload;
        },
      },
    })) as unknown as typeof WebAssembly.instantiate);

    const water = await instantiateWater({} as WebAssembly.Module);
    const reports: string[] = [];
    const result = water.call("schedule", { periods: 24 }, (report) => {
      reports.push(report);
    });
    expect(result).toEqual({ cost: 7 });
    expect(reports).toEqual(['{"step":1}']);
    expect(seen).toEqual(["schedule", '{"periods":24}']);
  });

  it("reach the WASI host the reactors share", () => {
    const mem = memory();
    const said: string[] = [];
    const host = createAcOpfWasi((text) => said.push(text));
    host.bind({ exports: { memory: mem } } as unknown as WebAssembly.Instance);
    const wasi = host.imports.wasi_snapshot_preview1;
    const data = new DataView(mem.buffer);
    const text = encoder.encode("trap");
    new Uint8Array(mem.buffer).set(text, HIGH + 64);
    data.setUint32(HIGH, HIGH + 64, true);
    data.setUint32(HIGH + 4, text.length, true);
    expect(wasi.fd_write(2, i32(HIGH), 1, i32(HIGH + 16))).toBe(0);
    expect(said).toEqual(["trap"]);
    expect(data.getUint32(HIGH + 16, true)).toBe(text.length);
    expect(wasi.clock_time_get(0, 0n, i32(HIGH + 24))).toBe(0);
    expect(wasi.clock_res_get(0, i32(HIGH + 32))).toBe(0);
    expect(data.getBigUint64(HIGH + 32, true)).toBe(1_000n);
    expect(wasi.random_get(i32(HIGH + 40), 8)).toBe(0);
    expect(wasi.environ_sizes_get(i32(HIGH + 48), i32(HIGH + 52))).toBe(0);
    expect(wasi.args_sizes_get(i32(HIGH + 48), i32(HIGH + 52))).toBe(0);
  });
});
