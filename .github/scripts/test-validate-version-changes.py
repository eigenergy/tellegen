#!/usr/bin/env python3
from __future__ import annotations

import importlib.util
import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path

SCRIPT = Path(__file__).with_name("validate-version-changes.py")
SPEC = importlib.util.spec_from_file_location("version_validator", SCRIPT)
assert SPEC is not None and SPEC.loader is not None
validator = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(validator)


def write(path: str, text: str = "generated\n") -> None:
    target = Path(path)
    target.parent.mkdir(parents=True, exist_ok=True)
    target.write_text(text)


def rejects(callable_) -> None:
    try:
        callable_()
    except SystemExit:
        return
    raise AssertionError("invalid generated changes were accepted")


def git(*args: str) -> None:
    subprocess.run(
        [
            "git",
            "-c",
            "user.name=test",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=/dev/null",
            *args,
        ],
        check=True,
        stdout=subprocess.DEVNULL,
    )


def commit(files: dict[str, str], message: str = "fixture") -> None:
    for path, text in files.items():
        write(path, text)
    git("add", "--all")
    git("commit", "--quiet", "--allow-empty", "--message", message)


CHANGESET = '---\n"@tellegen/engine": minor\n---\n\nA prerelease change.\n'


def manifest(name: str, version: str) -> str:
    return f'[package]\nname = "{name}"\nversion = "{version}"\n'


def lock(engine: str, wheel: str) -> str:
    return (
        f'[[package]]\nname = "tellegen"\nversion = "{engine}"\n\n'
        f'[[package]]\nname = "tellegen-py"\nversion = "{wheel}"\n'
    )


with tempfile.TemporaryDirectory() as directory:
    os.chdir(directory)
    # The npm validator reads the committed pre state, so it needs a HEAD.
    git("init", "--quiet", "--initial-branch=main")
    commit({})
    npm_entries = [
        (" M", "package-lock.json"),
        (" M", "packages/engine/package.json"),
        (" M", "packages/engine/CHANGELOG.md"),
        (" M", "packages/webmcp/package.json"),
        (" M", "packages/webmcp/CHANGELOG.md"),
        (" M", "packages/analytics/package.json"),
        (" M", "packages/analytics/CHANGELOG.md"),
        (" D", ".changeset/safe-change.md"),
    ]
    for status, path in npm_entries:
        if status != " D":
            write(path)
    validator.validate_npm(npm_entries)
    rejects(lambda: validator.validate_npm(npm_entries + [("??", "postinstall.js")]))
    rejects(
        lambda: validator.validate_npm(
            [entry for entry in npm_entries if not entry[1].endswith("package.json")]
        )
    )
    validator.validate_npm(
        [
            (" M", "package-lock.json"),
            (" M", "packages/webmcp/package.json"),
            (" M", "packages/webmcp/CHANGELOG.md"),
            (" D", ".changeset/webmcp-change.md"),
        ]
    )
    # Outside pre mode, the pre state and .changeset/pre/ are not outputs.
    write(".changeset/pre/safe-change.md")
    rejects(
        lambda: validator.validate_npm(
            npm_entries + [("??", ".changeset/pre/safe-change.md")]
        )
    )
    write(".changeset/pre.json")
    rejects(lambda: validator.validate_npm(npm_entries + [("??", ".changeset/pre.json")]))
    os.remove(".changeset/pre.json")
    os.remove(".changeset/pre/safe-change.md")

    # Pre mode: `changeset version` moves the consumed changeset into
    # .changeset/pre/ unchanged and leaves pre.json alone.
    commit(
        {
            ".changeset/pre.json": '{\n  "mode": "pre",\n  "tag": "next"\n}\n',
            ".changeset/next-change.md": CHANGESET,
        }
    )
    os.remove(".changeset/next-change.md")
    write(".changeset/pre/next-change.md", CHANGESET)
    status = validator.status_entries()
    assert (" D", ".changeset/next-change.md") in status, status
    assert ("??", ".changeset/pre/next-change.md") in status, status
    git("add", "--all", "--", ".changeset")
    # Staged, as the version pull request job sees the applied patch: a
    # deletion and an addition, not one rename entry with two paths.
    status = validator.status_entries()
    assert ("D ", ".changeset/next-change.md") in status, status
    assert ("A ", ".changeset/pre/next-change.md") in status, status
    git("reset", "--quiet")
    pre_entries = [
        (" M", "package-lock.json"),
        (" M", "packages/engine/package.json"),
        (" M", "packages/engine/CHANGELOG.md"),
        (" D", ".changeset/next-change.md"),
        ("??", ".changeset/pre/next-change.md"),
    ]
    validator.validate_npm(pre_entries)
    validator.validate_npm(pre_entries[:-1] + [(" A", ".changeset/pre/next-change.md")])
    validator.validate_npm(pre_entries[:-1] + [("A ", ".changeset/pre/next-change.md")])
    # Dropped: deleted without the move.
    rejects(lambda: validator.validate_npm(pre_entries[:-1]))
    # Pre state rewritten by the generator.
    rejects(lambda: validator.validate_npm(pre_entries + [(" M", ".changeset/pre.json")]))
    # Nothing consumed.
    rejects(lambda: validator.validate_npm(pre_entries[:3]))
    # Invented: a pre changeset with no committed original.
    write(".changeset/pre/other-change.md", CHANGESET)
    rejects(
        lambda: validator.validate_npm(
            pre_entries + [("??", ".changeset/pre/other-change.md")]
        )
    )
    os.remove(".changeset/pre/other-change.md")
    # Changed in transit.
    write(".changeset/pre/next-change.md", CHANGESET + "Injected.\n")
    rejects(lambda: validator.validate_npm(pre_entries))
    write(".changeset/pre/next-change.md", CHANGESET)

    # A prerelease must never take the latest dist-tag.
    commit({".changeset/pre.json": '{\n  "mode": "pre",\n  "tag": "latest"\n}\n'})
    rejects(lambda: validator.validate_npm(pre_entries))

    # Exit mode: the stable release consumes .changeset/pre/ and removes the
    # pre state.
    commit({".changeset/pre.json": '{\n  "mode": "exit",\n  "tag": "next"\n}\n'})
    os.remove(".changeset/pre.json")
    os.remove(".changeset/pre/next-change.md")
    exit_entries = [
        (" M", "package-lock.json"),
        (" M", "packages/engine/package.json"),
        (" M", "packages/engine/CHANGELOG.md"),
        (" D", ".changeset/pre.json"),
        (" D", ".changeset/pre/next-change.md"),
    ]
    validator.validate_npm(exit_entries)
    # The pre state must go.
    rejects(lambda: validator.validate_npm(exit_entries[:3] + exit_entries[4:]))
    # Nothing moves into .changeset/pre/ on exit.
    write(".changeset/pre/next-change.md", CHANGESET)
    rejects(
        lambda: validator.validate_npm(
            exit_entries[:4] + [("??", ".changeset/pre/next-change.md")]
        )
    )

    crate_entries = [
        (" M", "Cargo.lock"),
        (" M", "crates/tellegen/CHANGELOG.md"),
        (" M", "crates/tellegen/Cargo.toml"),
    ]

    # The checkout base: engine and wheel agree on 0.3.0.
    commit(
        {
            "crates/tellegen/CHANGELOG.md": "# Changelog\n",
            "crates/tellegen/Cargo.toml": manifest("tellegen", "0.3.0"),
            "crates/tellegen-py/Cargo.toml": manifest("tellegen-py", "0.3.0"),
            "Cargo.lock": lock("0.3.0", "0.3.0"),
        }
    )
    # A version already raised by hand: release-plz writes only the changelog.
    write("crates/tellegen/CHANGELOG.md", "# Changelog\n\n## 0.3.0\n")
    validator.validate_crate([(" M", "crates/tellegen/CHANGELOG.md")])
    # The wheel must still agree with the engine.
    write("crates/tellegen-py/Cargo.toml", manifest("tellegen-py", "0.2.0"))
    rejects(lambda: validator.validate_crate([(" M", "crates/tellegen/CHANGELOG.md")]))
    rejects(
        lambda: validator.validate_crate(
            [(" M", "crates/tellegen/CHANGELOG.md"), (" M", "crates/tellegen-py/Cargo.toml")]
        )
    )

    # A release-plz bump to 0.3.1, then the wheel synchronized to it.
    write("crates/tellegen/Cargo.toml", manifest("tellegen", "0.3.1"))
    write("crates/tellegen-py/Cargo.toml", manifest("tellegen-py", "0.3.1"))
    write("Cargo.lock", lock("0.3.1", "0.3.1"))
    synchronized = crate_entries + [(" M", "crates/tellegen-py/Cargo.toml")]
    validator.validate_crate(synchronized)
    rejects(lambda: validator.validate_crate(crate_entries[:-1]))
    rejects(lambda: validator.validate_crate(crate_entries[1:]))
    rejects(lambda: validator.validate_crate([(" M", "Cargo.lock")]))
    rejects(
        lambda: validator.validate_crate(
            [(" M", "crates/tellegen/CHANGELOG.md"), (" M", "crates/tellegen-py/Cargo.toml")]
        )
    )
    # Anything beyond the version in the wheel's manifest is refused.
    write(
        "crates/tellegen-py/Cargo.toml",
        manifest("tellegen-py", "0.3.1") + "publish = true\n",
    )
    rejects(lambda: validator.validate_crate(synchronized))
    write("crates/tellegen-py/Cargo.toml", manifest("tellegen-py", "0.3.1"))
    # A lock entry left behind is refused.
    write("Cargo.lock", lock("0.3.1", "0.3.0"))
    rejects(lambda: validator.validate_crate(synchronized))
    write("Cargo.lock", lock("0.3.1", "0.3.1"))
    os.chmod("Cargo.lock", 0o755)
    rejects(lambda: validator.validate_crate(crate_entries))


def combined() -> None:
    validator.validate_combined(validator.status_entries())


def tamper(path: str, bad: str) -> None:
    good = Path(path).read_text()
    write(path, bad)
    rejects(combined)
    write(path, good)


def notes(version: str, history: str = "") -> str:
    return f"## {version}\n\n- Updated.\n\n" + history


def rust(version: str) -> dict[str, str]:
    return {
        "crates/tellegen/Cargo.toml": manifest("tellegen", version),
        "crates/tellegen-py/Cargo.toml": manifest("tellegen-py", version),
        "Cargo.lock": lock(version, version),
        validator.CRATE_LOG: "# Changelog\n\n" + notes(f"[{version}]"),
    }


def npm(version: str, history: str = "", app_range: str = "") -> dict[str, str]:
    packages = {
        "packages/engine": {"name": "@tellegen/engine", "version": version},
        "packages/svelte": {
            "name": "@tellegen/svelte", "version": version,
            "dependencies": {"@tellegen/engine": "^" + version},
        },
        "apps/web": {
            "name": "tellegen-frontend", "version": "0.1.1",
            "dependencies": {"@tellegen/svelte": "^" + (app_range or version)},
        },
    }
    files = {f"{path}/package.json": json.dumps(pkg) for path, pkg in packages.items()}
    files["package-lock.json"] = json.dumps({"packages": packages})
    files[validator.API_TYPES] = f'export const ENGINE_VERSION = "{version}" as const;\n'
    for folder in ("packages/engine", "packages/svelte"):
        files[f"{folder}/CHANGELOG.md"] = "# Notes\n\n" + notes(version, history)
    return files


def generate(files: dict[str, str]) -> None:
    for path, text in files.items():
        write(path, text)


pending = ".changeset/update.md"
patch = CHANGESET.replace("minor", "patch")
base = rust("0.3.0") | npm("0.3.0") | {".changeset/README.md": "Instructions\n"}
crate = rust("0.3.1")
crate[validator.CRATE_LOG] += notes("[0.3.0]")
js = npm("0.3.1", notes("0.3.0"))

with tempfile.TemporaryDirectory() as directory:
    os.chdir(directory)
    git("init", "--quiet", "--initial-branch=main")
    commit(base)
    rejects(combined)
    write(validator.CRATE_LOG, crate[validator.CRATE_LOG])
    rejects(combined)  # No changelog-only release.
    generate(crate)
    rejects(combined)  # Missing tag must not default to patch.
    git("tag", "v0.3.0")
    combined()
    for path in ("Cargo.lock", "crates/tellegen/Cargo.toml"):
        tamper(path, crate[path] + 'dependencies = ["injected"]\n')
    tamper(validator.CRATE_LOG, crate[validator.CRATE_LOG].replace("[0.3.1]", "[0.4.0]"))
    tamper(validator.CRATE_LOG, crate[validator.CRATE_LOG].replace("[0.3.0]", "[0.1.0]"))
    generate(rust("0.3.2"))
    rejects(combined)
    generate(base)
    commit({pending: patch.replace("\n---\n\n", "\n'@tellegen/svelte': patch\n---\n\n")})
    generate(crate)
    rejects(combined)  # Rust alone cannot leave pending changesets.
    generate(base)
    generate(js)
    rejects(combined)  # Hand bump without consuming the changeset.
    os.remove(pending)
    combined()
    engine = "packages/engine/package.json"
    tamper(engine, js[engine].replace("{", '{"scripts":{"install":"bad"},'))
    tamper(engine, js[engine].replace("{", '{"version":"1.0.0",'))
    tamper(validator.API_TYPES, js[validator.API_TYPES] + "run();\n")
    tamper("apps/web/package.json", base["apps/web/package.json"])
    tamper("packages/svelte/package.json", js["packages/svelte/package.json"].replace("^", "~"))
    tamper("packages/svelte/package.json", js["packages/svelte/package.json"].replace(
        '"dependencies": {', '"dependencies": {"added": "1", '
    ))
    tamper("packages/engine/CHANGELOG.md", base["packages/engine/CHANGELOG.md"])
    tamper("package-lock.json", js["package-lock.json"].replace("^0.3.1", "^0.3.0"))
    tamper("package-lock.json", js["package-lock.json"].replace('{"packages"', '{"other":1,"packages"'))
    generate(crate)
    combined()
    write("release-manifest.json", "{}")
    rejects(combined)
    os.remove("release-manifest.json")
    git("add", "--all")
    combined()
    git("config", "core.filemode", "false")
    git("update-index", "--chmod=+x", engine)
    rejects(combined)

with tempfile.TemporaryDirectory() as directory:
    os.chdir(directory)
    git("init", "--quiet", "--initial-branch=main")
    commit(base | {pending: patch})
    git("tag", "v0.3.0")
    os.remove(pending)
    generate(js)
    rejects(combined)  # An in-range consumer needs its own changeset.
    generate(base)
    commit({pending: patch, validator.PRE_STATE: '{"mode":"pre","tag":"next"}'})
    assert validator.next_version("0.3.1-next.3", "pre", "next") == "0.3.1-next.4"
    rejects(lambda: validator.next_version("0.3.1-other.3", "pre", "next"))
    os.remove(pending)
    moved = ".changeset/pre/update.md"
    write(moved, patch)
    # The first engine prerelease falls outside Svelte's caret range.
    pre = "0.3.1-next.0"
    generate(npm(pre, notes("0.3.0")))
    combined()
    git("add", "--intent-to-add", ".")
    combined()
    git("add", "--all")
    combined()
    commit({})
    generate(crate)
    combined()  # Archived prerelease notes are inactive until exit.
    commit({validator.PRE_STATE: '{"mode":"exit","tag":"next"}'})
    git("tag", "v0.3.1")
    os.remove(validator.PRE_STATE)
    os.remove(moved)
    # Only Engine has a changeset. Svelte gets promoted after the graph
    # walk, so the web app keeps its compatible prerelease range on exit.
    history = notes(pre, notes("0.3.0"))
    generate(npm("0.3.1", history, app_range=pre))
    combined()
    generate(npm("0.3.1", history))
    rejects(combined)

rejects(lambda: validator.next_version("1.2.3", minor=True))
rejects(lambda: validator.next_version("0.3.1", "pre", "next", minor=True))

# The crate and npm packages take independent version decisions. Replaying a
# patch on a parent from before a breaking change must continue to work.
minor_crate = rust("0.4.0")
minor_crate[validator.CRATE_LOG] += notes("[0.3.0]")
with tempfile.TemporaryDirectory() as directory:
    os.chdir(directory)
    git("init", "--quiet", "--initial-branch=main")
    commit(base)
    git("tag", "v0.3.0")
    commit({"apps/web/readme": "Web only"}, "feat!: change the app")
    generate(minor_crate)
    rejects(combined)
    generate(crate)
    combined()
    generate(base)
    commit({"crates/tellegen/src/api.rs": "// Changed."}, "feat!: change the Rust API")
    generate(crate)
    rejects(combined)
    generate(base)
    both_patch = patch.replace("\n---\n\n", "\n'@tellegen/svelte': patch\n---\n\n")
    commit({pending: both_patch})
    os.remove(pending)
    generate(js)
    rejects(combined)  # npm alone would omit the breaking crate change.
    generate(minor_crate)
    combined()
    git("add", "--all")
    combined()
    commit({})
    git("tag", "v0.4.0")
    following = rust("0.4.1")
    following[validator.CRATE_LOG] += notes("[0.4.0]", notes("[0.3.0]"))
    generate(following)
    combined()

with tempfile.TemporaryDirectory() as directory:
    os.chdir(directory)
    git("init", "--quiet", "--initial-branch=main")
    commit(base)
    git("tag", "v0.3.0")
    minor_js = npm("0.4.0", notes("0.3.0"))
    another = ".changeset/another.md"
    both = CHANGESET.replace("\n---\n\n", "\n'@tellegen/svelte': minor\n---\n\n")
    sha = "abc123de" * 5
    credit = f"_:\n  pr: 123\n  commit: {sha}"
    credited = both.replace("\n---\n\n", f"\n{credit}\n---\n\n")
    for first, second in [(both, patch), (patch, both), (credited, patch), (patch, credited)]:
        commit(base | {pending: first, another: second})
        os.remove(pending)
        os.remove(another)
        generate(js)
        rejects(combined)
        generate(minor_js)
        combined()
        tamper("apps/web/package.json", js["apps/web/package.json"])
        tamper(validator.API_TYPES, js[validator.API_TYPES])
        generate(crate)
        combined()
        git("add", "--all")
        combined()
        generate(base)
    commit({pending: CHANGESET.replace("minor", "major")})
    os.remove(pending)
    generate(minor_js)
    rejects(combined)

    target = '"@tellegen/engine": patch'
    for header in (f"{target}\n{credit}", '  "@tellegen/engine"\t:\tpatch\t'):
        commit({pending: f"---\n{header}\n---\n\nA fix.\n"})
        assert validator.changeset_targets([(" D", pending)], None) == {"@tellegen/engine": "patch"}
    for header in (
        credit,
        f"  {target}\n{credit}",
        f"{target}\n{target}\n{credit}",
        f"{target.replace('patch', 'major')}\n{credit}",
        f"{target}\n{credit}\n{credit}",
        f"{target}\n{credit}\n  '@tellegen/svelte': minor",
        f"{target}\n{credit}\nextra: true",
        f"{target}\n_:\n  pr: 123",
        f"{target}\n{credit.replace('123', '0', 1)}",
        f"{target}\n{credit.replace('123', '2147483648', 1)}",
        f"{target}\n{credit[:-1]}",
        f"{target}\n{credit.replace(sha, '1' * 40)}",
        f"{target}\n{credit.replace(sha, '2e' + '1' * 38)}",
    ):
        commit({pending: f"---\n{header}\n---\n\nA fix.\n"})
        rejects(lambda: validator.changeset_targets([(" D", pending)], None))

# The PR label gate and the version job must read the same intent.
with tempfile.TemporaryDirectory() as directory:
    os.chdir(directory)
    git("init", "--quiet", "--initial-branch=main")
    extra = "Updated a public interface.\n" * 8
    commit(base | {pending: patch + extra})
    git("tag", "v0.3.0")
    os.remove(pending)
    commit({
        ".changeset/host-README.md": CHANGESET + extra,
        "crates/tellegen/src/api.rs": "// Changed.",
    }, "feat: change the Rust API\nBREAKING CHANGE: renamed type")
    assert validator.breaking_crate_change("0.3.0")
    command = [
        sys.executable, str(SCRIPT.with_name("pr-rules.py")),
        "--base", "v0.3.0", "--head", "HEAD",
    ]
    result = subprocess.run(command, capture_output=True, text=True)
    assert result.returncode == 1 and result.stdout.count("::error::") == 2, result
    subprocess.run([*command, "--labels", "release:minor"], check=True)

print("version change validator tests passed")
