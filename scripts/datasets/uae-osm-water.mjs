// Reproduce the workshop grid with the same controls, regional geometry and WASM library as MapToGrid.
import { readFileSync, writeFileSync, existsSync } from "node:fs";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { gzipSync, gunzipSync } from "node:zlib";
import { createHash } from "node:crypto";
import { execFileSync } from "node:child_process";

const checkout = resolve(process.argv[2] || "../maptogrid");
const assets = new URL(
  "../../apps/web/static/examples/water-visible/",
  import.meta.url,
);
const data = (name) => new URL(name, assets);
const json = (path) => JSON.parse(readFileSync(path, "utf8"));
const zip = (name, value) =>
  writeFileSync(
    data(name),
    gzipSync(typeof value === "string" ? value : JSON.stringify(value), {
      level: 9,
    }),
  );
const fromRepo = (path) => resolve(checkout, path);
const engine = fromRepo("node_modules/@tellegen/engine");
const { buildRequest, DEFAULT_PARAMS } = await import(
  pathToFileURL(fromRepo("src/lib/engine/request.ts"))
);
const { OWN_OVERPASS_PATH } = await import(
  pathToFileURL(fromRepo("src/lib/osm/hosts.ts"))
);
const wasm = await import(
  pathToFileURL(resolve(engine, "dist/wasm-pkg/tellegen.js"))
);
wasm.initSync({
  module: readFileSync(resolve(engine, "dist/wasm-pkg/tellegen_bg.wasm")),
});
wasm.synth_load_places(
  readFileSync(resolve(engine, "dist/data/populated_places.json")),
);
const countries = json(fromRepo("static/data/countries-110m.geojson")).features;
const country = countries.find((f) => f.properties.iso_a3 === "ARE");
const request = {
  ...buildRequest(
    { geometry: country.geometry, label: country.properties.name },
    { ...DEFAULT_PARAMS, source: "osm", fidelity: "high", density: "high" },
  ),
  validation: { run_ac_pf: true, run_dc_opf: true },
  calibration: { enabled: true },
  limits: { max_bus_count: 10000 },
  osm: { reinforce: true, voltage_floor_kv: 33 },
};
const endpoint = new URL(OWN_OVERPASS_PATH, "https://maptogrid.com").href;
const queries = JSON.parse(
  wasm.synth_overpass_queries(JSON.stringify(request)),
);
if (queries.length !== 1)
  throw new Error("Expected a single UAE regional Overpass query.");
const sourcePath = data("osm.json.gz");
if (!existsSync(sourcePath) || process.argv.includes("--refresh")) {
  const response = await fetch(endpoint, {
    method: "POST",
    body: new URLSearchParams({ data: queries[0] }),
    signal: AbortSignal.timeout(150000),
  });
  if (!response.ok)
    throw new Error("UAE OpenStreetMap query returned HTTP " + response.status);
  const doc = await response.json();
  if (doc.remark || !doc.elements?.length || !doc.osm3s?.timestamp_osm_base)
    throw new Error("Incomplete OpenStreetMap response.");
  zip("osm.json.gz", doc);
}
const osm = gunzipSync(readFileSync(sourcePath)).toString("utf8");
const session = new wasm.SynthSession(JSON.stringify(request), osm);
try {
  while (session.stage() !== "done") session.advance();
  const report = JSON.parse(session.report());
  if (
    report.request.source !== "osm" ||
    !report.provenance.osm?.elements ||
    report.provenance.fallback_from
  )
    throw new Error("UAE workshop requires measured OpenStreetMap topology.");
  const rawModule = session.module();
  zip("maptogrid-export.json.gz", rawModule);
  const model = JSON.parse(rawModule);
  const rawPeak = model.value.data.loads
    .filter((l) => l.in_service)
    .reduce((total, l) => total + l.p, 0);
  const operatingPeak = Math.max(...json(data("august-profile.json")).mw) * 0.5;
  for (const load of model.value.data.loads) {
    load.p *= operatingPeak / rawPeak;
    load.q *= operatingPeak / rawPeak;
  }
  model.history.push({
    id: "water-visible.background",
    kind: "transform",
    name: "Workshop demand allocation",
    parameters: {
      rawPeakMw: rawPeak,
      operatingPeakMw: operatingPeak,
      ewecAugustFraction: 0.5,
    },
  });
  const workshop = JSON.stringify(model);
  const check = new wasm.Study(workshop, "dcopf");
  try {
    if (
      JSON.parse(check.replace_edits("[]", "[]")).solution.status !== "optimal"
    )
      throw new Error("Workshop operating point is infeasible.");
  } finally {
    check.free();
  }
  const ingested = JSON.parse(
    wasm.ingest_json_drop(new TextEncoder().encode(workshop)),
  ).payload;
  const network = {
    ...ingested.view,
    id: "uae-osm",
    name: "UAE OpenStreetMap grid",
    base_mva: ingested.base_mva,
    synthetic_coords: false,
  };
  zip("module.json.gz", workshop);
  zip("network.json.gz", network);
  const places = json(
    resolve(engine, "dist/data/populated_places.json"),
  ).places.filter((row) => row[4] === "ARE");
  function site(id, name, place, junction) {
    const point = places.find((row) => row[0] === place);
    if (!point) throw new Error("Missing city reference " + place);
    const [, lon, lat] = point;
    const ranked = network.buses
      .filter((b) => b.demand_mw > 0 && b.base_kv >= 110)
      .map((b) => ({
        bus: b.id,
        distanceKm:
          111.195 *
          Math.hypot(
            b.lat - lat,
            (b.lon - lon) * Math.cos((lat * Math.PI) / 180),
          ),
      }))
      .sort((a, b) => a.distanceKm - b.distanceKm || a.bus - b.bus);
    return {
      id,
      name,
      bus: ranked[0].bus,
      junction,
      reference: { lon, lat },
      distanceKm: Number(ranked[0].distanceKm.toFixed(2)),
    };
  }
  const sites = [
    site("abu-dhabi-city", "Abu Dhabi City", "Abu Dhabi", "3"),
    site("musaffah", "Musaffah", "Musaffah", "6"),
  ];
  if (sites[0].bus === sites[1].bus)
    throw new Error("The model needs two distinct candidate connections.");
  const metadata = {
    sites,
    rawPeakMw: rawPeak,
    operatingPeakMw: operatingPeak,
    busCount: network.buses.length,
    branchCount: network.branches.length,
    osmTimestamp: report.provenance.osm.timestamp_osm_base,
  };
  writeFileSync(
    new URL(
      "../../apps/web/src/lib/studies/uae-connections.json",
      import.meta.url,
    ),
    JSON.stringify(metadata, null, "\t") + "\n",
  );
  zip("generation.json.gz", {
    generator: "MapToGrid",
    revision: execFileSync("git", ["-C", checkout, "rev-parse", "HEAD"], {
      encoding: "utf8",
    }).trim(),
    engineVersion: json(resolve(engine, "package.json")).version,
    workshop: metadata,
    request,
    report,
    endpoint,
    query: queries[0],
    sourceSha256: createHash("sha256").update(osm).digest("hex"),
    licence: "ODbL-1.0",
    attribution: "© OpenStreetMap contributors",
  });
  console.log(
    JSON.stringify({
      buses: network.buses.length,
      branches: network.branches.length,
      calibration: report.calibration.status,
      dcDispatch: report.dc_opf.status,
      acPowerFlow: report.ac_pf.status,
      osm: report.provenance.osm.counts,
      warnings: report.warnings.map((w) => w.code),
    }),
  );
} finally {
  session.free();
}
