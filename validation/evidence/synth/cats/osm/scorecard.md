# CATS scorecard: california (osm)

Pass rule: every critical check, and at least 80% of the scored metrics, in every run; a metric the mapped data itself misses (the Map column, measured on the Overpass document inside the region with no engine involved) is map-limited and not scored.

| Run | Verdict | Passed | Score | Critical failures |
| --- | --- | --- | --- | --- |
| seed 2026 | pass | 40/46 (87%) | 29.45 | none |

| Metric | CATS | Map | seed 2026 | Tolerance |
| --- | --- | --- | --- | --- |
| Peak load (MW) | 44,009 | – | 48,042 ✓ | ±15% |
| Nameplate excl. condensers and imports (MW) | 67,972 | 102,386 map-limited | 118,827 (not scored) | ±20% |
| Buses after series reduction | 8,347 | – | 3,344 ✗ | ×0.75–1.33 |
| Sites (buses within 300 m) | 4,999 | 3,953 | 2,846 ✗ | ×0.75–1.33 |
| Bus share at 66 kV | 0.651 | 0.451 map-limited | 0.424 (not scored) | ±0.06 |
| Bus share at 115 kV | 0.225 | 0.298 map-limited | 0.295 (not scored) | ±0.06 |
| Bus share at 230 kV | 0.113 | 0.224 map-limited | 0.249 (not scored) | ±0.06 |
| Bus share at 500 kV | 0.011 | 0.027 | 0.032 ✓ | ±0.06 |
| Circuit-km at 66 kV | 20,391 | 11,534 map-limited | 13,826 (not scored) | ×0.8–1.25 |
| Circuit-km at 115 kV | 12,991 | 14,315 | 15,707 ✓ | ×0.8–1.25 |
| Circuit-km at 230 kV | 13,352 | 21,985 map-limited | 23,356 (not scored) | ×0.8–1.25 |
| Circuit-km at 500 kV | 7,462 | 7,876 | 6,154 ✓ | ×0.8–1.25 |
| Transformers per site | 0.132 | – | 0.424 ✗ | ×0.67–1.5 |
| Generators excl. condensers | 2,123 | – | 1,273 ✓ | ×0.5–2.0 |
| Fuel capacity mix, total variation distance | – | 0.183 map-limited | 0.178 (not scored) | ≤ 0.15 |
| Mean degree (reduced) | 2.403 | – | 2.778 ✗ | ±12% |
| Degree distribution, L1 distance | – | – | 0.719 ✗ | ≤ 0.2 |
| Lines per site, lv band | 1.177 | – | 1.174 ✓ | ±15% |
| Lines per site, mv band | 1.110 | – | 1.030 ✓ | ±15% |
| Lines per site, hv band | 1.172 | – | 1.077 ✓ | ±15% |
| Line length / MST, lv band | 1.435 | – | 1.155 ✓ | ±20% |
| Line length / MST, mv band | 1.510 | – | 1.250 ✓ | ±20% |
| Line length / MST, hv band | 2.619 | – | 2.120 ✓ | ±20% |
| Lines on the Delaunay triangulation, lv band | 0.874 | – | 0.872 ✓ | ±0.1 |
| Lines on the Delaunay triangulation, mv band | 0.830 | – | 0.817 ✓ | ±0.1 |
| Lines on the Delaunay triangulation, hv band | 0.710 | – | 0.727 ✓ | ±0.1 |
| Mean clustering coefficient | 0.033 | – | 0.077 ✓ | ±0.05 |
| Mean hop distance | 25.6 | – | 19.5 ✓ | ×0.67–1.5 |
| x per km inside CATS p10-p90 at 66 kV | – | – | 0.792 ✓ | ≥ 0.7 |
| X/R inside CATS p10-p90 at 66 kV | – | – | 1.000 ✓ | ≥ 0.7 |
| Rating inside CATS p10-p90 at 66 kV | – | – | 1.000 ✓ | ≥ 0.7 |
| x per km inside CATS p10-p90 at 115 kV | – | – | 0.881 ✓ | ≥ 0.7 |
| X/R inside CATS p10-p90 at 115 kV | – | – | 1.000 ✓ | ≥ 0.7 |
| Rating inside CATS p10-p90 at 115 kV | – | – | 0.993 ✓ | ≥ 0.7 |
| x per km inside CATS p10-p90 at 230 kV | – | – | 0.929 ✓ | ≥ 0.7 |
| X/R inside CATS p10-p90 at 230 kV | – | – | 0.999 ✓ | ≥ 0.7 |
| Rating inside CATS p10-p90 at 230 kV | – | – | 0.992 ✓ | ≥ 0.7 |
| x per km inside CATS p10-p90 at 500 kV | – | – | 0.753 ✓ | ≥ 0.7 |
| X/R inside CATS p10-p90 at 500 kV | – | – | 0.981 ✓ | ≥ 0.7 |
| Rating inside CATS p10-p90 at 500 kV | – | – | 0.974 ✓ | ≥ 0.7 |
| Transformer x on own base inside CATS p10-p90 | – | – | 0.853 ✓ | ≥ 0.8 |
| DC OPF branch loading, median | 0.285 | – | 0.239 ✓ | ±0.15 |
| DC OPF branch loading, p90 | 0.711 | – | 0.623 ✓ | ±0.15 |
| DC OPF binding fraction | 0.004 | – | 0.006 ✓ | ±0.05 |
| Site distance to CATS sites, symmetric mean (km) | – | – | 2.134 ✓ | ≤ 5.0 |
| Line-km per 25 km cell, Spearman | – | 0.866 | 0.841 ✗ | ≥ 0.85 |
| Load per 50 km cell, Spearman | – | – | 0.789 ✓ | ≥ 0.7 |
| Sited buses in 0.5° cells under 20,000 people, share | 0.181 | – | 0.177 ✓ | ±0.05 |
| Sited buses in the 10 most populous 0.5° cells, share | 0.350 | – | 0.367 ✓ | ±0.08 |
| Sited buses per 1,000 km², Los Angeles basin | 46.3 | – | 44.8 ✓ | ×0.5–2.0 |
| Sited buses per 1,000 km², Mojave Desert | 1.440 | – | 1.589 ✓ | ×0.5–2.0 |
| Sited buses per 1,000 km², Modoc and Lassen | 1.105 | – | 1.825 ✓ | ×0.5–2.0 |
| Sited bus density, Los Angeles basin over Modoc and Lassen | 41.9 | – | 24.6 ✓ | ×0.5–2.0 |

Map: 1,215 power=plant features inside the region tag no output and are not in its nameplate (the engine estimates them); its sites are every power=substation inside the region, an upper bound.
