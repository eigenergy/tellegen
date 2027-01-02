# WebMCP

WebMCP lets an agent call the tools in your Tellegen tab. It can inspect
the current network, request a calculation and explain selected results.
Open **Agent** and choose **Connect** to check availability and permissions.
You can keep using the workspace without an agent.

## Getting started {#getting-started}

### 1. Open Tellegen in a browser that has WebMCP

Open <https://tellegen.dev> in a desktop browser and check **Agent → Connect**.

<!-- webmcp:status:start -->
| The Connect tab says | What to do |
| --- | --- |
| Loading… | Wait. It changes within a few seconds. |
| Tools ready | The page has registered tools. Select this tab in a WebMCP client and ask it to list the Tellegen tools. The page cannot tell whether a client is connected. |
| WebMCP unavailable here | This page cannot register tools. You can continue without an agent. To try WebMCP, open the address shown and look for the testing flag. If present, enable it and relaunch. |
| Needs Chrome 149+ (or Edge 150+) | Update the browser to the version named. |
| Not available in this browser | Continue using the workspace here. For agent tools, try a desktop browser that exposes WebMCP. |
| WebMCP access blocked | The browser blocked page tools. Keep working here or check site permissions. |
| Tools failed to load | Check **Details** and save your work before reloading. |
<!-- webmcp:status:end -->

Expand **tools in this tab** to see the actual registered names and why
some tools are unavailable. The set changes with settings, case access and
solve status. A browser version alone cannot establish support.

### 2. Connect an agent

Select the tab where you opened Tellegen in a client with WebMCP support.
Ask the client to list its page tools and look for `inspect_case` and
`query_network`. If it cannot find them, check the selected tab and the
client’s site tool permissions. Client setup varies by version.

**ChatGPT desktop app.** Open <https://tellegen.dev> in the app's built-in
browser and ask. Check **Site tools** in the address bar. If the button is missing, check **Settings >
Browser > Permissions > Enable site tools**.

**Claude Code with the Claude in Chrome extension.** Install
[Claude in Chrome](https://code.claude.com/docs/en/chrome), sign it in to the
same account as Claude Code, and start Claude Code with `claude --chrome`. It
needs a Claude plan signed in with `/login`, not an API key. Claude does not
automatically discover page tools in every configuration. Ask it to list the tools available on the Tellegen tab.

**Any MCP client with Chrome DevTools MCP** (Claude Code, Codex CLI, Cursor).
Add Google's
[Chrome DevTools MCP](https://github.com/ChromeDevTools/chrome-devtools-mcp)
server with its WebMCP tools turned on:

```sh
# Claude Code
claude mcp add chrome-devtools --scope user -- npx chrome-devtools-mcp@latest --categoryExperimentalWebmcp=true --chromeArg=--enable-features=WebMCP
# Codex CLI
codex mcp add chrome-devtools -- npx chrome-devtools-mcp@latest --categoryExperimentalWebmcp=true --chromeArg=--enable-features=WebMCP
```

It needs Node.js and Chrome 150 or later. The server starts its own browser
window with its own profile; `--enable-features=WebMCP` turns WebMCP on in
that window for every address, so this route also works for a local copy.
To use Brave or another Chromium browser instead of Chrome, add
`--executablePath` with the path to it. Ask the agent to open
<https://tellegen.dev> and list its WebMCP tools.

### 3. Solve the public four-wire feeder

1. In **Saved studies**, choose the four-wire example from the list.
   Tellegen opens a local copy named `pf_3ph_line` with access off.
2. In **Agent**, verify the case and choose **Allow read access**. Turn on
   **Modify requests** so the agent can request a solve.
3. Copy the prompt from **Connect** into your agent.

> Solve only the four-wire example pf_3ph_line. Report convergence and any
> load model changes. Explain the load bus phase voltages to ground in V
> and neutral current in A.

Review **Run calculation** and its settings. **Confirm once** replaces the
displayed result. You can decline. Allow read access again for the new result.
Check calls in **Activity** and choose **Revoke access** when finished.

The agent should call `inspect_case` and pass `case_id` and `revision`
(as `expected_revision`) to `solve_multiconductor_pf`. With the example
defaults, the voltage envelope modifies one load branch. The result converges
for that model. The load bus has about 222, 229 and 214 V to ground and
46.6 A in the neutral. Unequal phase currents leave a nonzero neutral
current. These values alone do not establish a thermal overload.

To request only the load bus, use `query_network` with the new revision.

```json
{
  "case_id": "<case_id>",
  "expected_revision": "<revision>",
  "element_kind": "bus",
  "sort_by": "demand_mw",
  "fields": ["terminal_values"],
  "limit": 1
}
```

### Check a balanced network

On a solved balanced network, ask for the three highest branch loadings.
Use `query_network` with `element_kind: "branch"`, `sort_by: "loading"`,
`direction: "desc"`, `limit: 3` and the fields `loading`, `flow_mw`,
`loading_state` and `rating_source`.
Loading is a fraction of rating. The diagram and agent classify a stated
limit as `at-limit` within 0.00001 of 1. Only `violation` means overload.
The agent uses 90% for `warning`. A synthesized rating is `unrated`.
Missing or unknown results cannot establish compliance.
Request details with `element_ids`.
For more rows, pass `next_offset` as `offset` with the same revision until
`next_offset` is null. Reinspect after a change or a stale revision.

### Manage access

Read access covers the displayed network, names and results. Some untouched
public examples start with read access on. Check **Agent** for the actual
case and access state. Changes and downloads require separate requests and
review. Access ends when you switch cases or leave. Solves use the same
engine as the interface. Browser agents may send data to their providers.
Revocation stops further access and cannot recall data already shared.

### Check it without an agent

If your browser also exposes `getTools` and `executeTool`, you can inspect
the example from the console after granting read access in **Agent**.

```js
const tools = await document.modelContext.getTools();
tools.map((tool) => tool.name);
const inspect = tools.find((tool) => tool.name === "inspect_case");
JSON.parse(await document.modelContext.executeTool(inspect, {}));
```

`executeTool` takes a tool from `getTools()` and an input object.
If the page only supports registration, use a WebMCP client.

## Running it locally {#local}

It needs Rust, Node.js, Python 3.11 or later and
[just](https://github.com/casey/just).

```sh
just dev-setup   # once: install, build the wasm modules and the packages
just dev         # the case server on :8000 and the app on http://localhost:5173
```

A local address is not covered by the trial, so turn WebMCP on in the browser:
open `chrome://flags/#enable-webmcp-testing` (the Connect tab shows the address
to copy), choose **Enabled** and relaunch. Starting the browser with
`--enable-features=WebMCP` does the same for one run. A development build also
registers `inspect_webmcp_registration`, which reports the registered tools and
the last registration error.

## Compare operating points

Open **Compare scenarios** on a live case. Enter individual scenarios with several edits, or sweep the same change over equipment. Each trial starts from the electrical case and settings that were active when the comparison began. A bus edit adds active demand in MW. A branch edit adds to the existing thermal rating in MW for DC OPF or MVA for SOCWR and AC OPF. **Apply** updates the live case with the selected scenario’s edits and result. **Undo** restores the prior operating point until the next electrical change. The browser or agent may separately request permission for a site tool.

For CATS, `inspect_case` lists the `bay-area` region. The following input to `compare_scenarios` compares one 100 MW facility per bus across nine counties. Fill in the live revision from `inspect_case`.

```json
{
  "case_id": "cats",
  "expected_revision": "<revision>",
  "spec": {
    "sweep": {"kind": "bus", "region": "bay-area", "delta_mw": 100},
    "rank_by": "generation_cost",
    "max_lmp_stddev_ratio": 1.1
  }
}
```

Read `scenario_results` with the returned `job_id`. The baseline and trial prices cover the entire source network. The standard deviation uses equal weight per source bus and the population denominator. Missing prices make the whole-network statistic unavailable. CATS generation costs are dollars per hour and LMPs are dollars per MWh. The eligibility check uses full precision. Other rankings minimize the highest branch loading or maximize the lowest bus voltage. The result gives counts for qualifying, solved, infeasible, failed and unfinished trials. While a run is active the ordering can change. After completion, `next_offset` pages through a stable ranking.

For DC and conic OPF, `metrics.solver_termination` records Clarabel’s stopping status. `Solved` reached the requested tolerance. `AlmostSolved` reached the solver’s reduced-accuracy tolerance. Rankings use the returned generation costs, so a small difference between adjacent rows can be within numerical error. A solved row outside the ranking includes an `ineligible_reason` identifying unserved demand, an unavailable metric, missing prices, or a price-dispersion limit violation.

A failed trial includes its error code, operation, stage, and the IDs of edited equipment. A worker failure also reports the available browser evidence. A worker failure stops outstanding work and leaves the completed trials available for inspection. The results page abbreviates long IDs and messages. If a row and the run summary exceed the response budget together, the page sets `summary_omitted` and returns the row. Call `scenario_results` with `limit: 0` to read the baseline, units and run failure separately. **Download diagnostics** retains their full text, the affected equipment, and the elapsed time for each failed trial. When an island is de-energized, a load-service diagnosis reports the affected buses and the known unserved MW.

Use `control_comparison` to cancel, apply, or undo. Apply takes the scenario ID, job ID, case ID and current revision. Undo takes the same identifiers except the scenario ID. `diagnose_scenario` calculates how much load the model can serve at a trial, or in the live case when the job and scenario IDs are omitted. The `qualification` field gives the solver's guarantee. Supply a positive `cost_per_mwh` to solve the economic OPF with an explicit price for unserved energy. When a live calculation fails, diagnosis uses the settings of that attempt. The report separates generation cost from shedding cost. A failed diagnosis returns the engine code and the worker operation and stage when available. Use `section: "diagnostics"` for the solver findings. `save_analysis` writes selected rows, the source network, edits, settings and results to browser storage. The tab retains the four most recent comparisons and protects an applicable Undo while that case is current.

Whole-network and electrical-area sweeps include editable equipment even when it has no map coordinates. Geographic sweeps use source longitude and latitude before colocated markers are separated, and report unplaced sites in `missing_coordinates`. Supply a polygon as longitude/latitude pairs, an electrical `area`, equipment `ids`, or a case-provided `region`. A point on a polygon boundary is included. A geographically selected branch has both endpoints inside. The CATS region uses Alameda, Contra Costa, Marin, Napa, San Francisco, San Mateo, Santa Clara, Solano and Sonoma counties from the 2024 US Census 1:500,000 cartographic boundaries. [Census county boundaries](https://catalog.data.gov/dataset/2024-cartographic-boundary-file-kml-county-and-equivalent-for-united-states-1-500000)

For individual bus prices, call `query_network` with `element_kind: "bus"`, `fields: ["price"]`, and `sort_by: "id"`. For each subsequent page, pass the previous `next_offset` and `revision` as `offset` and `expected_revision`. A null offset marks the last page. A live result query returns `CASE_SOLVING` while its calculation is running. Restart paging if a new solution changes the revision. Fields apply to the requested equipment and network type. Reading a saved state leaves its history untouched. Use `record_study_evidence` to preserve an observation explicitly.

For balanced networks, use the returned `element_id` in queries, edits and sweep selections. A source UID takes precedence over an alias on another row. A bus whose UID is its own number keeps the public ID `bus:<number>` when that ID is available. Long source UIDs receive a short, unique `element_id` that also identifies their sweep result. Request `legacy_id` for the bus number or branch position. The optional `source_uid` column contains the UID returned by the network view. It is null when an older or hosted view omits the UID.

## Screen a balanced network

Call `inspect_case` on the live case. Pass its `case_id` and `revision`
as `case_id` and `expected_revision` to `screen_contingencies`. Choose
`mode` as `dc` or `ac`. The calculation uses the case dispatch and
committed demand and rating edits. Keep the same choices when paging or
checking one contingency. DC uses rating A by default. AC uses A for the
base case and B after the contingency.

Attaching local study files makes even an example private. Each file
replacement requires another read grant. Only after approval can
`inspect_case` return the opaque `deck_revision`. Include that value to
use the attachments. Omitting it requests an automatic sweep that ignores
the files. Neither tool accepts file contents. Numeric results can be
visible to the agent provider.

`outage_kv` and `outage_areas` restrict automatic outages. Choose
`monitor_kv` and `monitor_areas` separately. Read `coverage` and the
violation counts together. Skipped AC checks, unresolved contingencies, islands
and partial ranges can all leave work incomplete. A zero limit can
produce a violation without a loading multiple.

For AC, set `base_start` to `solved` to initialize from stored voltages,
`case` to apply setpoints or `flat` for a flat start. The default is `auto`.
Use the same start for screening and inspection.

Each call ranks one range, by violation count unless you change `rank_by`.
Use `next_offset` as `offset` to continue that ranking. Once the page
ends, use `next_start` as `start` and reset `offset` to zero. A null
cursor marks the end. Loading rankings omit rows with no defined multiple.

For `inspect_contingency`, supply one returned study `branch` (one-based)
or list `case` (zero-based, absolute across ranges). Set `verify` to true
for a fresh rebuild. Read the differences only when
`verification.compared` is true. Flow rows identify the equipment and
terminals by number. Choose `section` as `voltages` for AC bus results.

## Tools

| Tool                          | Behavior                                                                                                                             |
| ----------------------------- | ------------------------------------------------------------------------------------------------------------------------------------ |
| `list_cases`                  | List configured and imported cases, availability, and stable case IDs.                                                               |
| `select_case`                 | Switch the displayed case without deleting saved Studies or applying proposals.                                                      |
| `import_case`                 | Open case file text as a new case, the way a dropped file opens, and report PowerIO's parse findings.                                |
| `export_case`                 | Write the displayed case through PowerIO to an exchange format or a `.pio.json` module, download it, and report conversion findings. |
| `inspect_case`                | Read the displayed case or saved state, formulation, result summary, IDs, units, and revision.                                       |
| `query_network`               | Return a bounded set of buses or branches by stable identity or solved metric.                                                       |
| `screen_contingencies`        | Rank one range of automatic outages or attached cases and report which checks ran.                                                   |
| `inspect_contingency`         | Inspect one contingency and compare it with a fresh solution.                                                                        |
| `analyze_sensitivity`         | Compute an LMP sensitivity column for the displayed state under its formulation (not AC power flow).                                 |
| `focus_network`               | Select a bus or branch in the visible interface.                                                                                     |
| `preview_case_update`         | Estimate the effects of edits for DC OPF or SOCWR. For AC OPF, use `analyze_sensitivity` or `compare_scenarios`.                     |
| `update_case`                 | Recalculate the live case with the requested demand or rating edits and apply them together on success.                              |
| `reset_case`                  | Recalculate the original inputs with the current formulation and show that result on success.                                        |
| `compare_scenarios`           | Run the selected calculation for a list of edits or a sweep. Each trial starts from the same case and settings.                      |
| `scenario_results`            | Read comparison progress, ranked results, eligibility reasons, or trial diagnostics one page at a time.                              |
| `control_comparison`          | Cancel pending trials, apply one scenario to the live case, or undo the last application at its current revision.                    |
| `diagnose_scenario`           | Estimate how much demand a scenario or the current case can serve and report the guarantee for that formulation.                     |
| `save_analysis`               | Store selected comparison results with their case, settings, and edits so they can be reopened.                                      |
| `inspect_settings`            | Read the selected and accepted calculation settings, or this browser's display preferences.                                          |
| `update_settings`             | Update all requested settings together. An invalid field rejects the whole update. A separate call runs the calculation.             |
| `reset_settings`              | Restore the selected calculation's default settings for its next run.                                                                |
| `run_calculation`             | Run the selected calculation. If it fails, the preceding result stays on screen.                                                     |
| `solve_multiconductor_pf`     | Run multiconductor AC power flow on the displayed distribution case.                                                                 |
| `simulate_dynamics`           | Run an RMS simulation of the displayed case with its `.dyr` data after events and return the screening verdict and figures.          |
| `simulate_distribution_time`  | Run the OpenDSS time study of the displayed distribution case and return its voltage extremes, energy, losses and time outside the limits. |
| `query_distribution_time`     | Read bus voltages of that run: each bus's lowest and highest, or every phase at one time.                                            |
| `inspect_water_network`       | Describe the shared water network and its results.                 |
| `query_water_network`         | Return a bounded set of water nodes or links with pressures, flows, velocities or pump power at one instant.                        |
| `simulate_water`              | Run an extended period simulation of a water network and return its lowest pressure, largest flow and tank levels.                  |
| `optimize_pump_schedule`      | Optimise pump speeds with file efficiencies and timed controls at period starts. Scheduling skips pressure and tank-level switches and `[RULES]`. Cost uses prices per kWh and rejects peak demand charges.              |
| `select_water_element`        | Select a water node or link in the visible interface.                                                                               |
| `create_study`                | Save the current case and its results as a Study.                                                                                    |
| `inspect_study`               | Read a page of a Study's goals, states, or evidence, or open a saved Study.                                                          |
| `revise_study_goal`           | Save a new goal revision.                                                                                                            |
| `branch_study`                | Continue exploring from a saved state.                                                                                               |
| `compare_study_states`        | Compare two saved operating points, optionally under a goal.                                                                         |
| `propose_study`               | Search for verified capacity or demand improvements and save the best one unapplied.                                                 |
| `edit_demand`                 | Add bounded demand increments to a saved state.                                                                                      |
| `restore_base_case`           | Recalculate the original network and save the result as a reset candidate.                                                           |
| `record_study_evidence`       | Attach a stated rationale and evidence to a saved state.                                                                             |
| `propose_capacity_plan`       | Use sensitivities to choose trial line-rating increases, run DC OPF for each trial, and return a proposal for approval.              |
| `apply_capacity_plan`         | Apply the staged proposal at its electrical revision and return an Undo ID.                                                          |
| `inspect_webmcp_registration` | Developer check: registered tools, the last registration error, exposed origins, and the browser's WebMCP features.                  |

The general tools register for the page lifecycle. `list_cases` and `select_case`
also cover local files and distribution cases. Distribution queries return connected
load and equipment data; they do not claim computed LMPs or flows. Inspection and
queries use the saved state when one is displayed. Live edit tools require
returning to the live case through `select_case`.
`propose_capacity_plan` registers when the active formulation supports it.
`apply_capacity_plan` registers only while a staged proposal matches the current
state.

If the displayed case changes during a command, the reply identifies the case
the command acted on. `focus_network` and `export_case` report the revision at
selection or export. `sensitivity_loaded` is true only while the requested
element and revision still match the displayed selection. Settings changes
and calculations report the resulting revision of the original case.
Call `inspect_case` to check which case is now displayed.

When `update_case` switches formulations, Settings follows the new calculation
and advances `settings_revision`. A pending choice for a different calculation
stays staged. Use `inspect_settings` to read the selected and accepted options
before the next settings change.

`simulate_dynamics` takes up to 16 events (`bus_fault`, `line_fault` cleared
by opening the line, `branch_trip`, `generator_trip`, `load_change`) with
buses as numbers, branches as `from-to#circuit` (the circuit may be left out
when it is unique) and units as `bus#id`; an unknown or ambiguous id returns
`INVALID_INPUT` naming the candidates. It answers with the verdict, the COI
frequency nadir, RoCoF and final value, the largest angle separation, the
lowest voltage and its recovery, counts of islands, held units and notes,
and, with `trace_points`, up to four traces (`coi:f`, `f:<bus>`, `vm:<bus>`,
`omega:<unit>`, `dcoi:<unit>`, `pl:<bus>`) of at most 40 points. It does not
change the case; the run shows in the Dynamics panel, marked as the agent's,
unless `show_in_app` is false. `import_case` with a `.dyr` file attaches it to
the displayed case and returns what it linked.

`simulate_distribution_time` runs a daily, yearly, duty-cycle or time study
opened from an OpenDSS script, the same run as in the panel. It reads the
script again, so load edits are not included; `load_edits_ignored` counts
them. Voltage limits given to it stay set in the panel. With `max_steps` a
long study can run over several calls, each going on from the last step. A
cancelled call, or one past the time limit, also keeps its completed steps.
`query_distribution_time` then reads voltages per unit of the rated voltage,
each phase to its neutral. For a case with such a script, `inspect_case`
reports `time_simulation`. Exporting the run as CSV and comparing runs stay in
the panel. Both tools need **Experimental features** in Settings.

`export_case` downloads the file to the user's computer and returns its name,
size, and PowerIO's findings about what the target format cannot represent; the
file text does not go to the agent. `import_case` reads text formats by
extension (`.m`, `.raw`, `.rawx`, `.aux`, `.epc`, `.dss`, `.json`, `.xml`,
`.xiidm`, `.uct`, `.ucte`, `.cdf`, `.dyr`) up to 4,000,000 characters. Binary
formats, archives, and geographic sidecars still need the file picker. A case
without coordinates opens as a diagram, or waits for placement, exactly as a
dropped file does; the result reports that as `availability`.

## Tool contract

Tellegen follows the WebMCP draft of November 2026: tools register on
`document.modelContext` with `registerTool()` and an `AbortSignal` that
unregisters them.

Every tool declares an `inputSchema` and an `outputSchema`. Each response is
JSON in one object, `{ "ok": true, "data": … }` or
`{ "ok": false, "error": { "code": …, "message": … } }`, and the output
schema describes that object and the fields each tool's `data` reports. The
data fields are typed but not required, because a response that exceeds the
output budget is trimmed: a committed change whose details do not fit reports
`completed` and `output_truncated` instead. An agent that rejects responses
that fail their schema never rejects one of tellegen's. The browser tests
check the responses their tool calls receive against these schemas.

Annotations: read-only tools set `readOnlyHint`. Every tool except
`inspect_webmcp_registration` sets `untrustedContentHint`, because case names
and identifiers come from imported files. No tool sets `consequentialHint`:
the hosted app applies a staged capacity proposal only on an explicit Apply.
The browser can request additional confirmation. Tellegen still checks case
access and requires review of changes and downloads.
`inspect_webmcp_registration` sets `debugging`, so agents for end users can
leave it out. The web app registers it only in a development build or when the
page URL has `?debug`.

## Error codes {#errors}

A failed call returns `{ "ok": false, "error": { "code": "...", "message": "..." } }`.
The message says what to do for that call; the code is stable.

<!-- webmcp:errors:start -->
| Code | When | What to do next |
| --- | --- | --- |
| `INVALID_INPUT` | An argument is missing, has the wrong type or is out of range. | Fix the argument the message names and call again. |
| `INVALID_OUTPUT` | The tool produced a result that is not valid JSON for its schema. | Report it; this is a bug in the page, not in the call. |
| `OUTPUT_TOO_LARGE` | The result is longer than the output limit. | Ask for less: lower `limit` or name fewer elements. |
| `TIMEOUT` | The tool did not finish within its time limit. | Call again, or use a smaller case or a shorter simulation. |
| `CANCELLED` | The agent or the person stopped the call. | Call again only if the result is still wanted. |
| `BUSY` | Another tool call that changes the case is still running. | Wait for it to finish, then call again. |
| `TOOL_FAILED` | The tool failed for a reason no other code covers. | Read the message; call `inspect_case` to see the current state. |
| `INVALID_CONFIGURATION` | The page set up the tools with an invalid option. | Report it; an agent cannot fix this. |
| `NO_ACTIVE_CASE` | No case that can be solved is shown. | Call `list_cases`, then `select_case`. |
| `CASE_NOT_FOUND` | The case ID is not one `list_cases` returned. | Call `list_cases` and use one of its IDs. |
| `CASE_UNAVAILABLE` | The case exists but cannot be opened, for example its data failed to load. | Choose another case from `list_cases`. |
| `CASE_NOT_READY` | The case is still loading. | Wait a moment, then call `inspect_case` again. |
| `CASE_SOLVING` | The current case calculation is still running. | Wait for it to finish, then call again. |
| `CASE_DATA_UNAVAILABLE` | The page does not hold the case data the tool needs. | Ask the person to reload the page. |
| `STALE_CASE` | The case shown changed since `case_id` was read. | Call `inspect_case` and use the new `case_id`. |
| `STALE_REVISION` | The electrical case changed, or a settings update used an older settings revision. | Read the state again with the tool the message names and use the new revision. |
| `SAVED_STATE_READ_ONLY` | A saved Study state is shown, which cannot be edited. | Use the Study tools, or call `select_case` to return to the live case. |
| `ELEMENT_NOT_FOUND` | The bus or branch ID is not in the case. | Find a valid ID with `query_network`. |
| `EDIT_NOT_SUPPORTED` | The element cannot be edited, for example a bus that is shown but not modelled. | Choose an element that `query_network` reports as editable. |
| `EDIT_OUT_OF_RANGE` | The change is outside the limits for that element. | Choose a value inside the range the message gives. |
| `FORMULATION_UNAVAILABLE` | The calculation is not available for this case. | Call `inspect_settings` to list the calculations that are. |
| `METRIC_UNAVAILABLE` | The calculation shown does not produce the requested quantity, such as a price from a power flow. | Ask for a quantity the message lists, or run a calculation that produces it. |
| `INVALID_SORT` | `sort_by` does not apply to that kind of element. | Choose another `sort_by`. |
| `SENSITIVITY_UNAVAILABLE` | The calculation shown has no sensitivity for the requested target. | Run a calculation that has one (DC OPF for prices), or change the target. |
| `PREVIEW_UNAVAILABLE` | The calculation shown cannot predict the effect of an edit. | Use `update_case` to apply the edit and recalculate the case. |
| `DYNAMICS_OFF` | Dynamic simulation is turned off in Settings. | Ask the person to turn Dynamics on in Settings. |
| `TIME_SIMULATION_OFF` | OpenDSS time simulation is turned off (Experimental features in Settings). | Ask the person to turn on Experimental features in Settings. |
| `WATER_OFF` | Water networks are turned off (Experimental features in Settings), or this build has no water engine. | Ask the person to turn on Experimental features in Settings. |
| `DYNAMICS_ATTACHED` | The case already has dynamic data and the import would replace it. | Ask the person, then call `import_case` with `replace_dynamics: true`. |
| `TRACE_UNAVAILABLE` | The browser cannot compute the checksum that identifies the case data. | Use a browser with Web Crypto, on an https page or localhost. |
| `IMPORT_FAILED` | The file could not be read as a case. | Check the file name's extension and the text; the message says what failed. |
| `EXPORT_UNAVAILABLE` | The case cannot be written in the requested format. | Choose a format the `export_case` schema lists for this case. |
| `STORAGE_QUOTA` | Browser storage has insufficient space for new artifacts. | Free space, then retry the save. The last committed revision is available. |
| `STORAGE_FAILURE` | IndexedDB could not finish a study read or write. | Inspect the reported browser error and retry. A failed transaction rolls back. |
| `STORAGE_CORRUPT` | A saved study references a missing or unreadable artifact. | Import a previously exported copy of the study. |
| `STORAGE_UNAVAILABLE` | Browser-local study storage is unavailable. | Open a browser context with IndexedDB enabled. |
| `STORAGE_BLOCKED` | An older tab is holding the study database open during an upgrade. | Close or reload the other tab and retry. |
| `STUDY_SIZE_LIMIT` | A portable Study exceeds its artifact or import size limit. | Use Save comparison on the selected comparison results or export individual networks. |
| `STUDY_INVALID_RESPONSE` | A study worker response cannot be decoded or validated. | Download diagnostics and retry from the last saved revision. |
| `STUDY_ENGINE_FAILURE` | A saved study operation failed inside the worker without a more specific engine code. | Inspect the operation and worker message in local diagnostics. |
| `PLANNING_UNAVAILABLE` | Capacity planning cannot run on this case or this branch. | Solve the case as DC OPF, and choose branches `query_network` returns. |
| `UNKNOWN_PROPOSAL` | No proposal with that ID is waiting. | Call `propose_capacity_plan` first. |
| `STALE_PROPOSAL` | The case changed after the proposal was computed. | Call `propose_capacity_plan` again. |
| `APPROVAL_REQUIRED` | The host requires approval for the requested operation. | Request access from the host. Check the current state before repeating a change. |
<!-- webmcp:errors:end -->

## Enabling WebMCP

Chrome 149 and Edge 150 run separate WebMCP origin trials, each with its own
tokens; https://tellegen.dev carries a Chrome token. For local development,
enable `chrome://flags/#enable-webmcp-testing`. A deployment that registers
for the trial sets `PUBLIC_WEBMCP_ORIGIN_TRIAL_TOKEN` at build time, and the
prerendered pages carry each token in its own `origin-trial` meta tag. To cover
both browsers, put the Chrome and Edge tokens in the one setting, separated by a
comma or whitespace.

The tools are same-origin by default. To let a page that embeds tellegen call
them, list its origins, comma separated, in `PUBLIC_WEBMCP_EXPOSED_TO`; the
embedding page must also opt in from its side. A browser that refuses an
origin rejects the registration with a `SecurityError`, which the **Agent**
panel reports.

## Revisions and mutations

Every page load receives a random session identifier. Each case has a
monotonic revision within that session. A committed edit, reset, formulation
change, or calculation settings change advances the revision. Looking at a bus, selecting a branch, moving the map, and paging through results preserve it.

Preview, standalone sensitivity analysis, and planning operations use cloned
state. The controller handles electrical edits in order. When an edit reaches the
front of the queue, it checks the expected revision and recalculates the
candidate operating point. It updates the live case and its revision only if
the calculation succeeds. A failed edit can be retried at the same revision.

Tool callback options are optional because WebMCP clients do not all provide
an `AbortSignal`. When a caller supplies one, reads and planning stop at safe
boundaries. A mutation that has passed its commit point finishes even if the
caller cancels; the agent then receives no result, so the activity panel
marks the call as cancelled after completion. The browser reports dynamic
registration failures, naming the tool and the browser's reason, instead of
claiming that a missing tool group registered successfully.

## Capacity planning

`propose_capacity_plan` accepts a weighted LMP objective, stable candidate
branch identities, a total MW budget, a maximum increase per branch, a fixed
increment, a maximum number of lines, and a limit on DC OPF runs. The limit
counts the baseline and every accepted or rejected trial.

The planner computes a vector product through the solved DC OPF KKT system,
orders candidate line increases by their predicted effect on the objective,
and reruns DC OPF with each trial rating. It recomputes the direction after
each accepted trial. Each successful trial records the predicted and calculated
objective changes. A failed trial records the reason.

The live planner works in memory. **Apply** in the Agent panel and
`apply_capacity_plan` both verify the proposal ID, session, case and
electrical revision. If all four match, the live case takes all the proposed
ratings together. A mismatch leaves the live case at its previous ratings. Use the card’s
**Undo** button or pass the returned `undo_job_id` to `control_comparison`
with the applied revision. A subsequent electrical edit expires Undo.

To keep the capacity goal and search trials in an existing analysis, pass
its `study_id`. The saved Study must be bound to the same live operating
point. The planner records a goal revision when the objective or decisions
change. An explicit Apply also records the selected state in that Study.
Undo restores the previous live operating point and the Study retains the
decision history. Embedded applications can provide their own approval
control through `WebMcpPlanningHost.isApproved`.

## Persistence

Select **Agent** in the header to open the activity record, even when the
panels are hidden. Where space permits, the header shows the running tool
and elapsed time, then the result or failure for a few seconds. `focus_network`,
`preview_case_update`, `update_case` and `analyze_sensitivity` also fly the map
to the bus or branch they work on. Only `focus_network` changes the selection;
the others move the camera, so the revision an agent holds stays valid.

The activity panel records the last 100 completed tool calls in an experiment
journal, including validated requests, bounded results, failures, and elapsed
time. **Export** downloads that record with the retained capacity
planning trials and their decisions. The export identifies its browser session
and reports how many older records were discarded. Invalid requests are omitted
from the recorded input.

When a preview and a successful update name the same case, revision, formulation,
and edits, the panel shows the predicted objective change beside the exact
change and absolute error. A failed update leaves the comparison empty. The
relative error is undefined when the exact change is zero.

Journal exports contain data only; importing one never authorizes or executes
an edit. Proposals and approvals stay in memory. Saving a case writes
its materialized PowerIO module. Loading that module starts a fresh runtime
`Study`; its history records transformations applied to the stored value.
Saving an exact result writes a PowerIO solution module containing the
amended instance that was solved.

## Package boundary

`@tellegen/webmcp` owns tool descriptions, input and output JSON Schemas,
runtime validation, annotations, bounded result shaping, and registration
lifecycle. It depends on
a `TellegenWebMcpAdapter`, not on Svelte or the Rust engine. The application
adapter connects that interface to the active controller and visible activity
panel.

Imported labels and identifiers are treated as untrusted content. Every
mutation requires the active case ID and revision. The package rejects unknown
fields, nonfinite values, duplicate edits, excessive arrays, and unsupported
enum values at the execute boundary as well as in its schemas.

## Grant read access to contingency tools

A host can supply the optional `contingency(input, signal)` adapter and
select `screen_contingencies`, `inspect_contingency` or both in
`registerTellegenHost`. The screen action reads one bounded range. The
detail action reads one branch or one named case by position. Both are
read-only and can return untrusted data.

Bind the case ID, revision and any attached file revision to the same
grant for the entire call. Abort that grant when the person changes or
closes the case, replaces the files or revokes access. Read case data
only after approval. Pass the call signal to the solver and check the
revision before returning results. The wire schema accepts a deck
revision and rejects filenames, file text and edits.

## Register a subset of tools in your own page

Use `registerTellegenHost` to publish only the tools your page needs. Pass
`documentModelContext(document)` in a browser or a `ModelContextLike` in a
test. A browser without WebMCP gets a handle with `supported: false`.

```js
import { documentModelContext, registerTellegenHost } from "@tellegen/webmcp";

let grant = null;
const host = await registerTellegenHost(documentModelContext(document), {
  builtins: ["inspect_case"],
  adapter: { inspectCase: () => ({ case_id: "public-feeder", revision: "base" }) },
  authorize: () => grant?.signal ?? false,
});

function allow() {
  grant?.abort();
  grant = new AbortController();
}
function revoke() {
  grant?.abort();
  grant = null;
}
window.addEventListener("pagehide", () => {
  revoke();
  host.dispose();
}, { once: true });
```

Connect `allow` and `revoke` to explicit user actions. Each call starts with
a deeply frozen copy of its JSON arguments. After validation, `authorize`
receives `{ toolName, input, phase, signal }` with `phase` set to `start`
before adapter access and `finish` before the result or adapter error is
shared. Return the same live grant signal both times. Return `false` or
`null` to deny the call. Existing registration helpers also accept this
policy. They keep their adapter-driven tool selection.

For sensitive data, check the live case and requested operation at both
checks. Capture the grant before awaiting a prompt. Abort it whenever access
or the underlying case changes, even if the same case will reopen. A new
grant cannot release an old result. Revocation denies execution while the
tools stay listed. Disposal withdraws them and invalidates retained references.
Use the call's signal to close pending prompts and check it again before
reading data or committing changes after any wait. If a prompt is open before
the first grant is returned, close it yourself when access changes. Register
again with access off when a persisted `pageshow` restores the page.

Cancellation cannot undo a committed change. An authorized Apply can consume
its proposal and still return the Undo ID. If the caller cancels, the SDK
withholds the guarded response and journal input. A finished activity can
still report `committed: true` if the mutation resolved before cancellation
was processed. Check the current state before retrying.

Supply only the adapter methods each selected tool uses. For example,
`import_case` needs `files.importCase`. For `export_case`, supply
`files.exportCase` and `files.exportFormats` with distinct tokens and
nonempty labels. Study adapters must validate any constraints outside
the local `schemaErrors` subset. Use public error messages in your handlers
because authorized callers receive the cleaned message.

Each entry in `customTools` supplies a unique name, description, annotations, `inputSchema`,
`dataSchema` and a `run(input, signal)` handler. Return the data object.
The SDK adds the response envelope, checks its schema and enforces the
output budget. Use closed object schemas at the root with
`additionalProperties: false`. Custom schemas accept the keywords supported
by `schemaErrors`, scalar `const` and `enum` values, and descriptions.
Unsupported constraints, duplicate names and missing built-in handlers
fail setup before a browser registration.

The [public three-bus example](https://github.com/eigenergy/tellegen/tree/main/examples/webmcp-host)
registers `inspect_case` and a custom `line_margin` tool. From the repository
root with dependencies installed, test both tools without an agent or server.

```sh
npm run build:webmcp
node examples/webmcp-host/check.mjs
```

The harness supplies `registerTool` and calls the registered descriptors.
It checks that access starts off, that the feeder has 30 MW of demand and
line 1–3 has 7 MW of spare capacity, and that revocation and page restoration
leave earlier descriptors unusable.

## Testing

Run the package and application checks from the repository root:

```sh
npm run check:webmcp
npm run check:web
npm run build:web
npm run test:browser
```

The tests cover registration and teardown, calls with and without callback
options, validation, output bounds, stale revisions, explicit Apply and Undo,
transaction rollback, queued mutations, cancellation, and visible state.
Playwright uses a test host that follows the WebMCP registration and
execution algorithms: unique names, schemas serialized at registration, and
JSON text in both directions. Before release, invoke
the tools through native WebMCP in the in-app browser as a separate bridge
check.

## References

- [WebMCP specification](https://webmachinelearning.github.io/webmcp/)
  ([repository](https://github.com/webmachinelearning/webmcp))
- [Chrome WebMCP documentation](https://developer.chrome.com/docs/ai/webmcp)
- [Imperative API](https://developer.chrome.com/docs/ai/webmcp/imperative-api)
- [Tool security](https://developer.chrome.com/docs/ai/webmcp/secure-tools)
- [WebMCP evaluations](https://developer.chrome.com/docs/ai/webmcp/evals)
