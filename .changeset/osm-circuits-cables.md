---
"@tellegen/engine": patch
---

Synthetic grids, OpenStreetMap mode: a line's circuit count comes from its `circuits` tag, else its voltage list, else its circuit relations (`power=circuit` or `route=power`), else `cables / 3`. Railway lines at 16.7 Hz, busbars and bays are left out. Cables get underground and submarine cable parameters. The report counts what each rule did. Bus `confidence` is a fixed value by placement kind. Grids generated from OpenStreetMap can change.
