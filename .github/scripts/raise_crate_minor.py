#!/usr/bin/env python3
"""Raise release-plz's crate version to the minor that a breaking commit needs.

release-plz picks the next version from the commits it reaches by walking the
crate's history one commit at a time: from each commit it checks out, it takes
the second entry of `git log -- crates/tellegen`. That follows one parent of a
merge, chosen by date. When a pull request branch merges main shortly before
it lands, the walk goes back along main and never visits the branch's own
commits. A `feat!:` or `fix!:` commit there never reaches release-plz, and it
proposes a patch.

validate-version-changes.py reads every commit since the previous tag and
rejects that patch. This script reads the same commits. When they hold a
breaking change and release-plz proposed the next patch, it moves the engine
manifest, the engine's Cargo.lock record and release-plz's changelog heading
to the next minor, and writes nothing else.

Run it after `release-plz update` and before write-crate-changelog.py and
sync_python_version.py, which take the version from the engine manifest.
"""

from __future__ import annotations

import re
import subprocess
from pathlib import Path

from release_io import commit_messages, is_breaking
from sync_python_version import (
    ENGINE_MANIFEST,
    LOCKFILE,
    fail,
    lock_package,
    package_version,
    parse_toml,
    read_regular,
    replace_manifest_version,
    replace_version_field,
)

CHANGELOG = Path("crates/tellegen/CHANGELOG.md")


def git(*args: str) -> str:
    return subprocess.check_output(["git", *args]).decode()


def breaking_since(version: str) -> bool:
    tag = f"v{version}"
    if not git("tag", "--list", tag, "--merged", "HEAD").strip():
        fail(f"cannot read the release history without the reachable tag {tag}")
    commits = commit_messages(f"refs/tags/{tag}..HEAD", str(ENGINE_MANIFEST.parent))
    return any(is_breaking(subject, body) for _, subject, body in commits)


def following(version: str) -> tuple[str, str]:
    """The next patch and the next minor of a stable 0.x version."""
    match = re.fullmatch(r"0\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)", version)
    if match is None:
        fail(f"a breaking release needs a stable 0.x base, not {version}")
    minor, patch = int(match[1]), int(match[2])
    return f"0.{minor}.{patch + 1}", f"0.{minor + 1}.0"


def raise_lock(lock: str, version: str) -> str:
    blocks = list(re.finditer(r"(?ms)^\[\[package\]\]\n.*?(?=^\[\[package\]\]|\Z)", lock))
    matches = [
        block for block in blocks
        if parse_toml(block.group())["package"][0].get("name") == "tellegen"
    ]
    if len(matches) != 1:
        fail("cannot locate exactly one engine lock record")
    block = matches[0]
    return lock[:block.start()] + replace_version_field(block.group(), version) + lock[block.end():]


def raise_heading(changelog: str, proposed: str, version: str) -> str:
    # release-plz writes `## [0.9.2](<repo>/compare/v0.9.1...v0.9.2) - <date>`.
    heading = re.compile(rf"(?m)^## \[{re.escape(proposed)}\](?P<rest>[^\n]*)$")
    found = heading.findall(changelog)
    if len(found) != 1:
        fail(f"expected one changelog section for {proposed}, found {len(found)}")
    return heading.sub(
        lambda match: f"## [{version}]"
        + match.group("rest").replace(f"...v{proposed})", f"...v{version})"),
        changelog,
    )


def main() -> None:
    old = package_version(git("show", f"HEAD:{ENGINE_MANIFEST}"), "tellegen")
    engine = read_regular(ENGINE_MANIFEST)
    proposed = package_version(engine, "tellegen")
    if proposed == old or not breaking_since(old):
        return
    patch, minor = following(old)
    if proposed == minor:
        return
    if proposed != patch:
        fail(f"release-plz proposed tellegen {proposed}; expected {patch} or {minor}")

    lock = read_regular(LOCKFILE)
    if lock_package(lock, "tellegen").get("version") != proposed:
        fail("release-plz must update the engine lock record with the manifest")
    updated_engine = replace_manifest_version(engine, minor)
    updated_lock = raise_lock(lock, minor)
    updated_log = raise_heading(read_regular(CHANGELOG), proposed, minor)
    # Check every prospective file before writing any of them.
    if package_version(updated_engine, "tellegen") != minor:
        fail("the raised engine manifest does not carry the new version")
    if lock_package(updated_lock, "tellegen").get("version") != minor:
        fail("the raised lock record does not carry the new version")
    ENGINE_MANIFEST.write_text(updated_engine)
    LOCKFILE.write_text(updated_lock)
    CHANGELOG.write_text(updated_log)
    print(f"raised tellegen {proposed} to {minor} for a breaking change since v{old}")


if __name__ == "__main__":
    main()
