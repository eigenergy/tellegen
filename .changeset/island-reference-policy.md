---
"@tellegen/engine": patch
---

AC power flow accepts `ac_options.reference_policy`: `"designate"` (the default, unchanged) or `"stated"`, which holds every stated reference bus at its stated voltage and angle, several per island if the case states them, and refuses a case before iterating when an energized island states no in-service reference, an energized island is made only of reference buses, or a reference bus hosts no online generator. The refusal has error code `island_reference`, and `islandReferences(error)` lists each island with its reason (`none`, `all_reference` or `out_of_service`) and buses. Under the default policy a reference bus with no online generator, solved as a PQ bus, is now reported as `island_reference_demoted`. Results record the policy in `reference_policy`.
