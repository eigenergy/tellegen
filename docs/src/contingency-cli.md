# Screen outages from the command line

Build the CLI with the `contingency` feature. Use a balanced network that
PowerIO can read, a stored `.pio.json` module, or `-` for a module on stdin.

```sh
cargo build --locked -p tellegen-cli --features contingency
case_file=python/tellegen/mcp/examples/case3.m
target/debug/tellegen screen "$case_file" --rating a --threads 2
target/debug/tellegen pf "$case_file" --start flat
target/debug/tellegen screen "$case_file" --formulation ac --rating b --base-rating a
```

All three outages solve in this example. In the DC report, opening line 1–2
leaves line 2–3 carrying −90 MW against a 60 MW rating. The sign means the
flow goes from bus 3 to bus 2. Its `post_loading` of 1.5 means 150% of the
rating. The AC report measures about 99.34 MVA on that line for the same
outage and flags a second overload when line 1–3 opens.

To read a stored module from stdin, run `target/debug/tellegen pf - --start flat < case.pio.json`.

`screen` checks individual branch outages with a DC model by default. Use
`--formulation ac` for AC re-solves or `pf` for one AC operating point.
`--operating-point` returns the base of a screen. AC base ratings use
`--base-rating`. For all flags and allowed values run `tellegen screen --help`.

## Select named cases and monitors

```sh
tellegen screen case.raw --con study.con --sub groups.sub --mon limits.mon \
  --flow-csv flows.csv --out results.json
tellegen screen case.raw --con study.con --sub groups.sub --case-index 2 --brute-force
tellegen screen case.raw --dialect tara --mon limits.mon --exc rules.exc \
  --include local.exc=local.exc --formulation ac
```

The default study syntax is PSS/E. TARA exclusion includes resolve only
against explicit `--include NAME=FILE` mappings. Each study deck and the
combined exclusion files are limited to 16 MiB.

- `--case-index` counts from zero after subsystem expansion. Repeated
  display names keep their original order. A missing subsystem or piece
  of equipment can leave a case unresolved.
- `--range 20:10` requests up to ten individual outages starting at
  zero-based position 20 after filtering. With `--con` the slice covers
  expanded cases, including unresolved records. References in the
  report stay relative to the full list. `--contingency-kv` and
  `--contingency-areas` restrict DC outages. `--monitor-kv` requires both
  physical ends inside the inclusive kV band. `--monitor-areas` matches
  either end.
- `--branch 1` uses a one-based prepared branch row. `--uid` accepts a
  unique equipment identifier. Add `--brute-force` to check one outage or
  named case by fresh factorization. DC returns the independent flow rows.
  Use `--continuation` with single slack for a named AC case that contains
  only branch openings, opens at least one active branch and leaves the
  network connected. For mixed actions or ties treated as zero impedance,
  omit `--continuation` and keep `--case-index` to solve the case directly.
- `--dispatch schedule.json` reads a JSON object such as `{"2":30.0}` mapping
  one-based prepared generator rows to MW. The remaining machines keep
  their schedules. Use the case schedule when requesting stated DC flows
  or losses. For AC, `--slack distributed` shares the imbalance among
  participating machines according to their available capacity.

## Interpret the results

The report uses MW for active power, MVAr for reactive power, MVA for
apparent power, degrees for bus angles and per unit for voltage magnitudes.
Loading is a fraction of the limit. A threshold of `1` means 100%.
DC compares MW to the selected rating. AC uses the selected terminal
measure. A missing rating removes that thermal check. A finite zero
rating retains an absolute check and has no loading ratio.

Check coverage, unresolved cases, island treatment and the solution
status before using a result. AC reports distinguish nonconvergence,
unsettled controls and cases skipped by `--prefilter`. For a stored AC
base, `--ac-base stored:0.5` applies closure injections using a 0.5 MVA
threshold and reports their magnitudes and the control stages on stderr.

With `--continuation`, `trace.lambda` is the last opening fraction reached
with controls active. Only a controlled solution at 1 supplies endpoint
`detail`. A frozen-control arc can still reach 1 or locate a voltage fold.
Read `trace.weakest` at `trace.weak_at`. Each `dv_dlambda` is the signed
voltage slope in pu per unit of opening fraction. Near a fold, small
changes in the sample fraction can cause large changes in slope. Compare
slopes at the same fraction and check `trace.controlled_stop` separately.

The DC flow table defaults on with `--mon`. `--flow-csv` requests the table
and writes one record per branch and outage. `record` is the zero-based
position in the study, including the range offset. Missing measurements
are JSON `null` or empty CSV cells. The table has a 20 million cell limit.
Use `--range` or `--flow-table=off` to reduce output.

## Run a batch

```sh
tellegen screen case.m --threads 1 --chunk 32 --progress --repeats 3 \
  --max-violations 100 --timing-json timing.json --out report.json
```

The command writes one JSON report to stdout or `--out`. Each output
file needs an unused path and each artifact is capped at 128 MiB.
`--emit-matpower` exports the original network through PowerIO and
rejects a lossy export. A violation cap applies separately to each list.
The timing file records full counts by type and in total. Voltage counts
include base and post-outage rows. It also records model dimensions,
phase times in milliseconds and the DC factor statistics when available.
Peak resident memory is in bytes where the host exposes it.

Progress and diagnostics use JSON lines on stderr. Serial batches report
progress after each chunk. The default chunk holds 256 DC or 16 AC cases.
Parallel sweeps report start and completion.
Exit code 0 means the command produced a report. Check the report for
individual solve failures. Exit code 2 identifies an invalid request, 1
indicates an input or execution error, and 130 indicates cancellation.
The last error line contains `code` and `message`.
