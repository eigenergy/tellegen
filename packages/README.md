# Packages

- `engine/` is `@tellegen/engine`, the browser engine package for case parsing,
  power flow and OPF in WebAssembly, `Study` preview and commit, sensitivities, and generated
  TypeScript types.
- `svelte/` is `@tellegen/svelte`, the Svelte component package for the map,
  panels, file imports, and calculation controls.
- `webmcp/` is `@tellegen/webmcp`, the WebMCP tool definitions,
  registration lifecycle, and test surface without a UI framework dependency.
- `analytics/` is `@tellegen/analytics`, a dependency-free client for
  opt-in usage counts. The host lists the events it can send to Umami Cloud.

`apps/web`, `examples/browser-minimal`, and `examples/svelte-minimal` are private npm
workspaces. `apps/web` is the hosted demo.
The examples are downstream import checks and integration references.

Each browser package builds independently. `@tellegen/svelte` builds after
`@tellegen/engine` because it depends on the engine package and reexports its
browser helpers where the UI needs them.
