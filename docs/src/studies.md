# Saved studies

<a id="saved-analyses"></a>

Use **Compare scenarios** on the live case to test independent changes. **Save comparison**
keeps the baseline input, settings, comparison request, trial counts, and the
results, edits and diagnoses for the selected sites. The comparison record keeps
the run history, including Apply and Undo with their electrical revisions.
Select sites on as many result pages as needed. Reopen the comparison from
**Saved studies** to review the ranking and history or export a
selected network. **Export network** creates a case file
for the chosen operating point.

A **Study** saves electrical states, results, branches, observations, and
planning history. Save the current case in **Saved studies** to start one.
A planning goal is optional. If the displayed result matches the current inputs, the Study includes it.
You can also save the inputs before running a calculation.

The first save of a hosted example retrieves its complete source network.
Later saves of the same revision can reuse the verified local copy. The
exported study includes its data so it can reopen offline.

## Compare scenarios

Open a transmission case and choose **Compare** in the panel strip.
To test 10 MW of new demand, keep **Compare sites** and **Bus demand**,
enter 10 MW and check two candidate buses. You can also pick a bus on
the network and use **Add selected**, or search by name or ID. Each
site gets a separate trial from the live baseline, including its existing
edits. **Build scenarios** groups multiple changes into one alternative.

Under **Ranking and settings**, choose the metric and any price limit,
then **Run comparison**. The table puts the baseline beside two alternatives.
Use the column menus to swap them. Signed changes appear under each value.
A line going from 80% to 85% loading changes by +5 percentage points.
Each loading bar ends at the line rating. The number gives the full
percentage even when the line exceeds its rating. The peak can move to
a different line in each trial.

Qualifying trials come first. They serve demand, have the ranking metric
and meet the optional price-dispersion limit. Check peak loading, solver
warnings and **Details** before applying a result. **Apply** changes the
live case. **Inspect peak line** opens the most heavily loaded rated line
when one is available. Return to **Compare** and choose **Undo applied
scenario** to restore the prior inputs. Use **Edit comparison** to try a
different change at the same sites. If you edit the live case separately,
run a new comparison before applying another result.

A draft stays in this tab for the same live case revision. Save selected
results to review them in a later session.

## Case, History, and Plan

- **Case** shows the selected saved state. Demand rows show base demand, current
  demand, and the accumulated change in MW. Edits at different buses remain
  part of one cumulative set of changes.
- **History** holds saved states and activity. Select a state to inspect it or
  branch from it to explore another option. History labels each observation, edit, calculation, planning trial, and
  decision. Recording an observation adds evidence to the selected state.
- **Plan** is optional. Choose a goal, then explicitly choose the whole network,
  an area, or selected equipment. Searchable tables show bus names and IDs,
  line endpoints, weights, limits, and units. The displayed counts include
  every selected element; there are no hidden bus or line limits.

A demand edit keeps the selected state’s power flow settings, explicit bus
specifications and initial voltages. You can edit a failed state to restore
a feasible operating point. A saved AC solution must use the same calculation
settings as its input. Older records use engine defaults for omitted fields.

**Reset to base case** restores the original electrical inputs and retains
previous states and activity. The base is the network data supplied to the
Study, which can differ from its starting state when demand was already edited.
Older imported Studies without a base input report that reset is unavailable.

The saved state currently being inspected, the recommended candidate, and the
applied state remain distinct. Selecting a candidate changes the displayed
network. An agent proposal requires an explicit **Apply** action. **Live case**
returns to the case outside the Study.

## Planning

The OPF objective describes operating cost inside the power-system calculation.
A planning goal describes what to improve across candidate cases, such as a
weighted LMP or voltage target. Custom expressions remain available through
the structured API: weighted observables, sums, scaling, squared target
deviations, and direct intervention penalties.

Line capacity uses MW for DC OPF and MVA for SOCWR. Demand uses MW. Limits and
increments apply to the cumulative changes from the goal's starting state.
Demand placement allocates a stated additional total; redistribution preserves
the total through paired transfers.

**Find a proposal** uses the goal’s gradient to choose candidate edits. For
each trial it reruns the selected power flow or OPF and keeps changes that
improve the goal. **Maximum solver runs** limits how many calculations the planner
may attempt. **Solver runs** counts these attempts, including failed trials
and any calculation needed for the starting state. The proposal is the best
candidate verified within that budget. Expand its evidence to see prediction
errors, active-constraint changes, failed trials, and numerical settings.

The derivative uses a combined adjoint calculation, including direct penalties,
without constructing a dense observable-by-decision matrix. Changing the goal
creates a new revision and retains earlier results. Changing a proposal's goal
or starting state invalidates its approval.

## Save, reopen, and continue

The browser saves each revision in one IndexedDB transaction. Small headers
index the list by name and revision. Case inputs, geography, and results are
separate content-addressed blobs. An edit writes the new blobs and header
together. Deleting a study frees data once its last reference is removed.
A pre-existing Study keeps its original contents and moves to this format on
its next write.

**Export**
creates a portable bundle containing PowerIO IR inputs and solutions,
deduplicated SHA-256 artifacts, goals, states, and activity. Geographic layers,
line paths, drawings, and the selected view travel with it. **Import** checks
versions, hashes, identities, and references. Portable Study JSON has a 512 MiB
UTF-8 limit including escaping and metadata. The browser checks its exact size
before download. It never restores approval tokens
or executes imported text. Older journals remain historical evidence when their
electrical states are unavailable.

Opening or solving an example does not save it. **Save result** and **Import**
in **Saved studies** store a distribution result in this browser. The offline
cache is separate. Use **Delete** on Home to remove a saved item without opening it,
or **Rename** or **Delete** in **Saved studies**.

Transmission and distribution saves share one browser database. Earlier distribution
saves are copied once. The old database stays intact and deleting a migrated result
keeps it out of the list on later visits. Reopening a
study preserves the camera, display mode, and page address. Reopening distribution
results again reuses the same case. **Copy view link** creates a link without changing
the current page address.

If a comparison save is cancelled before the browser commits it, the transaction
rolls back. Once the save commits, WebMCP returns its analysis ID even if
cancellation arrives while the library list is refreshing. If browser
storage is full, the error includes the new artifact bytes and the browser quota when
available. Free space or export a saved Study before retrying.
Cancelling a planning run lets the current trial finish and keeps the
completed trials and best candidate.

## Native and agent access

```sh
cargo build -p tellegen-cli --features conic
tellegen describe
tellegen study create study.json < create-request.json
tellegen study inspect study.json
tellegen study run study.json < operation-request.json
tellegen study export study.json > portable-study.json
```

`tellegen describe` lists commands and generated JSON schemas. Rust definitions
also generate the TypeScript types. Browser controls, WebMCP, and the CLI use
the same Study operations and revision checks.

The Python package's MCP server, `tellegen-mcp` (see [MCP server](python.md#mcp)),
runs the engine in process. Its `solve`, `solve_module`, and `plan` tools handle
calculations; `study_create`, `study_inspect`, `study_run`, `study_export`, and
`study_import` handle saved cases. `study_create` also accepts a case file for
PowerIO to read. Applying a proposal is left to an explicit user action:
`study_run` refuses `apply`. PowerMCP's Tellegen server
(`powermcp run tellegen`) offers the same tool names over the native CLI.

WebMCP `list_cases` lists the available cases. Use `select_case` to switch the
visible case. Network queries identify the displayed case and saved state, so an
LMP question refers to the same result shown on screen. Creating a Study is
optional for live comparisons and needed to retain a Study history.

Supported calculations are DC OPF, AC power flow, and, with the `conic` build
option, SOCWR. Unsupported objective and solver combinations are rejected
before planning.

## Model details

Texas7k uses an explicitly configured convex quadratic or linear fit to its
piecewise generator costs. **Model details** records the method, original and
prepared costs, affected generators, units, and measured breakpoint errors.
Those errors describe an approximation; they are not a relaxation bound.
The prepared costs persist through saved cases, exports, and reset.

The same preparation is available for any balanced case through
`tellegen prepare-model`. The command returns prepared PowerIO IR and its
approximation report. Other cases retain their declared costs by default.
