// Run from the Tellegen worktree with Node 24+ and a built MapToGrid checkout.
import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { gzipSync } from "node:zlib";

if (!process.argv[2])
  throw new Error("Pass the local MapToGrid checkout path.");
const root = resolve(process.argv[2]);
const assets = new URL(
  "../../apps/web/static/examples/power-water/",
  import.meta.url,
);
const engine = resolve(root, "node_modules/@tellegen/engine");
const readJson = (path) => JSON.parse(readFileSync(path, "utf8"));
const write = (name, data) => {
  const text = typeof data === "string" ? data : JSON.stringify(data);
  writeFileSync(
    new URL(name, assets),
    name.endsWith(".gz") ? gzipSync(text, { level: 9 }) : text + "\n",
  );
};
const { buildRequest, DEFAULT_PARAMS } = await import(
  pathToFileURL(resolve(root, "src/lib/engine/request.ts"))
);
const wasm = await import(
  pathToFileURL(resolve(engine, "dist/wasm-pkg/tellegen.js"))
);
await wasm.default({
  module_or_path: readFileSync(
    resolve(engine, "dist/wasm-pkg/tellegen_bg.wasm"),
  ),
});
wasm.synth_load_places(
  readFileSync(resolve(engine, "dist/data/populated_places.json")),
);
const countries = readJson(
  resolve(root, "static/data/countries-110m.geojson"),
).features;
const area = countries.find((f) => f.properties.iso_a3 === "ARE");
const request = buildRequest(
  { geometry: area.geometry, label: area.properties.name },
  DEFAULT_PARAMS,
);
const session = new wasm.SynthSession(JSON.stringify(request));
try {
  while (session.stage() !== "done") session.advance();
  const report = JSON.parse(session.report());
  const payload = JSON.parse(session.ingest_view());
  if (report.calibration.status !== "converged" || !payload.view)
    throw new Error("Check the UAE generation report.");
  for (const [bus, name] of [
    [2, "Abu Dhabi"],
    [8, "Musaffah"],
  ]) {
    if (!payload.view.buses.some((b) => b.id === bus && b.name === name))
      throw new Error("Site identity changed: " + name);
  }
  write("abu-dhabi/module.json.gz", session.module());
  write("abu-dhabi/network.json.gz", {
    ...payload.view,
    id: "uae-majlis",
    name: "MapToGrid UAE",
    base_mva: payload.base_mva,
    synthetic_coords: false,
  });
  write("abu-dhabi/generation.json.gz", {
    generator: "MapToGrid",
    url: "https://maptogrid.com/?country=ARE",
    revision: execFileSync("git", ["-C", root, "rev-parse", "HEAD"], {
      encoding: "utf8",
    }).trim(),
    appVersion: readJson(resolve(root, "package.json")).version,
    engineVersion: readJson(resolve(engine, "package.json")).version,
    request,
    report,
    attribution:
      "Natural Earth (public domain), GeoNames (CC BY 4.0), Ember via Our World in Data (CC BY 4.0). Synthetic transmission grid.",
  });
} finally {
  session.free();
}
// Include full neighbouring polygons so pan/zoom never reveals an artificial rectangular coast.
const neighbors = [
  "ARE",
  "SAU",
  "OMN",
  "IRN",
  "QAT",
  "KWT",
  "IRQ",
  "YEM",
  "BHR",
  "PAK",
  "AFG",
];
const land = countries
  .filter((f) => neighbors.includes(f.properties.iso_a3))
  .map((f) => ({
    name: f.properties.name,
    rings:
      f.geometry.type === "Polygon"
        ? f.geometry.coordinates
        : f.geometry.coordinates.flat(),
  }));
write("uae-context.json", { land, rivers: [] });
