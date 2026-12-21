# Verify release archives and registry checksums

Run `python3 .github/scripts/release_receipts.py TARGET` on the reviewed source
after the build. The checker uses Python 3.11 or later and reads
`.github/release.json`. It makes read-only registry requests.

| Target | Input | Required archives |
| --- | --- | --- |
| `crate` | `target/package/` | The versioned Tellegen crate with matching Cargo metadata. Cargo may leave an identical staging copy in `tmp-crate/`. |
| `npm` | `$RUNNER_TEMP/publish-plan.json` and `$RUNNER_TEMP/packages/` | The reviewed Changesets plan, its packed plan and one tarball per target. The checker compares each embedded package name and version with the plan. |
| `pypi` | `$RUNNER_TEMP/dist/` | One source distribution and five CPython 3.11 ABI3 wheels for Linux x86-64 and ARM64, macOS x86-64 and ARM64, and Windows x64. Wheel tags and package metadata must match the filenames. |

The checker reads each compressed archive through the end of the file.
For npm it checks the packed dependencies against the reviewed package
manifests and verifies that each dependency appears in an earlier batch.
An existing npm version must already have the reviewed distribution tag.
A missing version with a matching or newer tag requires investigation.
A prerelease must stay off `latest`.

A conflicting version, checksum, yanked file or unexpected artifact stops
preparation before the checker filters any uploads. For an identical partial
release, it removes the published Python and npm files from the upload directory
and keeps the remaining npm batches in dependency order. It leaves Cargo's
archive in place.

Preparation writes two step outputs to `GITHUB_OUTPUT`. Gate publication on
`missing == 'true'`. Forward the complete `receipts` JSON from this run to
each check as the `RECEIPTS` environment variable. The JSON binds the target
and manifest digest to every archive checksum, including files already present.
It also records the prepared filenames and, for npm, the tag and filtered plan
checksum. Use the trusted job output directly and check out the same source.

Run `python3 .github/scripts/release_receipts.py TARGET --preflight` before
each upload attempt. For npm and PyPI, download the original prepared artifact
by ID first. Preflight checks the download, reads the registries again and
copies only the files still missing into a fresh `$RUNNER_TEMP/release-upload/`.
The PyPI job sets `RUNNER_TEMP` to the workspace for this step. A previously
published file disappearing stops the retry. For crates.io the publisher
checks the registry against the original receipt without staging a copy.
Upload only if preflight also reports `missing == 'true'`. The offline
`--check-prepared` check alone cannot authorize a retry.

After each npm upload, run
`python3 .github/scripts/release_receipts.py npm --verify --check-files --npm-file NAME`
with the prepared tarball filename. Wait for its checksum and dist-tag to agree
before publishing the next package.

Run `python3 .github/scripts/release_receipts.py TARGET --verify` after publication
or an identical skip. This command changes no files. It compares crates.io and
PyPI SHA-256 checksums and npm SHA-512 integrity values, then confirms each npm
dist-tag points to its planned version. It checks the prepared directory too
when present. Add `--check-files` to require that directory.

Verification reads immediately and retries after 2, 5, 10, 20 and 30 seconds for
missing files, stale tags, rate limits, server errors or connection failures.
npm can accept a tarball before it appears in registry reads. For npm, the
verifier makes up to eight more reads at 30-second intervals and stops when
the digest and tag agree. Each request has a 15-second timeout. A conflicting
digest fails immediately.

## Recover an interrupted release

After a timeout, check the service and release logs before rerunning the
failed job with the same trusted receipts. Allow time for registry updates
to become visible. A successful read cannot reserve an upload. If the original
artifact expired, compare any rebuild against every original digest. Stop on
different bytes, an unexpected tag, an unverified source or a yanked file.

If a workflow fix has landed on `main`, rerunning the old job still uses
the old workflow. To resume the latest crate release, dispatch the corrected
workflow on `main` with the full merge SHA of the reviewed version PR.

```sh
gh workflow run release-crate.yml --ref main -f resume_merge="$RELEASE_MERGE"
```

The planner checks that this merge introduced the current manifest, replays
the bot PR and runs the Rust checks on its original head. Publication checks
the registry before uploading and verifies the archive, tag and release
before starting the Python and solver jobs. This command leaves npm alone.

- If crates.io accepted the archive, never republish it to repair GitHub.
  Verify its digest, the reviewed release PR head and the manifest. An
  authorized maintainer can restore a missing tag at that exact head or a
  missing release from the reviewed changelog. Leave conflicting refs and
  drafts untouched for investigation. Rerun the verification before starting
  downstream jobs.

## Recover an interrupted version update

If the release app pushed `release-plz-main` and the open bot PR still has
an old title or description, rerun the version workflow on current `main`.
For an identical tree it repairs the PR text without pushing another commit.
A fully current proposal requires no app token.

If the branch exists without a PR, the writer stops. Check the original
workflow run and repository activity to verify that the configured app
pushed the exact tip. Commit email alone cannot establish ownership. Check
that no PR was deliberately closed, replay the sealed patch on its recorded
base and compare the entire tree, including the manifest. If any check
fails, stop and investigate.

For a verified orphan, have the configured release app open one PR from
that unchanged tip to `main`. Confirm the repository, bot author and head
SHA, then rerun the workflow on current `main` and review the refreshed
manifest and CI. Never replace an unrecognized branch or reopen a closed PR
to synchronize it.

Run `python3 .github/scripts/test-release-receipts.py` for an offline rehearsal
with synthetic archives and an in-memory registry.
