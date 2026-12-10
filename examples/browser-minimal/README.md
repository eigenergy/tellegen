# Browser Minimal Example

This TypeScript app uses `@tellegen/engine` to open a 14-bus MATPOWER case
and run DC optimal power flow in the browser. It then previews adding 25 MW
at bus 3, applies the edit, and displays the predicted cost change, the
recalculated cost, and the nodal price sensitivities to demand at bus 3.

Run it from the repository root:

```sh
npm ci
npm run wasm
npm run build:engine
npm --workspace @tellegen/example-browser-minimal run dev
```
