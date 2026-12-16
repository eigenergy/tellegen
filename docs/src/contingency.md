# Prepare contingency cases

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
