import { AnalysisStorage, storageError, StudyFailure, upgradeAnalysisStorage, type ComparisonArchive } from "./analysis-storage.js";
import { SavedStudyBackend, recordStudyTiming } from "./saved-study-session.js";
import type { McStudySnapshot } from "./index.js";
import type { CreateStudy, StudyBundle, StudyRequest, StudyOperationResult } from "./generated/study-types.js";

export type { CreateStudy, StudyBundle, StudyDocument, StudyRequest, StudyOperation, StudyOperationResult, GoalRevision, DecisionSpace, StudyObjective, StateNode, Comparison } from "./generated/study-types.js";

export interface StudyBackend {
  create(request: CreateStudy, signal?: AbortSignal): Promise<StudyBundle>;
  validate(text: string): Promise<StudyBundle>;
  execute(bundle: StudyBundle, request: StudyRequest, signal?: AbortSignal): Promise<{ bundle: StudyBundle; result: StudyOperationResult }>;
}

// One-shot SDK operations release their dedicated worker immediately. A
// StudyDocumentController retains the same backend between committed edits.
async function once<T>(f: (backend: SavedStudyBackend) => Promise<T>) {
  const backend = new SavedStudyBackend();
  try { return await f(backend); } finally { backend.close(); }
}
export const studyBackend: StudyBackend = {
  create: (request, signal) => once(b => b.create(request, signal)),
  validate: text => once(b => b.validate(text)),
  execute: (bundle, request, signal) => once(b => b.execute(bundle, request, signal)),
};

function copyBundle(bundle: StudyBundle): StudyBundle {
  // Strings are immutable. A structured clone of the whole bundle duplicates
  // their backing storage; only headers and containers need an isolated copy.
  return {document: structuredClone(bundle.document),
    artifacts: Object.fromEntries(Object.entries(bundle.artifacts).map(([id, a]) => [id, {...a}]))};
}

// The portable JSON envelope has the same UTF-8 byte ceiling as StudyBundle::import.
const MAX_PORTABLE_BYTES = 512 * 1024 * 1024;
function portableParts(bundle: StudyBundle): string[] {
  const parts = ['{"document":', JSON.stringify(bundle.document), ',"artifacts":{'];
  for (const [id, artifact] of Object.entries(bundle.artifacts)) {
    if (parts.length > 3) parts.push(',');
    parts.push(JSON.stringify(id), ':{"kind":', JSON.stringify(artifact.kind), ',"text":"');
    // Each fragment is escaped separately to stay below JS string limits even
    // when escaping the complete source would exceed the portable byte limit.
    for (let start = 0; start < artifact.text.length;) {
      let end = Math.min(start + 256 * 1024, artifact.text.length);
      if (end < artifact.text.length && /[\uD800-\uDBFF]/.test(artifact.text[end - 1])) end--;
      parts.push(JSON.stringify(artifact.text.slice(start, end)).slice(1, -1));
      start = end;
    }
    parts.push('"}');
  }
  parts.push('}}');
  return parts;
}
function checkPortableSize(bytes: number): void {
  if (bytes > MAX_PORTABLE_BYTES)
    throw new StudyFailure("STUDY_SIZE_LIMIT", "export",
      `Portable Study requires ${bytes} bytes, exceeding its ${MAX_PORTABLE_BYTES}-byte import limit.`,
      { required_bytes: bytes, limit_bytes: MAX_PORTABLE_BYTES });
}

async function persist(operation: string, write: () => Promise<void>) {
  const at = performance.now();
  try { await write(); recordStudyTiming({operation, stage:"storage", duration_ms:performance.now()-at}); }
  catch(error) {
    recordStudyTiming({operation, stage:"storage", duration_ms:performance.now()-at, code:storageError(error).code});
    throw error;
  }
}

export interface StudyStore {
  load(id: string): Promise<StudyBundle | null>;
  create(bundle: StudyBundle): Promise<void>;
  commit(expectedRevision: number, bundle: StudyBundle): Promise<void>;
}

/** Browser-local analyses; metadata and referenced artifacts commit atomically. */
export class IndexedDbStudyStore implements StudyStore {
  #database: Promise<IDBDatabase>;
  #analyses: AnalysisStorage;
  constructor(name = "tellegen-studies") {
    this.#database = new Promise((resolve, reject) => {
      if (typeof indexedDB === "undefined") { reject(new StudyFailure("STORAGE_UNAVAILABLE", "open", "Browser storage is unavailable")); return; }
      const request = indexedDB.open(name, 3);
      let blocked = false;
      request.onupgradeneeded = () => {
        const db = request.result;
        upgradeAnalysisStorage(db, request.transaction!);
        if (!db.objectStoreNames.contains("distribution")) db.createObjectStore("distribution", { keyPath: "id" });
        if (!db.objectStoreNames.contains("settings")) db.createObjectStore("settings");
      };
      request.onsuccess = () => { if (blocked) { request.result.close(); return; } request.result.onversionchange = () => request.result.close(); resolve(request.result); };
      request.onerror = () => reject(storageError(request.error));
      request.onblocked = () => { blocked = true; reject(new StudyFailure("STORAGE_BLOCKED", "open", "Study storage is blocked by another tab; close its connection and reload")); };
    });
    this.#analyses = new AnalysisStorage(this.#database);
  }
  load(id: string) { return this.#analyses.load("study", id); }
  list() { return this.#analyses.list("study"); }
  create(bundle: StudyBundle) { return this.#analyses.write(null, bundle); }
  commit(expectedRevision: number, bundle: StudyBundle) { return this.#analyses.write(expectedRevision, bundle); }
  saveComparison(title: string, archive: ComparisonArchive, signal?: AbortSignal) {
    return this.#analyses.saveComparison(title, archive, signal);
  }
  listComparisons() { return this.#analyses.list("comparison"); }
  loadComparison(id: string) { return this.#analyses.load("comparison", id); }
  /** Copy old distribution saves once. Leave the original database intact. */
  async migrateDistribution(): Promise<void> {
    const db = await this.#database;
    const done = await this.#read<boolean>("settings", "distribution-migrated");
    if (done) return;
    const old = await new Promise<IDBDatabase>((resolve, reject) => {
      const request = indexedDB.open("tellegen-multiconductor-studies-v1", 1);
      request.onsuccess = () => resolve(request.result);
      request.onerror = () => reject(storageError(request.error));
      request.onblocked = () => reject(new Error("Close other study tabs to migrate saved studies"));
    });
    let snapshots: McStudySnapshot[];
    try {
      snapshots = old.objectStoreNames.contains("snapshots")
        ? await new Promise<McStudySnapshot[]>((resolve, reject) => {
          const request = old.transaction("snapshots").objectStore("snapshots").getAll();
          request.onsuccess = () => resolve(request.result as McStudySnapshot[]);
          request.onerror = () => reject(storageError(request.error));
        }) : [];
    } finally { old.close(); }
    await new Promise<void>((resolve, reject) => {
      const tx = db.transaction(["distribution", "settings"], "readwrite");
      const store = tx.objectStore("distribution");
      let failure: unknown;
      const settings = tx.objectStore("settings");
      const marker = settings.get("distribution-migrated");
      marker.onsuccess = () => {
        // Another tab may have finished and deleted a save while this tab read the old database.
        // The marker and all copies share one transaction so that deletion stays final.
        if (marker.result) return;
        for (const snapshot of snapshots) {
          const request = store.get(snapshot.id);
          request.onsuccess = () => {
            try { if (!request.result) store.add(snapshot); }
            catch (error) { failure = error; tx.abort(); }
          };
        }
        settings.put(true, "distribution-migrated");
      };
      tx.oncomplete = () => resolve();
      tx.onerror = tx.onabort = () => reject(storageError(failure ?? tx.error));
    });
  }
  async #read<T>(store: string, id: string): Promise<T | null> {
    const db = await this.#database;
    return new Promise((resolve, reject) => {
      const request = db.transaction(store).objectStore(store).get(id);
      request.onsuccess = () => resolve((request.result as T | undefined) ?? null);
      request.onerror = () => reject(storageError(request.error));
    });
  }
  async listDistribution(): Promise<McStudySnapshot[]> {
    await this.migrateDistribution();
    const db = await this.#database;
    return new Promise((resolve, reject) => {
      const request = db.transaction("distribution").objectStore("distribution").getAll();
      request.onsuccess = () => resolve(request.result as McStudySnapshot[]);
      request.onerror = () => reject(storageError(request.error));
    });
  }
  async loadDistribution(id: string): Promise<McStudySnapshot | null> {
    await this.migrateDistribution();
    return this.#read("distribution", id);
  }
  async saveDistribution(snapshot: McStudySnapshot): Promise<void> {
    await this.migrateDistribution();
    await this.#change("distribution", (store) => store.add(snapshot));
  }
  async #change(name: string, change: (store: IDBObjectStore) => void): Promise<void> {
    const db = await this.#database;
    return new Promise((resolve, reject) => {
      const tx = db.transaction(name, "readwrite");
      change(tx.objectStore(name));
      tx.oncomplete = () => resolve();
      tx.onabort = () => reject(storageError(tx.error));
      tx.onerror = event => reject(storageError((event.target as IDBRequest).error ?? tx.error));
    });
  }
  async delete(id: string, kind: "study" | "distribution" | "comparison" = "study"): Promise<void> {
    if (kind !== "distribution") return this.#analyses.remove(kind, id);
    await this.migrateDistribution();
    await this.#change("distribution", (store) => store.delete(id));
  }
  async rename(id: string, title: string, kind: "study" | "distribution" | "comparison" = "study"): Promise<void> {
    title = title.trim();
    if (!title) throw new Error("Enter a study name");
    if (kind !== "distribution") return this.#analyses.rename(kind, id, title);
    await this.migrateDistribution();
    let missing = false;
    await this.#change("distribution", (store) => {
      const request = store.get(id);
      request.onsuccess = () => {
        if (!request.result) { missing = true; return; }
        store.put({ ...request.result, title });
      };
    });
    if (missing) throw new Error("Saved study was not found");
  }
  async close(): Promise<void> { (await this.#database).close(); }
}

type Approval = { proposal: string; state: string; goal: string | null; base: string; revision: number };

/** Browser controls and agent tools share serialized, durable Study mutations. */
export class StudyDocumentController {
  #bundle: StudyBundle;
  #store: StudyStore;
  #backend: StudyBackend;
  #queue: Promise<unknown> = Promise.resolve();
  #approvals = new Map<string, Approval>();
  #copy: { source: StudyBundle; value: StudyBundle } | null = null;

  private constructor(bundle: StudyBundle, store: StudyStore, backend: StudyBackend) {
    this.#bundle = bundle; this.#store = store; this.#backend = backend;
  }
  static async create(request: CreateStudy, store: StudyStore, backend: StudyBackend = new SavedStudyBackend(), signal?: AbortSignal): Promise<StudyDocumentController> {
    let bundle: StudyBundle;
    try {
      bundle = await backend.create(request, signal); signal?.throwIfAborted();
      await persist("create", () => store.create(bundle));
    } catch (error) {
      if (backend instanceof SavedStudyBackend) backend.close();
      throw error;
    }
    return new StudyDocumentController(bundle, store, backend);
  }
  static async open(id: string, store: StudyStore, backend: StudyBackend = new SavedStudyBackend()): Promise<StudyDocumentController> {
    const saved = await store.load(id);
    if (!saved) throw new Error(`Study ${id} is unavailable`);
    const bundle = backend instanceof SavedStudyBackend ? await backend.restore(saved) : await backend.validate(JSON.stringify(saved));
    return new StudyDocumentController(bundle, store, backend);
  }
  static async import(text: string, store: StudyStore, backend: StudyBackend = new SavedStudyBackend()): Promise<StudyDocumentController> {
    const bundle = await backend.validate(text);
    try { await persist("import", () => store.create(bundle)); }
    catch (error) { if (backend instanceof SavedStudyBackend) backend.close(); throw error; }
    return new StudyDocumentController(bundle, store, backend);
  }
  /** A copy of the current Study, separate from the controller's own. The copy
   * is made once per change and returned again until the Study next changes,
   * so treat it as read-only. */
  get bundle(): StudyBundle {
    if (this.#copy?.source !== this.#bundle) this.#copy = { source: this.#bundle, value: copyBundle(this.#bundle) };
    return this.#copy.value;
  }
  export(): string {
    const parts = portableParts(this.#bundle);
    const encoder = new TextEncoder();
    checkPortableSize(parts.reduce((size, text) => size + encoder.encode(text).byteLength, 0));
    return parts.join("");
  }
  /** Portable UTF-8 download without concatenating all artifacts into a JS string. */
  exportBlob(): Blob {
    const blob = new Blob(portableParts(this.#bundle), {type:"application/json"});
    checkPortableSize(blob.size);
    return blob;
  }
  close(): void { if (this.#backend instanceof SavedStudyBackend) this.#backend.close(); }

  execute(request: StudyRequest, signal?: AbortSignal): Promise<StudyOperationResult> {
    if (request.operation.kind === "apply") return Promise.reject(new Error("Apply requires explicit user approval of the current proposal"));
    return this.#execute(request, signal);
  }
  #execute(request: StudyRequest, signal?: AbortSignal): Promise<StudyOperationResult> {
    const queuedRequest = structuredClone(request);
    const operation = this.#queue.then(async () => {
      signal?.throwIfAborted();
      if (queuedRequest.expected_revision !== this.#bundle.document.revision) throw new Error("Stale Study revision; inspect the current Study and retry");
      const completed = await this.#backend.execute(this.#backend instanceof SavedStudyBackend ? this.#bundle : copyBundle(this.#bundle), queuedRequest, signal);
      if (queuedRequest.operation.kind !== "propose") signal?.throwIfAborted();
      await persist(queuedRequest.operation.kind, () => this.#store.commit(queuedRequest.expected_revision, completed.bundle));
      this.#bundle = completed.bundle;
      if (["inspect", "compare", "record_evidence"].includes(queuedRequest.operation.kind)) {
        for (const approval of this.#approvals.values()) approval.revision = completed.bundle.document.revision;
      } else this.#approvals.clear();
      return completed.result;
    });
    this.#queue = operation.catch(() => undefined);
    return operation;
  }
  /** Call only from the user's approval action; tokens stay in this controller. */
  recordUserApproval(proposal: string): string {
    const d = this.#bundle.document;
    const experiment = d.experiments[proposal];
    if (!experiment || !["planning", "counterfactual"].includes(experiment.kind) || !experiment.start_state || experiment.goal !== d.active_goal || !d.recommended_state || !experiment.result_states.includes(d.recommended_state)) throw new Error("The proposal no longer matches the active goal and recommendation");
    const token = crypto.randomUUID();
    this.#approvals.set(token, { proposal, state: d.recommended_state, goal: d.active_goal ?? null, base: experiment.start_state, revision: d.revision });
    return token;
  }
  isApprovalCurrent(token: string): boolean {
    const approval = this.#approvals.get(token), d = this.#bundle.document;
    return !!approval && d.revision === approval.revision && d.active_goal === approval.goal &&
      d.recommended_state === approval.state && d.experiments[approval.proposal]?.start_state === approval.base;
  }
  applyApprovedProposal(token: string, signal?: AbortSignal): Promise<StudyOperationResult> {
    const approval = this.#approvals.get(token);
    if (!approval || !this.isApprovalCurrent(token)) return Promise.reject(new Error("Proposal approval expired; review the current proposal again"));
    return this.#execute({ expected_revision: approval.revision, operation: { kind: "apply", proposal: approval.proposal, state: approval.state, goal: approval.goal, base_state: approval.base } }, signal);
  }
}
