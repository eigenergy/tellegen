// Usage: node bench-save.mjs <captured Study bundle or create request> <engine dist>
import { execFileSync } from "node:child_process";
import { createServer } from "node:http";
import { createReadStream, readFileSync, statSync } from "node:fs";
import { resolve, sep } from "node:path";
import { setTimeout } from "node:timers/promises";
import { chromium } from "playwright";

function capture(path) {
  const data = JSON.parse(readFileSync(path, "utf8"));
  if (!data.document) return data;
  const { document: d, artifacts } = data;
  const state = Object.values(d.states).find((entry) => entry.parent == null);
  const text = (key) => artifacts[key].text;
  const view = JSON.parse(text(state.view));
  delete view.objective_kind;
  return {
    id: "cats-save-benchmark", title: "CATS baseline", formulation: state.formulation,
    input: text(state.input), base_input: text(d.base_input), solution: text(state.solution), view,
    display: {case_id:d.display.case_id, camera:d.display.camera, geo_layer:text(d.display.geography), layers:d.display.layers.map(text)},
  };
}
if (process.argv.length !== 4) throw new Error("Supply a captured Study and the built engine dist directory.");
const dist = resolve(process.argv[3]);
const input = Buffer.from(JSON.stringify(capture(process.argv[2])));
const server = createServer((req, res) => {
  const url = new URL(req.url, "http://localhost").pathname;
  if (url === "/") { res.setHeader("content-type", "text/html"); res.end("<title>CATS save benchmark</title>"); return; }
  if (url === "/input") { res.setHeader("content-type", "application/json"); res.end(input); return; }
  const file = resolve(dist, "." + url);
  if (!file.startsWith(dist + sep) || !/\.(?:js|wasm)$/.test(file) || !statSync(file, {throwIfNoEntry:false})?.isFile()) {
    res.writeHead(404).end(); return;
  }
  res.setHeader("content-type", file.endsWith(".wasm") ? "application/wasm" : "text/javascript");
  createReadStream(file).pipe(res);
});
await new Promise((ready, fail) => server.once("error", fail).listen(0, "127.0.0.1", ready));
let browser;
try {
  browser = await chromium.launch({args:["--enable-precise-memory-info"]});
  const cdp = await browser.newBrowserCDPSession();
  const page = await browser.newPage();
  await page.goto("http://127.0.0.1:" + server.address().port);
  await page.evaluate(async () => {
    window.input = await (await fetch("/input")).json();
    window.engine = await import("/study-document.js");
  });
  let running = true, peak = 0, samples = 0;
  const barrier = (async () => {
    while (running) {
      const {processInfo} = await cdp.send("SystemInfo.getProcessInfo");
      const pids = processInfo.map(p => p.id).join(",");
      const rss = execFileSync("ps", ["-o", "rss=", "-p", pids], {encoding:"utf8"}).trim().split(/\s+/).reduce((a,b) => a + Number(b)*1024, 0);
      peak = Math.max(peak, rss); samples++;
      await setTimeout(100);
    }
  })();
  let output;
  try {
    output = await page.evaluate(async () => {
      const timing = {worker_ms:0};
      const NativeWorker = Worker;
      window.Worker = class extends NativeWorker {
        constructor(...args) {
          super(...args);
          this.addEventListener("message", e => { timing.worker_ms += e.data.worker_ms ?? 0; });
        }
      };
      const transaction = IDBDatabase.prototype.transaction;
      IDBDatabase.prototype.transaction = function (...args) {
        const tx = transaction.apply(this,args);
        tx.addEventListener("error", e => {timing.idb_error = e.target.error?.message; timing.idb_code = e.target.error?.name;});
        return tx;
      };
      const store = new engine.IndexedDbStudyStore();
      const started = performance.now();
      const bundle = await engine.studyBackend.create(input);
      const created = performance.now();
      try { await store.create(bundle); } catch (e) { timing.storage_error = e.message; }
      const saved = performance.now();
      const listing = await store.list();
      Object.assign(timing, {
        worker_round_trip_validate_ms:created-started, storage_ms:saved-created,
        save_total_ms:saved-started, list_ms:performance.now()-saved,
        logical_artifact_bytes:Object.values(bundle.artifacts).reduce((sum, a) => sum + new Blob([a.text]).size, 0),
        entries:listing.length, origin_estimated_bytes:(await navigator.storage.estimate()).usage,
        endpoint_window_heap_bytes:performance.memory.usedJSHeapSize,
      });
      await store.close();
      return timing;
    });
  } finally {
    running = false;
    await barrier;
  }
  console.log(JSON.stringify({browser:browser.version(), ...output, sampled_peak_rss_bytes:peak, samples}, null, 2));
} finally {
  await browser?.close();
  server.close();
}
