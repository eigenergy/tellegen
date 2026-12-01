# Water benchmark

Timings and checks of `tellegen-water` (GGA, EPANET's method; the content
model on Clarabel; NC and NCD on POUNCE; extended period simulation; pump
scheduling) on a corpus of EPANET networks, against EPANET 2.2 and WNTR's own simulator. Nothing here
ships, and the networks are not vendored: `corpus.txt` names them under
environment variables (`POWERIO_WATER_DATA`, `WNTR_NETWORKS`, `UTILITY_MODELS`;
see its header), so it holds no machine's paths.

| File | What it does |
| --- | --- |
| `corpus.txt` | `label path` per line: the networks to run, under `$NAME/` roots from the environment. |
| `../../crates/tellegen-water/examples/water_bench.rs` | The runner. One JSON line per network, task, and POUNCE configuration. |
| `reference.py` | EPANET (WNTR's `EpanetSimulator`) and WNTR's `WNTRSimulator` on the same files, and each network's EPANET heads at t = 0 for the runner's `--reference` check. |
| `summarize.py` | Markdown tables from the JSON lines. |

## Running

```bash
cargo build --release -p tellegen-water --example water_bench
export POWERIO_WATER_DATA=<powerio>/powerio-water/tests/data  # reference.py needs it
export WNTR_NETWORKS=<wntr install>/wntr/library/networks UTILITY_MODELS=<dir>  # optional
B=target/release/examples/water_bench
python -I validation/water-bench/reference.py validation/water-bench/corpus.txt out/
$B --corpus validation/water-bench/corpus.txt --threads 1 --deadline 120 \
   --reference out/ --out out/results.jsonl
python3 validation/water-bench/summarize.py out/results.jsonl out/reference.jsonl
```

- `--threads 1` pins FERAL and rayon to one thread, as the browser's water
  worker runs; leave it off to measure the native parallel factorization.
- `--deadline` stops a solve or simulation through its progress sink after
  that many seconds. The record says `stopped_at_deadline`; no solve limits
  itself otherwise.
- `--config NAME:option=value,...` adds a POUNCE configuration (through
  `tellegen_water::tuning`); `default` always runs. For example
  `--config cont:complementarity_strategy=continuation`.
- `--tasks` picks from `read,gga,content,nc,ncd,simulate,schedule`; `--only`
  one network.

The schedule task gives every pump a relative speed range of 0.5 to 1.2,
minimises energy, and keeps tanks at their starting level, the water panel's
defaults. Networks whose feasible schedules need pressure overrides
(van Zyl's stations) report infeasible here.

EPANET's times include WNTR writing the input file and reading EPANET's
binary output, so they overstate EPANET's own solve slightly.

## Coverage

Networks with constant-power pumps (EPANET's `POWER` keyword: ky4, ky10,
Net6) do not yet build a hydraulic snapshot, so only the references run on
them.
