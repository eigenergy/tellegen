---
"@tellegen/engine": patch
---

Experimental multiconductor OPF: `options.inner_refinement` (default `true`). Set it to `false` to skip the linear solver's own refinement of each back-solve, which can save time on large networks.
