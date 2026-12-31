# @tellegen/svelte

Svelte components for maps, case panels, file imports, and power flow and OPF in the browser.

```sh
npm install @tellegen/svelte maplibre-gl @deck.gl/core @deck.gl/layers @deck.gl/maplibre
```

`maplibre-gl` and the three `@deck.gl` packages are peer dependencies: the map
shares their instances with the host through `extraLayers` and `onMapReady`, so
the app installs them and resolves one copy of each.

Import the component and stylesheet in your app:

```svelte
<script lang="ts">
	import { TellegenViewer } from '@tellegen/svelte';
	import '@tellegen/svelte/styles.css';
</script>

<TellegenViewer />
```

Local file handling is the default. The equivalent explicit configuration is:

```svelte
<script lang="ts">
	import { TellegenViewer } from '@tellegen/svelte';
	import '@tellegen/svelte/styles.css';
</script>

<TellegenViewer loadDefaultCases={false} showFooter={false} />
```

The default viewer opens local case files and runs supported calculations in
browser WebAssembly. A host can configure a backend with `apiBase` and opt into
bundled cases with `loadDefaultCases={true}`.

The viewer accepts at most 32 files in one ingestion batch. Each file must be
at most 128 MiB, and the aggregate batch must also be at most 128 MiB. Files
remain in the browser on this path.

The transmission diagram defaults to **Operating limits**: solved per-unit voltage and
branch utilization for AC, or loading alone for DC. Voltage uses a fixed 0.90–1.10 pu scale
with source bounds and separate lower/upper violation markers. Station summaries retain
extrema and worst-bus identity. Local utilization gauges have a 100% tick and support click,
tap and keyboard selection. **Line ratings** (DC) and **Line and voltage limits** (AC)
include a persistent warning threshold (default 90%). Warnings and at-rating operation
are amber. Overloads are red.

Unknown and synthesized ratings are faded. Solver status, freshness, diagnosed de-energized
buses and the SOCWR relaxation are explicit. Display tolerances (`1e-5` pu voltage and `1e-5`
fractional utilization) do not change solver feasibility. These are base-case operating
indications; utilization alone does not establish economic binding or contingency security.
**Voltage levels** and **Map display** remain separate choices. PNG export includes the
operating gauges and result context.

`TellegenViewer` accepts:

- `apiBase`, default `null`
- `acOpfWasmUrl`, default `null` (optional experimental AC OPF asset)
- `loadDefaultCases`, default `false`
- `docsHref`
- `orgHref`
- `orgLabel`
- `showFooter`, default `false`
- `menuLinks`, optional `{ label, href }` entries for the header's Help menu
- `distributionResultsPanel`, optional host panel ID; otherwise results open in Network
- `dynamicsExample`, default `false`; enables the bundled example command
- `theme`, `light` or `dark` (otherwise follows the host or operating system)
- `cartoApiKey`, the basemap key (see [Basemap](#basemap))
- `externalMaps={false}` disables remote maps, including public examples

`theme`, `cartoApiKey` and `externalMaps` follow their props. The viewer reads
the other props once when it mounts. Remount it to change them.

Use `TellegenProvider` and `TellegenShell` when state should survive route changes:

```svelte
<script lang="ts">
	import { TellegenProvider, TellegenShell } from '@tellegen/svelte';
	import '@tellegen/svelte/styles.css';
</script>

<TellegenProvider>
	<TellegenShell />
</TellegenProvider>
```

The provider owns the controller and its cases. Unmounting it disposes the
controller, which frees every case's browser Study and multiconductor session
in the engine worker, so a provider that should keep its cases across pages
belongs in a layout that stays mounted.

## Experimental AC OPF

A development host can pass `acOpfWasmUrl="/experimental-acopf/tellegen_acopf_wasi.wasm"`
to `TellegenViewer` or `TellegenProvider`. The asset must be built and served
separately. The worker checks the asset when a calculation first needs it.
See the [AC OPF asset and release instructions](https://eigenergy.github.io/tellegen/deployment.html#release-architecture-separate-ac-opf-download).

Balanced networks support demand and branch-rating edits through the AC OPF
worker. The selected bus or branch can request local result derivatives when
the solved system supports them; degenerate systems report that derivatives are
unavailable. Superseded requests are cancelled. Imported canonical AC OPF
instances retain their objective and constraints, and refuse unsupported edits.
Geographic sidecars and layout downloads remain available.
Without the optional worker, imported AC OPF instances open for inspection only.

## Iteration history

To show live progress in a custom solve panel, pass the case's
`acOpfProgress` as `progress` and `acOpfTrace` as `trace`. Both Svelte entry
points export the chart and inspector. Outside the `.tellegen` theme
the chart inherits the host text color.

```svelte
<script lang="ts">
	import { IterationChart, IterationInspector, type IterationSample, type IterationTrace } from '@tellegen/svelte/components';
	import '@tellegen/svelte/styles.css';

	let { progress, trace }: {
		trace: IterationTrace | null;
		progress: { samples: readonly IterationSample[]; constraintTolerance: number } | null;
	} = $props();
</script>

{#if progress}
	<IterationChart iterations={progress.samples} constraintTolerance={progress.constraintTolerance} />
{:else if trace}
	<IterationInspector {trace} label="AC OPF" />
{/if}
```

Each foreground AC OPF run saves the reports it received, including retries
and restoration. A failed or cancelled run can have zero reports. The next
calculation replaces this in-memory record. Download the JSON or retain a
reference before rerunning. The trace grows linearly with iteration count.
The inspector and live plot each draw at most 96 reports. Missing or
nonfinite readings appear as gaps and export as null for nonfinite numbers.

For a host that receives balanced or multiconductor OPF events directly,
call `iterationSample(event)` when `event.event === 'iteration'`. For example,
`study.samples.map(iterationSample)` adapts a multiconductor OPF history.

For another formulation, keep a full array with `history.push(sample)`. For a separate live window, call
`samples = appendIteration(samples, { iter, inf_pr, phase })` on each report.
The helper returns a new array with the latest 96 reports by default. Its
third argument sets the capacity. A change in the optional phase name breaks
the line and labels the new phase. Repeated or decreasing iteration numbers
switch the axis to report order. Use `metric="inf_du"` for dual residuals and
supply a floor appropriate to that metric. Without a tolerance the plot
uses a floor of 1e-9. Negative or nonfinite residuals leave gaps.

AC OPF samples also carry `objective`, `barrier` and `elapsed_s`. Values during
restoration describe the restoration problem. The controller clears live
samples when the attempt ends. To plot an accepted iteration array, pass it
directly as `iterations` without a tolerance.

## Embedded calculation controls

`CalculationSettings` from `@tellegen/svelte/components` renders the same controls
as the shell's Settings panel, without creating a panel or adding display preferences.
Mount it inside `TellegenProvider`; pass `currentCase` to bind it to a host's case,
or omit the prop to follow the active case. Pass `null` to show the empty state.

```svelte
<CalculationSettings currentCase={localCase} />
```

Option names, defaults, limits, and validation come from the engine's settings
contract. Changing a valid setting starts the calculation. Map colors,
subsequent edits, and exports use the last successful result. If the calculation
fails or is cancelled, that result stays available.

A supplied `acOpfWasmUrl` enables on-demand AC OPF loading on its first run.
Custom controls can await `controller.loadAcOpf()` and inspect `acOpfLoading` and
`acOpfAvailable`; concurrent callers share the same cancellable worker probe.

## Panel layout

`TellegenShell` shows network commands in the menu bar and places the
selection inspector beside the bus or circuit on the map. A phone uses
Menu and the Network sheet. Set `networkPanel.followSelection` to
`false` to leave selection presentation to the host. Pass
`caseFiles={false}` to `TellegenViewer` or `TellegenProvider` to omit
the built-in file controls and file drop. This leaves the controller API
available to your application.

Both `@tellegen/svelte` and `@tellegen/svelte/components` export
`MenuBar`, its `MenuSpec` and `MenuEntry` types, and `SelectionInspector`.

Enable `flowDirections` on `TellegenMap` or `TellegenShell` to animate active
power arrows on Mercator maps. Pause them beside **MW** in the scales.
Reduced motion keeps them still. Fill width measures loading against the
rating at the monitored terminal. The collapsible scales sit at the upper
right of the available map or in Network when space is tight.
In a custom shell, `MapKey` shows
the shared scales. Use `BusColorLegend` for just the bus readings. While a
contingency is selected, pass the study's own readings and rating sets to
`contingencyMarks`. Clear `app.networkMarks` when inspection ends.

The shell docks Network on the left and Solver on the right. The hosted app
adds Compare scenarios, Saved studies and Agent to the left dock.
The most recently opened panel gets more room in its dock; click another
heading to expand it. Drag a panel heading to detach it; use the corner handle to resize it.
Panel options dock it on either side, and **View → Reset panel layout** restores the default
positions. Focus a heading or resize handle and use arrow keys for keyboard
control; hold Shift for larger steps. Narrow windows show one active drawer.
Panel positions are stored in the browser, independently of case and Study data.

## Command palette

Press **Cmd+K** (Ctrl+K on Windows and Linux), or the **Commands** button in
the header, to open the command palette. Type to filter; each word you type
must start a word of the command or its keywords. Use the arrow keys to move
and Enter to run. The shell lists its commands in three groups:

- **Actions**: run the calculation for the displayed case, fit the network to
  the view, switch between the light and dark themes, hide or show panels,
  and reset the panel layout.
- **Cases**: open a case file, or switch to any case in the header.
- **Panels**: open or close each panel, including panels a host registers, such
  as the web app's Agent panel.

**Hide panels** hides the panel toolbar, open panels, footer and zoom
buttons. Press Escape or choose **Show panels** in the header to restore
the previous view. The browser remembers this preference across reloads.

Components under `TellegenProvider` can add commands. `register` adds one
command; `registerSource` adds a function the palette calls each time it
filters, for lists that follow live state:

```ts
import { onDestroy } from 'svelte';
import { getCommandRegistry } from '@tellegen/svelte';

const commands = getCommandRegistry();
onDestroy(
	commands.register({
		id: 'export-report',
		title: 'Export report',
		hint: 'Download the current results as a PDF',
		keywords: ['pdf', 'save'],
		run: () => exportReport()
	})
);
onDestroy(
	commands.registerSource(() =>
		scenarios.map((s) => ({
			id: `scenario:${s.id}`,
			title: `Load scenario ${s.name}`,
			group: 'Cases',
			run: () => load(s)
		}))
	)
);
```

Both return an unregister function. Registering the same `id` again replaces
the earlier command, and `title` and `hint` may be functions when the label
depends on state.

Custom panels can join the same layout inside `TellegenProvider`:

```svelte
<TellegenProvider>
	<TellegenShell />
	<PanelFrame id="notes" title="Notes" side="right" order={30}>
		<p>Case notes</p>
	</PanelFrame>
</TellegenProvider>
```

Import `PanelFrame` from `@tellegen/svelte`. Its optional `open` prop is bindable;
`width` sets its preferred width, and the `headerActions` snippet adds compact
controls beside its title. For a wide workspace, pass an optional
`activeWidth` in pixels. It can expand the frontmost left panel while
leaving room for the map. Other tabs, floating panels and phone sheets
keep their usual sizing. Set `picking` to `bus`, `branch` or `both` on
an active equipment picker so a matching selection keeps that panel
visible in the Network dock.

### Custom shells

`TellegenShell` is one arrangement of exported parts. A host can mount its own
inside `TellegenProvider`:

```svelte
<!-- +layout.svelte -->
<script lang="ts">
	import { TellegenProvider } from '@tellegen/svelte';
	import '@tellegen/svelte/styles.css';
	import MyShell from './MyShell.svelte';
</script>

<TellegenProvider loadDefaultCases={false} apiBase={null} theme="dark">
	<MyShell />
</TellegenProvider>
```

```svelte
<!-- MyShell.svelte: reads the controller from context, so it must be a child -->
<script lang="ts">
	import { PanelFrame, getController } from '@tellegen/svelte';
	import { TellegenMap } from '@tellegen/svelte/map';
	import { NotificationCenter, PanelHost, ShellEnvironment } from '@tellegen/svelte/components';

	const ctrl = getController();
</script>

<ShellEnvironment />
<TellegenMap
	theme="dark"
	projection="globe"
	onbusclick={ctrl.selectBus}
	onlocalbusclick={ctrl.selectLocalBus}
	onmultibusclick={ctrl.selectMultiBus}
	onplacecase={ctrl.placeCase}
	onmapclick={ctrl.clearSelection}
/>
<PanelHost showToolbar={false} />
<NotificationCenter />
<PanelFrame id="region" title="Region" side="left">...</PanelFrame>
```

The components show data, labels and controls, not host copy. A host that
wants a note under a local case's stats passes `ControlPanel` a `caseNote`
snippet, which receives the case; `DropZone` renders its children under the
drop prompt:

```svelte
<ControlPanel>
	{#snippet caseNote(lc)}
		<p>{lc.label} is a synthetic grid.</p>
	{/snippet}
</ControlPanel>
```

`ShellEnvironment` is renderless and keeps the compact-layout, pointer and
viewport state in step, as the default shell does. `PanelHost` reads
`--tellegen-dock-left`, `--tellegen-dock-right` and `--tellegen-dock-bottom`
from an ancestor for its dock insets (defaults 20px, 20px and 100px), so a
shell with its own rail or status bar moves the docks without restyling them.

When a panel closes, focus moves to its toolbar button. Without the toolbar,
focus goes back to the control that had focus when the panel opened. If there
is none, it goes to the panel's dock, a region named "Left panels" or "Right
panels". On narrow screens that region is the drawer, named "Panels".

A shell that shows `app.error` itself can also read `app.errorDetail`. When
it is set, `app.error` is a message written for people, and the detail holds
the technical text behind it. `NotificationCenter` shows that text in a
collapsed disclosure.

### Log

`app.log` keeps every error and engine finding of the session as structured
entries: severity (error, warning or note), the step (`Open`, `Coordinates`,
`Solve`, `Export`), who reported it (`PowerIO` or `tellegen`), the code, the
message, the file or case it belongs to, the element and buses it names, and
PowerIO's suggested action and details. The controller records what PowerIO
reported while reading a case or a geographic layer, what the power flow or OPF reported
(islands, HVDC transfers), what each export's writer reported, and every
`app.error`. A finding reported again counts up in place.

The toast shows the same entries: `log.notify(entry)` records one and shows
it, `log.record(entry)` records it only. An entry's `title` is the few words
the toast and the Log show; its `retry` puts a Retry button beside it. To
report a caught error, call `app.reportError(error, { title, stage, retry })`:
without a `title`, an error's `code` picks one, and an error without a code
reads "Something went wrong".

`DiagnosticLogView` (from `@tellegen/svelte/components`) shows the log grouped
by step and file, with severity filters, Copy, Download (`tellegen.log` JSON)
and Clear; pass `onbus` to make the named buses selectable. The default shell
shows it in a "Log" panel (`LogPanel`). A host can add its own findings:

```ts
getAppState().log.record({
	severity: 'warning',
	stage: 'Fetch',
	source: 'Overpass',
	message: 'overpass-api.de answered 504; trying the next mirror'
});
```

## Basemap

Geographic views, including files and saved studies, use CARTO Positron in
the light theme and Dark Matter in the dark theme. The browser sends CARTO
the area in view and its IP address. **Map tiles** beside the zoom controls
turns the background off or on. The browser remembers the choice.

Set `externalMaps={false}` on `TellegenProvider` or `TellegenViewer` to
disable external maps. `getMapPrivacy().allowed` reflects whether the
current view can request tiles. Hosts are responsible for any requests
from layers they add. The `publicExample` option on `openBalancedModule`
identifies a trusted example independently of map visibility.

`TellegenMap` shows credits for the active style. Restrict your
[CARTO key](https://carto.com/basemaps/apikey) to the hosts that serve your
app because it is visible to the browser. If you omit the key, the viewer
uses the same style without a key parameter. It never switches providers
unless the host supplies a fallback. With the default CARTO style and
no fallback or offline style, the map retries the same URL once after
a temporary network failure or a stall lasting `basemapTimeoutMs`.

`TellegenMap` (also exported from `@tellegen/svelte/map`) accepts these props
besides its click callbacks:

- `mapStyle` accepts a style URL or inline `StyleSpecification`.
- `fallbackMapStyle` supplies an optional style to try when the primary fails.
- `basemap` supplies a complete spec and takes precedence over individual style props.
- `cartoApiKey`: the CARTO key. It is trimmed, and an empty, blank or
  absent key means none.
- `theme`: `'light'` (default) or `'dark'`. Picks the default styles and the
  overlay palette (`MAP_PALETTE`).
- `projection`: `'mercator'` (default) or `'globe'`. Re-applied after every
  style load, so a basemap switch keeps it.
- `initialCamera`: `{ center, zoom, bearing, pitch }`, read once per mount.
- `hideBasemapLabels`: default `true`.
- `extraLayers`: deck.gl layers drawn after tellegen's own, in the same
  overlay.
- `attribution`: `'compact'` (default) or `'full'`. There is no off switch.
- `declutterMarkers`: default `true`. At low zoom the map draws one bus
  marker per crowded spot, about 16 pixels across. It keeps a generator
  before a substation before any other bus, as recorded in a grid made by
  tellegen-synth, then the bus with the most generation and demand. Zooming
  in shows the rest. The selected bus always draws, and every bus is still
  in the case: the bus picker finds it and a line's tooltip names it.
  `false` draws every marker at every zoom.
- `onMapReady(map, overlay)`: called with the MapLibre map and the deck
  overlay once they exist. It may return a cleanup, and it fires again after
  a context-loss or basemap rebuild. If it throws, the map and its window
  and document listeners are still released when the map is torn down. A
  switch to the fallback does not call it again (see below).
- `onBasemapFallback(reason)`: the switch to the fallback happened.
  `reason.from` and `reason.to` name the two providers.
- `onBasemapError(reason)`: no basemap can be shown. The network layers
  still draw. `reason.from` names the provider that failed last, and
  `reason.to` is `null`.

A basemap that needs no other host can stand in when the configured styles fail, or
when none has arrived after `basemapTimeoutMs` (default 8000) on a slow
network. `plainBasemap(theme, land)` draws sea and, from a GeoJSON file the
host serves, land:

```svelte
<TellegenMap
	offlineBasemap={plainBasemap(theme, new URL('/land.geojson', location.href).href)}
	...
/>
```

`TellegenShell` takes `offlineBasemap` as a function of the theme.

The switch to the fallback replaces the whole MapLibre style, so sources and
layers the host added to the map are gone after it. The network,
`extraLayers` and `projection` carry over. A host that adds its own sources
and layers adds them on every `style.load`, not once in `onMapReady`, which
runs before the first style loads, so one listener covers the primary and the
fallback:

```ts
import type { Map as MapLibreMap } from 'maplibre-gl';

function onMapReady(map: MapLibreMap) {
	const addFeeders = () => {
		map.addSource('feeders', { type: 'geojson', data: '/feeders.geojson' });
		map.addLayer({ id: 'feeders', type: 'line', source: 'feeders' });
	};
	map.on('style.load', addFeeders);
	return () => map.off('style.load', addFeeders);
}
```

`TellegenProvider` and `TellegenViewer` also take `cartoApiKey`, and pass it,
together with `theme`, to the default shell's map. Both follow their props:
changing either rebuilds that map in place. A SvelteKit 3 host can
declare the key as an optional public build-time variable:

```ts
// src/env.ts
import { defineEnvVars } from '@sveltejs/kit/env';

export const variables = defineEnvVars({
	PUBLIC_CARTO_BASEMAP_KEY: { public: true, static: true, schema: (value) => value ?? '' }
});
```

```svelte
<script lang="ts">
	import { TellegenProvider } from '@tellegen/svelte';
	import { PUBLIC_CARTO_BASEMAP_KEY } from '$app/env/public';
</script>

<TellegenProvider cartoApiKey={PUBLIC_CARTO_BASEMAP_KEY}>...</TellegenProvider>
```

On SvelteKit 2, import it from `$env/static/public` instead; that module
needs the variable defined at build time, even if empty.

Changing `mapStyle`, `fallbackMapStyle`, `theme`, `hideBasemapLabels`,
`cartoApiKey` or `attribution` rebuilds the map in place and keeps the camera.

`resolveBasemap(props)` returns the viewer’s style, provider and optional
fallback. `CARTO_STYLES` and `cartoStyleUrl(url, apiKey)` expose the styles
and key handling. For hosts that explicitly request it, `cartoBasemap`
builds a CARTO spec that can retry a keyed request without its key.
`attachBasemapFallback(map, spec, handlers)` handles host-supplied fallbacks.

Allow `https://*.cartocdn.com` in `connect-src` and `img-src` for CARTO.
The engine underneath also needs
`script-src 'wasm-unsafe-eval'` (never `'unsafe-eval'`) and `worker-src
'self'`, since its workers are same-origin.

`@deck.gl/core`, `@deck.gl/layers`, `@deck.gl/maplibre` and `maplibre-gl`
are peer dependencies (`^9.4.0` for deck.gl, `^6.15.0` for maplibre-gl), so
the host's copies are the ones the map uses, including the deck.gl layers it
passes in `extraLayers` and the MapLibre map it gets from `onMapReady`. When
two deck.gl versions load, deck.gl throws "multiple versions detected"; if
another dependency pulls in a second copy, point both at one version with npm
`overrides` (or `resolutions` in pnpm and Yarn).

The map needs no Vite settings, in a build or in the dev server. MapLibre's
worker comes from a `?worker&url` import, which a production build bundles
with its shared chunk. Vite's dev server pre-bundles this package and cannot
pre-bundle that import, so the package's `./maplibre-worker` export has a
`development` condition that loads it at run time, outside the pre-bundle.
That export is internal to `TellegenMap`. A host that excluded
`@tellegen/svelte` from `optimizeDeps` to work around this can drop the
exclusion.

## Dark theme

`<TellegenProvider theme="dark">` (or `<TellegenViewer theme="dark">`) sets
`data-theme="dark"` on the document root while mounted, which switches every
token in `styles.css`. The default shell passes the theme to its map, so the
basemap and the overlay palette follow. A custom shell passes
`theme="dark"` to `TellegenMap` itself. A server-rendered host can put the
attribute in its template to avoid a light first paint. With no `theme` prop,
no attribute in the template and no saved viewer choice, the provider follows
the operating system's `prefers-color-scheme`, and `styles.css` paints the dark
tokens from the first frame. Text tokens keep at least 7:1 against the panel on
either ground.

## Opening a module from memory

A host that produces a balanced powerio module itself opens it without a file:

```ts
import { getController } from '@tellegen/svelte';

const ctrl = getController();
const local = await ctrl.openBalancedModule({ name: 'synthetic grid', moduleJson });
// or, with the payload the engine's ingestCase already returned for it:
await ctrl.openBalancedModule({ name, payload, frame: false });
// or a generated grid, with its Study already building on the study worker:
const handoff = await session.ingestWithStudy('dcopf');
await ctrl.openBalancedModule({ name, ...handoff, formulation: 'dcopf' });
// swap it for a new result in place
await ctrl.replaceLocalCase(local, { name, payload });
```

Options: `geoLayer` (a `.geo.json` document, for a module without
coordinates; a module that carries `Bus.location` needs none),
`formulation`, `study` (a Study already building from this module for the
case's formulation, to reuse for the first calculation), `activate` (default `true`; `false` returns the prepared case
without adding it) and `frame` (default `true`). The controller owns a supplied
Study. If a geographic layer changes the module, the controller releases
the old Study and builds from the updated input. Call
`ctrl.disposeStudy(local)` when discarding a prepared case. Disposing the
controller also releases studies for cases that were never activated.

`replaceLocalCase` keeps the
case's slot in the header, its formulation and display mode, and the selected
bus when the new case has it. With `loadDefaultCases={false}` the controller
fetches nothing on `load()`; with `apiBase={null}` it has no API client at all
and every server path reports compute off.

## Engine Reexports

The package reexports the browser engine helpers, including `ingestCase`,
`classifyJson`, and `ingestJsonDrop`, for custom file imports. These APIs use
byte input: pass `Uint8Array` to `ingestCase`, await
`classifyJson(bytes)` and read its `{ kind, format }` result, and use
`ingestJsonDrop(bytes)` to classify and parse in one call. `isStudyPackageText`
was removed; stored PowerIO documents report `kind === "module"`.
`JsonDropKind` also includes `transmission`, `distribution`, `ambiguous`, and
`unknown`; BMOPF and PMD are distribution `format` values rather than separate
kinds. A balanced case import returns its PowerIO module in
`module_json`; the viewer uses that PowerIO IR for Study construction and
geographic edits without keeping a second serialized network.

Drawing layers use a plain canvas with their own x/y coordinates. Saved Studies
retain the drawing center and scale separately from the geographic map camera.

## Optional WebMCP controller adapter

Install `@tellegen/webmcp` only when the host exposes browser tools, then use
`createTellegenWebMcpAdapter(controller)` from `@tellegen/svelte/webmcp` with
`registerTellegenWebMcp`. The adapter shares the viewer's case inspection,
queries, settings, revision checks, previews, edits, and resets. Its factories
perform no registration or network request; the host controls tool registration.
Normal viewer imports do not load or require the optional peer.

The second and third factory arguments accept a planning host and a
`WebMcpStudyHost`. Both are optional. A `WebMcpPlanningHost` implements
`isApproved(proposal)` to require separate approval. The factory also accepts
a planning host without this hook. In that case the explicit, revision-checked
Apply commits the proposal. Capacity planning persists trials
only when the caller supplies the ID of a bound Study. Omitting the planning
host leaves capacity planning disabled. Hosts exposing
only a subset can select those methods from the returned adapter. `caseRevision`
and `webMcpSessionId` let host evidence use the same concurrency tokens.

The fourth argument filters open cases and unopened distribution summaries
before listing or selection. When the display is outside the filter, use the
opaque revision returned by `list_cases` for `select_case`.
For example, this adapter lists only the case stored in `shared`.

```ts
const adapter = createTellegenWebMcpAdapter(
  controller, undefined, undefined, (candidate) => candidate === shared
);
```

Use a host grant for each tool call as well. The filter covers discovery and
selection. A tool that reads the active case needs its own permission check.

## Build a different app

The [custom Svelte example](https://github.com/eigenergy/tellegen/tree/main/examples/svelte-minimal)
uses the provider, controller, and results component without the demo shell.
Build the example and open `custom.html` to load a distribution case, run power
flow, and inspect its results. `DistributionResults` takes a
`MulticonductorCase` as `caseState` and reads the controller from its enclosing
provider.

The stylesheet applies inside the provider's `.tellegen` element. It does not
reset the host page's links, inputs, body, or theme. Multiple providers can use
different themes.

## Release

Build and inspect the package from the repository root:

```sh
npm ci
npm run wasm
npm run build:engine
npm run build:svelte
npm run pack:svelte
npm run test:svelte-packed
```

`@tellegen/svelte` declares its compatible `@tellegen/engine` version in its
package dependencies. The package ships only `dist`, the README, the MIT license text, and
package metadata. The packed smoke test installs the generated tarballs into a
temporary Svelte app and builds it to catch missing exports, styles, or
WebAssembly assets before release to npm.

Unmounting `TellegenProvider` (including through `TellegenViewer`) disposes its
controller and terminates pending AC OPF worker checks and calculations, including background
cases. Custom hosts that construct a `Controller` directly must call
`controller.dispose()` when their owning view is destroyed.

## Citing

If you use this package in published work, please cite the tellegen paper:
Samuel Talkington, Frederik Geth, Qian Zhang, Le Xie, and Skyler Liu. 2026.
_Interactive Power Flow in the Browser_. The Inaugural ACM Conference on Digital
Transformation (ACM DXConf 2026), Ann Arbor, MI, USA.
[doi:10.1145/3847238.3849038](https://doi.org/10.1145/3847238.3849038). The
[repository README](https://github.com/eigenergy/tellegen#citing) has the BibTeX
entry.
