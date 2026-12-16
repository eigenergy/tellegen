---
'@tellegen/svelte': patch
---

`TellegenShell` accepts a `start` snippet for an empty workspace. The snippet receives the file and folder pickers and lets the host defer loading default cases until the user chooses one. `Controller.openExample` opens one hosted case while preserving local work. Existing shells keep their usual startup behavior.
