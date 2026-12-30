import { afterEach, expect, it, vi } from "vitest";
import type {
  AcOpfWorkerRequest,
  AcOpfWorkerResponse,
} from "./acopf-protocol.js";

const HIGH = 0x9000_0000;
/** An address as WebAssembly hands it to JavaScript: a signed i32. */
const i32 = (address: number) => address | 0;

afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

it("passes its input and reads its result above 2 GiB", async () => {
  // Pages untouched take no real memory, so 2.5 GiB costs a test nothing.
  const memory = new WebAssembly.Memory({ initial: 40_000 });
  const bytes = new Uint8Array(memory.buffer);
  const read = (ptr: number, len: number) =>
    new TextDecoder().decode(bytes.slice(ptr >>> 0, (ptr >>> 0) + len));
  let next = HIGH;
  const alloc = (len: number) => {
    const ptr = next;
    next += len;
    return i32(ptr);
  };
  const seen: string[] = [];
  vi.spyOn(WebAssembly, "compileStreaming").mockResolvedValue(
    {} as WebAssembly.Module,
  );
  vi.spyOn(WebAssembly, "instantiate").mockResolvedValue({
    exports: {
      memory,
      tellegen_acopf_alloc: alloc,
      tellegen_acopf_dealloc: () => {},
      tellegen_acopf_free_payload: () => {},
      tellegen_acopf_solve: (
        module: number,
        moduleLen: number,
        request: number,
        requestLen: number,
      ) => {
        seen.push(read(module, moduleLen), read(request, requestLen));
        const result = new TextEncoder().encode('{"objective":7}');
        const payload = alloc(4 + result.length);
        new DataView(memory.buffer).setUint32(payload >>> 0, result.length, true);
        bytes.set(result, (payload >>> 0) + 4);
        return payload;
      },
    },
  } as unknown as WebAssembly.Instance);
  const replies: AcOpfWorkerResponse[] = [];
  vi.stubGlobal("fetch", async () => new Response());
  vi.stubGlobal("onmessage", null);
  vi.stubGlobal("postMessage", (reply: AcOpfWorkerResponse) =>
    replies.push(reply),
  );
  await import("./acopf-worker.js");
  const deliver = globalThis.onmessage as unknown as (event: {
    data: AcOpfWorkerRequest;
  }) => Promise<void>;
  await deliver({
    data: {
      type: "solve",
      wasmUrl: "local",
      moduleJson: '{"case":1}',
      requestJson: '{"formulation":"acopf"}',
    },
  });
  expect(replies).toEqual([{ type: "result", response: { objective: 7 } }]);
  expect(seen).toEqual(['{"case":1}', '{"formulation":"acopf"}']);
});
