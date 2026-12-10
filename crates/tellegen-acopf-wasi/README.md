# Experimental AC OPF WASI adapter

`npm run wasm:acopf` writes `tellegen_acopf_wasi.wasm` under
`target/experimental-acopf/`. The hosted demo includes it at
`/experimental-acopf/tellegen_acopf_wasi.wasm`. Set
`PUBLIC_TELLEGEN_ACOPF_WASM_URL` to use a different URL.

The crate is inert in default workspace builds. Build or test the reactor with
`cargo build -p tellegen-acopf-wasi --features acopf --target wasm32-wasip1`
or `cargo test -p tellegen-acopf-wasi --features acopf`. Keep explicit AC OPF
builds separate from shipping-adapter builds: Cargo unifies dependency features
across packages selected in the same invocation.

The WebAssembly file includes EPL-2.0 POUNCE code. The build places the
license, notice, and `POUNCE-SOURCE.json` beside it. The manifest identifies
the linked crate sources and the built file by checksum. The demo includes
these files, and each stable release also provides a checksum list. The build
and source checks require Python 3.11+ (set `PYTHON` if needed). See the
[AC OPF release instructions](../../docs/src/deployment.md#release-architecture-separate-ac-opf-download).
