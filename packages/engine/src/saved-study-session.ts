import { callTimed, isolatedEngineHost, type EngineHost } from "./host.js";
import { parseApiResult, validateApiResult } from "./result-validation.js";
import { StudyFailure } from "./analysis-storage.js";
import type {
  CreateStudy,
  StudyBundle,
  StudyRequest,
  StudyOperationResult,
} from "./generated/study-types.js";
import type { StudyBackend } from "./study-document.js";
import type { EngineRequest } from "./protocol.js";

type Timing = {
  operation: string;
  stage: string;
  duration_ms: number;
  worker_ms?: number;
  code?: string;
};
const recent: Timing[] = [];
export function recordStudyTiming(timing: Timing): void {
  recent.push(timing);
  if (recent.length > 64) recent.shift();
}
/** Local duration and error records. Electrical inputs and user text are excluded. */
export function studyDiagnostics(): Timing[] {
  return recent.map((timing) => ({ ...timing }));
}
function knownFailure(error: unknown, operation: string, stage: string) {
  if (
    error instanceof StudyFailure ||
    (error instanceof DOMException && error.name === "AbortError")
  )
    return error;
  const message = error instanceof Error ? error.message : String(error);
  const size = /512 MiB limit: required (\d+) bytes, limit (\d+) bytes/.exec(
    message,
  );
  const engineCode =
    error instanceof Error &&
    "code" in error &&
    typeof error.code === "string" &&
    error.code;
  const code = size
    ? "STUDY_SIZE_LIMIT"
    : error instanceof SyntaxError
      ? "STUDY_INVALID_RESPONSE"
      : engineCode ||
        (stage === "worker"
          ? "STUDY_ENGINE_FAILURE"
          : "STUDY_INVALID_RESPONSE");
  return new StudyFailure(
    code,
    stage,
    `${operation}: ${message}`,
    size
      ? { required_bytes: Number(size[1]), limit_bytes: Number(size[2]) }
      : {},
    error,
  );
}
type Manifest = {
  document: StudyBundle["document"];
  artifacts: Record<string, StudyBundle["artifacts"][string]["kind"]>;
};

/** One worker owns one validated document. It sends only new artifact texts
 * after each mutation. Losing the worker or failing to persist a revision is
 * recoverable from the controller's last committed bundle. */
export class SavedStudyBackend implements StudyBackend {
  #host: EngineHost | null = null;
  #current: StudyBundle | null = null;
  #idle: ReturnType<typeof setTimeout> | undefined;
  #busy = false;

  async #call(request: EngineRequest, signal?: AbortSignal): Promise<string> {
    signal?.throwIfAborted();
    clearTimeout(this.#idle);
    const host = (this.#host ??= isolatedEngineHost());
    const cooperative = request.op === "saved_document_run";
    const stop = () =>
      cooperative
        ? host.requestStop?.()
        : host.cancel?.(
            new DOMException("Study operation cancelled", "AbortError"),
          );
    signal?.addEventListener("abort", stop, { once: true });
    const start = performance.now();
    try {
      const { value, engineMs } = await callTimed(host, request);
      if (!cooperative) signal?.throwIfAborted();
      if (typeof value !== "string")
        throw new StudyFailure(
          "STUDY_INVALID_RESPONSE",
          "worker",
          "Saved analysis worker returned no result.",
        );
      recordStudyTiming({
        operation: request.op,
        stage: "worker",
        duration_ms: performance.now() - start,
        ...(engineMs == null ? {} : { worker_ms: engineMs }),
      });
      return value;
    } catch (cause) {
      const error = knownFailure(cause, request.op, "worker");
      recordStudyTiming({
        operation: request.op,
        stage: "worker",
        duration_ms: performance.now() - start,
        code: error instanceof StudyFailure ? error.code : "CANCELLED",
      });
      throw error;
    } finally {
      signal?.removeEventListener("abort", stop);
    }
  }

  async #snapshot(text: string, previous?: StudyBundle): Promise<StudyBundle> {
    const manifest = JSON.parse(text) as Manifest;
    const artifacts: StudyBundle["artifacts"] = {};
    for (const [key, kind] of Object.entries(manifest.artifacts)) {
      artifacts[key] = previous?.artifacts[key] ?? {
        kind,
        text: await this.#call({ op: "saved_document_artifact", key }),
      };
    }
    return validateApiResult<StudyBundle>("study_bundle", {
      document: manifest.document,
      artifacts,
    });
  }

  async #operate<T>(operation: string, run: () => Promise<T>): Promise<T> {
    if (this.#busy)
      throw new StudyFailure(
        "BUSY",
        "worker",
        "A saved analysis operation is in progress.",
      );
    this.#busy = true;
    try {
      const value = await run();
      // Large WASM heaps are reclaimed when an idle isolated worker exits.
      this.#idle = setTimeout(() => this.close(), 30_000);
      return value;
    } catch (error) {
      this.close();
      throw knownFailure(error, operation, "decode");
    } finally {
      this.#busy = false;
    }
  }

  create(request: CreateStudy, signal?: AbortSignal) {
    return this.#operate("create", async () => {
      const manifest = await this.#call(
        {
          op: "saved_document_open",
          source: "create",
          text: JSON.stringify(request),
        },
        signal,
      );
      return (this.#current = await this.#snapshot(manifest));
    });
  }
  validate(text: string) {
    return this.#operate("open", async () => {
      const manifest = await this.#call({
        op: "saved_document_open",
        source: "bundle",
        text,
      });
      return (this.#current = await this.#snapshot(manifest));
    });
  }
  async #restore(bundle: StudyBundle, signal?: AbortSignal) {
    await this.#call(
      {
        op: "saved_document_restore",
        document: JSON.stringify(bundle.document),
      },
      signal,
    );
    for (const [key, artifact] of Object.entries(bundle.artifacts)) {
      await this.#call(
        {
          op: "saved_document_put",
          id_key: key,
          kind: artifact.kind,
          text: artifact.text,
        },
        signal,
      );
    }
    return this.#call({ op: "saved_document_finish" }, signal);
  }

  restore(bundle: StudyBundle) {
    return this.#operate("restore", async () => {
      const manifest = await this.#restore(bundle);
      return (this.#current = await this.#snapshot(manifest, bundle));
    });
  }

  execute(bundle: StudyBundle, request: StudyRequest, signal?: AbortSignal) {
    return this.#operate(request.operation.kind, async () => {
      if (bundle !== this.#current) await this.#restore(bundle, signal);
      const text = await this.#call(
        { op: "saved_document_run", request: JSON.stringify(request) },
        signal,
      );
      const result = await parseApiResult<StudyOperationResult>(
        "study_result",
        text,
      );
      const next = await this.#snapshot(
        await this.#call({ op: "saved_document_manifest" }),
        bundle,
      );
      this.#current = next;
      return { bundle: next, result };
    });
  }
  close() {
    clearTimeout(this.#idle);
    const host = this.#host;
    this.#host = null;
    this.#current = null;
    if (host && !host.cancel?.(new Error("Saved analysis session closed"))) {
      void host.call({ op: "saved_document_close" }).catch(() => {});
    }
  }
}
