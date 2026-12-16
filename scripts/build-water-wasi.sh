#!/usr/bin/env bash
# Build the water worker reactor and ship its own POUNCE source manifest.
set -euo pipefail

repo_root="$(cd "$(dirname "$0")/.." && pwd)"
asset_dir="$repo_root/target/experimental-water"

"${PYTHON:-python3}" "$repo_root/scripts/acopf-release.py"

# Speed over size, like the AC OPF module (`release-water` inherits
# `release-acopf`), with the same target-scoped SIMD flag.
# shellcheck source=scripts/wasi-flags.sh
source "$repo_root/scripts/wasi-flags.sh"
cargo build \
  --manifest-path "$repo_root/Cargo.toml" \
  --locked \
  --profile release-water \
  --target wasm32-wasip1 \
  -p tellegen-water-wasi \
  --features pounce

mkdir -p "$asset_dir"
install -m 0644 \
  "${CARGO_TARGET_DIR:-$repo_root/target}/wasm32-wasip1/release-water/tellegen_water_wasi.wasm" \
  "$asset_dir/tellegen_water_wasi.wasm"

install -m 0644 "$repo_root/licenses/POUNCE-EPL-2.0.txt" "$asset_dir/POUNCE-EPL-2.0.txt"
install -m 0644 "$repo_root/licenses/POUNCE-WATER-NOTICE.txt" "$asset_dir/POUNCE-NOTICE.txt"
"${PYTHON:-python3}" "$repo_root/scripts/acopf-release.py" \
  --asset "$asset_dir/tellegen_water_wasi.wasm"

echo "built water asset: $asset_dir/tellegen_water_wasi.wasm"
