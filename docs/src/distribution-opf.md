# Distribution dispatch

Enable the experimental Rust feature `tellegen/distribution-opf` to prepare a
multiconductor dispatch. It includes the optional nonlinear solver. The default
build leaves it disabled.

`distribution_opf::instance_from_module` accepts a PowerIO multiconductor
network, power flow instance or optimal power flow instance. Call
`DispatchPlan::inventory` to identify each generator and inverter by its
device kind, name and zero-based channel. Each row lists the actual terminals
of that channel. A delta connection uses a pair of terminals.

`DispatchPlan::new` makes an independent study copy. Choose the channels
that can change and provide lower and upper bounds in W and var for each.
Equal values fix that quantity, including a zero bound. All other channels
keep their baseline injections. The baseline uses stated generator powers.
For an inverter, available active power is split in proportion to its apparent
power ratings, with zero reactive power. Missing available power starts at zero.
Requested bounds must respect equipment capabilities. The study preserves
current and apparent power limits alongside the new dispatch bounds.

The automatic objective uses stated energy costs when present. Otherwise it
minimizes net source import in kW, allowing negative values for export.
Choosing the cost objective explicitly requires a stated cost. Choosing source
import gives each source unit weight and clears device costs on the study copy.

## Check a fixed dispatch

Pass the complete list of channel injections to `DispatchPlan::ac_check`.
Use `baseline()` for the starting point. The check replaces each injection
with an equal negative constant-power withdrawal on its original connection.
It keeps voltage-dependent loads and disables the optional low-voltage
regularization that could change fixed powers.

The check uses multiconductor power flow. On feeders with closed ideal switches,
it solves the current-voltage equations with a fixed dispatch, without the
optional optimization bounds. The result identifies this alternative as
`fixed_ivr`. Both methods supply complex bus voltages and the flows into each
line end. The sum of the two active powers gives that line's real loss.
Convergence alone says nothing about equipment limits.

`Point::as_start` transfers complete measured voltage phasors to a matching
instance, in bus and terminal order. A stale terminal map or a point missing
angles fails validation.

## Solve a linear dispatch

`DispatchPlan::linear` calculates a baseline power flow, solves the PowerIO
LinDist3Flow conic program with Clarabel and checks the chosen setpoints on the
original feeder. Read the `baseline` and `checked` results individually. When
an AC check fails, the linear point remains an estimate and the error explains
why the check is missing. Positive power at a line end flows into the line.
The linear model omits real line losses and does not determine voltage angles.

`LinearOptions` controls two separate modeling choices.

| Choice | Values |
| --- | --- |
| Preparation | `reject` refuses unsupported equipment. The default `lower` allows representation changes. `approximate` also allows load and inverter approximations and frozen controls. `permissive` also lets PowerIO omit data outside the formulation. |
| Reference | The default `baseline` uses measured baseline voltages when available and falls back to `auto`. Use `explicit` to require that baseline. `auto` uses a case initial point or propagates source phasors. `source_propagated` always uses the no-load reference. |

Request neutral reduction provenance with `require_neutral_provenance`.
The solution instance preserves the preparation actions and applicability
findings. Check these before comparing cases, especially for meshed networks.

The default Clarabel feasibility and gap tolerance is 1e-9, with 200 iterations.
Only the full solved status passes. The adapter independently evaluates scaled
equality, bound and second-order cone violations and rejects violations over
ten times the selected tolerance. `SolveControl` spans the baseline, optimization
and AC check. An interruption leaves the source unchanged.

## Find limits and missed violations

Call `LinearStudy::analyze` to compare each retained bus terminal and both
ends of each conductor. The signed errors are linear estimates minus AC
measurements. Check `unmatched_terminals`, `unmatched_conductors` and
`unchecked_limits` before drawing conclusions about the entire feeder.
A hidden violation means the linear estimate satisfied an enforced limit
and the fixed-dispatch AC solution exceeded it. A disabled bound can still
show an AC violation, reported separately.

The report ranks device and network rows separately by absolute marginal
value. Each available marginal is the signed change in the objective per
unit increase in that bound. It describes the linear program locally.
Coincident bounds and disabled limits have no such value.

The reported limit state uses a tolerance of one part per million of the
bound magnitude, with a minimum scale of one physical unit. A row within
tolerance is weakly active if the absolute marginal times that scale is at
most 1e-7. Interior rows within two percent of the same scale are near
their limit. The findings identify omitted controls, approximations,
representation changes and voltage restrictions outside this formulation.

## Solve the full AC equations

`DispatchPlan::nonlinear` runs the current and voltage formulation with
POUNCE. The default `case` start uses the supplied initial point when
present. Choose `baseline` to start from the baseline power flow or
`refine` to solve the linear dispatch and seed IVR with its measured AC
phasors and generator terminal powers. The latter two modes require a
successful power flow. Each solve uses the same explicit channel limits.

Pass the supported tolerance, iteration and wall-clock settings through
`NonlinearOptions.solver`. The time limit includes the preliminary solves.
A stopped iterate carries its stop reason, has no prices and receives no
verification. An interrupted preliminary solve can leave no point to inspect.

`NonlinearStudy::analyze` measures conductor peaks across both ends and
reports terminal voltage, device and transformer limits. PowerIO branch
selectors use `line:<name>` or `switch:<name>` in both formulations.
Set `options.scaling` to choose the nonlinear solver's
[numerical coordinates](formulations.md#mc-opf-solver-coordinates). The
report's `scaling_zones` lists the voltage and power base of each zone.
Enable `options.collect_duals` for conditional local sensitivities.
A reported value requires a qualified multiplier and parameter mapping.
Inspect the active limits and residuals before using these derivatives.
A converged IVR point can be a local solution.

The independent replay fixes injections. It cannot verify a variable
transformer tap, so the report identifies missing checks. Inverter control
laws are enforced by IVR and their operating point is held fixed in replay.

## Use a common request and report

`run_module_json` accepts a canonical PowerIO module, a JSON request and
a `SolveControl`. Start with `{"calculation":"inspect"}` to obtain the
channel identifiers, physical capability and default objective. Neither
inspection nor a solve edits the input. For example, a linear dispatch can
choose P within an interval and keep Q fixed.

```json
{
  "calculation": "mc_linear_opf",
  "dispatch": {
    "objective": "source_import",
    "controls": [{
      "target": { "kind": "generator", "device": "roof", "channel": 0 },
      "active_w": [75, 1100],
      "reactive_var": [0, 0]
    }]
  },
  "options": { "preparation": "lower", "reference": "baseline" }
}
```

Use the same dispatch with `"calculation": "mc_ac_opf"` and nonlinear
options such as `{"start":"refine","options":{"collect_duals":true}}`.
The report includes the effective objective, active and reactive setpoints,
the baseline, a calculated point, the AC replay and the limit analysis.
Always inspect `status`. A `stopped` point carries a reason and no accepted
objective value. The maximum residual uses each formulation's scaled units.

## Build the optional worker solver

Run `npm run wasm:acopf` with the `wasm32-wasip1` target installed. Both
formulations share the existing AC OPF download and its source and license
files. The ordinary browser module and server retain their feature sets.
The distribution endpoint requires the versioned `tellegen_mc_opf_solve_v1`
export. Building the reactor crate with only `--features acopf` leaves out
this endpoint while retaining balanced AC OPF.

The browser loads the generated validators for the inspection and solve
reports when a distribution OPF first returns a result. Rebuild the
schemas with `scripts/schemas.sh` and then the TypeScript declarations and
validators with `npm run types` after changing the Rust report.

## Use the worker from JavaScript

Pass the same asset URL used by balanced AC OPF. The distribution probe
returns false for an older worker or a balanced-only asset. Load the
current edited input from a multiconductor power flow session, or use
`await input.moduleJson()` on a retained distribution input.

```ts
import { inspectMcOpf, probeMcOpfWorker, solveMcOpf } from "@tellegen/engine";

const wasm = "/experimental-acopf/tellegen_acopf_wasi.wasm";
const cancel = new AbortController();
const controls = { signal: cancel.signal, onProgress: console.log };
if (!(await probeMcOpfWorker(wasm))) throw new Error("Update the AC OPF solver");
const module = await session.inputModule();
const inventory = await inspectMcOpf(wasm, module, controls);
const dispatch = {
  objective: inventory.default_objective,
  controls: inventory.channels.flatMap((row) => {
    const [min, max] = row.active_w;
    if (min === null || max === null) return [];
    return [{
      target: row.target,
      active_w: [min, max] as [number, number],
      reactive_var: [row.baseline_var, row.baseline_var] as [number, number],
    }];
  }),
};
const estimate = await solveMcOpf(
  wasm, module, { calculation: "mc_linear_opf", dispatch }, controls,
);
console.log(estimate.status, estimate.check_error, estimate.analysis);
```

The example lets every device with a bounded active range move within
that range and holds its reactive power fixed. To refine the dispatch,
pass the same `module` and `dispatch` with `calculation: "mc_ac_opf"` and
`options: { start: "refine", options: { collect_duals: true } }`. The worker
reruns the linear step using those inputs so that a stale point cannot
seed a different case. Supply the previous linear options in `options.linear`
when changing a default. The browser validates reports before returning
them and keeps the compiled module for further calls.

Calling `cancel.abort()` terminates a running worker and rejects its call.
A solver stop at a configured time or iteration limit can instead return
a stopped iterate. The caller can inspect it and must keep the stopped
label attached.

### Choose the energized network

Inspection lists channels on islands with a voltage source. A non-null
`scope` counts excluded islands, buses, loads and equipment. When
`selection_required` is true, review these counts before passing
`energized_only: true` in a solve request. Both methods and their AC checks
then use the same source-connected equipment. The original module still
contains the full network. A saved selection is rechecked against its
current topology. Use a full network to make a new selection since a
stored PF or OPF instance can carry values indexed by its original axes.

## Read a dispatch snapshot

The distribution case keeps the dispatch report separate from power flow
and its editable session. A change to the input, accepted load edits or
dispatch settings removes the old result from the drawing. Switching
back to power flow retains the original solve. A dispatch snapshot uses
the label `opf-linear` or `opf-nonlinear` and names the displayed point.

The drawing shows terminal-to-ground magnitudes where a linear estimate
has no angle. It uses measured return voltages for AC phase-to-neutral
values. Missing measurements leave a gap, including on excluded islands.
Current or apparent-power loading uses the worse terminal against its
positive conductor rating. A zero rating has no percentage and remains
visible in the limit analysis.

## Run an experimental dispatch

Open a distribution case and enable **Experimental features** in Settings.
Choose **Linear OPF** or **Nonlinear AC OPF** under Calculation. The host
must configure a compatible AC OPF reactor. A failed capability check
leaves power flow available for supported cases.

Choose the generator and inverter channels that may move. The controls
show a baseline and accept lower and upper bounds in watts and vars.
Equal bounds fix a channel's P or Q. Unselected channels keep both
values. Select dispatch cost or net source import. Automatic selection
uses import in kW when the feeder has no cost data.

**Model and solver settings** controls the linear approximation, reference
voltages, neutral records and solver tolerances. Set a time or iteration
limit for the nonlinear run. A limit can return a stopped iterate, which
might violate constraints. **Stop** cancels a running worker.

**Numerical coordinates** chooses the units the nonlinear solver works in:
one base for the network, per unit by voltage zone, or per unit by zone
ampacity. The model and its limits are the same in every
choice. The number of iterations can differ, and a case with several local
optima can end in a different one. The result panel lists each zone with its
voltage base, its power base and where the power base came from. A warning
above the list says when a zone has no rated line or switch to take a base from.

Switch between **Baseline**, the estimated or solved point and **AC check**.
The drawing and tables follow the selected point. **Refine with nonlinear
OPF** solves the same linear problem and uses its checked dispatch to
initialize the nonlinear model. The calculated dispatch is temporary.
Switch back to power flow to save or export a power flow Study.

## Compare limits and control changes

The comparison lists measured line losses and voltage ranges for each
reference. A linear point supplies terminal magnitudes only. Compare
values across columns with the same reference and unbalance metric.
The drawing counts buses and branches with usable measurements and
ratings. The limit lists show the individual bounds, including those
that the drawing cannot evaluate.

Select a device or limit to locate its bus or branch. A circle on a
channel range marks its baseline and a vertical tick marks its current
dispatch. Brackets mark active bounds. Filter limits to find hidden AC
violations or rows without enforcement or a check. A weakly active bound
can have little effect on the objective. A marginal of −0.001 kW/W on
an upper bound means raising that bound by 1 W would reduce source import
by about 0.001 kW locally.

Review the model assumptions before interpreting these values. Errors
give the dispatch point minus the AC check. The measurement lists follow
the displayed operating point and preserve both ends of each conductor.
Positive power flows into the device at that end.

## Read the schematic

A completed dispatch opens the schematic for feeders with a graph.
Select the dispatch point and use **Color by** to highlight changes
and limits. The baseline and AC check retain their own measurements.

| View | Buses | Branches |
| --- | --- | --- |
| Change in voltage and loading | Largest absolute terminal voltage change, with sign | Change in peak loading, in percentage points |
| Change in reactive generation | Sum of changes in generated vars | Equipment colors |
| Binding limits | Bus and device limits | Equipment limits |
| AC error | Largest signed terminal voltage difference in magnitude | Largest signed current difference in magnitude across conductors and ends |

Each numeric scale spans the positive and negative of the largest
absolute difference for that quantity. Voltage changes use the same
terminal and ground reference. In **AC error**, F and T identify the
from and to ends. The binding view shows the most severe mark per
element. An exclamation mark indicates a model or AC violation. Filled
and hollow diamonds mark active and weakly active limits, and triangles
mark nearby limits. Review the lists to see all rows at a shared bus.
