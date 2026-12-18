# Host an application

<a id="deployment"></a>

A static server is enough for the [browser example](browser-example.md).
Serve the complete build over HTTPS, including JavaScript workers and
WebAssembly files. Keep their URLs intact and serve `.wasm` files as
`application/wasm`. A missing worker or a fallback HTML document at a
WebAssembly URL prevents the calculation.

- To open local files, use [the viewer](framework-quickstart.md) or the
  [engine](engine-api.md) directly. Both run in the browser.
- To offer a shared catalogue, run the [HTTP server](engine-api.md#http-api).
  The browser retrieves the network from `/api/cases/{id}/case`.
  **Treat every hosted case as public.**
- For AC OPF or water calculations, serve
  [separate solver downloads](#separate-ac-opf-and-water-downloads).
  The native server has its own [compute settings](#server-compute).

## Hosted distribution cases

Stage portable PowerIO multiconductor modules and add `distribution-cases.json` at the root of `TELLEGEN_DATA` (normally `data/`).

```json
[
  {
    "id": "my-feeder",
    "name": "My distribution feeder",
    "file": "feeders/my-feeder.pio.json"
  }
]
```

Each `file` is relative to the data directory and must stay inside it, including
when resolving symlinks. IDs must be unique, use ASCII letters, digits, `-` or
`_`, and cannot reuse a built-in demo ID or the browser's `local-`/`dist-`
prefixes. Names must be nonempty. The manifest is optional. Omitting it retains
the existing demo catalogue.

Files must be PowerIO `pio-ir` modules containing a multiconductor network,
AC PF/OPF instance, or AC PF/OPF solution. Geometry and diagnostics are retained.
For a feeder already solved in the browser, export its distribution Study and
extract its portable input module.

```sh
mkdir -p data/feeders
jq -r '.input_module' tellegen-study.json > data/feeders/my-feeder.pio.json
```

Import OpenDSS, BMOPF or PMD files into PowerIO first. Stage only the
`input_module` from a distribution study export.

The optional manifest `metadata` object supports `description`, an absolute
HTTPS `source_url`, a built-in transmission `related_case_id`, and `pf_options`.
`pf_options` accepts any of the ten multiconductor power-flow options listed in
[Settings](settings.md), checked by the same Rust resolver as every other
caller. Unknown `metadata` fields fail manifest parsing. An unknown or invalid
`pf_options` entry makes the case unavailable. Missing values retain engine
defaults. Explicit power-flow options override case defaults. A successful calculation
records the effective options for later runs and for saving and reopening studies. Hosted
distribution cases appear in WebMCP with the same solver defaults as the UI.

After changing the manifest, restart the server and reload the browser.
The normal Docker data mount also serves these files.

The catalogue reports `model: "multiconductor"`. Selecting a feeder fetches
`/api/cases/{id}/case` and opens the existing distribution viewer. Coordinates
select the map or diagram view. Supported cases can run AC power flow in browser
WebAssembly. Unsupported electrical models remain viewable with an explanation.
They also appear in WebMCP `list_cases`/`select_case`. Closing a hosted feeder
hides it in that browser. **Restore defaults** brings it back.

Distribution cases do not have server DC OPF solutions, snapshots, or sensitivity
endpoints. Their health check validates module loading. It does not test power-flow convergence.
Missing or invalid files remain listed as unavailable and make
`/api/health` return 503. If no case can load, startup fails. A malformed manifest
or duplicate ID fails startup. All hosted modules are downloadable by clients.

A distribution-only catalogue needs neither the four balanced cases nor
`TELLEGEN_ALLOW_FALLBACK`. When staging balanced cases alongside it,
make sure all configured examples load.

<a id="release-architecture-separate-ac-opf-download"></a>

<a id="separate-ac-opf-download"></a>

## Separate AC OPF and water downloads


Download the reactors you need from a
[stable release](https://github.com/eigenergy/tellegen/releases).
The npm packages omit both binaries. Pin the release URL and keep each
solver with its source manifest, license and notice.

- **AC OPF** ships as `tellegen_acopf_wasi.wasm`. Verify
  `ACOPF-SHA256SUMS.txt` and retain `POUNCE-SOURCE.json`,
  `POUNCE-EPL-2.0.txt` and `POUNCE-NOTICE.txt`.
- **Water** ships as `tellegen_water_wasi.wasm`. Verify
  `WATER-SHA256SUMS.txt` and retain `POUNCE-WATER-SOURCE.json`,
  `POUNCE-WATER-EPL-2.0.txt` and `POUNCE-WATER-NOTICE.txt`.

The manifests record the engine version, source revision, archive URL and
POUNCE checksums. Review the
[POUNCE distribution requirements](third-party-notices.md#optional-pounce-backend)
before redistributing the files.

## Server compute

The website build includes the experimental nonlinear AC OPF solver at
`/experimental-acopf/tellegen_acopf_wasi.wasm`, with its EPL-2.0 license,
notice, and checksummed source manifest alongside it. The Docker build compiles
this separate WASI reactor and copies it into the frontend. It does not enable
AC OPF in the native server. A server built with `--features acopf` streams
AC OPF progress on the solve endpoint (see
[the HTTP API](engine-api.md#http-api-acopf-stream)). Pass `--build-arg TELLEGEN_SOURCE_REVISION=$(git rev-parse HEAD)`
when manually building an image to record the source commit. CI and deployment
workflows supply it automatically.

DC OPF is the default. Selecting AC OPF or opening an instance that requires
it loads the separate solver. If loading fails, the last accepted result
remains visible. The browser reuses a dedicated worker between runs and can
terminate it to cancel a run. The worker supports nodal prices,
sensitivities, independent scenarios with multiple edits, and load-service
diagnosis. Applying a scenario returns its solved result and the edited
PowerIO input that produced it.

The same optional download contains the experimental
[distribution dispatch solver](distribution-opf.md). Hosts can probe for
`tellegen_mc_opf_solve_v1` before offering distribution OPF. Older downloads
continue to work for balanced cases.

Local website builds require `npm run wasm:acopf` before `npm run build:web`
or the Vite development server. `PUBLIC_TELLEGEN_ACOPF_WASM_URL` can override
the bundled solver URL. An unset or empty value uses the bundled asset.
The production image also serves the
[water worker](water-networks.md#serve-the-water-worker) under
`/experimental-water/`. Keep the
[license, notices and source manifest](#release-architecture-separate-ac-opf-download)
with each solver.

The compute endpoints (`/api/cases/{id}/solve` over SSE and the
`/api/cases/{id}/sensitivity/...` routes) ship disabled and answer 403
`server compute is disabled`. Set `TELLEGEN_SERVER_COMPUTE=1` to enable them as
the fallback for browsers that cannot run the WebAssembly engine. The rate
limits and solver concurrency caps then apply. `/api/compute` reports whether server calculations are enabled
(`{"enabled": bool}`). The frontend uses that value to explain availability
and skip requests the server would refuse. The data endpoints, including the cached base
`/solution`, are always served.

## Offline workspace

Serve the complete static build over HTTPS, including `/service-worker.js`
and `/_app/immutable/`. Allow the browser to revalidate the worker and HTML
on each visit. The worker verifies the public files against hashes from the
same build. Missing files, a substituted HTML fallback or changed script
bytes prevent installation. The existing version keeps working until a full
update installs and its tabs close. Run `npm run smoke:web` to check the
build before deployment. The development server skips registration.

## Reverse proxy

`deploy/Caddyfile` provides a sample route for the hosted application.

The sample route sets HSTS, CSP, permissions policy, referrer policy, frame
ancestor denial, and content type sniffing protection. The build and proxy
allow `https://*.cartocdn.com` in `connect-src` and `img-src` for CARTO
styles, tiles, fonts and sprites. If you supply a custom style, allow its
hosts in both `apps/web/vite.config.ts` and the proxy policy.

Geographic views use CARTO by default, including files and saved studies.
To disable tile requests for the entire site, build
with `PUBLIC_TELLEGEN_EXTERNAL_MAPS=off` or pass
`--build-arg PUBLIC_TELLEGEN_EXTERNAL_MAPS=off` to Docker.

A local build reads `PUBLIC_CARTO_BASEMAP_KEY` from its environment. Restrict the [CARTO key](https://carto.com/basemaps/apikey)
to your deployment hosts because the browser sends it with requests.
Without a key the app requests the same CARTO style without a key parameter.

A Caddy image with `github.com/mholt/caddy-ratelimit` is needed for the sample
rate limits. Stock Caddy does not include that module. The tellegen backend also
enforces solve and sensitivity rate limits with the same defaults, so the
container has a guard even when the proxy module is absent. Keep solve endpoints
compatible with SSE. Disable buffering and avoid short write
timeouts on `/api/cases/*/solve`.

<a id="local-build-deploy"></a>
<a id="image-deploy"></a>
<a id="github-actions-deploy"></a>
<a id="preflight"></a>
<a id="local-full-data-browser-check"></a>
<a id="requirements"></a>
<a id="shared-edge-layout"></a>
<a id="capacity"></a>
<a id="public-hardening"></a>
<a id="texas7k-distribution-demo"></a>
<a id="release-architecture"></a>
<a id="release-architecture-release-architecture"></a>
<a id="release-architecture-javascript-workspace"></a>
<a id="release-architecture-versioning"></a>
<a id="release-architecture-saved-cases"></a>
<a id="release-architecture-releasing"></a>
<a id="release-architecture-enabling-the-pipeline"></a>
<a id="release-architecture-packages"></a>
<a id="release-architecture-crate"></a>
<a id="release-architecture-inspecting-an-artifact"></a>
<a id="release-architecture-changelogs"></a>
<a id="release-architecture-ci-gates"></a>
<a id="ci-gates"></a>
<a id="javascript-workspace"></a>
<a id="versioning"></a>
<a id="saved-cases"></a>
<a id="releasing"></a>
<a id="enabling-the-pipeline"></a>
<a id="packages"></a>
<a id="crate"></a>
<a id="inspecting-an-artifact"></a>
<a id="changelogs"></a>
<a id="continuous-integration-checks"></a>
<a id="weekly-dependency-updates"></a>

## Maintain the public site

See [deploying the hosted application](https://github.com/eigenergy/tellegen/blob/main/docs/maintainers/deployment.md)
for staging, proxy setup and deployment checks. Package maintainers can
find the release process and CI checks in the
[release guide](https://github.com/eigenergy/tellegen/blob/main/docs/maintainers/releases.md).
