---
"@tellegen/engine": patch
"@tellegen/svelte": patch
"@tellegen/webmcp": patch
---

Water: `floor_at_demand_only` keeps a pressure floor only where a junction draws water. The schedule panel and tool now use it, so pump suctions and mains on high ground no longer rule out a schedule.
