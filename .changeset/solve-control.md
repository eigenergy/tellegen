---
'@tellegen/engine': patch
---

AC OPF requests take `opf_start` (case, flat, power flow, DC OPF, or an earlier solution), `soft_limits` (violations at a cost, listed in `limit_violations` with their `violation_cost`) and `solver` (time and iteration limits, tolerances). The generated request and response types carry the new fields.
