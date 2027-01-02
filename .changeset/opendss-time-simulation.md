---
"@tellegen/engine": patch
---

Add `createMcSimulation` in the new `@tellegen/engine/simulation` entry. It runs an OpenDSS daily, yearly, duty-cycle or time simulation with scheduled loads in its own worker, reports progress, can be stopped and continued or cancelled, records chosen voltages, currents and powers at every step, and totals energy, feeder losses and voltage extremes.
