#!/usr/bin/env python3
"""Choose the CI gates a change needs.

CI's scope job runs this and appends its stdout, one `<gate>=true|false` line
per gate, to $GITHUB_OUTPUT:

    ci-scope.py --base <commit>   diff <commit>..HEAD and decide
    ci-scope.py                   no base: run every gate

ci.yml chooses the base. A pull request diffs its merge commit against the
first parent, the branch it merges into. A push to main diffs against the last
main commit whose CI passed, so a change whose own run failed or was replaced
by a newer one still counts.

The gates:

  rust, rust_tests Lint and package, plus workspace, RMS, OPF, schemas and ARM.
  js, js_build     Static checks, plus wasm, downstream and browser tests.
  python, wheels   Installed-wheel tests, plus platform builds and sdist.
  image, docker    Deployment and CI script tests, plus build and smoke.
  docs             The pull_request `paths` filter of docs-pages.yml, repeated
                   here so test-ci-scope.py can check the two agree. Nothing
                   reads this output.

Every gate runs when the base is missing, unrelated or the diff fails or is
empty. Every gate but docs runs for an unknown path or a change to ci.yml.
Edits to this selector also run the full suite unless confined to tested CI
scripts and their maintainer documentation. Each path adds work. A narrower
path cannot cancel another's tests.

A release PR that only moves the engine's version needs only the Rust gate,
which runs cargo-semver-checks and packages the crate. A manifest or lockfile
change counts as such a bump when it differs from the base only in the
`[package]` version of crates/tellegen or crates/tellegen-py (and their
Cargo.lock entries). This reads the change, not the branch name, so it applies
on a push to main too, and a branch named release-plz-* gets no special case.

The release workflows call the gates without inputs, which runs them in full.
Nothing here applies to them.

Standard library only, Python 3.9 or newer.
"""

from __future__ import annotations

import argparse
import re
import subprocess
import sys
import traceback

CI_GATES = ("rust", "rust_tests", "js", "js_build", "python", "wheels", "image", "docker")
GATES = (*CI_GATES, "docs")

SELECTOR = ".github/scripts/ci-scope.py"

ENGINE_MANIFEST = "crates/tellegen/Cargo.toml"
WHEEL_MANIFEST = "crates/tellegen-py/Cargo.toml"
LOCKFILE = "Cargo.lock"
VERSIONED_PACKAGES = frozenset({"tellegen", "tellegen-py"})


def _glob(pattern: str) -> re.Pattern:
    """GitHub's path glob: `**` crosses directories, `*` and `?` do not."""
    out = []
    i = 0
    while i < len(pattern):
        if pattern.startswith("**/", i):
            out.append("(?:.*/)?")
            i += 3
        elif pattern.startswith("**", i):
            out.append(".*")
            i += 2
        elif pattern[i] == "*":
            out.append("[^/]*")
            i += 1
        elif pattern[i] == "?":
            out.append("[^/]")
            i += 1
        else:
            out.append(re.escape(pattern[i]))
            i += 1
    return re.compile("".join(out) + r"\Z")


class Rules:
    """Ordered (glob, verdict) pairs. The first match decides; else `default`."""

    def __init__(self, default: bool, *groups: tuple[tuple[str, bool], ...]):
        self.default = default
        self.rules = tuple(rule for group in groups for rule in group)
        self.compiled = tuple((_glob(glob), verdict) for glob, verdict in self.rules)

    def __call__(self, path: str) -> bool:
        for pattern, verdict in self.compiled:
            if pattern.match(path):
                return verdict
        return self.default


def skip(*globs: str) -> tuple[tuple[str, bool], ...]:
    return tuple((glob, False) for glob in globs)


def run(*globs: str) -> tuple[tuple[str, bool], ...]:
    return tuple((glob, True) for glob in globs)


# Publisher workflows consume build outputs. PRs exercise their contracts
# and release scripts in the image job, without publishing or rebuilding.
PUBLISHERS = tuple(f".github/workflows/release-{name}.yml" for name in ("crate", "npm", "python", "acopf"))
GATE_WORKFLOWS = tuple(f".github/workflows/gates-{name}.yml" for name in ("rust", "js", "python"))

# Paths that none of rust, js and image read. Each gate's own rules come
# first, so a gate that does read one of these says so before this list.
NOT_BUILT = skip(
    ".changeset/**",
    "docs/**",
    "validation/**",
    "book.toml",
    "python/**",
    "pyproject.toml",
    "ruff.toml",
    "mypy.ini",
    "scripts/build-docs.sh",
    "scripts/check-doc-links.py",
    "scripts/test-check-doc-links.py",
    "scripts/check-python-sdist.py",
    "scripts/derive-*.py",
    "scripts/stage-data.sh",
    ".github/ISSUE_TEMPLATE/**",
    ".github/CODEOWNERS",
    ".github/dependabot.yml",
    ".github/scripts/pr-rules.py",
    ".github/workflows/pr-rules.yml",
    ".github/workflows/dependency-audit.yml",
    ".github/workflows/deploy.yml",
    ".github/workflows/docs-pages.yml",
    ".github/workflows/package-inspect.yml",
    ".github/workflows/powerio-candidate.yml",
    *PUBLISHERS,
    "release-plz.toml",
    "justfile",
    "CITATION.cff",
    # No build or test reads markdown outside the paths each gate names first.
    "**/*.md",
)

# The image job tests these scripts before the optional Docker build.
# Name each helper explicitly so a new build input still gets full coverage.
TESTED_SCRIPTS = (
    SELECTOR,
    ".github/scripts/raise_crate_minor.py",
    ".github/scripts/release_io.py",
    ".github/scripts/release_plan.py",
    ".github/scripts/release_receipts.py",
    ".github/scripts/sync_python_version.py",
    ".github/scripts/validate-version-changes.py",
    ".github/scripts/write-crate-changelog.py",
    ".github/scripts/test-*.py",
)
TOOLING_ONLY = Rules(False, run(*TESTED_SCRIPTS, "docs/maintainers/**/*.md"))

# gates-rust.yml. cargo package reads each crate's own README and CHANGELOG,
# so markdown under crates/ counts. It runs scripts/acopf-release.py,
# scripts/epl-guard.sh and .github/scripts/powerio-pin.py, which no rule skips.
# Rust tests share cases with the app, the Python package and validation.
# The schemas job compares committed JSON with what the Rust records generate.
RUST = Rules(
    True,
    run(
        "crates/**", "packages/engine/src/generated/*.schema.json",
        "validation/mc-pf/feeder_oracle.py",
        "validation/evidence/studies/case3.m", "python/tellegen/mcp/examples/case3.m",
        "apps/web/static/examples/europe3809.m",
        "apps/web/tests/fixtures/mc-pf-browser/public/mc-pf-three-phase.pio.json",
        "apps/web/tests/fixtures/mc-pf-browser/public/mc-pf-three-phase.bmopf.json",
    ),
    NOT_BUILT,
    skip(*TESTED_SCRIPTS),
    skip(
        "apps/**",
        "packages/**",
        "examples/**",
        "package.json",
        "package-lock.json",
        "deploy/**",
        "Dockerfile",
        ".dockerignore",
        "docker-compose.yml",
        "licenses/**",
        "scripts/build-acopf-wasi.sh",
        "scripts/build-water-wasi.sh",
        "scripts/wasi-flags.sh",
        "scripts/datasets/**",
        "scripts/*.mjs",
        "scripts/pack-acopf-release.py",
        "scripts/test-acopf-release.py",
        "scripts/test-pack-acopf-release.py",
        ".github/actions/**",
        ".github/scripts/npm-audit.sh",
        ".github/workflows/gates-js.yml",
        ".github/workflows/gates-python.yml",
    ),
)

# Only lint reads these files. It also runs Clippy on the Python binding,
# which the workspace tests exclude. The installed wheel exercises the binding.
RUST_TESTS = Rules(
    True,
    skip(
        "deny.toml", "rustfmt.toml", "scripts/epl-guard.sh",
        ".github/scripts/powerio-pin.py", "crates/tellegen-py/src/**",
    ),
)

# apps/web/scripts/copy-rms-examples.mjs copies this directory into the web
# build, including SOURCES.md. It runs in the Dockerfile too.
WEB_DEMO = "crates/tellegen/tests/data/rms_examples/wecc240/**"

# gates-js.yml builds the wasm module and the CLI from crates/, so Rust counts.
# Nothing builds tellegen-py or benchmarks there. The browser tests read
# fixtures from crates/tellegen/tests/data.
# `npm run test:evidence` runs validation/evidence/capacity-plan and
# scripts/umami-report;
# `npm run wasm:acopf` runs scripts/build-acopf-wasi.sh, which copies licenses/.
JS = Rules(
    True,
    run(WEB_DEMO),
    skip("crates/tellegen-py/src/**", "crates/benchmarks/src/**", "crates/**/*.md"),
    run(
        "crates/**",
        "validation/evidence/capacity-plan/**",
        "docs/assets/challenge/**",
        "validation/evidence/studies/**",
        "python/tellegen/mcp/_engine_schema.json",
        "python/tellegen/mcp/examples/case3.m",
        # `npm run check:web` checks this page's tables against the code.
        "docs/src/webmcp.md",
        "apps/**",
        "packages/**",
        "examples/**",
    ),
    NOT_BUILT,
    skip(*TESTED_SCRIPTS),
    skip(
        "deploy/**",
        "Dockerfile",
        ".dockerignore",
        "docker-compose.yml",
        "deny.toml",
        "rustfmt.toml",
        "scripts/epl-guard.sh",
        "scripts/schemas.sh",
        "scripts/*enwl_ivr_study.py",
        ".github/scripts/powerio-pin.py",
        ".github/workflows/gates-rust.yml",
        ".github/workflows/gates-python.yml",
    ),
)

# The static job can check these without either wasm module or the native CLI.
# Keep the full build for the app, packages (including workers), dependencies
# and every path shared with browser or engine tests.
JS_BUILD = Rules(
    True,
    skip(
        "docs/src/webmcp.md", "scripts/webmcp-docs.mjs", "scripts/learn-math.mjs",
        "validation/evidence/capacity-plan/**", "docs/assets/challenge/**",
        "scripts/umami-report.mjs", "scripts/umami-report.test.mjs",
        "scripts/pack-acopf-release.py", "scripts/test-pack-acopf-release.py",
        "scripts/test-acopf-release.py", ".github/scripts/npm-audit.sh",
    ),
)

# The image job runs test-ci-scope.py, which reads these workflows.
CHECKED_WORKFLOWS = (
    ".github/workflows/dependency-audit.yml",
    *GATE_WORKFLOWS,
    *PUBLISHERS,
    ".github/workflows/docs-pages.yml",
)

# ci.yml's image job: the deploy and .github/scripts tests, then the Dockerfile
# build, which sees only what the Dockerfile copies: the Cargo workspace,
# scripts/build-acopf-wasi.sh and scripts/acopf-release.py, licenses/, the npm
# workspace manifests and lockfile, apps/web, four packages and two examples.
# It builds tellegen-server, the wasm module and the WASI reactor, never
# tellegen-py or benchmarks.
IMAGE = Rules(
    True,
    run(WEB_DEMO, *CHECKED_WORKFLOWS),
    skip("crates/tellegen-py/src/**", "crates/benchmarks/src/**", "crates/**/*.md"),
    run(
        "crates/**", "apps/**", "packages/**", "examples/**", ".github/scripts/**",
        "python/tellegen/mcp/_engine_schema.json",
    ),
    NOT_BUILT,
    skip(
        "deny.toml",
        "rustfmt.toml",
        "docker-compose.yml",
        "scripts/epl-guard.sh",
        "scripts/datasets/**",
        "scripts/schemas.sh",
        "scripts/*enwl_ivr_study.py",
        "scripts/*.mjs",
        "scripts/pack-acopf-release.py",
        "scripts/test-pack-acopf-release.py",
        "scripts/test-acopf-release.py",
        ".github/actions/**",
    ),
)

# The image job tests deployment and CI scripts before invoking Buildx.
# The Dockerfile reads neither these scripts nor the checked workflows.
DOCKER = Rules(True, skip("deploy/**", ".github/scripts/**", *CHECKED_WORKFLOWS))

# What goes into the wheel, the case its tests solve, and its gate. tellegen-py
# depends on the engine alone among the workspace crates; any other crate's
# manifest still counts, since Cargo loads the whole workspace.
WHEEL = Rules(
    True,
    skip("crates/**/*.md", "python/tests/**"),
    run(
        "crates/tellegen/**",
        "crates/tellegen-py/**",
        "crates/*/Cargo.toml",
        "python/**",
        "Cargo.toml",
        "Cargo.lock",
        "pyproject.toml",
        "README.md",
        "rust-toolchain.toml",
        "validation/evidence/studies/case3.m",
        ".github/workflows/gates-python.yml",
        "scripts/check-python-sdist.py",
        "scripts/acopf-release.py",
        "licenses/POUNCE-PYTHON-NOTICE.txt",
        "licenses/POUNCE-EPL-2.0.txt",
    ),
    NOT_BUILT,
    skip(*TESTED_SCRIPTS),
    skip(
        "crates/benchmarks/**", "crates/tellegen-acopf-wasi/**", "crates/tellegen-cli/**",
        "crates/tellegen-server/**", "crates/tellegen-synth/**", "crates/tellegen-wasm/**",
        "crates/tellegen-water/**", "crates/tellegen-water-wasi/**", "licenses/POUNCE-WATER-NOTICE.txt",
        "apps/**", "packages/**", "examples/**", "package.json", "package-lock.json",
        "deploy/**", "Dockerfile", ".dockerignore", "docker-compose.yml",
        "deny.toml", "rustfmt.toml", "licenses/POUNCE-NOTICE.txt",
        "scripts/datasets/**", "scripts/*.mjs", "scripts/pack-acopf-release.py",
        "scripts/test-acopf-release.py", "scripts/test-pack-acopf-release.py",
        "scripts/epl-guard.sh", "scripts/build-acopf-wasi.sh", "scripts/build-water-wasi.sh",
        "scripts/wasi-flags.sh", "scripts/schemas.sh",
        "scripts/*enwl_ivr_study.py", ".github/actions/js-setup/**",
        ".github/scripts/powerio-pin.py", ".github/scripts/npm-audit.sh",
        ".github/workflows/gates-rust.yml", ".github/workflows/gates-js.yml",
    ),
)

# What the Python job lints, type-checks or tests without changing the wheel.
# mypy and pytest read only python/. ruff.toml's `include` also names the
# repository's Python scripts; pr-rules.yml lints those on every pull request,
# so a script change does not need this job's wheel build.
PYTHON_LINT = Rules(False, run("python/**", "ruff.toml", "mypy.ini"))

# Mirrors `on.pull_request.paths` in docs-pages.yml: what mdBook and
# scripts/build-docs.sh read. Nothing under docs/src includes a file from
# outside it.
DOCS_PATHS = (
    "book.toml",
    "docs/src/**",
    "docs/theme/**",
    "docs/assets/**",
    "scripts/build-docs.sh",
    "scripts/check-doc-links.py",
    "scripts/test-check-doc-links.py",
    ".github/workflows/docs-pages.yml",
)
DOCS = Rules(False, run(*DOCS_PATHS))


def affected(path: str, bumped: frozenset = frozenset(), versions_agree: bool = True) -> set:
    """The gates one changed path needs."""
    gates = {"docs"} if DOCS(path) else set()
    if path == ".github/workflows/ci.yml":
        return gates | set(CI_GATES)
    if path in bumped:
        gates.update(("rust", "rust_tests"))
        # The Python job's first step refuses a wheel whose version is not the
        # engine's. Run it when a bump leaves the two apart.
        if not versions_agree:
            gates.add("python")
        return gates
    for gate, rules, extra, expanded in (
        ("rust", RUST, "rust_tests", RUST_TESTS),
        ("js", JS, "js_build", JS_BUILD),
        ("image", IMAGE, "docker", DOCKER),
    ):
        if rules(path):
            gates.add(gate)
            if expanded(path):
                gates.add(extra)
    if WHEEL(path):
        gates.update(("python", "wheels"))
    elif PYTHON_LINT(path):
        gates.add("python")
    return gates


def decide(
    paths: list,
    bumped: frozenset = frozenset(),
    versions_agree: bool = True,
    release_only: frozenset = frozenset(),
) -> tuple[dict, dict]:
    """Each gate's verdict, and the first path that set it (for the log)."""
    if not paths:
        return {gate: True for gate in GATES}, {gate: "(no changed paths)" for gate in GATES}
    # A selector change must not narrow coverage for code or workflows
    # changed alongside it. Isolated tooling edits run the selector tests.
    mixed_selector = SELECTOR in paths and not all(TOOLING_ONLY(path) for path in paths)
    result = {gate: False for gate in GATES}
    reason = {}
    for path in paths:
        if mixed_selector and path == SELECTOR:
            selected = CI_GATES
        elif path in release_only:
            selected = ("image",)
        else:
            selected = affected(path, bumped, versions_agree)
        for gate in selected:
            if not result[gate]:
                result[gate] = True
                reason[gate] = path
    return result, reason


# --- git -------------------------------------------------------------------


class GitError(Exception):
    pass


def git(*args: str) -> bytes:
    try:
        return subprocess.run(
            ("git",) + args, check=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE
        ).stdout
    except OSError as error:
        raise GitError(f"git {' '.join(args)}: {error}") from None
    except subprocess.CalledProcessError as error:
        detail = (error.stderr or b"").decode(errors="replace").strip()
        raise GitError(f"git {' '.join(args)}: {detail or f'exit {error.returncode}'}") from None


def show(rev: str, path: str) -> str:
    return git("show", f"{rev}:{path}").decode()


def changed_paths(base: str) -> list:
    git("merge-base", "--is-ancestor", base, "HEAD")
    # --no-renames lists both sides of a move, so moving a file out of crates/
    # still counts as a change to crates/.
    raw = git("diff", "--name-only", "--no-renames", "-z", base, "HEAD", "--")
    return [path.decode() for path in raw.split(b"\0") if path]


# A table header, `[name]` or `[[name]]`.
TABLE = re.compile(r"\s*\[\[?([^\[\]]+)\]\]?\s*(#.*)?$")
PACKAGE_VERSION = re.compile(r'^(\s*version\s*=\s*)"[^"]*"', re.MULTILINE)


def ci_checkout(text: str) -> str:
    """Compare reusable gates as called by CI, which supplies no release ref.

    Recognize only the optional string input with an empty default and its
    direct use in checkout. Keep action pins, commands, conditions, other
    refs and every unrecognized input in the comparison.
    """
    declaration = (
        r'(?m)^      source_ref:\n(?:        description: [^\n]*\n)?'
        r'        type: string\n        default: ""\n'
    )
    inputs, sep, jobs = text.partition("\njobs:\n")
    inputs, count = re.subn(declaration, "", inputs)
    if count != 1 or not sep or "source_ref" in inputs:
        return text
    jobs = re.sub(
        r"(?m)^(      - uses: actions/checkout@[^\n]+\n        with:\n)"
        r"          ref: \$\{\{ inputs\.source_ref \}\}\n",
        r"\1", jobs,
    )
    if "inputs.source_ref" in jobs:
        return text
    return inputs + sep + jobs


def release_checkout_changes(base: str, paths: list) -> frozenset:
    isolated = set()
    for path in GATE_WORKFLOWS:
        if path in paths:
            old, new = show(base, path), show("HEAD", path)
            if old != new and ci_checkout(old) == ci_checkout(new):
                isolated.add(path)
    return frozenset(isolated)


def mask_manifest(text: str) -> str:
    """The manifest with its [package] version blanked out."""
    out = []
    table = None
    for line in text.splitlines(keepends=True):
        header = TABLE.match(line)
        if header:
            table = header.group(1).strip()
        elif table == "package":
            line = PACKAGE_VERSION.sub(r'\1"*"', line)
        out.append(line)
    return "".join(out)


def mask_lock(text: str) -> str:
    """The lockfile with the tellegen and tellegen-py versions blanked out."""
    blocks = re.split(r"(?m)^(?=\[\[package\]\]\s*$)", text)
    out = []
    for block in blocks:
        name = re.search(r'(?m)^name = "([^"]*)"$', block)
        local = not re.search(r"(?m)^source = ", block)
        if name and name.group(1) in VERSIONED_PACKAGES and local:
            block = PACKAGE_VERSION.sub(r'\1"*"', block, count=1)
        out.append(block)
    return "".join(out)


def version_bumps(base: str, paths: list) -> frozenset:
    """The changed paths that only move the engine's and the wheel's version."""
    bumped = set()
    for path, mask in (
        (ENGINE_MANIFEST, mask_manifest),
        (WHEEL_MANIFEST, mask_manifest),
        (LOCKFILE, mask_lock),
    ):
        if path not in paths:
            continue
        old, new = show(base, path), show("HEAD", path)
        if old != new and mask(old) == mask(new):
            bumped.add(path)
    return frozenset(bumped)


def manifest_version(text: str) -> str | None:
    table = None
    for line in text.splitlines():
        header = TABLE.match(line)
        if header:
            table = header.group(1).strip()
            continue
        match = re.match(r'\s*version\s*=\s*"([^"]*)"', line)
        if table == "package" and match:
            return match.group(1)
    return None


def versions_agree() -> bool:
    engine = manifest_version(show("HEAD", ENGINE_MANIFEST))
    wheel = manifest_version(show("HEAD", WHEEL_MANIFEST))
    return engine is not None and engine == wheel


def scope(base: str | None) -> tuple[dict, dict]:
    if not base:
        return {gate: True for gate in GATES}, {gate: "(no base commit)" for gate in GATES}
    try:
        paths = changed_paths(base)
        release_only = release_checkout_changes(base, paths)
        bumped = version_bumps(base, paths)
        agree = versions_agree() if bumped else True
    except GitError as error:
        print(f"::warning::cannot diff against {base}, running every gate: {error}", file=sys.stderr)
        return {gate: True for gate in GATES}, {gate: "(diff failed)" for gate in GATES}
    print(f"{len(paths)} changed path(s) since {base}", file=sys.stderr)
    if bumped:
        print(f"version-only: {', '.join(sorted(bumped))}", file=sys.stderr)
    if release_only:
        print(f"release checkout only: {', '.join(sorted(release_only))}", file=sys.stderr)
    return decide(paths, bumped, agree, release_only)


def main(argv: list | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--base", help="commit to diff HEAD against; omit to run every gate")
    args = parser.parse_args(argv)
    try:
        result, reason = scope(args.base)
    except Exception:
        # A bug here must not skip a gate.
        traceback.print_exc()
        print("::warning::ci-scope.py failed, running every gate", file=sys.stderr)
        result, reason = {gate: True for gate in GATES}, {gate: "(scope failed)" for gate in GATES}
    for gate in GATES:
        print(f"{gate}={'true' if result[gate] else 'false'}")
        why = f"needed for {reason[gate]!r}" if result[gate] else "skipped: no change reaches it"
        print(f"  {gate}: {why}", file=sys.stderr)
    return 0


if __name__ == "__main__":
    sys.exit(main())
