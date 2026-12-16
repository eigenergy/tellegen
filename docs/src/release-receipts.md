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
A missing npm version with a matching or newer distribution tag requires
investigation before publishing. A prerelease must stay off `latest`.

A conflicting version, checksum, yanked file or unexpected artifact stops
preparation before the checker filters any uploads. For an identical partial
release, it removes the published Python and npm files from the upload directory
and keeps the remaining npm batches in dependency order. It leaves Cargo's
archive in place.

The checker writes two step outputs to `GITHUB_OUTPUT`. Gate publication on
`missing == 'true'`. Forward the complete `receipts` JSON from this run to a
read-only job as the `RECEIPTS` environment variable. The JSON binds the target
and manifest digest to every archive checksum, including files already present.
It also records the prepared filenames and, for npm, the tag and filtered plan
checksum. Use the trusted job output directly and check out the same source.

Run `python3 .github/scripts/release_receipts.py TARGET --verify` after publication
or an identical skip. This command changes no files. It compares crates.io and
PyPI SHA-256 checksums and npm SHA-512 integrity values, then confirms each npm
dist-tag points to its planned version. It checks the prepared directory too
when present. Add `--check-files` to require that directory.

Verification reads immediately and retries after 2, 5, 10, 20 and 30 seconds for
missing files, stale tags, rate limits, server errors or connection failures.
Each request has a 15-second timeout. A conflicting digest fails immediately.
After a timeout, inspect the release logs and rerun verification with the same
trusted receipts. Before retrying publication, prepare the complete archive set
again. A rebuilt archive with different bytes requires investigation.

Run `python3 .github/scripts/test-release-receipts.py` for an offline rehearsal
with synthetic archives and an in-memory registry.
