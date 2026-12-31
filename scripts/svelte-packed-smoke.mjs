import { spawn, spawnSync } from "node:child_process";
import {
  lstat,
  mkdir,
  mkdtemp,
  readFile,
  readdir,
  rm,
  writeFile,
} from "node:fs/promises";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { dirname, isAbsolute, join, relative, sep } from "node:path";
import { fileURLToPath } from "node:url";

const repoRoot = dirname(dirname(fileURLToPath(import.meta.url)));
const tmpRoot = await mkdtemp(join(tmpdir(), "tellegen-svelte-packed-"));
const packDir = join(tmpRoot, "packages");
const consumerDir = join(tmpRoot, "consumer");
const npmCacheDir = join(tmpRoot, "npm-cache");
const keepTmp = process.env.TELLEGEN_KEEP_SMOKE_TMP === "1";

function run(command, args, options = {}) {
  const cwd = options.cwd ?? repoRoot;
  console.log(`$ ${command} ${args.join(" ")}`);
  const result = spawnSync(command, args, {
    cwd,
    encoding: "utf8",
    stdio: options.capture ? ["ignore", "pipe", "inherit"] : "inherit",
    env: {
      ...process.env,
      CI: process.env.CI ?? "1",
      npm_config_cache: npmCacheDir,
      npm_config_fetch_retries: "0",
      npm_config_fetch_timeout: "15000",
    },
  });
  if (result.error) throw result.error;
  if (result.status !== 0) {
    throw new Error(
      `${command} ${args.join(" ")} failed with ${result.status}`,
    );
  }
  return result.stdout ?? "";
}

function parsePackedPath(stdout) {
  const [entry] = JSON.parse(stdout);
  if (!entry?.filename) throw new Error("npm pack did not report a tarball");
  return isAbsolute(entry.filename)
    ? entry.filename
    : join(packDir, entry.filename);
}

function packageFileSpec(path) {
  return `file:${relative(consumerDir, path).split(sep).join("/")}`;
}

async function packWorkspace(workspace) {
  const stdout = run(
    "npm",
    ["--workspace", workspace, "pack", "--pack-destination", packDir, "--json"],
    { capture: true },
  );
  return parsePackedPath(stdout);
}

async function listFiles(root) {
  const entries = await readdir(root, { withFileTypes: true });
  const files = [];
  for (const entry of entries) {
    const path = join(root, entry.name);
    if (entry.isDirectory()) {
      files.push(...(await listFiles(path)));
    } else if (entry.isFile()) {
      files.push(path);
    }
  }
  return files;
}

async function assertSveltePeer() {
  const sveltePackage = JSON.parse(
    await readFile(
      join(consumerDir, "node_modules/svelte/package.json"),
      "utf8",
    ),
  );
  const [major, minor] = String(sveltePackage.version)
    .split(".")
    .map((part) => Number(part));
  if (major !== 5 || minor < 30) {
    throw new Error(
      `consumer has svelte ${sveltePackage.version}; expected >=5.30 <6`,
    );
  }
}

async function assertTypeScriptSupported() {
  const [typescript, svelteCheck] = await Promise.all(
    ["typescript", "svelte-check"].map(async (name) =>
      JSON.parse(
        await readFile(
          join(consumerDir, "node_modules", name, "package.json"),
          "utf8",
        ),
      ),
    ),
  );
  // svelte-check loads the TypeScript *JavaScript* compiler API through
  // `require("typescript")`. TypeScript 7 is the native port: its only root
  // export is a version stub, so a consumer that resolves it dies with an
  // opaque TypeError instead of a type error. The install below passes
  // `--legacy-peer-deps`, which means npm will not quietly add a supported
  // copy to rescue it, so assert on the version this repository propagated out
  // of packages/svelte.
  const supported = String(svelteCheck.peerDependencies?.typescript ?? "");
  const major = String(typescript.version).split(".")[0];
  if (!supported.includes(`^${major}.`)) {
    throw new Error(
      `consumer resolved typescript ${typescript.version}, which svelte-check ` +
        `${svelteCheck.version} does not support (peer range "${supported}"). ` +
        `Change the typescript devDependency in packages/svelte.`,
    );
  }
}

async function writeConsumer(engineTarball, svelteTarball) {
  const sveltePackage = JSON.parse(
    await readFile(join(repoRoot, "packages/svelte/package.json"), "utf8"),
  );
  const devDependencies = Object.fromEntries(
    [
      "@sveltejs/vite-plugin-svelte",
      "svelte",
      "svelte-check",
      "typescript",
      "vite",
    ].map((name) => [name, sveltePackage.devDependencies[name]]),
  );
  // The map libraries are peers the host installs: the install below passes
  // `--legacy-peer-deps`, so nothing else would bring them in.
  const mapPeers = Object.fromEntries(
    Object.entries(sveltePackage.peerDependencies).filter(
      ([name]) => name !== "svelte" && !sveltePackage.peerDependenciesMeta?.[name]?.optional,
    ),
  );

  await mkdir(join(consumerDir, "src"), { recursive: true });
  await writeFile(
    join(consumerDir, "package.json"),
    `${JSON.stringify(
      {
        name: "tellegen-svelte-packed-smoke",
        private: true,
        type: "module",
        scripts: {
          build: "svelte-check --tsconfig ./tsconfig.json && vite build",
        },
        dependencies: {
          "@tellegen/engine": packageFileSpec(engineTarball),
          "@tellegen/svelte": packageFileSpec(svelteTarball),
          ...mapPeers,
        },
        devDependencies,
      },
      null,
      2,
    )}\n`,
  );
  await writeFile(
    join(consumerDir, "svelte.config.js"),
    `import { vitePreprocess } from "@sveltejs/vite-plugin-svelte";

export default {
  preprocess: vitePreprocess()
};
`,
  );
  await writeFile(
    join(consumerDir, "vite.config.ts"),
    `import { svelte } from "@sveltejs/vite-plugin-svelte";
import { defineConfig } from "vite";

export default defineConfig({
  plugins: [svelte()],
  build: {
    chunkSizeWarningLimit: 1200
  }
});
`,
  );
  await writeFile(
    join(consumerDir, "tsconfig.json"),
    `${JSON.stringify(
      {
        compilerOptions: {
          allowArbitraryExtensions: true,
          esModuleInterop: true,
          forceConsistentCasingInFileNames: true,
          isolatedModules: true,
          module: "ESNext",
          moduleDetection: "force",
          moduleResolution: "bundler",
          noEmit: true,
          skipLibCheck: true,
          strict: true,
          target: "ES2022",
          verbatimModuleSyntax: true,
        },
        include: ["src/**/*"],
      },
      null,
      2,
    )}\n`,
  );
  await writeFile(
    join(consumerDir, "index.html"),
    `<!doctype html>
<html lang="en">
  <head>
    <meta charset="UTF-8" />
    <meta name="viewport" content="width=device-width, initial-scale=1.0" />
    <title>tellegen packed package smoke</title>
  </head>
  <body>
    <div id="app"></div>
    <script type="module" src="/src/main.ts"></script>
  </body>
</html>
`,
  );
  await writeFile(
    join(consumerDir, "src/App.svelte"),
    `<script lang="ts">
  import type { ComponentProps } from "svelte";
  import {
    CaseFileMenu,
    IterationChart,
    IterationInspector,
    type IterationSample,
    MenuBar,
    type MenuEntry,
    type MenuSpec,
    TellegenViewer,
    classifyJson,
    formatOf,
    ingestCase,
    ingestJsonDrop
  } from "@tellegen/svelte";
  import type {
    IngestedCase,
    IngestedJsonDrop,
    JsonDropClassification
  } from "@tellegen/svelte";
  import type { TellegenMapProps } from "@tellegen/svelte/map";
  import {
    FormulationSelector,
    LearnNoteView,
    appendIteration,
    IterationChart as ComponentChart,
    MenuBar as ComponentMenuBar,
    type MenuEntry as ComponentEntry,
    type MenuSpec as ComponentMenu
  } from "@tellegen/svelte/components";

  const samples: IterationSample[] = appendIteration([{ iter: 0, inf_pr: 1 }],
    { iter: 1, inf_pr: 0.1, phase: "Restoration" });
  const row: MenuEntry = { label: "Open", run: () => {} };
  const entries: ComponentEntry[] = [row];
  const menu: MenuSpec = { id: "file", label: "File", items: entries };
  const menus: ComponentMenu[] = [menu];
  const toolbar: ComponentProps<typeof CaseFileMenu> & ComponentProps<typeof FormulationSelector> =
    { bar: true };
  void toolbar;
  // A host can show a typeset note in its own popover.
  type NoteProps = ComponentProps<typeof LearnNoteView>;
  const noteProps: NoteProps | null = null;
  void noteProps;


  const mapProps: Partial<TellegenMapProps> = {};
  const matpowerFormat = formatOf("case14.m");
  if (matpowerFormat !== "m") throw new Error("format export failed");
  const classify: (bytes: Uint8Array) => Promise<JsonDropClassification> = classifyJson;
  const ingest: (bytes: Uint8Array, format: string) => Promise<IngestedCase> = ingestCase;
  const route: (bytes: Uint8Array) => Promise<IngestedJsonDrop> = ingestJsonDrop;
  void classify;
  void ingest;
  void route;
</script>

<MenuBar {menus} />
<ComponentMenuBar {menus} />
<IterationChart iterations={samples} constraintTolerance={1e-8} />
<ComponentChart iterations={samples} />
<IterationInspector trace={{ samples, constraintTolerance: 1e-8, outcome: "cancelled" }} />
<TellegenViewer
  {...mapProps}
  caseFiles={false}
  loadDefaultCases={false}
  showFooter={false}
  docsHref="https://eigenergy.github.io/tellegen/"
  orgHref="https://github.com/eigenergy/tellegen"
  orgLabel="tellegen"
/>
`,
  );
  await writeFile(
    join(consumerDir, "src/main.ts"),
    `import { mount } from "svelte";
import { AppFooter } from "@tellegen/svelte/components";
import { MAP_PALETTE, type MapPalette, type TellegenUiConfig } from "@tellegen/svelte";
// The typesetter runs at build time; the page imports only its types.
import type { LEARN_KATEX_OPTIONS, typesetNote } from "@tellegen/svelte/learn-math";
const typeset: typeof typesetNote | null = null;
const options: typeof LEARN_KATEX_OPTIONS | null = null;
void typeset;
void options;
// A palette defined before uniform-price colouring still type-checks.
const { outline, outlineStrong, highlight, highlightSoft, selected, grey,
  greyLine, substation, substationLine, neutral } = MAP_PALETTE.light;
const palette: MapPalette = { outline, outlineStrong, highlight, highlightSoft, selected,
  grey, greyLine, substation, substationLine, neutral };
const legacy: typeof MAP_PALETTE.light = palette;
void legacy;
import engineWasmUrl from "@tellegen/engine/wasm?url";
import placesUrl from "@tellegen/engine/places?url";
import App from "./App.svelte";
import "@tellegen/svelte/styles.css";

void AppFooter;
// A host without water assets can still supply a complete configuration.
const config: TellegenUiConfig = {
  apiBase: null, acOpfWasmUrl: null, loadDefaultCases: false,
  docsHref: "/docs", orgHref: "/", orgLabel: "Grid", showFooter: false,
  theme: "dark", cartoApiKey: ""
};
void config;
// A host that preloads the engine's assets names them by export, not by path.
for (const url of [engineWasmUrl, placesUrl]) {
  if (typeof url !== "string") throw new Error("asset export is not a URL");
}

mount(App, {
  target: document.getElementById("app")!
});
`,
  );
  // The consumer imports a stylesheet for its side effect, exactly as the demo
  // does. Without the ambient declaration that is TS2882 under a TypeScript
  // that defaults `noUncheckedSideEffectImports` on, so ship it here too and
  // keep this smoke test an honest model of a downstream project.
  await writeFile(
    join(consumerDir, "src/vite-env.d.ts"),
    '/// <reference types="vite/client" />\n',
  );
}

async function assertTarballInstall() {
  const svelteInstall = join(consumerDir, "node_modules/@tellegen/svelte");
  const engineInstall = join(consumerDir, "node_modules/@tellegen/engine");
  for (const path of [svelteInstall, engineInstall]) {
    const stat = await lstat(path);
    if (stat.isSymbolicLink()) {
      throw new Error(`${path} is a symlink, not an installed package tarball`);
    }
  }
  // The map shares MapLibre and deck.gl with the host (`extraLayers`,
  // `onMapReady`), so the package must not bring copies of its own.
  for (const name of [
    "maplibre-gl",
    "@deck.gl/core",
    "@deck.gl/layers",
    "@deck.gl/maplibre",
  ]) {
    const nested = join(svelteInstall, "node_modules", name);
    if (await lstat(nested).catch(() => null)) {
      throw new Error(`@tellegen/svelte installed its own copy of ${name}`);
    }
    await lstat(join(consumerDir, "node_modules", name));
  }
}

async function assertBuildOutput() {
  const distDir = join(consumerDir, "dist");
  const files = (await listFiles(distDir)).map((file) =>
    relative(distDir, file).split(sep).join("/"),
  );
  const wasmFiles = files.filter((file) => file.endsWith(".wasm"));

  if (!files.some((file) => file.endsWith(".css"))) {
    throw new Error("consumer build did not emit a CSS asset");
  }
  if (!wasmFiles.some((file) => /tellegen_bg.*\.wasm$/.test(file))) {
    throw new Error("consumer build did not emit the engine wasm asset");
  }
  if (!files.some((file) => /populated_places.*\.json$/.test(file))) {
    throw new Error("consumer build did not emit the places table");
  }
  if (!files.some((file) => /worker/.test(file) && file.endsWith(".js"))) {
    throw new Error("consumer build did not emit the engine worker chunk");
  }
  if (!files.some((file) => /maplibre-gl-worker-[^/]+\.js$/.test(file))) {
    throw new Error(
      "consumer build did not emit the geographic map worker chunk",
    );
  }

  console.log(`packed Svelte consumer emitted ${wasmFiles.length} wasm assets`);
}

// A host typesets its own notes in Node with the package's KaTeX setup.
function assertLearnMath() {
  const tex = JSON.stringify(String.raw`\sym{x}{x} = 1`);
  const script = `
    import { KATEX_VERSION, typesetNote } from "@tellegen/svelte/learn-math";
    const note = typesetNote({
      id: "smoke", title: "Smoke", summary: "", symbols: [{ id: "x", tex: "x", meaning: "x" }],
      sensitivities: [], sections: [{ heading: "One", text: "{x}", equations: [${tex}] }],
    });
    if (!note.math.display[${tex}].includes('data-sym="x"')) throw new Error("no symbol mark");
    console.log("typeset a note with KaTeX " + KATEX_VERSION);
  `;
  run(process.execPath, ["--input-type=module", "-e", script], { cwd: consumerDir });
}

async function freePort() {
  const server = createServer();
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const { port } = server.address();
  await new Promise((resolve) => server.close(resolve));
  return port;
}

async function fetchText(url) {
  const response = await fetch(url);
  if (!response.ok)
    throw new Error(`dev server answered ${response.status} for ${url}`);
  return response.text();
}

// The dev server pre-bundles this package. Rolldown cannot pre-bundle the map's
// `?worker&url` import of MapLibre's worker, so the package's
// `./maplibre-worker` export resolves to a module that imports it at run time,
// outside the pre-bundle, under the `development` condition. Follow that chain
// the way the browser would: pre-bundled package, its worker URL module, then
// the worker. A regression stops the dev server at startup or breaks a link.
async function assertDevServer() {
  const port = await freePort();
  const base = `http://127.0.0.1:${port}`;
  const server = spawn(
    join(consumerDir, "node_modules/.bin/vite"),
    ["--host", "127.0.0.1", "--port", String(port), "--strictPort", "--force"],
    { cwd: consumerDir, stdio: ["ignore", "pipe", "pipe"] },
  );
  let output = "";
  server.stdout.on("data", (chunk) => (output += chunk));
  server.stderr.on("data", (chunk) => (output += chunk));
  const exited = new Promise((resolve) => server.on("exit", resolve));
  try {
    const deadline = Date.now() + 60_000;
    // Vite colours its banner when the environment forces colour.
    while (!output.replace(/\x1b\[[0-9;]*m/g, "").includes(base)) {
      if (server.exitCode !== null || Date.now() > deadline) {
        throw new Error(`consumer dev server did not start:\n${output}`);
      }
      await new Promise((resolve) => setTimeout(resolve, 200));
    }
    const app = await fetchText(`${base}/src/App.svelte`);
    const packagePath = app.match(
      /\/node_modules\/\.vite\/deps\/@tellegen_svelte\.js\?v=[\w]+/,
    )?.[0];
    if (!packagePath) {
      throw new Error("the dev server did not pre-bundle @tellegen/svelte");
    }
    const packageUrl = new URL(packagePath, base);
    const bundled = await fetchText(packageUrl);
    const chunkPath = bundled.match(
      /["']([^"']*maplibre-worker\.dev[^"']*)["']/,
    )?.[1];
    if (!chunkPath) {
      throw new Error("the pre-bundle does not load maplibre-worker.dev");
    }
    const chunkUrl = new URL(chunkPath, packageUrl);
    const chunk = await fetchText(chunkUrl);
    const modulePath = chunk.match(
      /new URL\(\s*["']([^"']*maplibre-worker\.js)["']/,
    )?.[1];
    if (!modulePath) {
      throw new Error(
        "maplibre-worker.dev does not point at maplibre-worker.js",
      );
    }
    const workerModule = await fetchText(new URL(modulePath, chunkUrl));
    const urlModulePath = workerModule.match(
      /["']([^"']*maplibre-gl-worker\.mjs\?worker&url)["']/,
    )?.[1];
    if (!urlModulePath) {
      throw new Error("maplibre-worker.js does not import the worker URL");
    }
    const urlModule = await fetchText(new URL(urlModulePath, base));
    const workerPath = urlModule.match(
      /["']([^"']*worker_file[^"']*)["']/,
    )?.[1];
    if (!workerPath) {
      throw new Error("the dev server did not resolve the MapLibre worker URL");
    }
    await fetchText(new URL(workerPath, base));
    console.log("packed Svelte consumer dev server serves the MapLibre worker");
  } finally {
    server.kill();
    await exited;
  }
}

try {
  await mkdir(packDir, { recursive: true });
  const engineTarball = await packWorkspace("@tellegen/engine");
  const svelteTarball = await packWorkspace("@tellegen/svelte");
  await writeConsumer(engineTarball, svelteTarball);
  run(
    "npm",
    [
      "install",
      "--no-audit",
      "--no-fund",
      "--ignore-scripts",
      "--legacy-peer-deps",
      "--package-lock=false",
    ],
    { cwd: consumerDir },
  );
  await assertSveltePeer();
  await assertTypeScriptSupported();
  await assertTarballInstall();
  if (await lstat(join(consumerDir, "node_modules/@tellegen/webmcp")).catch(() => null)) {
    throw new Error("the normal viewer must install without the optional WebMCP peer");
  }
  run("npm", ["run", "build"], { cwd: consumerDir });
  await assertBuildOutput();
  assertLearnMath();
  await assertDevServer();
  // The opt-in entry point must also survive packing and resolve the host's one protocol copy.
  const webmcpTarball = await packWorkspace("@tellegen/webmcp");
  run("npm", ["install", webmcpTarball, "--no-save", "--ignore-scripts", "--legacy-peer-deps",
    "--package-lock=false", "--no-audit", "--no-fund"], { cwd: consumerDir });
  const mainPath = join(consumerDir, "src/main.ts");
  await writeFile(mainPath, (await readFile(mainPath, "utf8")) + `
import { createTellegenWebMcpAdapter } from "@tellegen/svelte/webmcp";
import type { Controller } from "@tellegen/svelte";
import type { StagedCapacityProposal, WebMcpPlanningHost } from "@tellegen/svelte/webmcp";
function approved(host: WebMcpPlanningHost, proposal: StagedCapacityProposal): boolean {
  return host.isApproved(proposal);
}
void approved;
import type { TellegenWebMcpAdapter } from "@tellegen/webmcp";
const adapterFactory: (controller: Controller) => TellegenWebMcpAdapter = createTellegenWebMcpAdapter;
if (typeof adapterFactory !== "function") throw new Error("WebMCP adapter export is unavailable");
`);
  run("npm", ["run", "build"], { cwd: consumerDir });
} finally {
  if (keepTmp) {
    console.log(`kept smoke test workspace at ${tmpRoot}`);
  } else {
    await rm(tmpRoot, { recursive: true, force: true });
  }
}
