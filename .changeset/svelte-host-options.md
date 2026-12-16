---
'@tellegen/svelte': patch
---

Keep water settings optional for existing viewers. Hosts using `WebMcpPlanningHost` can still call `isApproved` directly. The adapter also accepts a planning store without a separate approval hook.
