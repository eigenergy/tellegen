---
"@tellegen/engine": patch
---

AC power flow returns active and reactive output for each online generator in `dispatch`. Set `report_q_limits: true` to see which PV buses released voltage control, the reactive limit each reached and its final voltage.

Balanced networks use an online generator as each island’s slack. Typed AC power flow instances retain their voltage and injection controls when an HVDC terminal loses supply.
