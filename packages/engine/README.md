# @tellegen/engine

Read power-system cases, calculate power flow and optimal power flow in
WebAssembly, and use `Study` to preview edits, apply them, and calculate
sensitivities in the browser.

The package has no SvelteKit dependency. Host apps import the top level package and use either the direct functions or the `browserWasmTransport` facade:

```ts
import {
  browserWasmTransport,
  createStudy,
  ingestJsonDrop,
  solveModule,
} from "@tellegen/engine";
```

The wasm files are resolved relative to the package module. Host apps must serve
package asset files from `node_modules`.

A host that preloads or budgets the engine's two large assets names them by
export rather than by path: `@tellegen/engine/wasm` is the WebAssembly binary
and `@tellegen/engine/places` the populated places table. In Vite, import them
with `?url`:

```ts
import engineWasmUrl from "@tellegen/engine/wasm?url";
import placesUrl from "@tellegen/engine/places?url";
```

Elsewhere, `import.meta.resolve("@tellegen/engine/wasm")` gives the file's URL.
`syntheticPlacesUrl()` returns the places table's URL at run time.

Under a Content Security Policy the engine needs `script-src 'wasm-unsafe-eval'`
(to compile WebAssembly; never `'unsafe-eval'`) and `worker-src 'self'`: its
workers are same-origin module workers.

## Export a distribution feeder

Pass a case from `ingestDistCaseBytes`, a retained input or a PowerIO IR string to
`await exportDistCase(source, "dss")`. A power-flow session can call
`await session.export("bmopf-json")` to include its load edits. Save all files in
`result.files`, including any coordinate file. Check `result.diagnostics` and
`result.provenance` for omitted constraints and conversion risks.
See the [feeder export example](https://eigenergy.github.io/tellegen/multiconductor-pf.html#write-one-feeder).

## Browser Ingestion

Case and JSON entry points accept the original bytes:

```ts
import { ingestCase, ingestJsonDrop } from "@tellegen/engine";

const bytes = new Uint8Array(await file.arrayBuffer());
const casePayload = await ingestCase(bytes, "raw");
const jsonPayload = await ingestJsonDrop(bytes);
```

Every solvable ingest payload includes `module_json`, a PowerIO IR
module. Pass that value to `createStudy`, `solveModule`, and geographic
transforms. The engine does not expose a second network JSON boundary.
For large balanced transmission cases whose expanded PowerIO IR would exceed
string or input size limits, use `ingestCaseRetained` to keep the parsed module
in WebAssembly memory as a `BrowserBalancedInput` handle and pass it directly
to `applyGeo`, `applyLayout`, `applyDisplayGeo`, `extractGeo`, and
`createStudy`. Note that `createStudy(input, formulation, { isolated: true })`
materializes the retained module via `moduleJson()` to send to the new worker
(where the 128 MiB `MAX_ENGINE_INPUT_BYTES` limit still applies), so large
retained cases must omit `isolated: true` to stay on the input's own host.

Stored AC OPF instances retain `formulation: "acopf"` and their original
`module_json`. They use the experimental worker below, not `createStudy`.

`ingestJsonDrop(bytes)` classifies and parses JSON in one call. Its
`IngestedJsonDrop` result is discriminated by `kind`: PowerIO modules have a
`null` format; transmission and distribution results carry the selected
format; `ambiguous` and `unknown` results have a `null` payload. Historical
bare model JSON is now `unknown`; regenerate it as `pio-ir` from source data.

Every API that accepts a byte buffer rejects inputs larger than
`MAX_ENGINE_INPUT_BYTES` (128 MiB) before worker dispatch.

## Result interpretation

For AC power flow, `solveModule` and `study.currentView()` report each online
generator’s `pg` (MW) and `qg` (MVAr) in `dispatch`. The compact solution from
`study.commit()` or `study.currentSolution()` calls these fields `mw` and `mvar`.

Call `await study.acPfQLimits()` to read the PV buses still at a reactive
limit in the current AC power flow. An empty array means none remain
limited. For a single solve, pass `{ formulation: "acpf", report_q_limits: true }`
to `solveModule` and read `q_limits`.

Network and ingest topology buses carry optional `vmin_pu` and `vmax_pu` source
voltage bounds. Lowered star points and older payloads omit these fields.

Branch results retain `loading` for compatibility and add optional `loading_info`:
`basis` is `mw` for DC and `mva` for AC/conic results; `rating` uses those units;
`rating_source` distinguishes `stated` and `synthesized` limits. An unrated AC
branch omits the rating, even when the numerical model uses an internal fallback.
DC synthesized bounds are effective model bounds, not equipment thermal ratings.
`limiting_end` names the AC end with the greater apparent power.

`solveResponseToSolution` preserves this metadata and AC endpoint quantities.
`mw` is from-end active power, `pt` is to-end active power (MW), and `qf`/`qt`
are reactive power (MVAr). Each endpoint is positive from its bus into the branch.
DC omits reactive and receiving-end quantities. Missing metadata in legacy
results means unknown; it does not establish zero utilization or normal operation.
Utilization alone does not establish enforcement or economic binding.

Compact solutions also retain optional `formulation` and `status` from the solver.
If an older display payload omits the status, the outcome is unknown.

The normal browser build includes ZIP and folder imports through
`BrowserCaseCollection`, including nested archives. Call
`await collectionSupported()` before offering collection controls so custom
builds can report that the feature is unavailable. Single-file imports remain
available in builds without collections.

The engine is built on PowerIO 0.12. Saved modules record their writer version
in the `pio-ir` header. PowerIO 0.11 readers reject the 0.12 format;
modules saved by earlier releases still load. A branch rating of
positive infinity means no thermal bound and a zero rating a zero bound; display
payloads still state an unrated branch as `0`. To test a PowerIO candidate,
use the repository's dependency update script before building. Before releasing to npm, remove local candidate patches and point the
manifest and lockfile at dependency versions available from the registry.

## Experimental AC OPF

The optional AC OPF worker also supports
[distribution dispatch and AC verification](https://eigenergy.github.io/tellegen/distribution-opf.html).
Use `probeMcOpfWorker` to check availability, `inspectMcOpf` for the available
power channels and `solveMcOpf` for a linear estimate or an IVR solution.

The ordinary package contains no POUNCE WASI asset. A host must serve the
separate release download or build it from source, then probe it before offering
AC OPF:

```ts
import { probeAcOpfWorker, solveAcOpfModule } from "@tellegen/engine";

const wasmUrl = "/experimental-acopf/tellegen_acopf_wasi.wasm";
const lifetime = new AbortController();
if (!(await probeAcOpfWorker(wasmUrl, undefined, lifetime.signal)))
  throw new Error("AC OPF unavailable");
const cancel = new AbortController();
const result = await solveAcOpfModule(wasmUrl, moduleJson, cancel.signal);
// Calling cancel.abort() during AC OPF terminates its dedicated worker.
```

`moduleJson` must hold a balanced network or canonical `AcOpfInstance`. Each
call calculates AC OPF for the supplied input. Repeated calls reuse the
worker and compiled module with a fresh WASI instance for each request. Results include
LMPs and requested sensitivities. The optional fifth argument to
`solveAcOpfModule` accepts sensitivity specifications, and the sixth accepts
demand and branch-rating edits. Degenerate active sets can make derivatives
unavailable. Call `releaseAcOpfWorker()` to release the idle worker.

`acScenarioMetrics` returns cost, price coverage and population LMP dispersion
from the full solution. `solveAcScenario` returns the solved response and the
materialized input. `exportNetworkCase` writes a balanced network or AC OPF
instance with selected edits through PowerIO. An accepted AC solution passed
the nonlinear solver’s physical checks and establishes local feasibility.

See the [AC OPF asset and release instructions](https://eigenergy.github.io/tellegen/deployment.html#release-architecture-separate-ac-opf-download)
for the required license, source information, and checksum.

Probe calls accept an optional third `AbortSignal` argument. Abort it when the
owning view is disposed; a cancelled probe returns `false` and terminates its
worker. Pass the cancellation signal as the third argument to `solveAcOpfModule`.

## Synthetic Grid Generation

`createSynthSession(request, { osm?, places?, signal? })` generates a
geo-referenced transmission grid for a region, one stage per `advance()`, on a
dedicated worker. Request and report types come from `@tellegen/engine/synth`.
The populated places table ships as `dist/data/populated_places.json`;
`syntheticPlacesUrl()`, `fetchSyntheticPlaces()` and `loadSyntheticPlaces()`
locate and load it. The
[synthetic generation guide](https://eigenergy.github.io/tellegen/synthetic-generation.html)
describes the stages, the demand model and the evidence.

## Generate distribution feeders

`createDistributionSession(request, { osm, upstream?, signal? })` routes and
checks one or more street feeders in the engine. Each `advance()` runs one
planning step or solves a single operating point. Once `done`, read
`report()` and pass `await session.feeder(i)` to `createMcPfSession`. Each
input outlives its generator. Call `free()` on each input, the power-flow
session and the generator. The [distribution generation guide](https://eigenergy.github.io/tellegen/distribution-generation.html)
covers the request, service assumptions, failed checks and hourly loads.

## Simulate an OpenDSS time run

`createMcSimulation` takes the script and the files it reads, and solves a
daily, yearly, duty-cycle or time run with scheduled loads and controls off.
It has its own worker, so the page and the shared engine stay free.

```ts
import { createMcSimulation } from "@tellegen/engine/simulation";

// files: { path: string; bytes: Uint8Array }[]
const simulation = await createMcSimulation(files, "feeder/Master.dss", {
  record: { voltages: ["b12"], flows: ["line.main"] },
});
const end = await simulation.run({
  onProgress: ({ completed_steps }) => {
    bar.value = completed_steps / simulation.info.step_count;
  },
});
const loss = simulation.series("loss_p_w");
const firstVoltage = simulation.series(0); // info.channels[0]
simulation.free();
```

- `stop()` ends the run after the current batch of about 50 ms. Call `run()`
  again to go on.
- Aborting the `signal` passed to `createMcSimulation` ends the worker at once,
  also during the import. `run()` then rejects with an `AbortError`.
- A step that does not converge does not reject: `status` is
  `{ failed: { step_index, message, … } }`.

Completed steps stay readable in every case. `series` gives one value over time
and `channelsAt(step)` every recorded value at one step. Recorded values may take
up to 512 MiB, so name the buses you need for a long run on a large network.

## Data Sources

The package ships data from third parties:

- Open Power System Data. 2020. [Data Package Household Data. Version
  2020-04-15](https://data.open-power-system-data.org/household_data/2020-04-15/).
  Primary data from CoSSMic, licensed under
  [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). Tellegen uses
  differences of cumulative 2016 meter readings averaged by local hour and
  normalized to peak for three distribution demand classes.
- **GeoNames** `cities5000` populated places (`dist/data/populated_places.json`,
  which names the dump and its SHA-256): licensed under
  [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/),
  [geonames.org](https://www.geonames.org/); credit GeoNames when you
  redistribute a generated grid.
- **Natural Earth** v5.1.2 country areas (compiled into the wasm): public
  domain,
  [naturalearthdata.com](https://www.naturalearthdata.com/about/terms-of-use/).
- **Ember**, *Yearly Electricity Data*, through **Our World in Data**,
  *Energy dataset*: national electricity demand, compiled into the wasm.
  Licensed under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/);
  the table keeps each country's latest year, so changes were made. Its
  population column is Our World in Data's series, compiled from the sources
  at [ourworldindata.org/population-sources](https://ourworldindata.org/population-sources).
- **National transmission voltage levels**, compiled into the wasm from the
  operator, regulator and standards documents each entry cites.

Grids generated with `source: "osm"` contain data from OpenStreetMap, ©
OpenStreetMap contributors, under the ODbL 1.0. The
[third-party notices](https://eigenergy.github.io/tellegen/third-party-notices.html)
give the full credits.

## Migrating To 0.2

- Pass `Uint8Array` to `ingestCase`. For an existing string, use
  `new TextEncoder().encode(text)`.
- Replace `classifyJson(text)` with `await classifyJson(bytes)`. It now returns
  `{ kind, format }` instead of a kind string.
- If migrating code that imported `isStudyPackageText` from `@tellegen/svelte`,
  use `await ingestJsonDrop(bytes)`. A stored document reports `kind: "module"`;
  its payload determines whether it contains a supported balanced or
  multiconductor value.
- Update `JsonDropKind` handling: `bmopf` and `pmd` are now
  `kind: "distribution"` with a `format`; `not-json` is `unknown`; and
  `transmission` and `ambiguous` are additional outcomes.

## Generated types

`ENGINE_VERSION` is the package version. `API_SOURCE_SHA256` records the `crates/tellegen/src/api.rs` content used to generate `src/generated/api-types.ts`.

After changing a Rust record, regenerate the schemas and the TypeScript from
the repository root:

```sh
scripts/schemas.sh
npm run types
```

CI runs `scripts/schemas.sh --check`, which regenerates each schema and fails
only when the output differs from the committed file.

Rust records also generate browser result validators and Python MCP argument
models. The engine validates results from imports, power flow, OPF, studies,
settings, layouts, grid generation and RMS simulation before returning them, including results from the separate AC OPF
worker. Packed results check their array lengths and indices. Malformed results
identify the affected field; a rejected response releases any newly retained
input. The browser does not load a schema compiler at runtime. The validators
for each result family load on first use, so `parseApiResult` and
`validateApiResult` return promises; `preloadValidators(names)` loads them
ahead of time, and `@tellegen/engine/validators` exports synchronous
`parseApiResultSync` and `validateApiResultSync`, which import every validator.

HTTP metadata, solutions, saved results and streamed sensitivities use schemas
from the server's serialized Rust records. Older responses may omit newer
optional fields; supplied fields are checked. An invalid stream closes and
reports an error without replacing the previous result. Unavailable RMS extrema
keep their null JSON values and display as **Unavailable**.

Use `errorCode(error)` for solver statuses such as `infeasible` and
`not_converged`. `engineFailureContext(error)` returns the operation, stage
and available evidence when a worker or engine operation fails. A worker
failure carries `kind: "worker"`. Its evidence can include the browser event,
elapsed milliseconds, request ID, or a WebAssembly trap. An error returned
by the solver carries `kind: "engine"` and preserves the solver message and
code. A caller-imposed deadline, such as `AbortSignal.timeout(ms)` on an
isolated comparison, records a timeout while awaiting the response. These
fields can be included directly in an analysis diagnostic download.

CI runs `npm run build:engine` from the repository root, and that runs
`types:check`. Stale generated types fail the build.

Breaking changes to the generated types:

- Removing or renaming exported request or response fields.
- Changing field units, enum tags, formulation ids, solve status tags, or sensitivity operand/parameter shapes.
- Tightening a field from optional to required.

Nonbreaking changes:

- Adding optional fields.
- Adding new formulation ids, solve statuses, operands, or parameters when existing values keep their meaning.

## Release

Build and inspect the package from the repository root:

```sh
npm ci
npm run wasm
npm run build:engine
npm run pack:engine
```

`@tellegen/engine` is the lower level browser package for custom UIs and for the
Svelte package. It releases through Changesets with the other npm packages. The
hosted demo under `apps/web` is private and consumes `@tellegen/svelte` through
the same workspace file dependency used by the local examples.

## Citing

If you use this package in published work, please cite the tellegen paper:
Samuel Talkington, Frederik Geth, Qian Zhang, Le Xie, and Skyler Liu. 2026.
*Interactive Power Flow in the Browser*. The Inaugural ACM Conference on Digital
Transformation (ACM DXConf 2026), Ann Arbor, MI, USA.
[doi:10.1145/3847238.3849038](https://doi.org/10.1145/3847238.3849038). The
[repository README](https://github.com/eigenergy/tellegen#citing) has the BibTeX
entry.
