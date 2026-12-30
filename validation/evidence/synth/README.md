# Synthetic Generation Evidence

The country sweeps, the California scorecards and the offline OpenStreetMap
regressions below were measured on 30 December 2026 with the engine at
source commit f131dc2b8d29640c5a8f33fa7cd6d6fa83a81226 on PowerIO 0.12.9:
release 0.12.4 plus the warning `ac_pf_voltage_out_of_band` and the removal
of capacitor banks at validation (below). `refresh-2026-12.json` records the
source commit, the executable's SHA-256, every input hash and the hashes of
the result files. Every DC OPF is optimal, 54 of 54 runs on the 1:50m
outlines and 51 of 51 on the app's 1:110m layer. The AC power flow converges
inside 0.9–1.1 pu in 54 of 54 and 51 of 51. California passes 49, 47 and 47
of its 53 synthetic metrics, and in OpenStreetMap mode 40 of the 46 metrics
its map supports. That OpenStreetMap result is on a new Overpass document,
fetched on 30 December 2026 (`cats/README.md`): the map data is newer, and
the query now also fetches circuit and `line_section` relations, so it is
not on the same input as the 7 November result. The two earlier records
named different hashes for the 2026-10-26 document, and neither document was
stored.

The 7 November 2026 measurement with engine 0.7.0 (`refresh-2026-11.json`)
gave 53 of 54 and 48 of 51 runs in band and the same California counts; the
[AC warm-start evaluation](warm-start-262/README.md) of 9 November compares
the same 105 requests before and after the engine started its AC solves from
the planned state.

Generated grids, measured the same way as reference cases. `run.py` drives the
native CLI (`tellegen generate`, `tellegen stats`), records the hashes of
everything it ran (CLI binary, places table, specs, reference table), and
writes every verdict as the engine returned it.

```sh
cargo build --release -p tellegen-cli
# Measure the reference cases staged in the repository.
python3 validation/evidence/synth/run.py references --tellegen target/release/tellegen
# Generate every spec and seed, then compare.
python3 validation/evidence/synth/run.py run validation/evidence/synth/specs/*.json \
  --tellegen target/release/tellegen --output /path/to/new-evidence-directory
```

The output directory must not exist. Each run gets a directory holding the
request, the generated `network.pio.json` (bus locations and branch routes
embedded), `report.json`, `network.geo.json`, a MATPOWER export and the GridFM
graphkit document. `result.json` lists, for every spec and seed, the request
hash, the DC OPF and AC power flow verdicts, the calibration status, the
corridor plan (rounds, circuits added, island angle spread, shunt banks), the
warnings, and each structural statistic beside the reference range (min to
max over the measured reference cases) and the published range where one
exists. A run is `valid` when its DC OPF is optimal and its AC power flow
converges inside the 0.9–1.1 pu emergency band. The comparison never adjusts
a generated grid.

## Reference cases

`reference_stats.json` comes from `tellegen stats --case` over the PGLib-OPF
fixtures already in the repository:
`crates/tellegen-server/fixtures/pglib/pglib_opf_case200_activ.m` (ACTIVSg200,
Birchfield et al. 2017) and `pglib_opf_case500_goc.m` (the ARPA-E GO
competition 500-bus case). The table records their source hashes. MATPOWER
carries no coordinates, so the length based statistics are zero for these
cases and are not compared. Larger cases (ACTIVSg2000, Texas7k, CATS) can be
measured once staged with `scripts/stage-data.sh`: pass each with `--case`.
Third-party datasets are not vendored here, the same policy as
`validation/evidence/studies`.

The published ranges are the generator's default calibration targets
(Birchfield et al., IEEE TPWRS 32(4), 2017, Table II): mean degree 2.2–3.0
and a highest-voltage share of 0.08–0.35.

## Specs

| Spec | Region | Why |
| --- | --- | --- |
| `portugal` | Portugal's bounding box, high density | the region the MapToGrid app opens on |
| `gulf-of-guinea` | Ghana and Togo coast, medium density, low fidelity | loads spread with a floor; wider parameter spreads |
| `rhine-low` | the Rhine corridor, low density | about 1.3 GW per bus, the heaviest aggregation |
| `fiji-seam` | Fiji across the antimeridian | one continuous frame across ±180° |

## What the last run showed

On 2026-12-30, with the same engine, 12 of 12 runs (4 specs × 3 seeds,
bundled places table) were valid, at national voltage ladders except for the
Rhine spec, which states 500/230 kV. Every DC OPF was optimal, every AC
power flow converged inside 0.989–1.028 pu, and every corridor plan
converged. The structural statistics below are the same, to the precision
shown, as on 2026-11-06.

Stated levels follow the region: Germany has no AC level above 380 kV in
service, so the Rhine spec's corridor plan adds no level above the stated
500 kV. Every seed stays at 500/230 kV, with up to four circuits per
corridor and no corridor left short of capacity.

The structural comparison is mixed, and the table says so plainly:

- Mean degree (2.36–2.90) sits inside the published range but outside the
  narrow band of the two references (2.45–2.60).
- The clustering coefficient (0.07–0.25, and 0.22–0.55 on the 14-bus Fiji
  spec) is well above the references (0.06–0.08): a Gabriel mesh is rich in
  triangles.
- The highest degree (4–7) is below the references (10–11), because the mesh
  caps nodal degree at 8.
- The highest-voltage share (0.12–0.21) is inside the published 0.08–0.35.
- The branch-to-bus ratio follows the request (1.32 at medium density, 1.45
  at high) except where the corridor plan needed more circuits, which each
  run's warnings name.

These differences are structural; calibration cannot move them. They are
tracked as generator work.

## Country-scale sweep

Two sweeps of the default request on 17 whole countries and a box around
Texas, each at seeds 1, 7 and 2026 (the MapToGrid app's default seed),
measured against each country's official peak:

- `country-sweep-50m.md` / `.json`: Natural Earth 1:50m admin-0 outlines.
- `country-sweep-110m.md` / `.json`: the MapToGrid app's own 1:110m
  selection layer (`static/data/countries-110m.geojson`, SHA-256
  `04be4d555283ceb888758d01e2a359e17db86918794357e72b16bb50fc4686bd`), with
  the request the app sends for an untouched Generation panel
  (`src/lib/engine/request.ts`: synthetic, density and fidelity high,
  population demand, no voltage levels). That hash is the layer as of
  MapToGrid commit a92a461, which has no France (Natural Earth codes it
  `-99`), so this sweep has 17 regions. Later app versions add France,
  Norway and three areas without a code (177 features); the geometry of the
  17 swept countries is unchanged.

```sh
# Natural Earth v5.1.2, 1:50m admin-0 countries (public domain); regions.py
# checks the file's SHA-256 (SOURCE_SHA256) before writing the specs.
curl -LO https://raw.githubusercontent.com/nvkelso/natural-earth-vector/v5.1.2/geojson/ne_50m_admin_0_countries.geojson
python3 -I validation/evidence/synth/regions.py ne_50m_admin_0_countries.geojson --out /path/to/specs50
python3 -I validation/evidence/synth/regions.py /path/to/maptogrid/static/data/countries-110m.geojson \
  --outline app-110m --out /path/to/specs110
TELLEGEN_ALLOW_FALLBACK=1 cargo build --release -p tellegen-cli --features conic
python3 validation/evidence/synth/run.py sweep /path/to/specs50/*.json --seeds 1,7,2026 \
  --tellegen target/release/tellegen --output /path/to/new-sweep-directory
python3 validation/evidence/synth/run.py sweep /path/to/specs110/*.json --seeds 1,7,2026 --missing fra \
  --outline "the MapToGrid app's 1:110m layer (regions.py --outline app-110m), the app's default request" \
  --tellegen target/release/tellegen --output /path/to/another-new-directory
# The same sessions through the wasm build, timed in Node (SEED defaults to 2026):
npm run wasm
node validation/evidence/synth/wasm_time.mjs packages/engine/src/wasm-pkg \
  crates/tellegen-synth/data/populated_places.json /path/to/specs110/usa.json
```

The specs are not committed (they copy the outline polygons); `regions.py`
regenerates them byte for byte, and each sweep's JSON records every spec's
SHA-256 and every run.

**Peak references.** `peak_references.json` gives every region's official
peak with its year, scope and source URLs. It uses the latest complete year
throughout: 2025 where the operator has published it, 2024 for India, South
Africa, Indonesia and Australia. A peak is scored within ±25% only where the
reference's scope matches the modelled region:

- Nigeria's figure is supply-limited grid generation, not demand, so it is
  `not comparable`; so is the Texas box, which is not ERCOT's footprint.
- Australia has no national figure (NEM plus WEM, about 37.9 GW, is a
  non-coincident sum), and Indonesia's 61.3 GW is a sum of non-coincident
  system peaks. Both are `flagged`: shown, not scored.
- Great Britain is compared with National Demand plus embedded wind and
  solar (48.1 GW on 9 January 2025); the modelled region also holds
  Northern Ireland.
- Portugal and Spain are mainland and peninsular figures, Russia's is the
  UES without its isolated systems, and Japan's is the 10-area coincident
  peak.

**Levels.** Each region is modelled at its dominant country's national
ladder (`crates/tellegen-synth/data/voltage_ladders.json`, with sources),
shown in the Levels column. A `+` marks a higher level in service that the
plan raised buses to at some seed: 765 kV in the United States, India,
Brazil and South Africa, 750 kV in Russia, 1000 kV in China, 500 kV in
Australia. Germany, France, Great Britain, Spain, Portugal, Japan, Nigeria,
Egypt, Chile and Indonesia have no higher AC level, and the plan adds none.

**Result.** These are rates over all seeds, not one seed:

| Outline | Runs | DC OPF optimal | AC converged | AC in band | Regions valid at every seed | Peaks within ±25% |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Natural Earth 1:50m | 54 | 54 | 54 | 54 | 18 of 18 | 14 of 14 |
| App 1:110m, app request | 51 | 51 | 51 | 51 | 17 of 17 | 13 of 13 |

Each region's DC, AC converged, AC in band, voltage range, incomplete plans
and median time are in the two `country-sweep-*.md` tables. Demand, the bus
count and the levels do not depend on the seed. The two outlines differ by a
percent or two in peak demand, except where the outline changes which
islands are generated.

Against the 7 November measurement, AC in band rose from 53 to 54 of 54 and
from 48 to 51 of 51. Australia, now generated as four AC areas joined by
HVDC links ([synchronous areas](synchronous-areas/README.md)), converges at
every seed on both outlines, where it failed at three runs. The United
States on the app's outline converges at seed 7, as it has since the AC warm
start. No count went down.

**Capacitor banks removed at validation.** The reactive plan sizes fixed
banks at the planning dispatch. With release 0.12.4, the United States on
the app's outline at seed 2026 converged with six buses above 1.1 pu, up to
1.76 pu, between central Pennsylvania and northern Virginia; a flat start
reached the same solution. One of them, a 345 kV bus between two 500 kV
buses, had a 512 MVAr capacitor for a 45 MW load. When the AC power flow at
the DC OPF dispatch converges with a bus above the emergency band, the
generator now removes the capacitor banks at every bus above the planning
band and solves again, at most four times, and says so in the warning
`capacitors_removed_at_validation`. The United States run removes 16 banks
and converges inside 0.957–1.047 pu. It is the only run of either sweep, or
of the California scorecards, that the removal changes. This is a repair at
validation: a pocket of oversized banks can still form in the plan, and it
is undone only when the AC check runs high.

Every run converges inside 0.9–1.1 pu; no region fails at any seed on either
outline.

`planning_incomplete` is raised wherever a country's ladder stops before the
angle spread can be met, and in the continental regions: 33 incomplete plans
on each outline. Each region's count is in the tables.

**Voltage support in remote pockets.** A pocket of load buses with no
generator, fed over long 220/230 kV lines well inside their transfer limits,
stalls the AC power flow because nothing in it holds the voltage. The
generator gives every loaded bus farther than
`electrical::params::VOLTAGE_SUPPORT_KM` (100 km, the reach of a voltage
control area; Kundur, §11.2) of corridor from a generator a synchronous
condenser, farthest first, with a reactive range of 0.5 MVAr per MW of the
load nearest it. Across both outlines and the three seeds it places 365–402
condensers in Russia, 327–355 in the United States, 234–254 in China,
127–138 in Australia and 11–32 in each of Germany, France, Great Britain and
Spain.

**Places and the fill.** The places table is GeoNames cities5000 (every
place of 5,000 people or more), and a transmission grid anchors buses only
on places of 50,000 or more. The blue-noise fill follows population density,
with a floor of 0.005 of the densest cell's density and an exponent of 0.75,
calibrated on California (`cats/climb-log.md`); the fill is shared with the
transmission design. Each place's demand is shared among the buses around
it.

**Russia's 750 kV network.** Capacity promotion raises both ends of a heavy
corridor, and every corridor touching a raised bus then runs at 750 kV: at
1:50m seed 1, 354 of 1,186 buses and about 68,100 circuit-km. Ukraine's
network, among the largest real ones, is about 4,400 route-km (Ukrenergo,
2020). Fixed reactors meet the build-out's charging, and Russia's voltages
stay inside 1.014–1.024 pu.

**Indonesia on the app's outline.** At 1:110m the archipelago falls apart
into island groups, and the context generates the group whose places hold
the most people: Java and Sumatra, 44.6 GW. The AC outcomes that differ
between outlines come from bus sites drawn on different polygons, the same
kind of variation as between seeds.

**Time**, end to end with both validations (Apple M5 Pro, 30 December 2026):

| Region | Buses | Native CLI, median of 3 seeds (1:50m / 1:110m) | wasm in Node 26, app outline, seed 2026 |
| --- | ---: | ---: | ---: |
| United States | 3000 | 0.67 / 0.60 s | 1.04 s |
| China | 3000 | 0.53 / 0.50 s | 0.67 s |
| India | 2013 / 2012 | 0.31 / 0.31 s | 0.42 s |
| Russia | 1186 / 1187 | 0.30 / 0.20 s | 0.29 s |
| Germany | 518 / 526 | 0.08 / 0.06 s | 0.11 s |

Each sweep of 51 or 54 runs takes about 10 s. Every AC solve in both sweeps,
one per AC island, converged from the stored planned state on its first
attempt, so the engine's perturbed restarts never ran.

### Limits of these results

- **Seed robustness.** One seed overstates robustness: the United States
  on the app's outline passed at seeds 1 and 7 and not at 2026, the app's
  default, until the capacitor removal. The rates above, over three seeds
  and two outlines, are the measure to quote, and three seeds are still few.
- **Synchronous areas.** The United States, China, Indonesia and Australia
  are generated as several AC areas joined by scheduled HVDC links, on
  approximate coordinate divisions ([synchronous
  areas](synchronous-areas/README.md)). Every other region is grouped by
  landmass, so a continental region is one synchronous system.
- **Voltage band.** The reactive plan sizes fixed shunts at the planning
  dispatch, while validation runs at the DC OPF's, so a run whose two
  dispatches differ widely can fail to converge or converge outside the
  band. Removing capacitor banks at validation repairs a run that converges
  above the band; it does not change the plan, and it does nothing for a run
  that fails to converge or runs low.


## Offline OpenStreetMap country regressions

The [country evidence](osm-regression.json) reruns the committed public New
Zealand and Portugal Overpass fixtures at seeds 1, 7, and 2026, measured on
30 December 2026 with the wasm build of the same engine. Every run retains
the full modelled demand, reaches an optimal DC OPF, and independently
solves the exported module's AC power flow within 0.95–1.05 pu. These
complement the [California OSM scorecard](cats/osm/scorecard.md).

| Country | Buses | Demand (MW) | Seeds | Exported AC voltage range (pu) |
| --- | ---: | ---: | --- | --- |
| New Zealand | 415 | 6,531.0 | 1, 7, 2026 | 1.012–1.023 |
| Portugal | 2,652 | 8,251.0 | 1, 7, 2026 | 0.990–1.040 |

The bus counts fell from 417 and 2,660 on 7 November because the engine now
reads circuit relations and drops traction, busbar and bay ways from the
map; demand and the verdicts are unchanged.

The mapped-only mode remains available with `osm.reinforce: false`; its seed
2026 outcomes are recorded alongside the reinforced runs. A feasible reinforced
model includes explicitly synthetic circuits, condensers, and shunts. It does
not establish that the surveyed grid has those additions or that every country
will pass. Untagged plant estimates use the region's tagged median for the same
fuel when enough examples exist, with the documented bounded demand-based
fallback otherwise. They remain estimates, not observed capacities.

To reproduce after `npm run wasm`:

```sh
node validation/evidence/synth/osm-regression.mjs
```

The script accepts an alternative engine checkout and its build revision as
positional arguments when reusing a verified WASM build. It records the binary
and fixture SHA-256 hashes, OpenStreetMap timestamps, runtime, and full demand
checks. The recorded build uses published PowerIO 0.12.9. Durations are single
measurements under concurrent workstation load; they are not a speed comparison
or the generated-grid hand-off benchmark tracked separately.
