# Deploy the hosted application

Deploy one container with the built frontend and the Tellegen backend.
The shared Caddy edge proxy owns ports 80 and 443. For a custom host,
see [hosting an application](../src/deployment.md). For package publication,
see the [release guide](releases.md).

## Requirements

- Docker Engine with the Compose plugin
- `flock` (normally provided by util-linux)
- At least 4 GB of RAM, preferably 8 GB for the bundled cases
- external Docker network `edge`, owned by the Caddy edge stack
- staged demo data under the deploy path's `data/` directory
- For manual deployment, GHCR pull access on the host or a public
  `ghcr.io/eigenergy/tellegen` package. The workflow authenticates its own pulls

## Shared edge layout

On a host with an existing reverse proxy, Tellegen joins external Docker
network `edge` under container name `tellegen`. The proxy should route the
public hostname to `tellegen:8000`. The tellegen workflow does not mutate the
proxy config. It deploys the app container and ensures that container
joins `edge`.

The staged case data should live under the deploy path, for example:

```sh
$TELLEGEN_DEPLOY_PATH/data
```

For the full demo geometry, stage these files:

```text
ACTIVSg200/case_ACTIVSg200.m
ACTIVSg200/ACTIVSg200.aux
ACTIVSg500/case_ACTIVSg500.m
ACTIVSg500/ACTIVSg500.aux
ACTIVSg7000/Texas7k_20210804.m
ACTIVSg7000/Texas7k_lat_long.csv
CATS/CaliforniaTestSystem.m
CATS/CATS_buses.csv
CATS/CATS_lines.json
```

The server serves the staged subset. If no complete case pair is staged, the
container exits unless `TELLEGEN_ALLOW_FALLBACK=1` is set for a CI or local
smoke check. Production deploys should stage the intended public case set before
enabling the workflow.

`CATS/CATS_gens.csv` is also staged when available. It is source metadata for
generator locations. The current map does not draw a separate generator layer.

Treat every staged case as public. The browser fetches the full staged network
from `/api/cases/{id}/case` so it can build Studies and recalculate power flow
or OPF locally.

## Local build deploy

For a host that builds from source:

```sh
git clone <repo> /opt/tellegen
cd /opt/tellegen
scripts/stage-data.sh /path/to/datasets
docker compose -f docker-compose.yml -f deploy/docker-compose.edge.yml up -d --build
```

`docker-compose.yml` binds the service to `127.0.0.1:8000`. The edge overlay
also joins the app to Docker network `edge` under container name `tellegen`, so
the shared proxy can route to it. Set `TELLEGEN_ALLOW_FALLBACK=1` only for CI
or local smoke checks that intentionally use the two pglib cases with synthetic
coordinates.

## Image deploy

The production compose file consumes an image built by GitHub Actions:

```sh
TELLEGEN_IMAGE=ghcr.io/eigenergy/tellegen@sha256:<digest>
TELLEGEN_DATA_DIR=/opt/tellegen/data
docker compose -p tellegen --env-file .env \
  -f deploy/docker-compose.prod.yml \
  -f deploy/docker-compose.edge.yml up -d
```

The production compose file binds `127.0.0.1:8000`, mounts staged data read
only, runs with a read only root filesystem, drops Linux capabilities, blocks
new privileges, caps process count, and sets the memory limit. The edge overlay
adds the fixed container name and external `edge` network membership needed by
the Caddy route. The fixed Compose project name matters because the shared Caddy
edge stack is a separate project.

Use the host deploy script for normal deploys and rollbacks:

```sh
bash deploy/remote-deploy.sh \
  ghcr.io/eigenergy/tellegen@sha256:<digest> \
  "$TELLEGEN_DEPLOY_PATH/data"
```

The script validates Docker, Compose, the external `edge` network, that at
least one case directory exists below the canonical deploy root, and the
compose config. A host `flock` serializes workflow and operator invocations. The
script pulls the selected digest before recreating the container, then waits
for Docker health and `/api/health`. It does not use `--remove-orphans`. The
shared edge proxy is owned by a separate stack.

Before changing the container, the script records a pending snapshot containing
the digest, data path, and both Compose files. After the health checks pass,
promotion switches the last-known-good pointer to the complete snapshot in a single rename. Rollback therefore restores the prior
Compose configuration as well as its image, and a later invocation recovers an
unpromoted candidate left by runner cancellation or SSH loss. The first run
migrates a healthy existing deployment from Docker's Compose file labels.

## GitHub Actions deploy

`.github/workflows/deploy.yml` runs after a successful `CI` workflow for a push
to `main`, or by `workflow_dispatch` from `main`. Every job requires this repository setting.

```text
TELLEGEN_DEPLOY_ENABLED=true
```

Leave that variable unset until the host has staged data and an `edge` network.
Once enabled, the workflow builds and smoke-tests the
exact commit whose CI passed, then checks that it is still the latest successful
CI push for `main`. A superseded run stops before pushing its image. A newer
commit with failing or unfinished checks leaves the last successful commit
eligible. The current run pushes the already smoke-tested local image, resolves its immutable registry
digest, and repeats the latest-green check after any environment wait. It then
copies the deploy files into a unique per-run bundle, invokes the locked
host deploy with that bundle and digest, and checks
`${TELLEGEN_DEMO_URL}/api/health`. A manual run redeploys the latest green
commit. It checks latest-green state again immediately before promotion. A
candidate superseded during health checks is rolled back.

Demo deployments share a single workflow queue with cancellation disabled and
the maximum pending queue length. Before pushing an image or promoting it on
the host, the workflow checks which commit most recently passed CI. Per-run
bundles keep an interrupted remote process from observing files uploaded by its successor. The host lock serializes their
use. After a healthy deploy, bundles older than seven days are removed.

Restrict the `demo` environment to `main` and store the deployment secrets
there. Only the deploy job needs them.

- `TELLEGEN_DEPLOY_HOST`
- `TELLEGEN_DEPLOY_USER`
- `TELLEGEN_DEPLOY_SSH_KEY`
- `TELLEGEN_DEPLOY_PATH`, for example `/opt/tellegen`
- `TELLEGEN_DEMO_URL`, for example `https://tellegen.dev`
- `TELLEGEN_DEPLOY_KNOWN_HOSTS`, the verified output of `ssh-keyscan -H <host>`
  or an equivalent known hosts entry for the deploy host

The deployment job has read-only package access. It sends its temporary
`GITHUB_TOKEN` through SSH stdin for `docker login`, with a private temporary
Docker configuration used only by that deployment or rollback command.
The helper removes the configuration on success, failure, or a handled signal,
and the job token expires when the job finishes. Existing host credentials
remain untouched. No registry token needs to be stored as a repository secret
or kept on the host.

## Preflight

Read only checks for a configured host:

```sh
ssh "$DEPLOY_HOST" docker network inspect edge
ssh "$DEPLOY_HOST" find "$TELLEGEN_DEPLOY_PATH/data" -maxdepth 2 -type f
ssh "$DEPLOY_HOST" curl -fsS http://127.0.0.1:8000/api/health
```

After a deploy:

```sh
ssh "$DEPLOY_HOST" docker inspect tellegen --format '{{if index .NetworkSettings.Networks "edge"}}edge{{end}}'
curl -fsS "${TELLEGEN_DEMO_URL%/}/api/health"
```

Both health checks should report `status: "ok"`, an empty `unavailable` array
and a nonempty `cases` array. For the full public demo, that array should
contain `case200`, `case500`, `case7000`, and `cats`. It also lists
`texas7k-p1uhs0_1247` once that case's bundle and `distribution-cases.json` are
staged (see [Texas7k distribution demo](#texas7k-distribution-demo)). The deploy
workflow requires the four transmission cases and allows, but does not require,
the Texas7k case.

## Local full-data browser check

Build the web app and start a native server from the repository root with all four cases staged.
The suite checks the current production build. Start with a
[local development setup](../README.md#run-the-application-locally).
Build both optional solvers and the frontend.

```sh
npm run wasm:water
TELLEGEN_WATER_ASSET=1 npm run build:web
TELLEGEN_DATA="$PWD/data" TELLEGEN_FRONTEND_BUILD="$PWD/apps/web/build" \
  TELLEGEN_HOST=127.0.0.1 TELLEGEN_PORT=4216 cargo run --release -p tellegen-server
```

In a second terminal, wait until the health check reports `status: "ok"`, then run the suite
against the same server.

```sh
curl -fsS http://127.0.0.1:4216/api/health
TELLEGEN_FULL_DATA=1 TELLEGEN_PREVIEW_PORT=4216 \
  npm --workspace tellegen-frontend run test:browser -- full-data-release.spec.ts
```

The checks load every demo case, save and reopen Texas7k results, exercise browser sensitivity and
planning, verify that an ACTIVSg200 geographic attachment preserves the result, and follow CATS
transfer and thermal limit results into the equipment inspector.

## Reverse proxy

The workflow joins the app to `edge`. Manage the proxy separately. See
[reverse proxy and map configuration](../src/deployment.md#reverse-proxy)
for CSP, CARTO and streaming responses. The workflow passes the repository
variable `CARTO_BASEMAP_KEY` to the build as `PUBLIC_CARTO_BASEMAP_KEY`.

Agents reach the app's WebMCP tools through `document.modelContext`. Chrome and
Edge offer it on an origin with a WebMCP origin trial token, so visitors do not
need to enable a browser flag. Register the deployment's origin for the trial
and set the repository variable `WEBMCP_ORIGIN_TRIAL_TOKEN` to the token. The
deploy workflow passes it to the frontend build as
`PUBLIC_WEBMCP_ORIGIN_TRIAL_TOKEN`, and the prerendered pages carry it in an
`origin-trial` meta tag. A token is valid for one origin only, so a staging host
needs its own. To let other sites call the tools when they embed the app, set
`WEBMCP_EXPOSED_TO` to a comma-separated list of their origins, such as
`https://viewer.example`. The workflow passes it as
`PUBLIC_WEBMCP_EXPOSED_TO`, and the embedding page must also opt in. Both values
ship in the page, so keep them in repository variables, not secrets. Without
them the build adds no meta tag and the tools stay same-origin. A local build
reads both variables from the environment.

## Capacity

Staged cases are parsed at boot, and the base DC OPF solution is cached for
each case. The browser normally recalculates edited cases in WebAssembly. When the
DC OPF server fallback is enabled, the backend reruns the optimization on demand. Read endpoints serve
prebuilt case payloads.

## Public hardening

- Keep the Caddy security headers and rate limits on solve and sensitivity
  endpoints.
- Keep the backend rate limits enabled. Defaults are 5 solve requests and 25
  sensitivity requests per client per 10 seconds. Set
  `TELLEGEN_SOLVE_RATE_LIMIT_EVENTS=0` or
  `TELLEGEN_SENSITIVITY_RATE_LIMIT_EVENTS=0` only for local debugging.
- Keep the image running as the bundled unprivileged user and keep the compose
  read only filesystem, dropped capabilities, no new privileges, process cap,
  and memory cap.
- Keep staged data mounted read only.
- Stage only cases cleared for public distribution. The app serves the
  full network JSON for each staged case.
- Add request body limits before adding any tellegen backend upload endpoint.
- Current file drop parsing runs in the browser and does not reach the tellegen
  backend.

## Texas7k distribution demo

The intended public example is `texas7k-p1uhs0_1247`, the main energized island
of the six-feeder substation associated with Texas7k. It contains 22,076 modeled
buses and all 15,299 loads. Two original unsupplied line sections (five buses,
three lines) are removed. Retained electrical values and coordinates are
unchanged. The prepared source and notices are checked against recorded checksums in
`scripts/datasets/texas7k-main-island-source.json`.

Reproduce the PowerIO 0.11.7 conversion and extraction using
`validation/evidence/studies/texas7k-reconversion/README.md`, build the browser engine,
then prepare the hosting data:

```sh
npm run wasm
npm run build:engine
python3 scripts/datasets/stage-texas7k.py /path/to/prepared-main-island data --main-island
```

Alternatively set `TELLEGEN_TEXAS7K_MAIN_ISLAND=/path/to/prepared-main-island`
when invoking `scripts/stage-data.sh`. Staging verifies all prepared input
checksums, reduces duplicate representation, converts to portable PowerIO, and
compares original/reduced geometry and complete WASM PF results. Source labels
remain in a source information sidecar. The reduction removes no further equipment and
rounds no electrical values. It requires Python 3 and Node and does not download
data. The historical full-pilot path remains available through
`TELLEGEN_BMOPF_REPO` and is used only when no main-island path is supplied.

The script first writes the complete bundle under `data/distribution/`, then
replaces the manifest with a new copy that includes its entry. Other entries
keep their existing bundles. Each bundle contains license and
source notices, reduction source information, solver options, source revision/checksums,
and validation evidence. The case appears in the demo once the complete bundle
and `distribution-cases.json` are staged under the deployment data directory and
readable by the container user (uid 10001). Restart after staging.
The deployment health check requires the four transmission cases. Distribution
cases are optional, but if the manifest lists one, its bundle must be readable
for the check to pass. Stage the bundle before the manifest.
The operator stages the data separately from the image deployment. Retain the old manifest and bundle for data rollback.

See the [distribution manifest](../src/deployment.md#hosted-distribution-cases)
for metadata, solver defaults and validation.

The pilot uses constant-power loads without the bounded-voltage envelope,
frozen regulator taps and nominal loads. It exhibits voltage drops and overloads.
The catalogue associates the two cases without coupling their calculations
or mapping a specific transmission bus.

The case endpoint negotiates gzip, serving a copy compressed once when the
server loads the case. Estimate downloads from the served PowerIO payload. The current hosted module is
36.69 MB uncompressed and 1.26 MB gzipped. Its BMOPF companion is 13.69 MB and
1.10 MB respectively. See `validation/evidence/studies/texas7k-reconversion/SHIPPING.md`.
The main island remains a
large browser workload. Run the opt-in browser check against a server serving
both the production build and staged data:

```sh
TELLEGEN_DATA=data TELLEGEN_FRONTEND_BUILD=apps/web/build \
  TELLEGEN_PORT=4173 cargo run --release --locked -p tellegen-server
# In another terminal; Playwright reuses the running server on port 4173:
TELLEGEN_TEXAS7K=1 npm run test:browser -- texas7k-distribution.spec.ts --workers=1
```

The test checks API metadata, geography, power flow from the UI and WebMCP,
settings and results in reopened Studies, and a load edit. It writes timing,
transfer-size and screenshot artifacts. Routine browser CI uses small fixtures. Run this full-data check
before changing the recorded source, converter, solver or demo bundle.

The historical full-pilot desktop acceptance run loaded in 5.34 s and completed power flow in 1.78 s over
loopback. Combined Chromium RSS was about 1.65 GB after solving and 4.80 GB after
the export/reopen/rerun workflow (checkpoint samples, not exclusive allocation
or a continuous peak). Those timings were not rerun for the main-island bundle.
The six-feeder case is intended for desktop evaluation;
low-memory/mobile operation remains unqualified. See
`validation/evidence/studies/texas7k-reduction/BROWSER.md` for methodology and limits.
