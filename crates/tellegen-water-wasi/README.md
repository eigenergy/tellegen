# Experimental water WASI adapter

Run `npm run wasm:water` to build the water reactor under
`target/experimental-water/`. The browser engine loads it on demand in a
dedicated worker. Each operation gets fresh linear memory, so a trap or
cancellation cannot leave solver state for the next request.

Build or test the reactor with
`cargo build -p tellegen-water-wasi --features pounce --profile release-water --target wasm32-wasip1`
or `cargo test -p tellegen-water-wasi --features pounce`. Without the `pounce`
feature it links no POUNCE, and NC, NCD and pump schedules return an error.

The worker supplies the WASI clock that POUNCE needs. It checks for water
ABI 1 and the nonlinear solver before accepting a request.

## Release files

Build the tagged source archive with `TELLEGEN_SOURCE_REVISION` set to its
full commit SHA. Run `python3 scripts/pack-acopf-release.py --reactor water`
with `--source`, `--output`, `--tag` and `--revision`. Keep these files together
outside the npm packages.

- `tellegen_water_wasi.wasm`
- `POUNCE-WATER-EPL-2.0.txt`
- `POUNCE-WATER-NOTICE.txt`
- `POUNCE-WATER-SOURCE.json`
- `WATER-SHA256SUMS.txt`

The web build stores the notices and manifest in the reactor's own directory
without the `WATER-` qualifier. Run `just epl-guard` to compare the source
list with the resolved dependencies for each WASI target.
