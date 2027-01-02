# Settings

Open **Edit → Settings** on a desktop or **Menu → Settings** on a
phone. You can also open **Settings** from the panel toolbar. For a
distribution case, choose **Power flow settings** in **Network** or
**Saved studies** to open the same panel.

Calculation settings belong to the selected case. To apply a numeric
value, enter it and leave the field. Clear the field to restore the case
default. A valid change starts the calculation. If you cancel or the
calculation fails, the previous result keeps the settings that produced
it. Load edits and sensitivities use those settings until a run succeeds.

Check model choices before changing numerical tolerances. A load envelope
changes the equations. Angle and thermal limits change the feasible
dispatches in DC OPF. For a distribution case with unsupplied islands,
review the exclusions and choose **Solve energized network**. Changing a
setting also runs on the energized islands. A successful run retains
that selection when you save and reopen the case.

## Scope and defaults

| Scope | Storage | Examples |
| --- | --- | --- |
| Calculation | Case and saved result | Multiconductor PF options, AC PF starting voltages, Newton iterations, tolerances and reactive limits, DC OPF limit enforcement |
| Display preferences | This browser | Theme, bus sizing, preferred coloring, map colours, translucent popups, motion |
| View state | Existing view controls | Camera, selection, map/diagram mode and panel positions |

A [hosted case](deployment.md#hosted-distribution-cases) can supply
`pf_options` in `distribution-cases.json`. The shared resolver validates
the ten multiconductor options. An unknown or invalid option makes that
case unavailable.

Calculation settings start with engine defaults. A hosted case or reopened study can supply its own baseline, and explicit overrides take precedence. **Restore defaults** clears the overrides for the selected calculation on this case, reruns it with the case baseline, and resets this browser’s display preferences. If browser preference storage is unavailable, changes remain usable for the current visit and a message identifies the persistence failure.

All ten multiconductor PF options are described in the [power-flow guide](multiconductor-pf.md). Balanced AC PF starts flat by default. Choose **From case** for stored voltages. **Solver** controls restarts and reactive limits. Open **Tolerances** to change the power mismatch and reactive limit thresholds in per unit.

| AC PF option | Default | Effect |
| --- | --- | --- |
| start | flat | Choose flat or case voltages for the first attempt. |
| fallback_to_flat | true | Retry flat after a failed case start. |
| restarts | 4 | Try up to four perturbed starts after the initial attempts. Zero disables them. |
| max_iterations | 50 | Limit the Newton steps per round on each start. |
| tolerance | 1e-8 | Stop when the largest absolute power mismatch is below this threshold. |
| enforce_q_limits | true | Switch PV buses to PQ when the total reactive output exceeds the bus limits. |
| q_limit_tolerance | 1e-6 | Allow this much excess reactive output before switching. |
| max_q_rounds | 12 | Limit the number of rounds per start, including the initial solve. |

The iteration count includes all Newton steps across starts and rounds. Turning reactive limits off can leave generators outside their capability. Review those limits before using the result.

For DC OPF, `angle_difference` selects the branch angle limits. Set
`thermal` to `"all"`, `"rated"` or an explicit selection such as
`{ "branches": [ELEMENT_KEYS] }`. For optional lazy enforcement, use
`null` or a configuration such as
`{ "max_rounds": 20, "near_binding": 0.98 }`.

For AC OPF, enter **Time limit (s)** in Settings to bound one solve,
including its starting point and recovery attempts. Fractional seconds are
allowed. Clear the field to restore the case default. The engine default
has no deadline. A stop leaves the last accepted solution on screen.
**Run again** retries the interrupted settings. To allow more time, change
the limit in Settings. Update the separate AC OPF solver asset before
setting a deadline on a scenario comparison. Earlier assets accept the
default. Load-service diagnosis requires the default solver controls.

The Rust resolver owns calculation defaults and validation. Generated TypeScript descriptors expose labels, units, types, defaults and constraints. The running engine's catalog reports its build capabilities. Unknown or unsupported settings and invalid combinations are rejected before selected state changes. A partial nested option object is replaced as a unit and its omitted fields receive that option's typed defaults.

Enable **Experimental features** to use
[OpenDSS time simulation](multiconductor-pf.md#simulate-an-opendss-time-run-in-the-app),
[dynamic simulation](dynamics.md)
and, when the host supplies a solver, [water networks](water-networks.md).
This preference starts off. Turning it off hides open water cases.

Under **General**, **Map colours** chooses the ramp for prices, voltage
magnitude, demand and water velocity: Verdigris (the default), Magma,
Viridis, Cividis or Graphite. Each has a light-map form, darker for higher
values, and a dark-map form, brighter for higher values, and the map follows
the theme. Voltage angle and price sensitivity keep one diverging scale,
emerald below and amethyst above. **Translucent popups** frosts menus,
tooltips and cards over the map; the system's reduced-transparency setting
makes them opaque. **Motion** animates power along lines at a speed that
grows with the power carried, sends a ring out from the bus whose price
sensitivity is shown, and eases bus colours to a new solution. The system's
reduced-motion setting turns motion off as well.

## TypeScript

For a PowerIO multiconductor module in `module_json`, set the damping
factor and run the calculation locally. Pass an `AbortSignal` to allow
the caller to cancel the run.

```ts
import {
  describeSettings,
  resolveSettings,
  calculateWithSettings
} from '@tellegen/engine';

export async function solveFeeder(module_json: string, signal?: AbortSignal) {
  const catalog = await describeSettings();
  const settings = {
    calculation: 'mc_ac_pf' as const,
    overrides: { damping: 0.8 }
  };
  const resolved = await resolveSettings(settings);
  const result = await calculateWithSettings({ module_json, settings }, signal);
  return { catalog, resolved, result };
}
```

For a host that explicitly sends the module to a server with
[compute enabled](deployment.md#server-compute), import
`createSettingsHttpClient` from the engine and use
`createSettingsHttpClient('/api').calculate({ module_json, settings }, signal)`.

A resolved response carries `version`, `calculation`, `engine_defaults`, the full `baseline`, the supplied `overrides`, and full `effective` settings. The calculation response pairs these settings with its existing solver result. Multiconductor results retain load-model qualification and excluded-island source information.

For an interactive Svelte host, `controller.inspectSettings(case)` reads next-run and accepted-result settings. `controller.updateSettings(case, calculation, patch, expectedSettingsRevision)` checks every requested setting before updating the case. If one is invalid, the whole update is rejected. Pass `true` as the final argument to restore the case defaults. Call `controller.runSettings(case, signal)` to run the selected calculation. The controller rejects changes during a calculation and rechecks the revision after asynchronous validation. Display preferences are available through `app.preferences.inspect()`, `update(patch)` and `reset()`.

`createStudy(input, formulation, { settings })` and Rust `Study::new_with_settings` retain accepted options for later edits and sensitivities. PowerIO saves of such a Study carry a `tellegen.calculation_settings` extension: `{ "version": 1, "calculation": "dcopf", "overrides": { … } }`, where `overrides` holds only the options whose values differ from the engine defaults. A later engine therefore applies its own defaults to everything the user never changed. A saved DC OPF instance states the actual active angle/thermal constraints; lazy enforcement does not remove its original enforceable limits.

Reopening restores the recorded options over the current engine defaults. A recorded option this engine does not know, such as one written by a newer version, is dropped with a warning rather than refusing the file: Rust `Study::new` reports it in a `settings_ignored` diagnostic with every calculation, and the Svelte app logs it when the file opens. `Study::new` also ignores, with the same diagnostic, a record of another format version and settings recorded for a different calculation than the one it opens. Known options keep their full validation. Legacy inputs without this extension retain their existing defaults and do not acquire invented historical source information. Existing versioned multiconductor snapshots keep their own effective options and replay checks.

To save an edited balanced network, call
`exportNetworkCase(moduleJson, edits, "pio-module", accepted)` with the resolved
settings from a successful calculation. The module records only the options
that differ from engine defaults. Before the first successful calculation,
omit the fourth argument to keep the file's existing settings. The exporter
handles other metadata inside the engine, including integer identifiers
larger than JavaScript's safe range. Text formats take no settings argument.

## Native and CLI

```rust,ignore
use tellegen::settings::{Calculation, CalculationRequest, SettingsRequest};

let settings = SettingsRequest::new(Calculation::McAcPf).with_overrides(overrides);
let resolved = tellegen::settings::resolve(&settings)?;
let request = CalculationRequest::new(module_json, settings).with_energized_only(true);
let result = tellegen::settings::calculate(&request, cancel_flag)?;
let catalog = tellegen::settings::describe();
```

`Calculation` names a calculation; its JSON form is the wire name (`"mc_ac_pf"`, `"dcopf"`, `"acpf"`, `"dcpf"`, `"socwr"`, `"acopf"`), which `as_str`, `Display` and `FromStr` also use. The request and result types are `#[non_exhaustive]`, so build requests with `new` and the `with_*` methods.

```sh
tellegen settings describe
printf '%s' '{"calculation":"mc_ac_pf","overrides":{"damping":0.8}}' | tellegen settings resolve
tellegen calculate < calculation-request.json
tellegen solve-mc '@pf-options.json' < case.pio.json
```

`tellegen solve-mc` resolves its options through the same resolver, so an unknown option key is an error rather than being ignored. The `output` and `profile` keys choose the printed view and are removed before resolution ([Multiconductor power flow](multiconductor-pf.md)).

`tellegen describe` includes the settings catalog and calculation request schema. Existing solve commands remain available. A calculation request contains a `module_json` string, `settings`, optional balanced-network `edits`, and optional `energized_only` (multiconductor PF only). Multiconductor load edits belong in the input module.

## HTTP and WebMCP

- `GET /api/settings` describes settings supported by this server.
- `POST /api/settings/resolve` accepts a settings request and returns resolved settings without running a solver.
- `POST /api/calculate` accepts a calculation request. The server must have compute enabled. Its request rate, concurrent calculation limit and timeout apply. A declared body larger than 64 MiB receives HTTP 413 before entering the queue. The server reads the body after a calculation slot opens, within the calculation timeout. Requests never modify shared hosted-case state. Legacy solve-stream and sensitivity fallbacks that cannot carry custom settings are refused rather than silently using defaults.

WebMCP exposes `inspect_settings`, `update_settings`, `reset_settings`, and `run_calculation`. Inspection defaults to calculation settings; use `scope: "display"` for browser preferences or `field` to inspect one calculation-setting descriptor. Calculation mutations require `case_id`, `expected_revision`, and `settings_revision`; display mutations require the preference revision. `update_settings` accepts `patch` and optional `calculation`. Updates and resets configure the next run. Call `run_calculation` with the current case and settings revisions to start it. Saved Study views remain read-only. The existing `solve_multiconductor_pf` tool and its `max_iterations` argument remain available.

Backend URLs, asset locations and application branding remain embedding configuration rather than user preferences.
