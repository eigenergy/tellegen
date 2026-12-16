---
'@tellegen/engine': patch
---

Multiconductor OPF and transmission switching now report progress and support deadlines, cancellation and solver settings. A stopped multiconductor solve returns its last available point. A stopped switching search returns the best feasible topology found so far, if any.

In Python, pass `callback`, `time_limit` or `solver` to `solve_ots`. On the command line, use `tellegen ots-compare --time-limit` or `--max-iterations`.
