---
'@tellegen/svelte': patch
_:
  pr: 702
  commit: 4fa4f2048c10f61e70290b2bfd52a94016b0bbac
---

Use File, Edit, View, Calculation and Help for desktop commands. On compact screens, use Menu and the Network sheet. A selection inspector follows a bus or circuit on the map and keeps its edits beside the equipment. The saved drawing displays its own calculation and demand. A dash marks a network total that needs missing branch measurements.

Custom shells can import `MenuBar`, `MenuSpec`, `MenuEntry` and `SelectionInspector` from the main package or `@tellegen/svelte/components`. Register a command with `menu: 'file'` or `menu: 'help'` to add a row. Use `caseFiles={false}` on the viewer or provider to omit built-in file actions and file drop while retaining the controller API.
