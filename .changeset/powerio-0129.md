---
'@tellegen/engine': patch
---

Use PowerIO 0.12.9 to read and write cases. PowerIO IR documents now record version 0.12.9. Networks above 65,535 buses or terminals now assemble their sparse matrices in WebAssembly, where a 32-bit coordinate key used to overflow, and reading a large case keeps one copy of it fewer in memory.
