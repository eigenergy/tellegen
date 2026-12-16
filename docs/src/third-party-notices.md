# Third Party Notices

This page records attribution sources for the repository and public demo. It
does not replace the license metadata in `Cargo.lock`, `package-lock.json`, or
the source distributions for each dependency.

## Project Code

The project, including the Rust crates and the npm packages
`@tellegen/engine` and `@tellegen/svelte`, is MIT licensed. See `LICENSE`.

The engine uses the W space SOCWR formulation as implemented in PowerModels.jl
as a formulation reference. PowerModels.jl is BSD 3-Clause licensed. The
tellegen implementation is independent.

## Direct Software Dependencies

Rust dependencies are resolved by Cargo and governed by `deny.toml`. Direct
runtime dependencies include `powerio`, `clarabel`, `faer`, `num-complex`,
`serde`, `serde_json`, `wasm-bindgen`, `console_error_panic_hook`, `axum`,
`tokio`, `tokio-stream`, `tower-http`, `tracing`, and `tracing-subscriber`.

The web app dependencies are resolved by npm. Direct dependencies include
SvelteKit, Svelte, Vite, TypeScript, deck.gl, MapLibre GL JS, Prettier,
`@fontsource-variable/ibm-plex-sans`, `@fontsource/ibm-plex-sans-condensed`, and
KaTeX (MIT), whose stylesheet and fonts `@tellegen/svelte` bundles for the
Learn more panel, and `uqr` (MIT), which draws the QR code on the UAE slides.

The repository does not modify or vendor those dependency sources. License and
notice files from dependencies are distributed through their normal package
archives.

### Optional POUNCE backend

The non-default native `tellegen/acopf` feature depends on
[POUNCE](https://github.com/jkitchin/pounce), a pure-Rust nonlinear solver
licensed under EPL-2.0. `Cargo.lock` records its exact crates.io versions and checksums.
The wheel on PyPI enables `tellegen/ots`, which uses this backend for
nonlinear AC dispatch and feasibility restoration. Its `licenses/` directory
contains the EPL-2.0 license and `POUNCE-PYTHON-NOTICE.txt`, with a source
archive URL and SHA-256 checksum for each linked POUNCE crate. After updating
POUNCE, run `python scripts/acopf-release.py --write-python-notice`.

The website serves the [AC OPF and water reactors](deployment.md#release-architecture-separate-ac-opf-download)
under `/experimental-acopf/` and `/experimental-water/`. Each directory
includes the license, notice and `POUNCE-SOURCE.json`.
The default Rust engine, ordinary npm packages, native server, and default CLI
build omit this backend. `scripts/epl-guard.sh` checks their dependency trees.

Before any binary containing POUNCE is distributed, the release owner must
approve the EPL-2.0 obligations, ship the POUNCE license and notices, and state
where the corresponding POUNCE source can be obtained. This repository does
not modify POUNCE. The current dependency exception records a review boundary;
it is not release approval.

## Populated Places

The synthetic grid generator ships `crates/tellegen-synth/data/populated_places.json`
(copied into `@tellegen/engine` as `data/populated_places.json`): name,
longitude, latitude, population and country of every place of 5,000 people
or more in GeoNames' `cities5000` dump, derived by
`scripts/derive-populated-places.py` from `cities5000.txt` and
`countryInfo.txt`, whose SHA-256 the table records. GeoNames data is
licensed under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)
([geonames.org](https://www.geonames.org/)): the table was trimmed to those
five fields and rounded to three decimals, so changes were made, and
anything that redistributes a generated grid or the table must credit
GeoNames. Earlier releases shipped Natural Earth's populated places instead.

It also ships `crates/tellegen-synth/data/national_demand.json`, compiled
into the engine: each country's annual electricity demand and population,
derived by `scripts/derive-national-demand.py` from Our World in Data's
energy dataset ([github.com/owid/energy-data](https://github.com/owid/energy-data)),
whose `electricity_demand` column comes from Ember's Yearly Electricity Data.
Ember, _Yearly Electricity Data_, and Our World in Data, _Energy dataset_, are
licensed under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/); the
table keeps each country's latest year, so changes were made. The
`population` column is Our World in Data's population series, compiled from
the sources listed at
[ourworldindata.org/population-sources](https://ourworldindata.org/population-sources)
and subject to their terms. The table records the SHA-256 of the CSV it was
derived from.

`crates/tellegen-synth/data/country_areas.json`, also compiled into the
engine, gives each country's area, measured by
`scripts/derive-country-areas.py` from Natural Earth's 1:50m admin-0
countries (public domain). `crates/tellegen-synth/data/voltage_ladders.json`
lists national transmission voltage levels with the operator, regulator and
standards documents each entry was taken from; it copies no dataset.

## Hourly distribution demand profiles

Open Power System Data. 2020. [Data Package Household Data. Version
2020-04-15](https://data.open-power-system-data.org/household_data/2020-04-15/).
Primary data from CoSSMic, licensed under
[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). Tellegen differences
2016 cumulative readings, averages the changes by local hour and normalizes
them to peak for three example classes. Retain this attribution when sharing
the profiles or adaptations.

## Demo Case Data

The demo data is staged by the operator and is not vendored in this repository.

ACTIVSg synthetic grids come from the Texas A&M Electric Grid Test Case
Repository. The case file headers request this citation:

> A. B. Birchfield, T. Xu, K. M. Gegner, K. S. Shetye, and T. J. Overbye, "Grid
> Structural Characteristics as Validation Criteria for Synthetic Networks,"
> IEEE Transactions on Power Systems, 2017.

CATS comes from the WISPO POP CATS California Test System repository and is BSD
3 Clause licensed in that repository. The source repository requests this
citation:

> S. Taylor, A. Rangarajan, N. Rhodes, J. Snodgrass, B. C. Lesieutre, and L. A.
> Roald, "California Test System (CATS): A Geographically Accurate Test System
> Based on the California Grid," IEEE Transactions on Energy Markets, Policy and
> Regulation, vol. 2, no. 1, pp. 107-118, 2024.
> doi:10.1109/TEMPR.2023.3338568.

The Texas7k distribution example, `texas7k-p1uhs0_1247`, is derived from the
SMART-DS synthetic distribution substation `p1uhs0_1247` that the
[Texas7k combined transmission and distribution dataset page](https://electricgrids.engr.tamu.edu/texas7k-td/)
identifies. The Open Energy Data Initiative publishes it under the
[Creative Commons Attribution 3.0 United States](https://creativecommons.org/licenses/by/3.0/us/)
license (CC BY 3.0 US). The source page requests this citation:

> C. Mateo, F. Postigo, T. Elgindy, A. Birchfield, P. Duenas, B. Palmintier,
> N. Panossian, T. Gomez, F. de Cuadra, T. Overbye, F. Safdarian, and D.
> Wallison, "Building and validating a large-scale combined transmission &
> distribution synthetic electricity system of Texas," International Journal
> of Electrical Power and Energy Systems, vol. 159, Aug. 2024.

The demo uses a modified version. Frederik Geth converted the OpenDSS source
to a fixed nominal-load power-flow snapshot in
[BMOPFDraftData](https://github.com/frederikgeth/BMOPFDraftData): regulator
taps are solved and frozen, disabled switches are excluded, and transformers
and tap-dependent impedances use equivalent conventions. The hosted bundle
then keeps only the main energized island, removing two unsupplied line
sections (five buses, three lines, three line codes and five coordinate
features). For storage it shares identical line-code records, keeps their
source labels in a source information sidecar, and drops duplicate GeoJSON bus points
and default constant-power load labels. No electrical value or coordinate is
rounded. The staged bundle carries `License.md` and `SOURCE_NOTICE.md` with the
full attribution and list of changes. No endorsement by the original authors
is implied.

Embedded fallback cases are from PGLib OPF and are used only when
`TELLEGEN_ALLOW_FALLBACK=1` is set. PGLib OPF data is CC BY 4.0; the PGLib
software is MIT licensed.

## RMS Dynamic Models and Validation Data

The RMS dynamic simulation (`crates/tellegen/src/rms`) translates the device
equations, network formulation and PSS/E parameter mapping of
[PowerSimulationsDynamics.jl](https://github.com/NREL-Sienna/PowerSimulationsDynamics.jl)
v0.16.2 and [PowerSystems.jl](https://github.com/NREL-Sienna/PowerSystems.jl)
v5.12 into Rust, the WECC generic renewable plant (`REGCA1`, `REECB1`,
`REPCA1`) included. Both are BSD 3-Clause licensed by Alliance for Sustainable
Energy, LLC and The Regents of the University of California: PowerSimulationsDynamics.jl
Copyright (c) 2020, 2023 (`crates/tellegen/licenses/PowerSimulationsDynamics.jl-LICENSE`),
PowerSystems.jl Copyright (c) 2018, 2023 (`crates/tellegen/licenses/PowerSystems.jl-LICENSE`), shipped with the crate.
The WECC 240-bus case under `crates/tellegen/tests/data/rms_examples/wecc240`
is copied from that package's `test/data_tests` directory under the same
license, with the bus coordinates of
[eudoxys/wecc240](https://github.com/eudoxys/wecc240) (MIT,
`LICENSE-wecc240-coordinates`); its `psid_reference.json` holds output of
PowerSimulationsDynamics.jl and the load values of the WECC 240 system of
PowerSystemCaseBuilder.jl (BSD 3-Clause, `LICENSE-PowerSystemCaseBuilder.jl`).
The crates.io archive and compiled binaries exclude this test data. The hosted web app serves `case.raw`, `case.dyr`,
`case.geo.csv` and their licence files as its dynamics demo, with
`case-validation.raw`, the same raw file with the PowerSystemCaseBuilder.jl
load values of the validation study, written at build time. Please cite:

> J. D. Lara, R. Henriquez-Auba, M. Bossart, D. S. Callaway, and C. Barrows,
> "PowerSimulationsDynamics.jl -- An Open Source Modeling Package for Modern
> Power Systems with Inverter-Based Resources," arXiv:2308.02921, 2023.

No other case is distributed with tellegen. Tests that use further cases read
them from a data folder outside this repository and are skipped where it is
absent; see `crates/tellegen/tests/data/rms_examples/README.md`.

## Maps

The web app's basemap comes from one of two providers, depending on whether
the deployment has a CARTO basemap key. CARTO's terms ask for one; keys come
from [carto.com/basemaps/apikey](https://carto.com/basemaps/apikey).

- With a key, the basemap is CARTO's vector basemap (`basemaps.cartocdn.com`),
  with OpenStreetMap data, and [OpenFreeMap](https://openfreemap.org/) is the
  fallback.
- Without a key, OpenFreeMap serves it (styles, vector tiles, fonts and
  sprites from `tiles.openfreemap.org`), and the keyless CARTO style is the
  fallback.

OpenFreeMap's style and tile schema are [OpenMapTiles](https://openmaptiles.org/)
(BSD 3-Clause for the schema, CC BY 4.0 for the design), and the map data is
© [OpenStreetMap](https://www.openstreetmap.org/copyright) contributors under
the ODbL. The app modifies the OpenFreeMap styles when it renders them: road
lines start at zoom 8, and in the dark theme water, waterways and land fills
are recoloured.

The attribution control shows the credits of whichever provider is on screen
and cannot be switched off. Keep it visible in any hosted demo or derivative
deployment.

## OpenStreetMap Mode

A grid generated with `source: "osm"` contains data derived from
OpenStreetMap, © [OpenStreetMap](https://www.openstreetmap.org/copyright)
contributors, available under the Open Database License (ODbL) 1.0. Check the
ODbL's attribution and share-alike terms before redistributing such a module
or its exports.
