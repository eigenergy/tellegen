# Release Tellegen

Use this guide for versioning, CI checks and publication. For a failed
upload, check [archives and registry checksums](release-receipts.md)
before retrying. The [hosted application](deployment.md) deploys separately.

The public browser surfaces are `@tellegen/engine`, `@tellegen/svelte`,
`@tellegen/webmcp` and `@tellegen/analytics`.

The stable release covers these interfaces and examples.

- `crates/tellegen` Rust API layer, including the serde request and response
  shapes in `src/api.rs`
- `crates/tellegen-wasm` wasm adapter
- `packages/engine` TypeScript package, generated TypeScript types, and browser
  wasm entry points
- `packages/svelte` Svelte component package
- `packages/webmcp` WebMCP tool definitions and runtime validation without a UI
  framework dependency
- `packages/analytics` allowlisted usage analytics with a first-party Umami
  Cloud sender, no dependencies
- examples under `examples/`.

The hosted demo under `apps/web` is one consumer of the packages. It keeps
routes, SEO, credits, privacy, and deployment specific behavior.

<a id="release-architecture-javascript-workspace"></a>

## JavaScript workspace

These npm workspaces share the root `package-lock.json`.

- `packages/engine`
- `packages/webmcp`
- `packages/analytics`
- `packages/svelte`
- `apps/web`
- `examples/browser-minimal`
- `examples/svelte-minimal`.

Install JavaScript dependencies from the repository root.

```sh
npm ci
```

The root scripts build the packages in dependency order.

- `npm run wasm` builds the browser engine in `packages/engine`. The two
  [WASI solvers](../src/deployment.md#release-architecture-separate-ac-opf-download) build separately.
- `npm run build:engine` builds `@tellegen/engine`
- `npm run build:webmcp` builds `@tellegen/webmcp`
- `npm run build:analytics` builds `@tellegen/analytics`
- `npm run build:svelte` builds `@tellegen/svelte`
- `npm run build:example` builds both downstream examples
- `npm run check:web`, `npm run build:web`, and `npm run smoke:web` type-check, build, and smoke-test the
  hosted demo
- `npm run pack:engine` previews the engine npm package contents
- `npm run pack:webmcp` previews the WebMCP npm package contents
- `npm run pack:analytics` previews the analytics npm package contents
- `npm run pack:svelte` previews the Svelte npm package contents.

After `npm run build:engine`, run `npm run test:import` to build the browser
example and install the packed engine in a temporary project. The check
imports the public entry points, verifies the assets and source maps, and
checks the declarations with strict TypeScript and only ES2022 and DOM types.

<a id="release-architecture-versioning"></a>

## Versioning

The four npm packages use independent versions. The automated workflow
accepts patch bumps for fixes and compatible additions, including optional
fields and component props with defaults.

Discuss breaking changes with a maintainer first. Removing an export,
requiring a previously optional field, or changing tags, units or serialized
data can break existing callers. Check exhaustive matches when adding enum
values. For stable `0.x` releases, a breaking commit in the Rust crate since
its last tag advances Rust and Python together by one minor version. Each npm
package takes the highest bump in its pending changesets. Both exceptions to
the usual patch policy require the `release:minor` label on the feature PR.
After `1.0`, breaking changes to a public API require a major version.

<a id="release-architecture-saved-cases"></a>

### Saved cases

Tellegen saves the materialized network as a stored PowerIO module. The module
keeps applicable records, severs source linkage invalidated by edits, and adds
descriptive edit history. Loading it starts a fresh runtime `Study` at the
saved point. Its history records transformations applied to the stored value.

Exact OPF results are stored as PowerIO solution modules containing the
instance that was solved.

<a id="release-architecture-releasing"></a>

## Releasing

On pushes to `main`, `release-crate.yml` maintains one version pull request
from `release-plz-main`. It runs release-plz for the Rust crate, keeps the
Python version in sync and applies pending npm Changesets. A release can
cover Rust and Python, npm packages, or both.

Check `.github/release.json` in the pull request for the base commit, version
changes and expected artifacts. Review the changelogs, Rust API comparison
and CI results. If `main` moves, wait for a fresh proposal and review it
again. Merging with a merge commit starts publication.

Both `release-crate.yml` and `release-npm.yml` verify the merged bot pull
request. They replay the version patch on the recorded base and require the
merge tree to match the reviewed head. Each workflow starts only the
publishers for the listed targets. They use the reviewed head as the source
and create the tags automatically.

If a job stops, follow the recovery steps for a
[version update](release-receipts.md#recover-an-interrupted-version-update)
or a [partial release](release-receipts.md#recover-an-interrupted-release).
Keep the original receipts and retry only missing artifacts. Stop on a
conflicting checksum or tag. Never replace published files or move a tag.

<a id="release-architecture-enabling-the-pipeline"></a>

### Enabling the pipeline

Restrict the `release-bot` environment and each registry environment to
`main`. Install the release GitHub App on this repository with write access
to contents and pull requests. Its account must match `BOT` in
`.github/scripts/release_plan.py`. Set `RELEASE_PLZ_APP_ID` as a variable
and store `RELEASE_PLZ_APP_PRIVATE_KEY` as a secret in `release-bot`. Keep
branch protections in force for the app.

A read-only job generates the version patch. A fresh runner checks branch
ownership, the patch digest, the allowed edits, the tree and the manifest
before requesting an app token to update the proposal. Package builds run
without registry credentials.

Configure each registry's trusted publisher for this repository, workflow
filename and environment. Only the upload jobs get OIDC permissions.

| Registry | Workflow and environment |
| --- | --- |
| crates.io | `release-crate.yml` in `crates-io` |
| npm, for each package | `release-npm.yml` in `npm` |
| PyPI | `release-python.yml` in `pypi` |

Set the repository variable `TELLEGEN_RELEASE_ENABLED=true` after verifying
these bindings. A manual release run on `main` can publish. Use
[Package Inspect](#inspecting-an-artifact) to examine archives without
publishing. [Demo deployment](deployment.md#github-actions-deploy) has its own switch and
can deploy the latest `main` push that passed CI independently of publication.

### Separate AC OPF and water downloads

After the crate upload is verified, `release-acopf.yml` builds both WASI
reactors from the stable tag and attaches them to the GitHub release.
Check the [required files and notices](../src/deployment.md#release-architecture-separate-ac-opf-download).
The upload job compares existing assets byte for byte before attaching
missing files.

<a id="release-architecture-packages"></a>

### Packages

Commit a changeset for each change to `@tellegen/engine`, `@tellegen/svelte`,
`@tellegen/webmcp` or `@tellegen/analytics`. Run `npm run changeset` from the
repository root. The version workflow updates package manifests, changelogs,
generated types and the lockfile.

After Rust and JavaScript checks pass, `release-npm.yml` packs the reviewed
packages. It publishes with provenance in dependency order, checking each
tarball's integrity and distribution tag before proceeding. Prereleases
use their Changesets tag and stay off `latest`. When both change, the engine
ships before Svelte. The workflow creates Git tags of the form
`@tellegen/<name>@X.Y.Z` after verifying the full set.

<a id="release-architecture-crate"></a>

### Crate

Only `tellegen` publishes to crates.io. The Rust checks build the archive
against registry dependencies with the same feature list used for the
release pull request's API comparison.

```sh
cargo package -p tellegen --locked --features sensitivity,mc-pf,conic,acopf,mc-opf,ots,schema,contingency
```

`release-crate.yml` verifies the registry checksum, the `vX.Y.Z` tag at the
reviewed head and the published GitHub release before starting the solver
downloads and dispatching `release-python.yml` on `main`. Both workflows
verify the tag against the merged version pull request.

The Python workflow checks that the binding version matches the tag,
tests the installed extension on Python 3.11 and 3.13, and builds five
platform wheels and a source distribution. The
[registry checks](release-receipts.md) cover every file.

<a id="release-architecture-inspecting-an-artifact"></a>

### Inspecting an artifact

Run `package-inspect.yml` manually to download the Cargo archive and all
four npm tarballs for inspection. Publishers build their own artifacts
from the verified source.

<a id="release-architecture-changelogs"></a>

### Changelogs

The version workflow generates `CHANGELOG.md` in `crates/tellegen` and in
each npm package. The root `CHANGELOG.md` archives releases before the split.
Leave these files to the generators.

release-plz reads the crate's history one commit at a time and can miss a
breaking commit on a branch that merged main before it landed. It then
proposes a patch. `.github/scripts/raise_crate_minor.py` reads every commit
since the last crate tag, as the version check does, and moves that proposal
to the next minor when one of them is breaking.

`.github/scripts/write-crate-changelog.py` fills the new release-plz section
from first-parent merges since the last crate tag. It includes changes to the
crate, the Python binding and relevant workspace dependencies. The pull
request title supplies the entry. A `feat:` title goes under Added and a
`fix:` title goes under Fixed. The script records both POUNCE versions for a
paired update and skips other Dependabot updates and version merges.
Release-plz uses this section for the GitHub release.

<a id="release-architecture-ci-gates"></a>

<a id="ci-gates"></a>

## Continuous integration checks

`.github/workflows/gates-rust.yml` and `.github/workflows/gates-js.yml` define
the Rust and JavaScript checks used for pull requests and pushes to `main`.
Before uploading packages, the crate release runs the Rust checks and the npm
release runs both. Add shared checks to those workflow files.

CI combines the checks each changed path needs. On a same-repository pull
request, `.github/scripts/ci-scope.py` compares the merge commit with its
first parent. On `main`, it compares with the last commit that passed CI.
Changes from failed or superseded runs still count. A fork, an unknown path,
a missing or unrelated base, a failed or empty diff, or a change to `ci.yml`
runs all applicable CI checks. Selector edits also run the full suite when
they accompany changes outside the listed CI scripts and maintainer guides.

| Changes confined to | CI work |
| --- | --- |
| Rust lint settings or the PowerIO pin guard | Rust lint and packaging, plus CI script tests for the guard |
| WebMCP documentation, challenge media or the capacity-plan evidence harness | Static JavaScript checks, including table and evidence tests |
| Web app or npm packages, including workers | Full JavaScript checks and image build. Shared cases and engine JSON schemas also run Rust checks |
| Python tests or lint settings | Tests against an installed wheel on both Python versions |
| Python package or root README | Installed-wheel tests, all platform wheels and the source distribution. Shared examples and schemas also exercise their consumers |
| Deployment scripts, release helpers and CI tests | The image job tests the scripts without building a container |
| CI selector, alone or with scripts in `TESTED_SCRIPTS` and Markdown under `docs/maintainers/` | The image job runs script tests, including checks against the workflows and Dockerfile |
| Publishing workflows or release-only checkout wiring in a shared workflow | The image job checks publisher sources, receipts and checkout defaults without rebuilding the application |
| Cargo dependency or workspace manifest | Full Rust, JavaScript, Python and image checks |

CI omits `source_ref` when it calls a shared workflow. To identify release-only
checkout changes, the selector compares the two workflow revisions after
removing the optional empty input and its direct use in `actions/checkout`.
A change to an action pin, a command, a nonempty default or any other part
of the workflow still selects the corresponding full checks. Each additional
file in the same PR contributes its own checks.

An aligned version bump that changes only `tellegen` and `tellegen-py` versions
in their manifests and `Cargo.lock` runs the Rust checks. The required
`rust / rust` and `js / js` checks verify the results of each selected job.
Unexpected skips fail those checks. The required `image` job builds and
smoke-tests the container on affected pull requests. Deployment builds the
image on `main`. Release workflows run their full checks.

A copy of the repository, such as a private mirror, can turn on Actions and
run these checks without publishing anything. Deployment and every release
workflow need the repository variables `TELLEGEN_DEPLOY_ENABLED` and
`TELLEGEN_RELEASE_ENABLED`, which a copy does not have. The documentation
site deploys only from `eigenergy/tellegen`.

Run `python3 .github/scripts/test-ci-scope.py` to compare the selection rules
with the paths the workflows and Dockerfile read. The image job runs these
tests when a monitored workflow changes, even when the container build can
skip. Update the rules and tests when a check starts reading a new path.

The Rust workflow runs `cargo fmt --check`, clippy with warnings denied on the
shipping crates, `cargo-deny`, the EPL guard, the workspace tests, and the engine's
`conic` tests. It tests `tellegen-wasm` separately with
`conic,synth,rms,rms-experimental,powerio-collections,contingency` because the
adapter's default feature list is empty. It runs the workspace and OPF tests
again on a 64-bit ARM runner. It also builds the crates.io archive
with the [crate packaging command](#crate).

The JavaScript jobs install dependencies from the root lockfile. CI checks and packs
`packages/webmcp` and `packages/analytics`, then builds and checks `packages/engine`
before `packages/svelte`. It tests engine imports, installs the packed Svelte
package in a temporary app, builds the hosted demo, and runs its browser tests. `just ci`
runs everything locally.

## Weekly dependency updates

Dependabot opens up to two version pull requests at a time per ecosystem.
It groups weekly Cargo, npm and GitHub Actions patch and minor updates.
PowerIO and POUNCE each keep a coordinated group. Deck.gl and npm development
tools also keep separate groups. Other majors receive individual review.
The existing MapLibre and TypeScript major holds stay in place. In-range
npm updates keep the published peer dependency floors. Dependabot alerts
and automated security updates require separate repository settings. When
enabled, security updates can arrive between weekly runs.

The read-only Dependency audit workflow checks the default branch daily,
including days without a push. It runs Cargo advisory checks and the same
high-severity npm audit as CI. A failure appears in the Actions run. The
workflow covers Cargo and npm dependencies only. It does not open pull
requests, publish packages or change Dependabot settings.
