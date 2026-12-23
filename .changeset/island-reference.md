---
"@tellegen/engine": patch
---

The AC power flow now refuses an energized island with no in-service reference bus, or with only reference buses, with error code `island_reference`. It no longer moves the reference to another bus. When one island states several reference buses, each holds its stated voltage and angle.
