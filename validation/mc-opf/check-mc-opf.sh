#!/usr/bin/env bash
# Test committed Tellegen against the PowerIO locked in Cargo.lock by default. An
# optional companion checkout is patched only in a temporary archive, never in
# Cargo.lock.
set -euo pipefail
if [[ $# -gt 1 ]]; then
    echo "Usage: $0 [/path/to/powerio-companion]" >&2
    exit 2
fi
tellegen_checkout=$(cd "$(dirname "$0")/../.." && pwd)
scratch=$(mktemp -d "${TMPDIR:-/tmp}/tellegen-mc-opf.XXXXXX")
trap 'rm -rf "$scratch"' EXIT
git -C "$tellegen_checkout" archive HEAD | tar -x -C "$scratch"
if [[ $# == 1 ]]; then
    powerio_checkout=$(cd "$1" && pwd)
fi
cd "$scratch"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$tellegen_checkout/target/mc-opf-review}"
cargo_args=(--locked)
if [[ $# == 1 ]]; then
    # Select the same components as the PowerIO Candidate workflow. A path
    # patch can silently go unused when the locked version wins resolution.
    python3 - "$powerio_checkout" <<'PATCHES'
import json
import runpy
import subprocess
import sys
from pathlib import Path

root = Path(sys.argv[1])
pin = runpy.run_path(".github/scripts/powerio-pin.py")
version, crates = pin["candidate_configuration"](root / "Cargo.toml")
config = Path("powerio-local.toml")
config.write_text("[patch.crates-io]\n" + "".join(
    f"{crate} = {{ path = {json.dumps(str(root / crate))} }}\n" for crate in crates))
packages = [arg for crate in crates for arg in ("-p", crate)]
subprocess.run(["cargo", "update", *packages, "--config", str(config)], check=True)
locked = pin["read_toml"](Path("Cargo.lock"))["package"]
for crate in crates:
    matches = [p for p in locked if p["name"] == crate]
    if len(matches) != 1 or matches[0]["version"] != version or "source" in matches[0]:
        raise SystemExit(f"expected exactly one local {crate} {version} in the temporary lockfile")
PATCHES
    cargo_args+=(--config "$scratch/powerio-local.toml")
fi
cargo test -p tellegen --features sensitivity,mc-pf,conic,acopf,mc-opf,schema "${cargo_args[@]}"
cargo test -p tellegen --no-default-features --features mc-opf "${cargo_args[@]}"
cargo clippy -p tellegen --features sensitivity,mc-pf,conic,acopf,mc-opf,schema --all-targets "${cargo_args[@]}" -- -D warnings
cargo clippy -p tellegen --no-default-features --features mc-opf --all-targets "${cargo_args[@]}" -- -D warnings
