# Python

Use Python 3.11 or newer. Install the two packages in a virtual
environment. PowerIO reads the network. Tellegen runs the calculation.
For browser agents see [WebMCP](webmcp.md). For an agent working with
files, see the [MCP server](#mcp).

```sh
python -m pip install tellegen powerio
```

Download [case3.m](https://github.com/eigenergy/tellegen/blob/main/python/tellegen/mcp/examples/case3.m)
to your working directory. Read the MATPOWER network with PowerIO. Keep
a Tellegen case open to solve it twice.

```python
import powerio
import tellegen

network = powerio.parse("case3.m")
case = tellegen.Case(network)
base = case.solve()
changed = case.update(demand={2: 1.0})
print(round(base["objective"], 2), round(changed["objective"], 2))
```

DC optimal power flow (OPF) gives a generation cost of **626.95** per
hour. Adding 1 MW at bus 2 raises it to **638.48**. Compare these totals
with the [browser](browser-example.md) or [Rust](native.md) example.
Demand changes are relative to the original network. Repeating the same
edit gives the same demand. Use `case.reset()` to return to the base case.

For a single calculation, call `tellegen.solve(network)`.

Catch `tellegen.TellegenError` and check its `code` to distinguish an
invalid edit (`EDIT.UNKNOWN_ELEMENT`) from an infeasible solve
(`SOLVE.INFEASIBLE`).

## Repeated solves

Keep one `Case` for a demand sweep. Each `update` solves the network with the
specified change from the original demand.

```python
case = tellegen.Case(network, formulation="dcpf")
for delta_mw in (0, 5, 10, 15):
    result = case.update(demand={2: delta_mw})
    print(delta_mw, result["flows"][0]["pf"])
case.reset()
```

If you already have PowerIO IR, call `case = tellegen.load_ir(module_json)`
once before the loop. The first solve parses the IR and prepares the model.
DC power flow, DC OPF, AC power flow and SOCWR reuse the unedited model for
later calls. Changing the formulation or DC convention prepares a new model.
AC OPF keeps the problem declaration and builds the nonlinear problem for
each run. To switch to a different network, create another `Case`.

`case.solve()` always runs the solver. Read `case.solution` to reuse the last
successful result when the inputs are unchanged. Each overlapping solve gets
its own snapshot of the edits and settings. A call that finishes late returns
its own result and leaves the newer case state alone. Use separate cases for
independent edit histories. For a single JSON request,
`tellegen.solve(module_json, request_json)` parses the IR on each call.

To compare repeated solves with one-shot calls, install the wheel and run
the benchmark from the repository root. It checks the results before timing
them. The parse probe uses an invalid request to stop after reading the IR
and includes the time to report the error.

```sh
case_path=crates/tellegen-server/fixtures/pglib/pglib_opf_case500_goc.m
python scripts/benchmark-python-case.py "$case_path"
python scripts/benchmark-python-case.py "$case_path" --formulation acpf --demand 2 0.02
```

## Contingency studies

Use the same `case3.m` as above. A DC study snapshots its demand and rating edits, prepares
a grid and factors the network. Later case edits leave that study unchanged.
Generator schedules come from the case setpoints unless you supply a dispatch.

```python
import tellegen
from tellegen.contingency import Screener

study = Screener(tellegen.load("case3.m"))
print(study.info["preparation"])
point = study.operating_point(rating="a")
branch = point["branches"][0]["branch"]
result = study.detail(branch)
if result["status"] == "screened":
    direct = study.brute_force(branch)
```

A serialized PowerIO module or a PowerIO Python module also works as input.
For in-memory files use `tellegen.contingency.load_bytes(data, format="matpower")`.
A supplied PowerIO DC instance already fixes the preparation and DC formula.
Balanced networks use series susceptance. Conflicting case options raise an error.

Branch and generator rows in the prepared network start at one. Use
`study.set_dispatch({2: 35.0})` to schedule generator 2 at 35 MW and
`study.set_dispatch()` to restore the setpoints. To study the stored voltage
profile, construct a study with `flows="stated_ac"`, `losses="stated"` or
`susceptance="stated"`. Stored powers or losses require the original setpoints.
Inspect `study.info["stated_check"]` for mismatches when using stored powers.

`Preparation(merge="exact", island="largest", hvdc="inject")` contracts ties
and selects the largest island. Pass it as `prepare=` at construction.
The default retains individual branches and selects the reference island.
You can also supply a numeric zero-impedance threshold in pu as `merge`,
or an original bus number as `island`. Preparation records any renumbering.

Pass CON text or a `pathlib.Path` to `ContingencyList`. Use `dialect="tara"`
for TARA syntax. The optional `sub` argument supplies subsystem definitions.
`study.expand(deck).cases` resolves automatic entries on the source network.
Pass one resulting case to `detail` or `brute_force`. For monitor files,
supply `monitoring=Monitoring(mon, sub)`. TARA exclusions use `exc` and
`includes`, a mapping of include names to text. Only explicit paths read files.

### Batch and range screening

```python
report = study.screen(chunk=128, threshold=1.0)
print(report.summary())
for line in report.lines:
    print(line["branch"], line["worst_loading"], line.get("worst_outage"))

part = study.screen(start=0, count=50, flow_table=True)
rows, columns = part.flow_shape
mw = part.flow_values
```

On the three-bus case, branch 3 has `worst_loading` of approximately
**1.5** after outage 1. The ratio corresponds to **150%** in the
[browser walkthrough](contingency.md#trace-a-flow-reversal).

`start` is a zero-based offset. `count` clips to the available entries.
`report.total` counts the full study. Use `screen_list(deck)` for named
outages, including unresolved positions. Reset automatic filters with
`study.restrict_outages()` before screening a named list.
`kv=(low, high)` and `areas=[...]` select monitors for any one call.
`rating="a"` selects the normal limits. An explicit zero limit is binding.
Unrated branches have no loading ratio.

Serial screening calls `progress(done, total)` before the first batch and
after each `chunk`. Returning `False` or raising `StopIteration` raises
`TellegenSolveError` with code `SOLVE.CANCELLED`. Other exceptions propagate.
Use `threads=0` for available CPUs or request up to 256 workers. Parallel
screens cover the full study. Ranges and parallel runs omit callbacks and
reject a supplied callback. Set `block` for the DC solve block size.

DC flow tables are opt-in and limited to 20 million cells. Rows follow
branch order and columns follow report order. `flow_values` is a read-only
memoryview of native doubles in MW. It owns its storage independently of
the report. An unavailable flow is NaN there, `None` in `flow_table` and
`null` in `to_json()`. Accessing `raw` or `to_json()` expands the whole table.

### AC states and limits

```python
from tellegen.contingency import AcScreener, ContinuationOptions, PowerFlowOptions, power_flow

case = tellegen.load("case3.m")
settings = PowerFlowOptions(tolerance=1e-8, q_limits="immediately")
point = power_flow(case, pf=settings)
if point.converged and point.controls_settled:
    ac = AcScreener(case, pf=settings)
    result = ac.screen(pf=settings, voltage=(0.95, 1.05))
    print(result.voltage_violations)
```

Use `power_flow` to inspect an unconverged attempt. It reports the final
status, total iterations, unscaled residual times the MVA base, bus voltage
angles in degrees, MW and MVAr at both branch terminals and generator outputs.
`AcScreener` requires a usable base state. `ac.base()` returns that result.
Supply `base="stored"` to hold imbalances above `min_mva` and bring up the
controls in stages. Check `ac.bring_up` or the exception's `bring_up` attribute
when a staged solve fails.

Constructor settings apply to the base solve. Each call takes its own
`pf=PowerFlowOptions(...)`. Choose `start` from `auto`, `case`, `flat` or
`solved`. The `max_iterations` budget applies between control changes.
`q_limits` accepts `ignore`, `immediately` or a positive mismatch threshold in
pu. Set `q_switching="one_at_a_time"` to switch one generator bus per round.
`switched_shunts`, `taps` and `phase_shifters` take `case`, `locked`, `enabled`
or `continuous`. The step rules are `halving` and `optimal_multiplier`.
`slack` selects `single` or `distributed`.

AC screens check normal rating A and post-contingency rating B by default.
`base_rating` and `rating` override them. Choose `power` or `current` for
`line_loading` and `transformer_loading`. `min_flow_change` takes an MVA floor
and a fraction of rating. Set `voltage` to `emergency`, `normal`, `off` or a
pair of bounds in pu. Voltage changes also use pu. With `monitoring`, the
monitor file supplies voltage limits. Omit `voltage` and `max_voltage_change`.
Use `min_voltage_change` to filter reported violations. A DC `prefilter` can skip
cases before the AC solve. Check skipped and failed counts separately.

Use `ac.detail(branch)` or `ac.brute_force(case_dict)` for a full re-solve.
`ac.continuation(case_dict, cpf=ContinuationOptions())` follows a connected
branch-opening case with a single slack. Inspect the trace's stopping reason
and last lambda. A trace that stops early can lack an endpoint detail.

### Saving and comparing results

```python
from tellegen.contingency import read_report

restored = read_report(part.to_json())
with open("flows.csv", "w", encoding="utf-8", newline="") as output:
    restored.to_csv(output, table="flow_table")
```

`read_report` reads a complete power-flow or screening report and checks
the slice and matrix dimensions. It restores the result without a live study.
Power-flow preparation diagnostics belong to the study and are omitted from
its result JSON. The installed wheel needs no additional packages for CSV
or JSON. Omit the output stream to get a CSV string. Missing cells are empty.
Nested row fields are JSON. In a named flow matrix, the absolute zero-based
case position precedes each name, so repeated names remain distinguishable.

Install `tellegen[frames]` to use `to_dataframe(table)`. A screen defaults to
`lines`. Other tables include `outages` or `cases`, `violations`, `interfaces`,
`interface_violations` and `notes`. AC screens also include
`voltage_violations` and `base_voltage_violations`. The DC `flow_table` frame
shares the numeric buffer. Each line's `pre_loading` in that table uses
rating A. The line summary and post-contingency loadings use the selected rating.
A power-flow result defaults to `buses` and also offers `generators`,
`branches` and `switched_shunts`.

## Optimal transmission switching

```python
import io
import powerio
import tellegen

module = powerio.parse("case3.m").to_ac_ots_instance()
report = tellegen.solve_ots(module, model="lacots")
if report["best"]:
    print(dict(zip(report["branch_ids"], report["best"]["closed"])))
if report["ac_solution_ir"]:
    solution = powerio.deserialize(io.StringIO(report["ac_solution_ir"])).value
    print(solution.objective, solution.branches_open)
    print(solution.instance.branch_order, solution.ac_solution)
```

Use `model="dcots"` for DC dispatch or `model="acots"` for nonlinear AC dispatch.
A typed PowerIO instance supplies the switchable branch IDs, any opening
budget and switching costs. The default permits multiple openings. The native
solver enumerates candidate status vectors and minimizes dispatch cost plus
applicable transition costs. Clarabel solves the fixed-topology DC and
flat-start linearized AC problems. POUNCE solves the nonlinear AC problem
and redispatches a linear model's chosen topology when `restore=True`.
The result reports the approximate objective under `best` and the restored
AC objective under `restoration`. If redispatch fails, inspect the error there.

`topology_limit` defaults to 1,000 visited status vectors. Inspect `exhausted`
and `failed` for an incomplete search. AC dispatch uses a local solver, so
even an exhaustive ACOTS search does not certify global AC optimality.

`solve_ots` takes the same `callback` and `time_limit` as an AC OPF solve,
and `solver={"max_iterations": ..., "tolerance": ...}`. The callback sees a
phase before each dispatch and each AC solve's phases and iterations.
The time limit covers search and restoration. Returning `False` or raising
`StopIteration` stops the search or restoration. A stopped search keeps its
incumbent, sets `stopped` and skips redispatch. For a linear incumbent with
`restore=True`, a skipped or interrupted restoration reports `status="stopped"`
and its reason. An ACOTS incumbent keeps its AC solution. Only classified
topologies count toward `visited`. Each AC solve has its own iteration limit.
Ctrl-C raises `SolveInterrupted` with the report on `.result`.

### LACOTS relaxation gap

Install `tellegen[switching]` to compare the connected binary on/off
formulation against the same model with each line status in [0, 1]. This extra
uses SCIP through PySCIPOpt. The native `solve_ots` API requires only Tellegen.

```python
gap = tellegen.solve_lacots_gap(module, time_limit=120)
print(gap["integer"]["status"], gap["relaxed"]["status"])
print(gap["gap_percent"], gap["gap_interval"])
```

The integer and relaxed optimizations each have their own time limit. Tellegen evaluates the cost of the returned
dispatch and line statuses in the original cost units. The absolute gap interval
uses those costs and SCIP's dual bounds, with an allowance for numerical error
reported as `objective_tolerance` for each result. A missing endpoint means SCIP
did not return the required bound. After two optimal terminations, `gap_percent`
is 100 times the cost difference divided by the integer optimum. It is `None`
when either optimization stops early or the integer cost falls within the combined
numerical uncertainty of zero, including any remaining primal-dual gaps. It
is also `None` for negative integer costs. This gap quantifies fractional
switching within LACOTS.
AC feasibility can be checked separately by redispatching the selected topology.

The perspective model accepts one connected network with initially closed
two-terminal branches, finite voltage boxes and forbidden islanding. It derives
angle bounds from declared angle or terminal limits, or from nodal balance on
networks with positive reciprocal active-flow slopes. An unsupported input
raises an error before SCIP starts optimization. Branch choices, opening costs and budgets
come from the typed instance.

## AC power flow

Start from the network’s stored voltages and allow 25 Newton steps.

```python
case.formulation = "acpf"
options = tellegen.AcPfOptions(fallback_to_flat=False, restarts=0, max_iterations=25)
solution = case.solve(start="case", ac_options=options, tolerance=1e-10)
print(solution["initialization"], solution["iterations"])
```

Use `{row["branch"]: row for row in solution["flows"]}` to look up a
circuit by its one-based branch number. Opening a line leaves a gap.
See [branch flow results](formulations.md#branch-flow-results) for terminal
signs, winding numbers and missing readings.

By default the solver starts flat and enforces reactive limits. Set
`q_limit_tolerance` in per unit or `max_q_rounds` to cap the rounds per
start. The iteration limit applies to each round. The reported count
includes all rounds and failed starts.

To solve only the reference buses the case states, pass
`reference_policy="stated"`. Every in-service reference bus then holds its
stated voltage and angle, several per island if the case states them. A case
in which an energized island states no in-service reference bus or is made
only of reference buses, or a reference bus hosts no online generator, raises
`tellegen.IslandReferenceError`, a `TellegenInputError` with code
`ISLAND.REFERENCE`, before Newton starts. Its `island_references` lists each
island the policy refused. The result's `reference_policy` records the
policy used. See [islands](formulations.md#islands).

```python
try:
    solution = case.solve(reference_policy="stated")
except tellegen.IslandReferenceError as error:
    for island in error.island_references:
        print(island["reason"], island["island"], island["buses"])
```

`case.sensitivity(...)` reuses the start and AC options that produced
`case.solution`. A fresh `case.solve()`, `case.update(...)` or `case.reset()`
uses the defaults again.

For a single solve, pass `start` and `ac_options` in the JSON request to
`tellegen.solve(network, request_json)`. See the
[defaults and counting rules](formulations.md#ac-power-flow-controls).

## AC OPF progress, limits and stopping

Use the same keyword arguments with `Case.solve` and `tellegen.solve` for
AC OPF. Each option applies to one call.

```python
case.formulation = "acopf"
try:
    solution = case.solve(
        callback=print, time_limit=30, opf_start="dc_opf",
        solver={"max_iterations": 200, "tolerance": 1e-8},
    )
except tellegen.SolveStopped as stopped:
    report = stopped.result
    print(stopped.reason, report["iterations"])
    if report["response"] is not None:
        print(report["feasible"], report["max_violation"])
```

- `callback` receives a dict at each phase and iteration. Phase events have
  `event="phase"` and a `label`. Iteration events have `event="iteration"`,
  `iteration`, `objective`, `primal_infeasibility`, `dual_infeasibility`,
  `barrier`, `restoration` and `elapsed_s`. Return `False` or raise
  `StopIteration` to stop. Other callback errors propagate.
- `time_limit` sets a positive wall clock limit in seconds. The solver
  checks limits at iteration boundaries.
- `solver` accepts `time_limit_s` and `max_iterations` (default 2,000),
  shared across the initial solve and all recovery attempts. Set
  `tolerance` for scaled convergence, `constraint_tolerance` for constraint
  violations and `acceptable_tolerance` for an acceptable fallback.
  Use `solver={"accuracy": "tight"}` for a maximum bus mismatch of 1e-8
  per unit. Add `"recovery": False` to disable retries. Set `"print_level"`
  to 1 for phases or 5 for iterations in `solver_log`. With `"threads": 1`,
  sparse factorization runs on the calling thread.
- `objective="cost"` minimizes generation cost. Choose `"losses"` to
  minimize real losses in MW or `"feasibility"` to find a feasible point.
- `limits` selects thermal ratings and angle limits. For example,
  `limits={"thermal": "rated", "angle_difference": False}` enforces rated
  branches and omits angle limits.
- `opf_start` accepts `"case"` (the default), `"flat"`, `"power_flow"` or
  `"dc_opf"`. To reuse an earlier solution on the same network, pass
  `{"from": "solution", "vm": solution["vm"], "va": solution["va"], "dispatch": solution["dispatch"]}`.
  Repeated or unknown bus and generator identifiers raise `TellegenInputError`.
- `soft_limits=True` allows violations of thermal, voltage and angle limits
  at a cost. A dict can set a positive `penalty` per unit of violation
  (default 100,000) and switch individual limits back to hard constraints
  with `thermal=False`, `voltage=False` or `angle=False`. The result reports
  `limit_violations` and `violation_cost` separately from `objective`.
  Sensitivities require hard limits.

With `tellegen.solve`, keyword arguments override fields in the JSON
request. The `solver` dict updates individual settings. `time_limit` takes
precedence over `solver.time_limit_s`, and `soft_limits=False` restores hard
limits. Use a single entry for each field. Duplicate JSON keys in a request
with control overrides raise `TellegenInputError` with code
`REQUEST.MALFORMED`.

```python
solution = tellegen.solve(
    network, '{"formulation":"acopf"}',
    soft_limits={"voltage": False, "angle": False}, time_limit=30,
)
```

A callback or limit raises `SolveStopped`, a `TellegenSolveError` with
`.reason` set to `"requested"`, `"iteration_limit"` or `"time_limit"`.
Ctrl+C and Jupyter interrupts raise `SolveInterrupted`, a subclass of
`KeyboardInterrupt`, so a batch loop stops too.

The stop report on `.result` includes `iterations`, `max_violation`,
`feasible` and `response`. A response with `status="stopped"` contains
voltages, flows and dispatch without prices or sensitivities. Even a
feasible point may be suboptimal. Before the first point, `response`,
`max_violation` and `feasible` are all `None`. An interrupt outside the
solver's progress checks may leave `.result` itself as `None`.
After a stopped solve, reading `case.solution` starts a fresh solve.

## DC branch conventions

```python
case = tellegen.Case(network, branch_susceptance_formula="series_susceptance_no_phase_shift")
result = case.solve()
assert result["branch_susceptance_formula"] == "series_susceptance_no_phase_shift"
case.branch_susceptance_formula = "tap_adjusted_reactance"
```

Changing the property clears the cached solution. Demand and rating edits
and `reset()` keep the selected convention. `None` inherits a typed instance's convention or the legacy
network default. The engine rejects conflicts with typed instances and rejects
DC options for AC calculations. See the [optimality compatibility matrix](formulations.md#dc-compatibility).


## Installing

Wheels are available for Linux x86_64 and aarch64, macOS arm64 and
x86_64, and Windows x64. Install `tellegen[mcp]`
for the [MCP server](python.md#mcp).

To build a wheel from source, run these commands in the repository root.

```sh
python -m pip install "maturin>=1.9.3,<2.0"
maturin build --profile release-py --out dist
python -m pip install dist/tellegen-*.whl
```

<a id="mcp"></a>

<a id="mcp-mcp-server"></a>

## MCP server

`tellegen-mcp` serves the Tellegen engine to an MCP client, such as Claude Code
or Claude Desktop, over stdio. It reads case files from disk, runs power flow or OPF in the
Python process, and saves Studies to disk. It offers nine tools, two kinds of
resource, and one prompt. The browser's [WebMCP](webmcp.md) tools work on the
case open in a tab. This server works on files.

<a id="mcp-install"></a>

### Install

The server is the `mcp` extra of the Python package. Install it into a virtual
environment and note the absolute path of the entry point:

```sh
python -m venv ~/.venvs/tellegen
~/.venvs/tellegen/bin/python -m pip install "tellegen[mcp]"
ls ~/.venvs/tellegen/bin/tellegen-mcp
```

To install the MCP server from a checkout, install the wheel with the extra.

```sh
python -m pip install "maturin>=1.9.3,<2.0"
maturin build --profile release-py --out dist
python -m pip install "$(ls dist/tellegen-*.whl)[mcp]"
```

`python -m tellegen.mcp` starts the same server.

<a id="mcp-allowed-roots"></a>

### Allowed roots

The server opens and writes files only under the directories listed in
`POWERIO_MCP_ALLOWED_ROOTS`, separated by `:` (`;` on Windows). A path outside
them is refused. When the variable is unset, the only root is the directory
the server started in, which depends on the client, so set it explicitly. The
policy is `powerio.mcp.sandbox`, shared with PowerMCP.

<a id="mcp-claude-code"></a>

### Claude Code

```sh
claude mcp add tellegen \
  -e POWERIO_MCP_ALLOWED_ROOTS=/absolute/path/to/cases \
  -- /absolute/path/to/venv/bin/tellegen-mcp
```

`claude mcp list` should report `tellegen` as connected. In a session, `/mcp`
shows its tools, and the prompt runs as
`/mcp__tellegen__investigate_congestion /absolute/path/to/case.m`. The
command adds the server for the current project only (`--scope local`); use
`--scope user` to add it everywhere. `claude mcp remove tellegen` removes it.

<a id="mcp-claude-desktop"></a>

### Claude Desktop

Add the server to `claude_desktop_config.json`
(`~/Library/Application Support/Claude/` on macOS,
`%APPDATA%\Claude\` on Windows) and restart Claude Desktop:

```json
{
  "mcpServers": {
    "tellegen": {
      "command": "/absolute/path/to/venv/bin/tellegen-mcp",
      "env": {
        "POWERIO_MCP_ALLOWED_ROOTS": "/absolute/path/to/cases"
      }
    }
  }
}
```

Claude Desktop does not start servers from your shell, so it does not see your
`PATH` or an activated virtual environment. Use the absolute path to
`tellegen-mcp`.

<a id="mcp-tools"></a>

### Tools

| Tool            | Title                       | Effect                     | What it does                                                                                                                           |
| --------------- | --------------------------- | -------------------------- | -------------------------------------------------------------------------------------------------------------------------------------- |
| `capabilities`  | Report engine capabilities  | read-only                  | Versions, and per formulation whether it is available and which sensitivity operands and parameters it supports.                       |
| `solve`         | Calculate power flow or optimal dispatch       | read-only                  | DC power flow, DC OPF (LMPs, dispatch, flows, binding limits), AC power flow, or SOCWR, with optional edits and sensitivities.         |
| `solve_module`  | Export the DC OPF solution as PowerIO IR  | writes `out_path` if given | The DC OPF solution as a PowerIO `DcOpfSolution` module, inline or written to a file.                                                  |
| `plan`          | Plan capacity increases     | writes `out_path` if given | A bounded search for branch rating increases that lower a weighted sum of LMPs, checked by rerunning DC OPF for each trial. It returns the proposal for review. |
| `study_create`  | Create a study              | creates a file             | A Study file from a case and a declared goal. Never replaces an existing file.                                                         |
| `study_inspect` | Inspect a study             | read-only                  | A Study's summary, or bounded JSON pages of its goal, states, experiments or evidence.                                                 |
| `study_run`     | Run a study operation       | appends a revision         | Inspect, branch, revise a goal, compare, edit demand, restore the base case, propose, or record evidence. `apply` is refused.          |
| `study_export`  | Validate a study for export | read-only                  | Validates a Study file as a portable bundle and returns its revision and SHA-256 digest.                                               |
| `study_import`  | Import a study bundle       | creates a file             | Imports a bundle to a new path without restoring approvals. Never replaces an existing file.                                           |

Every tool declares MCP annotations. `readOnlyHint` is true for the four
read-only tools. `destructiveHint` is true only for `solve_module` and `plan`,
because `overwrite=true` replaces an existing `out_path`. Every tool sets
`openWorldHint` to false: none reaches beyond the engine and the allowed roots.
Applying a proposal is a human action, so no tool does it.

<a id="mcp-results"></a>

#### Results

Each tool declares an output schema. A result arrives twice: as structured
content that matches the schema, and as the same JSON in a text block for
clients that read only text. Engine fields are typed loosely and every object
admits extra keys, so a result never fails its own schema.

A `solve` result carries `summary`: bus, branch and generator counts, the LMP
range with the buses and sensitivity columns at each end, every binding branch
with its flow, rating and `relief_per_mw` (the objective decrease per extra MW
of rating), and the five most loaded branches. `detail` controls the
per-element arrays (`lmp`, `flows`, `dispatch`, ...): `"summary"` leaves them
out and lists them in `response.omitted`, `"full"` keeps them, and the default
`"auto"` keeps them only when the result is under about 40,000 characters. A
500-bus DC OPF is about 260,000 characters in full and under 2,000 as a
summary. Arrays longer than `max_elements` arrive as
`{"truncated": true, "count": n, "head": [...]}`.

`solve_module` and `plan` return a solution module that can be large. Unless
`out_path` is given, `module="auto"` returns it only when it is under about
40,000 characters and otherwise explains how to write it; `"inline"` always
returns it and `"omit"` never does.

<a id="mcp-object-arguments"></a>

#### Object arguments

`solve`'s `edits` and `sensitivities` and `plan`'s `spec` are objects with
schemas listed by the MCP server. Earlier versions took them as JSON text, which still works.

```json
{
  "path": "/absolute/path/to/cases/case3.m",
  "edits": { "deltas": { "2": 30 }, "rates": { "2-3": 20 } },
  "sensitivities": [
    {
      "operand": { "Price": "Active" },
      "parameter": { "Demand": "Active" },
      "indices": [1]
    }
  ],
  "detail": "summary"
}
```

`deltas` and `rates` are MW changes keyed by bus or branch id or PowerIO uid.
`indices` are zero-based sensitivity columns; `summary.lmp.max_index` is the
column of the highest-price bus. Omit `indices` only on small cases: a full
LMP-by-demand matrix has one row and one column per bus.

A `plan` spec:

```json
{
  "objective": {
    "kind": "weighted_lmp",
    "weights": [{ "bus": 337, "weight": 1.0 }]
  },
  "candidates": ["377-337", "182-185"],
  "max_increase_per_branch_mw": 50,
  "budget_mw": 50,
  "increment_mw": 10,
  "max_changed_lines": 2,
  "exact_solve_budget": 8
}
```

An invalid value is refused with each field's problem and an example, for
instance ``Argument `edits` is invalid (deltas.2: Input should be a valid
number, ...). Example: {...}``.

<a id="mcp-resources"></a>

### Resources

Read `tellegen://cases` to find candidate files by name. The index lists
up to 200 paths within four directory levels of an allowed root. You
can pass any permitted case path directly to `solve`, including an
unlisted file. To try the bundled example, use `tellegen://cases/case3`.

In Claude Code, `@tellegen:tellegen://cases` attaches the index to a message.

<a id="mcp-prompt"></a>

### Prompt

`investigate_congestion(case_path)` asks the agent to confirm capabilities,
solve the case's DC OPF as a summary, add demand if nothing binds, compute the
LMP sensitivity at the highest-price bus, explain the binding branches, and,
when a branch binds in the stored case, run `plan` and report the unapplied
proposal.

<a id="mcp-example-session"></a>

### Example session

The PGLib 500-bus case ships with the repository at
`crates/tellegen-server/fixtures/pglib/pglib_opf_case500_goc.m`. With its
directory as the allowed root, a session runs as follows; the numbers are from
this build.

1. Read `tellegen://cases`. The index lists `pglib_opf_case500_goc.m` with its
   absolute path.
2. Call `solve` with that `path`, `formulation` `"dcopf"` and `detail`
   `"summary"`. Status `optimal`, objective 440,548.51. LMPs range from 28.15
   at bus 381 to 53.93 at bus 337 (`max_index` 336). One branch binds:
   `377-337` at its 278.49 MW rating, with `relief_per_mw` 32.88.
3. Call `solve` again with
   `sensitivities: [{"operand": {"Price": "Active"}, "parameter": {"Demand": "Active"}, "indices": [336]}]`.
   One more MW of demand at bus 337 raises its LMP by 0.0516 and the LMPs of
   buses 338 to 340 by 0.0316: the buses behind the binding branch move
   together.
4. Call `plan` with the spec above. Three 10 MW trials on `377-337` are
   accepted; the third predicted a change of -1.21 and measured -8.94. The
   proposal is +30 MW on `377-337`, which lowers the LMP at bus 337 from 53.93
   to 42.73. The four DC OPF runs cover the baseline and three trials. The case still has its original rating.
5. To keep the work, call `study_create` with a Study path under the allowed
   root and `input_path` set to the case, then use `study_run` operations such
   as `propose` and `record_evidence` to save proposals and the reasoning
   behind them. Applying a proposal stays with a person.

<a id="mcp-webmcp-and-mcp"></a>

### WebMCP and MCP

The browser tools act on the case shown in a tab and keep a live session; this
server is stateless between calls except for Study files. The closest
equivalents:

| WebMCP (browser)                                                                                                                          | `tellegen-mcp`                                                                                                            |
| ----------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------- |
| `list_cases`                                                                                                                              | `tellegen://cases` resource                                                                                               |
| `select_case`, `import_case`                                                                                                              | the `path` argument of each tool                                                                                          |
| `inspect_case`, `query_network`                                                                                                           | `solve`, with `detail`                                                                                                    |
| `analyze_sensitivity`                                                                                                                     | `solve` with `sensitivities`                                                                                              |
| `preview_case_update`                                                                                                                     | `solve` with `edits`                                                                                                      |
| `update_case`, `reset_case`                                                                                                               | none: there is no live case; pass `edits` on each call                                                                    |
| `propose_capacity_plan`                                                                                                                   | `plan`                                                                                                                    |
| `apply_capacity_plan`                                                                                                                     | none: applying is a human action                                                                                          |
| `create_study`                                                                                                                            | `study_create`                                                                                                            |
| `inspect_study`                                                                                                                           | `study_inspect`                                                                                                           |
| `revise_study_goal`, `branch_study`, `compare_study_states`, `propose_study`, `edit_demand`, `restore_base_case`, `record_study_evidence` | `study_run` with `kind` `revise_goal`, `branch`, `compare`, `propose`, `edit_demand`, `restore_base` or `record_evidence` |
| none                                                                                                                                      | `solve_module`, `study_export`, `study_import`                                                                            |
| `export_case`, settings tools, `run_calculation`, `solve_multiconductor_pf`, `focus_network`, `inspect_webmcp_registration`               | none                                                                                                                      |

Both surfaces set `readOnlyHint` on read-only tools. WebMCP's
`untrustedContentHint` has no MCP counterpart; here, too, case names and
identifiers come from the files an agent opens.

The tool names and arguments match PowerMCP's Tellegen server
(`powermcp run tellegen`), which runs the native CLI instead of the engine in
process.
