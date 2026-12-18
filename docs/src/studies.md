# Saved studies

<a id="saved-analyses"></a>

Use **Compare** to try alternatives on a live case. Use **Saved studies**
to keep a comparison, return to an earlier state or continue editing in
a later session. Opening an example or running a calculation alone does
not save a study.

| Keep | Action | Available later |
| --- | --- | --- |
| Selected trials | **Compare → Save comparison** | Ranking, edits, results and diagnoses |
| Editable case | **Saved studies → Save study** (except AC OPF) | States, observations, branches and plans |
| Feeder result | **Save result** after [power flow](multiconductor-pf.md) | Network, settings and result |
| One trial | **Export network** on a saved result | A case file for that trial |

If a saved item is already open, choose **New study** to start from
the live case. Enter a **Study name** and choose **Save study**.
An editable study includes the current result when the inputs match.
You can also save the inputs before calculating. The first save of a
hosted example retrieves its complete source network. Later saves of
that revision can reuse the verified local copy.

To repeat a complete workflow, [compare two sites on the Michigan
grid](first-study.md). For another browser, see
[export and import](#save-reopen-and-continue).

## Compare scenarios

Open a transmission case and choose **Compare** in the panel strip.
To test 10 MW of new demand, keep **Compare sites** and **Bus demand**,
enter 10 MW and check two candidate buses. You can also pick a bus on
the network and use **Add selected**, or search by name or ID. Each
site gets a separate trial from the live baseline, including its existing
edits. **Build scenarios** groups multiple changes into one alternative.

Under **Ranking and settings**, choose a metric. If the calculation
returns locational marginal prices (LMPs), you can set an **LMP dispersion
limit** on the percentage increase in their standard deviation across
buses. Choose **Run comparison**. The table shows the baseline and two trials.
Use the column menus to swap them. Signed changes appear under each value.
A line going from 80% to 85% loading changes by +5 percentage points.
Each loading bar ends at the line rating. The number gives the full
percentage even when the line exceeds its rating. The peak can move to
a different line in each trial.

Qualifying trials come first. They serve demand, have the ranking metric
and meet the optional LMP dispersion limit. Check peak loading, solver
warnings and **Details** before applying a result. **Apply** changes the
live case. **Inspect peak line** opens the most heavily loaded rated line
when one is available. Return to **Compare** and choose **Undo applied
scenario** to restore the prior inputs. Use **Edit comparison** to try a
different change at the same sites. If you edit the live case separately,
run a new comparison before applying another result.

The draft stays in this tab while the live case revision is unchanged.
Check results across as many pages as needed. Enter a **Comparison
name** and choose **Save comparison**. It saves the baseline, settings,
request and trial counts, along with Apply and Undo
and the network revision for each. Reopen it in **Saved studies** to
review the ranking and history.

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
  every selected element without hidden bus or line limits.

A demand edit keeps the selected state’s power flow settings, explicit bus
specifications and initial voltages. You can edit a failed state to restore
a feasible operating point. A saved AC solution must use the same calculation
settings as its input. Older records use engine defaults for omitted fields.

**Reset to base case** restores the original electrical inputs and retains
previous states and activity. The base is the network data supplied to the
Study, which can differ from its starting state when demand was already edited.
Reset is unavailable for older imports without a base input.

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
Demand placement allocates a stated additional total. Redistribution preserves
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

Open **Saved studies** in the same browser and choose a name from the
list. To work from a previous point in an editable study, select its
state under **History**. Choose **Live case** to leave the saved view.

Export an editable study before clearing browser storage or moving to another
device. An exported study carries its data so it can reopen offline.
A link to a saved study identifies an item in your browser. Sharing a
link alone does not transfer the network.

### Portable files

**Export** creates a portable bundle containing PowerIO IR inputs and solutions,
deduplicated SHA-256 artifacts, goals, states, and activity. Geographic layers,
line paths, drawings, and the selected view travel with it. **Import** checks
versions, hashes, identities, and references. Portable Study JSON has a 512 MiB
UTF-8 limit including escaping and metadata. The browser checks its exact size
before download. It never restores approval tokens
or executes imported text. Older journals remain historical evidence when their
electrical states are unavailable.

For a saved comparison, **Comparison record → Download comparison
results** saves the results and history as JSON. To open one successful
trial as a new case, use its **Export network** button and
[open the resulting file](local-case-files.md).

### Browser storage

**Save result** and **Import**
in **Saved studies** store a distribution result in this browser. The offline
cache is separate. Use **Delete** on Home to remove a saved item without opening it,
or choose **Rename** or **Delete** in **Saved studies**.

The browser saves each revision in one IndexedDB transaction. Small headers
index the list by name and revision. Case inputs, geography, and results are
separate content-addressed blobs. An edit writes the new blobs and header
together. Deleting a study frees data once its last reference is removed.
A pre-existing study keeps its original contents and moves to this format on
its next write.

Transmission and distribution saves share one browser database. Earlier distribution
saves are copied once. The old database stays intact and deleting a migrated result
keeps it out of the list on later visits. Reopening a
study preserves the camera, display mode, and page address. Reopening distribution
results again reuses the same case. **Copy view link** creates a link without changing
the current page address.

If you cancel before a comparison save commits, the browser rolls back
the transaction. After a commit, WebMCP’s `save_analysis` returns the ID even if
cancellation arrives while the library list is refreshing. If browser
storage is full, the error includes the new artifact bytes and the browser quota when
available. Free space or export a saved Study before retrying.
Cancelling a planning run lets the current trial finish and keeps the
completed trials and best candidate.

## Native and agent access

```sh
cargo build --locked -p tellegen-cli --features conic
export PATH="$PWD/target/debug:$PATH"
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
The breakpoint errors measure approximation error and give no relaxation bound.
The prepared costs persist through saved cases, exports, and reset.

The same preparation is available for any balanced case through
`tellegen prepare-model`. The command returns prepared PowerIO IR and its
approximation report. Other cases retain their declared costs by default.
