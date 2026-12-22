---
"@tellegen/engine": patch
---

AC power flow accepts `ac_options.reference_policy`: `"designate"` (the default, unchanged) or `"stated"`, which holds every stated reference bus at its stated voltage and angle, several per island if the case states them, and refuses a case before iterating when an energized island states no in-service reference, an energized island is made only of reference buses, or a network's reference bus hosts no online generator (a typed instance's reference needs none). The refusal has error code `island_reference`, and `islandReferences(error)` lists each island with its reason (`none`, `all_reference` or `out_of_service`) and buses. A Study refusal carries the same `island_references`. Every balanced solve, DC and AC, now reports a reference bus it set aside for hosting no online generator as `island_reference_demoted`. AC power flow and Study results record the policy in `reference_policy`. AC load service refuses `"stated"`.
