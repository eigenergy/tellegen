# Contributing

Use the [local setup guide](docs/README.md#run-the-application-locally)
to build the application and [check the book](docs/README.md#check-the-book)
after editing documentation. For the hosted site, see
[deployment and staging](docs/maintainers/deployment.md).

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
See the [CI selection rules](docs/maintainers/releases.md#continuous-integration-checks).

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
- Put network commands in the existing File, Edit, View, Calculation and
  Help menus. Compact layouts put them in Menu and Network. Share the
  command and its availability across menus, shortcuts and the palette.
  Only the displayed canvas handles Fit. A saved study owns its readings.
- Keep results in the panel. Use `SelectionInspector` to follow a bus or
  circuit on the map. Show the same readings and edits in the panel on a
  phone or diagram. Give the selection a single owner, clear of the scales
  and tools. Keep transient hover and the effect of an edit distinct.
  Group related results with `StatBoxes` and a plain sentence.
- Use the type, spacing and surface tokens in
  `packages/svelte/src/lib/styles.css`. Use `--accent` for selection and
  focus. Reserve amber and red marks for limits and warnings, with a text
  label in `--text-warning` or `--text-danger`.
- Align numbers with tabular figures. State units and the reference for each
  change. Label missing values and keep precise values available. Use the
  same quantity and scale for the map, its key and the inspector. Label
  clipped ends and use the observed range when percentiles hide a sparse
  signal. During a drag, keep the reference and colour scale fixed.
- Draw a rated line as a channel and its fill, with
  `packages/svelte/src/lib/channels.ts`. The pale track is as wide as the
  rating allows and the fill inside it is the loading, so the gap between
  them is the margin. A line at its rating fills its channel, and a line
  over it spills past the edge. Put a `LineSample` beside a line's numbers
  in a panel, so a row shows the line as the map draws it.
- Draw what an analysis would change on the network itself, with the marks
  in `packages/svelte/src/lib/network-marks.ts`. Grey, amber and red stay
  with the solved state. Purple loads a line further and green relieves it,
  as on the price-change ramp. The ink tints the line's channel and edges
  its fill by the size of the change. A ring marks a bus whose generation
  responds, and an empty channel is out of service. Build a `NetworkMarks`
  from the result, set `basis` to `estimate` for a linearization or
  `solved` for a re-solve, and assign it to `AppState.networkMarks` while
  the result is on screen. Show `MarksKey`, or rows with `LineSample`,
  beside the reading. Add a tone or shape there before drawing a one-off
  layer. For a contingency, pass the study’s base and post-contingency
  readings to `contingencyMarks`. Keep the dispatch, terminal, rating set
  and monitoring limits together. Clear the marks when inspection ends.
  A reporting threshold does not change the equipment rating.
- Mark a selected or current row with `--accent-soft` behind it, and set a
  note apart with space or a rule above it. A coloured bar down one edge is
  not used.
- Do not separate facts with a centred dot or any other ornament. Use a
  comma, a colon or parentheses in a sentence, and separate elements with
  spacing in a row. Leave out a status word that says nothing: show a state
  only when it differs from the ordinary one.
- Check a narrow screen, both themes and reduced motion. Follow a selection
  with the keyboard. When a control disappears, move focus to the result or
  back to the control that opened it. Keep actions usable without hover.

### Simulations and equipment models

- Keep the network visible. Put playback or live controls, simulated time
  and plots in one bottom dock. Distinguish pace from integration step.
  Show where a disturbance occurred and when it was applied and cleared.
- Link plot windows and cursors across quantities. Use one unit per plot
  and the same trace colour for a given machine throughout the view.
  Extend `TraceChart` for shared interactions. For a frequency response,
  align magnitude (dB) and phase (degrees) on a logarithmic axis in Hz.
- Select the same unit in the network, parameter editor and block diagram.
  Keep symbols, values, units and per-unit bases together. Preserve the
  opened values for undo, check the model revision before applying edits
  and mark results that predate the change. Make port connections possible
  with a keyboard or taps. Scope editing shortcuts to the focused view.

## Changesets

For changes to `packages/engine`, `packages/svelte`, `packages/webmcp` or
`packages/analytics`, run `npm run changeset` and commit the generated file
with a `patch` bump by default. Changes confined to `apps/web`, `examples/` or
the Rust crates need no changeset.

For a maintainer-approved breaking change in a stable `0.x` release, use the
`release:minor` label. Mark the commit changing the Rust crate with `!` before
the colon, as in `feat!:`. For npm, declare `minor` in the changeset for each
affected package. Describe how existing callers should migrate.

Write the pull request title for readers of the crate changelog. Use `feat:`
for an addition and `fix:` for a fix.

## Merging

Use a merge commit for every pull request. This preserves contributor commits
and trailers and lets the release workflows verify both parents.

## Releases

One pull request from `release-plz-main` covers all pending versions. Review
`.github/release.json`, the changelogs and the checks against current `main`.
If the base changes, wait for the bot to refresh the proposal and review it
again. Merging starts publication for the listed targets. The workflows create
the tags.

See [release setup and publication](docs/maintainers/releases.md#releasing) and
[recovery after an interrupted release](docs/maintainers/release-receipts.md#recover-an-interrupted-release).

## Reporting problems

Use the issue templates. Security reports go through GitHub's private
vulnerability reporting, described in [SECURITY.md](SECURITY.md).
