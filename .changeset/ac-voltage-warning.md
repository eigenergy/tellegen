---
"@tellegen/engine": patch
---

Synthetic grids: when the validation AC power flow converges with buses outside the emergency band, the report adds the warning `ac_pf_voltage_out_of_band`. Its message gives the count and the worst bus with its voltage, and says the grid is not operable as built.
