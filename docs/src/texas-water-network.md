# Austin, Texas synthetic trunk water network

**Synthetic trunk network, not Austin Water's model.** Use that label
wherever the network is shown.

`apps/web/static/examples/texas/water/` holds an EPANET network of the main
water transmission of Austin, Texas, built from published documents so that
a water solver can run beside the Texas7k grid case.
It is a synthetic trunk network built from public data, not Austin Water's
model: nothing in it comes from Austin Water beyond what the city has
published. Austin Water's operational map server was not used.

| File | Content |
|---|---|
| `texas-water.inp` | EPANET 2.2, SI (L/s, m, mm), Hazen-Williams, longitude and latitude in `[COORDINATES]` (`;EPSG:4326`) |
| `texas-water.geo.json` | Plants, tanks, pumps, delivery points and mains for the map, as a PowerIO geographic layer |
| `texas-water-power.json` | The Texas7k bus that supplies each pump and plant, the pumps' design electricity, the delivery points where a data center can draw water, and the nearest delivery point to every bus within 25 km |
| `provenance.json` | Every source with its quote, every assumption, the dated figures, and the hashes of the inputs, script and outputs |
| `check.md` | The check report: totals against published figures, the 24 hour simulation, pump electricity against the Texas7k case, pump schedules, and the comparison with EPANET 2.2 and WaterModels.jl |
| `day.json` | A precomputed 24 hour EPANET 2.2 run for the demo: electricity by pump, plant and grid bus each hour, demand, pressures, tank levels, and the energy per m3 of added demand at each delivery point (see below) |

## Building it

```sh
node scripts/datasets/texas-water.mjs            # rebuild from the recorded inputs (offline)
node scripts/datasets/texas-water.mjs --check    # and solve it, writing check.md (needs cargo)
node scripts/datasets/texas-water.mjs --fetch    # sample elevations for new points first
node scripts/datasets/texas-water.mjs --check --result out.json  # report from saved solver output
python3 scripts/datasets/water-day.py texas      # day.json (needs wntr)
python3 scripts/datasets/water-check-validation.py texas  # the comparison section of check.md
```

`--check` runs tellegen-water's `texas_water_check` example, which lives on
the `texas-water-net/1-network` branch with the water solver until that
solver is merged; `--result` builds the report from that example's saved
output instead.

The build reads the Texas7k case (`data/ACTIVSg7000/Texas7k_20210804.m` and
`Texas7k_lat_long.csv`, from [Texas A&M](https://electricgrids.engr.tamu.edu/texas7k/),
checked against the hashes in the source file) to find the bus that supplies
each pump. `scripts/datasets/texas-water-source.json` holds every place,
zone, tank, pump station, main and assumption, each with its source and
quote or marked as assumed. Elevations are USGS 3DEP (about 10 m) through
OpenTopoData, cached in `texas-water-elevation.json` so that the build is
deterministic. Facility positions are OpenStreetMap features (ODbL) or
published addresses, each recorded with its OpenStreetMap ID. The method
follows Frederik Geth's
[water-network-tracing](https://github.com/frederikgeth/water-network-tracing)
(MIT): fixed-head sources, single-point pump curves, Hazen-Williams C from
material and age, elevations from a public elevation model, demand
calibrated to a published total, and a check report.

## Sources

- Austin Water's 2026 bond Preliminary Official Statement (City of Austin
  council backup): the three plants and their rated capacities (Davis 118,
  Ullrich 167, Handcox 50 MGD), the storage and pump station table with
  volumes and firm pumping capacities, and the maximum day pumpage of
  232 MGD (fiscal year 2023, the highest of 2016 to 2025).
- The 1994 Water Distribution System Long-Range Planning Guide (Texas Water
  Development Board contracted report): the pressure zones and their grade
  lines, the reservoirs' bottom elevations and depths, which stations lift
  between which zones, the plants' own pump capacities, and the practice of
  throttling reservoir fill lines.
- Austin Water's 2024 Water Conservation Plan and Utility Profile, the 2023
  external review of the water quality events (UT Austin), the Utility
  Criteria Manual 2.9.2 (design velocity), the Jollyville Transmission Main
  monitoring report (84 inch, 6.6 miles), and council recommendations for
  the North Austin Reservoir, Spicewood Springs and Center Street pump
  stations and the Southwest B projects.

Each is quoted in `provenance.json` with its URL, the page, and the
document's sha256 at the time it was fetched.

## Dated figures

The zone grade lines are from the 1994 plan (its Table 2-7) and are
**dated**: the system has changed since (Green WTP retired, Handcox added,
Southwest C created), and no current figures are public. The tank bottoms
and depths, and the firm capacities of the plants' own pumps, are from the
same plan. Southwest C did not exist in 1994; its grade line (1,240 ft) is
an assumption, 100 ft above Southwest B.

## What it holds

- **Sources**: Davis, Ullrich and Handcox, each a fixed head at the ground
  of its site. Each plant runs at the same share of its rated capacity
  (69 %), which is an assumption.
- **Zones**: the nine major pressure zones (Central, North, South,
  Northwest A to C, Southwest A to C). Reduced and boosted sub-zones are
  left out.
- **Tanks**: 19 reservoirs with their 2026 volumes, at their zone's grade
  line. Most positions are not published: each was placed at a storage tank
  mapped in OpenStreetMap whose ground matches the reservoir's 1994 bottom
  elevation, and the source file says so for each one.
- **Pumps**: the 15 major stations of the 2026 table that lift between zones,
  and the plants' medium and high service pumps, each with a single-point
  curve at its design flow and the head that carries it to its receiving
  tank. Where a pump needs less than 15 m, it gets 15 m and a throttle at
  the receiving end stands for the flow control valve there.
- **Mains**: one main from each station to its receiving tank, sized for
  5 ft/s (the city's design criterion) unless the main is published (the
  Jollyville Transmission Main), and mains between the tanks of each zone.
  Routes are straight lines times 1.15; the mains between tanks are
  assumed, as only the zones' interconnection is published.
- **Demand**: the published maximum day (232 MGD) at 19 delivery points,
  one beside each tank, divided between zones in proportion to their
  storage, with one hourly pattern for all. Both are assumptions. Each tank
  floats on its delivery point through a fill line sized to lose 1 m at its
  peak hour swing.
- **Electricity**: each pump station and plant takes its electricity from
  the nearest Texas7k bus that carries load. The case is synthetic, so the
  bus stands in for the substation; the distance is recorded.

## Limits

- Not Austin Water's network: its mains, stations, set points and dispatch
  are not public. Flows follow an assumed plan.
- About 4,300 miles of mains reduce to a few dozen trunk mains; pressures
  at delivery points are about the tank level, not what customers see.
- Treatment and raw water pumping are not modelled: no public per-plant
  electricity figure was found.
- Storage without a public zone or position (Avery Ranch, Capital of
  Texas, Suntree, Pond Springs) and stations under 3,000 gpm are left out.
- The grade lines are from 1994 (see above).

## Results

`check.md` has the full report. In short: the demand matches the published
maximum day, the 24 hour simulation balances every hour with GGA alone in
about 2 ms, no tank reaches a limit, pressures and velocities stay in their
stated ranges, no plant exceeds its rated capacity, and no station exceeds
its 2026 firm capacity. Ullrich's medium service pumps carry more than
their 1994 firm capacity, a figure that predates the plant's 2006
expansion. The pumps draw about 11 MW, 0.015 % of the Texas7k case's load. A test
that holds the simulation to that (`crates/tellegen-water/tests/texas_network.rs`)
waits on the `texas-water-net/1-network` branch for the water solver.

## Precomputed day for the demo

`scripts/datasets/water-day.py` runs the network in EPANET 2.2 (through
WNTR) and writes `day.json`, which the demo reads without solving anything.
Its format is documented at the top of the script. It holds:

- the baseline day: each hour's total demand, lowest and highest junction
  pressure, tank levels, and the electricity of every pump, plant and grid
  bus (pump electricity is rho g q dh / eta at 75 % efficiency; treatment is
  not modelled for Texas, so plants count pumping only);
- for five delivery points across the network (Howard Lane, Jollyville,
  Four Points, East Austin, Davis Lane), the same day with a constant extra
  demand of 5,000, 10,000 and 20,000 m3/day, standing for a data center's
  cooling water, and the added electricity per m3 each hour;
- for every delivery point, the energy in each m3 delivered there over the
  day's mean flows (`delivered_kwh_per_m3`): the work of every pump on the
  water's way from the plants. This is the figure for a demand sustained
  over many days. On a single day the extra water comes mostly from storage
  (`storage_share`), so the same-day added electricity is small.
- for every delivery point, the same energy split by the grid bus of each
  pump and plant the water passes through (`delivered_by_bus`), which says
  where the added electricity of a sustained demand is drawn.

The candidate delivery points were chosen to span the network, not from any
data center plan.

### Solver note: pump schedules at the default tolerance

With the default options (tolerance 1e-10), `optimize_pump_schedule` takes
about 8 minutes under the flat tariff and gave no answer within 60 minutes
under the two-level tariff. With the tolerance at 1e-8, both solve in under
35 seconds (flat 34 s, two-level 23 s), and the flat schedule reaches the
same energy as the default run. The phase log in `check.md` shows the
pattern seen on the UAE network: the Scholtes continuation reaches a
violation of 1e-8 but is not accepted at 1e-10, the l1 penalty stage fails
in restoration, and only then does the exact product solve it. Run each
schedule on its own with

```sh
cargo run --release -p tellegen-water --features pounce --example texas_water_check -- \
  apps/web/static/examples/texas/water/texas-water.inp "two-level, tolerance 1e-8"
```

and merge the outputs into one file for `--check --result <file>`, which
reads the solver's output from that file instead of running it.

## Checked against EPANET 2.2 and WaterModels.jl

The network was solved three ways over the same 24 hours: by tellegen-water,
by EPANET 2.2 (through WNTR 1.5.0), and by WaterModels.jl 0.9.3 (its NC
formulation on Ipopt, all hours at once, pumps on the statuses EPANET
reports). `check.md` gives the largest and median differences in heads and
flows for each pair, the solve times, and the flags (negative pressures,
cut-off nodes, pumps off their curves, tanks at a limit), all read from
`scripts/datasets/texas-water-validation.json` by
`scripts/datasets/water-check-validation.py`. The tolerance is a largest
head difference of 0.05 m and a largest flow difference of 0.1 % of the
largest flow in the network, for every pair; all three pairs are well
inside it (heads within 1 cm, flows within 1.3 L/s of 4,230 L/s).

To repeat it, set up a Python 3.14 environment with `wntr` (re-sign its
EPANET library with `codesign` on Apple Silicon) and a Julia project with
`WaterModels`, `Ipopt` and `JSON`. Then run EPANET on the `.inp`, run
WaterModels.jl on EPANET's rewrite of it (WaterModels needs every option,
such as `Viscosity`, stated), and compare hourly heads and flows. Known
differences between the codes:

- WaterModels.jl 0.9.3 mis-reads a single-point pump curve (its curve
  fit takes a square root of a negative number); the curve has to be
  expanded to EPANET's three points before it is corrected.
- WaterModels.jl ignores minor losses, and uses a slightly different
  Hazen-Williams constant (10.674 against EPANET's 10.667).
- EPANET's minor loss constant assumes g = 32.2 ft/s², 0.08 % below
  tellegen-water's. This network has no minor losses.
