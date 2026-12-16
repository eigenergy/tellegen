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
`building:levels` (one if absent or outside 1–200). Assumed coincident demand is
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

Use zero-based feeder indices. A loading of `1.0` gives the coincident peak and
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
and totals at most 30 kW. The largest groups take the least loaded primary
phase first. A seeded ChaCha8 draw breaks ties. Triplex secondaries follow
the street through intermediate waypoints. A primary and a secondary can
share the same route and remain electrically separate.

Each center-tapped transformer has a primary rated at the phase-to-neutral
voltage and two opposite 120 V coils connected 1–4 and 4–2. Each building
draws 35% and 25% on the respective legs and 40% across 1–2 at 240 V.
Buildings over 30 kW get individual grounded wye–wye units and balanced
480 V line-to-line service. All loads draw constant power at 0.95 lagging
power factor. PowerIO stores W and var per branch and nominal branch volts.

### Equipment assumptions and limits

The generator selects the smallest listed transformer with 20% headroom
over total peak kVA. Split units range from 10 to 50 kVA and three-phase units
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
simplified Carson equations use 100 Ω·m earth resistivity and retain
mutual impedances in Ω/m. Overhead lines include shunt charging in S/m at
each end. Short bundled services omit charging. Identical parallel runs
share current equally with no mutual coupling between runs. Sizing allows
20% current headroom and screens for 2% resistive drop per secondary span.
Six runs cover a 30 kW split service at 250 m. Lines needing more carry a
warning in `extras["synth"]["warning"]`. These runs model equivalent impedance
and capacity. Large or remote customers may need a closer transformer or
multiple services.

These are synthetic planning assumptions. Check convergence, the solved load
model, customer voltages and actual loading before using a case. The generator
does not calibrate the feeder, model upstream impedance or infer installed
equipment. Keep the original plan for replay. The network and equipment
carry `extras["synth"]` with the design rule and its inputs, including building
indices and ways on loads. The station bus records source provenance. The
voltage source itself carries only its base kV and per-unit magnitude.
