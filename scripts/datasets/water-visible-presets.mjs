// Build the local browser engine and the UAE OSM case before regenerating all workshop presets.
import { readFileSync, writeFileSync, mkdirSync } from "node:fs";
import { gzipSync, gunzipSync } from "node:zlib";
import { createHash } from "node:crypto";
import { format } from "prettier";
import { createPowerWaterStudy } from "../../packages/engine/dist/power-water.js";
import init from "../../packages/engine/dist/wasm-pkg/tellegen.js";
import {
  regions,
  defaultSettings,
  investments,
  makeModel,
  scenarioFor,
} from "../../apps/web/src/lib/studies/water-visible-model.ts";
const assets = new URL(
  "../../apps/web/static/examples/water-visible/",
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
await init({
  module_or_path: readFileSync(
    new URL(
      "../../packages/engine/dist/wasm-pkg/tellegen_bg.wasm",
      import.meta.url,
    ),
  ),
});
for (const regionId of Object.keys(regions)) {
  const region = regions[regionId];
  const moduleJson = unzip("module.json.gz");
  const network = JSON.parse(unzip("network.json.gz"));
  const profile = JSON.parse(read("august-profile.json"));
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
        if (site.id === "abu-dhabi-city" && itMw === 50) {
          const prices = results.wet.hours.map((h) => ({
            hour: h.hour,
            baseline: h.baselineLmp,
            withFacility: h.lmp,
          }));
          if (prices.some((h) => h.withFacility === null))
            throw new Error(
              "The workshop price slide needs a dispatchable reference day.",
            );
          writeFileSync(
            new URL(
              "../../apps/web/static/water-visible/slides/price-day.json",
              import.meta.url,
            ),
            await format(JSON.stringify(prices), {
              parser: "json",
              useTabs: true,
              printWidth: 100,
            }),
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
