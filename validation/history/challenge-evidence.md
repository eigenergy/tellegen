# Challenge Evidence

The checked in harness under `validation/evidence/capacity-plan` produces the large case records.
CATS and Texas7k each have one complete invocation spec. The runner parses the
named MATPOWER source through the PowerIO revision in `Cargo.lock`, invokes
`tellegen plan`, checks the recorded number of DC OPF runs, and writes one
machine-readable result.

Each result records:

- the SHA256 digests of the MATPOWER source, invocation spec, and lockfile;
- the exact Tellegen commit and tree and the reviewed PowerIO commit;
- the complete `CapacityPlanSpec` request;
- for success, the exact baseline and proposed summaries, every accepted and
  rejected trial, plus the kind, termination, objective, and canonical JSON
  digest of the final PowerIO IR (`pio-ir`) solution on the amended instance.

A spec can name one enumerated preparation failure. A matching clean run
records a typed error, its preparation stage, and zero completed DC OPF runs.
Any other failure exits nonzero and writes nothing.

Run from a clean repository checkout:

```sh
node validation/evidence/capacity-plan/run.mjs validation/evidence/capacity-plan/specs/cats.json validation/evidence/capacity-plan/results/cats.json
node validation/evidence/capacity-plan/run.mjs validation/evidence/capacity-plan/specs/texas7k.json validation/evidence/capacity-plan/results/texas7k.json
```

The runner refuses tracked or untracked changes other than earlier generated
JSON files in `results/`, and it refuses to replace an existing result.
`--allow-dirty` is only a harness smoke test; its output always says
`reproducible: false` and is not submission evidence. A clean run can write
only the named result path for its case.

During review, the lockfile resolves every PowerIO component from one Git commit.
After release to crates.io, it records the common version and each registry checksum.
`validation/evidence/capacity-plan/powerio-releases.json` then supplies the checked release tag to
commit mapping. Both paths retain `powerio_revision` in the result.

Report a numerical result for a case only when its result file comes from a clean run
and validates against `validation/evidence/capacity-plan/result.schema.json`.

## Native browser record

`validation/evidence/capacity-plan/native/in-app-browser.json` records the native WebMCP calls,
transaction checks, browser session change, and artifact hashes. Its screenshots
show the pending and applied proposal states. `video-run.json` records the calls
shown in the native browser video, ending with a second proposal expired by a
committed edit. The manifests name the exact Tellegen tree and PowerIO commit.
