# Documentation and local development

Read [the book](https://eigenergy.github.io/tellegen/) to run a study or
build with the packages. Edit [the table of contents](src/SUMMARY.md)
and Markdown chapters in `docs/src/`. Keep dataset methods with the
[dataset scripts](../scripts/datasets/README.md).

## Run the application locally

Install the Rust toolchain in `rust-toolchain.toml` with rustup, Node.js
24, `just`, `wasm-pack` and Python 3.11 or newer. The browser builds need
the `wasm32-unknown-unknown` and `wasm32-wasip1` Rust targets. From the
repository root run

```sh
rustup target add wasm32-unknown-unknown wasm32-wasip1
just dev-setup
just dev
```

`dev-setup` installs JavaScript dependencies and builds the browser engine,
AC OPF module and packages. Run it again after changes to those inputs.
For water calculations, also [build the water worker](src/water-networks.md#serve-the-water-worker).
The web app uses the Svelte package output. After changing a shared
component, run `npm run build:svelte` before checking the app.

`just dev` starts a case server on port 8000 and the app at
<http://localhost:5173>. Ctrl-C stops both. Without staged data the server
uses small example cases. For larger cases, obtain the
[source distributions](src/local-case-files.md#data-sources) separately
and run `scripts/stage-data.sh ~/Datasets`.

## Check the book

Install mdBook 0.5.3 and run the same build and link checks as the site.

```sh
scripts/build-docs.sh
```

Open `docs/book/index.html` to inspect the result. Check tables and
equations on a narrow screen as well as a desktop. If you move a page,
keep a redirect in `book.toml` and check links from the README and
package guides. Keep old fragment links working where possible.

The Rust examples use the libraries built by the documentation workflow.
Run the following from the repository root with the pinned toolchain.

```sh
cargo build -p tellegen -p tellegen-synth \
  --features tellegen/acopf,tellegen/mc-opf,tellegen/contingency,tellegen-synth/distribution-pf
mdbook test -L target/debug/deps
```

## Repository layout

| Path | Contents |
| --- | --- |
| `crates/` | Rust engine, adapters and numerical benchmarks |
| `packages/` | Browser engine, Svelte components, agent tools and analytics |
| `apps/web/` | Hosted application |
| `examples/` | Small applications using the packages |
| `scripts/` | Build, release and data preparation commands |
| `validation/` | Numerical comparisons, measurements and inputs |
| `.changeset/` | Pending release notes for JavaScript packages |
| `deploy/` | Server deployment files |
| `docs/` | The book, its assets and contributor guides |

## Contribute and maintain

Follow the [contribution guide](../CONTRIBUTING.md) and run `just ci`
before opening a PR. Maintainers can [deploy the application](maintainers/deployment.md),
[publish packages](maintainers/releases.md) or
[verify archives and recover a release](maintainers/release-receipts.md).
