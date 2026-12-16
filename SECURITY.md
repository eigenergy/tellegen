# Security

## Reporting a vulnerability

Report vulnerabilities privately through GitHub's
[private vulnerability reporting](https://github.com/eigenergy/tellegen/security/advisories/new)
for this repository. Do not open a public issue for a security problem.

You should hear back within a week. Reports are handled by the maintainers,
and a fix is released through the normal crate and package pipeline with a
GitHub security advisory once it is available.

## Supported versions

Security fixes apply to the latest version of each crate, package, and hosted app listed below.

| Component | Distribution |
| --- | --- |
| `tellegen` crate | crates.io |
| `@tellegen/engine`, `@tellegen/svelte`, `@tellegen/webmcp`, `@tellegen/analytics` | npm |
| the hosted demo | tellegen.dev, deployed from `main` |

## Scope

The browser packages parse untrusted case files on the user's device and never
upload them; a parser or solver crash from a malicious case file is in scope.
The HTTP server serves static files and case data. Operators can enable
on-demand calculations through its [HTTP API](docs/src/engine-api.md#http-api). See the [deployment](docs/src/deployment.md)
and [privacy](docs/src/privacy.md) guides for how it handles requests.
