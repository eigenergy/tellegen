---
'@tellegen/engine': patch
'@tellegen/svelte': patch
---

AC OPF takes its remaining settings. Requests carry `limits` (all, rated, chosen or no lines; angle limits on or off, as for the DC OPF), `objective` (generation cost, losses or feasibility) and more `solver` settings: `accuracy` (standard or tight), `recovery`, `threads`, `print_level` for a solver log returned in `solver_log`, and raw POUNCE options from an allowlist, echoed in `pounce_options`. `acOpfRequest` maps the new catalogue settings and asks for the solver log. The app's Settings offer the objective, the line limits, accuracy shown as power mismatch in MW and Mvar, and "Keep trying if the first solve fails"; the solve card shows the solver log under Details.
