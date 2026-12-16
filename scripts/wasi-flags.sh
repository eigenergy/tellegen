#!/usr/bin/env bash
# Common flags for the two separately distributed WASI reactors.
# Keep build-machine paths out of panic locations embedded in the module.
# Encoded flags retain paths containing spaces as one rustc argument.
: "${repo_root:?set repo_root before sourcing the WASI build flags}"
flags=()
if [[ -n "${CARGO_ENCODED_RUSTFLAGS:-}" ]]; then
  IFS=$'\x1f' read -ra flags <<< "$CARGO_ENCODED_RUSTFLAGS"
else
  read -ra flags <<< "${RUSTFLAGS:-${CARGO_TARGET_WASM32_WASIP1_RUSTFLAGS:-}}"
fi
flags+=("-C" "target-feature=+simd128"
  "--remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo"
  "--remap-path-prefix=$repo_root=/tellegen"
  "--remap-path-prefix=${CARGO_TARGET_DIR:-$repo_root/target}=/target")
export CARGO_ENCODED_RUSTFLAGS
CARGO_ENCODED_RUSTFLAGS=$(IFS=$'\x1f'; echo "${flags[*]}")
