# Architecture

tellegen is a differentiable power flow and optimal power flow engine written
in Rust for native targets and WebAssembly. The public browser packages are
`@tellegen/engine`, `@tellegen/svelte`, and `@tellegen/webmcp`; the SvelteKit
hosted demo is one private consumer.

## Repository layout

A Cargo workspace and a web app, side by side.

- `crates/tellegen`: the engine. It reads a case with PowerIO and runs the selected power flow or OPF. The result carries the fields and sensitivities that formulation defines.
- `crates/tellegen-wasm`: the `wasm-bindgen` adapter that exposes the engine to the browser, built with `wasm-pack`.
- `crates/tellegen-server`: a native HTTP server that serves the bundled cases and the static app.
- `crates/tellegen-cli`: a command line front end over the engine's JSON API.
- `crates/benchmarks`: a private harness that runs the PGLib-OPF corpus for validation and timing.
- `packages/engine`: the public browser engine package, TypeScript types generated from Rust, and browser wasm transport.
- `packages/svelte`: the public Svelte component package for maps, panels, local case files, and calculation controls.
- `packages/webmcp`: WebMCP tool definitions, validation, and registration lifecycle.
- `apps/web`: the private SvelteKit hosted demo that consumes `@tellegen/svelte`.
- `examples/browser-minimal`: a minimal downstream app that imports `@tellegen/engine` directly.
- `examples/svelte-minimal`: a minimal downstream app that imports `@tellegen/svelte`.

powerio owns parsing and the network and display formats; the engine and the app depend on it.

The electrical and water solvers share the stop flag, deadline and observer
definitions in `crates/tellegen/src/control/runtime.rs`. Each engine compiles
that source with its own reporting code. The water package stays outside the
electrical dependency graph and has its own WASI module.

## The engine

The balanced-network interface supports these formulations:

- **DC power flow** and **DC OPF**: a B–θ linear/quadratic program;
- **AC power flow**: Newton’s method in polar coordinates; and
- **SOCWR**: the Jabr second-order cone relaxation of AC OPF, in W-space,
  enabled by the `conic` feature.

The optional native `acopf` feature adds exact polar AC OPF through POUNCE.
It reports independently checked primal results, LMPs, and selected derivatives
with respect to demand and line ratings. Derivatives require a suitable active
set; the API reports when degeneracy makes them unavailable. The browser runs
this calculation in a separate WASI worker. Its module, source information and
license notices are released separately from the ordinary engine package.
When the host supplies the module URL, the worker loads it on the first AC OPF request.

Multiconductor power flow is enabled by the default `mc-pf` feature. The
optional native `mc-opf` feature provides multiconductor optimization; the
ordinary browser, HTTP and Python adapters do not enable it.

The formulations share one result structure, but they do not claim the same
quantities. DC power flow returns angles and branch flows without prices,
optimized dispatch, or sensitivities. DC OPF adds dispatch, objective value,
LMPs, and KKT sensitivities. AC power flow returns voltages and nodal
injections with Newton sensitivities. SOCWR exposes the quantities and conic
KKT sensitivities defined by the relaxation. Formulations that implement the
`Differentiable` trait accept an output `Operand` and input `Parameter`;
the common driver solves the retained KKT or Newton system for the requested
forward or adjoint columns.

The default engine is Rust and compiles to WebAssembly, so the same code runs
natively and in the browser. Clarabel optimizes the convex models. The
sensitivity calculations use faer. The Python wheel enables nonlinear AC OPF.
Rust callers enable the `acopf` feature. The browser loads the separate
experimental WASI worker. The ordinary browser module uses
`wasm32-unknown-unknown` and the AC OPF module uses `wasm32-wasip1`.

## Individual calculations and interactive edits

- `solve_module_json(module_json, request_json)` reads a PowerIO module and returns the
  requested power flow or OPF result. `capabilities_json()` lists the available
  formulations and sensitivity requests.
- `PreparedModule::from_json(module_json)` parses the input once. Call
  `solve_controlled(request_json, control)` on the handle for each scenario.
  Python [`Case`](python.md#repeated-solves) uses this handle for repeated
  solves with independent edits and solver settings.
- A `Study` prepares the solver workspace for a PowerIO module. `commit`
  reruns the selected calculation with a set of `NetworkEdit`s and can return
  sensitivity columns with the result. `preview` uses derivatives at the last
  committed point to estimate how an edit changes the result.

## Browser packages

`packages/engine` is the reusable package surface. It exports the generated
types, case and display parsers, power flow and OPF functions for PowerIO
modules, the calculation catalog, the browser `Study`, and the WebAssembly
transport. It has no SvelteKit dependency.

`packages/svelte` consumes `@tellegen/engine` and exports the map, panels, local
file import controls, calculation controls, state provider, and full viewer as Svelte components.

`packages/webmcp` exports tool definitions, runtime validation, and registration
through an adapter that does not depend on Svelte or the engine package.

`apps/web` consumes the Svelte package and keeps demo concerns: routes, SEO,
credits, privacy, deployment, and bundled case pages. Embedded viewers have
neutral defaults: local files, no backend, no bundled cases, and no footer.

The public `Controller` class delegates case imports, balanced calculations,
distribution calculations and results, and calculation settings to separate
modules. Consumers keep using the same class methods; the provider owns their
lifetime and frees engine resources when it is disposed.

## In the browser

`@tellegen/engine` ships the ordinary wasm module built from
`crates/tellegen-wasm`. It supports DC power flow, DC OPF, AC power flow,
SOCWR, multiconductor power flow, generation, collection imports and dynamics.
Experimental dynamics tools remain disabled in the UI until the host or user
enables them. The hosted demo's server compute endpoints are an opt-in DC OPF
fallback (`TELLEGEN_SERVER_COMPUTE`).

The Svelte package uses `Study` for supported balanced calculations. `preview`
returns a first-order update for the quantities the calculation defines;
`commit` recalculates the operating point and can return a selected sensitivity
column. DC power flow returns no sensitivities and rejects such requests.
Multiconductor power flow reuses its prepared network between load edits. AC OPF uses the
separate worker described above, which reuses the compiled module but creates
a fresh WASI instance for each calculation. Cancellation terminates that
worker. AC scenario comparisons materialize the requested changes on independent
copies of the original PowerIO input. The worker calculates metrics across
the full network for each trial. Applying a scenario updates the case with
the trial’s electrical input and result together.

Supported local case files run in the browser and are not uploaded.

## Sources

- Rust to WebAssembly: [wasm-bindgen](https://github.com/wasm-bindgen/wasm-bindgen), [wasm-pack](https://crates.io/crates/wasm-pack)
- Solvers and linear algebra: [Clarabel.rs](https://github.com/oxfordcontrol/Clarabel.rs), [faer](https://docs.rs/faer/latest/faer/)
- Convex relaxation: R. A. Jabr, "Radial distribution load flow using conic programming," IEEE Transactions on Power Systems, 21(3), 2006.
- Svelte: [`$state`](https://svelte.dev/docs/svelte/$state)
