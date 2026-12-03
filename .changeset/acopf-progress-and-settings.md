---
'@tellegen/engine': patch
'@tellegen/svelte': patch
---

AC OPF in the browser reports its progress, stops on request and takes settings. `solveAcOpfModuleControlled` streams progress events and checkpoints from the worker and returns a solution or a solve its limits stopped; the app shows the phase, iteration, infeasibility and a live chart with a Stop button, keeps the last checkpoint of a stopped solve without drawing it as a result, offers the starting point and soft limits in Settings, and lists the limits a soft-limit solve violated. The browser sets no iteration limit.
