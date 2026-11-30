// Build the browser engine first. Texas7k comes from the same local Tellegen case API as the live study.
import { readFileSync, writeFileSync, mkdirSync } from "node:fs";
import { gzipSync, gunzipSync } from "node:zlib";
import { createHash } from "node:crypto";
import { createPowerWaterStudy } from "../../packages/engine/dist/power-water.js";
import init from "../../packages/engine/dist/wasm-pkg/tellegen.js";
import {
  regions,
  defaultSettings,
  investments,
  makeModel,
  scenarioFor,
} from "../../apps/web/src/lib/studies/majlis-cases.ts";
const assets = new URL(
  "../../apps/web/static/examples/power-water/",
  import.meta.url,
);
const presetDir = new URL("presets/", assets);
mkdirSync(presetDir, { recursive: true });
const read = (name) => readFileSync(new URL(name, assets), "utf8");
const unzip = (name) =>
  gunzipSync(readFileSync(new URL(name, assets))).toString("utf8");
const write = (name, data) =>
  writeFileSync(
    new URL(name, presetDir),
    gzipSync(JSON.stringify(data), { level: 9 }),
  );
const fingerprint = (text) => createHash("sha256").update(text).digest("hex");
const vector = (arr) =>
  Buffer.from(arr.buffer, arr.byteOffset, arr.byteLength).toString("base64");
async function localCase(path) {
  const response = await fetch(
    new URL(
      "/api/cases/case7000/" + path,
      process.env.TELLEGEN_CASE_ORIGIN ?? "http://127.0.0.1:4878",
    ),
  );
  if (!response.ok)
    throw new Error("Texas7k case API returned HTTP " + response.status);
  return response.text();
}
await init({
  module_or_path: readFileSync(
    new URL(
      "../../packages/engine/dist/wasm-pkg/tellegen_bg.wasm",
      import.meta.url,
    ),
  ),
});
for (const regionId of Object.keys(regions)) {
  const region = regions[regionId],
    texas = regionId === "texas";
  const moduleJson = texas
    ? await localCase("case")
    : unzip("abu-dhabi/module.json.gz");
  const network = JSON.parse(
    texas ? await localCase("network") : unzip("abu-dhabi/network.json.gz"),
  );
  const profile = JSON.parse(
    texas
      ? unzip("texas7k-2020-07-15.json.gz")
      : read("abu-dhabi/august-profile.json"),
  );
  const inp = read("municipal.inp");
  const moduleSha256 = fingerprint(moduleJson);
  const modelKey = fingerprint(
    JSON.stringify([moduleSha256, inp, profile, region]),
  );
  const session = await createPowerWaterStudy(
    makeModel(regionId, network, moduleJson, inp, profile),
  );
  try {
    let first = true;
    for (const site of region.sites)
      for (const itMw of [50, 320]) {
        const settings = { ...defaultSettings(regionId), itMw },
          results = {};
        for (const option of investments) {
          const { busIds, hours, ...summary } = await session.run(
            scenarioFor(option, regionId, site.id, settings),
          );
          if (first) {
            write(regionId + "-baseline.json.gz", {
              version: 1,
              modelKey,
              moduleSha256,
              busIds,
              baselinePrices: hours.map((h) => vector(h.baselinePrices)),
            });
            first = false;
          }
          results[option] = {
            ...summary,
            hours: hours.map(({ baselinePrices, prices, ...h }) => ({
              ...h,
              prices: prices === null ? null : vector(prices),
            })),
          };
          console.log(
            regionId,
            site.id,
            itMw,
            option,
            "hours with dispatch",
            hours.filter((h) => h.costUsd !== null).length,
          );
        }
        write(site.id + "-" + itMw + ".json.gz", {
          version: 1,
          regionId,
          modelKey,
          siteId: site.id,
          settings,
          results,
        });
      }
  } finally {
    session.free();
  }
}
