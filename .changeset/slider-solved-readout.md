---
"@tellegen/svelte": patch
---

The demand and rating sliders now show the solved change in cost after every edit, with the prediction beside it only when the edit had one. An edit committed while an earlier edit was still solving, such as a second arrow key press on a large case, or a typed demand value, had no prediction, and the readout showed no change in cost at all. The controller's new `solvedChange` holds the solved change on its own; `gradientScore` still pairs it with the prediction.
