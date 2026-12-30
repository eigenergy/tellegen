---
"@tellegen/engine": patch
---

Add retained balanced module handles (`BalancedInput` / `BrowserBalancedInput`) and `ingestCaseRetained` so ingest, geo sidecars/layouts, and `createStudy` can operate directly on in-engine `PioModule` values without serializing and double-escaping large PowerIO IR strings across the WebAssembly boundary.
