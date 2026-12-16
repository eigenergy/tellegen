# Plan radial distribution feeders along mapped streets

`tellegen_synth::distribution::plan` assigns customer buildings to stations and
routes a street tree for each feeder. The plan preserves source and customer
positions separately from their street taps. It omits off-road connections,
equipment, phases and voltage calculations.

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
