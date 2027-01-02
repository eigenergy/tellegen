# Engine API Reference

Start with [a three-bus calculation](browser-example.md) for a complete
application. The `@tellegen/engine` package runs independently of Svelte.
Use the public exports in the package root.

| Task | Interface |
| --- | --- |
| Read network and geographic data | [Case and display helpers](#case-and-display-helpers) |
| Solve once or edit a study | [Module solves and studies](#solves-and-studies) |
| Check outages or time response | [Contingencies](#contingency-studies) and [RMS](#rms-dynamic-simulation) |
| Run a hydraulic simulation | [Water networks](#water-networks-experimental) |
| Run an OpenDSS time study | [Distribution time simulation](#distribution-time-simulation) |
| Build a synthetic network | [Transmission](#synthetic-grid-generation) and [distribution](#generate-distribution-feeders) |
| Connect to a server | [Transports](#transports) and [HTTP API](#http-api) |
| Validate an output | [Result validation](#result-validation) |

## Constants

- `ENGINE_VERSION`: the `@tellegen/engine` package version.
- `API_SOURCE_SHA256`: the `crates/tellegen/src/api.rs` hash the generated TypeScript types were built from.
- `FORMULATION_IDS` and `SOLVE_STATUSES`: generated enum tags from the Rust API layer.
- `FORMULATIONS` and `DEFAULT_FORMULATION`: browser UI formulation list and default formulation.

## Browser Wasm transport

- `browserWasmTransport`: object facade for the browser wasm transport.
- `createBrowserWasmTransport()`: returns the browser wasm transport facade.
- `BrowserWasmTransport`: the facade's type. It extends `EngineTransport` and
  also accepts a retained `BrowserBalancedInput` wherever a balanced module is
  expected.
- `preloadEngine()`: initializes the wasm package.

The package also exports its two large assets as files, so a host can preload
or budget them without a path into `dist`: `@tellegen/engine/wasm` is the
WebAssembly binary and `@tellegen/engine/places` the populated places table.
Vite imports them as URLs with `?url`
(`import engineWasmUrl from "@tellegen/engine/wasm?url"`).

The facade has the same methods as the direct exports:

- `classifyJson(bytes)`
- `ingestJsonDrop(bytes)`
- `ingestCase(bytes, format, layer?)`
- `ingestCaseRetained(bytes, format, layer?)`
- `parseDisplay(bytes)`
- `capabilities()`
- `solveModule(moduleJson, request)`
- `createStudy(moduleInput, formulation, options?)`

## Contingency studies

The optional `contingency` feature of `tellegen-wasm` accepts a balanced
PowerIO module and a study request. One `ContingencyStudy` handle owns the
prepared network, the operating point and the selected branch or named cases.
Use `inspect()` to read the maximum range length before calling `screen()`.
The adapter returns UTF-8 JSON and transfers an optional DC flow matrix
separately through `take_flows()`. Each result is limited to 32 MiB of JSON
and one million flow values. Release a standalone handle with `free()`.

The standard browser build includes contingency screening in the engine
WebAssembly asset. Each active contingency study runs in a dedicated module
worker. If you build the asset yourself, select `contingency` independently
of `powerio-collections`. Deploy the worker, JavaScript and WebAssembly from
the same build. The worker checks the loaded binary before opening a case.

Use `contingencySupport()` to probe availability. A missing worker or an
engine built without screening returns `{ available: false }`. Loading errors
reject the promise. Once a study opens, keep it for repeated requests.

```ts
import { openContingencyStudy } from "@tellegen/engine";

const study = await openContingencyStudy(moduleJson, {
  mode: "ac",
  outages: { kv: { low: 115, high: 500 } },
  options: { base_rating: "a", rating: "b", threshold: 1 },
});
try {
  const { total, max_length } = study.inspect();
  for (let start = 0; start < total; start += max_length) {
    const result = await study.screen({ start, length: max_length });
    console.log(result.coverage, result.report.violations);
  }
} finally {
  study.dispose();
}
```

`outages` selects branches to open in an automatic sweep. `options.monitor`
independently limits the equipment to check. Both accept a kV band or
`areas`. AC uses `options.pf` for the base and each contingency unless `setup.pf`
overrides the base solve. `operatingPoint()` returns base branch flows and
generator outputs.

Read `study.inspect().engine_version` to record the solver used. With
`setup.base: { kind: "stored" }`, `study.inspect().bring_up` records the
fixed injections used to match the stored state and the results as
controls return. Review each stage’s mismatch, voltage change and any
unsettled controls. Selecting `setup.pf.start: "solved"` alone uses the
stored voltages as a starting point without adding those injections.

For DC studies with `setup.flows: "stated_ac"` or `setup.losses: "stated"`,
check `study.inspect().stated_check` before screening. Its `worst` entry
identifies the bus with the largest active power mismatch. A positive
`mismatch_mw` means the network draws more than the stated injection.
Join `loop_branches` to `inspect().equipment` to find ties whose series
transfer could not be determined from bus balances.

Use `parseContingencyList` to inspect a local `.con` file before choosing a
network. It runs in a temporary worker and accepts the same `con` and
`dialect` fields as a study deck. The default dialect is `"psse"`.

```ts
import { parseContingencyList } from "@tellegen/engine";

const list = await parseContingencyList({ con, dialect: "tara" });
for (const note of list.notes ?? []) console.warn(note.code, note.message);
for (const row of list.cases ?? []) console.log(row.name, row.actions ?? []);
```

Empty collections are omitted. Named contingencies and actions stay in file order,
including duplicate names. Automatic rules remain in `list.automatic`.
Open a study with the original text to expand those rules and check
equipment references. A successful read alone cannot establish coverage.

For a named list, replace `outages` with `deck: { con, sub, mon }` using
local file contents. A monitor file defines its own voltage checks, so omit
`options.voltage` and `options.max_voltage_change` when supplying `deck.mon`.
A TARA deck can also supply `dialect: "tara"`, `exc`
and `includes`, a mapping from relative slash-separated names to text.
Settings and deck contents together must fit in 16 MiB. Nothing in the
deck loads files or URLs.

Ranges start at zero. List cases retain their absolute position even when
a name repeats or a case fails to resolve. DC list violations use `case`
and AC line and voltage violations use `outage` for that position.
In sweeps, `outage` identifies the one-based study branch. Join `branch`
to `inspect().equipment` for original endpoints, circuit, UID and source
row. A projected device can lack a source branch row.

Request `detail({ branch: 3 })` or `detail({ case: 0 })` on the study.
Pass `{ verify: true }` as the second argument to rebuild the contingency.
For AC continuation, supply the original `.con` text and use single slack.
The named case must contain only branch openings, open at least one active
branch and leave the network connected. For a case that also changes a
load or opens a tie treated as zero impedance, use `detail({ case: 0 })`
instead. Both methods count cases from zero.

```ts
const named = await openContingencyStudy(moduleJson, {
  mode: "ac",
  deck: { con },
  options: { pf: { slack: "single" } },
});
try {
  const { trace, detail } = await named.continuation({ case: 0 });
  console.log(trace.controlled_stop, trace.lambda);
  if (detail) console.log(detail.voltages, detail.at_limits);
  else console.log(trace.stop, trace.fold, trace.unsettled);
} finally {
  named.dispose();
}
```

`lambda` is the last opening fraction reached with active controls.
Only a full controlled opening returns `detail`. The diagnostic arc holds
controls fixed and can reach one or find a fold without a solved outage.
Pass `{ max_arc_steps: 0 }` as the second argument to disable the arc.
Compare voltage slopes in `weakest` at the same `weak_at` fraction.

In DC, `options.flow_table: true` returns branch-major MW values in
`flowTable`. The cell at row `r`, range column `c` is
`values[r * columns + c]`. Missing observations are `NaN`.

`coverage.complete` describes the scope checked. Inspect the violation
arrays separately, including entries with a zero rating and a null loading
ratio. A partial range, excluded outages, trimmed buses, missing monitors,
unsettled controls and unsolved or dropped cases prevent full coverage.
A DC prefilter can skip AC contingencies. These increment `coverage.skipped`.
Check the counts of thermal limits, rated interfaces and voltage buses to
see which constraints applied.

Call one method at a time. Pass `signal` to cancel a request and
`onProgress(completed, total)` to track a screen. Calling `stop()` terminates
the worker. A subsequent call rebuilds the study from its input snapshot.
Call `dispose()` to release the snapshot and worker permanently.

## Case and display helpers

- `formatOf(name)`: returns the powerio format token for a supported case name.
- `isDisplayFile(name)`: returns true for PowerWorld `.pwd` display files.
- `classifyJson(bytes)`: asynchronously classifies JSON bytes and returns
  `{ kind, format }`.
- `ingestJsonDrop(bytes, { retain })`: classifies and parses a JSON drop in one
  call. With `retain: true`, a multiconductor module stays parsed in the engine
  and the payload's `input` holds a `BrowserMcInput` in place of `module_json`
  (see [Multiconductor PF](multiconductor-pf.md)). `ingestDistCaseBytes(bytes,
  format, { retain })` takes the same option.
- `exportDistCase(source, format, options)` writes one multiconductor feeder.
  Pass an opened case, its PowerIO IR text or a retained input. Save every file
  in `files` together. Check `diagnostics` and [planning limits](multiconductor-pf.md#planning-limits-and-conversion)
  before using the converted network.
- `ingestCase(bytes, format, layer?)` returns the PowerIO module, display
  data, summary and topology. To attach coordinates in the same call, pass
  the `layer` string from `parseGeo`. On success, `module_json` includes the
  coordinates and `applied` contains the placed view and match report. The
  top-level view and summary still describe the source. If the layer could
  not be applied, the original case is returned without `applied`. Use
  `applyGeo` separately for the placement error.
- `ingestCaseRetained(bytes, format, layer?)` parses a balanced transmission
  case and keeps the `PioModule` in WebAssembly memory as a
  `BrowserBalancedInput` handle (`input`) instead of serializing `module_json`
  across the worker boundary. Pass that handle directly to `applyGeo`,
  `applyLayout`, `applyDisplayGeo`, `extractGeo`, and `createStudy`; call
  `input.moduleJson()` only when you need the PowerIO IR text on demand, and
  call `input.free()` when finished. When the layer applies, `input` and
  `applied.input` are the same handle, and it holds the module with the layer
  applied. `ingestCase` differs here: its top-level `module_json` stays the
  original case.
- `parseDisplay(bytes)`: parses PowerWorld display data for diagram overlays.

`ingestJsonDrop` returns a discriminated `IngestedJsonDrop` union:

| `kind`                   | `format` | `payload`          |
| ------------------------ | -------- | ------------------ |
| `module`                 | `null`   | balanced or multiconductor payload |
| `transmission`           | `string` | `IngestedCase`     |
| `distribution`           | `string` | `IngestedDistCase` |
| `ambiguous` or `unknown` | `null`   | `null`             |

Use the `kind` discriminant before reading `payload`. `format` carries the
reader selected for transmission and distribution documents.

<a id="solves-and-studies"></a>

## Calculate from a module or edit a Study

DC requests and Study options accept `branch_susceptance_formula`. See the
[DC optimality compatibility matrix](formulations.md#dc-compatibility) for tokens, equations,
benchmark assumptions and persistence semantics.

- `capabilities()`: returns available formulations, operands, and parameters.
- `solveModule(moduleJson, request)`: runs the requested power flow or OPF on the supplied PowerIO module. A
  `dcopf` request may carry `constraints`, linear limits on branch flows, bus
  net injections, and generator outputs; the response's `constraints` block
  reports each row's value and shadow price. See
  [Formulations](formulations.md#linear-constraints).
  An `acpf` request may set `start: "case"` to start Newton from stored
  bus voltages. Set [`ac_options`](formulations.md#ac-power-flow-controls)
  to adjust Newton convergence, fallback starts and reactive limits for
  this solve. The response's `iterations.count` sums Newton steps across
  all reactive limit rounds and starts. The `initialization` field records
  the requested start, the strategy that converged
  (`used: "case" | "flat" | "perturbed"`), and `attempts`
  including failed starts. A perturbed success also gives its one-based
  `restart` number. Compact browser and server solutions retain this block.
  Older saved results may omit it.
- `createStudy(moduleInput, formulation, options?)`: prepares a browser `Study`
  for repeated edits and calculates its starting operating point. Accepts
  either PowerIO IR text (`string`) or a retained `BrowserBalancedInput` from
  `ingestCaseRetained`. When `options.isolated` is `true`, a retained input
  must be materialized via `moduleJson()` and sent to `study_new` in the
  dedicated worker; if the expanded IR exceeds `MAX_ENGINE_INPUT_BYTES`
  (128 MiB), construction fails the worker's input-size check even when the
  original source file fit. Leave `isolated` unset (or `false`) for large
  retained cases so the `Study` runs on the input's own host without
  serializing IR text.
- `Study` / `BrowserStudy`: browser handle with:
  - `currentSolution()`
  - `preview(deltas, rates?)`
  - `demandResponse(deltas, rates, bus)` returns the signed change in
    from-terminal MW and generator output per MW of added demand at `bus`.
    Pass the complete edits at the committed DC OPF solution. A step `s`
    in MW starts from the **committed demand**. Multiply the coefficients
    by `s` only if `minimumStepMw < s && s < maximumStepMw` and the
    resulting demand is nonnegative. Stale edits, nonunique dispatch,
    unresolved changes in binding constraints and unsupported formulations
    return empty lists without bounds. For an exact solve, including
    either endpoint, call `commit` with the **total edits from the
    original case**. For example, if you already added 2 MW and want
    another 1 MW, use `s = 1` to estimate and a 3 MW edit to commit.
  - `commit(caseId, deltas, rates, target)`
  - `sensitivity(caseId, deltas, rates, target)` can return a price
    derivative even when the next edit cannot be predicted reliably.
    For a DC estimate, pass the same complete committed `deltas` and
    `rates` to both `sensitivity` and `demandResponse` for the same bus.
    Calling `sensitivity` with different edits invalidates the interval and
    commits a new DC OPF operating point if the solve succeeds. Request
    the interval again at that point.
  - `saveModule()`
  - `saveSolutionModule()` for an exact DC OPF result
  - `plan(spec, signal?)` for a read only, bounded capacity planning run on a
    disposable Study clone
  - `export(format)`
  - `free()`

`deltas` are demand changes in MW keyed by bus. `rates` are thermal rating
changes keyed by branch (MW for DC OPF and MVA for SOCWR). A key is the original numeric id (bus id, 1-based
branch position) or a PowerIO row uid string when the source carries one.
`ingestCase` returns `null` for topology and view UIDs when the source has none;
calculation results omit absent UIDs.
Three-winding transformers remain typed in the retained module, while topology and
view payloads include their lowered star rows so the rendered graph matches the
solver. Those display-only rows have `editable: false`; persist edits only on
canonical rows. Closed transmission switches, in-service storage, and
in-service HVDC links are rejected until their solver models are implemented.
`n_bus` and `n_branch` count canonical typed rows;
`n_analysis_bus` and `n_analysis_branch` count the lowered topology rows. The
analysis counts are optional in TypeScript so clients remain compatible with
older engine builds.
`target` is `{ bus }` for the LMP/demand column,
`{ branch }` for the LMP/rating column (nonzero only on binding lines), or
`null` for no column.

Call `free()` when a host app discards a study.

`CapacityPlanSpecJson` accepts a weighted LMP objective, canonical
candidate branch identities, MW bounds and increments, a final line count,
and a maximum number of DC OPF runs. `BrowserStudy.plan` tests proposed
ratings on a copy of the committed PowerIO module. The returned
`CapacityPlanOutcomeJson` describes the proposal. Cancelling planning leaves
the interactive Study ready for further edits.

## RMS dynamic simulation

Runs execute in a dedicated worker (`rms-worker.js`) with its own wasm
instance, so a run never blocks the page or the static-study worker.

- `rmsSupport()`: `{ rms, experimental }` for this engine build.
- `looksLikeDyr(text)`: whether text reads as PSS/E dynamic data.
- `openRmsCase(moduleJson, dyrText, options?)`: prepare a case once
  (`options`: `load_model` and the `RmsOptions` fields). Resolves to a
  `BrowserRmsCase`.
- `BrowserRmsCase.inspection`: the linked models, elements, initial residual,
  reference unit, held units and notes, without a run.
- `BrowserRmsCase.flatCheck(seconds = 2)`: the largest speed and voltage drift
  of a run without events.
- `BrowserRmsCase.run(request, { signal, onProgress, criteria })`: run the
  events (`RmsEvent[]`, default 20 s at 2.5 ms, recorded every 10 ms) and
  resolve to an `RmsRun`: `time`, `keys`, `series(key)` (a zero-copy view of
  one transferred buffer), the Rust `screening`, `notes`, `events`, `steps`,
  `newtonIterations`, `outputStep` and `workerMs`. Keys are the engine's
  channels (`vm:`, `omega:`, `delta:`, `pe:`, `pl:`, `ql:`) and the derived
  `coi:f`, `coi:omega`, `coi:delta` and `f:<bus>`. Aborting `signal`
  terminates the RMS worker; the case reopens itself on its next call.
- `BrowserRmsCase.linear(request?, { signal })` (experimental): modes with
  participation factors; throws `ExperimentalUnavailable` without the feature.
- `rmsDynamize(moduleJson, dyrText, request)` and `rmsLibrary()`
  (experimental): default dynamics with typical parameters.
- `setRmsWorkerFactory(factory)`: supply the worker (tests, custom bundling).

The request, inspection, options and screening types are generated from the
Rust schema (`src/generated/rms-types.ts`, checked by `npm run types:check`).

## Water networks (experimental)

The water engine is a separate WASI asset, configured by URL like the AC OPF
worker and never bundled (see [Water networks](water-networks.md)). Every call
takes that URL; calls share one kept worker and a busy worker gets a sibling.
`opts` is `{ onProgress, signal }`: aborting terminates the call's worker.

- `probeWaterWorker(url)`: whether the asset loads; a success keeps the
  worker ready.
- `parseWaterInp(url, text, { crs?, layers? })`: the network (`WaterCase`):
  nodes, links, tanks, pumps, coordinates, diagnostics, and what it cannot
  simulate. `crs` names the file's EPSG code; `layers` are `.geo.json`
  documents from `parseGeo` that place nodes and route links.
- `simulateWater(url, text, options?, opts?)`: a `WaterSimulation`.
  `options.method` is `"Automatic"` (default), `"Gga"`, `"Content"` or
  `"Nc"`; `options.gga` sets GGA's limits. Progress reports a `Layout`, then
  each `Instant` with its step and the method that solved it.
- `scheduleWaterPumps(url, text, problem, formulation?, options?, opts?)`
  and `waterScheduleBound(url, text, problem, opts?)`: a pump schedule and
  its convex lower bound. `optimizeWaterEnergy` and `waterEnergyBound` do
  the same for one instant.
- `releaseWaterWorker()`: terminate the idle kept worker.

### Control a run

Use `await probeWaterWorker(url, { control: true })` to check for the
controlled water asset. Pass `control` in the final options of
`simulateWater`, `optimizeWaterEnergy` or `scheduleWaterPumps` to select
a `WaterOutcome`. Calls without `control` keep their original return types.
The engine loads the control helpers on the first controlled water call.
When serving the package directly, retain the generated chunks alongside
the entry module.

```ts
const run = await scheduleWaterPumps(url, text, problem, "nc", {}, {
  control: { time_limit_s: 30, max_iterations: 500, checkpoint_interval_s: 2 },
  signal,
  onProgress(event) {
    if ("event" in event && event.event === "iteration") {
      console.log(event.iteration, event.primal_infeasibility);
    }
  },
});
if (run.kind === "solved") console.log(run.result.cost);
else console.log(run.stopped.reason, run.stopped.max_violation);
```

The reactor starts its elapsed clock and optional deadline just before
reading the network. Both include hydraulic preparation. The positive integer cap
counts POUNCE iterations across stages, refits and instants. Set the
checkpoint interval to zero for a diagnostic at each callback. The
default interval is two seconds. A stopped run carries the latest available
scaled POUNCE residual or null. Physical feasibility and the optimization
response are unavailable. A cooperative simulation stop can include
`partial` with completed instants. Aborting the worker returns
`partial: null` and the last received diagnostics. Keep the `Layout` and
`Instant` events to display any completed states after an abrupt abort.

### Compare schedules

For a schedule and its bound, pass the same problem to both calls.
Use `energy.efficiency: "Network"` to read the file's efficiency curves or
global efficiency. Omission uses a constant 75%. Use `{ Constant: 0.8 }`
to supply a fixed efficiency of 80%. Separately, `prices: "Network"`
uses the file's prices per kWh and rejects nonzero peak demand charges.
Scheduling samples timed controls at each period start and skips pressure
and tank-level switches and `[RULES]`.

The water records are generated from the Rust types
(`src/generated/water-types.ts`, checked by `npm run types:check`; inputs
follow serde's deserialize contract, so defaulted fields are optional, and
outputs its serialize contract, so every field is present).

## Distribution time simulation

`@tellegen/engine/simulation` runs the daily, yearly, duty-cycle or time study of
an OpenDSS script in a worker of its own. Import it apart from the package root.

```ts
import { createMcSimulation } from "@tellegen/engine/simulation";

const simulation = await createMcSimulation(files, "feeder/Master.dss", {
  record: { voltages: ["all"] },
});
const progress = await simulation.run({
  onProgress: (now) => console.log(now.completed_steps),
});
const supply = simulation.series("source_p_w");
simulation.free();
```

- `createMcSimulation(files, main, request?, signal?)`: reads the script at
  `main` among `files` (`{ path, bytes }`), factors the network and solves the
  first step. `request` sets the solver options, what to record and whether to
  leave automatic controls off. Aborting `signal` ends the worker at once.
- `run({ maxSteps?, onProgress? })`: solves further steps and resolves with the
  progress at the end, at a failed step or after `stop()`. Another `run` goes on
  from there.
- `info`: the step count and length, the recorded channels and the import's
  warnings. `series(column)` returns one value over the completed steps and
  `channelsAt(step)` all channels at one step.
- `free()`: ends the worker and its memory.

The recorded numbers can take up to 512 MiB; record fewer buses for a longer
study. [Multiconductor AC power flow](multiconductor-pf.md) describes what a
study models and the same run from the command line.

## Synthetic grid generation

- `createSynthSession(request, { osm?, places?, signal? })`: opens a staged
  generation on a dedicated synthetic worker and
  returns a `BrowserSynthSession`:
  - `advance({ withPreview? })` runs one stage (`context`, `site_buses`,
    `topology`, `electrify`, `dc_opf`, `calibrate` once per iteration,
    `ac_pf`, `finalize`) and returns its `StepOutcome`;
  - `run(onStep?, signal?)` loops it and resolves to the `GenerationReport`;
  - `preview()` returns transferred typed arrays for binary map layers;
  - `report()`, `takeModule()` (pio-ir with bus locations and branch routes),
    `ingest()` (the `IngestedCase` a dropped `.pio.json` of that module
    produces; `coords_method: "generated"` marks its synthetic
    coordinates as sites on real geography), and `exportGridfm()`;
  - `ingestWithStudy(formulation?)` resolves to `{ payload, study }`: the
    payload of `ingest()` and a promise of a Study of the same module, which
    builds on the study worker while the payload is prepared;
  - `cancel(reason?)` terminates the synthetic worker (interactive studies
    are untouched), and `free()` releases the session;
  - `hostKind` is `"worker"`, or `"direct"` when the page runs it.
- `generateSynthetic(request, options?)`: every stage in one request; returns
  `{ moduleJson, report, ingest }`.
- `syntheticOverpassQueries(request)`: the Overpass QL for a region, one query
  per bounding box. Pass the fetched documents as the `osm` option with
  `source: "osm"`.
- `loadSyntheticPlaces(bytes)`, `fetchSyntheticPlaces()`, `syntheticPlacesUrl()`:
  the GeoNames places table (CC BY 4.0) shipped as
  `data/populated_places.json`; sessions load it on first use.
- Refusals reject with `SynthEngineError`, whose `code` is one of
  `invalid_request`, `region`, `places`, `osm`, `osm_insufficient` (with bus
  and branch counts), `build`, `engine`, `state`, `cancelled`.
- `@tellegen/engine/synth` exports the generated request and report types;
  `synthSchema`, exported from the package root, validates a pasted request
  at run time.

See [Synthetic Grid Generation](synthetic-generation.md) for the pipeline.

## Generate distribution feeders

`createDistributionSession(request, { osm, upstream?, signal? })` runs the
[distribution generator](distribution-generation.md) in the engine worker.
The package root exports `DistributionRequest`, `DistributionProgress`,
`DistributionReport`, `DistributionDemand` and `BrowserDistributionSession`
as TypeScript types. Use `advance()` until `done`, then `report()` for the
design checks. `feeder(index, demand?)` returns a retained `BrowserMcInput`
for a passing design. Call `free()` or abort the signal to release the
session. Already returned inputs remain available.

<a id="migrating-to-02"></a>

## Compatibility with earlier import code

- `ingestCase` accepts a `Uint8Array`. Encode an in-memory string with
  `new TextEncoder().encode(text)`. Use `new Uint8Array(await file.arrayBuffer())`
  for a browser `File`.
- `classifyJson` takes bytes, is asynchronous, and returns
  `{ kind, format }`: `const { kind, format } = await classifyJson(bytes)`.
- `@tellegen/svelte` no longer exports `isStudyPackageText`. For classification
  only, check
  `(await classifyJson(bytes)).kind === "module"`. To identify the module value
  family and parse the drop, use `await ingestJsonDrop(bytes)`.
- `JsonDropKind` uses `transmission` and `distribution` with a separate
  `format`, plus `ambiguous` and `unknown`. The former `bmopf` and `pmd` kinds
  are distribution formats. The former `not-json` is now `unknown`.

## Types

Public types include:

- `SolveRequest`, `SolveResponse`, `ProblemCaps`, `PowerFlowStart`, `SolveDiagnostic`
- `LinearConstraint`, `ConstraintTerm`, `ConstraintTermKind`, `ConstraintResult`
- `SensRequest`, `SensitivityMatrix`, `SensitivityColumn`
- `Network`, `NetworkBus`, `NetworkBranch`
- `Solution`, `SolveIteration`, `DemandDeltas`
- `ImplicitObjectiveJson`, `CapacityPlanSpecJson`, `CapacityPlanOutcomeJson`
- `IngestedJsonDrop`, `JsonDropClassification`, `JsonDropKind`
- `BrowserFormulation`, `FormulationId`, `SolveStatus`

The generated file is committed at `packages/engine/src/generated/api-types.ts` and checked in CI.

Join `flows` to `NetworkBranch.id` by `branch`. A branch with `status: 0` is
out of service. A branch with `status: 1` can still be on an unsupplied
island. Use the topology for coverage checks as the map can omit branches
without coordinates. The browser `Solution` calls the from-end active power
`mw` where `SolveResponse` uses `pf`. Both use the same
[branch numbers and terminal signs](formulations.md#branch-flow-results).


<a id="transports-transports"></a>

## Transports

The transport boundary is the line between a host app and the tellegen engine.

<a id="transports-browser-wasm"></a>

### Browser Wasm

`@tellegen/engine` ships the browser wasm transport today. It wraps the `wasm-pack` output from `crates/tellegen-wasm` and exposes direct functions plus `browserWasmTransport`.

Use this transport when cases should stay local to the browser. Dropped case
files are parsed in WebAssembly. Power flow, OPF, `Study.preview`,
`Study.commit`, and sensitivity calculations run there too. No case text or PowerIO module
leaves the browser unless the host app sends it.

The wasm instance lives in a dedicated Web Worker, so the page stays responsive during a calculation. When the browser cannot run a module worker the same
requests execute on the calling thread instead; the API is identical either
way.

The standard WebAssembly module handles case parsing, power flow, DC OPF,
SOCWR, `Study`, and sensitivity requests. Nonlinear AC OPF uses a separate
[worker](formulations.md#acopf-pounce-decision-browser).

The loader is lazy. Host apps can call `preloadEngine()` to control when the browser downloads and initializes wasm.

<a id="transports-http"></a>

### HTTP

The hosted demo also uses HTTP for bundled case metadata and native server fallback paths. That server is a demo consumer, not a requirement for using `@tellegen/engine`.

An HTTP transport can implement the same shape as `EngineTransport`: parse or
fetch a PowerIO module, run the requested power flow or OPF on the server, keep a server-side
study handle, and return the same generated TypeScript types. Its balanced
module methods take PowerIO IR text. Retained `BrowserBalancedInput` handles
belong to the browser wasm transport only.

That transport is optional for apps that need server sized cases, audit logs, or native deployment.

<a id="transports-tauri"></a>

### Tauri

The desktop and mobile path can use the same transport contract with a Tauri command layer. The UI keeps the `Study` workflow; only the call boundary changes from browser wasm to native commands.

The Rust types stay the source of truth. New transports should return the generated `SolveResponse`, `ProblemCaps`, and sensitivity matrix shapes instead of defining parallel types.

<a id="http-api-http-api"></a>

## HTTP API

The demo server's surface. Data endpoints are always served; the compute
endpoints ship disabled and answer 403 unless `TELLEGEN_SERVER_COMPUTE=1`
(see [Deployment](deployment.md)).

<a id="http-api-data"></a>

### Data

- `GET /api/health` — liveness and the served case ids.
- `GET /api/compute` — `{"enabled": bool}`, whether the compute endpoints are on.
- `GET /api/cases` — case summaries.
- `GET /api/cases/{id}/case` — the portable PowerIO module the browser engine consumes.
- `GET /api/cases/{id}/network` — the map view (buses, branches, coordinates).
- `GET /api/cases/{id}/solution` — the cached base DC OPF solution, computed once at startup.
- `GET /api/cases/{id}/snapshot` — the base module, problem, solution and display data for a saved study.

Request `application/json` to receive a complete case or snapshot. For a
balanced case, the Svelte client can also ask the server to reuse branch
paths from the map or module text from the open case. The server only omits
bytes the client can reconstruct exactly. The client checks the content ID
of each restored module before using it. This works with both compact and
indented PowerIO JSON. If the client and server do not share a compatible
format, the server sends the full JSON.

Case summaries report canonical PowerIO row counts as `n_bus`/`n_branch` and
rendered, three-winding-lowered counts as
`n_analysis_bus`/`n_analysis_branch`. Older servers may omit the analysis
counts.

Summaries include `model: "balanced"` or `"multiconductor"`; an omitted model
on an older server means balanced. Hosted distribution modules are registered
through the [distribution manifest](deployment.md#hosted-distribution-cases).
For them, bus/branch counts describe the distribution graph and the analysis
counts equal those graph counts. `/case` retains the full module, including
geometry and diagnostics. The browser builds the distribution view and runs
supported AC power flow locally. Balanced-only `/network`, `/solution`,
`/snapshot`, and enabled compute routes return 400 for distribution IDs.
When server calculations are disabled, the compute routes return HTTP 403 for every case.

<a id="http-api-compute"></a>

### Compute

- `GET /api/cases/{id}/sensitivity/lmp/d/{bus}` — the ∂LMP/∂demand column at a bus.
- `GET /api/cases/{id}/sensitivity/lmp/fmax/{branch}` — the ∂LMP/∂rating column at a branch.
- `GET /api/cases/{id}/solve` — a DC OPF solve streamed over server-sent events:
  `status`, `solution`, optional `sensitivity`, and `done`. A server built
  with the `acopf` feature also runs AC OPF on this stream (see
  [AC OPF on the stream](#http-api-acopf-stream)).

The sensitivity and solve endpoints accept `?d=bus:mw,bus:mw`, each value a MW
delta from the base case. They take no other request fields: linear
constraints and the rest of the solve request go through the engine's
`solveModule`, the `tellegen` CLI, or the crate (see
[Formulations](formulations.md#linear-constraints)).

<a id="http-api-acopf-stream"></a>

### AC OPF on the stream

Build the server with `--features acopf` to solve an unedited case.
For example, `GET /api/cases/case200/solve?formulation=acopf&solver.time_limit_s=5`
requests a five-second limit. Omit the limit to use the server maximum
(`TELLEGEN_SOLVER_MAX_TIME_LIMIT_SECS`, 30 seconds by default). The server
caps longer requests and rejects limits under one nanosecond. AC OPF
rejects `d` and `sens`. DC OPF rejects `solver.time_limit_s`. A server
built without AC OPF returns HTTP 503 for an AC OPF request.

The first event, `status`, reports the formulation and effective time limit.
Each `progress` event carries a phase change or an iteration record. The
server sends at most ten iterations per second and drops progress updates
when the reader falls behind.

| End of stream | Meaning |
| --- | --- |
| `solution`, then `done` with `ok: true` | The solver returned an optimized result. |
| `stopped`, then `done` with `ok: false` | The solver stopped before convergence. |
| `fail` | The `error` field describes the failure. |

An AC `solution` includes voltage magnitudes in `vm` (per unit) and
each generator’s reactive output in `dispatch[].mvar` (MVAr).

A `stopped` event reports `reason`, `iterations` and `message`. If the
solver reached an iterate, `point.status` is `"stopped"`. The field
`feasible` reports the physical checks and `max_violation` gives the
largest residual (powers in per unit and angles in radians). Before the
first iterate, `point`, `feasible` and `max_violation` are all null.

Hanging up stops the solve at its next iteration. A solve that has not stopped
ten seconds past its limit is abandoned.

<a id="http-api-limits"></a>

### Limits

Solve work is bounded by `TELLEGEN_SOLVER_CONCURRENCY` (default 2) and
`TELLEGEN_SOLVER_TIMEOUT_SECS` (default 30); for an AC OPF stream the timeout
bounds the wait for a solver and `TELLEGEN_SOLVER_MAX_TIME_LIMIT_SECS`
(default 30) the solve itself. Compute routes are rate limited
per client: 5 solve and 25 sensitivity requests per 10 seconds by default,
tuned with `TELLEGEN_RATE_LIMIT_WINDOW_SECS`,
`TELLEGEN_SOLVE_RATE_LIMIT_EVENTS`, and
`TELLEGEN_SENSITIVITY_RATE_LIMIT_EVENTS`.

Hosted distribution summaries may include `distribution` metadata: description,
HTTPS source URL, related transmission case ID, and PF option defaults. The
`/api/cases/{id}/case` endpoint negotiates gzip for portable module downloads.

## Result validation

The engine package checks responses from imports, power flow, OPF, studies,
settings, layouts, synthetic grid generation, RMS simulation and distribution time simulation against schemas generated from their Rust records. This includes
the separate AC OPF worker and the dimensions and indices of packed arrays.
HTTP metadata, solutions, saved results and streamed sensitivities use the
server's serialized types. Invalid results name the affected field; an invalid
stream closes and leaves the previous display intact. Rejected retained-input
responses release the new worker allocation. Older responses may omit newer
optional fields, which are checked when present. A failed calculation retains
its engine error and diagnostics.

The validators are split into one module per result family. The package root
imports none of them: `parseApiResult(name, text)` and
`validateApiResult(name, value)` import a family the first time one of its
results is checked, so both are async, as is `unpackRun`, which checks RMS
metadata. `preloadValidators(names)` imports the families for those results
ahead of their first use. The `@tellegen/engine/validators` entry imports every
family when it loads and exports `parseApiResultSync` and
`validateApiResultSync` for a host that cannot await validation.

```text
parseApiResult<T>(name: ResultName, text: unknown): Promise<T>;
validateApiResult<T>(name: ResultName, value: unknown): Promise<T>;
preloadValidators(names: readonly ResultName[]): Promise<void>;
unpackRun(request, value, workerMs): Promise<RmsRun>;
```

After changing those Rust types, regenerate the schemas and TypeScript/Python
files using the commands in the [engine package guide](https://github.com/eigenergy/tellegen/tree/main/packages/engine#generated-types).
CI runs `scripts/schemas.sh --check`, which rejects a committed schema that differs from the Rust records, including changes in shared result records.
