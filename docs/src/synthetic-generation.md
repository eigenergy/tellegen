# Synthetic grids

<a id="synthetic-grid-generation"></a>

Choose **Generate** in [Tellegen](https://tellegen.dev/) to preview a
60-bus grid in southern Michigan. The default seed **42** includes a
precomputed DC OPF result. **Open grid** shows the network and lets you
[compare two demand sites](first-study.md) while the browser prepares
the engine for edits.

Record the seed and region to repeat a comparison. To generate another
network locally, enter a seed and press **Regenerate**. Keeping the
current seed in that field advances to the next one. **Fit grid**
returns to the region. **Export .pio.json** writes a PowerIO network
module. When you reopen that file the default is AC power flow.
Choose DC OPF for a comparison with the original dispatch.

For a radial distribution network, use the [feeder generator](distribution-generation.md).
To generate a transmission network in your application, see the
[engine API](engine-api.md#synthetic-grid-generation).

## Generation model

`tellegen-synth` generates a geo-referenced transmission grid for a region
drawn on a map, validates it with the engine's DC optimal power flow and AC
power flow, and reports every verdict as the engine returned it. The result
is a PowerIO `BalancedNetwork` module whose buses carry locations and whose
branches carry routes, plus a `GenerationReport`. The crate is part of the
one wasm module (feature `synth`), so the whole pipeline runs in the
browser. The CLI runs the same code natively.

The grids are synthetic. Topology, impedances, ratings, loads and generation
are modelled from the region's geography and population with the cited
tables below, so a generated grid resembles a transmission system without
describing any real one. OpenStreetMap mode uses geographic features for substations, lines
and plants. Electrical parameters and loads remain synthetic.

A region is GeoJSON `Polygon` or `MultiPolygon` geometry in longitude and
latitude, or a bounding box. A region that crosses ±180 must arrive split at
the seam, as RFC 7946 asks, or as a bounding box whose east edge is above
180; a ring edge that jumps more than 180° of longitude is refused, except
along a pole. Request values are bounded well outside any real system:
voltage levels 1–1500 kV, `demand.mw` up to 10⁷, `demand.per_capita_kw` up
to 100 and `demand.peak_factor` from 1 to 10.

Generated longitudes lie in [-180, 180], and a branch route that crosses the
seam is not split; [Routes across the antimeridian](local-case-files.md#antimeridian-routes)
says how to draw one.

Each generated bus, branch, load, generator, shunt and HVDC row keeps its
annotations (kind, place, population weight, tier, island, source, corridor
and circuit) under `extras.tellegen_synth`, and the module is named
`tellegen_synth_` followed by the first 16 hex digits of the request hash.

## Stages

A session runs one bounded stage per call. The calibration stage runs once
per iteration.

| Stage | Work |
| --- | --- |
| `context` | parse and measure the region (spherical area, landmasses, island groups, keeping the most populous group when far islands are cut); resolve peak demand from the national demand table, the voltage ladder, the bus count and the fuel mix |
| `site_buses` | anchor buses on the most populous places, fill the rest with blue noise; allocate demand-weighted loads, holding every bus at or below the top level's load cap |
| `topology` | per island, a minimum spanning tree, a tree over the highest-voltage buses, a Gabriel mesh up to the branch factor, and high-voltage loops, all from one Delaunay triangulation |
| `electrify` | site generation; design every corridor; run the corridor plan and the reactive plan; build the PowerIO network |
| `dc_opf` | the engine's DC OPF per island |
| `calibrate` | one recorded calibration step per call |
| `ac_pf` | the engine's AC power flow per island at the DC OPF dispatch; the warning `ac_pf_voltage_out_of_band` names the worst bus when it converges with buses outside the emergency band |
| `finalize` | wrap the network in a module with its producer and history |

Every stage up to `electrify` is O(n log n). The library reads no clock, no
filesystem and no platform randomness. Each stage draws from its own ChaCha8
stream seeded from the request seed, so the same request and places table
give the same module, byte for byte, on the same build and platform. Native
and wasm runs agree in structure in the cases tested, but floating-point
values differ in the last bits because the platform math libraries round
`ln`, `exp`, `sin` and `cos` differently; compare them with a tolerance, not
by module hash.

## Demand and bus count

- **National demand.** By default each country's peak is its annual
  demand from Ember's Yearly Electricity Data (via Our World in Data's
  energy dataset, CC BY 4.0) as an average load, times a peak factor of
  1.3. The table is `crates/tellegen-synth/data/national_demand.json`,
  derived by `scripts/derive-national-demand.py` from
  `owid-energy-data.csv`; 196 of 212 countries report 2024. A place whose
  country has no entry draws the world average per person and raises
  `demand_fallback`. `demand.per_capita_kw` sets one average per person for
  every place instead, and a `total_mw` demand states the total.
- **Listed and unlisted demand.** The places table lists a country's
  cities, not all of its people: from 5% of Ethiopia's population to 72% of
  Japan's. So a country's peak splits in two:
  - The share its listed places explain (their population over the national
    population, `listed_share`) follows those places, by population.
  - The unlisted rest is spread over the country's area. A region takes it
    in proportion to the country area it covers (`area_share`; each part of
    the region counts to the country of its nearest place), but never beyond
    its share of the country's listed population, since a drawn box may be
    sea or desert; covering 95% of the area takes all of it.

  A region covering a whole country reproduces its national peak. A box
  holding a country's few listed places takes only the part of the
  country it covers. Leaving far islands out removes their places, and
  with them their share by population, not by area. Country areas come from
  Natural Earth's 1:50m admin-0 polygons, measured with the generator's own
  spherical area (`data/country_areas.json`, derived by
  `scripts/derive-country-areas.py`). The report lists the countries behind
  the demand with these shares (`context.demand_by_country`), and both
  tables' hashes (`provenance.demand_table`).
- **Peak factor.** Annual load factors run from 0.58 to 0.77 in the
  systems surveyed (OCCTO, ENTSO-E, PJM, ERCOT, NEA, India's Ministry of
  Power), a peak factor of 1.3 to 1.72. Ember's demand counts losses and
  self-supplied use that operators' peak series leave out, so the factor
  applied to it is the low end, 1.3. It is a modelling choice within that
  range.
- **Places at the coast.** Generalised country outlines leave out harbours
  and estuaries: at 1:50m, New York lies 1.9 km outside the United States
  and Lisbon 1.6 km outside Portugal. A place up to 15 km outside the region
  joins it, moved onto its edge, when the region holds at least half of
  that country's place population counting such places
  (`context.places_snapped`). A drawn box around one city never snaps the
  cities beyond its edges.
- **Bus count.** Without `target_bus_count`, a transmission-only grid's
  count follows the region's area and `density` and is then moved into the
  range that keeps peak load per bus between 30 and 150 MW. Those are the
  scales of transmission models down to 110–220 kV (PEGASE, RTE) and of
  substation-level models at 220 kV and above (PyPSA-Eur, SciGRID). It
  stops at 3,000 buses, the scale national transmission models keep. A
  hierarchical region (below) sizes its count by peak load instead: one
  sited bus per `mw_per_bus` (10 MW) at high density, and 1.5 and 2.8
  times that load per bus at medium and low density (15 and about 28 MW),
  the ratios of the transmission design's counts. Tap junctions come on
  top.
  Either count stops at `limits.max_bus_count` (12,000 by default), and
  `bus_count_capped` says by how much a cap bit.
- **Siting.** Buses stand on the most populous places first, and the rest
  fill the region by blue noise drawn from a population density surface:
  each place spreads its people over a 24 km kernel, and a point's density
  is its share of the densest cell's raised to the power 0.75, with a floor
  of 0.005 of the densest cell's on land with no place near it. These are
  the `fill_*` constants of `crates/tellegen-synth/src/tuning.rs`,
  calibrated on California
  ([CATS comparison](https://github.com/eigenergy/tellegen/tree/main/validation/evidence/synth/cats)).
- **Load cap.** No bus carries more than the load cap of the highest
  modelled level (7 GW at 500 kV, 2.9 GW at 400 kV). The excess of a metropolitan bus moves
  to the nearest buses of its island with room, and
  `buses_load_capped` and `load_spilled_mw` count it.

## Voltage levels

- **National ladders.** A request that names no `voltage_levels_kv` (the
  default) is modelled at the AC transmission levels of its region's
  dominant country by demand, from `data/voltage_ladders.json`, a table of
  national ladders with their sources: for example 380/220 kV in Germany,
  400/275 kV in Great Britain, 500/345/230 kV in the United States and
  500/275 kV in Japan. `context.voltage_basis` says `country`,
  `context.voltage_country` names the country, and `provenance.voltage_table`
  gives the table's version and hash.
- **Higher levels.** The table also lists any higher AC level a country has
  in service: 765 kV in the United States, India, Brazil and South Africa,
  750 kV in Russia, 1000 kV in China and 500 kV in eastern Australia
  (`context.promotion_levels_kv`). Only these may be added above the ladder
  by the corridor plan. A country with none, such as Germany, France, Great
  Britain, Spain, Portugal or Japan, keeps its ceiling: a corridor short of
  capacity at four circuits stays capped and the plan reports
  `planning_incomplete`.
- **Fallback.** A country without an entry takes the ENTSO-E members'
  400/220 kV when it is a member, else IEC 60038's standard 400/220 kV, with
  no higher level, and raises `voltage_fallback` (`context.voltage_basis`
  `fallback`).
- **Stated levels.** A request that names its levels is modelled at them
  (`voltage_basis` `request`), and they follow the region in two ways.
  The plan may add above them only a higher level in service in the
  region, from its own ladder: 765 kV in the United States outside
  California, none in Germany, California or a country on the fallback
  ladder. And stated levels that reach below 100 kV in a region whose
  dominant subdivision has its own ladder keep the hierarchical design
  below.
- **Hierarchical regions.** A region whose dominant subdivision has its own
  ladder down to subtransmission (California's 500/230/115/66 kV, from
  `data/voltage_ladders.json`; `context.voltage_basis` `subdivision`) is
  built in layers: meshed top-level sites, subtransmission pockets fed from
  step-downs, and tap junctions.
- **Line parameters.** A level between the line classes takes the nearest
  class's conductors at its own voltage (below), so 380 and 400 kV use the
  345 kV class scaled by 1.10 and 1.16, and 1000 kV the 765 kV class scaled
  by 1.31.

## Parameters

Every constant lives in `crates/tellegen-synth/src/electrical/params.rs`
with a `source:` comment, apart from the demand and siting constants, which
sit beside the code that uses them.

Line classes. Representative ACSR bundles from Glover, Overbye and Sarma,
*Power System Analysis and Design*; SIL from Kundur, *Power System Stability
and Control*, Table 6.1. The 115 kV class and the 500 kV reactance follow the
Eastern Interconnection medians in Birchfield et al. 2017, the 500 kV
reactance a little below its median, calibrated on the California Test
System:

| Class kV | r Ω/km | x Ω/km | b µS/km | thermal MVA | SIL MW |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 69 | 0.19 | 0.48 | 3.3 | 63 | 12.5 |
| 115 | 0.098 | 0.45 | 3.4 | 160 | 35 |
| 138 | 0.11 | 0.48 | 3.4 | 180 | 50 |
| 230 | 0.06 | 0.45 | 3.8 | 500 | 140 |
| 345 | 0.03 | 0.35 | 4.8 | 1200 | 400 |
| 500 | 0.022 | 0.375 | 5.6 | 2500 | 900 |
| 765 | 0.012 | 0.26 | 6.5 | 4500 | 2200 |

A line takes the class nearest its voltage on a log scale. Its resistance and
reactance carry a seeded log-normal factor, `exp(σ·z)` with `z` clipped to
±3 and σ = 0.08 at high fidelity or 0.16 at low, raised to the power 0.6 from
the 345 kV class up.

Cable classes, for mapped cables in OpenStreetMap mode. XLPE cables with
copper conductors from ABB's *XLPE Land Cable Systems: User's Guide*
(rev. 5) and its submarine attachment: rated current, inductance and
capacitance from the guides' tables; resistance from the 20 °C DC values
of IEC 60228 raised to 90 °C; reactance and susceptance at 60 Hz, like the
line classes, with the same seeded factor as the route's overhead part.
Each is the smallest conductor listed that carries the nearest line class,
or the largest listed:

| Class kV | Cable | r Ω/km | x Ω/km | b µS/km | thermal MVA |
| ---: | --- | ---: | ---: | ---: | ---: |
| 66 | land, 240 mm² | 0.0961 | 0.147 | 82.9 | 61.7 |
| 132 | land, 500 mm² | 0.0467 | 0.147 | 75.4 | 179.5 |
| 220 | land, 1200 mm² | 0.0193 | 0.143 | 79.2 | 487.7 |
| 400 | land, 2500 mm² | 0.0092 | 0.132 | 86.7 | 1215.9 |
| 66 | submarine, three-core 300 mm² | 0.0766 | 0.140 | 90.5 | 60.6 |
| 132 | submarine, three-core 800 mm² | 0.0282 | 0.136 | 86.7 | 177.2 |
| 220 | submarine, three-core 1000 mm² | 0.0224 | 0.143 | 71.6 | 314.4 |
| 400 | submarine, single-core 1000 mm² | 0.0224 | 0.509 | 60.3 | 893.7 |

- **Voltage levels between classes.** A requested level such as 220 kV or
  34.5 kV takes the nearest class's conductors at its own voltage. Its
  thermal rating scales with the voltage (same ampacity, `S = √3 V I`), and
  its SIL with the square (same surge impedance, `SIL = V² / Zc`). Cables
  take the nearest cable class the same way.
- **Ratings.** A line's rating is the lesser of its thermal rating and SIL
  times the St. Clair loadability, less a seeded 0 to 5%. The loadability
  curve follows Dunlop, Gutman and Marchenko (1979): 3.0 SIL at 80 km and
  1.0 at 480 km. Below 80 km it rises as 1/L, so the conductor rates a short
  line. The corridor plan adds circuits or raises a corridor's voltage and
  never raises a rating at a given voltage; calibration may scale ratings
  and raise them on heavily loaded branches
  (see [Validation and calibration](#validation-and-calibration)).
- **Transformers.** Impedance follows the size class: 12, 12.5 or 13% on
  the unit's own base for banks up to 100 MVA, up to 400 MVA and larger,
  with X/R of 25, 35 and 45, after Birchfield et al. 2017, IEEE C57.12.10
  and Grainger and Stevenson. Banks are sized for the larger of local load
  and local generation, with 20% headroom, shared over the bus's
  transformer corridors and at least 100 MVA. A corridor's rating is the
  lesser of its bank's and its line's. Buses sit at their own base kV, so
  the off-nominal tap is 1.0; the winding ratio is recorded in the branch
  extras.
- **Generation.** Fuel unit sizes and costs come from EIA-860 and the EIA
  Electric Power Monthly. Installed nameplate is (1 + reserve margin) × peak
  load divided by the mix's firm capacity credit, so firm capacity meets the
  margin. The default margin is 18%, and the credits are 0.95 for gas, coal
  and nuclear, 0.8 for hydro, 0.2 for wind, 0.35 for solar and 0.9 for
  storage and other. No bus collects more generation than its class can
  evacuate: 60 MW at 69 kV, 400 MW at 115 and 138 kV, 1.2 GW at 230 kV,
  2.7 GW at 345 kV, 4 GW at 500 kV and 6 GW at 765 kV, scaled by the bus
  voltage over its class voltage, following the interconnection voltages of
  the largest U.S. plants.
- **Regional adequacy.** An island's units are grouped into adequacy
  areas of about 10 GW of the load nearest them, the scale of the Lower
  48's 66 balancing authorities. Each area holds the nameplate its own load
  needs under that rule, shared among its units by their drawn sizes, so the
  network carries balancing transfers between neighbours rather than one
  side of a country's demand to the other. A share above a bus cap spills
  onto the area's other units, then onto the area's next ranked bus.

## Planning before validation

The corridor plan sizes the network for a planning case before any
validation runs. It is a greedy heuristic after Garver's flow-driven
expansion: it adds voltage and circuits where the planning flows ask for
them and solves no optimization. The report records the results returned by
the power flow and OPF calculations.

- **Planning case.** The planning case is peak load under the least-cost
  dispatch of the generators (equal incremental cost) on a lossless DC power
  flow: the grounded Laplacian, solved by PowerIO's factorization
  (`GroundedLaplacianFactor`), with Jacobi-preconditioned conjugate gradients
  as the fallback.
- **Voltage class by power and distance.** A corridor that would need more
  than two circuits at its voltage raises its ends to the next level. Above
  the highest modelled level the plan may add only a higher level in service
  (`added_level_kv`, warning `voltage_level_added`).
- **Circuit cap.** A corridor holds at most four circuits: double and
  quadruple circuit lines are common in Germany, India, Japan and China, and
  in the OpenStreetMap-based European grid no line at 220 kV and above
  carries more than four per voltage level. A corridor that would need more
  raises its ends instead. One that still needs more at the highest level
  available is counted in `capped_corridors` and reported. A hierarchical
  region keeps every bus at its level and allows six circuits below 100 kV.
- **Capacity.** Circuits are added until no circuit runs above 90% of its
  rating in the planning case, the NERC TPL-001 base-case requirement. Added
  circuits draw flow, so the plan repeats, for up to 64 rounds. A
  transformer corridor first takes a larger bank, in 50 MVA steps, up to the
  rating of its line.
- **Stability margin.** Each line within its own St. Clair rating can still
  add up to too wide an angle along a chain. So the plan aims to hold every
  island's angle spread to asin(0.7) ≈ 44.4°, the St. Clair curve's 30%
  steady-state margin, reinforcing the corridors a first-order spread
  sensitivity ranks highest. It raises buses within the requested levels
  until 35% of them sit at the highest one, and only then onto the higher
  level in service that the plan may add. It adds circuits only up to 1.6
  branches per bus, about a tenth above the densest North American systems
  (1.2–1.5, Birchfield et al. 2017). The last quarter of the planning rounds
  only adds capacity. A spread still too wide is reported as
  `planning_incomplete`. A hierarchical region has no angle target.
- **Branch factor.** Circuits the requested branch factor still leaves go
  where the planned loading is heaviest. The plan exceeds the factor only
  when capacity or the margin needs more, and then raises the
  `branch_target_exceeded` warning.
- **Reactive plan.** The reactive plan holds a flat profile at the
  generator set point (1.02 pu). It solves the AC active-power equations for
  the angles at the planning dispatch (fast decoupled P–θ, Stott and Alsaç
  1974), then installs a capacitor bank or a shunt reactor of 5 MVAr or more
  wherever a bus needs more reactive power than half its machines'
  capability provides.
  Reactive power does not travel far (Kundur `11.2), so it is supplied where
  it is used. This plan covers line charging, series absorption and the
  share resistance moves to the receiving end.
- **Voltage support.** A loaded bus farther than 100 km of corridor from
  any generator gets a synchronous condenser, farthest first: no active
  power, and a reactive range of 0.5 MVAr per MW of the load nearest it,
  at least 5 MVAr.
  Reactive power is supplied close to where it is used, because carrying it
  over long lines costs voltage and losses that grow with the distance
  (Kundur `11.2), and voltage control areas span tens to a little over a
  hundred kilometres. The 480 km of the St. Clair curve's 1.0 SIL point is a
  stability limit for transfer paths, not a voltage control distance: at
  100 km the country sweep's AC power flow converges inside the band in 53
  of 54 runs, against 49 at 480 km. Without a condenser, a remote pocket fed
  over long lines has nothing to hold its voltage, and its AC power flow can
  stall while the lines are well inside their ratings. Condensers are
  flagged in the generator annotations (`condenser`) and counted in the
  `electrify` stage (`condensers`). OpenStreetMap mode also adds explicitly
  synthetic condensers when `osm.reinforce` is enabled (the default).

The plan is recorded in `GenerationReport.planning`: rounds, promoted
buses, the added level, the most circuits on one corridor
(`max_parallel_circuits`) against the cap (`circuit_cap`), capped
corridors, capacity, stiffening and filler circuits, enlarged banks, angle
spread, and banks and MVAr installed. Each circuit is its own branch row;
its annotation in `GenerationReport.elements` gives the corridor's circuit
count (`circuits`) and the branch's 1-based place among them
(`circuit_index`).

## Validation and calibration

- **Islands.** The DC OPF and the AC power flow run per electrical island,
  each with its own reference bus.
- **AC initialization.** Emitted buses retain the planned 1.02 pu profile
  and the converged reactive-plan angles (stored in degrees). An unconverged
  reactive plan uses the final DC planning angles and retains its warning.
  Mapped grids refresh the angles when reactive planning succeeds at the
  constrained dispatch. Validation requests `start: "case"`; each island's
  `initialization` records which strategy converged and how many starts ran.
  Modules with AC validation enabled record that calculation setting so the
  viewer and a reopened Study use it. Explicit settings can request `flat`.
- **HVDC.** Validation replaces each in-service link with its fixed transfer
  on a copy of the network. The original loads and exported link records remain
  unchanged; converters have no reactive-power controller in this approximation.
- **Failures.** An infeasible DC OPF is reported as infeasible with the
  engine's message; nothing is shed. Load shedding is off in the portable DC
  OPF, so unserved energy is 0 when optimal and absent otherwise. An AC
  power flow that does not converge is reported as such.
- **Calibration.** Calibration is a recorded search over declared parameters
  against a declared objective:
  - parameters: a rating scale per line class and a capacity scale per fuel,
    each within [0.8, 1.5], and rating notches of ×1.15 each, with no bound,
    on branches loaded above the 0.95 target. A changed branch records
    `rating_basis: "calibrated"`. The request accepts `allow_load_scale`,
    but no step scales load, so `load_scale` stays 1;
  - objective: weighted squares of DC infeasibility (weight 10), worst
    loading above 0.95 (4), 90th-percentile loading below 0.25 (1), binding
    fraction above 0.08 (2) and reserve margin shortfall (2), plus mean
    degree outside 2.2 to 3 and high-voltage share outside 0.08 to 0.35
    (0.5 each), which no parameter moves. A branch binds at 0.999 of its
    rating or more. The degree and high-voltage ranges follow Birchfield et
    al., IEEE TPWRS 32(4) 2017, Table II, the loading targets its Section IV,
    and the binding-fraction bound the ACTIVSg base cases.
- **Calibration steps.** Each step takes the first move that applies: when
  the DC OPF is infeasible, every class rating ×1.10; when the worst loading
  is above 0.95, one notch on each branch above it; when capacity is short of
  the reserve margin, every fuel scaled up to meet it; when the
  90th-percentile loading is below 0.25, the least loaded class ×0.9. The
  engine reruns the DC OPF for every candidate. A step that does not lower
  the objective is rejected and undone, and calibration stops there, after
  `max_iterations` steps (6 by default), or when no move is left. The status
  says `Unchanged` when nothing improved, and the final objective is the
  measured one.
- **Converged.** `Converged` means the five operational terms are zero: the
  DC OPF is feasible, the worst loading is at most 0.95, the 90th-percentile
  loading at least 0.25, the binding fraction at most 0.08, and capacity
  meets the reserve margin. It says nothing about mean degree, high-voltage
  share or the AC power flow.

## OpenStreetMap mode

With `source: "osm"` and an Overpass document (one, or the two halves of an
antimeridian-crossing region), the grid is built as follows:

1. Ways tagged `line=busbar` or `line=bay` (wiring inside a substation)
   are left out, and so are railway traction lines: 16.7 Hz on the way's
   `frequency` or, when the way has none, on its circuit relation. On shared
   towers only the traction circuits are removed. `frequency=0` is HVDC.
2. Each way gets a circuit count from the first of these that applies: its
   `circuits` tag; the number of values in its `voltage` list
   (`66000;66000;33000` is three circuits); the number of circuit relations
   it belongs to; `cables / 3` on an AC line; one. Circuit relations are
   `type=power` with `power=circuit`, naming the way as a `section` directly
   or through a `power=line_section` relation, and the older `route=power`,
   counted only for a way in no `power=circuit` relation. A way with no
   voltage tag takes the voltage of its circuit relations.
3. Substation sites within 500 m cluster, and each voltage level at or
   above 110 kV gets a bus, with a transformer between consecutive levels.
4. Fragmented ways stitch where exactly two ends meet away from a station.
5. Untagged voltages are inferred from the endpoints, and line ends snap to
   the bus of their voltage within 2 km. Parallel ways of one construction
   aggregate into one corridor; an overhead line and a cable between the
   same buses stay two.
6. A `power=cable` section takes the cable classes under
   [Parameters](#parameters): submarine with `location=underwater`,
   underground otherwise. A route that is partly cable adds the impedance
   and charging of its parts and takes the least of their ratings.
7. DC ways between converters become HVDC rows.
8. Plants snap within 10 km; makeup units cover a shortfall against the
   reserve margin.
9. The island policy applies: `connect` (default), `cut` or `keep`.

The report's `provenance.osm.counts` records what was read and built:
`line_voltage_tagged`, `line_voltage_from_relation` and
`line_voltage_untagged` for the ways kept; `lines_traction_dropped` and
`lines_busbar_bay_dropped`; `circuit_relations`; `cable_sections`;
`mapped_branches` and `reinforcement_branches`; and the mapped branches by
the rule that set their count: `circuits_from_tag`,
`circuits_from_voltage_list`, `circuits_from_relation`,
`circuits_from_cables` and `circuits_default`.

`limits.max_bus_count` (12,000 by default) caps this mode too. When the
mapped substation levels and converters make more buses than that, the lowest substation level
is left out, one at a time, until they fit, and its lines with it;
`osm_bus_count_capped` names the levels kept. A region whose highest level
alone exceeds the cap is refused as `invalid_request`: choose a smaller region
or raise the cap.

Mapped routes and voltages are retained. By default, `osm.reinforce: true`
allows the corridor plan to add synthetic parallel circuits, enlarge modelled
transformer banks, and add synchronous condensers for the modelled demand.
The existing equipment first receives a constrained DC dispatch; circuits
are added only if that draft is infeasible.
This does not assert that the added equipment exists. Added branches have
`source: "synthetic"` in the report and `synthetic_reinforcement: true` in
their exported extras; their OSM way ids identify the route only. The report
warns with `osm_synthetic_reinforcement`. Set `osm.reinforce: false` to keep
the original circuit counts and observe their feasibility without additions.
Density never adds filler circuits in OSM mode, and demand is not reduced to
make a failed case pass.

Reactive support is sized after calibration from the feasible, constrained DC
dispatch, rather than the unconstrained economic dispatch. Otherwise cheap
generation behind mapped bottlenecks can produce an impossible angle profile
and excessive shunt banks. Shunts are labelled synthetic, with basis
`dc_dispatch_reactive_balance`. A failed angle solve installs no banks from
its divergent iterate, and validation still reports any remaining failure.

A way's circuit count, and a corridor's mapped count, is
capped at 12: a larger count is a tagging error, and each circuit becomes a
branch row. A network too thin to use is the typed
`osm_insufficient` refusal. The caller decides whether to rerun
synthetically; the generator never switches on its own. The Overpass QL
comes from the engine (`syntheticOverpassQueries`), so its text exists once.

An OpenStreetMap-mode grid contains data derived from OpenStreetMap, ©
OpenStreetMap contributors, available under the Open Database License
(ODbL) 1.0. Check the ODbL's attribution and share-alike terms before
redistributing such a module or its exports.

## Using it

In the browser (`@tellegen/engine`):

```ts
import { createSynthSession } from "@tellegen/engine";

const session = await createSynthSession({ region: { geometry, label: "Portugal" } });
const report = await session.run((step, preview) => {
  // step.stage, step.progress; preview holds typed arrays for binary map layers
});
const moduleJson = await session.takeModule(); // pio-ir with Bus.location and Branch.route
const ingest = await session.ingest();         // the drop payload of that module
session.free();
```

- **Host.** Sessions run on a dedicated worker. Cancelling one terminates
  only that worker, so interactive studies are untouched.
- **Places table.** The GeoNames table (`cities5000`, CC BY 4.0: 69,999
  places of 5,000 people or more) ships in the package and loads once per
  worker. It is derived by `scripts/derive-populated-places.py`, names
  GeoNames and the dump's SHA-256, and the report repeats both
  (`provenance.places`). Grids built from it carry GeoNames' attribution. A
  host may load its own bare array of `{n, lo, la, p, c}` rows instead; its
  source information then names no source. The national demand table is compiled
  into the module.
- **Types.** Request and report types are generated from Rust under
  `@tellegen/engine/synth`.
- **Strict requests.** An unknown key at any level of the request, such as
  a misspelt `limits` or `islands` option, is refused as `invalid_request`
  rather than ignored. `limits.max_area_km2` must be positive and finite,
  `limits.max_branch_factor` finite and at least 1, and the two OSM limits
  at least 1. The `osm` distances (`voltage_floor_kv`, `cluster_radius_m`,
  `snap_km`, `hvdc_snap_km`, `plant_snap_km`) must be finite and positive,
  and `clip_buffer_km` finite and not negative.
- **Coordinates.** The ingest payload has `coords_kind: "synthetic"` and
  `coords_method: "generated"`: the buses are sites chosen on real
  geography, not a topology layout, and the case panel says so.

From the command line:

```sh
tellegen generate --request request.json --out run/ --export matpower,psse35 --gridfm
tellegen stats --case case.m          # or a PowerIO module on stdin
```

Exports go through the engine's `Study.export`: MATPOWER, PSS/E (v33, v34,
v35, RAWX), PowerWorld, PSLF, PowerModels JSON, pandapower JSON and the IIDM
formats. The GridFM graphkit JSON writer belongs to `tellegen-synth`, because
PowerIO's `gridfm` format is the Parquet dataset layout.

## Limits

- An Overpass answer over `limits.max_osm_document_bytes` (256 MiB by
  default) is refused before it is parsed, and one with more than
  `limits.max_osm_elements` elements across its documents (1,000,000) before
  the network is built. The byte cap is the memory bound; the element count
  is known only after parsing. In the browser the engine's 128 MiB input cap
  applies first. Measured in November 2026 on the default query with a
  longer server timeout: Germany's answer is 115 MiB with 264,653 elements
  and generates natively in about 9 s with a peak of about 1 GB; Spain's is
  69 MiB with 114,401 elements. Neither country's query finishes within the
  60 s timeout every tellegen query states on the public Overpass server, so
  a country that size needs its own Overpass instance or a smaller region.
- Requests are capped at 12,000 buses (`limits.max_bus_count`), and a
  transmission-only automatic count stops at 3,000, which the largest
  countries reach. OpenStreetMap mode keeps to the request cap by leaving
  out its lowest voltage levels. On an Apple M5 Pro, China and the United
  States at 3,000 buses generate in 0.5–0.7 s natively (median of three
  seeds) and in 0.7 and 1.0 s in wasm on the 1:110m outline
  (`validation/evidence/synth`).
- `validation/evidence/synth` records three seeds on two outlines (Natural
  Earth 1:50m and 1:110m): every run passes DC, and AC passes inside the
  band in 54 of 54 and 51 of 51 runs. The United States on the 1:110m
  outline at seed 2026 passes only because capacitor banks are removed at
  validation (below): its AC power flow first converges with six buses above
  1.1 pu, up to 1.76 pu. See `validation/evidence/synth/warm-start-262` for
  the warm-start timings and numerical comparisons.
- Clustering in generated grids runs higher than in the ACTIVSg200 and
  GOC500 references, because the Gabriel mesh is rich in triangles. Their
  highest nodal degree is also lower, since the mesh caps it at 8.
  `validation/evidence/synth` measures both against the references.
- The generator now separates synchronous areas as described below.
  Corridor planning can still report `planning_incomplete` when an area misses
  its angle or capacity target. A converged AC check does not remove that
  planning warning or prove that every corridor meets its rating.
- AC validation starts from the stored planning state and falls back to a
  flat start and deterministic perturbations if necessary. Long, weakly
  coupled systems can still fail or reach another solution outside the
  voltage band. The planning dispatch can also differ from the final DC
  OPF dispatch. Convergence and voltage-band acceptance remain separate checks.
- The reactive plan sizes fixed banks at the planning dispatch. When the AC
  power flow at the DC OPF dispatch converges with a bus above the emergency
  band, the generator removes the capacitor banks at every bus above the
  planning band and solves again, at most four times, and says so in the
  warning `capacitors_removed_at_validation`. A grid that converges inside
  the emergency band is left with its planned banks. This is a repair at
  validation: a pocket of oversized banks can still form in the plan, and
  it is undone only when the AC check runs high.


## Synchronous areas and DC links

Synthetic grids use separate AC areas for the regional divisions of the USA,
China, Australia and Indonesia. These are documented geographic approximations,
not surveyed operating boundaries. Other regions use the existing landmass
and distance grouping. Co-located voltage levels remain in one area.

When a geographic group contains a single modeled division and sites with
no classification, the generator keeps them together in one synthetic AC
area. A missing classification alone does not justify an HVDC link. This
changes the topology and solved results of some regenerated grids, including
the southern Michigan example. Previously saved modules keep their topology.

Each area has its own reference bus and AC topology. The generator connects
areas with a tree of synthetic HVDC links between their closest top-level
buses, scheduled from a joint economic dispatch and scaled so that no link
carries more than 5% of the smaller area's peak demand per link it has;
those fixed active-power transfers are included in both DC and AC
validation. The
model assumes lossless converters without reactive-power control. It does not
reproduce the countries' installed interconnector ratings or converter controls.

The generation report lists `synchronous_areas` and `planned_hvdc_links`.
Saved modules retain the plan in `extensions["tellegen.synchronous_areas"]`.
The transfer calculation leaves the original network loads unchanged.

All four countries converge within 0.95–1.05 pu at seeds 1, 7 and 2026. Existing
corridor-planning warnings are retained where the unconstrained planning
case misses its angle or capacity target. See the
[geographic sources, assumptions and twelve-run checks](https://github.com/eigenergy/tellegen/tree/main/validation/evidence/synth/synchronous-areas).
