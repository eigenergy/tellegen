# Svelte Minimal Example

This Vite and Svelte 5 app mounts `TellegenViewer` with its map, panels,
file picker, and calculation results.

The example disables `loadDefaultCases`, so the viewer starts empty. Drop a
MATPOWER `.m`, PSS/E `.raw`, PowerWorld `.aux`/`.pwb`, or PSLF `.epc` case
onto the page. The browser reads the file and runs the calculation locally
with WebAssembly.

Run it from the repository root:

```sh
npm ci
npm run wasm
npm run build:engine
npm run build:svelte
npm --workspace @tellegen/example-svelte-minimal run dev
```

Build `@tellegen/svelte` before starting Vite. The example imports the
components from the package’s `dist/` directory.

`custom.html` builds a separate case explorer from `TellegenProvider`, the controller, and
`DistributionResults`. It has no dependency on the hosted demo or its routes.
