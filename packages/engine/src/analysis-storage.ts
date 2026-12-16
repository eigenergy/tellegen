// IndexedDB stores small headers and immutable payloads separately. A Blob is
// backed by a file in Chromium, so even one large case bypasses the per-record
// structured-clone limit on ordinary strings.
import type {
  StudyArtifact,
  StudyBundle,
  StudyDocument,
} from "./generated/study-types.js";

export type SavedComparisonData = {
  version: 1;
  case_id: string;
  formulation: string;
  selected: readonly unknown[];
  history?: {
    at: string;
    action: string;
    scenario_id?: string;
    revision?: string;
  }[];
  [key: string]: unknown;
};
export type ComparisonArchive = {
  input: string;
  analysis: SavedComparisonData;
};
type EntryKind = "study" | "comparison";
type Summary = { id: string; title: string; revision: number };
type Header = Summary & { kind: EntryKind; keys: string[] } & (
    | {
        kind: "study";
        document: StudyDocument;
        kinds: Record<string, StudyArtifact["kind"]>;
      }
    | { kind: "comparison"; input: string; report: string }
  );
const STORES = ["headers", "artifacts", "studies"];
export class StudyFailure extends Error {
  constructor(
    readonly code: string,
    readonly stage: string,
    message: string,
    readonly details: Record<string, number | string> = {},
    cause?: unknown,
  ) {
    super(message, { cause });
    this.name = "StudyFailure";
  }
}

export function storageError(error: unknown, stage = "storage"): StudyFailure {
  if (error instanceof StudyFailure) return error;
  const cause =
    error instanceof Error || error instanceof DOMException
      ? error.message
      : String(error);
  const quota =
    error instanceof DOMException && error.name === "QuotaExceededError";
  return new StudyFailure(
    quota ? "STORAGE_QUOTA" : "STORAGE_FAILURE",
    stage,
    `Study storage failed: ${cause}.${quota ? " Free browser storage or export the study before retrying." : ""}`,
    {},
    error,
  );
}
function request<T>(r: IDBRequest<T>): Promise<T> {
  return new Promise((resolve, reject) => {
    r.onsuccess = () => resolve(r.result);
    r.onerror = () => reject(r.error);
  });
}
function range(prefix: string) {
  return IDBKeyRange.bound([prefix], [prefix, []]);
}
export function upgradeAnalysisStorage(db: IDBDatabase, tx: IDBTransaction) {
  const legacy = db.objectStoreNames.contains("studies")
    ? tx.objectStore("studies")
    : db.createObjectStore("studies", { keyPath: "document.id" });
  if (!legacy.indexNames.contains("summary"))
    legacy.createIndex("summary", [
      "document.id",
      "document.title",
      "document.revision",
    ]);
  if (!db.objectStoreNames.contains("headers")) {
    const headers = db.createObjectStore("headers", {
      keyPath: ["kind", "id"],
    });
    headers.createIndex("refs", "keys", { multiEntry: true });
    headers.createIndex("summary", ["kind", "id", "title", "revision"]);
    db.createObjectStore("artifacts");
  }
}
async function transact<T>(
  db: IDBDatabase,
  mode: IDBTransactionMode,
  stage: string,
  fn: (tx: IDBTransaction, write: { required_bytes?: number }) => Promise<T>,
  signal?: AbortSignal,
) {
  signal?.throwIfAborted();
  const tx = db.transaction(STORES, mode);
  const write: { required_bytes?: number } = {};
  let failure: unknown;
  let cancelled = false;
  const cancel = () => {
    try {
      tx.abort();
      cancelled = true;
    } catch {
      // Once IndexedDB commits, report the saved ID even if the caller cancels.
    }
  };
  signal?.addEventListener("abort", cancel, { once: true });
  const done = new Promise<void>((resolve, reject) => {
    tx.oncomplete = () => resolve();
    tx.onerror = (event) => {
      failure ??= (event.target as IDBRequest).error;
    };
    tx.onabort = () => reject(storageError(failure ?? tx.error, stage));
  });
  try {
    const [value] = await Promise.all([fn(tx, write), done]);
    return value;
  } catch (error) {
    try {
      tx.abort();
    } catch {
      /* already rolled back */
    }
    await done.catch(() => {});
    if (cancelled) signal?.throwIfAborted();
    const cause = storageError(error, stage);
    if (write.required_bytes !== undefined) {
      cause.details.required_bytes = write.required_bytes;
      // Some temporary WebKit sessions allow IndexedDB but reject every Blob.
      // Existing readers need Blob.arrayBuffer(), even for small artifacts.
      const reason = cause.cause;
      if (
        reason instanceof DOMException &&
        reason.name === "UnknownError" &&
        reason.message.startsWith("Error preparing Blob/File data")
      )
        cause.message =
          "This browser session could not save the analysis files. Copy any results you need before leaving this page. For local saves, open the case in a regular browser window with site storage enabled.";
    }
    if (cause.code === "STORAGE_QUOTA") {
      const estimate = await globalThis.navigator?.storage
        ?.estimate?.()
        .catch(() => undefined);
      if (estimate?.quota !== undefined)
        cause.details.quota_bytes = estimate.quota;
      if (estimate?.usage !== undefined)
        cause.details.used_bytes = estimate.usage;
      if ("required_bytes" in cause.details)
        cause.message += ` New artifact bytes: ${cause.details.required_bytes}.`;
      if (estimate?.quota !== undefined)
        cause.message += ` Estimated browser quota: ${estimate.quota} bytes.`;
    }
    throw cause;
  } finally {
    signal?.removeEventListener("abort", cancel);
  }
}

async function release(tx: IDBTransaction, keys: string[]) {
  const refs = tx.objectStore("headers").index("refs"),
    store = tx.objectStore("artifacts");
  await Promise.all(
    keys.map(async (key) => {
      if ((await request(refs.count(key))) === 0)
        await request(store.delete(key));
    }),
  );
}

async function replace(
  tx: IDBTransaction,
  write: { required_bytes?: number },
  header: Header,
  artifacts: StudyBundle["artifacts"],
  previous: Header | undefined,
) {
  const store = tx.objectStore("artifacts"),
    known = new Set(previous?.keys);
  const additions = header.keys.filter((key) => !known.has(key));
  const stored = await Promise.all(
    additions.map((key) => request(store.getKey(key))),
  );
  const writes = additions.flatMap((key, i) =>
    stored[i] === undefined
      ? [{ key, blob: new Blob([artifacts[key].text]) }]
      : [],
  );
  // Quota checks may run after all individual requests have succeeded.
  write.required_bytes = writes.reduce((sum, item) => sum + item.blob.size, 0);
  await Promise.all(
    writes.map(({ key, blob }) => request(store.add(blob, key))),
  );
  await request(tx.objectStore("headers").put(header));
  if (previous)
    await release(
      tx,
      previous.keys.filter((key) => !(key in artifacts)),
    );
}
function titleValue(title: string) {
  if (!title.trim()) throw new Error("Enter a study name");
  return title.trim();
}
function studyHeader(bundle: StudyBundle): Header {
  const { id, title, revision } = bundle.document;
  return {
    kind: "study",
    id,
    title,
    revision,
    document: bundle.document,
    keys: Object.keys(bundle.artifacts),
    kinds: Object.fromEntries(
      Object.entries(bundle.artifacts).map(([key, a]) => [key, a.kind]),
    ),
  };
}
async function artifactId(artifact: StudyArtifact): Promise<string> {
  const digest = await crypto.subtle.digest(
    "SHA-256",
    new TextEncoder().encode(JSON.stringify(artifact)),
  );
  return (
    "sha256:" +
    Array.from(new Uint8Array(digest), (b) =>
      b.toString(16).padStart(2, "0"),
    ).join("")
  );
}
function keySummaries(
  index: IDBIndex,
  scope: IDBKeyRange | null,
  offset: number,
): Promise<Summary[]> {
  const rows: Summary[] = [];
  return new Promise((resolve, reject) => {
    const r = index.openKeyCursor(scope);
    r.onerror = () => reject(r.error);
    r.onsuccess = () => {
      if (!r.result) {
        resolve(rows);
        return;
      }
      const [id, title, revision] = (r.result.key as IDBValidKey[]).slice(
        offset,
      );
      rows.push({
        id: String(id),
        title: String(title),
        revision: Number(revision),
      });
      r.result.continue();
    };
  });
}

/** Bundles in the original store remain readable and move on the next write.
 * The legacy secondary index permits listing these by key without copying a
 * 100+ MB record onto the UI thread. */
export class AnalysisStorage {
  constructor(private readonly db: Promise<IDBDatabase>) {}

  async list(kind: EntryKind) {
    return transact(await this.db, "readonly", "list", async (tx) => {
      const headers = tx.objectStore("headers").index("summary");
      const [current, legacy] = await Promise.all([
        keySummaries(headers, range(kind), 1),
        kind === "study"
          ? keySummaries(tx.objectStore("studies").index("summary"), null, 0)
          : [],
      ]);
      return current.concat(legacy).sort((a, b) => a.id.localeCompare(b.id));
    });
  }

  async load(kind: "study", id: string): Promise<StudyBundle | null>;
  async load(kind: "comparison", id: string): Promise<ComparisonArchive | null>;
  async load(kind: EntryKind, id: string) {
    const result = await transact(
      await this.db,
      "readonly",
      "read",
      async (tx) => {
        const h = await request<Header | undefined>(
          tx.objectStore("headers").get([kind, id]),
        );
        if (!h)
          return {
            legacy:
              kind === "study"
                ? await request<StudyBundle | undefined>(
                    tx.objectStore("studies").get(id),
                  )
                : null,
          };
        const blobs = await Promise.all(
          h.keys.map(async (key) => {
            const blob = await request<Blob | undefined>(
              tx.objectStore("artifacts").get(key),
            );
            if (!blob)
              throw new StudyFailure(
                "STORAGE_CORRUPT",
                "read",
                `Missing saved artifact ${key}.`,
              );
            return blob;
          }),
        );
        return { h, blobs };
      },
    );
    if (!result.h) return result.legacy ?? null;
    const h = result.h;
    // Keep the leading BOM in the hashed text, including when reading a migrated bundle.
    const decoder = new TextDecoder("utf-8", { ignoreBOM: true });
    const texts = await Promise.all(
      result.blobs.map(async (blob) =>
        decoder.decode(await blob.arrayBuffer()),
      ),
    );
    if (h.kind === "comparison") {
      try {
        const analysis: SavedComparisonData = JSON.parse(
          texts[h.keys.indexOf(h.report)],
        );
        if (analysis.version !== 1 || !Array.isArray(analysis.selected))
          throw new Error("Unsupported comparison report");
        return { input: texts[h.keys.indexOf(h.input)], analysis };
      } catch (cause) {
        throw new StudyFailure(
          "STORAGE_CORRUPT",
          "read",
          "Saved comparison report is missing or invalid.",
          {},
          cause,
        );
      }
    }
    return {
      document: h.document,
      artifacts: Object.fromEntries(
        h.keys.map((key, i) => [key, { kind: h.kinds[key], text: texts[i] }]),
      ),
    };
  }

  async write(expected: number | null, bundle: StudyBundle) {
    return transact(await this.db, "readwrite", "write", async (tx, write) => {
      const header = studyHeader(bundle);
      const previous = await request<Header | undefined>(
        tx.objectStore("headers").get(["study", header.id]),
      );
      const legacy = tx.objectStore("studies");
      const old =
        previous ??
        (await keySummaries(legacy.index("summary"), range(header.id), 0))[0];
      if (
        expected === null
          ? !!old
          : !old ||
            old.revision !== expected ||
            header.revision !== expected + 1
      )
        throw new StudyFailure(
          "STALE_REVISION",
          "write",
          "Study storage revision changed; reload the saved Study before retrying",
        );
      await replace(tx, write, header, bundle.artifacts, previous);
      if (old && !previous) await request(legacy.delete(header.id));
    });
  }

  async saveComparison(
    title: string,
    archive: ComparisonArchive,
    signal?: AbortSignal,
  ) {
    signal?.throwIfAborted();
    title = titleValue(title);
    const input: StudyArtifact = { kind: "powerio_ir", text: archive.input };
    const report: StudyArtifact = {
      kind: "evidence",
      text: JSON.stringify(archive.analysis),
    };
    const [inputKey, reportKey] = await Promise.all([
      artifactId(input),
      artifactId(report),
    ]);
    const header: Header = {
      id: crypto.randomUUID(),
      kind: "comparison",
      revision: 0,
      title,
      input: inputKey,
      report: reportKey,
      keys: [inputKey, reportKey],
    };
    await transact(
      await this.db,
      "readwrite",
      "save_comparison",
      (tx, write) =>
        replace(
          tx,
          write,
          header,
          { [inputKey]: input, [reportKey]: report },
          undefined,
        ),
      signal,
    );
    return header.id;
  }

  async remove(kind: EntryKind, id: string) {
    await transact(await this.db, "readwrite", "delete", async (tx) => {
      const headers = tx.objectStore("headers"),
        h = await request<Header | undefined>(headers.get([kind, id]));
      if (h) {
        await request(headers.delete([kind, id]));
        await release(tx, h.keys);
      } else if (kind === "study")
        await request(tx.objectStore("studies").delete(id));
    });
  }

  async rename(kind: EntryKind, id: string, title: string) {
    title = titleValue(title);
    await transact(await this.db, "readwrite", "rename", async (tx, write) => {
      const headers = tx.objectStore("headers"),
        h = await request<Header | undefined>(headers.get([kind, id]));
      if (h) {
        h.title = title;
        h.revision++;
        if (h.kind === "study") {
          h.document.title = title;
          h.document.revision = h.revision;
        }
        await request(headers.put(h));
        return;
      }
      const legacy = tx.objectStore("studies");
      const old =
        kind === "study" &&
        (await request<StudyBundle | undefined>(legacy.get(id)));
      if (!old) throw new Error("Saved study was not found");
      old.document.title = title;
      old.document.revision++;
      await replace(tx, write, studyHeader(old), old.artifacts, undefined);
      await request(legacy.delete(id));
    });
  }
}
