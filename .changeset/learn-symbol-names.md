---
"@tellegen/svelte": patch
---

A Learn more symbol button's name now starts with the symbol as it shows on screen, then its meaning and unit, as in "Ec: Yearly electricity demand of country c, TWh". Speech input can name the button by what it shows, which axe's label-content-name-mismatch rule checks (WCAG 2.5.3, Label in Name). The text is read from the typeset symbol's HTML, so subscripts, primes and accents match the button, and the name is in the markup of a note rendered ahead of time.
