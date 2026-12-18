---
'@tellegen/svelte': patch
---

Draw each rated line on the map as a channel and its fill. The track is as wide as the rating allows and the fill is the loading, so the margin shows as the gap and an overloaded line spills past its channel. Channels open as the view closes in on a network. `LineSample` draws the same piece of line beside a number in a panel.

Selecting a bus in a DC OPF study shows the changes in generator output and branch flows per MW of added demand when a local linear estimate is available. Engineers can also enter a demand change and solve directly. Results at reduced accuracy carry a warning and provide no estimate.

Use `contingencyMarks` with `AppState.networkMarks` and `MarksKey` to show a contingency's branch flows and ratings on the map or a single-line diagram. The arrows, hover text and selected equipment all use the inspected operating point. Buses at a uniform price use a neutral color.

The promise returned by `controller.ingestFiles` can resolve while the first automatic calculation is running. Wait for the solve to settle and recheck `caseExportUnavailableReason` before exporting the case. The `solutionLabel` helper reports a solver's reduced accuracy in live and saved results.

Attaching coordinates to a hosted result updates the copied network and its embedded instance. Saving the accepted DC result or its network needs no further solve. Saved studies keep the inspected network and calculation in the header, scales and equipment details. Loading summaries distinguish measured overloads from constraints the solver reports as binding. In Dynamics, the unstable mode count includes nonoscillatory modes and oscillations below the plot’s frequency range.

Geographic single-line diagrams draw fewer subpixel segments on long routes. Hover and click keep the same circuit selected even when adjacent lines share a pixel.
