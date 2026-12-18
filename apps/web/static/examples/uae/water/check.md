# UAE synthetic trunk water network: check report

**Synthetic trunk network, not the operators' model.** This report records a historical run.
Regenerate the three-solver comparison from the archived results with `python3 scripts/datasets/water-check-validation.py uae`.

Script sha256 `4e6d288682e98764`, network sha256 `3a942ab000c480b9`.

## Size

| Sources | Reserve | Tanks | Junctions | Delivery points | Pipes | Pumps | Route length | Pipe length |
|---|---|---|---|---|---|---|---|---|
| 10 | 1 | 21 | 68 | 16 | 95 | 39 | 1,570 km | 2,122 km |

Pipe length counts each parallel pipe. TRANSCO alone has 3,529 km of transmission mains from 150 to 1,600 mm (DoE 2023); the model keeps tens of trunk mains.

## Totals against published figures

| Demand, peak day | Published m3/day | Model m3/day | Difference | Tolerance | Check | Source |
|---|---|---|---|---|---|---|
| Abu Dhabi region | 2,150,000 | 2,150,000 | +0.00 % | ±0.5 % | pass | [ewec-2025](https://ewec.ae/uploads/mediakit/0.20050600%201790682381/Statistical%20Report%202025.pdf) |
| Al Ain region | 880,000 | 880,000 | +0.00 % | ±0.5 % | pass | [ewec-2025](https://ewec.ae/uploads/mediakit/0.20050600%201790682381/Statistical%20Report%202025.pdf) |
| Al Dhafra region | 420,000 | 420,000 | +0.00 % | ±0.5 % | pass | [ewec-2025](https://ewec.ae/uploads/mediakit/0.20050600%201790682381/Statistical%20Report%202025.pdf) |
| EWEC supply to Etihad Water and Electricity | 140,000 | 140,000 | +0.00 % | ±0.5 % | pass | [ewec-2025](https://ewec.ae/uploads/mediakit/0.20050600%201790682381/Statistical%20Report%202025.pdf) |
| EWEC supply to SEWA (Sharjah) | 90,000 | 90,000 | +0.00 % | ±0.5 % | pass | [ewec-2025](https://ewec.ae/uploads/mediakit/0.20050600%201790682381/Statistical%20Report%202025.pdf) |
| Dubai (DEWA) | 2,213,946 | 2,213,946 | +0.00 % | ±0.5 % | pass | [dewa-2025](https://mediaoffice.ae/en/news/2026/february/10-02/dubai-electricity-and-water-authority-pjsc-announces-record-annual-revenue) |

| Production capacity | Published m3/day | Model m3/day | Difference | Tolerance | Check | Source |
|---|---|---|---|---|---|---|
| EWEC plants in service in summer 2026 | 4,869,000 | 4,920,000 | +1.0 % | ±2 % | pass | [ewec-2025](https://ewec.ae/uploads/mediakit/0.20050600%201790682381/Statistical%20Report%202025.pdf) |
| DEWA desalination capacity | 2,250,315 | 2,250,315 | +0.0 % | ±1 % | pass | [dewa-2024-integrated](https://feeds.dfm.ae/documents/2025/Mar/11/234e2cf3-a69a-47f0-820e-8a710606a59c/DEWA%20Integrated%20Repo.pdf) |

| Main | Published km | Model km | Drawn straight km | Check | Source |
|---|---|---|---|---|---|
| Shuweihat to Mirfa to Mussafah | 250 | 250.0 | 199.3 | scaled to the published length | [abb-shuweihat](https://new.abb.com/water/references/shuweihat-water-transmission-scheme-phase-2-abu-dhabi) |
| Fujairah F2 to Al Hayer | 131 | 131.0 | 108.8 | scaled to the assumed length | assumed: no primary public source |
| Fujairah to Al Ain (with the Dhaid link) | 201 | 163.3 | 142.0 | -18.8 % (compared, not scaled) | [wwd-2001-fujairah](https://www.wwdmag.com/technip-and-al-jaber-energy-services-awarded-fujairah-water-pipeline-united-arab-emirates) |

## 24 hour simulation

| Instants | Time to solve | Solver | Largest head residual | Largest balance residual | Tank limits reached | Notes |
|---|---|---|---|---|---|---|
| 25 | 2.0 ms | Gga | 3.9e-13 m | 1.7e-12 m3/s | 0 | none |

Every instant balanced to 1e-6 (m and m3/s): pass.

| Junctions | Count | Lowest pressure | Highest pressure | Range | Check |
|---|---|---|---|---|---|
| pump outlet | 39 | 23.0 m | 146.3 m | 0 to 160 m | pass |
| station inlet | 13 | 4.9 m | 5.4 m | 0 to 160 m | pass |
| delivery | 16 | 2.3 m | 3.3 m | 0 to 160 m | pass |

Velocity in open mains: 0.39 to 2.11 m/s; highest anywhere 2.11 m/s in `M-QIDFA-MASAFI-1-A`. Range 0 to 3 m/s: pass.

| Plant | Capacity m3/day | Mean output m3/day | Highest hourly rate m3/day | Share of capacity | Check |
|---|---|---|---|---|---|
| shuweihat-s2 | 460,000 | 344,046 | 345,810 | 75 % | pass |
| mirfa | 240,000 | 179,998 | 180,002 | 75 % | pass |
| mirfa-2 | 550,000 | 411,996 | 412,006 | 75 % | pass |
| umm-al-nar | 430,000 | 321,486 | 322,282 | 75 % | pass |
| taweelah-a1 | 390,000 | 291,987 | 292,003 | 75 % | pass |
| taweelah-b | 740,000 | 553,989 | 554,007 | 75 % | pass |
| taweelah-ro | 910,000 | 676,979 | 677,012 | 74 % | pass |
| fujairah-f1 | 600,000 | 448,991 | 449,005 | 75 % | pass |
| fujairah-f2 | 600,000 | 448,988 | 449,000 | 75 % | pass |
| jebel-ali | 2,250,315 | 2,211,507 | 2,214,715 | 98 % | pass |

| Tank | Volume m3 | Start level | Lowest | Highest | End level | Check |
|---|---|---|---|---|---|---|
| T-MIRFA | 589,597 | 3.00 m | 3.00 m | 3.00 m | 3.00 m | pass |
| T-DHANNAH | 121,650 | 3.00 m | 2.88 m | 3.46 m | 2.96 m | pass |
| T-SILA | 48,660 | 3.00 m | 2.92 m | 3.47 m | 3.00 m | pass |
| T-MADINAT-ZAYED | 170,310 | 3.00 m | 2.92 m | 3.47 m | 2.99 m | pass |
| T-MUSSAFAH | 680,429 | 3.00 m | 2.96 m | 3.25 m | 3.00 m | pass |
| T-WATHBA | 283,850 | 3.00 m | 2.92 m | 3.47 m | 2.99 m | pass |
| T-AL-AIN-SW | 45,461 | 3.00 m | 3.00 m | 3.04 m | 3.03 m | pass |
| T-UM-GHAFA | 227,305 | 3.00 m | 2.92 m | 3.50 m | 3.00 m | pass |
| T-TAWEELAH | 1,235,153 | 3.00 m | 3.00 m | 3.00 m | 3.00 m | pass |
| T-RAHBA | 1,235,153 | 3.00 m | 2.99 m | 3.11 m | 3.01 m | pass |
| T-ABU-DHABI-ISLAND | 811,000 | 3.00 m | 2.91 m | 3.47 m | 2.99 m | pass |
| T-QIDFA | 728,278 | 3.00 m | 3.00 m | 3.00 m | 3.00 m | pass |
| T-FUJAIRAH | 113,540 | 3.00 m | 2.91 m | 3.47 m | 2.99 m | pass |
| T-MASAFI | 75,800 | 3.00 m | 3.00 m | 3.00 m | 3.00 m | pass |
| T-DHAID | 364,139 | 3.00 m | 2.99 m | 3.09 m | 3.00 m | pass |
| T-AL-HAYER | 250,599 | 3.00 m | 2.98 m | 3.15 m | 3.00 m | pass |
| T-AL-AIN | 389,280 | 3.00 m | 2.92 m | 3.47 m | 3.00 m | pass |
| T-JEBEL-ALI | 1,795,510 | 3.00 m | 2.99 m | 3.07 m | 3.00 m | pass |
| T-NAJMA | 539,315 | 3.00 m | 2.91 m | 3.47 m | 2.99 m | pass |
| T-DOWNTOWN | 539,315 | 3.00 m | 2.91 m | 3.47 m | 2.99 m | pass |
| T-DUBAI-EAST | 449,250 | 3.00 m | 2.91 m | 3.47 m | 2.99 m | pass |

### Electricity

| Pumps, mean | Pumps, highest hour | Pumps, day | Share of the power case's day | Desalination, day | Share |
|---|---|---|---|---|---|
| 152 MW | 152 MW | 3,649 MWh | 0.58 % | 19,374 MWh | 3.1 % |

Pump electricity is ρ g q Δh / η at η = 75 % for every pump, from the simulated flows and heads. Desalination electricity is each plant's electricity per m3 in the power case's plants.json times its mean output. The power case's day is 632,576 MWh (its peak of 28,658 MW on its hourly shape). No published figure for the electricity of UAE water transmission was found (the DoE 2023 technical report gives none), so the pump figures are not compared with one.

Hourly pump electricity, MW:

| 0 | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9 | 10 | 11 | 12 | 13 | 14 | 15 | 16 | 17 | 18 | 19 | 20 | 21 | 22 | 23 |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| 152 | 152 | 152 | 152 | 152 | 152 | 152 | 152 | 152 | 152 | 152 | 152 | 152 | 152 | 152 | 152 | 152 | 152 | 152 | 152 | 152 | 152 | 152 | 152 |

### Ground along the mains

Pressures are solved at nodes only. Sampling the DEM every 2 km along the drawn routes against each leg's design grade, 37 samples lie above the grade: `M-SHUWEIHAT-DHANNAH` (3, up to 51 m), `M-SHUWEIHAT-MIRFA` (5, up to 34 m), `M-MIRFA-MUSSAFAH` (1, up to 2 m), `M-RAHBA-WATHBA` (1, up to 6 m), `M-QIDFA-MASAFI` (11, up to 435 m), `M-MASAFI-DHAID` (2, up to 111 m), `M-DHAID-AL-AIN` (5, up to 19 m), `M-MASAFI-AL-HAYER` (4, up to 122 m), `M-AL-HAYER-AL-AIN` (2, up to 10 m), `M-AL-HAYER-WATHBA` (2, up to 3 m), `M-JEBEL-ALI-DUBAI-EAST` (1, up to 2 m). The drawn routes are straight lines between waypoints; the real routes, and the station positions on the Masafi pass, follow ground the straight lines do not.

## Pump schedules

NC on POUNCE (`optimize_pump_schedule`), one period per hour, every open pump a decision between 0.7 and 1.2 of its speed, junction pressures at least 0 m, tanks ending no lower than they start, efficiency from the file (75 %). Tariffs (assumptions): flat 0.0475 per kWh, the two-level tariff's daily mean; two-level 0.03 per kWh from 22:00 to 08:00 and 0.06 otherwise. The first two rows use the default options (tolerance 1e-10); the last two repeat the flat tariff with a tolerance of 1e-8, and with POUNCE's exact product alone (a measurement override through `tellegen_water::tuning`). Times are wall clock on the machine that built the report, release build, one thread.

| Schedule | Result | Time to solve | Pump energy, day | Cost | Iterations | Stage |
|---|---|---|---|---|---|---|
| flat | solved | 537.0 s | 3,551 MWh | 168,691 | 1104 | exact product |
| two-level | solved | 11.9 s | 3,732 MWh | 156,011 | 695 | Scholtes continuation |
| flat, tolerance 1e-8 | solved | 9.9 s | 3,551 MWh | 168,691 | 603 | Scholtes continuation |
| flat, exact product | solved | 17.9 s | 3,551 MWh | 168,691 | 1104 | exact product |

Over 30 seconds: flat (537 s). The phases POUNCE's driver went through:

| Started at | Iterations | Phase |
|---|---|---|
| 0.0 s | 556 | POUNCE MPCC: 6240 variables, 5304 rows, 936 pairs |
| 8.6 s | 3894 | pounce: complementarity: the coupled continuation did not reach an exact answer; resuming the schedule at τ = 1e-1. |
| 70.7 s | 0 | pounce: complementarity: Scholtes continuation converged (SolvedToAcceptableLevel) to a point that is not stationary (residual 2.8e-10); trying the next formulation. |
| 523.0 s | 0 | pounce: complementarity: l1 penalty did not (RestorationFailed, violation = 5.4e6); trying the next formulation. |
| 523.9 s | 0 | pounce: complementarity: B-stationarity (0 biactive pairs, 1 branch LP): B-stationary -- no branch descends. |
| 523.9 s | 1138 | the Scholtes continuation failed (no MPCC stage was accepted (status SolvedToAcceptableLevel, FeasibleUncertified(Continuation))); trying the exact product |
| 537.0 s | 0 | pounce: complementarity: exact product solved the model (SolvedToAcceptableLevel, violation = 5.7e-15, minimized objective 9.626899e0). |
| 537.0 s | 0 | pounce: complementarity: exact product did not (MaximumIterationsExceeded, violation = 2.0e-11); trying the next formulation. |

The network is not too large for the solver: with the tolerance at 1e-8, or the exact product alone, the same flat schedule solves in seconds to the same energy. See the solver note in scripts/datasets/uae-water-network.md.

## Three solvers

The network was solved over the same 24 hours by three independent codes: tellegen-water's GGA simulation (tellegen 5703eb2d), EPANET 2.2 via WNTR 1.5.0, and WaterModels.jl 0.9.3 NC + Ipopt (status LOCALLY_SOLVED). WaterModels.jl solves the hours as one problem with the pumps on the statuses EPANET reports, and returns 24 hours; EPANET and tellegen-water give 25 instants. Differences are absolute, over every node head and every link flow. Tolerance: the largest head difference at most 0.05 m, and the largest flow difference at most 0.1 % of the largest flow in the network (25,633 L/s, so 25.6 L/s).

WaterModels.jl ignores minor losses, which 30 mains of this network have, and on the network as it is it stopped at its iteration limit (ITERATION_LIMIT, after 202 s). The three-way comparison therefore runs on a copy in which each minor loss is folded into a lower Hazen-Williams C that gives the same head loss at EPANET's flow at 0:00. EPANET and tellegen-water are also compared on the network as it is (last row).

| Pair | Heads, largest | Heads, median | Flows, largest | Flows, median | Largest flow difference at | Check |
|---|---|---|---|---|---|---|
| EPANET and tellegen | 0.00039 m | 2.7e-05 m | 0.065 L/s | 0.0086 L/s | `P-TAWEELAH-RAHBA`, hour 19 | pass |
| EPANET and WaterModels | 0.038 m | 0.0025 m | 7 L/s | 0.79 L/s | `P-TAWEELAH-RAHBA`, hour 19 | pass |
| tellegen and WaterModels | 0.038 m | 0.0024 m | 7 L/s | 0.78 L/s | `P-TAWEELAH-RAHBA`, hour 20 | pass |
| EPANET and tellegen, network as it is | 0.023 m | 0.00036 m | 2.7 L/s | 0.067 L/s | `P-TAWEELAH-RO`, hour 0 | pass |

On the network as it is, the flow difference between EPANET and tellegen-water comes from the minor loss constant: EPANET's assumes g = 32.2 ft/s2, 0.08 % below tellegen-water's; with the losses folded into C the two agree to the table's first row.

| Solver | Time to solve |
|---|---|
| tellegen-water | 1.9 ms |
| EPANET 2.2 | 12 ms |
| WaterModels.jl | 55.4 s |

Times are wall clock on Apple M5 Pro, Darwin 25.6.0. In EPANET's run of the folded copy: 0 negative pressures, 0 cut-off nodes, 0 pumps off their curves (every pump between 0.981 and 1.005 of its design flow), 0 pumps stopped, 0 tanks at a limit.

Network sha256 `3a942ab000c480b9` (this network).

## What is sourced and what is assumed

Every source, quote and assumption is in `provenance.json` beside this report and in `scripts/datasets/uae-water-source.json`. Left out:

- SEWA's own plants (Layyah, Hamriyah) and Sharjah's demand beyond EWEC's supply: They are not in the power case's plant list, so their electricity is not modelled; only EWEC's supply to SEWA is in the network.
- Etihad Water and Electricity's own plants and network (Naqa'a and its transmission network) and the northern emirates' demand beyond EWEC's supply: Not in the power case's plant list; only EWEC's supply to Etihad WE is in the network.
- The feed from Shuweihat to the Liwa reserve: 7 million imperial gallons a day while the reserve was filled (wam-2018-liwa); the reserve is full, so only its recovery main is modelled, closed.
- Distribution networks: The model stops at the transmission tanks; TRANSCO alone has 3,529 km of mains (doe-2023), which the model reduces to tens of mains.
- The other two DEWA and TRANSCO interconnections, and the DEWA and Etihad WE link at Masfout: Their locations and sizes are not public.
