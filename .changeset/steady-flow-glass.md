---
'@tellegen/svelte': patch
---

Flow arrows carry on from where they are when a new solve changes their speed,
instead of jumping. Translucent popups now work in every browser with
backdrop-filter, not only those that report a reduced-transparency preference,
and are a little more opaque so text over dark or bright map areas stays
readable. Map and diagram labels, including those in hosts that import
`labelFont`, switch to the narrow face as soon as it loads. The no-demand
legend swatch keeps its translucency.
