---
'@tellegen/svelte': patch
---

Draw each rated line on the map as a channel and its fill. The track is as wide as the rating allows and the fill is the loading, so the margin shows as the gap and an overloaded line spills past its channel. Channels open as the view closes in on a network. `LineSample` draws the same piece of line beside a number in a panel.

Draw the response to a demand change on the network. Selecting a bus under DC OPF tints the lines that take each added megawatt and rings the buses whose generation changes to supply it, and the panel lists those buses. `NetworkMarks`, `AppState.networkMarks`, `outageMarks` and `MarksKey` let any panel draw a result with the same marks. Buses at one uniform price draw in a neutral color.
