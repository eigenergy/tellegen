# Changesets

This folder holds release notes for `@tellegen/engine`, `@tellegen/svelte`,
`@tellegen/webmcp` and `@tellegen/analytics`. The
[version workflow](../docs/src/deployment.md#releasing) combines pending
[Changesets](https://github.com/changesets/changesets) with any Rust and
Python version changes in one pull request.

## When you need one

A pull request that changes `packages/engine`, `packages/svelte`,
`packages/webmcp` or `packages/analytics` needs a changeset, or the change
ships in no package release. A pull request that changes only `apps/web`,
`examples/` or the crates does not need one.

Run `npm run changeset` and commit the file it writes.

## Which bump

Use `patch` for fixes and additions that keep existing code working. Discuss
breaking changes with a maintainer first. For an approved change to a stable
`0.x` package, declare `minor` for that package, describe the migration and
use the `release:minor` pull request label.

## Running the version step by hand

Run `npm run version:packages` in a clean checkout with a short-lived
`GITHUB_TOKEN` limited to read access for pull requests in this repository.
The changelog generator uses it to look up each changeset's pull request.
The command updates local files. Leave the version commit to the workflow.
