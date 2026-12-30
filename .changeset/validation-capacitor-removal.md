---
"@tellegen/engine": patch
---

Synthetic grids: when the validation AC power flow converges with a bus above the emergency band, the generator removes the capacitor banks at every bus above the planning band and solves again, at most four times, with the warning `capacitors_removed_at_validation`. Grids that converge inside the emergency band do not change. This is a repair at validation: a pocket of oversized banks can still form in the plan, and it is undone only when the AC check runs high. The United States on a 1:110m outline at seed 2026 now converges at 0.957–1.047 pu, where six buses stood above 1.1 pu.
