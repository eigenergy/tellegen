# Contributing

## Before opening a pull request

Run the Rust and JavaScript checks locally.

```sh
just ci
```

This runs the checks defined in `gates-rust.yml` and `gates-js.yml` in order: formatting, clippy with warnings denied, cargo-deny, the EPL guard,
the workspace tests and each feature-specific test run, the wasm adapter, crate
packaging, then the JavaScript checks, package smoke tests, the web build, the
browser tests, and `npm audit`. Individual recipes are listed by `just`.

The `gates-python.yml` workflow builds and tests the Python wheel. See the
[Python guide](docs/src/python.md) to run those checks locally.

When a Chromium test fails in CI, download the matching shard's
`browser-failures` artifact from the workflow run. It includes the failed
assertion's page snapshot and Playwright trace when available. Open a trace
locally with `npx playwright show-trace path/to/trace.zip`. GitHub retains
these artifacts for seven days.

On same-repository pull requests and pushes to `main`, CI combines the checks
each changed file needs. Web-only edits run JavaScript and image checks.
App fixtures shared with Rust also run Rust tests. The WebMCP page and
challenge media run static JavaScript checks. Python test and lint changes
run the installed-wheel tests on both Python versions. Package changes,
including the root README, also build every platform wheel and the source
distribution. Forks and uncertain comparisons run all CI checks.
See the [CI selection rules](docs/src/deployment.md#ci-gates).

Run `python3 .github/scripts/test-ci-scope.py` after changing any workflow
or the inputs it reads. To preview the checks for committed changes, run
`python3 .github/scripts/ci-scope.py --base <ancestor>`.

## Rules CI checks on every pull request

`.github/scripts/pr-rules.py` fails a pull request that breaks one of these.
A maintainer can lift a rule with a label.

- **Releases are patches.** A changeset declares `patch`, and no commit
  subject, commit body or pull request title marks a breaking change (`feat!:`,
  `BREAKING CHANGE:`). Additions are patches too: a new export, option or
  field that leaves existing code working. A change that breaks existing code
  needs the `release:minor` label, so talk to a maintainer first.
- **At most 1,500 added lines**, not counting lockfiles, changelogs, generated
  files and test data. Split a larger change into pull requests that each do
  one thing. The `large-pr` label lifts this.
- **An owner reviews it** (`.github/CODEOWNERS`).

## Review criteria

- **Reuse before adding.** Look for an existing helper, component or solver
  before writing one. Number and unit formatting is in
  `packages/svelte/src/lib/format.ts`, colour scales in `colors.ts`, time
  series charts in `components/dynamics/TraceChart.svelte`, the list of
  calculations in `@tellegen/engine`. In the engine, case parsing, admittance
  matrices and branch flows come from PowerIO, and sensitivities go through
  `crates/tellegen/src/sens`.
- **The library does not depend on the demo.** `packages/*` is what other
  people build apps with; `apps/web` is one app built with it. Anything a
  second app would need belongs in a package, and anything specific to
  tellegen.dev belongs in `apps/web`.
- **Experimental features stay off by default** and behind their feature flag
  or setting until a maintainer turns them on.
- **Docs describe the code as it is.** Update the page under `docs/src/` in the
  same pull request, in plain words, without version numbers typed by hand.

## Interface conventions

- Start with the selected network, the calculation and its result. Keep the
  main action beside the reading it changes. Put settings and diagnostics
  within reach of that action. Keep failed, stale and partial results visible.
- Use `PanelFrame` for a workspace tool. Keep `title` descriptive and
  `tabLabel` short. Request `activeWidth` when alternatives need to sit
  side by side. Leave space to select equipment on the map or diagram.
- Use the type, spacing and surface tokens in
  `packages/svelte/src/lib/styles.css`. Use `--accent` for selection and
  focus. Reserve amber and red marks for limits and warnings, with a text
  label in `--text-warning` or `--text-danger`.
- Align numbers with tabular figures. State units and the reference for each
  change. Label missing values and keep precise values available. Use the
  same quantity and scale for the map, its key and the inspector.
- Check a narrow screen, both themes and reduced motion. Follow a selection
  with the keyboard. When a control disappears, move focus to the result or
  back to the control that opened it. Keep actions usable without hover.

## Changesets

A pull request that changes `packages/engine`, `packages/svelte`,
`packages/webmcp` or `packages/analytics` needs a changeset, or the change
ships in no package release:

```sh
npm run changeset
```

Commit the file it writes, with `patch` as the bump. A pull request that
changes only `apps/web`, `examples/`, or the Rust crates needs none: the
`tellegen` crate's changelog lists each merged pull request under its title, so
write the title for a reader of the changelog. Start it with `feat:` for
something new or `fix:` for a fix to file it under Added or Fixed; anything
else goes under Changed.

## Merging

Every pull request is merged with a merge commit. Do not squash and do not
rebase-merge: the generated release pull requests are recognised by their
release commit, and contributors' commits and trailers stay as they wrote them.

## Releases

Nobody tags by hand. Two bots open version pull requests on every push to
`main`: release-plz for the `tellegen` crate (`release-plz-main`) and
changesets for the npm packages (`changeset-release/main`). Reviewing and
merging those pull requests starts the release to crates.io or npm. The workflows
authenticate through OIDC trusted publishing.

## Reporting problems

Use the issue templates. Security reports go through GitHub's private
vulnerability reporting, described in [SECURITY.md](SECURITY.md).
