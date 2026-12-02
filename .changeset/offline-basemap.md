---
"@tellegen/svelte": patch
---

`TellegenMap` takes an `offlineBasemap`, shown when no basemap can be loaded or none has arrived after `basemapTimeoutMs`, and `TellegenShell` passes one through for each theme. `plainBasemap` builds one from land the host serves itself.
