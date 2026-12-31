---
"@tellegen/engine": patch
"@tellegen/svelte": patch
---

AC OPF keeps each reported iteration through restoration and recovery. After success, failure or cancellation, inspect the trace and download it as JSON. The live plot still draws at most 96 reports. Both Svelte entry points export `IterationChart` and `IterationInspector` for custom panels.

Engine hosts can set `everyIteration: true` with `onProgress` on a controlled AC OPF solve. Update the separate AC OPF WASI download to receive every iteration. Older builds can still throttle reports.
