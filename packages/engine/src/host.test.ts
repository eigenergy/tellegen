import { afterEach, describe, expect, it, vi } from "vitest";
import { isolatedEngineHost } from "./host.js";
import type { WorkerRequest, WorkerResponse } from "./protocol.js";

class WorkerDouble {
  onmessage?: (event: { data: WorkerResponse }) => void;
  onmessageerror?: () => void;
  onerror?: (event: Partial<ErrorEvent>) => void;
  terminate = vi.fn();
  postMessage = vi.fn<(request: WorkerRequest) => void>();
}

function setup() {
  const worker = new WorkerDouble();
  vi.stubGlobal(
    "Worker",
    class {
      constructor() {
        return worker;
      }
    },
  );
  return { worker, host: isolatedEngineHost() };
}

const trial = { op: "study_scenario", study: 1, edits: "{}" } as const;
afterEach(() => vi.unstubAllGlobals());

describe("engine failure attribution", () => {
  it.each(["not_converged", "infeasible"] as const)(
    "preserves solver code %s and evidence across the worker",
    async (code) => {
      const { worker, host } = setup();
      const answer = host.call(trial);
      worker.onmessage!({
        data: {
          id: 1,
          ok: false,
          code,
          error: "Solver stopped",
          failure: {
            kind: "engine",
            operation: "study_scenario",
            stage: "execute",
            evidence: { solver_status: "reported status" },
          },
        },
      });
      await expect(answer).rejects.toMatchObject({
        code,
        message: "Solver stopped",
        failure: {
          kind: "engine",
          operation: "study_scenario",
          stage: "execute",
          evidence: { request_id: 1, solver_status: "reported status" },
        },
      });
      expect(worker.terminate).not.toHaveBeenCalled();
    },
  );

  it("attributes a runtime crash to every pending operation and preserves the browser finding", async () => {
    const { worker, host } = setup();
    worker.onmessage!({ data: { type: "ready" } });
    const tasks = Promise.allSettled([
      host.call(trial),
      host.call({ op: "study_solution", study: 1 }),
    ]);
    worker.onerror!({ message: "Worker process exited", lineno: 4, colno: 10 });
    const results = await tasks;
    for (const [i, result] of results.entries()) {
      expect(result).toMatchObject({
        status: "rejected",
        reason: {
          message: "Worker process exited",
          code: "internal",
          failure: {
            kind: "worker",
            operation: i ? "study_solution" : "study_scenario",
            stage: "execute",
            evidence: { event: "error", line: 4, column: 10 },
          },
        },
      });
    }
    expect(worker.terminate).toHaveBeenCalledOnce();
  });

  it("classifies a failed post without discarding other requests or losing a handle", async () => {
    const { worker, host } = setup();
    worker.postMessage.mockImplementationOnce(() => {
      throw new DOMException(
        "message exceeds transport limit",
        "DataCloneError",
      );
    });
    await expect(host.call(trial)).rejects.toMatchObject({
      code: "internal",
      failure: {
        kind: "worker",
        operation: "study_scenario",
        stage: "send",
        evidence: { error_name: "DataCloneError", request_id: 1 },
      },
    });
    expect(worker.terminate).not.toHaveBeenCalled();
    const next = host.call(trial);
    worker.onmessage!({ data: { id: 2, ok: true, value: "result" } });
    await expect(next).resolves.toBe("result");
  });

  it("rejects the request and terminates the worker when the reply cannot be read", async () => {
    const { worker, host } = setup();
    const next = host.call(trial);
    worker.onmessageerror!();
    await expect(next).rejects.toMatchObject({
      code: "internal",
      failure: {
        kind: "worker",
        operation: "study_scenario",
        stage: "receive",
        evidence: { event: "messageerror" },
      },
    });
    expect(worker.terminate).toHaveBeenCalledOnce();
  });
});
