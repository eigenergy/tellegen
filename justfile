# tellegen monorepo task runner — `just` lists recipes, `just ci` runs the gates.
#
# The Rust side is a Cargo workspace (crates/*). The JavaScript side is an npm
# workspace covering packages/*, apps/web and examples/*. This file is the
# single place that knows how the pieces fit together across the two languages.

# List recipes.
default:
    @just --list

# ---- Rust ----

# Run the workspace test suite (engine, adapters, benchmarks).
test:
    cargo test --workspace --exclude tellegen-py

# Format the whole workspace.
fmt:
    cargo fmt --all

# CI gate: fail if anything is unformatted.
fmt-check:
    cargo fmt --all --check

# CI gate: clippy with warnings denied on the shipping crates.
clippy:
    cargo clippy -p tellegen -p tellegen-synth -p tellegen-wasm -p tellegen-server -p tellegen-cli --all-targets -- -D warnings
    cargo clippy -p tellegen-wasm --all-targets --features conic,synth,rms,rms-experimental,powerio-collections,contingency -- -D warnings
    cargo clippy -p tellegen-py --no-deps --features extension-module -- -D warnings

# CI gate: licenses, advisories, bans, sources.
deny:
    cargo deny check

# CI gate: test the wasm adapter as it ships (`default = []`, so `test` skips it).
wasm-adapter-test:
    cargo test -p tellegen-wasm --features conic,synth,rms,rms-experimental,powerio-collections,contingency

# CI gate: POUNCE stays out of the ordinary wasm module and native adapters.
epl-guard:
    scripts/epl-guard.sh

# CI gate: every PowerIO crate resolves from one source: one checksummed
# crates.io release, or one git revision while a temporary [patch.crates-io]
# pin is in place (never a path override).
powerio-pin:
    python3 .github/scripts/powerio-pin.py

# CI gate: the multiconductor feature builds and passes on its own.
mc-pf-test:
    cargo test -p tellegen --no-default-features --features mc-pf

# CI gate: every shipping numerical feature and the frozen OPF references.
mc-opf-test:
    cargo test -p tellegen --features sensitivity,mc-pf,conic,acopf,mc-opf,ots,schema,distribution-opf --locked
    cargo test -p tellegen-acopf-wasi --features distribution-opf --locked
    cargo test -p tellegen --no-default-features --features mc-opf --locked
    cargo test -p tellegen-cli --features ots --locked
    cargo clippy -p tellegen --all-targets --features sensitivity,mc-pf,conic,acopf,mc-opf,ots,schema,distribution-opf --locked -- -D warnings
    cargo clippy -p tellegen-acopf-wasi --all-targets --features distribution-opf --locked -- -D warnings

# CI gate: the experimental water solvers. NC and NCD need the `pounce`
# feature (EPL-2.0, off by default); release mode because the benchmarks solve
# them on networks of a few hundred links.
water-test:
    cargo clippy -p tellegen-water -p tellegen-water-wasi --all-targets -- -D warnings
    cargo clippy -p tellegen-water -p tellegen-water-wasi --all-targets --features tellegen-water/schema,tellegen-water-wasi/pounce -- -D warnings
    cargo test --release -p tellegen-water -p tellegen-water-wasi --features tellegen-water-wasi/pounce --locked

# CI gate: the RMS dynamic simulation, both feature levels (neither is a
# default feature, so `test` skips it). The 20 s WECC 240 validation runs
# against PowerSimulationsDynamics.jl are ignored in the debug profile.
rms-test:
    cargo test -p tellegen --no-default-features --features rms
    cargo test -p tellegen --features rms-experimental
    cargo clippy -p tellegen --all-targets --features rms-experimental -- -D warnings

# CI gate: every RMS validation, the long WECC 240 runs included (release).
rms-validation:
    cargo test --release -p tellegen --features rms --test rms_psid_validation --test rms_physics --test rms_validation -- --include-ignored

# CI gate: the engine's conic path.
conic-test:
    cargo test -p tellegen --features conic

# Low-level smoke test for the opt-in EPL-2.0 nonlinear backend. The canonical
# AC OPF model and solve path have their own feature-gated regression tests.
acopf-probe:
    cargo run -p tellegen --example acopf_hs071_probe --features acopf --locked

# CI gate: the generated ~10,000-bus multiconductor session regression (#132).
# `--check` fails only on deterministic properties (warm/fresh agreement, one
# factorization, no network materialization per edit, payload budgets, a flat
# retained heap, the calibrated shape); timings are reported, never gated.
mc-pf-regression:
    cargo run -p benchmarks --profile release-py --bin mc-pf-session-bench -- --preset feeder-10k --check

# Generated multiconductor session benchmark: `just mc-pf-bench feeder-106k`.
# Presets: tiny, feeder-10k, feeder-106k, x300k, x650k; extra flags pass through.
mc-pf-bench preset="feeder-10k" *flags="":
    cargo run -p benchmarks --profile release-py --bin mc-pf-session-bench -- --preset {{preset}} {{flags}}

# CI gate: the crate packages as it would publish. The OpenDSS oracle
# regeneration stays CI-only (it clones BMOPFTools.jl and runs OpenDSS); the
# checked-in references are compared by `cargo test --workspace`.
crate-package:
    cargo package -p tellegen --locked --features sensitivity,mc-pf,conic,acopf,mc-opf,ots,schema

# ---- JavaScript workspace ----

# Build both wasm packages (core + sensitivity) into packages/engine.
wasm:
    npm run wasm

# Build the separate EPL AC OPF reactor and notices bundled by the website.
wasm-acopf:
    rustup target add wasm32-wasip1
    npm run wasm:acopf

# Build the optional water reactor for the worker integration tests.
wasm-water:
    rustup target add wasm32-wasip1
    npm run wasm:water

# CI gate: source manifests work in the Git-free container build context.
acopf-release-test:
    python3 scripts/test-acopf-release.py
    python3 scripts/test-pack-acopf-release.py

# Type-check the engine package.
engine-check:
    npm run check:engine

# Type-check the WebMCP package.
webmcp-check:
    npm run check:webmcp

# CI gate: the WebMCP package packs as it would publish.
webmcp-pack:
    npm run pack:webmcp

# Type-check and test the analytics package.
analytics-check:
    npm run check:analytics

# CI gate: the analytics package packs as it would publish.
analytics-pack:
    npm run pack:analytics

# Build the engine package.
engine-build:
    npm run build:engine

# Type-check the Svelte component package.
svelte-check:
    npm run check:svelte

# CI gate: unit tests for the Svelte package's api/color helpers.
svelte-test:
    npm run test:svelte

# Build the Svelte component package.
svelte-build:
    npm run build:svelte

# CI gate: install the packed tarballs into a temporary consumer and build it.
svelte-packed:
    npm run test:svelte-packed

# CI gate: both minimal downstream examples build against the workspace packages.
example-build:
    npm run build:example

# CI gate: the WebMCP challenge evidence harness.
evidence-test:
    npm run test:evidence

# CI gate: package-level import smoke test.
js-import:
    npm run test:import

# Build the demo with both reactors after wasm, wasm-acopf, wasm-water and engine-build.
web-build:
    TELLEGEN_WATER_ASSET=1 npm run build:web

# Type-check + svelte-check the web app.
web-check:
    npm run check:web

# CI gate: fail if the web app is unformatted.
web-lint:
    npm run lint:web

# CI gate: npm advisories, at the same severity CI fails on, with the same
# retry on registry errors.
audit:
    .github/scripts/npm-audit.sh

# CI gate: smoke-check the static build output.
web-smoke:
    TELLEGEN_WATER_ASSET=1 npm run smoke:web

# CI gate: browser coverage for the hosted demo local file flow.
web-browser:
    npm run test:browser

# Build wasm, the engine and the Svelte package, then `npm pack` both into
# `dest` for a downstream app to install from tarballs (`npm install
# ./dest/*.tgz`). Tarballs, not `npm link`: a linked Svelte 5 package resolves
# a second copy of svelte and deck.gl in the consumer and the map stays blank.
pack-local dest:
    npm run wasm
    npm run build:engine
    npm run build:svelte
    mkdir -p {{dest}}
    npm --workspace @tellegen/engine pack --pack-destination {{dest}}
    npm --workspace @tellegen/svelte pack --pack-destination {{dest}}

# ---- run locally ----

# Once, and after pulling: install, then build the wasm modules and the packages
# the demo imports. The AC OPF build needs Python 3.11 or later and takes the
# newest one it finds unless PYTHON names another.
dev-setup:
    #!/usr/bin/env bash
    set -euo pipefail
    npm ci
    npm run wasm
    rustup target add wasm32-wasip1
    for candidate in python3.14 python3.13 python3.12 python3.11 python3; do
        if command -v "$candidate" > /dev/null; then
            export PYTHON="${PYTHON:-$candidate}"
            break
        fi
    done
    npm run wasm:acopf
    npm run build:engine
    npm run build:webmcp
    npm run build:analytics
    npm run build:svelte

# Run the demo: the case server on :8000 and the app on http://localhost:5173.
# Ctrl-C stops both.
dev:
    #!/usr/bin/env bash
    set -euo pipefail
    TELLEGEN_ALLOW_FALLBACK=1 cargo run -p tellegen-server &
    server_pid=$!
    trap 'kill "$server_pid" 2>/dev/null || true; wait "$server_pid" 2>/dev/null || true' EXIT
    trap 'exit 130' INT
    trap 'exit 143' TERM
    npm --workspace tellegen-frontend run dev -- --port 5173 --strictPort

# ---- release ----

# Record an npm package change; commit the file it writes. The crate needs none.
changeset:
    npm run changeset

# What the next npm release would publish, and at which bump.
changeset-status:
    npx changeset status

# ---- aggregate ----

# Everything CI enforces locally, in order (gates-rust.yml, then gates-js.yml).
ci: powerio-pin fmt-check clippy deny epl-guard test mc-pf-test mc-opf-test water-test conic-test rms-test rms-validation acopf-probe wasm-adapter-test mc-pf-regression crate-package web-lint webmcp-check webmcp-pack analytics-check analytics-pack acopf-release-test wasm wasm-acopf wasm-water engine-check engine-build js-import svelte-check svelte-test web-check svelte-packed web-build example-build web-smoke web-browser evidence-test audit
