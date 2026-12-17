---
'@tellegen/engine': patch
---

`BrowserStudy.demandResponse(deltas, rates, bus)` returns the change in each line flow and each generator output per megawatt of demand added at a bus, at the committed DC OPF solution. The signed bounds `minimumStepMw` and `maximumStepMw` delimit the open interval for an estimate. Stale inputs, ambiguous dispatch and unsupported operating points return empty lists without bounds. Repeated requests at the same point reuse the price and power derivatives.
