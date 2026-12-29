#!/usr/bin/env python3
"""Pin which CI gates each kind of change runs (.github/scripts/ci-scope.py)."""

from __future__ import annotations

import importlib.util
import json
import os
import re
import subprocess
import sys
import tempfile
import textwrap
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
SCRIPT = HERE / "ci-scope.py"
SPEC = importlib.util.spec_from_file_location("ci_scope", SCRIPT)
assert SPEC is not None and SPEC.loader is not None
scope = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(scope)

RUST = ("rust", "rust_tests")
JS = ("js", "js_build")
PYTHON = ("python", "wheels")
IMAGE = ("image", "docker")
CI = (*RUST, *JS, *PYTHON, *IMAGE)


def gates(*names: str) -> dict:
    unknown = set(names) - set(scope.GATES)
    assert not unknown, unknown
    return {gate: gate in names for gate in scope.GATES}


RELEASE_PLZ = [
    "Cargo.lock",
    "crates/tellegen-py/Cargo.toml",
    "crates/tellegen/CHANGELOG.md",
    "crates/tellegen/Cargo.toml",
]
BUMPED = frozenset({"Cargo.lock", "crates/tellegen-py/Cargo.toml", "crates/tellegen/Cargo.toml"})

# The files changeset-release/main changed in #330.
CHANGESET_RELEASE = [
    ".changeset/osm-model-reinforcement.md",
    ".changeset/svelte-declutter-markers.md",
    "apps/web/package.json",
    "examples/browser-minimal/package.json",
    "examples/svelte-minimal/package.json",
    "package-lock.json",
    "packages/engine/CHANGELOG.md",
    "packages/engine/package.json",
    "packages/engine/src/generated/api-types.ts",
    "packages/svelte/CHANGELOG.md",
    "packages/svelte/package.json",
]

# name: (changed paths, expected gates)
CASES = {
    "svelte-only PR": (
        [
            "packages/svelte/src/lib/BusMarker.svelte",
            "packages/svelte/tests/markers.test.ts",
            ".changeset/svelte-declutter-markers.md",
        ],
        gates(*JS, *IMAGE),
    ),
    "web-app-only PR": (["apps/web/src/routes/+page.svelte"], gates(*JS, *IMAGE)),
    "web data": (["apps/web/static/examples/uae/grid.json", "scripts/datasets/uae-source.json"], gates(*JS, *IMAGE)),
    "web test fixture": (["scripts/datasets/uae-source.json"], gates(*JS)),
    "Rust parity case": (["apps/web/static/examples/europe3809.m"], gates(*RUST, *JS, *IMAGE)),
    "Rust CLI module": (
        ["apps/web/tests/fixtures/mc-pf-browser/public/mc-pf-three-phase.pio.json"],
        gates(*RUST, *JS, *IMAGE),
    ),
    "Rust CLI BMOPF case": (
        ["apps/web/tests/fixtures/mc-pf-browser/public/mc-pf-three-phase.bmopf.json"],
        gates(*RUST, *JS, *IMAGE),
    ),
    "Web demo source notice": (
        ["crates/tellegen/tests/data/rms_examples/wecc240/SOURCES.md"], gates(*RUST, *JS, *IMAGE),
    ),
    "worker": (["packages/engine/src/acopf-worker.ts"], gates(*JS, *IMAGE)),
    "WASI build": (["scripts/build-acopf-wasi.sh"], gates(*JS, *IMAGE)),
    "WASI flags": (["scripts/wasi-flags.sh"], gates(*JS, *IMAGE)),
    "water build": (["scripts/build-water-wasi.sh"], gates(*JS, *IMAGE)),
    "water model": (["crates/tellegen-water/src/gga.rs"], gates(*RUST, *JS, *IMAGE)),
    "water reactor": (["crates/tellegen-water-wasi/src/lib.rs"], gates(*RUST, *JS, *IMAGE)),
    "browser fixture": (["validation/evidence/studies/native-webmcp/input.pio.json"], gates(*JS)),
    "WASM source": (["crates/tellegen-wasm/src/collection.rs"], gates(*RUST, *JS, *IMAGE)),
    "docs-only PR": (
        ["docs/src/architecture.md", "docs/assets/hero.svg", "CONTRIBUTING.md"],
        gates("docs"),
    ),
    "root README is Python metadata": (["README.md"], gates(*PYTHON)),
    "hashed challenge media": (["docs/assets/challenge/plan-applied.png"], gates("js", "docs")),
    "evidence data": (["validation/evidence/synth/README.md", "validation/evidence/synth/cats/runs.json"], gates()),
    "evidence script": (["validation/evidence/synth/run.py"], gates()),
    "capacity plan evidence harness": (
        ["validation/evidence/capacity-plan/run.mjs"],
        gates("js"),
    ),
    "the WebMCP page": (["docs/src/webmcp.md"], gates("js", "docs")),
    "docs and app": (["docs/src/webmcp.md", "apps/web/src/app.d.ts"], gates(*JS, *IMAGE, "docs")),
    "ACOPF packaging script": (["scripts/pack-acopf-release.py"], gates("js")),
    "tests and Dockerfile": ([".github/scripts/test-ci-scope.py", "Dockerfile"], gates(*IMAGE)),
    "validation harness": (
        ["validation/dc-variants/compare.py", "validation/mc-opf/mc_opf_oracle.jl"],
        gates(),
    ),
    "pull request rules": (
        [".github/workflows/pr-rules.yml", ".github/CODEOWNERS"],
        gates(),
    ),
    "pull request rules script": ([".github/scripts/pr-rules.py"], gates("image")),
    "feeder comparison": (["validation/mc-pf/feeder_oracle.py"], gates(*RUST)),
    "the wheel's test case": (["validation/evidence/studies/case3.m"], gates(*RUST, *JS, *PYTHON)),
    "shared example": (["python/tellegen/mcp/examples/case3.m"], gates(*RUST, *JS, *PYTHON)),
    "python-only PR": (
        ["python/tellegen/__init__.py", "python/tests/test_tellegen.py"],
        gates(*PYTHON),
    ),
    "shared generated schema": (
        ["python/tellegen/mcp/_engine_schema.json"], gates(*JS, *PYTHON, *IMAGE),
    ),
    "committed engine schema": (
        ["packages/engine/src/generated/api.schema.json"], gates(*RUST, *JS, *IMAGE),
    ),
    "schema check": (["scripts/schemas.sh"], gates(*RUST)),
    "OPF regression": (["scripts/test_enwl_ivr_study.py"], gates(*RUST)),
    "python lint config": (["ruff.toml"], gates("python")),
    "python tests": (["python/tests/test_mcp.py", "mypy.ini"], gates("python")),
    "Python distribution check": (["scripts/check-python-sdist.py"], gates(*PYTHON)),
    "binding crate": (["crates/tellegen-py/src/lib.rs"], gates("rust", *PYTHON)),
    "engine crate": (["crates/tellegen/src/lib.rs"], gates(*CI)),
    "synth crate": (["crates/tellegen-synth/src/site.rs"], gates(*RUST, *JS, *IMAGE)),
    "benchmarks crate": (["crates/benchmarks/src/main.rs"], gates(*RUST)),
    "crate readme": (["crates/tellegen/README.md"], gates(*RUST)),
    "lockfile-only dependency bump": (["Cargo.lock"], gates(*CI)),
    "workspace manifest": (["Cargo.toml"], gates(*CI)),
    "adapter manifest": (["crates/tellegen-server/Cargo.toml"], gates(*CI)),
    "toolchain": (["rust-toolchain.toml"], gates(*CI)),
    "move out of crates/": (["crates/tellegen/src/old.rs", "docs/src/old.rs"], gates(*CI, "docs")),
    "npm lockfile": (["package-lock.json"], gates(*JS, *IMAGE)),
    "changeset-release PR": (CHANGESET_RELEASE, gates(*JS, *IMAGE)),
    "Dockerfile": (["Dockerfile"], gates(*IMAGE)),
    "deploy script": (["deploy/remote-deploy.sh"], gates("image")),
    "POUNCE notices": (["licenses/POUNCE-NOTICE.txt"], gates(*JS, *IMAGE)),
    "Python POUNCE notice": (["licenses/POUNCE-PYTHON-NOTICE.txt"], gates(*JS, *PYTHON, *IMAGE)),
    "cargo-deny config": (["deny.toml"], gates("rust")),
    "release script": ([".github/scripts/write-crate-changelog.py"], gates("image")),
    "release planner and test": (
        [".github/scripts/release_plan.py", ".github/scripts/test-release-plan.py"], gates("image"),
    ),
    "release receipts": ([".github/scripts/release_receipts.py"], gates("image")),
    "shared release helpers": ([".github/scripts/release_io.py"], gates("image")),
    "release tooling and web app": (
        [".github/scripts/release_plan.py", "apps/web/src/routes/+page.svelte"], gates(*JS, *IMAGE),
    ),
    "release tooling and wheel": (
        [".github/scripts/release_io.py", "python/tellegen/__init__.py"], gates("image", *PYTHON),
    ),
    "unclassified helper": ([".github/scripts/new-helper.py"], gates(*RUST, *JS, *PYTHON, "image")),
    "PowerIO pin guard": ([".github/scripts/powerio-pin.py"], gates("rust", "image")),
    "npm audit script": ([".github/scripts/npm-audit.sh"], gates("js", "image")),
    "js setup action": ([".github/actions/js-setup/action.yml"], gates(*JS)),
    "rust gate workflow": ([".github/workflows/gates-rust.yml"], gates(*RUST, "image")),
    "js gate workflow": ([".github/workflows/gates-js.yml"], gates(*JS, "image")),
    "python gate workflow": ([".github/workflows/gates-python.yml"], gates(*PYTHON, "image")),
    "docs workflow": ([".github/workflows/docs-pages.yml"], gates("docs", "image")),
    "audit workflow": ([".github/workflows/dependency-audit.yml"], gates("image")),
    "release workflow": ([".github/workflows/release-crate.yml"], gates("image")),
    "Python publisher": ([".github/workflows/release-python.yml"], gates("image")),
    "solver publisher": ([".github/workflows/release-acopf.yml"], gates("image")),
    "npm publisher and worker": (
        [".github/workflows/release-npm.yml", "packages/engine/src/acopf-worker.ts"], gates(*JS, *IMAGE),
    ),
    "ci.yml": ([".github/workflows/ci.yml"], gates(*CI)),
    "the scope script": ([".github/scripts/ci-scope.py"], gates("image")),
    "selector, release scripts and maintenance guide": (
        [".github/scripts/ci-scope.py", ".github/scripts/test-ci-scope.py",
         ".github/scripts/release_plan.py", ".github/scripts/test-release-plan.py",
         "docs/maintainers/releases.md"], gates("image"),
    ),
    "selector and product code": (
        [".github/scripts/ci-scope.py", "packages/engine/src/worker.ts"], gates(*CI),
    ),
    "selector and gate changes": (
        [".github/scripts/ci-scope.py", ".github/workflows/gates-js.yml"], gates(*CI),
    ),
    "the scope test": ([".github/scripts/test-ci-scope.py"], gates("image")),
    "unknown path": (["tools/lint.sh"], gates(*CI)),
    "unknown root file": ([".gitattributes"], gates(*CI)),
    "unknown plus docs": (["docs/src/intro.md", "tools/unknown"], gates(*CI, "docs")),
    "unknown crate": (["crates/new-adapter/src/lib.rs"], gates(*CI)),
    "mixed script changes": (
        [".github/scripts/powerio-pin.py", "docs/src/webmcp.md", "python/tests/test_mcp.py"],
        gates("rust", "js", "python", "image", "docs"),
    ),
}


class Rules(unittest.TestCase):
    def test_cases(self) -> None:
        for name, (paths, expected) in CASES.items():
            with self.subTest(name):
                self.assertEqual(scope.decide(paths)[0], expected)

    def test_release_plz_pr(self) -> None:
        self.assertEqual(scope.decide(RELEASE_PLZ, BUMPED)[0], gates(*RUST))
        # A version raised by hand on main leaves release-plz only the changelog.
        self.assertEqual(scope.decide(["crates/tellegen/CHANGELOG.md"])[0], gates(*RUST))
        # The Python job refuses a wheel whose version is not the engine's.
        self.assertEqual(
            scope.decide(RELEASE_PLZ, BUMPED, versions_agree=False)[0], gates(*RUST, "python")
        )
        # A version bump among other changes is just a change.
        self.assertEqual(
            scope.decide(RELEASE_PLZ + ["crates/tellegen/src/lib.rs"], BUMPED)[0], gates(*CI)
        )

    def test_nothing_changed_runs_everything(self) -> None:
        self.assertEqual(scope.decide([])[0], gates(*scope.GATES))

    def test_docs_filter_matches_docs_pages(self) -> None:
        text = (ROOT / ".github/workflows/docs-pages.yml").read_text()
        block = re.search(r"\n  pull_request:\n    paths:\n((?:      - .*\n)+)", text)
        self.assertIsNotNone(block, "docs-pages.yml has no pull_request paths filter")
        listed = tuple(line.strip()[2:].strip("\"'") for line in block.group(1).splitlines())
        self.assertEqual(listed, scope.DOCS_PATHS)


def source_files() -> list:
    # Include new workflows and fixtures when running locally before staging.
    out = subprocess.check_output(
        ["git", "ls-files", "--cached", "--others", "--exclude-standard", "-z"], cwd=ROOT
    )
    return [path.decode() for path in out.split(b"\0") if path]


def workflow(name: str, job: str | None = None) -> str:
    text = (ROOT / ".github/workflows" / name).read_text()
    if job is not None:
        text = re.search(rf"(?ms)^  {re.escape(job)}:\n.*?(?=^  [\w-]+:\n|\Z)", text).group(0)
    return text


def commands(name: str, job: str | None = None) -> str:
    """What a workflow (or one of its jobs) runs: its `run` scripts and the
    `uses` lines, without comments, descriptions or messages around them."""
    text = workflow(name, job)
    out = []
    block = None
    for line in text.splitlines():
        indent = len(line) - len(line.lstrip())
        if block is not None and (not line.strip() or indent > block):
            if not line.lstrip().startswith("#"):
                out.append(line)
            continue
        block = None
        key = re.match(r"\s*(?:- )?(run|uses):\s*(.*)$", line)
        if key and key.group(2) in ("|", "|-", ">", ">-"):
            block = indent
        elif key:
            out.append(key.group(2))
    return "\n".join(out)


def referenced(text: str, files: list) -> set:
    """The tracked files a workflow or manifest names, directories expanded."""
    found = set()
    for token in re.findall(r"[\w.-]+(?:/[\w.*-]+)+", text):
        token = token[2:] if token.startswith("./") else token
        pattern = scope._glob(token)
        found.update(f for f in files if f == token or f.startswith(token + "/") or pattern.match(f))
    return found


class Drift(unittest.TestCase):
    """The tables still describe the repository the gates run on."""

    @classmethod
    def setUpClass(cls) -> None:
        cls.files = source_files()

    def check(self, rules, paths, label: str) -> None:
        self.assertTrue(paths, f"{label}: found nothing to check")
        for path in sorted(paths):
            with self.subTest(label, path=path):
                self.assertTrue(rules(path), f"{label} reads {path}, which the scope skips")

    def test_every_pattern_matches_a_source_file(self) -> None:
        # A typo in a rule would silently change what it decides.
        for name in ("RUST", "RUST_TESTS", "JS", "JS_BUILD", "IMAGE", "DOCKER", "WHEEL", "PYTHON_LINT", "DOCS"):
            for glob, _ in getattr(scope, name).rules:
                with self.subTest(name, glob=glob):
                    pattern = scope._glob(glob)
                    self.assertTrue(any(pattern.match(f) for f in self.files), glob)

    def test_rust_gate_inputs(self) -> None:
        self.check(scope.RUST, referenced(commands("gates-rust.yml"), self.files), "gates-rust.yml")
        self.check(scope.RUST, [f for f in self.files if f.startswith("crates/")], "the workspace")
        for job in ("workspace", "rms", "opf", "schemas", "arm"):
            named = referenced(commands("gates-rust.yml", job), self.files)
            for path in named:
                with self.subTest(job=job, path=path):
                    self.assertIn("rust_tests", scope.affected(path))

    def test_rust_cases_outside_the_workspace(self) -> None:
        # Include both repository-relative reads and include_str!/include_bytes!
        # paths relative to the Rust file.
        cases = set()
        for path in self.files:
            if path.startswith("crates/") and path.endswith(".rs"):
                cases.update(re.findall(
                    r'"(?:\.\./)*((?:apps|python|tests|validation)/[^"\s{}]+)"',
                    (ROOT / path).read_text(),
                ))
        self.check(lambda path: "rust_tests" in scope.affected(path),
                   cases.intersection(self.files), "Rust fixtures")

    def test_js_gate_inputs(self) -> None:
        scripts = (ROOT / "package.json").read_text()
        self.check(scope.JS, referenced(commands("gates-js.yml"), self.files), "gates-js.yml")
        self.check(scope.JS, referenced(scripts, self.files), "package.json scripts")
        workspaces = [f for f in self.files if f.split("/")[0] in ("apps", "packages", "examples")]
        self.check(lambda path: "js_build" in scope.affected(path), workspaces, "the npm workspaces")
        native = json.loads((ROOT / "validation/evidence/capacity-plan/native/in-app-browser.json").read_text())
        media = [item["path"] for item in (*native["screenshots"], native["video"])]
        self.check(scope.JS, media, "test:evidence")
        self.assertIn("npm run test:evidence", commands("gates-js.yml", "static"))

    def test_image_inputs(self) -> None:
        job = commands("ci.yml", "image")
        self.check(scope.IMAGE, referenced(job, self.files), "ci.yml's image job")
        # The WECC demo goes into the web build, including its source notice.
        unbuilt = scope.Rules(
            False, scope.skip("crates/tellegen/tests/data/rms_examples/wecc240/**"),
            scope.run("crates/**/*.md", "crates/tellegen-py/src/**", "crates/benchmarks/src/**")
        )
        copied = set()
        for line in (ROOT / "Dockerfile").read_text().splitlines():
            words = line.split()
            if not words or words[0] != "COPY" or any(w.startswith("--from") for w in words):
                continue
            sources = [w for w in words[1:-1] if not w.startswith("--")]
            copied |= referenced(" ".join(f"./{s}" for s in sources), self.files)
            copied |= {s for s in sources if s in self.files}
        self.check(lambda path: "docker" in scope.affected(path),
                   {f for f in copied if not unbuilt(f)}, "the Dockerfile")

    def test_wheel_inputs(self) -> None:
        metadata = (ROOT / "pyproject.toml").read_text()
        self.check(scope.WHEEL, re.findall(r'(?m)^readme = "([^"]+)"$', metadata), "Python README")
        # The version check names crates/tellegen as a directory, which brings
        # its markdown along; no build reads that.
        named = referenced(commands("gates-python.yml", "wheels") + "\n" +
                           commands("gates-python.yml", "sdist"), self.files)
        self.check(scope.WHEEL, {f for f in named if not f.endswith(".md")}, "gates-python.yml")
        installed = referenced(commands("gates-python.yml", "python"), self.files)
        self.check(lambda path: "python" in scope.affected(path),
                   {f for f in installed if not f.endswith(".md")}, "Python tests")


class Workflows(unittest.TestCase):
    def test_publishers_verify_sources_and_receipts(self) -> None:
        for name, validation in (("crate", "classify"), ("npm", "classify"),
                                 ("python", "verify-tag"), ("acopf", "verify-tag")):
            with self.subTest(publisher=name):
                file = f"release-{name}.yml"
                self.assertEqual(scope.affected(f".github/workflows/{file}"), {"image"})
                self.assertIn(f"release_plan.py {validation}", commands(file))
                if name != "acopf":
                    target = "pypi" if name == "python" else name
                    self.assertIn(f"release_receipts.py {target} --verify", commands(file, "publish"))
        self.assertIn("CARGO_TARGET_DIR: ${{ runner.temp }}/release-plz-target",
                      workflow("release-crate.yml", "publish"))

    def test_release_checkout_defaults_to_the_ci_revision(self) -> None:
        self.assertNotIn("source_ref:", workflow("ci.yml"))
        for gate, publisher, source in (("rust", "crate", "plan.outputs.source"),
                                        ("python", "python", "source.outputs.revision")):
            caller = workflow(f"release-{publisher}.yml", "gates")
            self.assertIn("source_ref: ${{ needs." + source + " }}", caller)
            text = workflow(f"gates-{gate}.yml")
            self.assertIn("source_ref:", text)
            self.assertNotIn("source_ref", scope.ci_checkout(text))
            self.assertEqual(text.count("uses: actions/checkout@"),
                             text.count("ref: ${{ inputs.source_ref }}"))

    def test_script_checks_run_without_building_an_image(self) -> None:
        # These tests must run even when no change needs a Docker build.
        image = workflow("ci.yml", "image").split("if: env.BUILD_IMAGE", 1)[0]
        for test in ("release-plan", "release-receipts", "validate-version-changes", "ci-scope"):
            with self.subTest(test=test):
                self.assertIn(f"python3 .github/scripts/test-{test}.py", image)

    def test_daily_audit_only_checks_dependencies(self) -> None:
        audit = workflow("dependency-audit.yml")
        self.assertRegex(audit, r'(?m)^on:\n  schedule:\n    - cron: "\d+ \d+ \* \* \*"\n\npermissions:')
        self.assertIn("permissions:\n  contents: read\n", audit)
        self.assertNotRegex(audit, r": write|workflow_dispatch|secrets\.|continue-on-error")
        self.assertIn("runs-on: ubuntu-latest\n    timeout-minutes: 15", audit)
        self.assertIn("persist-credentials: false", audit)
        self.assertIn("!cancelled() && steps.checkout.outcome == 'success'", audit)
        self.assertIn('npm_config_package_lock_only: "true"', audit)
        self.assertIn("command: check advisories\n", audit)
        steps = commands("dependency-audit.yml").splitlines()
        self.assertEqual([step.split("@")[0] for step in steps], [
            "actions/checkout", "actions/setup-node", ".github/scripts/npm-audit.sh",
            "EmbarkStudios/cargo-deny-action",
        ])
        for step in steps:
            if "@" in step:
                self.assertRegex(step, r"@[0-9a-f]{40}\b")

    def test_monitored_workflows_run_drift_tests(self) -> None:
        for name in ("ci", "gates-js", "gates-rust", "gates-python", "docs-pages", "dependency-audit"):
            with self.subTest(workflow=name):
                selected = scope.affected(f".github/workflows/{name}.yml")
                self.assertIn("image", selected)
                self.assertEqual("docker" in selected, name == "ci")

    def test_js_checks_omit_only_repeated_webmcp_builds(self) -> None:
        scripts = json.loads((ROOT / "package.json").read_text())["scripts"]

        def expand(command: str) -> list:
            if not command.startswith("npm run "):
                return [command]
            script = scripts[command.removeprefix("npm run ")]
            return [step for part in script.split(" && ") for step in expand(part)]

        checks = [line.strip() for line in commands("gates-js.yml", "checks").splitlines()]
        steps = checks[checks.index("npm run check:svelte"):checks.index("npm run test:svelte-packed")]
        expected = []
        for name in ("check:svelte", "test:svelte", "check:web"):
            for step in expand("npm run " + name):
                if step != "npm --workspace @tellegen/webmcp run build" or step not in expected:
                    expected.append(step)
        self.assertEqual([step for command in steps for step in expand(command)], expected)

    def test_forks_and_failed_scope_run_full_checks(self) -> None:
        # No PR head or branch name can stand in for a matching repository.
        selector = workflow("ci.yml", "scope")
        self.assertIn("if: github.event_name != 'pull_request' || "
                      "github.event.pull_request.head.repo.full_name == github.repository\n", selector)
        for gate in CI:
            with self.subTest(gate=gate):
                self.assertIn(f"{gate}: ${{{{ steps.scope.outputs.{gate} }}}}", selector)
                self.assertIn(f"needs.scope.result != 'success' || needs.scope.outputs.{gate} != 'false'",
                              workflow("ci.yml"))
        for name in ("rust", "js"):
            caller = workflow("ci.yml", name)
            self.assertIn("if: ${{ !cancelled() }}\n", caller)
            self.assertIn(f"uses: ./.github/workflows/gates-{name}.yml", caller)
        image = workflow("ci.yml", "image")
        self.assertIn("!cancelled() && github.event_name == 'pull_request'", image)
        self.assertEqual(image.count("env.BUILD_IMAGE == 'true'"), 4)
        self.assertLess(image.index("test-ci-scope.py"), image.index("env.BUILD_IMAGE"))

    def test_release_defaults_and_wheel_targets(self) -> None:
        for filename, inputs in (("gates-rust.yml", ("needed", "tests")),
                                 ("gates-js.yml", ("needed", "build")),
                                 ("gates-python.yml", ("wheels",))):
            for name in inputs:
                with self.subTest(filename=filename, name=name):
                    self.assertRegex(workflow(filename),
                                     rf"(?m)^      {name}:\n(?:        .*\n)+?        default: true$")
        python = workflow("gates-python.yml")
        self.assertNotIn("if: inputs.wheels", workflow("gates-python.yml", "python"))
        self.assertEqual(python.count("if: inputs.wheels"), 2)
        self.assertCountEqual(re.findall(r"os: ([\w-]+), target: (\w+), native: (\w+)", python), [
            ("ubuntu-latest", "x86_64", "true"), ("ubuntu-latest", "aarch64", "false"),
            ("macos-15", "aarch64", "true"), ("macos-15", "x86_64", "false"),
            ("windows-latest", "x64", "true"),
        ])

    def test_required_checks_reject_failures_and_unexpected_skips(self) -> None:
        for gate, flag, variable, jobs in (
            ("rust", "tests", "TEST", ["lint", "workspace", "rms", "opf", "schemas", "arm"]),
            ("js", "build", "BUILD", ["static", "build", "checks", "browser"]),
        ):
            filename = f"gates-{gate}.yml"
            required = workflow(filename, gate)
            self.assertIn("if: ${{ always() && inputs.needed }}", required)
            self.assertIn(f"inputs.{flag} && 'success' || 'skipped'", required)
            self.assertEqual(re.findall(r"needs\.(\w+)\.result", required), jobs)
            for job in jobs[1:]:
                self.assertIn(f"if: inputs.needed && inputs.{flag}", workflow(filename, job))
            script = commands(filename, gate)
            for expected in ("success", "skipped"):
                good = ["success"] + [expected] * (len(jobs) - 1)
                for index, job in enumerate(jobs):
                    for status in ("success", "skipped", "failure", "cancelled"):
                        result = good.copy()
                        result[index] = status
                        with self.subTest(gate=gate, job=job, status=status, expected=expected):
                            run = subprocess.run(
                                ["bash", "-ec", script], stdout=subprocess.PIPE,
                                env={**os.environ, "RESULTS": " ".join(result), variable: expected},
                            )
                            self.assertEqual(run.returncode == 0, result == good)


# --- the command, against a throwaway repository -----------------------------

MANIFEST = """[package]
name = "{name}"
version = "{version}" # keep this comment
edition = "2021"

[dependencies.serde]
version = "{serde}"

[[example]]
name = "demo"
"""

LOCK = """# This file is automatically @generated by Cargo.
version = 4

[[package]]
name = "serde"
version = "{serde}"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "{checksum}"

[[package]]
name = "tellegen"
version = "{engine}"
dependencies = [
 "serde",
]

[[package]]
name = "tellegen-py"
version = "{wheel}"
dependencies = [
 "tellegen",
]
"""


class Command(unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = tempfile.TemporaryDirectory()
        self.repo = Path(self.tmp.name)
        self.git("init", "-q")
        self.release("0.6.0", "0.6.0")
        self.write("packages/svelte/src/Map.svelte", "<div></div>\n")
        self.write("docs/src/intro.md", "# Intro\n")
        self.green = self.commit("green on main")

    def tearDown(self) -> None:
        self.tmp.cleanup()

    def git(self, *args: str) -> str:
        env = dict(os.environ, GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL=os.devnull)
        return subprocess.check_output(
            [
                "git",
                "-c", "user.name=ci-scope",
                "-c", "user.email=ci-scope@example.invalid",
                "-c", "commit.gpgsign=false",
                "-c", "core.hooksPath=/dev/null",
                *args,
            ],
            cwd=self.repo,
            env=env,
            text=True,
        ).strip()

    def write(self, path: str, text: str) -> None:
        target = self.repo / path
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(text)

    def commit(self, message: str) -> str:
        self.git("add", "-A")
        self.git("commit", "-q", "--allow-empty", "-m", message)
        return self.git("rev-parse", "HEAD")

    def release(self, engine: str, wheel: str, serde: str = "1.0.0", changelog: str = "") -> None:
        self.write("crates/tellegen/Cargo.toml", MANIFEST.format(name="tellegen", version=engine, serde="1"))
        self.write("crates/tellegen-py/Cargo.toml", MANIFEST.format(name="tellegen-py", version=wheel, serde="1"))
        self.write(
            "Cargo.lock",
            LOCK.format(engine=engine, wheel=wheel, serde=serde, checksum=serde.replace(".", "") * 8),
        )
        self.write("crates/tellegen/CHANGELOG.md", f"# Changelog\n{changelog}")

    def run_scope(self, *args: str) -> dict:
        out = subprocess.run(
            [sys.executable, str(SCRIPT), *args],
            cwd=self.repo,
            check=True,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
        ).stdout
        result = dict(line.split("=", 1) for line in out.splitlines())
        self.assertEqual(set(result), set(scope.GATES))
        return {gate: value == "true" for gate, value in result.items()}

    def test_release_plz_pr(self) -> None:
        self.release("0.6.1", "0.6.1", changelog="\n## 0.6.1\n")
        self.commit("Release tellegen")
        self.assertEqual(self.run_scope("--base", "HEAD^1"), gates(*RUST))

    def test_release_checkout_wiring_does_not_run_the_solver_suite(self) -> None:
        path = ".github/workflows/gates-rust.yml"
        # Reproduce the optional checkout change in #719 along with its
        # release helper. A real change to any Rust job still runs Rust.
        current = workflow("gates-rust.yml")
        old = current.replace('      source_ref:\n'
                              '        description: Immutable source revision selected by a release caller.\n'
                              '        type: string\n'
                              '        default: ""\n', '')
        old = old.replace("          ref: ${{ inputs.source_ref }}\n", "")
        self.write(path, old)
        base = self.commit("Original checks")
        self.write(path, current)
        self.write(".github/scripts/release_plan.py", "# Release tooling\n")
        self.write(".github/workflows/release-crate.yml", "name: Release\n")
        self.commit("Choose the release source")
        self.assertEqual(self.run_scope("--base", base), gates("image"))
        self.write("apps/web/src/page.ts", "export {};\n")
        self.commit("Also edit the app")
        self.assertEqual(self.run_scope("--base", base), gates(*JS, *IMAGE))
        for before, after in [('default: ""', "default: main"),
                              ("ref: ${{ inputs.source_ref }}", "ref: main"),
                              ("cargo fmt", "cargo check"), ("actions/checkout@", "actions/checkout@1")]:
            with self.subTest(change=after):
                changed = current.replace(before, after, 1)
                self.assertNotEqual(changed, current)
                self.write(path, changed)
                self.commit("Change what CI runs")
                self.assertEqual(self.run_scope("--base", base), gates(*JS, *RUST, *IMAGE))

    def test_version_bump_that_leaves_the_wheel_behind(self) -> None:
        self.release("0.6.1", "0.6.0")
        self.commit("Bump the engine alone")
        self.assertEqual(self.run_scope("--base", "HEAD^1"), gates(*RUST, "python"))

    def test_lockfile_dependency_bump(self) -> None:
        self.release("0.6.1", "0.6.1", serde="1.0.1")
        self.commit("Bump serde with the release")
        self.assertEqual(self.run_scope("--base", "HEAD^1"), gates(*CI))

    def test_manifest_dependency_bump(self) -> None:
        text = (self.repo / "crates/tellegen/Cargo.toml").read_text()
        self.write("crates/tellegen/Cargo.toml", text.replace('version = "1"', 'version = "1.1"'))
        self.commit("Raise the serde floor")
        self.assertEqual(self.run_scope("--base", "HEAD^1"), gates(*CI))

    def test_push_to_main_counts_every_change_since_green(self) -> None:
        # A svelte change whose push run failed or was superseded, then a docs
        # change: the second push still owes the svelte change its gates.
        self.write("packages/svelte/src/Map.svelte", "<div>map</div>\n")
        self.commit("Merge the svelte change")
        self.write("docs/src/intro.md", "# Introduction\n")
        self.commit("Merge the docs change")
        self.assertEqual(self.run_scope("--base", self.green), gates(*JS, *IMAGE, "docs"))
        self.assertEqual(self.run_scope("--base", "HEAD^1"), gates("docs"))

    def test_rename_counts_both_sides(self) -> None:
        self.git("mv", "crates/tellegen/CHANGELOG.md", "docs/src/changelog.md")
        self.commit("Move the changelog")
        self.assertEqual(self.run_scope("--base", "HEAD^1"), gates(*RUST, "docs"))

    def test_uncertainty_runs_everything(self) -> None:
        everything = gates(*scope.GATES)
        self.assertEqual(self.run_scope(), everything)
        self.assertEqual(self.run_scope("--base", "HEAD"), everything)
        self.assertEqual(self.run_scope("--base", "0" * 40), everything)
        self.assertEqual(self.run_scope("--base", "HEAD^5"), everything)

    def test_unrelated_base_and_missing_manifest(self) -> None:
        unrelated = self.git("commit-tree", f"{self.green}^{{tree}}", "-m", "other history")
        self.write("docs/src/intro.md", "# Updated\n")
        self.commit("Update docs")
        self.assertEqual(self.run_scope("--base", unrelated), gates(*scope.GATES))
        self.git("rm", "-q", "crates/tellegen/Cargo.toml")
        self.commit("Drop a manifest")
        self.assertEqual(self.run_scope("--base", "HEAD^1"), gates(*scope.GATES))

    def test_workflow_base_selection(self) -> None:
        self.write("python/tests/test_mcp.py", "def test_example(): pass\n")
        parent = self.commit("Merge a test change")
        self.write("docs/src/intro.md", "# Intro revised\n")
        head = self.commit("Merge docs")
        self.write(".github/scripts/ci-scope.py", SCRIPT.read_text())
        selector = workflow("ci.yml", "scope").split("        run: |\n", 1)[1]
        output = self.repo / ".git/outputs"
        all_checks = gates(*scope.GATES)
        for event, base, expected in (
            ("pull_request", parent, gates("docs")),
            ("pull_request", self.green, all_checks),  # unexpected merge parent
            ("pull_request", "", all_checks),
            ("push", self.green, gates("python", "docs")),
            ("push", parent, gates("docs")),
            ("push", "invalid-sha", all_checks),
            ("push", "", all_checks),  # API failure
            ("push", "0" * 40, all_checks),  # missing commit and fetch failure
        ):
            with self.subTest(event=event, base=base):
                output.write_text("")
                # Stand in for the API and use a repository without a remote.
                subprocess.run(
                    ["bash", "-ec", 'gh() { test -n "$GREEN" && echo "$GREEN"; }\n' + textwrap.dedent(selector)],
                    cwd=self.repo, check=True, stderr=subprocess.PIPE,
                    env=dict(os.environ, EVENT=event, PR_BASE=base, GREEN=base, GITHUB_SHA=head,
                             GITHUB_OUTPUT=str(output), GITHUB_REPOSITORY="test/repo"),
                )
                self.assertEqual(dict(line.split("=") for line in output.read_text().splitlines()),
                                 {key: str(value).lower() for key, value in expected.items()})


if __name__ == "__main__":
    unittest.main(verbosity=1)
