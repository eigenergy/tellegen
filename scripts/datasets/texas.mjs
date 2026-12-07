// Build the Texas7k case and its day for /water-visible/texas/.
//
//   node scripts/datasets/texas.mjs [--case case.json]
//                                   [--water apps/web/static/examples/texas/water/day.json]
//                                   [--wasm packages/engine/dist/wasm-pkg] [--check]
//
// The case is Texas7k (Texas A&M, Birchfield et al. 2017) as tellegen-server serves it as
// `case7000`: read from --case, or fetched from https://tellegen.dev/api/cases/case7000/case.
// The day is 2020-07-15 from PGLearn Texas7k (MIT), extracted by texas7k-day.py into
// scripts/datasets/texas-day.json.gz. With --water, the water network's hourly pump and plant
// draw is added to the grid before the prices are solved.
//
// Writes module.json.gz, day.json.gz, prices.json.gz and provenance.json to
// apps/web/static/examples/texas/. prices.json.gz holds each hour's dispatch cost and the
// price at every bus, from a DC OPF of that hour, for the page's precomputed results.
// `--check` then compares the cost a data center adds, estimated from those prices, with the
// cost from solving each hour again with the data center on the grid.
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync, existsSync } from "node:fs";
import { resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { gunzipSync, gzipSync } from "node:zlib";
import { hourModule } from "../../apps/web/src/lib/demos/shared/hour.ts";

const repo = fileURLToPath(new URL("../../", import.meta.url));
const out = resolve(repo, "apps/web/static/examples/texas");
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
const gz = (path, value) =>
  writeFileSync(path, gzipSync(JSON.stringify(value), { level: 9 }));

const CASE_URL = "https://tellegen.dev/api/cases/case7000/case";
const DAY = fileURLToPath(new URL("texas-day.json.gz", import.meta.url));
/** The page's opening data center: Round Rock, a 345 kV substation north of Austin. */
const DEFAULT_SITE = { bus: 140185, itMw: 100, pue: 1.25, pueDry: 1.4 };

// The case, compact.
const caseBytes = flag("--case")
  ? readFileSync(flag("--case"))
  : Buffer.from(await (await fetch(CASE_URL)).arrayBuffer());
const caseModule = JSON.parse(text(caseBytes));
const moduleJson = JSON.stringify(caseModule);
const data = caseModule.value.data;

// The day: demand at each PGLearn load bus each hour, MW.
const dayBytes = readFileSync(DAY);
const pglearn = JSON.parse(text(dayBytes));
const busIds = pglearn.busIds.map(Number);
const known = new Set(data.buses.map((b) => b.id));
const missing = busIds.filter((b) => !known.has(b));
if (missing.length)
  throw new Error(`PGLearn buses not in the case: ${missing.join(", ")}`);
const day = {
  date: pglearn.date,
  // Loads PGLearn does not cover keep the case's own demand all day.
  demand: Array(24).fill(1),
  // Texas7k has no solar generators.
  solar: Array(24).fill(0),
  busMw: {
    busIds,
    mw: pglearn.mw.map((hour) => hour.map((v) => Math.round(v * 1000) / 1000)),
  },
};

// The water network's draw, MW by bus each hour.
const waterPath = flag("--water");
const water = waterPath ? JSON.parse(readFileSync(waterPath, "utf8")) : null;
// day.json (tellegen-water-day/1) holds the baseline draw as MW by bus, one value per hour.
const solveDay = water
  ? {
      ...day,
      waterMw: Array.from({ length: 24 }, (_, h) =>
        Object.fromEntries(
          Object.entries(water.baseline.bus_mw).map(([bus, mw]) => [
            +bus,
            mw[h],
          ]),
        ),
      ),
    }
  : day;

const dir = resolve(
  flag("--wasm") || resolve(repo, "packages/engine/dist/wasm-pkg"),
);
if (!existsSync(resolve(dir, "tellegen.js")))
  throw new Error(
    `No engine at ${dir}; build it (npm run wasm) or pass --wasm.`,
  );
const wasm = await import(pathToFileURL(resolve(dir, "tellegen.js")));
wasm.initSync({ module: readFileSync(resolve(dir, "tellegen_bg.wasm")) });
const solve = (json) => {
  const r = JSON.parse(
    wasm.solve_module(json, JSON.stringify({ formulation: "dcopf" })),
  );
  if (r.status !== "optimal") throw new Error(`DC OPF: ${r.status}`);
  return r;
};

// Each hour's dispatch cost and prices.
const buses = data.buses.map((b) => b.id);
const baseCost = [];
const lmp = [];
const hourJson = [];
console.log("Hour  demand MW  cost $/h   price min to max $/MWh");
for (let h = 0; h < 24; h++) {
  const json = hourModule(moduleJson, solveDay, h);
  hourJson.push(json);
  const r = solve(json);
  const byBus = new Map(r.lmp.map((p) => [p.bus, p.value]));
  const prices = buses.map((b) => Math.round(byBus.get(b) * 100) / 100);
  baseCost.push(r.objective);
  lmp.push(prices);
  const demand = r.dispatch.reduce((sum, d) => sum + d.pg, 0);
  console.log(
    `${String(h).padStart(4)}  ${demand.toFixed(0).padStart(9)}  ${r.objective.toFixed(0).padStart(8)}   ${Math.min(...prices).toFixed(2)} to ${Math.max(...prices).toFixed(2)}`,
  );
}

gz(resolve(out, "module.json.gz"), caseModule);
gz(resolve(out, "day.json.gz"), day);
gz(resolve(out, "prices.json.gz"), {
  date: day.date,
  water: water ? true : false,
  busIds: buses,
  baseCost: baseCost.map((c) => Math.round(c * 100) / 100),
  lmp,
});

const provenance = {
  label: "Texas7k synthetic grid (Texas A&M). Not the operators' model.",
  grid: {
    name: "Texas7k (ACTIVSg7000), 2021-08-04 release",
    publisher: "Texas A&M University",
    url: "https://electricgrids.engr.tamu.edu/electric-grid-test-cases/datasets-for-arpa-e-perform-program/",
    citation:
      "A. B. Birchfield, T. Xu, K. M. Gegner, K. S. Shetye and T. J. Overbye, Grid Structural Characteristics as Validation Criteria for Synthetic Networks, IEEE Transactions on Power Systems 32(4), 2017.",
    doi: "https://doi.org/10.1109/TPWRS.2016.2616385",
    terms: "Free for commercial or non-commercial use; citation requested.",
    as_served:
      "tellegen-server case7000 (crates/tellegen-server/src/lib.rs): Texas7k_20210804.m with Texas7k_lat_long.csv, generator costs fitted",
    source_sha256: {
      "Texas7k_20210804.m":
        "a8995693b793adba4ecc874268dd6f48d05f01b7dc96ceb5f3d3b2c5d265a016",
      "Texas7k_lat_long.csv":
        "76c1b57933ae40e04d9185d1621b701cde02134ee0738c3f2546fd2680d2cffa",
    },
    case_from: flag("--case") ? "file" : CASE_URL,
    case_sha256: sha256(moduleJson),
    producer: caseModule.producer,
  },
  day: {
    date: day.date,
    source: "PGLearn Texas7k (MIT licence), 2020-07 demand file",
    url: "https://github.com/AI4OPT/pglearn-Texas7k/tree/03e2ec0f8bc23288c027b9783a60b149ed1c550f",
    licence: "PGLearn-LICENSE.txt",
    extract: "scripts/datasets/texas7k-day.py",
    extract_sha256: sha256(dayBytes),
    load_buses: busIds.length,
    clipped_negative_samples: pglearn.clippedSamples,
    clipped_mwh: pglearn.clippedMwh,
    other_loads: "Keep the case's own demand all day",
  },
  water: water
    ? {
        from: waterPath,
        day_sha256: sha256(readFileSync(waterPath)),
        solver: water.solver ?? null,
        mean_mw:
          Math.round(
            (Object.values(water.baseline.bus_mw)
              .flat()
              .reduce((a, b) => a + b, 0) /
              24) *
              10,
          ) / 10,
      }
    : "Not included",
  prices: "DC OPF of each hour, lossless, from the browser engine",
  script_sha256: sha256(readFileSync(fileURLToPath(import.meta.url))),
};
// Written as the web app's Prettier settings would format it, so `npm run lint:web` passes.
const prettier = await import("prettier");
const provenancePath = resolve(out, "provenance.json");
writeFileSync(
  provenancePath,
  await prettier.format(JSON.stringify(provenance), {
    ...(await prettier.resolveConfig(provenancePath)),
    filepath: provenancePath,
  }),
);

if (args.includes("--check")) {
  // The cost each Texas cooling choice adds over the day at the opening site: estimated
  // from the hourly prices, and from solving each hour again with its demand on the grid.
  // With --water, city water draws its treatment at the three plants and its pumping where
  // the network day puts it, as the page does.
  const { registerHooks } = await import("node:module");
  registerHooks({
    resolve: (specifier, context, next) =>
      next(
        /^\.\.?\//.test(specifier) &&
          specifier.endsWith(".js") &&
          context.parentURL?.endsWith(".ts")
          ? specifier.replace(/\.js$/, ".ts")
          : specifier,
        context,
      ),
  });
  const shared = "../../apps/web/src/lib/demos/";
  const { footprint } = await import(`${shared}shared/datacenter.ts`);
  const { loadWater, localSite } = await import(`${shared}shared/water.ts`);
  const { TREATMENT_KWH_PER_M3 } = await import(
    `${shared}texas/assumptions.ts`
  );
  let plants = [];
  let supply = null;
  if (water) {
    const root = resolve(out, "..", "..");
    const fetch0 = globalThis.fetch;
    globalThis.fetch = async (url) => {
      const path = resolve(root, `.${url}`);
      return existsSync(path)
        ? new Response(readFileSync(path))
        : new Response(null, { status: 404 });
    };
    const net = await loadWater("/examples/texas/", "texas-water");
    globalThis.fetch = fetch0;
    plants = net.plants.map((p) => ({
      ...p,
      capacity_m3_day: p.capacityM3Day,
      kwh_per_m3: TREATMENT_KWH_PER_M3,
    }));
    const local = localSite(net);
    supply = { siteOf: (bus) => net.siteByBus.get(bus) ?? local };
  }
  const a = {
    pueEvaporative: DEFAULT_SITE.pue,
    pueDry: DEFAULT_SITE.pueDry,
    litresPerKwh: 1.8,
    kwhPerM3Treatment: TREATMENT_KWH_PER_M3,
    kwhPerM3Recycled: 0.8,
  };
  const index = new Map(buses.map((b, i) => [b, i]));
  console.log(
    `\nData center at bus ${DEFAULT_SITE.bus}, ${DEFAULT_SITE.itMw} MW of computing`,
  );
  for (const [label, cooling] of [
    ["air cooled", "dry"],
    ["city water", "evaporative"],
    ["reclaimed water", "recycled"],
  ]) {
    const f = footprint(
      cooling,
      DEFAULT_SITE.bus,
      DEFAULT_SITE.itMw,
      a,
      plants,
      supply,
    );
    const mw = Object.values(f.deltas).reduce((x, y) => x + y, 0);
    let estimate = 0;
    let exact = 0;
    for (let h = 0; h < 24; h++) {
      const m = JSON.parse(hourJson[h]);
      for (const [bus, d] of Object.entries(f.deltas)) {
        estimate += lmp[h][index.get(+bus)] * d;
        m.value.data.loads.push({
          bus: +bus,
          p: d,
          q: 0,
          voltage_model: null,
          in_service: true,
          uid: `check-${bus}`,
          extras: {},
        });
      }
      exact += solve(JSON.stringify(m)).objective - baseCost[h];
    }
    console.log(
      `  ${label.padEnd(16)} ${mw.toFixed(1)} MW  from prices $${estimate.toFixed(0)}  solved $${exact.toFixed(0)}  ${((100 * (estimate - exact)) / exact).toFixed(2)}%`,
    );
  }
}
