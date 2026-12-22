---
"@tellegen/engine": patch
---

AC power flow accepts `ac_options.reference_policy`: `"designate"` (the default, unchanged) or `"stated"`, which refuses a case before iterating unless every energized island states exactly one in-service reference bus. The refusal has error code `island_reference`, and `islandReferences(error)` lists each island with its reason (`none`, `several` or `out_of_service`) and buses. Results record the policy in `reference_policy`.
