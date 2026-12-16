import { beforeEach, describe, expect, it, vi } from 'vitest';
import { IDBFactory, IDBObjectStore, IDBKeyRange } from 'fake-indexeddb';
import { IndexedDbStudyStore } from './study-document.js';
import type { McStudySnapshot, StudyBundle } from './index.js';

beforeEach(() => { globalThis.indexedDB = new IDBFactory(); globalThis.IDBKeyRange = IDBKeyRange; });
const snapshot = { id: 'distribution-1', title: 'Feeder', input_module: 'original', options: {}, result: {} } as McStudySnapshot;
const bundle = { document: { id: 'tx-1', title: 'Transmission', revision: 0 }, artifacts: { input: { text: 'original' } } } as unknown as StudyBundle;
async function legacy() {
  return new Promise<IDBDatabase>((resolve, reject) => {
    const request = indexedDB.open('tellegen-multiconductor-studies-v1', 1);
    request.onupgradeneeded = () => request.result.createObjectStore('snapshots', { keyPath: 'id' }).add(snapshot);
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
}

describe('saved study storage', () => {
  it('migrates once, preserves old saves, and does not resurrect a deleted save', async () => {
    const old = await legacy();
    const store = new IndexedDbStudyStore();
    await store.create(bundle);
    expect(await store.listDistribution()).toEqual([snapshot]);
    expect(await store.load('tx-1')).toEqual(bundle);
    await store.rename(snapshot.id, 'Renamed', 'distribution');
    await store.migrateDistribution();
    expect((await store.loadDistribution(snapshot.id))?.title).toBe('Renamed');
    await store.delete(snapshot.id, 'distribution');
    await store.close();
    const reopened = new IndexedDbStudyStore();
    expect(await reopened.listDistribution()).toEqual([]);
    const source = await new Promise(resolve => {
      const request = old.transaction('snapshots').objectStore('snapshots').get(snapshot.id);
      request.onsuccess = () => resolve(request.result);
    });
    expect(source).toEqual(snapshot);
    old.close(); await reopened.close();
  });
  it('keeps migration retryable when the destination write fails', async () => {
    const old = await legacy(); old.close();
    const store = new IndexedDbStudyStore();
    const original = IDBObjectStore.prototype.add;
    const add = vi.spyOn(IDBObjectStore.prototype, 'add').mockImplementation(function (this: IDBObjectStore, ...args) {
      if (this.name === 'distribution') throw new DOMException('Disk full', 'QuotaExceededError');
      return original.apply(this, args);
    });
    await expect(store.listDistribution()).rejects.toThrow('Free browser storage');
    add.mockRestore();
    expect(await store.listDistribution()).toEqual([snapshot]);
    await store.close();
  });
  it('renames a study without rewriting its artifacts and rejects a stale revision', async () => {
    const store = new IndexedDbStudyStore();
    await store.create(bundle);
    await store.rename(bundle.document.id, '  New title  ');
    expect(await store.load(bundle.document.id)).toEqual({ ...bundle, document: { ...bundle.document, title: 'New title', revision: 1 } });
    await expect(store.commit(0, { ...bundle, document: { ...bundle.document, revision: 1 } })).rejects.toThrow('revision changed');
    await expect(store.rename(bundle.document.id, ' ')).rejects.toThrow('Enter a study name');
    await store.delete(bundle.document.id);
    expect(await store.load(bundle.document.id)).toBeNull();
    await expect(store.rename(bundle.document.id, 'Gone')).rejects.toThrow('not found');
    await store.close();
  });
  it('does not restore a deleted save after another tab finishes a delayed legacy read', async () => {
    const old = await legacy(); old.close();
    const slow = new IndexedDbStudyStore();
    const fast = new IndexedDbStudyStore();
    let release!: () => void;
    let readStarted!: () => void;
    const started = new Promise<void>(resolve => { readStarted = resolve; });
    const original = IDBObjectStore.prototype.getAll;
    let delay = true;
    const getAll = vi.spyOn(IDBObjectStore.prototype, 'getAll').mockImplementation(function (this: IDBObjectStore, ...args) {
      if (this.name !== 'snapshots' || !delay) return original.apply(this, args);
      delay = false;
      const held = { result: [snapshot], onsuccess: null, onerror: null } as unknown as IDBRequest<unknown[]>;
      release = () => held.onsuccess?.call(held, new Event('success'));
      readStarted();
      return held;
    });
    try {
      const pending = slow.listDistribution();
      await started;
      expect(await fast.listDistribution()).toEqual([snapshot]);
      await fast.delete(snapshot.id, 'distribution');
      release();
      expect(await pending).toEqual([]);
      expect(await fast.listDistribution()).toEqual([]);
    } finally {
      getAll.mockRestore();
      await slow.close(); await fast.close();
    }
  });
  it('does not overwrite an existing distribution save and supports concurrent first reads', async () => {
    const old = await legacy(); old.close();
    const store = new IndexedDbStudyStore();
    const rows = await Promise.all([store.listDistribution(), store.listDistribution()]);
    expect(rows).toEqual([[snapshot], [snapshot]]);
    await expect(store.saveDistribution({ ...snapshot, title: 'overwrite' })).rejects.toThrow();
    expect(await store.loadDistribution(snapshot.id)).toEqual(snapshot);
    await store.close();
  });
});

function openRaw(name = "tellegen-studies", version?: number) {
  return new Promise<IDBDatabase>((resolve, reject) => {
    const r = indexedDB.open(name, version);
    r.onsuccess = () => resolve(r.result);
    r.onerror = () => reject(r.error);
  });
}
async function countArtifacts(db: IDBDatabase) {
  return new Promise<number>((resolve, reject) => {
    const r = db.transaction("artifacts").objectStore("artifacts").count();
    r.onsuccess = () => resolve(r.result);
    r.onerror = () => reject(r.error);
  });
}

describe("analysis manifests and immutable blobs", () => {
  it("lists and opens a v2 bundle and migrates it in a single transaction", async () => {
    await new Promise<void>((resolve, reject) => {
      const open = indexedDB.open("old", 2);
      open.onupgradeneeded = () => {
        const old = open.result;
        old.createObjectStore("studies", {keyPath:"document.id"}).add(bundle);
        old.createObjectStore("distribution", {keyPath:"id"});
        old.createObjectStore("settings");
      };
      open.onsuccess = () => { open.result.close(); resolve(); };
      open.onerror = () => reject(open.error);
    });
    const store = new IndexedDbStudyStore("old");
    expect(await store.list()).toEqual([{id:"tx-1", title:"Transmission", revision:0}]);
    expect(await store.load("tx-1")).toEqual(bundle);
    const next = { ...bundle, document:{...bundle.document, revision:1} };
    const add = IDBObjectStore.prototype.add;
    const fault = vi.spyOn(IDBObjectStore.prototype, "add").mockImplementation(function (this: IDBObjectStore, ...args) {
      if (this.name === "artifacts") throw new DOMException("test quota", "QuotaExceededError");
      return add.apply(this, args);
    });
    await expect(store.commit(0, next)).rejects.toMatchObject({code:"STORAGE_QUOTA", stage:"write", details:{required_bytes:8}});
    fault.mockRestore();
    expect(await store.load("tx-1")).toEqual(bundle);
    await store.commit(0, next);
    expect(await store.load("tx-1")).toEqual(next);
    const db = await openRaw("old");
    expect(await countArtifacts(db)).toBe(1);
    db.close();
    await store.close();
  });

  it("writes only new blobs and keeps shared data until its last owner is deleted", async () => {
    const store = new IndexedDbStudyStore();
    const archive = {input:"canonical base", analysis:{version:1 as const,case_id:"cats",formulation:"dcopf",selected:[{id:"a",cost:330}]}};
    const left = await store.saveComparison("Sites", archive);
    const right = await store.saveComparison("More", {...archive,analysis:{...archive.analysis,selected:[]}});
    const db = await openRaw();
    expect(await countArtifacts(db)).toBe(3);
    const writes = vi.spyOn(IDBObjectStore.prototype, "add");
    await store.rename(left, "Ranked sites", "comparison");
    expect(writes).not.toHaveBeenCalled();
    expect(await store.loadComparison(left)).toEqual(archive);
    await store.delete(right, "comparison");
    expect(await countArtifacts(db)).toBe(2);
    expect(await store.listComparisons()).toEqual([{id:left,title:"Ranked sites",revision:1}]);
    await store.delete(left, "comparison");
    expect(await countArtifacts(db)).toBe(0);
    writes.mockRestore(); db.close(); await store.close();
  });

  it("preserves the exact source and geography text including a leading BOM", async () => {
    const store = new IndexedDbStudyStore();
    const saved = {
      ...bundle,
      artifacts: {
        input: { kind: "powerio_ir" as const, text: "\uFEFF" + '{"name":"Δ"}' },
        geography: { kind: "geo_layer" as const, text: "\uFEFF" + '{"type":"FeatureCollection","features":[]}' },
      },
    };
    await store.create(saved);
    await store.close();
    const reopened = new IndexedDbStudyStore();
    expect(await reopened.load(bundle.document.id)).toEqual(saved);
    await reopened.close();
  });

  it("cancels an analysis save before commit and returns its ID once durable", async () => {
    const store = new IndexedDbStudyStore();
    const archive = {
      input: "canonical base",
      analysis: { version: 1 as const, case_id: "test", formulation: "dcopf", selected: [] },
    };
    const hashing = new AbortController();
    const pending = store.saveComparison("Before transaction", archive, hashing.signal);
    hashing.abort();
    await expect(pending).rejects.toMatchObject({ name: "AbortError" });
    expect(await store.listComparisons()).toEqual([]);

    const put = IDBObjectStore.prototype.put;
    for (const [event, committed] of [["success", false], ["complete", true]] as const) {
      const abort = new AbortController();
      const intercept = vi.spyOn(IDBObjectStore.prototype, "put").mockImplementation(function (this: IDBObjectStore, ...args) {
        const request = put.apply(this, args);
        if (this.name === "headers") {
          const target = committed ? this.transaction : request;
          target.addEventListener(event, () => abort.abort());
        }
        return request;
      });
      try {
        const saving = store.saveComparison("Durable", archive, abort.signal);
        if (committed) {
          const id = await saving;
          expect(await store.loadComparison(id)).toEqual(archive);
        } else {
          await expect(saving).rejects.toMatchObject({ name: "AbortError" });
          expect(await store.listComparisons()).toEqual([]);
          const db = await openRaw();
          expect(await countArtifacts(db)).toBe(0);
          db.close();
        }
        expect(abort.signal.aborted).toBe(true);
      } finally {
        intercept.mockRestore();
      }
    }
    await store.close();
  });

  it("explains a rejected Blob write without replacing earlier saves or retrying", async () => {
    const store = new IndexedDbStudyStore();
    const archive = {
      input: "shared",
      analysis: { version: 1 as const, case_id: "test", formulation: "dcopf", selected: [] },
    };
    const id = await store.saveComparison("First", archive);
    const analysis = { ...archive.analysis, selected: ["Δ"] };
    const blocked = new DOMException("Error preparing Blob/File data to be stored in object store", "UnknownError");
    const add = vi.spyOn(IDBObjectStore.prototype, "add");
    try {
      add.mockImplementationOnce(() => { throw blocked; });
      await expect(store.saveComparison("Second", { ...archive, analysis })).rejects.toMatchObject({
        code: "STORAGE_FAILURE", stage: "save_comparison", cause: blocked,
        message: expect.stringContaining("before leaving this page"),
        details: { required_bytes: new Blob([JSON.stringify(analysis)]).size },
      });
      expect(add).toHaveBeenCalledTimes(1);
      expect(await store.listComparisons()).toEqual([{ id, title: "First", revision: 0 }]);
      expect(await store.loadComparison(id)).toEqual(archive);

      const unrelated = new DOMException("Disk error", "UnknownError");
      add.mockImplementationOnce(() => { throw unrelated; });
      await expect(store.create(bundle)).rejects.toMatchObject({
        code: "STORAGE_FAILURE", stage: "write", cause: unrelated,
        message: expect.stringContaining("Disk error"),
      });
    } finally {
      add.mockRestore();
      await store.close();
    }
  });

  it("reports the new bytes and rolls back if quota fails at transaction commit", async () => {
    const store = new IndexedDbStudyStore();
    await store.create(bundle);
    const next = {
      document: { ...bundle.document, revision: 1 },
      artifacts: { ...bundle.artifacts, extra: { kind: "evidence" as const, text: "Δ" } },
    };
    const put = IDBObjectStore.prototype.put;
    const fault = vi.spyOn(IDBObjectStore.prototype, "put").mockImplementation(function (this: IDBObjectStore, ...args) {
      const result = put.apply(this, args);
      if (this.name === "headers") {
        result.addEventListener("success", () => {
          // The request's own observer runs after this listener. Queue the
          // fault after its promise continuations have seen the successful put.
          queueMicrotask(() => queueMicrotask(() => {
            Object.defineProperty(this.transaction, "error", { value: new DOMException("Disk full", "QuotaExceededError") });
            this.transaction.abort();
          }));
        });
      }
      return result;
    });
    try {
      await expect(store.commit(0, next)).rejects.toMatchObject({
        code: "STORAGE_QUOTA", stage: "write", details: { required_bytes: 2 },
      });
      expect(await store.load(bundle.document.id)).toEqual(bundle);
    } finally {
      fault.mockRestore();
    }
    await store.commit(0, next);
    expect(await store.load(bundle.document.id)).toEqual(next);
    await store.close();
  });
});
