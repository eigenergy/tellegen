# Experimental water WASI adapter

`npm run wasm:water` writes `tellegen_water_wasi.wasm` under
`target/experimental-water/`, with the POUNCE EPL-2.0 license, its notice,
and a `POUNCE-SOURCE.json` provenance manifest (the same checks and files as
the AC OPF asset). The browser engine loads it in a dedicated water worker
(`packages/engine/src/water.ts`); the shipping wasm-bindgen adapter does not
include it.

Build or test the reactor with
`cargo build -p tellegen-water-wasi --features pounce --profile release-water --target wasm32-wasip1`
or `cargo test -p tellegen-water-wasi --features pounce`. Without the `pounce`
feature it links no POUNCE, and NC, NCD and pump schedules return an error.

It is a WASI reactor rather than a wasm-bindgen module because POUNCE reads
the standard library clock, which `wasm32-unknown-unknown` does not provide;
the worker's WASI host (shared with the AC OPF worker) supplies
`clock_time_get` from `performance.now()`.

The asset contains EPL-2.0 POUNCE code. Unlike the AC OPF asset, its
distribution has not been approved: its notice
(`licenses/POUNCE-WATER-NOTICE.txt`) says so, and it is for development
builds until the release owner approves it.
