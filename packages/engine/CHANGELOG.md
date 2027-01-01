# @tellegen/engine

## 0.12.6

### Patch Changes

- [#795](https://github.com/eigenergy/tellegen/pull/795) [`e86ff8b`](https://github.com/eigenergy/tellegen/commit/e86ff8bdbd8bcb8de77bb04866e3eb21f674dcd7) Thanks [@samtalki](https://github.com/samtalki)! - Write compact PowerIO 0.12.10 modules in the browser engine and continue to read indented modules from earlier 0.12 releases.

## 0.12.5

### Patch Changes

- [#780](https://github.com/eigenergy/tellegen/pull/780) [`f3fe0b2`](https://github.com/eigenergy/tellegen/commit/f3fe0b27fc91ca52bdd5f6efd78d2777fe3c4d67) Thanks [@samtalki](https://github.com/samtalki)! - Synthetic grids: when the validation AC power flow converges with buses outside the emergency band, the report adds the warning `ac_pf_voltage_out_of_band`. Its message gives the count and the worst bus with its voltage, and says the grid is not operable as built.

- [#782](https://github.com/eigenergy/tellegen/pull/782) [`f131dc2`](https://github.com/eigenergy/tellegen/commit/f131dc2b8d29640c5a8f33fa7cd6d6fa83a81226) Thanks [@samtalki](https://github.com/samtalki)! - Synthetic grids: when the validation AC power flow converges with a bus above the emergency band, the generator removes the capacitor banks at every bus above the planning band and solves again, at most four times, with the warning `capacitors_removed_at_validation`. Grids that converge inside the emergency band do not change. This is a repair at validation: a pocket of oversized banks can still form in the plan, and it is undone only when the AC check runs high. The United States on a 1:110m outline at seed 2026 now converges at 0.957–1.047 pu, where six buses stood above 1.1 pu.

## 0.12.4

### Patch Changes

- [#776](https://github.com/eigenergy/tellegen/pull/776) [`ea65fc5`](https://github.com/eigenergy/tellegen/commit/ea65fc50f1ef68a06163e108ca6d5bc16ef5dcad) Thanks [@samtalki](https://github.com/samtalki)! - Synthetic grids, OpenStreetMap mode: a line's circuit count comes from its `circuits` tag, else its voltage list, else its circuit relations (`power=circuit` or `route=power`), else `cables / 3`. Railway lines at 16.7 Hz, busbars and bays are left out. Cables get underground and submarine cable parameters. The report counts what each rule did. Bus `confidence` is a fixed value by placement kind. Grids generated from OpenStreetMap can change.

## 0.12.3

### Patch Changes

- [#716](https://github.com/eigenergy/tellegen/pull/716) [`c23da6c`](https://github.com/eigenergy/tellegen/commit/c23da6cbe3f3916c83018de68361d4b0c050dfb4) Thanks [@frederikgeth](https://github.com/frederikgeth)! - Experimental multiconductor OPF: a bus's `vuf_max` now caps its voltage unbalance factor. Networks that carry it were refused before.

- [#740](https://github.com/eigenergy/tellegen/pull/740) [`d619367`](https://github.com/eigenergy/tellegen/commit/d619367338b0eb52d3b84ee862ddf95459f7160a) Thanks [@frederikgeth](https://github.com/frederikgeth)! - Water: `floor_at_demand_only` keeps a pressure floor only where a junction draws water. The schedule panel and tool now use it, so pump suctions and mains on high ground no longer rule out a schedule.

- [#740](https://github.com/eigenergy/tellegen/pull/740) [`efff0ca`](https://github.com/eigenergy/tellegen/commit/efff0ca674792058dc3a3218f9058c7a9cdaec0b) Thanks [@frederikgeth](https://github.com/frederikgeth)! - Water: a solve that needs more than 2 GiB of memory no longer fails when it reports progress or returns its result.

- [#740](https://github.com/eigenergy/tellegen/pull/740) [`bcf9765`](https://github.com/eigenergy/tellegen/commit/bcf9765990ca55957bbdfa627d9060ed7dc3fc18) Thanks [@frederikgeth](https://github.com/frederikgeth)! - Water: pump schedules on large networks start from a simulated one and hold its pump and valve states, so a city's day solves. A pressure floor no pump can reach is named.

## 0.12.2

### Patch Changes

- [#746](https://github.com/eigenergy/tellegen/pull/746) [`d01eb93`](https://github.com/eigenergy/tellegen/commit/d01eb9365f1f80a42fda81177f741a8f05953be7) Thanks [@frederikgeth](https://github.com/frederikgeth)! - AC OPF: a solve that needs more than 2 GiB of memory no longer fails when the worker passes its input or reads its result.

- [#750](https://github.com/eigenergy/tellegen/pull/750) [`a83f37e`](https://github.com/eigenergy/tellegen/commit/a83f37e158ee73af497798bafd3e99c5a4276061) Thanks [@samtalki](https://github.com/samtalki)! - Refresh the Rust API source hash after fixing builds with only the multiconductor OPF feature enabled. The request and response types are unchanged.

- [#714](https://github.com/eigenergy/tellegen/pull/714) [`0898b83`](https://github.com/eigenergy/tellegen/commit/0898b8394d46920c0e20997ca949d99044955944) Thanks [@frederikgeth](https://github.com/frederikgeth)! - Experimental multiconductor OPF: `options.inner_refinement` (default `true`). Set it to `false` to skip the linear solver's own refinement of each back-solve, which can save time on large networks.

- [#713](https://github.com/eigenergy/tellegen/pull/713) [`c031a3c`](https://github.com/eigenergy/tellegen/commit/c031a3ca252f9c92b5fd36549e417d22b215d15c) Thanks [@frederikgeth](https://github.com/frederikgeth)! - Experimental multiconductor OPF: choose the solver's numerical coordinates (one base, per unit by voltage zone, or per unit by zone ampacity). The dispatch report lists the voltage and power base of each zone.

- [#755](https://github.com/eigenergy/tellegen/pull/755) [`d530ad7`](https://github.com/eigenergy/tellegen/commit/d530ad742e36d66789c6ea46d52c3872414ad59e) Thanks [@samtalki](https://github.com/samtalki)! - Use PowerIO 0.12.9 to read and write cases. PowerIO IR documents now record version 0.12.9. Networks above 65,535 buses or terminals now assemble their sparse matrices in WebAssembly, where a 32-bit coordinate key used to overflow, and reading a large case keeps one copy of it fewer in memory.

- [#749](https://github.com/eigenergy/tellegen/pull/749) [`9f1cecc`](https://github.com/eigenergy/tellegen/commit/9f1cecc5074f24884d3f7c327a3a0e6169c5c0ae) Thanks [@klamike](https://github.com/klamike)! - Add retained balanced module handles (`BalancedInput` / `BrowserBalancedInput`) and `ingestCaseRetained` so ingest, geo sidecars/layouts, and `createStudy` can operate directly on in-engine `PioModule` values without serializing and double-escaping large PowerIO IR strings across the WebAssembly boundary.

- [#723](https://github.com/eigenergy/tellegen/pull/723) [`f543df5`](https://github.com/eigenergy/tellegen/commit/f543df596e601f65b9eb560345d00553d48228f5) Thanks [@frederikgeth](https://github.com/frederikgeth)! - AC OPF: `solver.threads` accepts 1 to 256, the threads of the linear solver where a host runs the solve natively. The result is the same at any count. Browser solves still use one thread.

- [#728](https://github.com/eigenergy/tellegen/pull/728) [`50cb50e`](https://github.com/eigenergy/tellegen/commit/50cb50e7250a1a7335bffbe52fe5a2109769d379) Thanks [@frederikgeth](https://github.com/frederikgeth)! - Water: the global gradient solver ends where rounding stops it instead of failing after its last iteration.

## 0.12.1

### Patch Changes

- [#726](https://github.com/eigenergy/tellegen/pull/726) [`8df16eb`](https://github.com/eigenergy/tellegen/commit/8df16ebd36b4cdeb086a10189f21cacb7b066691) Thanks [@samtalki](https://github.com/samtalki)! - The AC power flow now refuses an energized island with no in-service reference bus, or with only reference buses, with error code `island_reference`. It no longer moves the reference to another bus. When one island states several reference buses, each holds its stated voltage and angle.

- [#741](https://github.com/eigenergy/tellegen/pull/741) [`64b4a5d`](https://github.com/eigenergy/tellegen/commit/64b4a5df9d88aeb20a4d4e81b5a9f8e63f0d5a4a) Thanks [@samtalki](https://github.com/samtalki)! - Use PowerIO 0.12.8 to read and write cases. PowerIO IR documents now record version 0.12.8. Offline pandapower generators and external grids no longer set a bus to PV or slack, and CGMES imports read the angle reference of each AC island.

## 0.12.0

### Minor Changes

- [#704](https://github.com/eigenergy/tellegen/pull/704) [`9ba4a74`](https://github.com/eigenergy/tellegen/commit/9ba4a747e69782b0dc067c377a77185c77b11145) Thanks [@samtalki](https://github.com/samtalki)! - Upgrade the viewer, engine and optional WebMCP adapter together. Update exhaustive TypeScript handlers for the new objective, units, result names and error codes. Export Studies before upgrading if you may need to roll back. The previous engine cannot open the upgraded browser database.

- [#705](https://github.com/eigenergy/tellegen/pull/705) [`185db42`](https://github.com/eigenergy/tellegen/commit/185db42392a87813ec756ab6e804da575e1ce05e) Thanks [@samtalki](https://github.com/samtalki)! - Keep branch and star bus numbers consistent across power flow and optimization when a winding is open or an island has no supply. Check older numeric selections against the transformer and winding before reusing them. Saved studies preserve winding limits and distinguish missing terminal powers from zero.

### Patch Changes

- [#667](https://github.com/eigenergy/tellegen/pull/667) [`6d43b12`](https://github.com/eigenergy/tellegen/commit/6d43b12d4c8c0ba45f33503c4e68a975480267d5) Thanks [@samtalki](https://github.com/samtalki)! - Trace a named AC branch opening in a browser worker. Inspect the last controlled point and distinguish a diagnostic voltage fold from a solved outage.

- [#569](https://github.com/eigenergy/tellegen/pull/569) [`8e3d369`](https://github.com/eigenergy/tellegen/commit/8e3d369fc6832573449991c0dfe49c30bfcb3e25) Thanks [@samtalki](https://github.com/samtalki)! - AC power flow returns active and reactive output for each online generator in `dispatch`. Set `report_q_limits: true` to see which PV buses released voltage control, the reactive limit each reached and its final voltage.

  Balanced networks use an online generator as each island’s slack. Typed AC power flow instances retain their voltage and injection controls when an HVDC terminal loses supply.

- [#554](https://github.com/eigenergy/tellegen/pull/554) [`8fceaee`](https://github.com/eigenergy/tellegen/commit/8fceaee52367e4adadb314b56ce1b8b919bbb108) Thanks [@samtalki](https://github.com/samtalki)! - Save accepted calculation settings when exporting a balanced PowerIO module. Existing calls keep the source module's settings.

- [#518](https://github.com/eigenergy/tellegen/pull/518) [`c18f4d8`](https://github.com/eigenergy/tellegen/commit/c18f4d88c89eb37466c50f82fb506e6a87a1e241) Thanks [@frederikgeth](https://github.com/frederikgeth)! - Monitor and stop an AC OPF run in the browser. Choose a starting point, set a penalty for relaxed limits and inspect violations in the result. Hosts can use `solveAcOpfModuleControlled` to receive progress updates and checkpoints.

- [#522](https://github.com/eigenergy/tellegen/pull/522) [`d655e9c`](https://github.com/eigenergy/tellegen/commit/d655e9c8a4f9673e1af506a62864b25ce811ad6c) Thanks [@frederikgeth](https://github.com/frederikgeth)! - AC OPF takes its remaining settings. Requests carry `limits` (all, rated, chosen or no lines; angle limits on or off, as for the DC OPF), `objective` (generation cost, losses or feasibility) and more `solver` settings: `accuracy` (standard or tight), `recovery`, `threads`, `print_level` for a solver log returned in `solver_log`, and raw POUNCE options from an allowlist, echoed in `pounce_options`. `acOpfRequest` maps the new catalogue settings and asks for the solver log. The app's Settings offer the objective, the line limits, accuracy shown as power mismatch in MW and Mvar, and "Keep trying if the first solve fails"; the solve card shows the solver log under Details.

- [#616](https://github.com/eigenergy/tellegen/pull/616) [`8ed6145`](https://github.com/eigenergy/tellegen/commit/8ed6145f3f7239489ba0378208f81a2f75630a61) Thanks [@samtalki](https://github.com/samtalki)! - Explain how to keep results when a browser session refuses to store analysis files.

- [#626](https://github.com/eigenergy/tellegen/pull/626) [`321c3e6`](https://github.com/eigenergy/tellegen/commit/321c3e6daca4da702975f1bb96a8097789df24d8) Thanks [@samtalki](https://github.com/samtalki)! - Open reusable DC and AC contingency studies, check coverage and verify individual equipment outages in the browser.

- [#626](https://github.com/eigenergy/tellegen/pull/626) [`8c3338e`](https://github.com/eigenergy/tellegen/commit/8c3338e30a6f9c7d412b52a90e06ae5ba517a05e) Thanks [@samtalki](https://github.com/samtalki)! - Include optional contingency screening in the browser engine and transfer range results from a dedicated worker.

- [#533](https://github.com/eigenergy/tellegen/pull/533) [`0662274`](https://github.com/eigenergy/tellegen/commit/066227421f924e83fc5388cc9fb1d52d132ef1e1) Thanks [@samtalki](https://github.com/samtalki)! - Compare changes to a live case, rank the results by cost, branch loading, or voltage, and apply a result with Undo. Save selected scenarios and results for another session. Saved analyses reuse the starting network and keep the previous version if a save fails. When a calculation fails, inspect the error or run a separate calculation to estimate how much demand the network can serve.

- [#626](https://github.com/eigenergy/tellegen/pull/626) [`4caccc3`](https://github.com/eigenergy/tellegen/commit/4caccc30833a5d4a315375596e47f46938c3c0a3) Thanks [@samtalki](https://github.com/samtalki)! - Reduce the browser download for reading and writing networks. Include contingency screening in both the npm and container builds.

- [#605](https://github.com/eigenergy/tellegen/pull/605) [`e4c9027`](https://github.com/eigenergy/tellegen/commit/e4c902722f08d556e84b887ab7655aef6d1df366) Thanks [@samtalki](https://github.com/samtalki)! - Keep AC scenario and load-service requests compatible with earlier solver downloads when no time limit is set. Explicit limits still require solver support.

- [#701](https://github.com/eigenergy/tellegen/pull/701) [`7dd2088`](https://github.com/eigenergy/tellegen/commit/7dd2088e52be4e98e0f6f351bc7f278a258dc1f3) Thanks [@samtalki](https://github.com/samtalki)! - `BrowserStudy.demandResponse(deltas, rates, bus)` returns the change in each line flow and each generator output per megawatt of demand added at a bus, at the committed DC OPF solution. The signed bounds `minimumStepMw` and `maximumStepMw` delimit the open interval for an estimate. Stale inputs, ambiguous dispatch and unsupported operating points return empty lists without bounds. Repeated requests at the same point reuse the price and power derivatives.

  DC OPF and SOCWR results carry a `reduced_accuracy` diagnostic when the solver meets only its relaxed tolerances. Saved solution modules carry the same warning. An effective change to demand or a rating removes imported terminal flows from the edited network. `exportNetworkCase` can write the network embedded in a DC OPF solution with empty edits and no settings override.

- [#637](https://github.com/eigenergy/tellegen/pull/637) [`c164213`](https://github.com/eigenergy/tellegen/commit/c1642130bb35233682a38120b7422627adaadb40) Thanks [@samtalki](https://github.com/samtalki)! - Load the main-thread request dispatcher only when the engine runs without a worker.

- [#648](https://github.com/eigenergy/tellegen/pull/648) [`fcac52a`](https://github.com/eigenergy/tellegen/commit/fcac52a7a94fbab678799ddc69838e13b3fc515b) Thanks [@samtalki](https://github.com/samtalki)! - Show the scope of a distribution dispatch before solving and require an explicit choice to omit source-less islands.

- [#648](https://github.com/eigenergy/tellegen/pull/648) [`7097a0f`](https://github.com/eigenergy/tellegen/commit/7097a0f9ae5abbba3a0316a65c8829863606ecf4) Thanks [@samtalki](https://github.com/samtalki)! - Generate browser validators for distribution dispatch reports and their channel inventories from the Rust result types.

- [#637](https://github.com/eigenergy/tellegen/pull/637) [`f025d34`](https://github.com/eigenergy/tellegen/commit/f025d342fbdd99fc8639a06d66053a3b0fb83fb1) Thanks [@samtalki](https://github.com/samtalki)! - Generate radial distribution feeders from a regional street extract with `createDistributionSession`. Check the design at peak and light load and pass a retained feeder directly to `createMcPfSession`.

- [#648](https://github.com/eigenergy/tellegen/pull/648) [`f720ae1`](https://github.com/eigenergy/tellegen/commit/f720ae1d45aeb02d4dfe50fe83da0f29789cedda) Thanks [@samtalki](https://github.com/samtalki)! - Run experimental linear or nonlinear distribution dispatch in the optional AC OPF worker. Inspect physical channel bounds, watch progress, cancel a run and compare the result with a fixed-dispatch AC check.

- [#637](https://github.com/eigenergy/tellegen/pull/637) [`49e7ebc`](https://github.com/eigenergy/tellegen/commit/49e7ebcd71df6fb9f3c3dac9510dffbfe1a14129) Thanks [@samtalki](https://github.com/samtalki)! - Export a multiconductor feeder or edited power-flow session through PowerIO. Each export includes the entry file, companions, diagnostics and declared planning limits.

- [#553](https://github.com/eigenergy/tellegen/pull/553) [`e76ca19`](https://github.com/eigenergy/tellegen/commit/e76ca19978346c9e22d77d0c674ae6043f030fd0) Thanks [@samtalki](https://github.com/samtalki)! - Let PowerIO choose the reader for a dropped grid file from the extension and original bytes. Keep the local filename in the interface.

- [#611](https://github.com/eigenergy/tellegen/pull/611) [`230417a`](https://github.com/eigenergy/tellegen/commit/230417af7f1ddcb7dead536cee77085052a01b4e) Thanks [@samtalki](https://github.com/samtalki)! - Use the engine in strict TypeScript projects with ES2022 and DOM types. The package excludes test files and removes local build paths from WebAssembly panic messages.

- [#697](https://github.com/eigenergy/tellegen/pull/697) [`5475bea`](https://github.com/eigenergy/tellegen/commit/5475beac8cb04d261c55d659c949a9b4c43edea4) Thanks [@samtalki](https://github.com/samtalki)! - Keep a connected landmass together when only one modeled synchronous area covers part of it. This can change newly generated grids and their solutions. Saved networks retain their original branches and transfers.

- [#520](https://github.com/eigenergy/tellegen/pull/520) [`074a669`](https://github.com/eigenergy/tellegen/commit/074a669a2c88045fbc9ed8364c0410f45dd1ff43) Thanks [@frederikgeth](https://github.com/frederikgeth)! - The HTTP result schema describes the AC OPF solve stream's `progress` and `stopped` events, for a server built with the `acopf` feature.

- [#605](https://github.com/eigenergy/tellegen/pull/605) [`bb544f8`](https://github.com/eigenergy/tellegen/commit/bb544f8383a0f10432611faeece62fbef2111d4f) Thanks [@samtalki](https://github.com/samtalki)! - Load the water control helpers on demand.

- [#626](https://github.com/eigenergy/tellegen/pull/626) [`a5277a6`](https://github.com/eigenergy/tellegen/commit/a5277a621c8a27ce3960e5346d1474d64ec0005a) Thanks [@samtalki](https://github.com/samtalki)! - Reject conflicting AC voltage settings when a monitor file defines the study limits.

- [#569](https://github.com/eigenergy/tellegen/pull/569) [`a651b71`](https://github.com/eigenergy/tellegen/commit/a651b71ba21933fc26c081b32d1fbe8a24604964) Thanks [@samtalki](https://github.com/samtalki)! - Set AC power flow tolerances, reactive limits and restart policy for each calculation. Newton counts include all rounds and attempts.

- [#605](https://github.com/eigenergy/tellegen/pull/605) [`e4c9027`](https://github.com/eigenergy/tellegen/commit/e4c902722f08d556e84b887ab7655aef6d1df366) Thanks [@samtalki](https://github.com/samtalki)! - Add an optional time limit in seconds to AC OPF settings. A stopped run keeps the last accepted result on screen.

- [#626](https://github.com/eigenergy/tellegen/pull/626) [`5803bd8`](https://github.com/eigenergy/tellegen/commit/5803bd85695ec82d07069f78ee3ff188a35872f5) Thanks [@samtalki](https://github.com/samtalki)! - Keep browser contingency details and verification within the selected branch sweep or attached list. Allow AC tools to use the same starting voltages as the browser. Report the engine version and the control stages for a stored AC base.

- [#693](https://github.com/eigenergy/tellegen/pull/693) [`b5a8903`](https://github.com/eigenergy/tellegen/commit/b5a89032cd89dad94aed9d28dd3774a56c4bcca0) Thanks [@samtalki](https://github.com/samtalki)! - Open a network and a single coordinate file together with fewer copies between the browser and the solver. Reuse the initial solution and its iteration history when opening an unedited local study.

- [#569](https://github.com/eigenergy/tellegen/pull/569) [`703a280`](https://github.com/eigenergy/tellegen/commit/703a28030af2b8ec11c85963bec8dd5d2456e830) Thanks [@samtalki](https://github.com/samtalki)! - Refresh the engine API fingerprint for the Rust `PreparedModule` entry point. Existing worker requests and results keep their wire format.

- [#546](https://github.com/eigenergy/tellegen/pull/546) [`a0182c5`](https://github.com/eigenergy/tellegen/commit/a0182c5b74601d171fdb75f37ced65b29a18bde4) Thanks [@samtalki](https://github.com/samtalki)! - Use PowerIO 0.12.7 to retain loads after bare PSS/E RAW section markers and identify unsupported series FACTS devices by name. Solve cases with inactive remote voltage controls and report static var compensators omitted from MATPOWER exports.

- [#626](https://github.com/eigenergy/tellegen/pull/626) [`8b4b3a2`](https://github.com/eigenergy/tellegen/commit/8b4b3a28fa59cef4b774be64d693ddc0d64ad208) Thanks [@samtalki](https://github.com/samtalki)! - Read PSS/E and TARA contingency lists in a browser worker before choosing a network. `parseContingencyList` returns ordered cases, automatic rules and reader notes.

- [#605](https://github.com/eigenergy/tellegen/pull/605) [`3be3c03`](https://github.com/eigenergy/tellegen/commit/3be3c038b5ffb8d238fa53085be9c423fc333f45) Thanks [@samtalki](https://github.com/samtalki)! - Generate stop reasons from the shared solve control definitions.

- [#521](https://github.com/eigenergy/tellegen/pull/521) [`15d3388`](https://github.com/eigenergy/tellegen/commit/15d3388a872fec64651f1863663c8a59ea69c5d4) Thanks [@frederikgeth](https://github.com/frederikgeth)! - Multiconductor OPF and transmission switching now report progress and support deadlines, cancellation and solver settings. A stopped multiconductor solve returns its last available point. A stopped switching search returns the best feasible topology found so far, if any.

  In Python, pass `callback`, `time_limit` or `solver` to `solve_ots`. On the command line, use `tellegen ots-compare --time-limit` or `--max-iterations`.

- [#517](https://github.com/eigenergy/tellegen/pull/517) [`36ca70a`](https://github.com/eigenergy/tellegen/commit/36ca70a0be5ffe42e79e9ea0df7e2dfb36ea3166) Thanks [@frederikgeth](https://github.com/frederikgeth)! - AC OPF requests take `opf_start` (case, flat, power flow, DC OPF, or an earlier solution), `soft_limits` (violations at a cost, listed in `limit_violations` with their `violation_cost`) and `solver` (time and iteration limits, tolerances). The generated request and response types carry the new fields.

- [#669](https://github.com/eigenergy/tellegen/pull/669) [`2bf5d63`](https://github.com/eigenergy/tellegen/commit/2bf5d631414b957e23786d769d67cb5b85ab4c10) Thanks [@samtalki](https://github.com/samtalki)! - Inspect the largest active power mismatch and reconstructed ties when a browser DC study uses stated AC flows or losses.

- [#605](https://github.com/eigenergy/tellegen/pull/605) [`bb544f8`](https://github.com/eigenergy/tellegen/commit/bb544f8383a0f10432611faeece62fbef2111d4f) Thanks [@samtalki](https://github.com/samtalki)! - Generate water run limits and stopped diagnostics from the Rust wire format.

- [#605](https://github.com/eigenergy/tellegen/pull/605) [`bb544f8`](https://github.com/eigenergy/tellegen/commit/bb544f8383a0f10432611faeece62fbef2111d4f) Thanks [@samtalki](https://github.com/samtalki)! - Add optional water run limits and progress checkpoints. Controlled calls return a stopped outcome with the available diagnostics and reject incompatible workers.

- [#485](https://github.com/eigenergy/tellegen/pull/485) [`b279925`](https://github.com/eigenergy/tellegen/commit/b27992516a1c959bf6d6fba4430f7e9fa879f6cf) Thanks [@frederikgeth](https://github.com/frederikgeth)! - Add the experimental water engine API: read EPANET `.inp` networks, simulate them (EPANET's global gradient algorithm, falling back to the content model and NC) and optimise pump schedules, in a WASI worker loaded from a configured asset.

- [#485](https://github.com/eigenergy/tellegen/pull/485) [`c98d3a4`](https://github.com/eigenergy/tellegen/commit/c98d3a4813e4b37dac82dc06f0f71ff0f5064975) Thanks [@frederikgeth](https://github.com/frederikgeth)! - Offer bundled water networks in the case menu (`waterExamples` on `TellegenProvider` and the controller), and place a water network in the coordinate system its file names in `[COORDINATES]`; the case's `crs` gains `source`.

- [#485](https://github.com/eigenergy/tellegen/pull/485) [`d946672`](https://github.com/eigenergy/tellegen/commit/d94667280743ca2e08f3427c9258be99c6ad9121) Thanks [@frederikgeth](https://github.com/frederikgeth)! - Document pump efficiency overrides and period-start speeds. Water schedules and bounds now report unsupported peak demand charges when using file prices.

## 0.11.0

### Minor Changes

- [#478](https://github.com/eigenergy/tellegen/pull/478) [`e0fc416`](https://github.com/eigenergy/tellegen/commit/e0fc416f5fc6ca3b8a1e724e5f71d290df952a52) Thanks [@samtalki](https://github.com/samtalki)! - The package root no longer loads the generated result validators, which cuts its static import graph from about 505 kB to 62 kB gzipped. The validators are split by result family, and each family loads the first time one of its results is checked.

  - `parseApiResult`, `validateApiResult` and `unpackRun` return promises. Add `await` where you call them.
  - `preloadValidators(names)` loads the validators for those results ahead of their first use.
  - `@tellegen/engine/validators` exports `parseApiResultSync` and `validateApiResultSync` for a host that cannot await validation. That entry imports every validator.

  `@tellegen/svelte` now requires this engine. Its HTTP client handles solve stream events in arrival order while validators load, and closes the stream as soon as it ends. A solve stream handler that throws is reported, and the events after it still arrive.

## 0.10.4

### Patch Changes

- [#450](https://github.com/eigenergy/tellegen/pull/450) [`451a7fa`](https://github.com/eigenergy/tellegen/commit/451a7fa223ed3f462f47a5256249b03faeed0b0b) Thanks [@samtalki](https://github.com/samtalki)! - Read and write PowerIO 0.12.5 modules in the browser engine.

- [#468](https://github.com/eigenergy/tellegen/pull/468) [`dc063d4`](https://github.com/eigenergy/tellegen/commit/dc063d421568e03c2df06d0600174db8e0179fd1) Thanks [@samtalki](https://github.com/samtalki)! - Reject unknown keys in solve request edits so a misspelled or unsupported edit reports an input error.

## 0.10.3

### Patch Changes

- [#440](https://github.com/eigenergy/tellegen/pull/440) [`f2a739d`](https://github.com/eigenergy/tellegen/commit/f2a739dd2758b3f57b188b1e6ff42a82fe781ec3) Thanks [@samtalki](https://github.com/samtalki)! - The engine builds on PowerIO 0.12.4. AC power flow on a case with HVDC lines or on a PowerIO module solves for the voltage at a bus coded PV whose generators are all out of service, and reports the bus in a `TRANSFORM.INSTANCE.ASSUMPTION` diagnostic; it held that bus at its stated voltage before. `@tellegen/svelte` is rebuilt on the new engine.

## 0.10.2

### Patch Changes

- [#436](https://github.com/eigenergy/tellegen/pull/436) [`16b60f3`](https://github.com/eigenergy/tellegen/commit/16b60f32e23aa32f03cc2729bfca0f9316e463f9) Thanks [@samtalki](https://github.com/samtalki)! - Decide an infeasible solve from the engine's error code and a permanent wasm load failure from the error type, reading the message text only when those are missing. Reading a Study's `bundle` or the journal's `records` copies less, and `@tellegen/svelte` exports the `plain` and `signed` number formatters.

- [#433](https://github.com/eigenergy/tellegen/pull/433) [`9411a0b`](https://github.com/eigenergy/tellegen/commit/9411a0b1cd70c931e52e1f8fe99f2c46bc5feddb) Thanks [@samtalki](https://github.com/samtalki)! - The multiconductor power flow imports OpenDSS cases with disabled lines and closed fuses, settles voltages where very short lines meet ordinary ones, and checks each transformer and load once per import. The multiconductor OPF result fills PowerIO's per coil generator dispatch. Requires PowerIO 0.12.3.

## 0.10.1

### Patch Changes

- [#411](https://github.com/eigenergy/tellegen/pull/411) [`85a787c`](https://github.com/eigenergy/tellegen/commit/85a787c8194702cbb833c9a12f9c795dfdd10e28) Thanks [@samtalki](https://github.com/samtalki)! - AC OPF solves reuse one worker and its compiled solver module instead of starting and compiling a new one each time, and their results carry nodal prices. `releaseAcOpfWorker()` frees the idle worker.

  Sensitivity requests can be passed as the optional fifth argument to `solveAcOpfModule`. The separate WASI solver includes demand, line-limit and generator-bound derivatives, and worker failures retain the engine error code.

- [#415](https://github.com/eigenergy/tellegen/pull/415) [`05c4a55`](https://github.com/eigenergy/tellegen/commit/05c4a557389da68422124e30c2450b7bc2a9b8ce) Thanks [@samtalki](https://github.com/samtalki)! - Show AC OPF price sensitivities for selected buses and branch limits using the dedicated browser solver, and cancel superseded selections.

- [#424](https://github.com/eigenergy/tellegen/pull/424) [`c3e6176`](https://github.com/eigenergy/tellegen/commit/c3e61769787ee87787d67d229149b81f560a531c) Thanks [@samtalki](https://github.com/samtalki)! - Keep related CGMES profiles together in collection suggestions so SSH switch states survive import. Refuse standalone profile selections when declared companion documents are present.

- [#404](https://github.com/eigenergy/tellegen/pull/404) [`213e7c5`](https://github.com/eigenergy/tellegen/commit/213e7c520e99d55e77013d59efdb93c5cce80752) Thanks [@samtalki](https://github.com/samtalki)! - OPF results say what their objective is, and engine errors carry a code.

  - `SolveResponse` and `Solution` have an optional `objective_kind`: `'cost'` when the OPF minimized the case's generator cost, `'feasibility'` when the case declares no cost (the objective is then zero and there are no prices). It is absent for power flows. `OBJECTIVE_KINDS` and the `ObjectiveKind` type are exported.
  - An error thrown by the engine has a `code` property when the engine knows the class of the failure: one of `ENGINE_ERROR_CODES` (`EngineErrorCode`). `errorCode(error)` reads it, and the code survives the worker boundary. Messages are unchanged.
  - A sensitivity request on the DC power flow is refused with code `unsupported`. It used to return an empty list.

- [#419](https://github.com/eigenergy/tellegen/pull/419) [`2644761`](https://github.com/eigenergy/tellegen/commit/2644761b8847d96ebd7dba706445be68516cf189) Thanks [@samtalki](https://github.com/samtalki)! - Validate browser and HTTP solve, multiconductor, Study and settings results against schemas generated from Rust before exposing them to application code. Refuse malformed streamed results while retaining the previous display. Generate MCP argument models from the same Rust definitions.

- [#405](https://github.com/eigenergy/tellegen/pull/405) [`e9dd0c1`](https://github.com/eigenergy/tellegen/commit/e9dd0c110f439e3edc7a698772dacde41e6ceee0) Thanks [@samtalki](https://github.com/samtalki)! - A generated grid reaches its first DC OPF result sooner. `BrowserSynthSession.ingestWithStudy()` starts the Study while the payload is prepared, and `openBalancedModule` takes that Study through its new `study` option.

- [#406](https://github.com/eigenergy/tellegen/pull/406) [`7087c1c`](https://github.com/eigenergy/tellegen/commit/7087c1cc8f1c203810402aa97b62f18c46073b4a) Thanks [@samtalki](https://github.com/samtalki)! - The toast and the Log tab show the same messages from one store, `app.log`, and the Log tab counts the errors and warnings not yet seen. The Edited mark in the case menu lines up and shows for local cases, and every calculation menu follows one rule, `calculationAvailable`.

- [#408](https://github.com/eigenergy/tellegen/pull/408) [`342cee6`](https://github.com/eigenergy/tellegen/commit/342cee66cc66cb88ce0432b7ec08ecc9c61b3eb0) Thanks [@samtalki](https://github.com/samtalki)! - Include ZIP and folder imports in browser builds and let users open ZIPs inside ZIPs without mixing their files or cases.

- [#423](https://github.com/eigenergy/tellegen/pull/423) [`be2ee8f`](https://github.com/eigenergy/tellegen/commit/be2ee8f4563c07f7d52e25f14b824a9e28a49502) Thanks [@samtalki](https://github.com/samtalki)! - Retain detailed node-breaker connectivity for drawings, add editable saved engineering drawings with portable JSON and SVG export, and move remaining source drawings to the shared diagram canvases.

- [#409](https://github.com/eigenergy/tellegen/pull/409) [`6aa38e4`](https://github.com/eigenergy/tellegen/commit/6aa38e4f3d7e7f6361a9fe75b7eb2f15a054e8be) Thanks [@samtalki](https://github.com/samtalki)! - Keep saved studies in one browser database, migrate distribution saves, and support renaming and deleting. Reopening saved distribution results reuses the case without moving the camera.

- [#413](https://github.com/eigenergy/tellegen/pull/413) [`a08743d`](https://github.com/eigenergy/tellegen/commit/a08743d7516412fe29f6995fa47c292675407d9b) Thanks [@samtalki](https://github.com/samtalki)! - Saved-study results and comparisons include the objective kind declared in each state's input. Older saved studies do not need rewriting, and a zero cost value is never treated as evidence that the solve was only checking feasibility.

- [#418](https://github.com/eigenergy/tellegen/pull/418) [`f235130`](https://github.com/eigenergy/tellegen/commit/f23513037e05063987304eea918f1974f1ba1a64) Thanks [@samtalki](https://github.com/samtalki)! - Generate separate AC areas with scheduled HVDC links and retain their details in saved modules and generation reports.

- [#417](https://github.com/eigenergy/tellegen/pull/417) [`713a2a0`](https://github.com/eigenergy/tellegen/commit/713a2a09dfe2a6b268922391692f692548d45e7a) Thanks [@samtalki](https://github.com/samtalki)! - Offer an explicit written-equipment-settings action for qualified distribution cases. Create an independent case and show the choice after saving and reopening.

- [#425](https://github.com/eigenergy/tellegen/pull/425) [`f0d89e4`](https://github.com/eigenergy/tellegen/commit/f0d89e4c07250b91c6dbd2c4076ff79b78f35be9) Thanks [@samtalki](https://github.com/samtalki)! - Add an explicit fixed-settings copy of supported OpenDSS cases, preserving original regulator and capacitor control records and written equipment settings. Qualify general three-winding transformer snapshots against OpenDSS.

## 0.10.0

### Minor Changes

- [#396](https://github.com/eigenergy/tellegen/pull/396) [`403248b`](https://github.com/eigenergy/tellegen/commit/403248b9a6c87af1adc933f76bfd56f0ae7bd4b1) Thanks [@samtalki](https://github.com/samtalki)! - Settings > Model > DC line model chooses how DC calculations model a line, with the earlier model as Default. The choice is kept in saved cases and studies and reported with each result.

- [#376](https://github.com/eigenergy/tellegen/pull/376) [`aafc65f`](https://github.com/eigenergy/tellegen/commit/aafc65f4e0c3fbe1d2c10d2a75a92276ae3fc6fb) Thanks [@samtalki](https://github.com/samtalki)! - The engine reads and writes cases with PowerIO 0.12.0, so saved files carry version 0.12.0 and PowerIO 0.11 readers refuse them; files from earlier releases still open. An unrated branch is now saved as an infinite rating, and the multiconductor solvers follow PowerIO 0.12 for inverter power factor signs and type-A regulator taps.

- [#397](https://github.com/eigenergy/tellegen/pull/397) [`106acf2`](https://github.com/eigenergy/tellegen/commit/106acf2e3449c1248f9b98e3f08913cae8038ee4) Thanks [@samtalki](https://github.com/samtalki)! - Add RMS dynamic simulation in its own worker: `openRmsCase` prepares a case with its `.dyr` data, and `BrowserRmsCase` runs events and returns the traces with a screening verdict. The web module grows by about 0.8 MB before compression.

### Patch Changes

- [#390](https://github.com/eigenergy/tellegen/pull/390) [`32f7c3c`](https://github.com/eigenergy/tellegen/commit/32f7c3c5e9b93d8ef883a2e1db7ce6ba96f5cecb) Thanks [@samtalki](https://github.com/samtalki)! - A case opened without edits shows its first result sooner, because the browser no longer solves the base case twice or parses the case text three times.

- [#400](https://github.com/eigenergy/tellegen/pull/400) [`c00575c`](https://github.com/eigenergy/tellegen/commit/c00575c55ce9e2987f0065a3cd55a51160c97aa1) Thanks [@samtalki](https://github.com/samtalki)! - The diagram cards use the same stat boxes as the Network panel, and a line at or over its limit is red in every view. The SOCWR calculation is now labelled Relaxed AC OPF, and the LMP colour option is named Price.

- [#398](https://github.com/eigenergy/tellegen/pull/398) [`82bba76`](https://github.com/eigenergy/tellegen/commit/82bba764f593e2294ea0a30fb780fa0090ddbbe5) Thanks [@samtalki](https://github.com/samtalki)! - Generated grids convert kilometres to degrees with one scale, 111.195 km per degree from PowerIO's Earth radius, where some steps used 111.0. Place snapping, OSM clipping, cell margins, site offsets and generator areas move slightly, so a generated grid for a given request and seed differs from the one the previous release produced.

- [#391](https://github.com/eigenergy/tellegen/pull/391) [`9db9dac`](https://github.com/eigenergy/tellegen/commit/9db9dac92328c91f56045ce26bd40fdac2046916) Thanks [@samtalki](https://github.com/samtalki)! - The AC power flow solves ZIP and exponential loads at the solved voltage, and its sensitivities include that dependence. SOCWR still refuses such loads.

## 0.9.1

### Patch Changes

- [#372](https://github.com/eigenergy/tellegen/pull/372) [`698916a`](https://github.com/eigenergy/tellegen/commit/698916a7d2dfd0021c0853718ab927e2a434940d) Thanks [@samtalki](https://github.com/samtalki)! - The engine reads and writes cases with PowerIO 0.11.11, up from 0.11.9. The two patch releases in between are conversion fixes: XIIDM output gives every piece of equipment a terminal or leaves it out and says so, Egret time-series output writes `null` for an unlimited branch rating instead of a `0` Egret reads as a zero limit, CGMES output states a generated phase tap changer's reactance on the right base, canonical pandapower output declares package profile 3.2.1 with the split ZIP-load columns, CGMES active limits take precedence over equipment defaults and transformer current limits use their own terminal voltage, and OpenDSS decks find include files whose names differ only in letter case. No API the engine calls changes, and PowerIO IR version 2 is unchanged.

## 0.9.0

### Minor Changes

- [#358](https://github.com/eigenergy/tellegen/pull/358) [`caffe32`](https://github.com/eigenergy/tellegen/commit/caffe32a4eb40d91253ff9b7a5f6ac20e6920c1c) Thanks [@frederikgeth](https://github.com/frederikgeth)! - Add equipment inventories, automatic regulator studies, detailed DC-grid power flow, coupled AC/DC studies and joint nonlinear AC/DC dispatch with explicit model limits and operating diagnostics.

- [#357](https://github.com/eigenergy/tellegen/pull/357) [`78e2768`](https://github.com/eigenergy/tellegen/commit/78e27688f0ce715488e738a46dc438d1273ee0f6) Thanks [@samtalki](https://github.com/samtalki)! - Preserve synthetic grids' planned bus voltages and angles, validate AC power flow from that state, and report the successful initialization and fallback attempts in full and compact solve results.

- [#300](https://github.com/eigenergy/tellegen/pull/300) [`bd39062`](https://github.com/eigenergy/tellegen/commit/bd3906247d1e322b2a0cde813de438d5b325204a) Thanks [@frederikgeth](https://github.com/frederikgeth)! - Add transmission substation grouping and geographic or stress-seeded schematic layouts. Preserve voltage bounds, endpoint flows, rating provenance, formulation/status and DC constraint economics in network and result payloads.

## 0.8.0

### Minor Changes

- [#317](https://github.com/eigenergy/tellegen/pull/317) [`c62e577`](https://github.com/eigenergy/tellegen/commit/c62e577cad5048e2588cc2157d0e36f28f258069) Thanks [@frederikgeth](https://github.com/frederikgeth)! - Add qualified OpenDSS snapshot support for PowerIO 0.12 candidate builds; the ordinary PowerIO 0.11.9 build keeps raw OpenDSS imports view-only. Preserve explicit bounded load laws and transformer excitation, retain passive source definitions, and report unsupported controls, floating sources and transformer profiles before solving.

- [#312](https://github.com/eigenergy/tellegen/pull/312) [`721f515`](https://github.com/eigenergy/tellegen/commit/721f51522e6c89f5b0b87ee16f9b6ca3dd2eb243) Thanks [@frederikgeth](https://github.com/frederikgeth)! - Add optional discovery and import of independent cases from bounded ZIPs and named file trees using PowerIO 0.12 collection sessions. The ordinary build retains published PowerIO 0.11 compatibility and reports collection availability explicitly. Imports preserve diagnostics and solver restrictions; cancellation and source downloads do not invalidate completed imports.

### Patch Changes

- [#347](https://github.com/eigenergy/tellegen/pull/347) [`9e5e0b5`](https://github.com/eigenergy/tellegen/commit/9e5e0b5f07e4438ebd393707e71dbedb2dd2f138) Thanks [@samtalki](https://github.com/samtalki)! - Validate electrical artifacts with the linked PowerIO reader and support candidate builds against PowerIO 0.12 without changing the shipping PowerIO 0.11.9 dependency.

## 0.7.0

### Minor Changes

- [#341](https://github.com/eigenergy/tellegen/pull/341) [`4ed2a0b`](https://github.com/eigenergy/tellegen/commit/4ed2a0b2282551535bcc5dee4d1b9cf992ffb351) Thanks [@samtalki](https://github.com/samtalki)! - Add a common Settings panel and a Rust-owned calculation settings contract across TypeScript, WebMCP, native, CLI and HTTP interfaces. Applying settings stages the next explicit solve without replacing the accepted result. Retained balanced Studies keep their effective options and active constraint selections. Saved PowerIO modules record the calculation and only the options that differ from the engine defaults; reopening a file written by another engine version drops options this engine does not know and logs a warning instead of refusing the file. The generated settings types name calculations with the `Calculation` union. Browser display preferences persist separately, and API mutations check case and settings revisions. `tellegen solve-mc` now resolves its options through the same contract, so an unknown option key is an error rather than being silently ignored.

- [#341](https://github.com/eigenergy/tellegen/pull/341) [`425fb53`](https://github.com/eigenergy/tellegen/commit/425fb5345735eded7ef179bb1dbe45482591a5b5) Thanks [@samtalki](https://github.com/samtalki)! - Recognize multiconductor entries in the hosted case catalogue and load their
  portable PowerIO modules into the distribution viewer and browser AC power-flow
  workflow, with lazy loading, browser-local removal, and restore support.

  Hosted cases can supply source/association metadata and PF defaults. Preserve
  those defaults across UI/WebMCP solves and saved-study reopen; compact
  multiconductor exports keep large studies within the replay input limit.
  The public demo lists the Texas7k distribution case once an operator stages
  its bundle; deploys do not require it.

  Cancel hosted requests on controller disposal, discard late ingest completions,
  and report missing backends without starting a request.

  Keep hosted inputs parsed in the engine and initialize the shared solver settings
  from catalogue defaults, including saved-study replay. Free retained inputs when
  hosted requests are superseded or the catalogue is reloaded.

## 0.6.1

### Patch Changes

- [#335](https://github.com/eigenergy/tellegen/pull/335) [`30b2d0d`](https://github.com/eigenergy/tellegen/commit/30b2d0db87ca9db57368216be3cbd41e69cf1035) Thanks [@samtalki](https://github.com/samtalki)! - Connect mapped grid fragments locally instead of creating long lines to match rare voltage levels. Retain small synthetic reactive-support banks where the AC solution shows voltage violations, then solve again without reducing demand or widening voltage limits.

- [#336](https://github.com/eigenergy/tellegen/pull/336) [`508c61b`](https://github.com/eigenergy/tellegen/commit/508c61bbba2df7e2ed5784e06a94c42b00d4b528) Thanks [@samtalki](https://github.com/samtalki)! - Multiconductor power flow refuses a feeder whose import is incomplete. If an OpenDSS include was missing or nested too deeply, or the import reported an error or an unsupported element, the case still opens for viewing, but it can't become a study or be solved, and `mc_pf_reason` says why. Before, such a partial feeder could reach the solver. Bus names are matched without regard to letter case, as PowerIO matches them, so a line written to `SOURCEBUS` finds the bus `SourceBus`, and the display spelling and exact terminal names are kept. Two buses whose names differ only in case are refused as duplicates.

- [#252](https://github.com/eigenergy/tellegen/pull/252) [`fd146ed`](https://github.com/eigenergy/tellegen/commit/fd146ed53674148e4492beabaa00579f3c523341) Thanks [@BurhanAbdullah](https://github.com/BurhanAbdullah)! - A synthetic grid built from OpenStreetMap data refuses an Overpass answer that is too large before it parses it. `limits.max_osm_document_bytes` caps the answer's size (256 MiB by default; in the browser the engine's 128 MiB input cap applies first) and `limits.max_osm_elements` caps the elements across its documents (1,000,000 by default); either one over its cap fails as an OSM error naming the limit. The request also refuses `osm` distances that are not finite and positive (`voltage_floor_kv`, `cluster_radius_m`, `snap_km`, `hvdc_snap_km`, `plant_snap_km`), and a negative or non-finite `clip_buffer_km`, as `invalid_request`.

- [#253](https://github.com/eigenergy/tellegen/pull/253) [`264dad8`](https://github.com/eigenergy/tellegen/commit/264dad8df0b926d7a61ca0c6a4ccd629ae5f4172) Thanks [@BurhanAbdullah](https://github.com/BurhanAbdullah)! - A synthetic grid built from OpenStreetMap data records the data's licence as an identifier. `OsmProvenance` in the generation report gains `licence`, the SPDX identifier of the licence that the Overpass attribution notice names, when tellegen recognizes it: `ODbL-1.0` for OpenStreetMap's usual notice. The notice itself stays in `copyright`, word for word.

- [#332](https://github.com/eigenergy/tellegen/pull/332) [`305b3a8`](https://github.com/eigenergy/tellegen/commit/305b3a8d93df249f79ab54a1e0e56a242fcc9ed2) Thanks [@samtalki](https://github.com/samtalki)! - Synthetic grids put their buses where people live. Beyond the populated places, buses fill the region by population density, and that density had a floor of 6% of the densest area's, so empty land still drew many buses. Generated California put about 35% of its buses in 0.5° cells whose listed places hold under 20,000 people, 0.6% of the state's listed population; the California Test System (CATS) puts 13% of its buses there. The floor is now 0.5%, and density counts with an exponent of 0.75 instead of a square root, calibrated against CATS. Generated California now puts 15% of its buses in those cells. The Los Angeles basin holds 55 to 75 times as many buses per square kilometre as Modoc and Lassen counties, where it held 7 to 9 times as many (CATS: about 100). Less subtransmission crosses empty land: about a quarter fewer circuit-km at 66 and 115 kV. Every region with populated places gets a different grid for the same request and seed. Peak demand does not change, nor does the bus count of a transmission-only grid.

  `density` now sets the size of a grid built down to subtransmission, which is a region whose places lie mostly in California. Before, such a grid had one bus per 10 MW of peak load at every density, with line taps on top. `high`, the default, keeps that. `medium` gives one bus per 15 MW and `low` one per about 28 MW, so California has about 7,200 buses at `high`, 4,800 at `medium` and 2,600 at `low`. A `target_bus_count` still sets the count exactly.

  Stated voltage levels follow the region. When a request stated `voltage_levels_kv`, the corridor plan could add 765 kV above them anywhere. Now it may add only a level in service in the region above the stated ones, from the region's own voltage ladder (`context.promotion_levels_kv` lists it). That is 765 kV in the rest of the United States, and nothing in California, Germany, most of Europe, or a region on the standard fallback ladder. Where a corridor needs more than the stated levels carry, the plan adds circuits up to the per-corridor cap and reports `planning_incomplete`, as it does for a region's own ladder. Stated levels that reach below 100 kV in California now get the layered subtransmission design (pockets, step-downs and taps) that California's own ladder gets, and are sized by peak load. Before, they got the transmission-only design.

## 0.6.0

### Minor Changes

- [#325](https://github.com/eigenergy/tellegen/pull/325) [`6972d33`](https://github.com/eigenergy/tellegen/commit/6972d33b6480d57502cd702e393223ec8e41e2b3) Thanks [@samtalki](https://github.com/samtalki)! - Make incomplete OpenStreetMap models solvable with explicit synthetic reinforcement. Keep mapped routes and voltages, label added circuits and voltage support, and provide `osm.reinforce: false` to preserve original circuit counts. Plan shunts at the feasible DC dispatch instead of an unconstrained dispatch behind network bottlenecks. Add New Zealand's 220/110 kV AC ladder and correct the dropped-line-section denominator.

## 0.5.1

### Patch Changes

- [#271](https://github.com/eigenergy/tellegen/pull/271) [`7c8919e`](https://github.com/eigenergy/tellegen/commit/7c8919eb809868fdbeab6e6cb7513990c106087d) Thanks [@BurhanAbdullah](https://github.com/BurhanAbdullah)! - Generating a grid over a long, thin region takes less memory. The fill that spaces out the generated buses kept a bucket for every cell of the region's bounding box, most of them empty and outside the region. It now keeps buckets only for occupied cells. The same request and seed generate the same grid as before.

- [#276](https://github.com/eigenergy/tellegen/pull/276) [`0b34030`](https://github.com/eigenergy/tellegen/commit/0b340305d141e62d16b64b195adbe857c2467d81) Thanks [@samtalki](https://github.com/samtalki)! - OpenStreetMap lines on shared towers (`voltage=400000;220000`) belong to the line of each level they carry. Before, such a way counted only at its highest level, so the lower-voltage line running on the same towers broke where it reached them, and its pieces ended away from any substation. Now each level gets its own copy of the way, carrying the circuits the tag lists at that level: `voltage=380000;110000;110000` with `circuits=3` is one 380 kV and two 110 kV circuits, and the levels never carry more circuits than the way. A substation that states no voltage takes every level of the shared-tower ways that end at it.

- [#314](https://github.com/eigenergy/tellegen/pull/314) [`b6461f3`](https://github.com/eigenergy/tellegen/commit/b6461f3ed81dc8672fb39582583a211b02cbf453) Thanks [@samtalki](https://github.com/samtalki)! - The engine reads cases with PowerIO 0.11.9, up from 0.11.7. A dropped JSON document that carries PowerModelsDistribution's `data_model` marker now opens as a distribution case even when its tables are shaped like PowerModels', where it used to be reported as ambiguous. PSS/E two-winding transformers stated with CZ=2 or CZ=3 keep the impedance 0.11.7 read; 0.11.8, which this release skips, rescaled it. Two-winding transformers record `psse_magnetizing_referral` and `psse_winding2_ratio` in their extras where they apply, and splitting a three-winding transformer into its star legs keeps each winding's impedance correction table.

- [#318](https://github.com/eigenergy/tellegen/pull/318) [`a20d241`](https://github.com/eigenergy/tellegen/commit/a20d24165ed2c6e7260cbdfe075ca77588e92fb0) Thanks [@samtalki](https://github.com/samtalki)! - Synthetic grids with subtransmission no longer tie pockets through ground outside the requested region. Neighbouring pockets were tied along the shortest edge of a triangulation that spans the region's convex hull, so on a concave region two pockets could be "neighbours" across land the region does not hold: on California, a 741 km 66 kV tie ran through Nevada with `boundary_role` `tie_line`, and other ties of hundreds of kilometres crossed the sea. Now two pockets are tied only by a line that stays inside the region and is no longer than the pocket reach at its voltage (60 km at 66 kV, scaled with voltage). A pocket with no such neighbour is left untied and fed through its own step-down substation, as most pockets are, so the network stays connected. A line whose straight path stays inside the region also keeps its drawn route inside it, instead of being labelled `tie_line` because of the small offset that separates lines on the map. Transmission-only grids are unchanged.

## 0.5.0

### Minor Changes

- [#268](https://github.com/eigenergy/tellegen/pull/268) [`7f1852c`](https://github.com/eigenergy/tellegen/commit/7f1852cc9de537c3abf72a44b916c975c37f6114) Thanks [@frederikgeth](https://github.com/frederikgeth)! - Detect source-less islands on import and show one context-sensitive solve button
  in Network and Studies, with exclusions visible before solving and shared solver
  settings. Scroll Studies to the operating-point overview after successful explicit
  solves. Add explicit energized-network preparation for multiconductor power flow. Retain
  the full input for inspection, identify excluded source-less islands and unsupplied
  loads, and preserve and validate network scope in saved studies, solution modules,
  and CSV exports. Use default voltage-change tolerance 1e-4 V, absolute KCL tolerance 1e-4 A,
  and relative KCL tolerance 1e-5; other solver settings remain unchanged.

  Prepare energized networks directly from retained inputs without an IR text round trip.
  Columnar operating-point results retain load-model qualification and excluded-island provenance.

- [#268](https://github.com/eigenergy/tellegen/pull/268) [`7f1852c`](https://github.com/eigenergy/tellegen/commit/7f1852cc9de537c3abf72a44b916c975c37f6114) Thanks [@frederikgeth](https://github.com/frederikgeth)! - Expose multiconductor power flow settings and distinguish convergence from original load-model fidelity. Results and CSV exports retain qualification and effective settings. Simulation snapshots use version 2, with no canonical PowerIO solution for modified or unverified load equations; version 1 snapshots are reassessed on replay. Load-envelope defaults are unchanged and failed reruns retain the previous result.

- [#286](https://github.com/eigenergy/tellegen/pull/286) [`888859b`](https://github.com/eigenergy/tellegen/commit/888859b6ab4b11d63dabaadd6389e56d3227cd73) Thanks [@samtalki](https://github.com/samtalki)! - A multiconductor session can hand over its complete result as columns. `BrowserMcPfSession.resultTables()` returns `McPfResultTables`: the terminals, equipment ports, and source reactions of `result()`, row for row, with each name stored once and every value in a typed array. The worker transfers the arrays rather than copying them, and `mcPfResultTables(result)` gives a stored `McPfResult` the same form.

  The overview and the diagram now read a live session's operating point this way, so analysing a whole-city model no longer parses a 166 MiB JSON result into an object per terminal and port. `MulticonductorCase.overviewResult` holds either form.

- [#284](https://github.com/eigenergy/tellegen/pull/284) [`ef7e448`](https://github.com/eigenergy/tellegen/commit/ef7e448abf5959b489ac94b728283ea50bd67707) Thanks [@samtalki](https://github.com/samtalki)! - A multiconductor case can stay parsed in the engine instead of crossing the worker boundary as PowerIO IR text. `ingestJsonDrop` and `ingestDistCaseBytes` take `{ retain: true }` and then return the parsed module as `payload.input`, a `BrowserMcInput`, in place of `module_json`. `createMcPfSession` accepts that input, `BrowserMcPfSession.input()` returns the edited input in the same form, and `BrowserMcInput.moduleJson()` writes the IR text only when it is asked for. Without `retain`, both ingest calls return `module_json` as before.

  The Svelte controller imports multiconductor cases this way, so AC power flow on a whole-city model no longer fails with "input exceeds 128 MiB limit". For a 57,757-bus model, the pretty-printed IR was 187.6 MB. `MulticonductorCase.moduleJson` is now `MulticonductorCase.mcInput`, which holds either a `BrowserMcInput` or IR text.

- [#291](https://github.com/eigenergy/tellegen/pull/291) [`01184dd`](https://github.com/eigenergy/tellegen/commit/01184dd88035cfeb8c0186e8075685a3b6b6ec55) Thanks [@samtalki](https://github.com/samtalki)! - Generate state-level grids down to subtransmission, in Synthetic and
  OpenStreetMap mode. A region whose places lie mostly in one US state takes
  that state's demand (EIA-861 sales with an EIA-930 peak factor), capacity mix
  (EIA-860) and voltage ladder; California's is 500/230/115/66 kV. A ladder that
  reaches below 100 kV is built level by level: a meshed top level,
  subtransmission pockets fed from step-downs with tap junctions, regulated
  secondaries and nameplate sized by firm capacity credit. Synthetic California
  is held to the California Test System at three seeds, and OpenStreetMap
  California at its own run, in `docs/evidence/synth/cats/`.

  OpenStreetMap mode keeps 60–70 kV lines where the ladder reaches them, splits
  mapped lines at their junctions into tap buses, prunes spurs that end nowhere,
  leaves out junctions beyond the clip buffer, adds step-downs where the mapped
  network cannot carry its load, and regulates subtransmission buses beyond the
  pocket reach of any step-down. Generation is faster in both modes: angle
  solves use a sparse Cholesky factorisation, line ends snap through a grid
  index, and containment tests read only the polygon edges that can cross the
  point's latitude. OpenStreetMap California takes 1.1 s natively, from 5.1 s,
  and 1.8 s in the wasm engine; Synthetic California, 7,361 buses, 1.3 s in the
  wasm engine.

  The report gains `BusKind` `"tap"`, `context.subdivision`,
  `context.demand_by_subdivision`, `context.fuel_mix_basis`, and the
  `"subdivision"` voltage basis. `limits.max_bus_count` defaults to 12,000,
  from 3,000. A transmission-only synthetic grid sized from demand still stops at
  3,000 buses; one that reaches subtransmission is sized up to the cap.

### Patch Changes

- [#285](https://github.com/eigenergy/tellegen/pull/285) [`3aa86e6`](https://github.com/eigenergy/tellegen/commit/3aa86e6ca4c79d485cf452c6806065644ec5f7ce) Thanks [@samtalki](https://github.com/samtalki)! - Grow the engine's wasm memory in larger steps. The allocator used to grow
  linear memory one 64 KiB page at a time, and on a 57,757-bus distribution case
  those tens of thousands of grows took most of the ingest. Ingesting that case
  in the worker is now about three times faster. Linear memory, which never
  shrinks, can end a few percent higher than before after a large ingest.

## 0.4.6

### Patch Changes

- [#273](https://github.com/eigenergy/tellegen/pull/273) [`5e9b3a8`](https://github.com/eigenergy/tellegen/commit/5e9b3a8a5b1ef616091366e53ce7059d97162d79) Thanks [@samtalki](https://github.com/samtalki)! - Add a structured log of errors and engine findings. `app.log` records what PowerIO reported while reading a case or a geographic layer, what each solve reported, what each export's writer reported, and every `app.error`, with severity, step, source, code, file, element and buses. `DiagnosticLogView` shows it grouped by step and file with filters, Copy and Download; the default shell adds a "Log" panel, and case import notes now list their findings as rows. `Solution` carries the solve's `diagnostics` (islands, HVDC transfers), which the browser Study already returned.

## 0.4.5

### Patch Changes

- [#264](https://github.com/eigenergy/tellegen/pull/264) [`75edb80`](https://github.com/eigenergy/tellegen/commit/75edb800137d908d56f17aa38221fa62f96e0615) Thanks [@samtalki](https://github.com/samtalki)! - The DC OPF, DC power flow and AC power flow solve networks with in-service HVDC lines. Each line's stated transfer enters the bus balance as fixed injections at its two terminal buses, as PowerIO 0.11.7 prepares them, and the solve reports PowerIO's `BUILD.HVDC.FIXED_INJECTION` diagnostic. A line with a terminal bus outside the solve injects at neither end and reports `BUILD.HVDC.TERMINAL_INACTIVE`. Generated OpenStreetMap grids with HVDC links now open, solve and export. The AC OPF and the SOC relaxation still refuse in-service HVDC lines.

## 0.4.4

### Patch Changes

- [#254](https://github.com/eigenergy/tellegen/pull/254) [`020ca51`](https://github.com/eigenergy/tellegen/commit/020ca5140035f294dbb7b14c3747cf6de4b97092) Thanks [@samtalki](https://github.com/samtalki)! - Build against PowerIO 0.11.7. AC power flow on a case with HVDC lines now
  includes their scheduled transfers as fixed bus injections; DC OPF and DC power
  flow still leave them out. OpenDSS feeders read the circuit's source
  impedance, so the distribution graph gains an internal source bus and its
  impedance line, and a `switch=y` line reads as a closed 1 mOhm line. PSS/E
  VSC DC lines are read instead of skipped.

## 0.4.3

### Patch Changes

- [#171](https://github.com/eigenergy/tellegen/pull/171) [`1fbc8f1`](https://github.com/eigenergy/tellegen/commit/1fbc8f1ee9f432aa9ee5bb390281b67af16f21ed) Thanks [@samtalki](https://github.com/samtalki)! - `SolveRequest` accepts `start: "flat" | "case"` (`PowerFlowStart`). With
  `"case"`, the AC power flow starts Newton from the case's stored bus voltages
  (each bus's stored magnitude and its angle relative to the reference bus), and
  falls back to the flat start if that state does not converge. Other
  formulations refuse `"case"`. AC power flow now also accepts a reference bus
  with a nonzero stated angle and reports every angle against it.

- [#194](https://github.com/eigenergy/tellegen/pull/194) [`65dd440`](https://github.com/eigenergy/tellegen/commit/65dd4403665c2682850175ef75f3dcbcfa86e4b2) Thanks [@samtalki](https://github.com/samtalki)! - Add an opt-in, capability-gated browser AC OPF client backed by a separate
  WASI worker, with hard worker cancellation and no main-thread fallback.

- [#175](https://github.com/eigenergy/tellegen/pull/175) [`a54557f`](https://github.com/eigenergy/tellegen/commit/a54557f23d755ec77814f74e0dcca5d09ff11a82) Thanks [@samtalki](https://github.com/samtalki)! - DC OPF sensitivities now cover requests with linear `constraints`: every cell
  differentiates the constrained program. The new `ConstraintLimit` parameter
  differentiates with respect to a constraint's limits, with columns keyed
  `{ Constraint: index }` by request position.

- [#173](https://github.com/eigenergy/tellegen/pull/173) [`d768cb2`](https://github.com/eigenergy/tellegen/commit/d768cb2a96f0fbd70b93169b9f7b50af3176e332) Thanks [@samtalki](https://github.com/samtalki)! - DC OPF requests accept `limits` (`LimitOptions`):
  - `angle_difference: false` drops the angle-difference rows.
  - `thermal` keeps `"all"`, `"rated"`, or `{ branches: [...] }` thermal limits.
  - `lazy` enforces thermal limits incrementally until none is violated.

  `SolveResponse.limit_rounds` (`LimitRound[]`) reports each solve's program size,
  iterations, and violations. The program also no longer carries rows for
  inactive limits or pinned shedding, which lets PGLib's `case78484` converge.

- [#170](https://github.com/eigenergy/tellegen/pull/170) [`5bd83ed`](https://github.com/eigenergy/tellegen/commit/5bd83ed4ccd79e36290aef146702b3ca398b8d18) Thanks [@samtalki](https://github.com/samtalki)! - `SolveRequest` accepts `constraints`: linear constraints on the DC OPF over
  branch flows, bus net injections, and generator outputs, such as interface
  or transfer limits. Each states `lower <= sum(coefficient * quantity) <= upper`
  in MW. `SolveResponse.constraints` reports each row's value, limits, shadow
  price, and whether it binds, and `ProblemCaps.constraints` lists the term kinds
  a formulation accepts. The new types are `LinearConstraint`, `ConstraintTerm`,
  `ConstraintTermKind`, and `ConstraintResult`. Other formulations refuse
  constraints.

- [#228](https://github.com/eigenergy/tellegen/pull/228) [`20c0f73`](https://github.com/eigenergy/tellegen/commit/20c0f7348482106f286818ee3ecf4c0d50b2e17d) Thanks [@samtalki](https://github.com/samtalki)! - Multiconductor graphs carry declared voltage limits and ratings, and the Studies
  view gains an operating-point overview.

  In `@tellegen/engine`, `DistGraphBus.voltage_limits` holds the model's declared
  phase–neutral and phase–phase voltage bounds in volts, and `DistGraphEdge.rating`
  holds per-conductor ampacity (`i_max`) or, for a transformer, its largest winding
  rating at each bus it connects (`s_rating_by_bus`), the same on every winding-pair
  edge. Both are present only when the model declares them.

  In `@tellegen/svelte`, `McWorkbench` summarises a multiconductor power-flow result:
  violations, losses, voltage ranges per declared reference, maximum loading and
  maximum unbalance; a ranked issue list that selects the bus or branch; search
  over buses and branches; per-phase voltage bars against declared limits and
  per-conductor currents at both ends; sortable bus and branch tables; and CSV export. Cases
  larger than 25,000 buses compute the overview on request. Setting
  `MulticonductorCase.schematic` makes `TellegenMap` show the case as a deck.gl
  schematic or at its source positions, with an animated switch between them,
  result colouring, the shared selection and PNG/SVG export. `overviewResult` holds
  the operating point the overview and schematic share. The schematic layout runs in
  the engine: `mcSchematicLayout` in `@tellegen/engine` returns tidy or leaf-order
  geometry and the display forest, reserving room below each bus for its attached
  equipment. The schematic draws transformer, switch (open or closed) and attachment
  symbols (load, generator, inverter-based resource, source, shunt) with a legend.
  Lines show their conductors at close zoom; buses are named with short ids; parts not
  energised from any source are drawn faint; and outside selections fly into view.
  The schematic can be walked bus by bus from the keyboard, with a spoken description.
  Solved P/Q and power-flow arrows show at close zoom, hover is linked across the
  schematic and tables, and each LV network (galvanic zone) is outlined (on geographic
  positions, as a corridor along its lines) and tinted by its worst state, with a summary tag. MV lines draw heavier than LV, and LV
  detail fades when zoomed out. Sources, generators, large IBRs and transformers stay
  visible as fixed-size landmarks, placed by priority. Geographic positions draw over the main
  map's basemap, which fades in and out with the layout switch. The diagram opens on the case's own
  positions and switches to the schematic from there. Branches drawn along the same route fan
  apart on hover, with a card to pick between them, and buses at the same point spread
  apart the same way. The schematic can be downloaded as a PowerIO
  diagram layer, follows a case's own routes in source positions, and a selected
  branch gets a multi-wire view of its conductors. Unbalance is the voltage
  unbalance factor from terminal phasors, shown beside the magnitude spread.
  `controller.multiFullResult`
  reads the full operating point from a stored result or the live session, and
  `TellegenShell` keeps `overviewResult` current for the active case
  (`controller.followOverview`, `readOverview` and `overviewOnRequest`). A
  multi-winding transformer counts once in losses and issues, and its loading is
  judged per connected bus. Graph buses carry `nominal_voltage`, the declared rating
  of a winding or source there; the diagram colours lines by voltage level, and a
  hover shows the feeder and network of what it is over, with an optional path back
  to the source. Graph buses also carry `attachments` (each attachment's terminals in
  its own order and its connection) and transformer edges `windings` (bus, wye or
  delta, terminals, rating). The diagram draws each transformer once with its winding
  connections or centre tap, and each load or shunt with its conductors and, closest
  in, its terminals. The
  renderer-independent logic lives in `src/lib/diagram`, ported from the diagram
  projection draft ([#177](https://github.com/eigenergy/tellegen/issues/177)).

- [#172](https://github.com/eigenergy/tellegen/pull/172) [`21b8892`](https://github.com/eigenergy/tellegen/commit/21b8892712aa5995e78d2bb5ca01b362016e8c9b) Thanks [@samtalki](https://github.com/samtalki)! - Solves accept networks with several islands. Every formulation solves each
  supplied island against its own reference, so each island clears at its own
  price. `SolveResponse.diagnostics` (`SolveDiagnostic[]`) reports how the solve
  treated the islands. An island with no in-service generator is left out with
  its unserved load stated (`island_deenergized`). A supplied island without a
  reference bus gets one at its largest generator
  (`island_reference_designated`). If one island states several references, the
  AC power flow keeps the first as its slack (`island_extra_reference`).

- [#229](https://github.com/eigenergy/tellegen/pull/229) [`feb9cb0`](https://github.com/eigenergy/tellegen/commit/feb9cb0a9f991479ab5888a0ac83e3548268fc33) Thanks [@samtalki](https://github.com/samtalki)! - Multiconductor graphs carry every bus voltage bound PowerIO reads, in volts.
  `DistVoltageLimits` gains the phase-to-ground bounds (BMOPF `v_min`/`v_max`, PMD
  `vm_lb`/`vm_ub`) as `v_min_by_terminal` and `v_max_by_terminal`, keyed by the phase
  terminal PowerIO assigns each bound to, and the sequence and neutral-to-ground
  bounds `vpos_min`, `vpos_max`, `vneg_max`, `vzero_max` and `vn_max`. A bound vector
  that does not match the bus's phase terminals, or a non-finite entry, is left out.
  `vpp_pairs` names the phase-terminal pairs that `vpp_min`/`vpp_max` are ordered by,
  (1,2), (2,3), (3,1) of the phase terminals as BMOPF 0.2.0 states, on a bus with two
  or three phase terminals.

- [#194](https://github.com/eigenergy/tellegen/pull/194) [`c721344`](https://github.com/eigenergy/tellegen/commit/c7213444e5c6e9a904a9db73e3195c755b05d875) Thanks [@samtalki](https://github.com/samtalki)! - Expose AC OPF recovery diagnostics from the POUNCE 0.13.0 worker and show the
  total iteration count, including retries, in the solve card. Mark recovered
  solves while preserving support for responses without recovery diagnostics.

## 0.4.2

### Patch Changes

- [#223](https://github.com/eigenergy/tellegen/pull/223) [`880f6f3`](https://github.com/eigenergy/tellegen/commit/880f6f36be4039674660f84508c1565749117e46) Thanks [@samtalki](https://github.com/samtalki)! - The OpenStreetMap provenance block records the Overpass answer's licence notice (`osm3s.copyright`) as `copyright`.

- [#222](https://github.com/eigenergy/tellegen/pull/222) [`869302d`](https://github.com/eigenergy/tellegen/commit/869302d90c96546b200b2350e78851331656f374) Thanks [@samtalki](https://github.com/samtalki)! - OpenStreetMap grids no longer inflate their generation. A plant and its mapped units count once (the larger of the plant's tag and the units' sum), and a generator with no output tag, mostly rooftop solar, adds nothing instead of an estimated 20 to 200 MW. The Overpass query fetches only generators rated in MW or GW, which shrinks answers (Luxembourg: 1.4 MB to 0.9 MB).

## 0.4.1

### Patch Changes

- [#215](https://github.com/eigenergy/tellegen/pull/215) [`2abf68f`](https://github.com/eigenergy/tellegen/commit/2abf68f1d659f77344934e4200719d0c543194f5) Thanks [@samtalki](https://github.com/samtalki)! - The package exports its two large assets: `@tellegen/engine/wasm` is the
  WebAssembly binary and `@tellegen/engine/places` the populated places table. A
  host that preloads or budgets them names them by export (in Vite,
  `import engineWasmUrl from "@tellegen/engine/wasm?url"`) instead of reaching
  into `dist/wasm-pkg/tellegen_bg.wasm` and `dist/data/populated_places.json`.

- [#213](https://github.com/eigenergy/tellegen/pull/213) [`0cc5d77`](https://github.com/eigenergy/tellegen/commit/0cc5d77bfb79760fd326943aacafd0c89db14640) Thanks [@samtalki](https://github.com/samtalki)! - Synthetic generation refuses an unknown key at every level of the request, not
  only at the top, so a misspelt `limits`, `islands`, `osm`, `demand`,
  `calibration`, `validation`, `region` or `fallback_from` option is an
  `invalid_request` instead of being ignored. `limits.max_area_km2` must be
  positive and finite, and `limits.max_branch_factor` finite and at least 1.

  OpenStreetMap mode keeps to `limits.max_bus_count`. When the mapped substation
  levels and converters make more buses than the cap, the lowest substation
  levels are left out, one at a time, until they fit, and the
  `osm_bus_count_capped` warning says which were kept. A region whose highest
  level alone exceeds the cap is refused as `invalid_request`.

  `data/populated_places.json` records its source: it is now an object that names
  Natural Earth v5.1.2 and the SHA-256 of `ne_10m_populated_places_simple.geojson`,
  with the same rows under `places`, written by
  `scripts/derive-populated-places.py`. The report's `provenance.places` carries
  the new `source` and `source_sha256`. `loadSyntheticPlaces` still accepts a bare
  array of rows, whose provenance names no source.

## 0.4.0

### Minor Changes

- [#154](https://github.com/eigenergy/tellegen/pull/154) [`a3fdbd3`](https://github.com/eigenergy/tellegen/commit/a3fdbd3923b964654582bb384b57bd0b4ab90887) Thanks [@samtalki](https://github.com/samtalki)! - Multiconductor power-flow sessions answer a load edit with a constant-size
  summary instead of the complete terminal and equipment result, in one worker
  round trip. `BrowserMcPfSession.replaceLoadPowers` now resolves to
  `McPfSummary`; session creation returns the initial summary; detail is
  fetched on demand with `detail()` (one bus and a page of equipment ports) and
  `terminalVoltages()`/`terminalCurrents()` (transferred `Float64Array`s), and
  `result()` still returns the full result for export. Sessions report the
  engine, transfer, and parse time of each edit and the engine's live and peak
  heap. In `@tellegen/svelte`, `MulticonductorCase.result` is now the summary,
  `mcFullResult` holds a stored full result when no session does, and
  `McResults` accepts either with an optional `detail` loader.

- [#203](https://github.com/eigenergy/tellegen/pull/203) [`2ccb61c`](https://github.com/eigenergy/tellegen/commit/2ccb61c3429e4488c06c90063fbd927614d445de) Thanks [@samtalki](https://github.com/samtalki)! - Plain names for the generated types and version constants. `CONTRACT_VERSION`
  is now `ENGINE_VERSION` (the package version), `CONTRACT_SOURCE_SHA256` is now
  `API_SOURCE_SHA256` (the hash of `crates/tellegen/src/api.rs` the types were
  generated from), and the `@tellegen/engine/contracts` subpath is now
  `@tellegen/engine/types`. `@tellegen/engine/synth` is unchanged.

- [#197](https://github.com/eigenergy/tellegen/pull/197) [`786ebc8`](https://github.com/eigenergy/tellegen/commit/786ebc893b2b17b0ef55be3e6cb608dc4cf545bf) Thanks [@samtalki](https://github.com/samtalki)! - Synthetic grid generation. `createSynthSession(request, options)` opens a
  `BrowserSynthSession` on a dedicated generation worker, so cancelling a run
  never touches the interactive studies; the options take `osm`, `places` and
  `signal`. Each `advance()` runs one stage (`context`, `site_buses`,
  `topology`, `electrify`, `dc_opf`, `calibrate` once per iteration, `ac_pf`,
  `finalize`), and `run(onStep, signal)` loops them. `preview()` returns
  transferred typed arrays for binary map layers, `report()` the
  `GenerationReport`, `takeModule()` the PowerIO module with bus locations and
  branch routes, and `ingest()` the same `IngestedCase` a dropped `.pio.json`
  of that module produces; `exportGridfm()` writes GridFM graphkit JSON.
  `source: "osm"` builds the grid from Overpass documents passed as the `osm`
  option. `generateSynthetic` runs every stage in one request,
  `syntheticOverpassQueries` returns the Overpass QL for a region, and
  `loadSyntheticPlaces`, `fetchSyntheticPlaces` and `syntheticPlacesUrl` handle
  the bundled Natural Earth places table, now shipped as
  `data/populated_places.json`. Generator refusals reject with
  `SynthEngineError` and its `code` (for example `osm_insufficient`). Request
  and report types are generated from Rust and exported from
  `@tellegen/engine/synth`. `EngineHost` gains `kind` (`"worker"` or
  `"direct"`). Ingest payloads gain `coords_method`, which is
  `"generated"` when the module's history records a synthetic generation,
  so a generated grid's coordinates are not taken for a topology layout.
  Generated rows keep their annotations under `extras.tellegen_synth`, and the
  module is named `tellegen_synth_<request hash prefix>`. A ring edge that jumps
  more than 180° of longitude (a region written across the antimeridian the
  short way) is refused, request values are bounded well outside any real
  system, and OpenStreetMap circuit counts are capped at 12 per way. The
  generator adds about 0.8 MB to the wasm module (about 0.3 MB gzipped).

### Patch Changes

- [#195](https://github.com/eigenergy/tellegen/pull/195) [`d476c3d`](https://github.com/eigenergy/tellegen/commit/d476c3d0fba3306a8fc5695e29cb936499c6112a) Thanks [@samtalki](https://github.com/samtalki)! - Build against PowerIO 0.11.5. Out-of-service loads and shunts no longer enter
  the DC and AC OPF preparations, a saved multiconductor Study whose PowerIO
  solution carries more than 65,536 terminal values reads back instead of
  failing with `READ.MODULE.INVALID`, and PSS/E cases read closer to how PSS/E
  defines them: a two-winding transformer whose winding 2 ratio is not one
  scales its impedance by the square of that ratio, switched shunts read
  `MODSW` 1 as discrete and 2 as continuous voltage control, and double-quoted
  names and circuit ids are accepted. Solves of affected cases change
  accordingly.

- [#203](https://github.com/eigenergy/tellegen/pull/203) [`01f9a1e`](https://github.com/eigenergy/tellegen/commit/01f9a1e990bbec5a0adbc0545b9abb6edeb483dc) Thanks [@samtalki](https://github.com/samtalki)! - Build against PowerIO 0.11.6 with its default `sincal` feature off, so the
  wasm engine still links without a C compiler and lists no SINCAL format.
  MATPOWER cases that convert demand or impedance units after their literal
  data, such as case33bw's kW and ohm blocks, now read with the converted
  values. A multiconductor case with an island that has no voltage source is
  refused instead of being anchored implicitly, and partial three-winding
  service states keep their own IR record. PSS/E loads read `YQ` with the PSS/E
  sign and net out distributed generation, revision 34 node columns sit where
  PSS/E 34 writes them, the two-winding magnetizing admittance reaches bus I,
  and three-winding transformers keep each winding's status and all twelve
  ratings, so solved results change for such cases. Re-import Studies saved
  from the earlier reading from the original file.

## 0.3.0

### Minor Changes

- [#97](https://github.com/eigenergy/tellegen/pull/97) [`5d93591`](https://github.com/eigenergy/tellegen/commit/5d93591d74ecbba1b80fc1e0f9a9fc8e4de4cc31) Thanks [@samtalki](https://github.com/samtalki)! - Save a case with its changes and results as a portable Study. Planning goals are
  optional. Preserve geographic positions, line paths, drawings, camera settings,
  and unsolved cases. Keep cumulative demand changes and reset electrical inputs
  to the base case while retaining history.

  Add searchable equipment selection and bounded capacity or demand planning.
  Share supported objective expressions, verified candidate results, activity,
  and explicit proposal approval across browser and native tools. Every attempted
  solve counts against the stated budget.

  Restore Texas7k through reusable generator-cost preparation, with original cost
  data and measured fit errors available in Model details. Show every configured
  demo case, including an explanation when a case is unavailable.

  Add movable, resizable panels with saved layouts. Display geographic data on
  the map and drawing coordinates on a plain canvas. Include balanced AC power
  flow with voltage and angle results.

  Introduce `@tellegen/webmcp` at 0.1.0. Agents can list and select cases, query the
  same saved state displayed on screen, and continue a Study. Combine connection
  instructions and recorded tool activity in one Agent panel.

- [#129](https://github.com/eigenergy/tellegen/pull/129) [`4101e61`](https://github.com/eigenergy/tellegen/commit/4101e61cb6918e1c74164412de4ca0b5aee4c26c) Thanks [@frederikgeth](https://github.com/frederikgeth)! - Add retained fixed-point multiconductor power-flow sessions. Reuse the sparse
  factorization and last converged voltage for automatic load P/Q edits, expose
  the live session through the browser engine, and materialize portable snapshots
  only when they are needed for save, export, or geography operations.

- [#113](https://github.com/eigenergy/tellegen/pull/113) [`653bf18`](https://github.com/eigenergy/tellegen/commit/653bf186dbc8528d95633364cc42e2529708542f) Thanks [@frederikgeth](https://github.com/frederikgeth)! - Add multiconductor AC power flow for supported BMOPF networks and typed PowerIO
  inputs, including explicit neutral conductors and finite-leakage transformers.
  Inspect terminal voltages, currents, source powers, convergence, and KCL residuals.
  Save and reopen distribution studies with their input and solution modules.

  Use published PowerIO 0.11.1 dependencies. Portable electrical modules continue
  to use PowerIO IR generation 2.

  Apply the OpenDSS load-voltage envelope and report voltage validity separately
  from convergence. Support fixed-tap single-phase autotransformers, including
  ANSI Type A/B ratios, winding impedance, and excitation shunts.

  Retain electrical results when attaching geography to saved distribution studies.
  Share cancellable calculations between browser controls and WebMCP, expose
  terminal results to agent queries, and add compact notifications and
  privacy-filtered usage events.

## 0.2.0

### Minor Changes

- [#60](https://github.com/eigenergy/tellegen/pull/60) [`75021aa`](https://github.com/eigenergy/tellegen/commit/75021aa821ec5a93f35ff63ca87506aea52b42cf) Thanks [@samtalki](https://github.com/samtalki)! - Add one-pass typed JSON ingestion and bound browser file-drop batches by count
  and bytes.

- [#83](https://github.com/eigenergy/tellegen/pull/83) [`670958b`](https://github.com/eigenergy/tellegen/commit/670958b95cc05c7f24fe04694c51dfc9dd907e9a) Thanks [@samtalki](https://github.com/samtalki)! - A saved study now states the powerio release that wrote it, and a study saved by
  an earlier build no longer loads. Open the source case and save the study again.
  Case uploads are parsed as bytes, so a `.raw` or `.aux` exported in CP1252 is
  refused rather than silently mangled.

- [#60](https://github.com/eigenergy/tellegen/pull/60) [`bf35bb3`](https://github.com/eigenergy/tellegen/commit/bf35bb3988a03efc43c1201ae960859c152d26b4) Thanks [@samtalki](https://github.com/samtalki)! - Parse dropped cases from bytes, preserving decoding errors and enabling
  PowerWorld `.pwb`. Add `ingestModelJson` and route `.epc` files through the PSLF
  reader.

### Patch Changes

- [#60](https://github.com/eigenergy/tellegen/pull/60) [`4d5c2a4`](https://github.com/eigenergy/tellegen/commit/4d5c2a44a7bef2e2d0bfd0c16ab6a57a8c3daebb) Thanks [@samtalki](https://github.com/samtalki)! - Retire the wasm instance after a trap instead of serving the next request from
  it, bound the string entry points at the same 128 MiB limit as their byte
  counterparts, frame a single-point selection instead of clamping to maximum
  zoom, and keep the parsing indicator up while dropped JSON cases materialize.

- [#60](https://github.com/eigenergy/tellegen/pull/60) [`bd043f1`](https://github.com/eigenergy/tellegen/commit/bd043f15de3be6d3b78c236285bca570d0f3e8e6) Thanks [@samtalki](https://github.com/samtalki)! - Include lowered three-winding rows in rendered transmission topology and mark
  display-only rows as non-editable. Report canonical and rendered analysis row
  counts separately.
