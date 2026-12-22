---
"@tellegen/engine": patch
---

AC OPF: `solver.threads` accepts 1 to 256, the threads of the linear solver where a host runs the solve natively. The result is the same at any count. Browser solves still use one thread.
