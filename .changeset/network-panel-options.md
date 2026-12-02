---
'@tellegen/svelte': patch
---

`TellegenShell` takes `networkPanel: { open, followSelection }`, and `ControlPanel` takes `initiallyOpen` and `followSelection`, so a page can start the Network panel closed and keep it from opening when a bus or branch is selected. Both default to the current behaviour. The slider helpers `thumbAlignedPos` and `sliderKeyValue` are exported for a host's own sliders.
