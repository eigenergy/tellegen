#!/usr/bin/env python3
"""Fail closed unless a version generator changed only release outputs."""

from __future__ import annotations

import json
import os
import re
import stat
import subprocess
import sys
import textwrap
from pathlib import Path
from typing import NoReturn

from release_io import commit_messages, is_breaking
from sync_python_version import (
    ENGINE_MANIFEST,
    LOCKFILE,
    PYTHON_MANIFEST,
    check_lock_versions,
    package_version,
    parse_toml,
    read_regular,
    replace_manifest_version,
)

PRE_STATE = ".changeset/pre.json"
CHANGESET = re.compile(r"\.changeset/([A-Za-z0-9_-]+)\.md")
PRE_CHANGESET = re.compile(r"\.changeset/pre/([A-Za-z0-9_-]+)\.md")
DELETED = {" D", "D "}
# A changeset moved in pre mode is untracked when the version patch job sees
# it, intent-to-add while that job seals the patch, and staged once the
# version pull request job has applied it.
ADDED = {"??", " A", "A "}
PUBLISHED = {f"packages/{name}" for name in ("engine", "svelte", "webmcp", "analytics")}
CONSUMERS = {"apps/web", "examples/browser-minimal", "examples/svelte-minimal"}
API_TYPES = "packages/engine/src/generated/api-types.ts"
CRATE_LOG = "crates/tellegen/CHANGELOG.md"
PACKAGE_MANIFESTS = {f"{folder}/package.json" for folder in PUBLISHED}
NPM_FILES = (
    PACKAGE_MANIFESTS | {"package-lock.json", API_TYPES}
    | {f"{folder}/package.json" for folder in CONSUMERS}
    | {f"{folder}/CHANGELOG.md" for folder in PUBLISHED}
)
CRATE_FILES = {CRATE_LOG, str(LOCKFILE), str(ENGINE_MANIFEST), str(PYTHON_MANIFEST)}


def fail(message: str) -> "NoReturn":
    raise SystemExit(message)


def status_entries() -> list[tuple[str, str]]:
    # Without --no-renames, a staged move into .changeset/pre/ is one rename
    # entry carrying two paths.
    output = subprocess.check_output(
        [
            "git",
            "status",
            "--porcelain=v1",
            "-z",
            "--untracked-files=all",
            "--no-renames",
        ]
    )
    entries: list[tuple[str, str]] = []
    for raw in output.split(b"\0"):
        if not raw:
            continue
        if len(raw) < 4 or raw[2:3] != b" ":
            fail("unexpected git status entry")
        try:
            status = raw[:2].decode("ascii")
            path = os.fsdecode(raw[3:])
        except UnicodeError as error:
            fail(f"invalid git status entry: {error}")
        entries.append((status, path))
    return entries


def require_regular_nonexecutable(path: str) -> None:
    try:
        mode = os.lstat(path).st_mode
    except OSError as error:
        fail(f"cannot inspect generated file {path}: {error}")
    if not stat.S_ISREG(mode):
        fail(f"generated path is not a regular file: {path}")
    if mode & 0o111:
        fail(f"generated file became executable: {path}")


def committed(path: str) -> bytes | None:
    if not subprocess.check_output(["git", "ls-tree", "-z", "HEAD", "--", path]):
        return None
    return subprocess.check_output(["git", "show", f"HEAD:{path}"])


def original(path: str) -> str:
    raw = committed(path)
    if raw is None:
        fail(f"missing release input at HEAD: {path}")
    try:
        return raw.decode("utf-8")
    except UnicodeError as error:
        fail(f"cannot read the committed {path}: {error}")


def committed_pre_mode() -> str | None:
    """`pre` or `exit` while Changesets prerelease mode is committed.

    Read from HEAD: the generator could rewrite the working tree copy.
    """
    raw = committed(PRE_STATE)
    if raw is None:
        return None
    try:
        state = json.loads(raw)
    except ValueError as error:
        fail(f"cannot parse committed {PRE_STATE}: {error}")
    if not isinstance(state, dict) or state.get("mode") not in {"pre", "exit"}:
        fail(f"committed {PRE_STATE} is neither in pre nor in exit mode")
    # The tag names the prerelease and the npm dist-tag it publishes under.
    tag = state.get("tag")
    if not isinstance(tag, str) or not tag or tag == "latest":
        fail(f"committed {PRE_STATE} needs a prerelease tag other than latest")
    return state["mode"]


def validate_npm(entries: list[tuple[str, str]]) -> None:
    # Changesets can rewrite dependency ranges in the three ignored workspace
    # consumers while leaving their versions alone.
    # In pre mode, Changesets 3 leaves pre.json alone and moves each consumed
    # changeset into .changeset/pre/ unchanged, so that exiting can still
    # release it. Exiting removes pre.json and everything in .changeset/pre/.
    pre_mode = committed_pre_mode()
    changed_manifests: set[str] = set()
    deleted_changesets: set[str] = set()
    moved_changesets: set[str] = set()
    deleted_pre_changesets = 0
    deleted_pre_state = False

    for status, path in entries:
        if path in NPM_FILES:
            if status not in {" M", "M "}:
                fail(f"unexpected status for generated file {path}: {status!r}")
            require_regular_nonexecutable(path)
            if path in PACKAGE_MANIFESTS:
                changed_manifests.add(path)
            continue
        match = CHANGESET.fullmatch(path)
        if match:
            if path == ".changeset/README.md" or status not in DELETED:
                fail(f"unexpected changeset change {path}: {status!r}")
            deleted_changesets.add(match[1])
            continue
        match = PRE_CHANGESET.fullmatch(path)
        if match and pre_mode == "pre" and status in ADDED:
            require_regular_nonexecutable(path)
            with open(path, "rb") as moved:
                if moved.read() != committed(f".changeset/{match[1]}.md"):
                    fail(f"pre mode changed or invented a changeset: {path}")
            moved_changesets.add(match[1])
            continue
        if match and pre_mode == "exit" and status in DELETED:
            deleted_pre_changesets += 1
            continue
        if path == PRE_STATE and pre_mode == "exit" and status in DELETED:
            deleted_pre_state = True
            continue
        fail(f"npm versioning changed an unapproved path: {path} ({status!r})")

    if not changed_manifests:
        fail("npm versioning did not change a package manifest")
    if pre_mode == "pre" and moved_changesets != deleted_changesets:
        fail("pre mode did not move every consumed changeset into .changeset/pre/")
    if pre_mode == "exit" and not deleted_pre_state:
        fail(f"exiting pre mode did not remove {PRE_STATE}")
    if not deleted_changesets and deleted_pre_changesets == 0:
        fail("npm versioning did not consume a changeset")


def validate_crate(entries: list[tuple[str, str]]) -> None:
    changelog = {CRATE_LOG}
    bump = changelog | {str(LOCKFILE), str(ENGINE_MANIFEST)}
    # After release-plz bumps the engine, sync_python_version.py moves the
    # wheel onto the same version, unless the wheel already carries it.
    synchronized = bump | {str(PYTHON_MANIFEST)}
    actual = {path for _, path in entries}
    # A version already raised by hand on main (above the crates.io release)
    # leaves release-plz only the changelog to write.
    if actual not in (changelog, bump, synchronized):
        fail(
            "crate versioning changed the wrong paths: "
            f"expected {sorted(bump)!r}, optionally {str(PYTHON_MANIFEST)!r}, "
            f"or only the changelog; got {sorted(actual)!r}"
        )
    for status, path in entries:
        if status not in {" M", "M "}:
            fail(f"unexpected status for generated file {path}: {status!r}")
        require_regular_nonexecutable(path)

    # Whichever paths changed, both manifests and both lock entries end on
    # the engine's version.
    engine_version = package_version(read_regular(ENGINE_MANIFEST), "tellegen")
    wheel = read_regular(PYTHON_MANIFEST)
    if package_version(wheel, "tellegen-py") != engine_version:
        fail("the wheel version does not match the engine")
    check_lock_versions(read_regular(LOCKFILE), engine_version)
    if str(PYTHON_MANIFEST) in actual:
        # A fourth path is not permission to change Python dependencies, build
        # settings, or comments. Check the exact version-only edit against the
        # checkout base, both before sealing and after applying the staged patch.
        original_text = original(str(PYTHON_MANIFEST))
        package_version(original_text, "tellegen-py")
        if wheel != replace_manifest_version(original_text, engine_version):
            fail("crate versioning may only synchronize the Python package version")


def next_version(
    version: str, mode: str | None = None, tag: str = "", *, minor: bool = False
) -> str:
    # Changesets increments the patch once on entry, then only the prerelease
    # counter. Exiting removes that suffix without advancing the patch again.
    number = r"(0|[1-9][0-9]*)"
    stable, separator, suffix = version.partition("-")
    if not re.fullmatch(r"\.".join([number] * 3), stable):
        fail(f"invalid base version: {version}")
    if minor:
        if mode or separator or not stable.startswith("0."):
            fail("minor releases require a stable 0.x base")
        return f"0.{int(stable.split('.')[1]) + 1}.0"
    counter = 0
    if separator:
        match = re.fullmatch(re.escape(tag) + r"\." + number, suffix)
        if not mode or not match:
            fail(f"unexpected prerelease version: {version}")
        counter = int(match[1]) + 1
    else:
        prefix, patch = stable.rsplit(".", 1)
        stable = f"{prefix}.{int(patch) + 1}"
    return f"{stable}-{tag}.{counter}" if mode == "pre" else stable


def check_changelog(path: str, version: str) -> None:
    header, *history = re.split(r"(?m)^## ", original(path))
    new_header, *sections = re.split(r"(?m)^## ", read_regular(Path(path)))
    # release-plz also refreshes the introduction from the committed config.
    if path == CRATE_LOG and new_header.strip() != header.strip():
        header = parse_toml(original("release-plz.toml"))["changelog"]["header"]
    if (
        header.strip() != new_header.strip()
        or len(sections) != len(history) + 1
        or sections[1:] != history
    ):
        fail(f"expected just one new changelog section in {path}")
    heading, _, body = sections[0].partition("\n")
    linked = rf"\[{re.escape(version)}\](?:\([^\n]*\))?(?: - \d{{4}}-\d{{2}}-\d{{2}})?"
    if not body.strip() or not (
        heading == version or path == CRATE_LOG and re.fullmatch(linked, heading)
    ):
        fail(f"expected changelog notes for {version} in {path}")


def breaking_crate_change(version: str) -> bool:
    # Derive intent from the same commits on generation and on replay of an
    # older proposal. Neither the proposed version nor its changelog is input.
    tag = f"v{version}"
    if not subprocess.check_output(["git", "tag", "--list", tag, "--merged", "HEAD"]):
        fail(f"cannot verify release history without reachable tag {tag}")
    commits = commit_messages(f"refs/tags/{tag}..HEAD", str(ENGINE_MANIFEST.parent))
    return any(is_breaking(subject, body) for _, subject, body in commits)


def check_crate_version(*, changed: bool = True) -> None:
    base = original(str(ENGINE_MANIFEST))
    old = package_version(base, "tellegen")
    minor = breaking_crate_change(old)
    if not changed:
        if minor:
            fail("combined release omitted a breaking Rust change")
        return
    new = next_version(old, minor=minor)
    if package_version(original(str(PYTHON_MANIFEST)), "tellegen-py") != old:
        fail("the wheel and engine must start on the same version")
    if read_regular(ENGINE_MANIFEST) != replace_manifest_version(base, new):
        fail(f"expected only a tellegen version bump to {new}")
    # validate_crate checks the wheel edit and both resulting local records.
    lock = original(str(LOCKFILE))
    check_lock_versions(lock, old)
    for name in ("tellegen", "tellegen-py"):
        record = f'name = "{name}"\nversion = '
        lock = lock.replace(f'{record}"{old}"', f'{record}"{new}"', 1)
    if read_regular(LOCKFILE) != lock:
        fail("Cargo.lock may only update the two local package versions")
    check_changelog(CRATE_LOG, new)


def changeset_targets(entries: list[tuple[str, str]], mode: str | None) -> dict[str, str]:
    tracked = subprocess.check_output(
        ["git", "ls-tree", "-r", "--name-only", "-z", "HEAD", "--", ".changeset"]
    )
    directories = {".changeset"}
    if mode == "exit":
        directories.add(".changeset/pre")
    pending = set()
    for raw in tracked.split(b"\0"):
        path = Path(os.fsdecode(raw))
        if (
            str(path.parent) in directories and path.suffix == ".md"
            and not path.name.startswith(".") and path.name.lower() != "readme.md"
            and path.name not in {"AGENTS.md", "CLAUDE.md", "GEMINI.md"}
        ):
            pending.add(str(path))
    if pending != {path for status, path in entries if status in DELETED and path.endswith(".md")}:
        fail("combined release must consume every pending changeset")
    targets: dict[str, str] = {}
    for path in sorted(pending):
        front = re.match(r"---\n(.+?)\n---\n", original(path), re.S)
        if not front:
            fail(f"missing changeset front matter in {path}")
        # A note introduced by a merge can lack a discoverable creation
        # commit. Changesets accepts explicit attribution under the "_" key.
        releases, marker, attribution = front[1].partition("\n_:\n")
        if marker:
            credit = re.fullmatch(r"  pr: ([1-9][0-9]{0,9})\n  commit: ([0-9a-f]{40})", attribution)
            # GitHub takes an Int. YAML must read the commit as a string.
            if (
                not credit or int(credit[1]) > 2**31 - 1
                or re.fullmatch(r"[0-9]+(?:e[0-9]+)?", credit[2])
            ):
                fail(f"invalid changeset attribution in {path}")
        else:
            releases = textwrap.dedent(releases)
        seen = set()
        for line in releases.split("\n"):
            match = re.fullmatch(r"""(["'])(@tellegen/[a-z]+)\1[ \t]*:[ \t]+(patch|minor)[ \t]*""", line)
            if not match or match[2] in seen:
                fail(f"expected a unique patch or minor changeset target in {path}")
            name, bump = match[2], match[3]
            seen.add(name)
            if name not in targets or bump == "minor":
                targets[name] = bump
    return targets


def parse_json(text: str) -> dict:
    def unique(pairs):
        result = dict(pairs)
        if len(result) != len(pairs):
            fail("duplicate JSON key in release file")
        return result

    try:
        return json.loads(text, object_pairs_hook=unique)
    except ValueError as error:
        fail(f"invalid release JSON: {error}")


def check_json(path: str, expected: dict) -> None:
    # Serialization also distinguishes booleans from integers and preserves
    # key order (significant in conditional package exports).
    if json.dumps(parse_json(read_regular(Path(path)))) != json.dumps(expected):
        fail(f"unexpected release edits in {path}")


def internal_ranges(manifest: dict, names: set[str]):
    for field in ("dependencies", "peerDependencies", "optionalDependencies", "devDependencies"):
        for name, value in manifest.get(field, {}).items():
            if name in names:
                yield field, name, value


def compatible(value: str, new: str) -> bool:
    # A caret accepts stable patches except at 0.0.x. Prereleases require
    # dependents to opt in to the same major.minor.patch series.
    if not value.startswith(("^", "~")):
        return new == value
    base, _, pre = value[1:].partition("-")
    stable = new.partition("-")[0]
    if "-" in new:
        return bool(pre) and base == stable
    parts = 2 if value.startswith("~") or base.startswith("0.") else 1
    if value.startswith("^0.0."):
        parts = 3
    return base.split(".")[:parts] == stable.split(".")[:parts]


def check_types(old: str, new: str) -> None:
    line = f'export const ENGINE_VERSION = "{old}" as const;'
    expected, count = re.subn(
        rf"(?m)^{re.escape(line)}$", line.replace(old, new), original(API_TYPES)
    )
    if count != 1 or read_regular(Path(API_TYPES)) != expected:
        fail(f"expected only the new ENGINE_VERSION in {API_TYPES}")


def check_npm_versions(paths: set[str], targets: dict[str, str], mode: str | None) -> None:
    tag = parse_json(original(PRE_STATE))["tag"] if mode else ""
    if mode and not re.fullmatch("[A-Za-z][A-Za-z0-9-]*", tag):
        fail(f"unsupported prerelease tag in {PRE_STATE}")
    lock = parse_json(original("package-lock.json"))
    manifests = {}
    published = {}
    for folder in sorted(PUBLISHED | CONSUMERS):
        raw = committed(f"{folder}/package.json")
        if raw is None:
            continue
        manifest = manifests[folder] = parse_json(raw.decode())
        name = manifest["name"]
        if folder in PUBLISHED:
            if name != "@tellegen/" + Path(folder).name:
                fail(f"unexpected published package in {folder}")
            published[name] = manifest

    # Mirror Changesets' out-of-range dependent patches. The web app and
    # examples receive range edits only, never a release of their own.
    versions = {}
    while targets:
        name, bump = targets.popitem()
        if name not in published:
            fail(f"unknown changeset target: {name}")
        versions[name] = next_version(published[name]["version"], mode, tag, minor=bump == "minor")
        for consumer, manifest in published.items():
            if consumer in versions:
                continue
            for field, _, value in internal_ranges(manifest, {name}):
                if field != "devDependencies" and not compatible(value, versions[name]):
                    targets.setdefault(consumer, "patch")

    # Changesets 3 promotes remaining prereleases *after* walking the
    # dependency graph. It edits an ignored app only if that walk reached it.
    visited = set(versions)
    if mode == "exit":
        for name, manifest in published.items():
            if name not in versions and "-" in manifest["version"]:
                versions[name] = next_version(manifest["version"], mode, tag)

    expected = {"package-lock.json"}
    for folder, manifest in manifests.items():
        name, old = manifest["name"], manifest["version"]
        entry = lock["packages"].get(folder, {})
        if entry.get("name") != name or entry.get("version") != old:
            fail(f"inconsistent workspace lock entry for {folder}")
        if name in versions:
            log = f"{folder}/CHANGELOG.md"
            expected.update({log, f"{folder}/package.json"})
            check_changelog(log, versions[name])
            manifest["version"] = entry["version"] = versions[name]
            if name == "@tellegen/engine":
                expected.add(API_TYPES)
                check_types(old, versions[name])
        rewrite = name in versions or (
            folder in CONSUMERS and any(internal_ranges(manifest, visited))
        )
        for field, target, value in internal_ranges(manifest, set(published)):
            if entry.get(field, {}).get(target) != value:
                fail(f"inconsistent workspace range for {target} in {folder}")
            if target in versions and rewrite:
                prefix = value[0] if value.startswith(("^", "~")) else ""
                manifest[field][target] = entry[field][target] = prefix + versions[target]
                expected.add(f"{folder}/package.json")
        check_json(f"{folder}/package.json", manifest)
    check_json("package-lock.json", lock)
    if expected != paths:
        fail(f"npm release has missing or unexpected outputs: {sorted(expected ^ paths)}")


def validate_combined(entries: list[tuple[str, str]]) -> None:
    if not entries:
        fail("combined release produced no changes")
    crate = [(s, p) for s, p in entries if p.startswith("crates/") or p == str(LOCKFILE)]
    npm = [entry for entry in entries if entry not in crate]
    if crate:
        validate_crate(crate)
    check_crate_version(changed=bool(crate))
    mode = committed_pre_mode()
    targets = changeset_targets(npm, mode)
    if npm:
        validate_npm(npm)
        check_npm_versions({p for _, p in npm if not p.startswith(".changeset/")}, targets, mode)
    validate_index()


def validate_index() -> None:
    # Check paths and both file modes before writing any staged edit to disk.
    # The executable bit in the index can differ from the worktree's.
    staged = subprocess.check_output(["git", "diff", "--cached", "--raw", "-z", "--no-renames"])
    fields = staged.split(b"\0")[:-1]
    for record, raw in zip(fields[::2], fields[1::2], strict=True):
        old, new = record[1:].split()[:2]
        if {old, new} - {b"100644", b"000000"}:
            fail("unexpected staged release file mode")
        path = os.fsdecode(raw)
        if (path not in NPM_FILES | CRATE_FILES | {PRE_STATE}
                and not CHANGESET.fullmatch(path) and not PRE_CHANGESET.fullmatch(path)):
            fail(f"unexpected staged release file: {path}")


def main() -> None:
    commands = {"npm", "crate", "combined", "index", "legacy"}
    if len(sys.argv) != 2 or sys.argv[1] not in commands:
        fail("usage: validate-version-changes.py npm|crate|combined|index|legacy")
    if sys.argv[1] == "index":
        validate_index()
        return
    entries = status_entries()
    if not entries:
        fail("version generator produced no changes")
    if sys.argv[1] == "npm":
        validate_npm(entries)
    elif sys.argv[1] in {"crate", "legacy"}:
        validate_crate(entries)
        if sys.argv[1] == "legacy":
            # An old release-plz tip predates the shared changeset queue.
            check_crate_version()
            validate_index()
    else:
        validate_combined(entries)


if __name__ == "__main__":
    main()
