---
"@tellegen/engine": patch
---

Add the experimental water engine API: read EPANET `.inp` networks, simulate them (EPANET's global gradient algorithm, falling back to the content model and NC) and optimise pump schedules, in a WASI worker loaded from a configured asset.
