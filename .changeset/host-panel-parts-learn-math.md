---
"@tellegen/svelte": patch
---

A host can now leave parts of the kit to its own interface. `ControlPanel` and `TellegenShell`'s `networkPanel` take `calculation`, `solveCard` and `displayControls`, each on by default, to omit the calculation selector with its Learn more button, the result card and the display controls. `CalculationSettings` takes `runStatus={false}` to omit a run's progress and failure, renders nothing when it has nothing to show, and sets its bottom margin with `--tellegen-calculation-margin`. `PanelFrame` takes `fitContent` to end a floating panel with its content. `PANEL_LAYOUT_KEY` names the stored panel layout. `LearnNoteView` is exported to show a note in a host's own popover, and the new `@tellegen/svelte/learn-math` entry typesets a host's notes in Node with the kit's KaTeX options (`typesetNote`, `typesetMath`, `LEARN_KATEX_OPTIONS`, `KATEX_VERSION`).
