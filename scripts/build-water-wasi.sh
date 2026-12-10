#!/usr/bin/env bash
# Build the experimental water reactor (tellegen-water-wasi) for the browser's
# water worker. It links the same POUNCE crates as the AC OPF asset, so it is
# verified and annotated the same way: the POUNCE pins are checked, and the
# EPL-2.0 license, a water notice (distribution not yet approved), and a
# POUNCE-SOURCE.json provenance manifest are written beside it.
set -euo pipefail

repo_root="$(cd "$(dirname "$0")/.." && pwd)"
asset_dir="$repo_root/target/experimental-water"

"${PYTHON:-python3}" "$repo_root/scripts/acopf-release.py"

# Speed over size, like the AC OPF module (`release-water` inherits
# `release-acopf`), with the same target-scoped SIMD flag.
CARGO_TARGET_WASM32_WASIP1_RUSTFLAGS="${CARGO_TARGET_WASM32_WASIP1_RUSTFLAGS:-} -C target-feature=+simd128" \
cargo build \
  --manifest-path "$repo_root/Cargo.toml" \
  --locked \
  --profile release-water \
  --target wasm32-wasip1 \
  -p tellegen-water-wasi \
  --features pounce

mkdir -p "$asset_dir"
install -m 0644 \
  "$repo_root/target/wasm32-wasip1/release-water/tellegen_water_wasi.wasm" \
  "$asset_dir/tellegen_water_wasi.wasm"

install -m 0644 "$repo_root/licenses/POUNCE-EPL-2.0.txt" "$asset_dir/POUNCE-EPL-2.0.txt"
install -m 0644 "$repo_root/licenses/POUNCE-WATER-NOTICE.txt" "$asset_dir/POUNCE-NOTICE.txt"
# Development only until its distribution is approved, whatever the build.
"${PYTHON:-python3}" "$repo_root/scripts/acopf-release.py" --development-only \
  --asset "$asset_dir/tellegen_water_wasi.wasm"

echo "built water asset: $asset_dir/tellegen_water_wasi.wasm"
