# Texas7k distribution preparation

## Main energized island (PowerIO 0.11.7)

The current main-island derivative retains all six feeders and 15,299 loads,
with five unsupplied buses and three lines removed. After reproducing it using
`validation/evidence/studies/texas7k-reconversion/README.md`, prepare the shipping bundle:

```sh
python3 scripts/datasets/stage-texas7k.py \
  data/prototypes/texas7k-main-island data/shipping/texas7k-main-island \
  --main-island --wasm /path/to/built/wasm-pkg
```

`texas7k-main-island-source.json` pins the exact prepared input and its license,
modification notice, island-removal records and solver options. This mode reads
prepared files locally and checks every hash before reduction or manifest
changes. It removes redundant geometry, shares identical electrical line-code
records, and preserves their per-line source labels in a provenance sidecar.
No electrical values are rounded. The original full-pilot mode below remains
available for reproducing the historical bundle.

For the general staging wrapper, set
`TELLEGEN_TEXAS7K_MAIN_ISLAND=/path/to/prepared-main-island` when invoking
`scripts/stage-data.sh`. This takes precedence over the historical
`TELLEGEN_BMOPF_REPO` setting.

The destination contains `distribution-cases.json` and a content-addressed
`distribution/texas7k-p1uhs0_1247-*/` bundle. Its
`p1uhs0_1247.reduced.pio.json` is the hosted asset; the corresponding `.gz`
file is also included. The smaller `.reduced.bmopf.json` is an exchange-format
companion, not the hosted module. Checksums, source lock, removal provenance,
license notices, geographic verification and paired browser WASM solve evidence
are bundled together. This command prepares local operator data; deployment is
a separate operation.

## Historical full pilot

Run `python3 scripts/datasets/stage-texas7k.py /path/to/BMOPFDraftData data`
from a checkout with a built browser engine (`npm run wasm && npm run build:engine`).
The source lock pins committed input bytes and companion notices/options.
No download, commit, push, or deployment is performed by this script.

The preparation runs the reduction and paired WASM verification in
`validation/evidence/studies/texas7k-reduction`. Failed validation leaves the existing
manifest unchanged. Other case entries are preserved. Bundles include checksums,
source revision, provenance, licenses and validation reports; their names hash
the whole bundle, including run-specific timing evidence. Network module bytes
are reproducible with the same source lock, reducer and WASM artifact.

Retain the previous manifest and bundles for rollback. One staging process
should own a destination directory at a time. See [deployment](../../docs/maintainers/deployment.md) for
host preparation and the full-pilot browser check.

Test failure handling with `python3 scripts/datasets/test_stage_texas7k.py`.

## Recover missing prepared inputs

The main-island derivative is operator data, not a tracked repository file.
`prepare-texas7k.py` reconstructs its six checksum-pinned inputs from the public
BMOPFDraftData source. It uses the published PowerIO 0.11.7 Python wheel instead
of rebuilding historical CLI binaries. The deployed Tellegen dependency stays
on its normal stable release.

Use a clean checkout at the `workflow_revision` in
`texas7k-main-island-source.json`. Only `scripts/Texas7k`, `test/data/Texas7k`
and the pilot's `License.md`, `SOURCE_NOTICE.md`, and `tellegen_options.json`
are needed; a sparse checkout avoids the other generated datasets. Obtain
`powerio-dist/schemas/bmopf/0.2.0/bmopf.schema.json` from the PowerIO release
commit recorded in that same lock. The extraction checks its hash against the
converted document's schema provenance.

```sh
uv venv --python 3.12 /tmp/texas7k-python
uv pip install --python /tmp/texas7k-python/bin/python \
  -r /path/to/BMOPFDraftData/scripts/Texas7k/requirements.txt 'powerio==0.11.7'
/tmp/texas7k-python/bin/python scripts/datasets/prepare-texas7k.py \
  /path/to/BMOPFDraftData data/prototypes/texas7k-main-island \
  --schema /path/to/powerio-0.11.7/bmopf.schema.json \
  --wasm /path/to/current-stable/wasm-pkg
```

The helper verifies the clean source revision, all 62 original file hashes,
exact Python dependency versions, the full conversion hash, and every prepared
input hash. It reruns extraction's paired result comparison with the current
browser WASM and explicitly labels that evidence as WASM, not a fresh native
run. Output is installed atomically into a new directory only after these
checks pass. It never downloads data or deploys it. Then run the staging
command above to reduce and validate the hosted representation.

The prepared directory includes `reconstruction-provenance.json`, with the
source, dependency, schema and actual WASM hashes. Keep it with the operator
inputs. The hosted bundle retains its existing six-file source lock, license,
attribution, options and immutable checksums. Run
`python3 scripts/datasets/test_prepare_texas7k.py` for the source rejection tests.

# UAE grid for /water-visible/uae/

`uae.mjs` builds `apps/web/static/examples/uae/` (`module.json.gz`, `day.json`,
`plants.json`, `provenance.json`) from MapToGrid's OpenStreetMap export of the UAE.
Every figure it uses is in `uae-source.json` with the URL it came from, or is marked
there as an assumption.

```sh
node scripts/datasets/uae.mjs --check --wasm packages/engine/dist/wasm-pkg
```

By default the export is read from the git commit recorded in `uae-source.json` and
checked against its sha256, so a full clone is needed. `--regenerate /path/to/maptogrid`
instead runs MapToGrid's generator, at the recorded revision with its dependencies
installed, on the recorded 9 November 2026 Overpass snapshot. `--export file` uses any
other export.

The script replaces the export's generators with one per station from published capacity
lists (EWEC, DEWA, EGA; Sharjah's stations from OpenStreetMap tags), sets 50 Hz, scales
demand to a representative August day and doubles the ratings of equipment MapToGrid
added rather than mapped. `--check` solves all 24 hours and prints capacity against
published totals, dispatch by fuel, the price range across buses and the branches at
their limit. Output is byte for byte the same on every run.

# Texas7k grid and day for /water-visible/texas/

`texas.mjs` builds `apps/web/static/examples/texas/` (`module.json.gz`, `day.json.gz`,
`prices.json.gz`, `provenance.json`). The grid is Texas7k (Texas A&M, Birchfield et al.
2017; free for commercial or non-commercial use, citation requested) as tellegen-server
serves it as `case7000`, fetched from `https://tellegen.dev/api/cases/case7000/case` or
read from `--case`. The day is 15 July 2020 from PGLearn Texas7k (MIT), which
`texas7k-day.py` extracts from the pinned PGLearn files into `texas-day.json.gz`.

```sh
node --experimental-strip-types scripts/datasets/texas.mjs --check \
  --water apps/web/static/examples/texas/water/day.json
```

`prices.json.gz` holds each hour's DC OPF cost and the price at every bus. The page
uses it by default and solves the 24 hours live only on request. `--check` compares the
cost a data center at the page's opening site adds, estimated from those prices, with
solving each hour again for the three Texas choices: 0.4% apart. `--water` reads the water
network's day for that check. Its own pump and plant draw is not added to the prices:
PGLearn's demand is whole-system demand, so it is already in it.

## Synthetic trunk water networks (Texas and UAE)

Use the dataset guides to inspect the synthetic networks, their source
documents, assumptions, limits and archived solver checks.

- [Austin, Texas](texas-water-network.md) uses the Texas7k case.
- [United Arab Emirates](uae-water-network.md) uses the recorded UAE grid revision.
- [Cooling and water demand](uae-power-water.md) relates computing load,
  water use, pumping and hourly dispatch in the UAE example.

The guides link to the files served with each example. The application
reads `day.json` for the precomputed hydraulic day. Run
`python3 scripts/datasets/water-check-validation.py texas` or replace
`texas` with `uae` to regenerate the comparison in `check.md` from the
recorded results. This step does not rerun the three solvers.
