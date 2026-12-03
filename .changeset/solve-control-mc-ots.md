---
'@tellegen/engine': patch
---

The multiconductor OPF and transmission switching take the AC OPF's solve control: progress events, a deadline, a stop flag, and `solver` limits and tolerances. A stopped multiconductor OPF returns its last point; a stopped switching search returns its incumbent. Python's `solve_ots` takes `callback`, `time_limit` and `solver`, and `tellegen ots-compare` takes `--time-limit` and `--max-iterations`. The progress event descriptions in the generated types name the switching search.
