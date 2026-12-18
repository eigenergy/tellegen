# Austin, Texas synthetic trunk water network: check report

**Synthetic trunk network, not Austin Water's model.** This report records a historical run.
Regenerate the three-solver comparison from the archived results with `python3 scripts/datasets/water-check-validation.py texas`.

Script sha256 `2036a97fccd2a2c2`, network sha256 `0cfbbbf5508003f3`.

## Size

| Sources | Tanks | Junctions | Delivery points | Pipes | Throttles | Pumps | Main length |
|---|---|---|---|---|---|---|---|
| 3 | 19 | 41 | 19 | 53 | 2 | 20 | 261 km |

Main length counts each parallel pipe, and leaves out fill lines and throttles. Austin Water has about 4,300 miles of mains, 35 major storage facilities and 29 major pump stations (pos2026); the model keeps the trunk only.

## Totals against published figures

| Demand | Published MGD | Model MGD | Difference | Tolerance | Check | Source |
|---|---|---|---|---|---|---|
| Maximum day pumpage, FY2023 | 232 | 232.0 | -0.00 % | ±0.5 % | pass | [pos2026, pumpage](https://services.austintexas.gov/edims/document.cfm?id=468742) |

| Plant | Rated MGD | Design output MGD | Share | Source |
|---|---|---|---|---|
| Davis WTP | 118 | 81.7 | 69 % | [wcp2024, plant_table](https://services.austintexas.gov/edims/document.cfm?id=439631) |
| Ullrich WTP | 167 | 115.7 | 69 % | [wcp2024, plant_table](https://services.austintexas.gov/edims/document.cfm?id=439631) |
| Handcox WTP | 50 | 34.6 | 69 % | [wcp2024, plant_table](https://services.austintexas.gov/edims/document.cfm?id=439631) |
| All three | 335 | 232.0 | 69 % | [pos2026, system](https://services.austintexas.gov/edims/document.cfm?id=468742) |

Each plant runs at the same share of its rated capacity (an assumption; no public figure splits the maximum day between plants). The three rated capacities add to 335 MGD, the combined figure in pos2026.

### Pressure zones

| Zone | Grade line, ft (1994) | Storage in the model, MG | Demand, MGD | Inflow, MGD |
|---|---|---|---|---|
| Central | 720 | 38.0 | 53.5 | 136.3 |
| North | 860 | 30.0 | 42.2 | 97.0 |
| South | 860 | 20.0 | 28.2 | 46.8 |
| Northwest A | 1,015 | 48.0 | 67.6 | 89.4 |
| Southwest A | 1,015 | 9.0 | 12.7 | 18.7 |
| Northwest B | 1,130 | 13.0 | 18.3 | 21.8 |
| Southwest B | 1,140 | 3.0 | 4.2 | 4.2 |
| Northwest C | 1,230 | 2.5 | 3.5 | 3.5 |
| Southwest C | 1,240 (assumed) | 1.3 | 1.8 | 1.8 |

**Dated.** Grade lines are the reservoirs' maximum operating levels in the 1994 Long-Range Planning Guide (Table 2-7). They are dated: the system has changed since (Green WTP retired, Handcox added, Southwest C created), and no current figures are public.

### Pumps against firm capacity

| Pump | From | To | Design MGD | Firm MGD | Basis | Head, m | Main | Check |
|---|---|---|---|---|---|---|---|---|
| `P-NORTH-AUSTIN` | central | north | 27.3 | 50.0 | 2026 | 64.3 | 42 in, 14.4 km | pass |
| `P-EAST-AUSTIN` | central | north | 29.8 | 54.4 | 2026 | 68.2 | 42 in, 14.3 km | pass |
| `P-CENTER-STREET` | central | south | 17.1 | 45.2 | 2026 | 49.1 | 36 in, 9.3 km | pass |
| `P-PILOT-KNOB` | central | south | 8.6 | 22.8 | 2026 | 75.6 | 24 in, 14.2 km | pass |
| `P-SPICEWOOD` | north | nwa | 29.4 | 83.5 | 2026 | 52.9 | 42 in, 8.0 km | pass |
| `P-HOWARD-LANE` | north | nwa | 25.4 | 72.0 | 2026 | 43.6 | 42 in, 3.8 km | pass |
| `P-DAVIS-LANE` | south | swa | 18.7 | 56.9 | 2026 | 61.8 | 36 in, 7.9 km | pass |
| `P-FOREST-RIDGE` | nwa | nwb | 3.0 | 11.5 | 2026 | 55.8 | 16 in, 6.1 km | pass |
| `P-JOLLYVILLE` | nwa | nwb | 18.8 | 71.7 | 2026 | 50.8 | 36 in, 7.5 km | pass |
| `P-FOUR-POINTS` | nwb | nwc | 1.8 | 11.2 | 2026 | 31.7 | 16 in, 0.1 km | pass |
| `P-ANDERSON-MILL` | nwb | nwc | 1.7 | 10.9 | 2026 | 31.1 | 16 in, 0.1 km | pass |
| `P-LEUTHAN-SWB` | swa | swb | 1.3 | 10.0 | 2026 | 44.5 | 16 in, 6.6 km | pass |
| `P-LEUTHAN-SWC` | swa | swc | 0.6 | 3.9 | 2026 | 72.7 | 16 in, 7.0 km | pass |
| `P-SLAUGHTER-SWB` | swa | swb | 2.9 | 21.6 | 2026 | 43.9 | 16 in, 1.5 km | pass |
| `P-SLAUGHTER-SWC` | swa | swc | 1.2 | 7.8 | 2026 | 73.9 | 16 in, 5.1 km | pass |
| `P-DAVIS-MEDIUM` | clearwell | central | 41.8 | 101.0 | 1994 | 47.6 | 54 in, 5.2 km | pass |
| `P-DAVIS-HIGH` | clearwell | north | 39.9 | 73.0 | 1994 | 97.1 | 48 in, 7.6 km | pass |
| `P-ULLRICH-MEDIUM` | clearwell | central | 94.5 | 63.0 | 1994 | 15.0 | 78 in, 9.0 km | above its 1994 firm capacity |
| `P-ULLRICH-HIGH` | clearwell | south | 21.2 | 56.0 | 1994 | 63.9 | 36 in, 13.6 km | pass |
| `P-HANDCOX` | clearwell | nwa | 34.6 | not published |  | 15.0 | 84 in, 10.6 km |  |

Station firm capacities are the 2026 table (pos2026, storage_table). The plants' own pumps are not in that table; their firm capacities are from the 1994 plan (lrp1994, wtp4_facilities and table2_9) and are dated. Ullrich's medium service pumps were enlarged with the 2006 plant expansion (pos2026), so a design flow above the 1994 figure is not a failure. Handcox's pump capacity is not published; its pump carries the plant's design output.

## 24 hour simulation

| Instants | Time to solve | Solver | Largest head residual | Largest balance residual | Tank limits reached | Notes |
|---|---|---|---|---|---|---|
| 25 | 1.5 ms | Gga | 7.5e-10 m | 3.9e-13 m3/s | 0 | none |

Every instant balanced to 1e-6 (m and m3/s): pass.

| Junctions | Count | Lowest pressure | Highest pressure | Range | Check |
|---|---|---|---|---|---|
| pump outlet | 20 | 14.8 m (21 psi) | 98.8 m (141 psi) | at least 0 | pass |
| valve inlet | 2 | 19.0 m (27 psi) | 42.4 m (60 psi) | at least 0 | pass |
| delivery | 19 | 1.7 m (2 psi) | 57.5 m (82 psi) | 0 to 115 psi | pass |

Delivery points stand beside tanks, so their pressure is about the tank level, not the pressure customers see; the 35 psi peak hour minimum (ucm292) applies at customer meters, which the model does not hold. The check is that no node is below 0 psi and no delivery point above the 115 psi limit of the 1994 plan.

Velocity in the pumped mains: 0.20 to 1.51 m/s (designed for 5 ft/s, 1.52 m/s, ucm292); highest anywhere 2.17 m/s in `F-MARTIN-HILL` (fill line). Range 0 to 3 m/s: pass. The throttles, which stand for valves, run at up to 13.7 m/s; they are not held to the range.

| Plant | Rated MGD | Mean output MGD | Highest hourly rate MGD | Share of capacity | Check |
|---|---|---|---|---|---|
| Davis WTP | 118 | 81.3 | 82.9 | 70 % | pass |
| Ullrich WTP | 167 | 115.1 | 117.9 | 71 % | pass |
| Handcox WTP | 50 | 34.3 | 35.1 | 70 % | pass |

| Tank | Volume, MG | Depth | Start level | Lowest | Highest | End level | Check |
|---|---|---|---|---|---|---|---|
| T-NORTH-AUSTIN | 8.0 | 3.66 m | 1.25 m | 1.18 m | 1.57 m | 1.20 m | pass |
| T-EAST-AUSTIN | 12.0 | 17.37 m | 14.48 m | 13.96 m | 15.59 m | 14.34 m | pass |
| T-CENTER-STREET | 8.0 | 16.76 m | 14.86 m | 14.25 m | 15.83 m | 14.61 m | pass |
| T-PILOT-KNOB | 10.0 | 12.19 m | 8.91 m | 8.64 m | 9.86 m | 8.85 m | pass |
| T-HOWARD-LANE | 20.0 | 9.45 m | 7.52 m | 7.33 m | 8.36 m | 7.46 m | pass |
| T-SPICEWOOD | 10.0 | 3.96 m | 1.66 m | 1.66 m | 2.05 m | 1.72 m | pass |
| T-DAVIS-LANE-1 | 10.0 | 15.24 m | 7.62 m | 7.19 m | 8.95 m | 7.42 m | pass |
| T-DAVIS-LANE-2 | 10.0 | 16.76 m | 8.92 m | 8.46 m | 10.34 m | 8.73 m | pass |
| T-FOREST-RIDGE | 3.0 | 24.38 m | 13.92 m | 13.21 m | 15.99 m | 13.60 m | pass |
| T-JOLLYVILLE | 11.0 | 20.12 m | 10.06 m | 9.40 m | 11.89 m | 9.70 m | pass |
| T-MARTIN-HILL | 34.0 | 25.60 m | 15.14 m | 14.37 m | 17.29 m | 14.82 m | pass |
| T-LEUTHAN-LANE | 3.0 | 10.67 m | 5.18 m | 5.02 m | 6.18 m | 5.17 m | pass |
| T-SLAUGHTER-LANE | 6.0 | 10.67 m | 5.49 m | 5.33 m | 6.49 m | 5.48 m | pass |
| T-FOUR-POINTS | 7.0 | 13.11 m | 6.70 m | 6.40 m | 8.29 m | 6.65 m | pass |
| T-ANDERSON-MILL | 3.0 | 11.89 m | 5.94 m | 5.68 m | 7.42 m | 5.89 m | pass |
| T-LACROSSE | 3.0 | 10.67 m | 7.62 m | 7.46 m | 8.62 m | 7.61 m | pass |
| T-FOUR-POINTS-NWC | 1.0 | 10.67 m | 5.42 m | 5.35 m | 6.45 m | 5.50 m | pass |
| T-ANDERSON-MILL-NWC | 1.5 | 10.67 m | 5.25 m | 5.18 m | 6.29 m | 5.33 m | pass |
| T-THOMAS-SPRINGS | 1.3 | 10.67 m | 8.38 m | 8.22 m | 9.38 m | 8.38 m | pass |

A tank's depth is its zone's 1994 grade line less its 1994 bottom elevation (or 35 ft where the bottom is not published); its diameter gives the 2026 volume over that depth.

### Electricity

| Pumps, mean | Pumps, highest hour | Pumps, day | Texas7k load | Share |
|---|---|---|---|---|
| 11.3 MW | 11.4 MW | 272 MWh | 74,667 MW | 0.015 % |

Pump electricity is ρ g q Δh / η at η = 75 % for every pump, from the simulated flows and heads. The Texas7k load is the sum of its buses' loads in the case file, one snapshot of a synthetic grid for all of Texas. Treatment and raw water pumping are not modelled: no public per-plant electricity figure was found.

A pump or plant takes its electricity from the nearest Texas7k bus that carries load in the case (near Austin, the 69 kV substation buses). The case is synthetic, so the bus is a stand-in for the substation, not the real feeder; the distance is recorded.

| Bus | kV | Bus load, MW | Pumps | Mean pump load, MW | Share of the bus load | Farthest pump |
|---|---|---|---|---|---|---|
| 140071 | 69 | 34.5 | `P-ULLRICH-MEDIUM`, `P-ULLRICH-HIGH` | 1.58 | 4.6 % | 0.8 km |
| 140080 | 69 | 20.8 | `P-DAVIS-MEDIUM`, `P-DAVIS-HIGH` | 3.36 | 16.1 % | 1.6 km |
| 140081 | 69 | 18.8 | `P-CENTER-STREET` | 0.48 | 2.5 % | 1.2 km |
| 140097 | 69 | 24.3 | `P-NORTH-AUSTIN`, `P-EAST-AUSTIN` | 2.17 | 8.9 % | 1.8 km |
| 140114 | 69 | 8.8 | `P-FOUR-POINTS`, `P-HANDCOX` | 0.33 | 3.7 % | 1.3 km |
| 140140 | 69 | 25.4 | `P-SPICEWOOD` | 0.89 | 3.5 % | 0.3 km |
| 140150 | 69 | 26.7 | `P-FOREST-RIDGE` | 0.10 | 0.4 % | 2.1 km |
| 140188 | 69 | 45.8 | `P-HOWARD-LANE` | 0.63 | 1.4 % | 0.3 km |
| 140198 | 69 | 14.8 | `P-LEUTHAN-SWB`, `P-LEUTHAN-SWC` | 0.06 | 0.4 % | 2.6 km |
| 140200 | 69 | 42.7 | `P-DAVIS-LANE` | 0.66 | 1.5 % | 1.9 km |
| 140216 | 69 | 29.0 | `P-SLAUGHTER-SWB`, `P-SLAUGHTER-SWC` | 0.12 | 0.4 % | 2.1 km |
| 140219 | 69 | 6.5 | `P-PILOT-KNOB` | 0.37 | 5.7 % | 2.0 km |
| 140234 | 69 | 24.6 | `P-ANDERSON-MILL` | 0.03 | 0.1 % | 1.1 km |
| 140244 | 69 | 34.7 | `P-JOLLYVILLE` | 0.55 | 1.6 % | 1.4 km |

Hourly pump electricity, MW:

| 0 | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9 | 10 | 11 | 12 | 13 | 14 | 15 | 16 | 17 | 18 | 19 | 20 | 21 | 22 | 23 |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| 11.3 | 11.3 | 11.3 | 11.3 | 11.3 | 11.3 | 11.3 | 11.3 | 11.3 | 11.3 | 11.3 | 11.3 | 11.3 | 11.3 | 11.3 | 11.3 | 11.3 | 11.4 | 11.4 | 11.4 | 11.4 | 11.4 | 11.3 | 11.3 |

### Ground along the mains

Pressures are solved at nodes only. Sampling the elevation model every kilometre along each pumped main against its design grade, 2 samples lie above the grade: `M-DAVIS-MEDIUM` (1, up to 0 m), `M-DAVIS-HIGH` (1, up to 4 m). The mains are drawn straight from station to tank; real routes follow streets and ground the straight lines do not.

## Three solvers

The network was solved over the same 24 hours by three independent codes: tellegen-water's GGA simulation (tellegen 5703eb2d), EPANET 2.2 via WNTR 1.5.0, and WaterModels.jl 0.9.3 NC + Ipopt (status LOCALLY_SOLVED). WaterModels.jl solves the hours as one problem with the pumps on the statuses EPANET reports, and returns 24 hours; EPANET and tellegen-water give 25 instants. Differences are absolute, over every node head and every link flow. Tolerance: the largest head difference at most 0.05 m, and the largest flow difference at most 0.1 % of the largest flow in the network (4,230 L/s, so 4.2 L/s).

| Pair | Heads, largest | Heads, median | Flows, largest | Flows, median | Largest flow difference at | Check |
|---|---|---|---|---|---|---|
| EPANET and tellegen | 0.0017 m | 2.8e-05 m | 0.84 L/s | 0.0017 L/s | `F-CENTER-STREET`, hour 5 | pass |
| EPANET and WaterModels | 0.0082 m | 0.0015 m | 1.3 L/s | 0.088 L/s | `V-ULLRICH-MEDIUM`, hour 5 | pass |
| tellegen and WaterModels | 0.0076 m | 0.0015 m | 1.1 L/s | 0.086 L/s | `M-ULLRICH-MEDIUM`, hour 5 | pass |

| Solver | Time to solve |
|---|---|
| tellegen-water | 1.5 ms |
| EPANET 2.2 | 11 ms |
| WaterModels.jl | 54.5 s |

Times are wall clock on Apple M5 Pro, Darwin 25.6.0. In EPANET's run: 0 negative pressures, 0 cut-off nodes, 0 pumps off their curves (every pump between 0.957 and 1.022 of its design flow), 0 pumps stopped, 0 tanks at a limit.

Network sha256 `0cfbbbf5508003f3` (this network).

## Pump schedules

NC on POUNCE (`optimize_pump_schedule`), one period per hour, every open pump a decision between 0.7 and 1.2 of its speed, junction pressures at least 0 m, tanks ending no lower than they start, efficiency from the file (75 %). Tariffs (assumptions): flat 0.0475 per kWh, the two-level tariff's daily mean; two-level 0.03 per kWh from 22:00 to 08:00 and 0.06 otherwise. The first two rows use the default options (tolerance 1e-10); the next two repeat both tariffs with a tolerance of 1e-8, and the last the flat tariff with POUNCE's exact product alone. Times are wall clock on the machine that built the report, release build, one thread per schedule. Each schedule ran as its own process (`texas_water_check <file.inp> <schedule>`), and a schedule without an answer after 60 minutes was stopped.

| Schedule | Result | Time to solve | Pump energy, day | Cost | Iterations | Stage |
|---|---|---|---|---|---|---|
| flat | solved | 482.7 s | 263 MWh | 12,471 | 2100 | exact product |
| two-level | stopped after 60 minutes without an answer | 3600.0 s |  |  |  |  |
| flat, tolerance 1e-8 | solved | 34.4 s | 263 MWh | 12,469 | 2190 | Scholtes continuation |
| two-level, tolerance 1e-8 | solved | 22.8 s | 282 MWh | 11,593 | 2302 | Scholtes continuation |
| flat, exact product | solved | 38.6 s | 263 MWh | 12,471 | 2100 | exact product |

Over a minute: flat (483 s), two-level (3600 s, no answer). The phases POUNCE's driver went through:

flat:

| Started at | Iterations | Phase |
|---|---|---|
| 0.0 s | 2563 | POUNCE MPCC: 3672 variables, 3192 rows, 480 pairs |
| 44.6 s | 10430 | pounce: complementarity: the coupled continuation did not reach an exact answer; resuming the schedule at τ = 1e-1. |
| 228.9 s | 0 | pounce: complementarity: Scholtes continuation did not (SolveSucceeded, violation = 1.0e-8); trying the next formulation. |
| 448.2 s | 0 | pounce: complementarity: l1 penalty did not (RestorationFailed, violation = 3.6e7); trying the next formulation. |
| 448.2 s | 2160 | the Scholtes continuation failed (no MPCC stage was accepted (status MaximumIterationsExceeded, Verdict)); trying the exact product |
| 482.7 s | 0 | pounce: complementarity: exact product solved the model (SolvedToAcceptableLevel, violation = 1.4e-13, minimized objective 5.747088e0). |
| 482.7 s | 0 | pounce: complementarity: exact product did not (MaximumIterationsExceeded, violation = 1.2e-10); trying the next formulation. |

With the tolerance at 1e-8 both tariffs solve in well under a minute, so the network's size is not the cause. See the solver note in scripts/datasets/texas-water-network.md.

## What is sourced and what is assumed

Every source, quote and assumption is in `provenance.json` beside this report and in `scripts/datasets/texas-water-source.json`. Left out:

- Distribution mains and customer meters: The model stops at the trunk: about 4,300 miles of mains (pos2026) reduce to a few dozen trunk mains, and demand is placed beside the tanks.
- Storage the 2026 table lists without a zone or a position (Avery Ranch, Capital of Texas, Suntree, Pond Springs) and small stations (Guildford Cove, Lookout Lane, Lost Creek, Barclay, Barclay Road, Allen Road, Mt. Larson, Never Bend Cove, Westlake Drive): Their zones or positions are not public; each holds under 3 MG or pumps under 3,000 gpm. Pond Springs' 3 MG still counts in Northwest B's demand share.
- Reduced and boosted sub-zones (South Loop 360, Far South, South Lost Creek, the new South Reduced zone): The model keeps the nine major zones.
- Raw water intakes and treatment: Each plant is a fixed head at its clearwell; raw water pumping and treatment electricity are not modelled, as no public per-plant figure was found.
- Reclaimed water system: A separate network.
