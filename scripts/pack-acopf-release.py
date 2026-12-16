#!/usr/bin/env python3
"""Validate and package a separate WASI reactor for a tagged release."""

import argparse
import hashlib
import json
import re
import runpy
import tomllib
from pathlib import Path

wasi_sources = runpy.run_path(str(Path(__file__).with_name("acopf-release.py")))["wasi_sources"]
third_party_notices = runpy.run_path(str(Path(__file__).with_name("third-party-notices.py")))["render"]
FILES = (
    "tellegen_acopf_wasi.wasm",
    "POUNCE-EPL-2.0.txt",
    "POUNCE-NOTICE.txt",
    "POUNCE-SOURCE.json",
)


WATER_FILES = (
    "tellegen_water_wasi.wasm",
    "POUNCE-WATER-EPL-2.0.txt",
    "POUNCE-WATER-NOTICE.txt",
    "POUNCE-WATER-SOURCE.json",
)


def package(source: Path, output: Path, tag: str, revision: str, reactor="acopf"):
    files = {"water": WATER_FILES, "acopf": FILES}[reactor]
    if not re.fullmatch(r"v\d+\.\d+\.\d+", tag):
        raise ValueError("expected a stable crate release tag")
    if not re.fullmatch(r"[0-9a-f]{40}", revision):
        raise ValueError("expected a full source revision")
    version = tomllib.loads((source / "crates/tellegen/Cargo.toml").read_text())["package"]["version"]
    if tag != f"v{version}":
        raise ValueError("tag does not match the source crate version")
    assets = source / f"target/experimental-{reactor}"
    manifest = json.loads((assets / "POUNCE-SOURCE.json").read_text())
    wasm = (assets / files[0]).read_bytes()
    if not wasm.startswith(b"\0asm\x01\0\0\0"):
        raise ValueError("asset is not a WebAssembly module")
    if manifest.get("development_only") is not False or manifest.get("tellegen_worktree_dirty", True) is not None:
        raise ValueError("only a clean release artifact may be distributed")
    if manifest.get("tellegen_source") != f"https://github.com/eigenergy/tellegen/tree/{revision}":
        raise ValueError("manifest names a different source revision")
    if (manifest.get("artifact_sha256") != hashlib.sha256(wasm).hexdigest()
            or manifest.get("artifact_bytes") != len(wasm)):
        raise ValueError("manifest does not match the reactor")
    expected = wasi_sources(source, reactor)
    if any(manifest.get(key) != value for key, value in expected.items()):
        raise ValueError("manifest does not match the locked reactor, license and source archives")
    if manifest.keys() != expected.keys() | {
        "development_only", "tellegen_worktree_dirty", "tellegen_source", "artifact_sha256", "artifact_bytes",
    }:
        raise ValueError("unexpected provenance fields")
    license_text = (assets / FILES[1]).read_bytes()
    notice = (assets / FILES[2]).read_bytes()
    if (license_text != (source / "licenses" / FILES[1]).read_bytes()
            or notice != (source / "licenses" / files[2]).read_bytes()):
        raise ValueError("license or notice does not match the released source")
    # Both web asset directories use the same basenames. A release puts
    # both sets in one directory, so keep the references in each notice valid.
    for index in [1, 3]:
        notice = notice.replace(FILES[index].encode(), files[index].encode())
    # Keep the original solver notice and seal the dependency texts with it.
    notice += b"\n\n" + third_party_notices(source, reactor)
    manifest.update({
        "release_tag": tag,
        "engine_version": json.loads((source / "packages/engine/package.json").read_text())["version"],
        "tellegen_source_archive": f"https://github.com/eigenergy/tellegen/archive/{revision}.tar.gz",
    })
    output.mkdir(parents=True, exist_ok=True)
    for name, data in zip(files[:3], (wasm, license_text, notice), strict=True):
        (output / name).write_bytes(data)
    (output / files[3]).write_text(json.dumps(manifest, indent=2) + "\n")
    sums = [f"{hashlib.sha256((output / name).read_bytes()).hexdigest()}  {name}\n" for name in files]
    (output / f"{reactor.upper()}-SHA256SUMS.txt").write_text("".join(sums))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source", required=True, type=Path)
    parser.add_argument("--output", required=True, type=Path)
    parser.add_argument("--tag", required=True)
    parser.add_argument("--revision", required=True)
    parser.add_argument("--reactor", choices=("acopf", "water"), default="acopf")
    args = parser.parse_args()
    package(args.source, args.output, args.tag, args.revision, args.reactor)
