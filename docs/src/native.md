# Rust and the command line

Use `tellegen` in a Rust process to keep a study open across edits.
Use the CLI to pass PowerIO modules between programs or to
[screen contingencies](contingency-cli.md) directly from case files.

## Solve a three-bus network

Create a binary crate with a current stable Rust toolchain. Use the
same PowerIO series as the [Tellegen crate](https://github.com/eigenergy/tellegen/blob/main/Cargo.toml).

```sh
cargo new dispatch
cd dispatch
cargo add tellegen --features sensitivity
cargo add powerio@0.12
```

Download [case3.m](https://github.com/eigenergy/tellegen/blob/main/python/tellegen/mcp/examples/case3.m)
to the `dispatch` directory. Save this program as `src/main.rs` and run
`cargo run`. It calculates DC optimal power flow (OPF), then adds 1 MW
of demand at bus 2 and solves again.

```rust,no_run
# extern crate tellegen;
# extern crate powerio;
use tellegen::{ElementKey, NetworkEdit, Problem, Study};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let source = powerio::Source::from_memory("case3.m", std::fs::read("case3.m")?)?;
    let network = powerio::parse(source)?;
    let module = tellegen::ir::balanced_module(network)?;
    let json = tellegen::ir::serialize_module(&module)?;
    std::fs::write("case.pio.json", &json)?;

    let mut study = Study::new(&json, Problem::DcOpf)?;
    let base = study.solution().objective.ok_or("missing base cost")?;
    let changed = study.commit(&[NetworkEdit::AddLoad {
        bus: ElementKey::Id(2),
        p_mw: 1.0,
    }])?;
    let cost = changed.objective.ok_or("missing new cost")?;
    println!("Generation cost per hour: {base:.2} -> {cost:.2}");
    Ok(())
}
```

The program writes the original network to `case.pio.json` for the CLI.
The cost should rise from **626.95** to **638.48** per hour, as in the
[browser](browser-example.md) and [Python](python.md) examples.

In Rust, `Study::commit` appends edits. Committing this edit twice
adds 2 MW in total. Use `replace_edits` with a complete set of edits
relative to the base case for an independent trial. Pass an empty slice
to `replace_edits` to solve the original case again.

For a single request, use `tellegen::solve_module_json`. To include
derivatives in a study result, use `commit_with` or `replace_edits_with`
and specify the [sensitivity requests](sensitivity-interface.md). The
`sensitivity` feature enables `Study` and is on by default.

## Run the CLI

Build the CLI from the [Tellegen repository](https://github.com/eigenergy/tellegen)
using its pinned Rust toolchain. These commands run from the repository
root and include the optional contingency calculations.

```sh
cargo build --locked -p tellegen-cli --features contingency
target/debug/tellegen capabilities
target/debug/tellegen describe
target/debug/tellegen screen python/tellegen/mcp/examples/case3.m --rating a
```

`capabilities` lists the calculations available in this build.
`describe` prints command and request schemas. In the
[screening report](contingency-cli.md), look for line 2–3 carrying
150% of its rating after line 1–2 opens.

The general solver takes a **PowerIO module** on standard input. Copy
`case.pio.json` from the `dispatch` directory to the repository root.
Solve the base case again and check that `objective` in `solution.json`
agrees with the original 626.95 per hour.

```sh
target/debug/tellegen '{"formulation":"dcopf"}' < case.pio.json > solution.json
```

Use [saved studies](studies.md#native-and-agent-access) for a portable
history of several operating points. For a native unbalanced feeder,
see [distribution power flow](multiconductor-pf.md).
