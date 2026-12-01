// Build the UAE grid case for /water-visible from a MapToGrid export.
//
//   node scripts/datasets/uae.mjs [--export file.json[.gz]] [--regenerate /path/to/maptogrid]
//                                 [--wasm packages/engine/dist/wasm-pkg] [--check]
//
// The export is MapToGrid's OpenStreetMap grid for the UAE. By default it is read from the
// commit recorded in uae-source.json and checked against its hash. `--regenerate` rebuilds it
// from the recorded OpenStreetMap snapshot with a MapToGrid checkout instead. The script
// replaces the export's generators with one per station from uae-source.json, sets 50 Hz,
// scales demand to the cited peak and writes module.json.gz, day.json and provenance.json to
// apps/web/static/examples/uae/. `--check` then solves all 24 hours and prints the checks.
import { createHash } from "node:crypto";
import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync, existsSync } from "node:fs";
import { resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { gunzipSync, gzipSync } from "node:zlib";
import { hourModule } from "../../apps/web/src/lib/water/day.ts";

const repo = fileURLToPath(new URL("../../", import.meta.url));
const out = resolve(repo, "apps/web/static/examples/uae");
const sourcePath = fileURLToPath(new URL("uae-source.json", import.meta.url));
const source = JSON.parse(readFileSync(sourcePath, "utf8"));
const args = process.argv.slice(2);
const flag = (name) => {
  const i = args.indexOf(name);
  return i < 0 ? null : (args[i + 1] ?? "");
};

const sha256 = (data) => createHash("sha256").update(data).digest("hex");
const text = (bytes) =>
  (bytes[0] === 31 && bytes[1] === 139 ? gunzipSync(bytes) : bytes).toString(
    "utf8",
  );
const gitBlob = (spec) =>
  execFileSync("git", ["-C", repo, "show", spec], { maxBuffer: 1 << 28 });
/** Every URL anywhere in `value`. */
const urls = (value, found = new Set()) => {
  if (typeof value === "string" && value.startsWith("https://"))
    found.add(value);
  else if (value && typeof value === "object")
    for (const v of Object.values(value)) urls(v, found);
  return found;
};
const round = (x, digits = 3) => Number(x.toFixed(digits));
const km = (a, b) =>
  111.2 *
  Math.hypot(
    (a.lon - b.lon) * Math.cos((a.lat * Math.PI) / 180),
    a.lat - b.lat,
  );

/** The MapToGrid export, as JSON text. */
async function exportText() {
  const file = flag("--export");
  if (file) return text(readFileSync(file));
  const checkout = flag("--regenerate");
  if (checkout) return regenerate(resolve(checkout));
  const json = text(gitBlob(source.export.git));
  if (sha256(json) !== source.export.sha256)
    throw new Error(`${source.export.git} does not match the recorded sha256.`);
  return json;
}

/** Run MapToGrid's generator on the recorded OpenStreetMap snapshot, with the request the
 * export was made with. The checkout must be at `source.maptogrid.revision` with its
 * dependencies installed. */
async function regenerate(checkout) {
  const { maptogrid, osm } = source;
  const at = (p) => resolve(checkout, p);
  const revision = execFileSync("git", ["-C", checkout, "rev-parse", "HEAD"], {
    encoding: "utf8",
  }).trim();
  if (revision !== maptogrid.revision)
    throw new Error(
      `MapToGrid is at ${revision}; the export was made at ${maptogrid.revision}.`,
    );
  const snapshot = text(gitBlob(osm.git));
  if (sha256(snapshot) !== osm.sha256)
    throw new Error(`${osm.git} does not match the recorded sha256.`);
  const engine = at("node_modules/@tellegen/engine");
  const { buildRequest, DEFAULT_PARAMS } = await import(
    pathToFileURL(at("src/lib/engine/request.ts"))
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
  const countries = JSON.parse(
    readFileSync(at("static/data/countries-110m.geojson"), "utf8"),
  );
  const country = countries.features.find((f) => f.properties.iso_a3 === "ARE");
  const request = {
    ...buildRequest(
      { geometry: country.geometry, label: country.properties.name },
      { ...DEFAULT_PARAMS, ...maptogrid.params },
    ),
    ...maptogrid.request,
  };
  const session = new wasm.SynthSession(JSON.stringify(request), snapshot);
  try {
    while (session.stage() !== "done") session.advance();
    const json = session.module();
    const recorded = JSON.parse(json).history[0].parameters.request_sha256;
    if (recorded !== maptogrid.request_sha256)
      throw new Error(
        `The request hashes to ${recorded}, not ${maptogrid.request_sha256}.`,
      );
    return json;
  } finally {
    session.free();
  }
}
const exportJson = await exportText();
const module = JSON.parse(exportJson);
const data = module.value.data;
const buses = data.buses.map((b) => ({
  id: b.id,
  kv: b.base_kv,
  lon: b.location.x,
  lat: b.location.y,
}));

// What the export holds, for the record.
const byFuel = (generators, mw) => {
  const totals = {};
  for (const g of generators)
    totals[g.energy_source] = round((totals[g.energy_source] ?? 0) + mw(g), 1);
  return totals;
};
const before = {
  generators: data.generators.length,
  capacity_mw: byFuel(data.generators, (g) => g.pmax),
  demand_mw: round(
    data.loads.reduce((s, l) => s + l.p, 0),
    1,
  ),
  base_frequency: data.base_frequency,
};

// The day: demand as a share of its peak hour, and solar output per unit of capacity.
const { demand, solar } = source.day;
const peakMw = Math.max(...demand.mw);
const peakHour = demand.mw.indexOf(peakMw);
const day = {
  demand: demand.mw.map((mw) => round(mw / peakMw, 4)),
  solar: solar.per_kw.map((x) => round(x, 3)),
};

/** The bus a station connects at: the highest-voltage bus within `reach` km, nearest first
 * on a tie; failing that, the nearest bus. */
function siteBus(station) {
  const ranked = buses
    .map((b) => ({ ...b, d: km(station, b) }))
    .sort((a, b) => a.d - b.d);
  const near = ranked.filter((b) => b.d <= source.connection.reach_km);
  const best = near.length
    ? near.reduce((a, b) => (b.kv > a.kv ? b : a))
    : ranked[0];
  return { bus: best.id, kv: best.kv, km: round(best.d, 2) };
}

const costs = source.costs.by_technology;
const generators = [];
const stations = [];
for (const station of source.stations) {
  const site = siteBus(station);
  const cost = costs[station.technology];
  if (!cost)
    throw new Error(`No cost for ${station.technology} (${station.id}).`);
  const solarUnit = station.energy_source === "solar";
  const pmax = solarUnit ? station.mw * day.solar[peakHour] : station.mw;
  generators.push({
    bus: site.bus,
    energy_source: station.energy_source,
    pg: 0,
    qg: 0,
    pmax,
    pmin: 0,
    qmax: 0.5 * station.mw,
    qmin: -0.4 * station.mw,
    vg: 1.02,
    mbase: Math.max(100, station.mw),
    in_service: true,
    cost: {
      model: 2,
      startup: 0,
      shutdown: 0,
      ncost: 2,
      coeffs: [cost.usd_per_mwh, 0],
    },
    caps: {},
    voltage_regulation_on: true,
    regulated_bus: null,
    uid: `uae-${station.id}`,
    extras: {
      uae: {
        station: station.name,
        technology: station.technology,
        capacity_mw: station.mw,
      },
    },
  });
  stations.push({
    id: station.id,
    name: station.name,
    ...site,
    mw: station.mw,
    technology: station.technology,
  });
}
data.generators = generators;
data.base_frequency = 50;
// Equipment MapToGrid added (links across gaps in the mapped network, and transformers it
// placed) carries ratings it sized for the export's generators. With the real fleet those
// guesses leave Al Ain short; they are scaled. Mapped OpenStreetMap lines keep their ratings.
const rescaled = [];
for (const branch of data.branches) {
  const synth = branch.extras?.tellegen_synth ?? {};
  const added =
    synth.source === "interconnect" ||
    (synth.source === "synthetic" && synth.is_transformer);
  if (!added) continue;
  for (const key of ["rate_a", "rate_b", "rate_c"])
    if (branch[key] != null)
      branch[key] *= source.network.added_equipment_rating_scale;
  rescaled.push(branch.uid);
}
const scale = source.demand.peak_mw / before.demand_mw;
for (const load of data.loads) {
  load.p *= scale;
  load.q *= scale;
}
module.history.push({
  id: "uae.reconcile",
  kind: "transform",
  name: "scripts/datasets/uae.mjs",
  parameters: {
    input_sha256: sha256(exportJson),
    stations: stations.length,
    demand_scale: scale,
    added_equipment_rating_scale: source.network.added_equipment_rating_scale,
    rescaled_branches: rescaled.length,
    peak_hour: peakHour,
    base_frequency: 50,
  },
});
const moduleJson = JSON.stringify(module);
writeFileSync(
  resolve(out, "module.json.gz"),
  gzipSync(moduleJson, { level: 9, mtime: 0 }),
);
// gzip records no name and a zero mtime, so the same input gives the same bytes.

const after = {
  generators: generators.length,
  capacity_mw: byFuel(generators, (g) => g.extras.uae.capacity_mw),
  demand_mw: round(source.demand.peak_mw, 1),
  base_frequency: 50,
};
// Written as the web app's Prettier settings would format them, so `npm run lint:web` passes.
const prettier = await import("prettier");
const json = async (path, value) =>
  writeFileSync(
    path,
    await prettier.format(JSON.stringify(value), {
      ...(await prettier.resolveConfig(path)),
      filepath: path,
    }),
  );
await json(resolve(out, "day.json"), {
  hours: "Hour h is local time h:00 to h+1:00, Gulf Standard Time (UTC+4).",
  demand: day.demand,
  solar: day.solar,
  peak_hour: peakHour,
  sources: { demand: demand.source, solar: solar.source },
});
// Water plants: capacity by technology, and the electricity per m³ of that mix.
const thermal = new Set(["MSF", "MED"]);
const plants = source.plants.map(({ m3_day, source: cited, ...plant }) => {
  const mix = Object.entries(m3_day);
  const m3 = mix.reduce((sum, [, v]) => sum + v, 0);
  const kinds = new Set(
    mix.map(([t]) => (thermal.has(t) ? "thermal" : "reverse osmosis")),
  );
  const kwh = source.water.kwh_per_m3;
  return {
    ...plant,
    capacity_m3_day: m3,
    technology: kinds.size > 1 ? "thermal and reverse osmosis" : [...kinds][0],
    kwh_per_m3: round(mix.reduce((sum, [t, v]) => sum + v * kwh[t], 0) / m3, 2),
    source: cited.url,
  };
});
await json(resolve(out, "plants.json"), { plants });

await json(resolve(out, "provenance.json"), {
  script: "scripts/datasets/uae.mjs",
  script_sha256: sha256(readFileSync(fileURLToPath(import.meta.url))),
  source_sha256: sha256(readFileSync(sourcePath)),
  input: { ...source.export, sha256: sha256(exportJson) },
  maptogrid: source.maptogrid,
  openstreetmap: {
    ...source.osm,
    licence: "ODbL-1.0",
    attribution: "© OpenStreetMap contributors",
  },
  output_sha256: sha256(moduleJson),
  before,
  after,
  connection: source.connection.rule,
  rescaled_branches: {
    rule: source.network.applies_to,
    scale: source.network.added_equipment_rating_scale,
    uids: rescaled,
  },
  stations: stations.map(({ id, bus, kv, km, mw, technology }) => ({
    id,
    bus,
    kv,
    km,
    mw,
    technology,
  })),
  left_out: source.left_out.map((l) => `${l.name}: ${l.reason}`),
  assumptions: [
    source.network.reason,
    source.demand.assumption,
    source.day.solar.source.assumptions,
    source.costs.sources.gas_price.assumption,
    source.costs.sources["gas, units not published"],
    source.costs.sources.nuclear,
    ...Object.entries(source.water.cooling)
      .filter(([, c]) => c.status === "not verified")
      .map(([name, c]) => `${name} = ${c.value}: ${c.note}`),
  ],
  details:
    "scripts/datasets/uae-source.json (its sha256 is source_sha256) holds every figure with its URL and the quoted text.",
  sources: [...urls(source)].sort(),
});
console.log(
  `Wrote ${out}: ${generators.length} generators, peak hour ${peakHour}.`,
);

if (args.includes("--check")) await check(moduleJson);

/** Solve every hour and print what the case does. */
async function check(json) {
  const dir = resolve(
    flag("--wasm") || resolve(repo, "packages/engine/dist/wasm-pkg"),
  );
  if (!existsSync(resolve(dir, "tellegen.js")))
    throw new Error(
      `No engine at ${dir}; build it (npm run wasm) or pass --wasm.`,
    );
  const wasm = await import(pathToFileURL(resolve(dir, "tellegen.js")));
  wasm.initSync({ module: readFileSync(resolve(dir, "tellegen_bg.wasm")) });

  console.log("\nCapacity by operator, MW, against published figures");
  for (const row of source.checks.capacity) {
    const model = source.stations
      .filter((s) => row.operator == null || s.operator === row.operator)
      .reduce((sum, s) => sum + s.mw, 0);
    if (row.tolerance == null) {
      console.log(
        `  ${row.label.padEnd(26)} model ${model.toFixed(0).padStart(6)}  ${row.mw == null ? "no published total" : `published ${row.mw}  ${((100 * (model - row.mw)) / row.mw).toFixed(1)}%, no tolerance set`}`,
      );
      continue;
    }
    const off = (model - row.mw) / row.mw;
    const flag = Math.abs(off) > row.tolerance ? "  OUTSIDE TOLERANCE" : "";
    console.log(
      `  ${row.label.padEnd(26)} model ${model.toFixed(0).padStart(6)}  published ${String(row.mw).padStart(6)}  ${(100 * off).toFixed(1).padStart(5)}%  tolerance ${100 * row.tolerance}%${flag}`,
    );
  }
  console.log(
    `  Peak hour demand: model ${source.demand.peak_mw} MW (${source.demand.method.split(". ")[0]})`,
  );

  const technology = new Map(
    generators.map((g, i) => [i + 1, g.extras.uae.technology]),
  );
  const branchSource = data.branches.map((b) => {
    const s = b.extras?.tellegen_synth ?? {};
    if (s.synthetic_reinforcement) return "added parallel circuit";
    if (s.is_transformer) return "transformer";
    return (
      { osm: "OpenStreetMap line", interconnect: "added link across a gap" }[
        s.source
      ] ?? s.source
    );
  });
  /** Hours each branch is at its limit, by branch index. */
  const binding = new Map();
  const pad = (x, n) => x.toFixed(0).padStart(n);
  console.log(
    "\nHour  demand  solar  wind     gas  nuclear   price min to max $/MWh  lines at limit",
  );
  for (let h = 0; h < 24; h++) {
    const r = JSON.parse(
      wasm.solve_module(
        hourModule(json, day, h),
        JSON.stringify({ formulation: "dcopf" }),
      ),
    );
    if (r.status !== "optimal")
      throw new Error(`Hour ${h} does not solve: ${r.status}`);
    const mw = { solar: 0, wind: 0, gas: 0, nuclear: 0 };
    for (const d of r.dispatch) {
      const t = technology.get(d.gen);
      const kind = t.startsWith("gas") ? "gas" : t.split(" ")[0];
      mw[kind] += d.pg;
    }
    const prices = r.lmp.map((p) => p.value);
    const bound = r.flows.filter((f) => f.loading >= 0.999);
    for (const f of bound)
      binding.set(f.branch, (binding.get(f.branch) ?? 0) + 1);
    const demand = r.dispatch.reduce((sum, d) => sum + d.pg, 0);
    const low = Math.min(...prices).toFixed(2);
    const high = Math.max(...prices).toFixed(2);
    console.log(
      `${String(h).padStart(4)}  ${pad(demand, 6)}  ${pad(mw.solar, 5)}  ${pad(mw.wind, 4)}  ${pad(mw.gas, 6)}  ${pad(mw.nuclear, 7)}   ${low.padStart(7)} to ${high.padEnd(7)}      ${bound.length}`,
    );
  }
  console.log("\nBranches at their limit in any hour");
  if (binding.size === 0)
    console.log("  none: every bus has the same price in every hour");
  for (const [branch, hours] of binding) {
    const b = data.branches[branch - 1];
    console.log(
      `  ${`${b.from}-${b.to}`.padEnd(9)} ${String(hours).padStart(2)} h  ${branchSource[branch - 1]}, ${b.rate_a.toFixed(0)} MW`,
    );
  }
}
