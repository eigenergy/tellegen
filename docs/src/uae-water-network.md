# UAE synthetic trunk water network

**Synthetic trunk network, not the operators' model.** Use that label
wherever the network is shown.

`apps/web/static/examples/uae/water/` holds an EPANET network of the United
Arab Emirates' main water transmission, built from public descriptions so
that the [water solver](water-networks.md) can run beside the UAE grid case.
It is an approximation: no utility publishes its network, and nothing here
comes from TRANSCO, DEWA, SEWA or Etihad Water and Electricity beyond what
they have said in public.

| File | Content |
|---|---|
| `uae-water.inp` | EPANET 2.2, SI (ML/d, m, mm), Hazen-Williams, longitude and latitude in `[COORDINATES]` and `[VERTICES]` |
| `uae-water.geo.json` | Sources, tanks, pumps, delivery points and mains for the map, as a PowerIO geographic layer |
| `uae-water-power.json` | The bus that supplies each pump and plant, each plant's electricity per m3, the delivery points where a data center can draw water, and the nearest delivery point to every bus |
| `provenance.json` | Every source with its quote, every assumption, and the hashes of the inputs, script and outputs |
| `check.md` | The check report: totals against published figures, the 24 hour simulation, pump electricity and pump schedules |

## Building it

```sh
node scripts/datasets/uae-water.mjs            # rebuild from the recorded inputs (offline)
node scripts/datasets/uae-water.mjs --check    # and solve it, writing check.md (needs cargo)
node scripts/datasets/uae-water.mjs --fetch    # sample elevations for new points first
```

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
- **Mains** with a published source: Shuweihat to Mirfa to Mussafah (two
  1,600 mm pipes, 250 km), Shuweihat to Sila (110 km), the Mussafah to Al
  Ain scheme (Mussafah, Shubaishi, Al Ain South West, Um Ghafa, 1.6 m), Mussafah to
  Al Wathba (1.2 m, 28 km), Fujairah F2 to Al Hayer (64 inch, 131 km), the
  Fujairah to Al Ain line with its Dhaid link, Al Hayer to Al Wahda (64
  inch, 130 km), the Liwa reserve's 160 km recovery main (closed), and one
  of the three DEWA and TRANSCO interconnections (closed, location
  assumed). Other mains (from Taweelah, Umm Al Nar and Jebel Ali, and to
  Madinat Zayed, Al Dhannah and Fujairah city) are assumed; their
  existence follows from the plants supplying the regions, their routes and
  sizes do not.
- **Routes** are straight lines between named waypoints; where a length is
  published, the legs are scaled to it, otherwise the drawn length is
  multiplied by 1.15. Unpublished diameters are sized for 1.5 m/s.
- **Pumps** have single-point curves at their main's design flow and the
  head that carries it to the next station; rises over 150 m are split
  between booster stations.
- **Tanks** at stations and delivery points, 6 m deep. Um Ghafa and Al Ain
  South West have their published volumes; the others hold 0.811 days of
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
solve. `crates/tellegen-water/tests/uae_network.rs` holds the simulation to
that in CI.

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
