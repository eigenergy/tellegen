import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import {
  existsSync,
  mkdtempSync,
  readFileSync,
  realpathSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { createRequire } from "node:module";
import { homedir, tmpdir } from "node:os";
import { dirname, isAbsolute, join, resolve, sep } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const engine = fileURLToPath(new URL("../", import.meta.url));
const project = mkdtempSync(join(tmpdir(), "tellegen-engine-"));
const run = { cwd: project, stdio: "inherit" };
const originalFetch = globalThis.fetch;
const tsc = join(
  dirname(fileURLToPath(import.meta.resolve("typescript/package.json"))),
  "bin",
  "tsc",
);

try {
  // A release checks the exact tarball Changesets packed. Local smoke tests
  // still pack the workspace when no archive was supplied.
  const archive = process.argv[2] && resolve(process.argv[2]);
  const args = archive
    ? ["--offline", "--ignore-scripts", "--dry-run", archive]
    : ["--pack-destination", project];
  const [pack] = JSON.parse(
    execFileSync("npm", ["pack", "--json", ...args], {
      cwd: engine,
      encoding: "utf8",
    }),
  );

  const expected = JSON.parse(readFileSync(join(engine, "package.json")));
  assert.equal(pack.name, expected.name);
  assert.equal(pack.version, expected.version);
  writeFileSync(
    join(project, "package.json"),
    '{"private":true,"type":"module"}',
  );
  execFileSync(
    "npm",
    [
      "install",
      "--offline",
      "--ignore-scripts",
      "--no-audit",
      "--no-fund",
      archive || resolve(project, pack.filename),
    ],
    run,
  );

  // Scan installed bytes, including panic locations embedded in the binary.
  const installed = join(project, "node_modules", "@tellegen", "engine");
  const prefixes = [
    resolve(engine, "../.."),
    homedir(),
    process.env.CARGO_HOME,
    process.env.CARGO_TARGET_DIR,
  ]
    .filter(Boolean)
    .map((dir) => resolve(dir))
    .flatMap((dir) => (existsSync(dir) ? [dir, realpathSync(dir)] : [dir]))
    .filter((dir) => dirname(dir) !== dir)
    .map((dir) => dir + sep);
  prefixes.push("/.cargo/registry/", "\\.cargo\\registry\\");
  for (const { path } of pack.files) {
    assert.doesNotMatch(path, /(^|\/)(tests?|__tests__)\/|\.test\./);
    const bytes = readFileSync(join(installed, path));
    assert(
      !prefixes.some((prefix) => bytes.includes(prefix)),
      "Build path in " + path,
    );
    if (path.endsWith(".map")) {
      const { sources } = JSON.parse(bytes);
      assert(
        sources.length &&
          sources.every(
            (source) => !isAbsolute(source) && !source.startsWith("file:"),
          ),
        "Invalid source path in " + path,
      );
    }
  }
  const files = new Set(pack.files.map(({ path }) => path));
  for (const worker of [
    "worker.js",
    "acopf-worker.js",
    "contingency-worker.js",
    "rms-worker.js",
    "water-worker.js",
  ]) {
    assert(files.has("dist/" + worker), "Missing worker " + worker);
  }
  for (const file of files) {
    if (file.startsWith("dist/wasm-pkg/") || !/\.(js|d\.ts)$/.test(file))
      continue;
    assert(files.has(file + ".map"), "Missing source map for " + file);
  }

  // Exercise asset exports without importing a bundler or ambient Node types.
  const consumer = createRequire(join(project, "consumer.js"));
  const wasm = consumer.resolve("@tellegen/engine/wasm");
  const places = consumer.resolve("@tellegen/engine/places");
  assert.match(
    JSON.parse(readFileSync(places)).schema,
    /^tellegen\.synth-populated-places\//,
  );

  writeFileSync(
    join(project, "tsconfig.json"),
    JSON.stringify({
      compilerOptions: {
        target: "ES2022",
        module: "NodeNext",
        lib: ["ES2022", "DOM"],
        strict: true,
        skipLibCheck: false,
        types: [],
      },
      files: ["consumer.ts"],
    }),
  );
  writeFileSync(
    join(project, "consumer.ts"),
    `
    import { capabilities, createStudy, ENGINE_VERSION, parseApiResult, releaseWaterWorker } from "@tellegen/engine";
    import { ENGINE_VERSION as version, type FormulationId } from "@tellegen/engine/types";
    import "@tellegen/engine/synth";
    import type { BBox } from "@tellegen/engine/synth";
    import { parseApiResultSync } from "@tellegen/engine/validators";
    import { createMcSimulation, type McSimulationProgress } from "@tellegen/engine/simulation";

    export async function simulateDay(files: { path: string; bytes: Uint8Array }[]): Promise<McSimulationProgress> {
      const simulation = await createMcSimulation(files, "Master.dss");
      try {
        return await simulation.run();
      } finally {
        simulation.free();
      }
    }
    export type Area = { mode: FormulationId; bounds: BBox };
    export async function checkDemand(moduleJson: string) {
      const study = await createStudy(moduleJson, "dcopf");
      try {
        await study.commit("case3", {}, {}, null);
        const response = await study.demandResponse({}, {}, 2);
        const total = response.dispatch.reduce((sum, row) => sum + row.value, 0);
        if (!(Math.abs(total - 1) < 1e-5 && response.flows.length === 3 &&
              (response.minimumStepMw ?? 0) < 0 && (response.maximumStepMw ?? 0) > 0))
          throw Error("Missing demand response at the committed point");
        const stale = await study.demandResponse({ 2: 1 }, {}, 2);
        if (stale.dispatch.length || stale.flows.length ||
            stale.maximumStepMw != null || stale.minimumStepMw != null)
          throw Error("Demand response for uncommitted edits");
      } finally {
        study.free();
      }
    }
    if (ENGINE_VERSION !== ${JSON.stringify(pack.version)} || ENGINE_VERSION !== version) throw Error("Version mismatch");
    if (releaseWaterWorker()) throw Error("Unexpected water worker");
    if (!(await capabilities()).length) throw Error("No engine capabilities");
    if (!Array.isArray(await parseApiResult("capabilities", "[]"))) throw Error("Lazy validation");
    if (!Array.isArray(parseApiResultSync("capabilities", "[]"))) throw Error("Sync validation");
  `,
  );
  execFileSync(process.execPath, [tsc, "-p", project], run);
  // Node cannot fetch file URLs. Serve only the installed binary and check
  // that the loader requests the same URL that the public asset export names.
  globalThis.fetch = async (url) => {
    assert.equal(fileURLToPath(url), wasm);
    return new Response(readFileSync(wasm), {
      headers: { "Content-Type": "application/wasm" },
    });
  };
  const { checkDemand } = await import(
    pathToFileURL(join(project, "consumer.js")).href
  );
  // ENGINE_VERSION tracks npm. The embedded solver reports the separate
  // Rust crate version when it inspects a contingency study.
  const root = resolve(engine, "../..");
  const rustVersion = readFileSync(
    join(root, "crates/tellegen/Cargo.toml"),
    "utf8",
  ).match(/^version = "([^"]+)"$/m)?.[1];
  assert(rustVersion, "Missing tellegen crate version");
  const core = await import(
    pathToFileURL(join(dirname(wasm), "tellegen.js")).href
  );
  core.initSync({ module: readFileSync(wasm) });
  const input = readFileSync(join(root, "validation/evidence/studies/case3.m"));
  const payload = JSON.parse(core.ingest_case(input, "matpower"));
  await checkDemand(payload.module_json);
  const study = new core.ContingencyStudy(payload.module_json, '{"mode":"dc"}');
  try {
    const info = JSON.parse(new TextDecoder().decode(study.inspect()));
    assert.equal(
      info.engine_version,
      rustVersion,
      "Wrong packed Rust solver version",
    );
  } finally {
    study.free();
  }
  console.log(
    "Packed engine passed strict TypeScript, imports and asset checks.",
  );
} finally {
  globalThis.fetch = originalFetch;
  rmSync(project, { recursive: true, force: true });
}
