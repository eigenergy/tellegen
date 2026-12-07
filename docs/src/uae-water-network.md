# UAE synthetic trunk water network

**Synthetic trunk network, not the operators' model.** Use that label
wherever the network is shown.

`apps/web/static/examples/uae/water/` holds an EPANET network of the United
Arab Emirates' main water transmission, built from public descriptions so
that a water solver can run beside the UAE grid case.
It is a synthetic trunk network built from public data, not the operators'
model: no utility publishes its network, and nothing here comes from
TRANSCO, DEWA, SEWA or Etihad Water and Electricity beyond what they have
said in public.

| File | Content |
|---|---|
| `uae-water.inp` | EPANET 2.2, SI (ML/d, m, mm), Hazen-Williams, longitude and latitude in `[COORDINATES]` and `[VERTICES]` |
| `uae-water.geo.json` | Sources, tanks, pumps, delivery points and mains for the map, as a PowerIO geographic layer |
| `uae-water-power.json` | The bus that supplies each pump and plant, each plant's electricity per m3, the delivery points where a data center can draw water, and the nearest delivery point to every bus |
| `provenance.json` | Every source with its quote, every assumption, and the hashes of the inputs, script and outputs |
| `check.md` | The check report: totals against published figures, the 24 hour simulation, pump electricity, pump schedules, and the comparison with EPANET 2.2 and WaterModels.jl |
| `day.json` | A precomputed 24 hour EPANET 2.2 run for the demo: electricity by pump, desalination plant and grid bus each hour, demand, pressures, tank levels, and the energy per m3 of added demand at each delivery point |

## Building it

```sh
node scripts/datasets/uae-water.mjs            # rebuild from the recorded inputs (offline)
node scripts/datasets/uae-water.mjs --check    # and solve it, writing check.md (needs cargo)
node scripts/datasets/uae-water.mjs --fetch    # sample elevations for new points first
python3 scripts/datasets/water-day.py uae      # day.json (needs wntr)
python3 scripts/datasets/water-check-validation.py uae  # the comparison section of check.md
```

`--check` runs tellegen-water's `uae_water_check` example, which waits with
the water solver on the `uae-water-net/1-network` branch (commit
`6c950c09`) until that solver is merged.

`scripts/datasets/uae-water-source.json` holds every place, main, tank,
delivery point and assumption, each with its source and quote or marked as
assumed. The plants and buses come from the UAE grid case at the commit
recorded there, checked against their hashes. Elevations are SRTM 90 m
through OpenTopoData, cached in `uae-water-elevation.json` so that the build
is deterministic. The method follows Frederik Geth's
[water-network-tracing](https://github.com/frederikgeth/water-network-tracing)
(MIT): fixed-head sources, single-point pump curves, Hazen-Williams C from
material and age (its rule and table), elevations from a public DEM, demand
calibrated to published totals, and a sanity report. That project traces
distribution networks from utility GIS layers; none are public for the UAE,
so this network is built at trunk level from published descriptions instead.

## What it holds

- **Sources**: the ten desalination plants of the grid case's `plants.json`
  at their positions, each a fixed head at its product water level. The
  flow plan runs EWEC's plants at about 75 % of capacity and Jebel Ali at
  the DEWA peak; the check confirms no plant exceeds its capacity.
- **Mains** with a primary public source: Shuweihat to Mirfa to Mussafah
  (two 1,600 mm ductile iron pipes, 250 km; ABB and Saint-Gobain), phase 2
  of the Fujairah system (Technip), the Fujairah to Al Ain line with its
  Dhaid link, the Liwa reserve's 160 km recovery main (closed), and one of
  the three DEWA and TRANSCO interconnections (closed, location assumed).
- **Mains whose sizes are assumptions**: Shuweihat to Sila (110 km), the
  Mussafah to Al Ain scheme through Shubaishi (1.6 m), Mussafah to Al
  Wathba (1.2 m, 28 km), the F2 line's 64 inch diameter and 131 km length,
  and Al Hayer to Al Wathba (64 inch, 130 km). Their figures were reported
  only in paywalled trade press; no primary public source was found, so the
  source file marks each as assumed and cites nothing for it. The tank
  volumes at Al Ain South West and Um Ghafa are assumed the same way.
  Other mains (from Taweelah, Umm Al Nar and Jebel Ali, and to Madinat
  Zayed, Al Dhannah and Fujairah city) are assumed; their existence follows
  from the plants supplying the regions, their routes and sizes do not.
- **Routes** are straight lines between named waypoints; where a length is
  published, the legs are scaled to it, otherwise the drawn length is
  multiplied by 1.15. Unpublished diameters are sized for 1.5 m/s.
- **Pumps** have single-point curves at their main's design flow and the
  head that carries it to the next station; rises over 150 m are split
  between booster stations.
- **Tanks** at stations and delivery points, 6 m deep. Um Ghafa and Al Ain
  South West have assumed volumes (see above); the others hold 0.811 days of
  throughput, TRANSCO's published ratio of storage to peak supply.
- **Demand** at 16 delivery points, calibrated to EWEC's 2026 peak forecast
  by region (Abu Dhabi, Al Ain, Al Dhafra, and its supply to Etihad WE and
  SEWA) and DEWA's 2025 peak of 487 million imperial gallons. How a region
  divides between its delivery points, and the hourly pattern, are
  assumptions.

## Limits

- Not the operators' network: their mains, stations, set points and
  dispatch are not public. Flows on the mains follow an assumed plan.
- SEWA's and Etihad Water and Electricity's own plants and networks are not
  in the power case, so Sharjah and the northern emirates appear only
  through EWEC's supply to them.
- Pressures are solved at nodes only. The drawn routes cross ground above
  the design grade at a few dozen points (`check.md` lists them), because
  real routes follow terrain the straight lines do not.
- The Liwa reserve is a fixed head with no limit on its volume.

## Results

`check.md` has the full report. In short: regional demand matches the
published figures to within 0.5 %, the 24 hour simulation balances every
hour with GGA alone in a few milliseconds, pressures and velocities stay in
their stated ranges, no plant exceeds its capacity, and the pump schedules
solve. A test that holds the simulation to that
(`crates/tellegen-water/tests/uae_network.rs`) waits with the water solver.

## Precomputed day for the demo

`scripts/datasets/water-day.py uae` writes `day.json` in the same format as
the [Texas network's](texas-water-network.md#precomputed-day-for-the-demo):
the baseline day's electricity by pump, desalination plant and grid bus each
hour, demand, pressures and tank levels; the same day with 5,000, 10,000 and
20,000 m3/day added at five delivery points (Mussafah, Al Wathba, Al Ain,
Jebel Ali, Al Dhannah, chosen to span the network, not from any data center
plan); and for every delivery point the energy in each m3 delivered there
(`delivered_kwh_per_m3`), which here includes each plant's electricity per
m3 from the power case's plants.json as well as pumping.

## Checked against EPANET 2.2 and WaterModels.jl

The network was solved over the same 24 hours by tellegen-water, EPANET 2.2
(through WNTR 1.5.0) and WaterModels.jl 0.9.3 (NC on Ipopt). WaterModels.jl
ignores minor losses; on the network as it is it stopped at its iteration
limit, so the three-way comparison runs on a copy with each minor loss
folded into a lower Hazen-Williams C, and EPANET and tellegen-water are also
compared on the network as it is. `check.md` gives the differences, the
tolerance (largest head difference 0.05 m, largest flow difference 0.1 % of
the largest flow), the solve times and the flags, read from
`scripts/datasets/uae-water-validation.json` by
`scripts/datasets/water-check-validation.py`. The tools and the known
differences between the codes are described on the
[Texas page](texas-water-network.md#checked-against-epanet-22-and-watermodelsjl).

### Solver note: the flat-tariff schedule

Under a flat tariff with the default options (tolerance 1e-10),
`optimize_pump_schedule` on this network takes about ten minutes, against
about ten seconds under the two-level tariff. The phase log in `check.md`
shows why: the Scholtes continuation reaches its answer within about a
minute, but POUNCE's driver rejects it as not stationary (residual 2.8e-10,
just above the tolerance), and the ℓ1 penalty stage then spends about nine
minutes before failing in restoration; the exact product finally solves it.
With the tolerance at 1e-8 the continuation's answer is accepted in about
9 seconds, and the exact product alone solves in about 17 seconds, both to
the same energy. The network's size is not the cause, so it was not
simplified. To reproduce:

```sh
cargo run --release -p tellegen-water --features pounce --example uae_water_check -- \
  apps/web/static/examples/uae/water/uae-water.inp flat
```

Cut into its Fujairah or Dubai parts the network schedules in about a
second under the same flat tariff, so the case needs the coupled network.
