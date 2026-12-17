---
'@tellegen/svelte': patch
---

Give the header one menu bar (File, Edit, View, Calculation, Help) in place of the File drop-down, the calculation select, the Learn more button, Docs and the single Menu, and show the selected bus or line's values and its demand or rating slider in a card on the map beside the element (`SelectionCard`), so the Network panel holds the result and no longer opens for a selection. A phone keeps its single Menu and the selection in the sheet. `MenuBar` is the menu bar on its own, `Command.menu` takes `'file'` or `'help'`, and `PanelLayout.toolbar` is true on every layout that is not compact.
