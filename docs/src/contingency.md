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
