# Generate radial distribution feeders along mapped streets

`tellegen_synth::distribution::plan` assigns customer buildings to stations and
routes a street tree for each feeder. The plan preserves source and customer
positions separately from their street taps. Call `Plan::circuit` to connect the
station and buildings to the streets and assign conductors, transformers, phases
and loads. Each call builds one PowerIO `MulticonductorNetwork` in memory.

```rust
# extern crate tellegen_synth;
use tellegen_synth::{distribution::{plan, Plan, Request}, Region, SynthError};

fn routes(overpass: &str) -> Result<Plan, SynthError> {
    let request = Request {
        region: Region::bbox(-122.30, 37.85, -122.27, 37.88, "District"),
        seed: 73,
        settings: Default::default(),
    };
    plan(request, overpass, None)
}
```

For incremental work, call `Planner::new` with the same arguments. Each `step()` reads
inputs, assigns territories or routes one feeder. Inspect `stage()`, call `finish()`
to complete the plan or drop the session to cancel. Independent ChaCha8 streams seed
siting and sector rotation. Results repeat on the same build and platform.

## Supply a regional extract

Pass one Overpass JSON response or an array. Include `way[highway]` and closed
`way[building]` with `out geom`, plus optional `nwr[power=substation][voltage]`.
Repeated elements must agree. Footprint node lists must match the geometry and
close on the first ID. The planner rejects consecutive distinct road nodes at one
point and longitude jumps over 180° after centring on the region. Keep source
attribution and licence with derived outputs. Plans record the input SHA-256,
attribution, request, versions and IDs.

Customer and supplied station centres must fall inside the region. Missing centres
use mean way coordinates, counting the closing point once. Roads and synthetic sites
can extend beyond the boundary. Roads join at shared OSM nodes or, between ways
without references, at matching coordinates. The nearest planar projection splits
a street at a tap. A customer over 250 m from roads stops the run. The planner
counts and skips supplied sites over 1 km away or at occupied taps.

Substations contribute no demand. Floor area equals footprint area times
`building:levels` (one if absent or outside 1–200). Assumed peak demand is
50 W/m² for commercial, office and retail buildings, 75 for industrial buildings,
8 for garages, sheds and warehouses, and 25 otherwise.

## Assign capacity and route feeders

An optional PowerIO `BalancedNetwork` supplies in-service WGS84 buses from 30 to
below 100 kV. In-region candidates need unique IDs and take priority over OSM sites.
The plan hashes candidate rows in order using little-endian ID (u64), longitude,
latitude and base kV (f64). Supported primary voltages are 4.16, 12.47, 13.2 and
24.9 kV line to line. Sites without a supported tag use `primary_kv` (default 12.47).

Each street component with customers gets capacity at `station_kw` per site
(20,000 by default). On unserved streets, the planner samples a first site in
proportion to demand. Later sites favour distant taps. In descending demand order,
buildings take the nearest station with room. New sites use free connected vertices
closest to their intended taps. The planner fails if none remains. A rotated
angular sweep splits feeders at `feeder_kw` (default 5,000).
A building exceeding either capacity stops the run.

Mehlhorn’s Steiner approximation costs at most twice the optimum per feeder on
the weighted graph. Weights use lengths rounded to the nearest millimetre
(minimum one), discounted by 25% on arterials. Spans report physical metres
in parent-first order. Separate circuits may share streets. Customers at their
station tap need no street span. Supplied stations can remain idle.

Limits include 8 MiB of JSON, 50,000 elements, buses and initial street vertices
each, 10,000 buildings, 20 million projections, 512 stations and 512 feeders.
The sum of street vertices and spans times either station or feeder count must
stay within four million. Use smaller extracts when a limit is reached.

## Build and solve one feeder at a time

Use zero-based feeder indices. A loading of `1.0` gives the sum of customer peaks and
`0.3` gives 30% of each building’s peak. Values must be finite and in [0, 1].
Only load power and the loading metadata change. The generator checks the routed
tree, building references, peak total and station data before PowerIO checks the
typed circuit. Street lengths must match their endpoints within 1 mm. The same
250 m and 1 km attachment limits apply to imported plans, with 101 mm allowed for
snapping and rounding. Malformed feeders and unsupported ratings return an error.

Enable `tellegen-synth/distribution-pf` for the solve in this example. The
generator works with the package’s default features.

```rust
# extern crate powerio;
# extern crate tellegen;
# extern crate tellegen_synth;
use powerio::McAcPfInstance;
use tellegen::{solve_mc_ac_pf_instance, McPfOptions};
use tellegen_synth::distribution::Plan;

fn snapshots(plan: &Plan) -> Result<(), String> {
    for i in 0..plan.feeders.len() {
        for loading in [1.0, 0.3] {
            let network = plan.circuit(i, loading).map_err(|e| e.to_string())?;
            let instance = McAcPfInstance::from_network(network).map_err(|e| e.to_string())?;
            let result = solve_mc_ac_pf_instance(&instance, &McPfOptions::default())?;
            println!("{i} {loading} {} {:?}", result.converged, result.min_voltage_pu);
        }
    }
    Ok(())
}
```

For a reproducible example, use the synthetic Overpass input in
`crates/tellegen-synth/src/distribution/circuit/synthetic-streets.json` with
`Region::bbox(-0.1, -0.1, 0.1, 0.1, "streets")`, seed 73 and default settings.
Its 12 buildings share one feeder with 38 buses and six transformers.

### Apply hourly loads

`plan.snapshot(0, Demand::Hour(17))` gives the hour beginning at 17:00 local
clock time. Use `Demand` from `tellegen_synth::distribution`. Each load keeps
its phase, power factor and share of the building’s power. Its active and
reactive demand scale by the same factor. Equipment still uses the sum of
individual peaks. Each building exposes `load_class().profile()` in hour order
from 0 through 23.

The three profiles adapt Open Power System Data’s [2020-04-15 Household Data
release](https://data.open-power-system-data.org/household_data/2020-04-15/),
primary data from CoSSMic under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/).
Keep the attribution in network metadata and the [third-party notices](third-party-notices.md)
with derived data. Metered imports from southern Germany may reflect on-site
generation. These example profiles omit seasonality, weather, local calibration
and customer diversity within a class.

- Houses and apartments use a residential profile.
- Industrial buildings, factories and warehouses use industrial imports.
- Offices, commercial buildings, shops, schools and public buildings use the
  office profile. Other uses default to residential below 1,000 m² and office
  at or above that floor area.

To reproduce the constants, download `household_data_60min_singleindex.csv`
from the linked release. With Python 3.11 or later, run

```sh
python3 -I scripts/derive-distribution-profiles.py household_data_60min_singleindex.csv > hourly.rs
rustfmt --edition 2021 hourly.rs
cmp hourly.rs crates/tellegen-synth/src/distribution/profiles/hourly.rs
```

The script checks the input hash, differences successive cumulative kWh readings
during 2016 UTC and skips intervals with missing or flagged interpolated
endpoints. It averages by the start hour in CET/CEST and divides by the peak
hourly mean for each meter. It then averages the meters equally within a class,
normalizes the class peak to one and rounds to six decimal places.

### Primary and service connections

An ideal 60 Hz source fixes the station low side at 1 pu with phase angles
0°, −120° and 120°. A three-phase lead reaches the street if the site lies
off-road. The primary follows the street tree up to the transformer taps.
The exit with the highest peak phase current carries all three phases.
Elsewhere, a branch serving only one phase carries that phase and neutral.
Every bus has a WGS84 position. Terminal 4 is a physical neutral solidly
grounded at every bus. This fixes neutral voltage at zero and allows return
current through the ground reference. Each customer gets a separate drop, even
at the station tap. Off-road distances use great-circle metres.
Each line allows at least one metre of conductor for terminations. Its
`route_m` field preserves the original distance.

Up to six buildings share a transformer at the first tap along an unbranched
stretch of one street way. The group spans at most 60 m along the street
and totals at most 30 kW. Along each stretch the planner chooses the fewest
contiguous groups and minimizes their sum of squared peaks to give groups
similar total demand. The largest groups take the least loaded primary phase
first. A seeded ChaCha8 draw breaks ties.

A separate stream samples split groups without replacement. It moves up to
one in ten (rounded up) to a different phase if doing so brings the maximum
phase deviation from mean kW closer to a seeded 8–12% target. The balanced
and final choices appear on each transformer. This approximates current
unbalance at nominal voltage and a common power factor. A 5–15% head-current
unbalance may be impossible with few customers or only three-phase units.

Triplex secondaries follow
the street through intermediate waypoints. A primary and a secondary can
share the same route and remain electrically separate.

Each center-tapped transformer has a primary rated at the phase-to-neutral
voltage and two opposite 120 V coils connected 1–4 and 4–2. Each building
draws 35% and 25% on the respective legs and 40% across 1–2 at 240 V.
Buildings over 30 kW get individual grounded wye–wye units and balanced
480 V line-to-line service. All loads draw constant power at 0.95 lagging
power factor. PowerIO stores W and var per branch and nominal branch volts.

### Equipment assumptions and limits

Transformers have at least 20% headroom over the sum of individual peak
kVA, with no credit for different peak times. The assumed shipment mix
assigns 80% probability to the smallest qualifying size and 20% to the
next larger size when available. This is a synthetic prior. It provides
no estimate of actual shipments. Each transformer records the candidate
sizes and seeded draw. Split units range from 10 to 50 kVA and three-phase units
from 45 to 7,500 kVA. PowerIO’s OpenDSS center-tap example supplies winding
resistances of 0.6%, 1.2% and 1.2% on a common unit kVA base and pairwise
reactances of 2.04%, 2.04% and 1.36%. Each leg’s thermal rating is half the
unit kVA. The heavier leg supplies 55% of demand at nominal voltage, so its
margin can be smaller. Three-phase units use 0.2% and 0.3% resistance and 4%
reactance from PowerIO’s wye–wye example. Both use fixed unity taps and
omit core losses and magnetizing current.

Use the OpenDSS writer output directly. Changing an individual winding’s
kVA base without converting its resistance changes the physical model.
BMOPF carries the independent thermal limits for the two legs. Keep those
limits with the design when using OpenDSS.

Conductor data come from the IEEE13_Assets example in PowerIO’s
`line_impedance_from_conductors` tests. The trunk uses 730 A ACSR phases
and a 340 A neutral. Laterals and four-wire services use 340 A conductors.
Triplex uses 100 A copper with the spacing in PowerIO’s `glm_triplex_lines`
example. Four-wire service conductors form a 30 mm square. PowerIO’s
simplified Carson equations use 100 Ω m earth resistivity and retain
mutual impedances in Ω/m. Overhead lines include shunt charging in S/m at
each end. Short bundled services omit charging. Identical parallel runs
share current equally with no mutual coupling between runs. Sizing allows
20% current headroom and screens for 2% resistive drop per secondary span.
Six runs cover a 30 kW split service at 250 m. Lines needing more carry a
warning in `extras["synth"]["warning"]`. These runs model equivalent impedance
and capacity. Large or remote customers may need a closer transformer or
multiple services.

These are synthetic planning assumptions. Check convergence, the solved load
model, customer voltages and actual loading before using a case. A `Plan` holds the initial design. Use the checked session below to
revise it. Neither mode models upstream impedance or infers installed equipment. Keep the original plan for replay. The network and equipment
carry `extras["synth"]` with the design rule and its inputs, including building
indices and ways on loads. The station bus records source provenance. The
voltage source itself carries only its base kV and per-unit magnitude.

## Compare with OpenDSS

Run `python3 validation/mc-pf/feeder_oracle.py` with the pinned packages in
the script. CI uses the synthetic street extract at peak, 30% and zero demand
on one combined feeder, three separate feeders and a revised long feeder. The check runs the
PowerIO circuit and its coordinates unchanged through OpenDSS with controls
disabled. It compares every terminal voltage, currents summed at each device
port and total station injection against the native power flow. Maximum
permitted differences are 0.0001 V, 0.0001 A and 0.005 VA. It also checks line
and winding limits, phase connections, locations and customer voltages.

The Rust test reopens both formats through PowerIO and compares voltages at
every original terminal and total source injection with the same tolerances.
It also prepares the BMOPF optimal power flow model and tests direct BMOPF
import. Ordered two-terminal coils retain their signs, scalar taps and
winding ratings. The DSS reader can add internal source buses.

The generator supplies explicit DSS load thresholds of 0.5, 0.85 and 1.15 pu
for `Vlowpu`, `Vminpu` and `Vmaxpu`. Its native constant-power law and the
DSS continuation agree in the 0.85–1.15 pu band. Outside that band, expect
different behavior. The native OPF input keeps the constant-power law.

## Check the initial design

With the `distribution-pf` feature, call
`plan.check(feeder, Demand::Fraction(1.0))` at peak and repeat with
`Demand::Fraction(0.3)` at light load. The method verifies that the built
network is a single-source tree reaching every planned customer, then solves
with the original constant-power laws. Check `passed()` before treating a
reported operating point as feasible. A result includes convergence, the
load-law check, iteration count and physical current residual.

The ANSI C84.1 Range A planning screen uses 0.95–1.05 pu at service meters.
It checks 120 V legs and 240 V across the split, and each 480 V phase pair
and corresponding phase-to-neutral voltage. It does not certify compliance
over time or evaluate premises wiring. Thermal gates cover both ends of each
conductor including neutrals, and current and VA for each transformer coil.
A split winding uses its own hot terminal current. Its shared midpoint carries
the combined return. Reports identify the most heavily loaded equipment and
the minimum and maximum voltage pairs. For thermal ratios within 1e−10 on
the same side of a limit, the first device in network order breaks the tie.
Any overload takes precedence over a passing value.

Head-current unbalance is the largest absolute deviation from the mean of
the three source current magnitudes, divided by that mean and expressed as a
percentage. A zero mean has no reported percentage. The 5–15% target
describes a synthetic scenario and does not determine feasibility.


## Revise and qualify a feeder

Use `distribution::Session` with the `distribution-pf` feature. It owns the
same planner, then checks each feeder in turn. Each `step()` runs one planner
stage, routes one feeder or solves one operating point. Inspect `progress()`
for the next stage. Drop the session between steps to stop. Calling `finish()`
runs all remaining steps.

```rust
# extern crate tellegen_synth;
use tellegen_synth::{distribution::{Demand, Request, Session}, SynthError};

fn design(request: Request, overpass: &str) -> Result<(), SynthError> {
    let mut session = Session::new(request, overpass, None)?;
    let report = session.finish()?;
    for result in report.feeders {
        if result.passed {
            let net = session.snapshot(result.feeder, Demand::Fraction(1.0))?;
            println!("feeder {} has {} customers", result.feeder, result.customers);
            drop(net);
        } else {
            eprintln!("feeder {} stopped at {:?}", result.feeder, result.stopped);
        }
    }
    Ok(())
}
```

After a conductor overload, the session doubles that line’s parallel runs.
After a winding overload it tries the next transformer size. For low service
voltage it follows the worst meter back to the station, doubles the parallel
runs on that path and increases its transformer size if possible. It rebuilds
the electrical model after every change, including impedances, charging and
ratings. Peak and light load must both pass on the same revision.

A feeder gets at most three revisions. An unresolved violation, unsupported
change or failed power flow stops that feeder. The report preserves the
checks, each correction with its zero-based check index, and any stopping
reason. Only passing feeders can return a snapshot. The session retains the
plan and upgrades, rebuilding one requested feeder at a time. Check other
load fractions or local hours separately.

## Generate feeder modules from the command line

The distribution layer reads a request and a local Overpass extract. For the
synthetic street fixture, save this request as `region.json`.

```json
{
  "region": {
    "label": "District",
    "geometry": {
      "type": "Polygon",
      "coordinates": [[[-0.1,-0.1],[0.1,-0.1],[0.1,0.1],[-0.1,0.1],[-0.1,-0.1]]]
    }
  },
  "seed": 73,
  "settings": { "feeder_kw": 100 }
}
```

From the repository root, with `tellegen` on your path, run

```sh
tellegen generate --layer distribution --request region.json \
  --osm crates/tellegen-synth/src/distribution/circuit/synthetic-streets.json \
  --out district
tellegen solve-mc < district/feeder-0.pio.json
```

The three passing feeders produce `feeder-0.pio.json` through
`feeder-2.pio.json` and one `report.json`. The CLI writes peak snapshots,
refuses to replace existing output files and checks for cancellation between
stages. If a design fails, the command returns a nonzero exit status and
writes the report and only passing feeders. Malformed requests or extracts
stop before output.

To use station locations from a transmission generation, add
`--upstream network.pio.json`. Supply a PowerIO balanced network with WGS84
coordinates. The generator uses eligible buses for siting. It does not
couple the power flows or transfer operating voltages between networks.

## Generate and solve in a worker

Use the same request object as the CLI, with a nonnegative JavaScript
safe integer seed. Pass the Overpass response as UTF-8 JSON text or a
parsed object. The worker needs no network access for street data. If
available, pass `upstream` as the IR text of a balanced PowerIO network.

```ts
import {
  createDistributionSession,
  createMcPfSession,
  type DistributionRequest,
} from "@tellegen/engine";

async function solveFeeders(
  request: DistributionRequest,
  osm: string,
  signal: AbortSignal,
) {
  const session = await createDistributionSession(request, { osm, signal });
  try {
    while (!session.done) {
      console.log(session.progress);
      await session.advance();
    }
    const report = await session.report();
    for (const feeder of report.feeders) {
      if (!feeder.passed) continue;
      const input = await session.feeder(feeder.feeder);
      try {
        const pf = await createMcPfSession(input, {}, signal);
        try {
          console.log(pf.initialSummary);
        } finally {
          pf.free();
        }
      } finally {
        input.free();
      }
    }
    return report;
  } finally {
    session.free();
  }
}
```

The default demand is peak. For a different snapshot pass a second argument
such as `{ hour: 17 }` or `{ fraction: 0.3 }` to `feeder`. Each input owns its
PowerIO network independently of the generation session. Use
`await input.moduleJson()` to save the module. Free unused inputs before
requesting more to keep memory proportional to the active feeder.

Aborting the signal stops the session between stages. A running solve
finishes before the engine releases its state. Other sessions on that worker
remain live. When workers are unavailable, `hostKind` is `"direct"` and each
stage runs on the calling thread.
