# Prepare contingency cases

## Screen outages in the browser

Open a live balanced case and choose **N−1** in the panel strip. The screen starts from
the case dispatch with committed demand and rating edits. A worker runs
the study in this tab. Changing the case or accepting a new solution
clears results from the previous revision.

1. For a list of named outages, open **Study files**, choose PSS/E or
   TARA and attach a `.con` file. Include the corresponding `.sub` and
   `.mon` files when needed. For TARA exclusions, supply the `.mon` and
   `.exc` files together and choose each included file by name. The panel
   can also use a monitor file with automatic branch outages. Use UTF-8
   text and leave room for the encoded settings within the 16 MiB limit.
2. Choose **DC** or **AC**, the post-contingency rating and a loading threshold
   in percent. DC defaults to rating A. AC defaults to B after a contingency
   and checks the base at A. An optional DC prefilter can skip AC solves.
   For an input with a solved operating point, try **Stored solution** under
   **Initial voltages** if the AC base fails to converge. This starts from
   stored voltages and checks which machines are already at reactive limits.
   **Automatic** uses this start for PSS/E cases and applies case setpoints
   otherwise. A flat start uses 1 pu before applying setpoints.
3. Expand **Outages, monitors and range**. Outage filters choose which
   branches to open in an automatic sweep. Monitor filters choose which
   branches to check. Detail and verification use the same selection.
   For an attached list select a contingency by its position, including when
   the contingency opens a single branch. The first contingency is numbered 1 in this panel.
4. Choose **Run DC screen** or **Run AC screen**. **Stop** cancels the
   active operation. **Retry** opens the worker again if needed. Export
   the current range before moving to another one.

Read **Coverage and limits** alongside the violations. A solved contingency
can still have dropped islands or unsettled controls. The incomplete count
includes each contingency outside the range and each contingency without a settled,
whole-network result once. Excluded equipment, missing monitors and an
unsettled base can also prevent full coverage. Zero violations under
incomplete coverage leave some operating conditions unchecked.

Rank by violation count, peak loading or contingency order. Peak loading omits
contingencies without a defined loading multiple. Choose a contingency to inspect
its branch flows or AC bus voltages. Equipment links select the matching
element on the map or single-line diagram. **Verify contingency** rebuilds the
network and compares the two calculations where their measurements and
statuses agree.

**Export JSON** saves the range, settings and any inspected contingency locally.
Treat that report as case data. **Save tool calls** records the choices and
revision tokens for the [browser tools](webmcp.md#screen-a-balanced-network).
Run the calls in the same tab on the same revision. Each call ranks up to
512 contingencies. Calls for a selected contingency retain the current flow or voltage
view. Local text search affects only the panel. Changing attached files
ends the current agent grant and clears previous results. Changing a named
list also resets outage filters and contingency positions. Other settings stay
with the current case revision. Granting a new read can expose study
results to the agent provider.

## Build an equipment index in Rust

Enable the `contingency` feature of the Rust crate. Use one PowerIO equipment
index for the network as received. Expand automatic selections before changing
the network topology.

```rust
# extern crate tellegen;
# extern crate powerio;
use powerio::{BalancedNetwork, PsseEquipmentIndex};
use tellegen::contingency::{parse_sub, ContingencyList};

fn cases(grid: &BalancedNetwork, con: &str, sub: &str) -> Result<ContingencyList, String> {
    let index = PsseEquipmentIndex::new(grid);
    let (groups, notes) = parse_sub(sub)?;
    let mut list = ContingencyList::parse_con(con)?.with_subsystems(groups);
    list.notes.extend(notes);
    Ok(list.expanded(&index))
}
```

PowerIO reads the standard contingency and subsystem records. For a TARA
deck with individual winding operations or signed demand changes, use
`tellegen::contingency::tara::read_con(con)`. Each file can contain up to
16 MiB and 250,000 lines, with at most 64 KiB per line.

Keep the original list for export. Use the row number to distinguish cases
with the same name. Check `notes`, `set.automatic` and `unsupported_actions()`
for omitted blocks, selections that still require subsystem definitions and
cases with unsupported instructions. Equipment binding and the physical
outcome of each case require separate checks.

## Read monitoring exclusions

Use `tara::Exclusions::parse(text)` to read a self-contained exclusion
list. For a deck with `%include`, pass the root name, its contents and
a `BTreeMap<String, String>` of the supplied files to
`Exclusions::with_includes`. Include paths resolve relative to the
file naming them. Only the supplied text is accessible. The reader
keeps repeated entries in order and records their file and line.

The expanded input shares the file size and line limits above and allows
up to 256 includes and 16 levels including the root. An unresolved file,
cycle or malformed exclusion rejects the whole list.

## Represent converter terminals in a study

Use `tellegen::contingency::devices::project(&network, true)` to examine
the injections at the AC ends of a scheduled HVDC transfer. The returned
report maps each link to its two generator rows and totals the reactive
demand of line-commutated converters. A static var compensator can hold
a regulated bus voltage within its limits while retaining its stated active
power withdrawal.

The working copy takes each represented device out of service to count
its injection once. Exclude these rows from dispatch using
`devices::is_synthetic`. Pass `false` to omit the HVDC transfers and
inspect `report.ignored`. Keep the original network for export.

## Evaluate transformer impedances and switch flows

Use `tellegen::contingency::impedance::prepare(&network, true)` to apply
PowerIO correction tables at the stored taps and angles. The returned pair
contains a working network and the number of scaled targets. Pass `false`
to recover nominal impedances without discarding the tables. An impedance
edited since the previous evaluation becomes the new nominal.

Use `equipment::project_switches` to keep individual switch openings available.
Its row map identifies the replacement branch for each closed switch. Check
`notes` for ideal switches represented by a small finite reactance. When
normalizing beforehand, select PowerIO's `ClosedSwitchPolicy::Keep` to retain
switch rows.

For a three-winding transformer with one open winding, build the numerical
view with `equipment::analysis_network`. It preserves both terminal taps and
ratings when a live star leg has zero impedance. An ideal leg with a grounded
star shunt has no such series equivalent. Rebuild the view from the physical
transformer after a tap or phase change.

Use `equipment::supervise(&network, false)` to hold reactive-flow taps and
shunts that regulate other devices at their initial values. Passing `true`
also repairs inverted voltage bands around the stored target voltage. Inspect
`repaired_shunts` for each changed field. Keep the source for export.

## Select an island and follow the original equipment rows

`prepare` builds a study copy from a PowerIO network. Keep the original
module for its import diagnostics and for writing the case back.
Prepare from the original equipment rows before normalizing. A downstream
copy may have lost the difference between a line and a unit-ratio
transformer or the source format needed to identify a default circuit.
Use the reported bus numbering when joining results to equipment. If
an older report omits this field, its numbering is unknown.

```rust
# extern crate tellegen;
# extern crate powerio;
use powerio::BalancedNetwork;
use tellegen::contingency::{prepare, Hvdc, IslandChoice, MergeRule, Prepared};

fn study(grid: &BalancedNetwork, bus: usize) -> Result<Prepared, tellegen::EngineError> {
    let options = tellegen::contingency::Prepare::new(
        MergeRule::Exact,
        IslandChoice::Containing { bus },
        Hvdc::Inject,
    );
    prepare(grid, &options)
}
```

The default keeps all rows and de-energizes buses outside the largest AC
island with a stated reference. The first stated reference breaks size ties.
`Whole` requires a single energized island. Both choices need one stated
reference with a balancing generator. `Largest` and `Containing` cut the
network down to the selected island and let PowerIO assign a reference
from the physical generators. A disconnected winding can retain an isolated
bus row even when its injections have been removed.

Resolve outages against `study.source()`. Call `study.place("branch", row)`
with the original zero-based row to find its row in `study.network()` or
learn why it was removed. For a switch opening, `study.switch_branch(row)`
returns the equivalent branch if one remains. An explicit merge removes
individual switch openings. `study.hvdc_terminals(row)` identifies any live
terminal generators, including the retained end of a boundary transfer.

Check `study.report()` for folded charging, control changes and trimmed
generation and load. Positive boundary power means an import.
`Prepare::planning()` also estimates the reactive output of regulating
devices at the stored voltages, in source order within their limits, and
reports any remaining mismatch. `study.for_export()` rejects a transformed
study. Write the original PowerIO module instead.

## Build the DC branch columns

Use `DcModel::from_prepared` to consume a study once. To start from a typed
PowerIO module, use `DcModel::from_module`. It rejects error diagnostics
and a reported omission of PSS/E series FACTS devices. A bare network
cannot recover a discarded diagnostic. The module path retains other
findings in `diagnostics()`. Review those findings for
equipment omitted or approximated during import.

```rust
# extern crate tellegen;
use tellegen::contingency::{DcModel, Prepared};

fn branch_mw(study: Prepared, angles: &[f64]) -> Result<Vec<f64>, tellegen::EngineError> {
    let model = DcModel::from_prepared(study)?;
    let flows = model.branch_flows(angles)?;
    Ok(flows.into_iter().map(|p| p * model.base_mva).collect())
}
```

Supply one angle in radians per row of `model.network.buses()`, including
isolated buses and star points. The result follows the active PowerIO
columns. Positive flow goes from `br_from` to `br_to`. Set `sw[e]` to zero
to open a branch. The calculation evaluates the supplied angles without
solving a new power balance. Both DC and stated flows require one switching
state per branch, either zero (open) or one (closed).

The DC and pi models store one per-unit apparent-power limit per branch
and rating set (A, B and C). Apply that limit at both ends of the branch
or winding. A finite zero requires zero apparent power. Positive infinity
means no limit. MATPOWER and PSS/E imports convert their raw zero ratings
to unbounded limits. Switches use the typed A rating and the original
PSS/E convention for retained B and C fields.

The default uses the series susceptance at nominal winding ratios and
includes phase shifts. Call `scale_to_stated_voltages()` before factoring
the model to apply the stored voltage magnitudes and winding ratios to
both the slope and the phase injection. Repeating the call has no effect.
`DcModel::from_instance` keeps the supplied DC formula and HVDC treatment
and skips preparation. Its bus settings must agree with the equipment
setpoints. Both paths require one energized AC island. Active storage
and unresolved zero-impedance columns prevent construction.

Bind equipment on `parsed()` and follow its row into `source()`, the
prepared network. Use `switch_branch` and `winding_index` with zero-based
prepared rows and winding positions. `branch_identity(e)` reports the
original terminals and one-based winding number. `branch_ids` are one-based
positions in the expanded branch table and `gen_ids` are one-based prepared
generator positions. `branch_source_rows` and `gen_source_rows` give the
original zero-based positions where they exist.

### Check the supplied equipment before a DC solve

A supplied `DcPfInstance` must leave AC equipment on isolated buses out
of service. Use `DcModel::prepared` to de-energize those rows on a study
copy. Supply original equipment identifiers. Projected converter,
compensator and switch identifiers belong to a prepared study, which
`DcModel::from_prepared` can consume together with its row maps.

An HVDC line with a terminal already isolated in the source injects at
neither end. `devices::project` lists these rows in `report.inactive_hvdc`.
If both ends start energized and the study selects one of their islands,
the retained terminal still supplies the scheduled boundary injection.

A purely resistive branch has zero DC slope under the series susceptance
formula. Inspect `preparation.notes` for the affected rows. The AC model
retains their currents. A DC factorization needs a path of closed branches
with nonzero slope from each energized bus to its reference.

## Evaluate AC terminal powers

Build the pi models with `pi::pi_branches`. PowerIO assembles the branch
admittances and folds self-loops into the per-bus shunts `gs` and `bs`.
The bus and branch arrays follow the DC model, including its retained
isolated bus positions.

```rust
# extern crate tellegen;
use tellegen::contingency::{pi, DcModel};

fn terminal_mw(
    model: &DcModel,
    vm: &[f64],
    va: &[f64],
) -> Result<Vec<(f64, f64)>, tellegen::EngineError> {
    let ac = pi::pi_branches(model)?;
    let power = ac.flows(vm, va, &ac.tap, &ac.shift, |e| model.sw[e] > 0.)?;
    Ok(power.pf.into_iter().zip(power.pt)
        .map(|(f, t)| (f * model.base_mva, t * model.base_mva))
        .collect())
}
```

Both signs point into the branch. Their sum gives the active loss.
Use per-unit magnitudes and radians for bus angles and phase shifts.
`pi::case_voltages` supplies starting values with a flat fallback for
missing voltages.

Pass a changed tap or shift array to `flows` to evaluate a new setting.
For a single trial, `block_at` evaluates the nodal admittance block and
`affected` identifies all columns that need a new block. Independent
tables scale their own star legs. Coupled tables scale the three pair
impedances at the controlling winding before converting them to a star.
A terminal magnetizing shunt stays fixed as the winding moves. A singular
trial produces a nonfinite block and `flows` returns an error on a closed
branch. Keep the same branch order for each control array.

## Recover the stated active flows

Use `stated::stated_flows` to evaluate an operating point at the physical
bus voltages already in the model. The result follows the same dense
columns as `branch_flows`. Both powers enter the branch. `midpoint()`
gives the through power from the first terminal to the second.
`loss_withdrawal(&model)` assigns half of each loss to each endpoint.

```rust
# extern crate tellegen;
use tellegen::contingency::{stated, DcModel};

fn worst_mw(model: &DcModel) -> Result<Option<(usize, f64)>, tellegen::EngineError> {
    let flows = stated::stated_flows(model)?;
    Ok(flows.check.worst.map(|(k, p)| (model.report_bus(k), p * model.base_mva)))
}
```

A positive residual means the network draws more than the specified
injection. The check includes the reference, the generator setpoints,
scheduled HVDC, voltage-dependent loads and shunts at the stored voltage.
It leaves the dispatch unchanged. Verify the residual before using these
flows as a base.

Each closed three-winding transformer gets a star voltage from current
balance at the connected terminals, including its star shunt. This also
sets the star magnitude for DC voltage scaling. Scale the intact base case
before opening branches. An open transformer draws no terminal power and
has no positive star voltage for scaling. Changing `sw` recomputes the
affected star voltage on the next call to `stated_flows`. The stored
voltages and any previously scaled DC coefficients stay fixed.

When a network declares a zero-impedance threshold, the calculation
balances retained zero-resistance line ties at or below that threshold.
PowerIO distinguishes lines from transformers by their stored taps and
phase shifts. Prepare from the original network when a normalization
would replace absent taps with explicit unity taps.

The first ties in branch order that connect distinct groups form a tree
for each group. `check.ties` counts them. Each tie in `check.loop_ties`
closes a cycle and receives zero series transfer. This choice preserves
terminal charging. Other cycle splits can satisfy the same bus balances.
The group's remaining imbalance appears at its reference or its first
dense bus. An explicit merge removes the contracted rows from the result.

## Solve a switched DC network

Use `assembly::dc_pf` with one net injection in per unit per analysis bus.
Include generation, demand and DC links. The solver subtracts conductance
withdrawals and accounts for each closed phase shifter. It fixes the
reference angle at zero and returns the net injection needed there.
Isolated bus rows need zero injections and keep zero angles.

```rust
# extern crate tellegen;
use tellegen::contingency::{assembly, bridges::BridgeTree, DcModel};

fn solve(
    model: &DcModel,
    injection: &[f64],
    column: usize,
) -> Result<(f64, Option<u32>), tellegen::EngineError> {
    let solution = assembly::dc_pf(model, injection)?;
    let tree = BridgeTree::from_model(model)?;
    Ok((solution.reference_injection * model.base_mva, tree.cut_size(column)))
}
```

`solution.va` gives radians and `solution.f` gives per-unit active power.
Branch orientation follows `model.br_from` and `model.br_to`. A closed
branch with zero slope cannot establish a DC path. Every energized bus
needs such a path to the reference through branches with nonzero slope,
even a bus with no net injection.

`cut_size` counts the analysis buses, including synthetic star points,
that would lose their path to the reference if this column opened.
`separates(column, bus)` checks one dense bus. Parallel circuits have
distinct columns. Rebuild the tree when you change switches or slopes.

## Set the generator schedule and initial flows

Use `basis::operating_point` to solve a lossless DC power flow at the
case setpoints or a partial generator schedule. Each dispatch pair gives a
one-based prepared generator row from `model.gen_ids` and an output in MW.
Use the IDs of the model being solved. Normalization can remove offline
rows and change these positions. Unspecified machines keep their
setpoints. The reference balances any
remaining mismatch. The schedule stays separate from the model.

```rust
# extern crate tellegen;
use tellegen::contingency::{basis, Basis, DcModel};

fn flow_mw(
    model: &DcModel,
    changes: Vec<(usize, f64)>,
) -> Result<Vec<f64>, tellegen::EngineError> {
    let point = basis::operating_point(model, &Basis::Dispatch(changes))?;
    Ok(point.flow.iter().map(|p| p * model.base_mva).collect())
}
```

A dispatch must name each machine at most once. Out-of-service machines
and projected converter or compensator rows cannot be redispatched here.
The calculation evaluates a schedule without enforcing generator limits.

Use `basis::operating_point_with` and `BaseFlows::new(flows, losses)` to
choose how the initial flows use the stored operating point.

| Flows | Losses | Active flow |
| --- | --- | --- |
| `FlowBase::Dc` | `Losses::None` | Lossless DC solution |
| `FlowBase::Dc` | `Losses::Stated` | DC solution after withdrawing half the estimated AC loss at each end |
| `FlowBase::StatedAc` | `Losses::None` | Midpoint of the stated terminal powers in the direction of the branch |
| `FlowBase::StatedAc` | `Losses::Stated` | Stated active power entering the first terminal |

Stored bus voltages belong to the original schedule. Use `Basis::Setpoints`
whenever you include stated AC flows or losses. Check `point.stated` for
the remaining active imbalance and any ambiguous tie transfers.

## Reuse the DC factor across schedules

Build `screener::DcFactor` once for repeated injections on the same
network. The factor borrows the model. Build a new factor after changing
the topology, switches or voltage scaling.

```rust
# extern crate tellegen;
use tellegen::contingency::{screener::DcFactor, DcModel};

fn compare(
    model: &DcModel,
    first: &[f64],
    second: &[f64],
) -> Result<Vec<f64>, tellegen::EngineError> {
    let factor = DcFactor::new(model)?;
    let before = factor.flows(first)?;
    let after = factor.flows(second)?;
    Ok(after.iter().zip(before).map(|(a, b)| (a - b) * model.base_mva).collect())
}
```

The inputs follow the same per-unit convention as `assembly::dc_pf`.
`factor.operating_point` also accepts a schedule and a base flow choice.
The solver checks the grounded equations and recovery of a known angle
vector before accepting a factor. It tries Cholesky first, then symmetric
LDLᵀ and pivoted LU if needed. A singular system returns an error.

`factor.stats()` reports the accepted method, ordering and storage.
The symmetric storage count includes any supernode padding. The LU
backend leaves the storage count and fill ratio at zero.

## Combine openings and injection changes

Call `DcFactor::post_flows` to open several branches and change injections
in a single calculation. Supply the initial net injections in per unit,
the zero-based dense branch columns to open, and the changes as pairs of
dense bus index and per-unit power. Multiple changes at one bus add up.

```rust
# extern crate tellegen;
use tellegen::contingency::{screener::DcFactor, DcModel};

fn post(
    model: &DcModel,
    injection: &[f64],
    first: u32,
    second: u32,
    load_bus: u32,
) -> Result<Vec<f64>, tellegen::EngineError> {
    let factor = DcFactor::new(model)?;
    let additional_load = -5.0 / model.base_mva;
    factor.post_flows(injection, &[first, second], &[(load_bus, additional_load)])
}
```

An opened column returns zero power. The model and initial dispatch stay
unchanged. This calculation requires the remaining network to stay
connected. Use distinct closed columns for each request.

The calculation solves a block of unit transfers and a small coupled
system for the opened columns. An unstable division returns a numerical
error. Large simultaneous openings use a fresh sparse solve to limit
dense workspace.

## Choose circuits and signed interfaces

Pass the source monitor and subsystem files to PowerIO through `parse_mon`
and `parse_sub`. Resolve each selection against the prepared model used by
the study. A circuit retains its source identity through a bus merge or an
island selection. Closed switches are selectable alongside parallel lines.

```rust
# extern crate tellegen;
use tellegen::contingency::{parse_mon, parse_sub, DcModel, Monitored};

fn select(model: &DcModel, mon: &str, sub: &str) -> Result<Monitored, String> {
    let (monitor, monitor_notes) = parse_mon(mon)?;
    let (subsystems, subsystem_notes) = parse_sub(sub)?;
    let mut selected = Monitored::resolve_dc(model, &monitor, &subsystems)?;
    selected.notes.extend(monitor_notes);
    selected.notes.extend(subsystem_notes);
    Ok(selected)
}
```

An interface sums the flow at the first terminal named for each member.
A missing member prevents the sum from being evaluated. An explicit zero MW
rating constrains the transfer. An omitted rating leaves the transfer
unconstrained. Check `unmonitored` for selected equipment that preparation
removed. Resolve the files again if equipment order or network topology changes.

### Apply study exclusions

For TARA instructions, call `tara::monitored` with the monitor text,
subsystems and any parsed exclusions. This resolves the named equipment
before folding voltage ranges onto merged buses. A hard exclusion removes
the check. A soft exclusion keeps it and attaches the supplied comment.
Exclusions for a named contingency apply only to its matching cases.

```rust
# extern crate tellegen;
use tellegen::contingency::{tara, DcModel, Monitored, SubsystemSet};

fn apply(model: &DcModel, mon: &str, sub: &SubsystemSet, exc: &str)
    -> Result<Monitored, String>
{
    let exclusions = tara::Exclusions::parse(exc)?;
    tara::monitored(model, mon, sub, Some(&exclusions))
}
```

A missing interface terminal or a conflicting pair of voltage bands
prevents the selection from being used. Review the notes and the list of
removed elements before running the study.

## Compare outage results in input order

Create a `Screener` from the network and a generator schedule. It reuses
the sparse factor across single-branch outages and named edits. Restrict
the outage set separately from the monitored lines. A named case applies
all its openings and injection changes together.

DC and AC keep the prepared reference bus. Tripping its last balancing
generator leaves a case unresolved unless the same case starts a replacement
at that bus. Dispatching generation elsewhere can change the pickup but
cannot move the reference.

```rust
# extern crate tellegen;
use tellegen::contingency::{
    engine::Screener, report::{IslandPolicy, ScreenOptions}, ContingencyList,
};

fn compare(screen: &Screener, deck: &ContingencyList)
    -> Result<(usize, usize), tellegen::EngineError>
{
    let mut options = ScreenOptions::default();
    options.islands = IslandPolicy::Report;
    let all = screen.screen_all(&options)?;
    let expanded = screen.expand(deck);
    let named = screen.screen_list(&expanded, &options)?;
    Ok((all.splits_network, named.cases.len()))
}
```

Use `screen_list_range` for a page of an expanded list. The starting
position is zero-based. Case references stay absolute, even when names
repeat. Unresolved rows keep their positions and reasons. Pass an
individual case to `case_detail` for the post-outage flows or to
`case_brute_force` to check it with a fresh solve.

`IslandPolicy::Report` flags a split without solving it. The default
`IslandPolicy::Drop` keeps the reference component. Losing more than
half the live physical buses counts as system loss. If two windings
remain closed on a transformer, opening either removes both. Losing a
synthetic star point alone does not count as losing a physical bus.

The line summary uses the selected rating before and after an outage.
In the optional flow table, `pre_loading` uses the normal A rating and
`post_loading` uses the selected rating. Both are fractions. A zero line
or interface rating has no loading ratio and an absolute transfer above
0.000001 MW violates that limit. Unrated lines stay out of overload
rankings. A missing flow is distinct from zero.

Set `flow_table` explicitly to override the default, which includes a
table when a monitor deck is supplied. Use a smaller selection or a
shorter range if the table would exceed 20 million values. Native parallel
runs return results in input order. To stop between batches, return
`false` from the progress callback to `screen_all_with` or
`screen_list_with`. WebAssembly uses the serial solver.
