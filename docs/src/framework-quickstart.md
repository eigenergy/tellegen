# Framework Quickstart

There are two integration references:

- [`examples/svelte-minimal`](https://github.com/eigenergy/tellegen/tree/main/examples/svelte-minimal) imports `@tellegen/svelte` and renders the full viewer for local files only.
- [`examples/browser-minimal`](https://github.com/eigenergy/tellegen/tree/main/examples/browser-minimal) imports `@tellegen/engine` directly and builds its own simple UI.

## Install

For a Svelte app, with the map libraries it takes as peer dependencies:

```sh
npm install @tellegen/svelte maplibre-gl @deck.gl/core @deck.gl/layers @deck.gl/maplibre
```

For a custom UI:

```sh
npm install @tellegen/engine
```

For local development in this repository:

```sh
just dev-setup
npm --workspace @tellegen/example-svelte-minimal run dev
```

The engine package resolves wasm assets relative to its packaged modules with
`new URL(..., import.meta.url)`. Vite and SvelteKit handle that path for the
Svelte package and for custom engine consumers.

### Updating an existing host

Before upgrading, [export any Studies](studies.md#save-reopen-and-continue)
you may need after a rollback. `IndexedDbStudyStore` upgrades the browser
database on first open. It reads existing Studies and converts each on its
next save. The previous engine cannot open the upgraded database. To roll
back, import the earlier exports into a fresh browser profile.

Match `@tellegen/engine` and the optional `@tellegen/webmcp` peer to the
dependency ranges in `@tellegen/svelte`. Deploy the engine JavaScript,
workers, WebAssembly and places table from the same build. Use Svelte’s
`mount` to render components such as `PlacementCue`.

Update exhaustive TypeScript switches and label tables. `ObjectiveKind` now
includes `losses` for AC OPF. Display losses in MW and omit prices.
`QuantityUnit` adds `m`, `mm`, `m²` and `L/s`. Check `ResultName` for new
dispatch, distribution, load service, reactive limit, scenario, solve and
streaming records. A progress or stopped message does not mean the solve
succeeded. For `TellegenErrorCode`, handle `WATER_OFF` and the new
[storage and Study errors](webmcp.md#errors).

## Svelte Viewer

```svelte
<script lang="ts">
  import { TellegenViewer } from "@tellegen/svelte";
  import "@tellegen/svelte/styles.css";
</script>

<TellegenViewer />
```

Local file handling is the default. To state that configuration explicitly:

```svelte
<script lang="ts">
  import { TellegenViewer } from "@tellegen/svelte";
  import "@tellegen/svelte/styles.css";
</script>

<TellegenViewer loadDefaultCases={false} showFooter={false} />
```

The default viewer opens local case files and runs supported calculations in
browser WebAssembly. A host can configure a backend with `apiBase` and opt into
bundled cases with `loadDefaultCases={true}`.

The viewer accepts at most 32 files in one ingestion batch. No individual file
and no batch total may exceed 128 MiB.

Run the local example:

```sh
npm --workspace @tellegen/example-svelte-minimal run dev
```

## Engine Flow

Run the engine example:

```sh
npm --workspace @tellegen/example-browser-minimal run dev
```

```ts
import { createStudy, formatOf, ingestCase } from "@tellegen/engine";

const format = formatOf("case14.m");
if (!format) throw new Error("unsupported case format");

const bytes = new TextEncoder().encode(caseText);
const parsed = await ingestCase(bytes, format);
const study = await createStudy(parsed.module_json, "dcopf");

try {
  const preview = await study.preview({ 3: 25 });
  const committed = await study.commit(parsed.name, { 3: 25 }, {}, { bus: 3 });
  console.log(preview.objectiveDelta, committed.sensitivity);
} finally {
  study.free();
}
```

The call sequence is:

1. detect the case format;
2. parse the case in browser WebAssembly;
3. create a `Study`;
4. estimate how adding 25 MW at bus 3 affects the objective;
5. rerun DC OPF with that demand and request the price sensitivity at bus 3; and
6. free the `Study`.

## JSON Drops

Use `ingestJsonDrop` when a `.json` file may be a PowerIO module, model JSON, or a
transmission or distribution document:

```ts
import { ingestJsonDrop } from "@tellegen/engine";

const bytes = new Uint8Array(await file.arrayBuffer());
const result = await ingestJsonDrop(bytes);

if (result.kind === "unknown" || result.kind === "ambiguous") {
  console.log("JSON was not ingested", result.kind);
} else {
  console.log(result.kind, result.format, result.payload);
}
```

The result is discriminated by `kind`; `payload` is `null` only for `unknown`
and `ambiguous` input.

## Privacy Boundary

Dropped files stay in the browser when the app uses the browser wasm path. Case parsing, power flow, OPF, edit previews, and sensitivity calculations
all run in WebAssembly on the page. A host app only sends data to a server if it chooses an HTTP path or
writes its own upload path.


<a id="frontend-package"></a>

<a id="frontend-package-framework-packages"></a>

## Framework Packages

Use `@tellegen/svelte` when a Svelte app wants the map, panels, local file flow,
and calculation controls as components. Use `@tellegen/engine` for case
parsing, power flow and OPF in WebAssembly, studies, previews, and sensitivities
without the tellegen UI.

`apps/web` is the hosted demo. It consumes `@tellegen/svelte` and keeps only
route level concerns such as SEO pages, `/credits`, and `/privacy`.

<a id="frontend-package-svelte-ui-package"></a>

### Svelte UI Package

Install:

```sh
npm install @tellegen/svelte maplibre-gl @deck.gl/core @deck.gl/layers @deck.gl/maplibre
```

`maplibre-gl` and the three `@deck.gl` packages are peer dependencies: the map
shares their instances with the host through `extraLayers` and `onMapReady`, so
the app installs them and resolves one copy of each.

Render the full viewer:

```svelte
<script lang="ts">
	import { TellegenViewer } from '@tellegen/svelte';
	import '@tellegen/svelte/styles.css';
</script>

<TellegenViewer />
```

The default viewer opens local case files and runs supported calculations in
browser WebAssembly. Set `apiBase` and `loadDefaultCases={true}` to load cases
from a host application's server.

`TellegenViewer` accepts:

- `apiBase`, default `null`
- `loadDefaultCases`, default `false`
- `docsHref`
- `orgHref`
- `orgLabel`
- `showFooter`, default `false`
- `menuLinks`, optional `{ label, href }` entries for the header's Help menu
- `distributionResultsPanel`, optional host panel ID; otherwise results open in Network
- `dynamicsExample`, default `false`; enables the bundled example command
- `theme`, `light` or `dark` (otherwise follows the host or operating system)
- `cartoApiKey`, the basemap key (see [Basemap](#frontend-package-basemap))
- `externalMaps={false}` disables remote maps, including public examples

`theme`, `cartoApiKey` and `externalMaps` follow their props. The viewer reads
the other props once when it mounts. Remount it to change them.

Use a different backend base path like this:

```svelte
<TellegenViewer apiBase="/tellegen/api" loadDefaultCases={true} />
```

Local file handling is the default. The equivalent explicit configuration is:

```svelte
<script lang="ts">
	import { TellegenViewer } from '@tellegen/svelte';
	import '@tellegen/svelte/styles.css';
</script>

<TellegenViewer loadDefaultCases={false} showFooter={false} />
```

For apps where state should survive route changes, mount the provider in a
persistent layout and render the shell on the page:

```svelte
<script lang="ts">
	import { TellegenProvider } from '@tellegen/svelte';
	import '@tellegen/svelte/styles.css';

	let { children } = $props();
</script>

<TellegenProvider>
	{@render children()}
</TellegenProvider>
```

```svelte
<script lang="ts">
	import { TellegenShell } from '@tellegen/svelte';
</script>

<TellegenShell />
```

Pass an optional `start` snippet to show your own content while there is no
active case or study. The snippet receives `chooseFiles` and `chooseFolder`,
which open the shell's pickers. With a snippet the host decides when to call
`controller.load()`. Omit it to keep the usual startup behavior.
To open a single hosted case, pass a summary from `controller.api.getCases()`
to `controller.openExample(summary, catalog)`. The optional catalog lets the
Network panel offer associated distribution cases. Pass an `AbortSignal` as
the third argument to cancel the selection while it loads. The previous case
stays open if the new example fails to load.

Use the optional `headerStatus` snippet for short, changing information about
a host operation. The snippet shares the header with the case and tools.
Let its contents shrink on narrow screens and keep full details available
through an accessible control.

Pass a snippet as `networkPanel.caseNote` to add a host action below a local
case’s statistics. The snippet receives that `LocalCase`.

The Network panel opens with the shell. On a phone, on a single-line diagram
and in a shell without `SelectionInspector`, it also comes forward whenever a bus or
branch is selected, because the selection's readout is in it. A page that
leads with its own panel can start it closed and keep it closed on selection;
the panel still updates, and opens from its tab:

```svelte
<TellegenShell networkPanel={{ open: false, followSelection: false }} />
```

`ControlPanel`, mounted in a custom shell, takes the same two settings as
`initiallyOpen` and `followSelection`.

The provider owns the controller and its cases. Unmounting it disposes the
controller, which frees every case's browser Study and multiconductor session
in the engine worker, so a provider that should keep its cases across pages
belongs in a layout that stays mounted.

<a id="frontend-package-command-palette-and-zen-mode"></a>

#### Command palette and zen mode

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
A command with `menu: 'file'` is also listed in the header's **File** menu,
and one with `menu: 'help'` or `menu: true` in its **Help** menu. A phone's
single **Menu** lists both.

<a id="frontend-package-first-visit-tour"></a>

#### First-visit tour

`Tour` points at a few controls in turn, each with a short title and one
sentence, and dims the rest of the page lightly. It starts by itself on a
visitor's first visit, once `ready` is true and one of its controls is on
screen, and never again in that browser after they finish or skip it. **Skip**,
Escape or **Done** end it; the arrow keys move between steps. A **Show tour**
command in the palette and in the header's **Help** menu replays it.

```svelte
<script lang="ts">
	import { Tour, getController, type TourStep } from '@tellegen/svelte';

	const ctrl = getController();
	const steps: TourStep[] = [
		{
			target: '[data-tour="case-menu"]',
			title: 'Choose a grid',
			body: 'Pick a power grid to study.'
		},
		{
			// On a phone the Commands button lives in the Menu.
			target: ['[data-tour="commands"]', '[data-tour="app-menu"]'],
			title: 'Find anything',
			body: 'Search every command, case and panel here.'
		}
	];
</script>

<Tour id="workspace" {steps} ready={!!ctrl.activeSolvable?.network} />
```

- `target` is a CSS selector, or a list of them tried in order; the first
  control on screen wins. A step whose control is not on screen, such as one a
  phone's sheet hides, is left out. A step with no `target` shows its card in
  the middle of the screen.
- `placement` (`top`, `bottom`, `left` or `right`) is the side the card prefers;
  it moves to another side when that one has no room, and onto the control
  itself when the control fills the screen.
- `autoStart={false}` keeps the tour for **Show tour** only; `command={null}`
  drops the command; `delay` is how long the page settles before it starts.

The shell marks its main controls for tours with `data-tour`: `case-menu`,
`commands`, `app-menu`, `map`, `bus-lookup` and `calculation`.

The browser keeps how each tour ended under `tellegen.tour.<id>` in
`localStorage`. Setting `tellegen.tours` to `off` stops every tour from
starting by itself, which is how the repository's browser tests keep it out of
the way. Without storage, a tour starts by itself at most once per page load.

A command with a `shortcut`, a single key such as `'D'`, also runs when that
key is pressed anywhere on the page, except while a text field has focus, a
modifier is held or the palette is open. The palette shows the key beside the
command.

<a id="frontend-package-bus-placement"></a>

#### Placing at a bus

A host that lets the viewer put something at a bus, such as a new load, sets
`app.busPlacement` to `{ caseId, cue, place }`. The map then shows `cue` above
its foot, draws a crosshair cursor, rings the bus nearest the pointer, and on a
click or tap calls `place(busId)` with the nearest bus of that case within
reach (`BUS_PLACEMENT_RADIUS`: 24 px for a mouse, 36 px for a finger), then
clears the request. Escape or setting `app.busPlacement = null` ends it
without placing, and clicks on buses do not select them while it is open.

`MapActionBar` holds a host's own buttons at the foot of the map, above the
phone sheet and the playback dock, and lifts the placement cue above itself.
`MapActionButton` is one action in it, with an icon snippet, a label and the
key that runs it; `pressed`, `pressedLabel` and `pressedShortcut` make it a
toggle that keeps its width, and `data-*` attributes pass through to the
button. `BusColorLegend` is the key to the bus colours the Network panel shows,
with demand as its steps and their round numbers; `compact` is the smaller key
for the map.

```svelte
<MapActionBar label="Map actions">
	<BusColorLegend compact />
	<MapActionButton label="Add load" shortcut="L" pressed={!!app.busPlacement} onclick={toggle} />
</MapActionBar>
```

`@tellegen/svelte` also exports lower level pieces for custom shells:

- `TellegenMap`, with basemap, theme, projection, camera, layer, extra-layer and
  `onMapReady` props (see below)
- `AppState`, `CaseState`, `LocalCase`, and `createAppState`
- `Controller` and `createController`, including `openBalancedModule`
- `createApiClient`
- `PanelHost`, `NotificationCenter`, `ShellEnvironment`, panels and controls
  from `@tellegen/svelte/components`
- basemap helpers, colors, display helpers, formatting helpers, and public types

`FormulationSelector` picks the calculation for the active case, or for the
case in its `currentCase` prop. `variant="segmented"` draws it as a row of
buttons, a toolbar of toggle buttons whose arrow keys move between the
calculations on offer; Space or Enter runs one. Give each selector on a page
its own `id`. It offers AC OPF when the host configured the solver asset
(`acOpfWasmUrl`), which then loads on first use; after a failed load it is no
longer offered.
`solveBackendLabel(case.solveBackend)` identifies the solver used for the displayed calculation,
for example `POUNCE (WebAssembly)`.

<a id="frontend-package-custom-shells"></a>

#### Custom shells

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

`ShellEnvironment` is renderless and keeps the compact-layout, pointer and
viewport state in step, as the default shell does. `PanelHost` reads
`--tellegen-dock-left`, `--tellegen-dock-right` and `--tellegen-dock-bottom`
from an ancestor for its dock insets (defaults 16px left and right, 12px on a
phone, and 100px at the bottom), so a shell with its own rail or status bar
moves the docks without restyling them.
The diagram toolbars and keys follow `--tellegen-dock-left` too. The docks
start 8px below `app.headerInset`; with the tab strip shown, the left dock
starts below the strip. On a phone, `PanelHost` sets `app.sheetInset` to the
height the sheet covers, with or without the tab strip; hosts read it and do
not write it. `layout.hide(panel)` closes one panel; `layout.close(panel)` on
the front panel of a dock also closes the panels behind it.

Use the optional `tabLabel` on `PanelFrame` to shorten long titles in the
toolbar. For example, `title="Saved studies" tabLabel="Saved"` keeps the full
name in the command palette and the accessible label. The strip scrolls
independently of the panel controls.

When a panel closes, focus moves to its toolbar button. Without the toolbar,
focus goes back to the control that had focus when the panel opened. If there
is none, it goes to the panel's dock, a region named "Left panels" or "Right
panels". On narrow screens that region is the drawer, named "Panels".

A shell that shows `app.error` itself can also read `app.errorDetail`. When
it is set, `app.error` is a message written for people, and the detail holds
the technical text behind it. `NotificationCenter` shows that text in a
collapsed disclosure.

<a id="frontend-package-optional-webmcp-adapter"></a>

#### Optional WebMCP adapter

Hosts that expose browser tools can install the optional `@tellegen/webmcp`
peer and import the shared controller adapter from its own entry point:

```sh
npm install @tellegen/webmcp
```

```ts
import { createTellegenWebMcpAdapter } from '@tellegen/svelte/webmcp';

const adapter = createTellegenWebMcpAdapter(controller);
```

Pass this adapter to `registerTellegenWebMcp` from `@tellegen/webmcp`, with the
host's model context and lifecycle signal. Registration remains the host's
responsibility. Choose the adapter methods to expose, such as inspection,
queries, sensitivity, focus, preview, updates and reset. The shared adapter handles
revision guards, serialized mutations, validation bounds, and output budgets.
Agent calculations retain the displayed result's accepted settings.

The entry point also exports `caseRevision` and structural host interfaces
for planning activities and saved-study evidence. Optional host arguments
connect these features to the host's own persistence and approval workflow.
Importing the ordinary viewer entry point does not load this adapter or
require the optional WebMCP peer. See the package README for the full host
integration contract.

<a id="frontend-package-basemap"></a>

#### Basemap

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
unless the host supplies a fallback.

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
- `layers`: `{ branches, buses, substations }`, each `true` when left out.
  `branches` covers lines and transformers. `substations` covers a generated
  grid's substation buses and a display file's substation points; `buses`
  covers every other bus marker, multiconductor buses included. Hiding
  branches, or all bus markers, keeps the layer's data; showing only buses or
  only substations filters the markers. While one bus kind is shown, a
  selected bus keeps its marker.
- Enable `flowDirections` on `TellegenMap` or `TellegenShell` to draw active
  power arrows on long, visible Mercator line segments. Select a line for its
  direction and larger terminal MW magnitude. Large networks show the selection
  alone. A missing or ambiguous direction leaves the line unmarked.
- `extraLayers`: deck.gl layers drawn after tellegen's own, in the same
  overlay. `TellegenShell` takes the same prop and passes it to its map.
- `attribution`: `'compact'` (default) or `'full'`. There is no off switch.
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

<a id="frontend-package-map-legend"></a>

#### Map legend

A host can draw its own legend with the same colours and units as the map.

- `lineLoadingKey(formulation)`: the three line colours, each with its label
  and the loading it starts at. `LOADING_ATTENTION` (0.9) starts amber and
  `LOADING_AT_LIMIT` starts red; the colours are `LOADING_BASE`,
  `LOADING_AMBER` and `LOADING_RED` (RGBA), and `branchLoadingGradient` is
  the same key as a CSS gradient.
- `busColorScale(display, theme)`: the bus colour scale for a display
  variable and its values, such as the controller's `activeDisplay`. It gives
  `stops` (offset and RGBA, demand on its square-root scale), `gradient`,
  `label`, `unit`, the `lo` and `hi` ends with `clamped` set when buses lie
  beyond them, and `uniform` when all inputs are finite and agree at display
  precision. The Network panel reports the actual bus price range separately
  from the colour scale, which trims outliers and spans at least one unit.
- For a selected bus or line, `controller.priceField` describes the price
  response shown on the map. Use `valueAt(bus)`, `unit` and `scale` together.
  A null scale means the response is uniform at display precision.
  `clippedLow` and `clippedHigh` identify saturated ends. During a drag the
  scale stays fixed and the values show the estimated change in $/MWh.
  A null field leaves the base display in effect.
- `scalarStops(mode, theme)`, `scalarGradient(mode, theme)` and
  `displayRange(mode, values)` are the parts it is built from.
- Demand is drawn in steps: `demandSteps(values)` gives the edges between
  about five steps, the quintiles of the buses that have demand rounded to
  round numbers, and `demandStepColor(value, edges, theme)` colours a bus grey
  for no demand and one green per step, darker with more demand on a light
  map and brighter on a dark one. The greens stay apart from the price ramp,
  the selection blue, the line colours, and the blues and yellows a host may
  use for its own marks.
- A rated line is drawn as a channel and its fill. `channelWidth(rating)` is
  the track in pixels, `fillWidth(channel, loading)` is the fill inside it,
  and `channelScale(zoom, span)` is the factor the map applies as the view
  closes in. `LineSample` draws the same piece of line beside a number.
- `MapKey` fits the scales between the open docks along the top edge
  of the map. `ControlPanel` shows the same scales when space is tight
  or the shell omits `MapKey`. The arrow gives active power direction
  in MW. The fill reaches the width of the track at 100% loading.
- `SelectionInspector` follows the selected bus or the visible part of a
  branch on the map. It shows readings and, when the case supports edits,
  a demand or rating control. The Network panel provides these controls on
  phones and diagrams and in shells without the inspector.
  `PanelLayout.selectionOnMap` tells a host where the readout belongs.
  `AppState.selectionAnchor` gives its position in page pixels.
- Assign the result of `contingencyMarks` to `AppState.networkMarks` while
  inspecting a contingency. Supply the study's own base and post-contingency
  readings, rating sets and out-of-service branches. The map and selection
  readout use that operating point until you clear the marks. `MarksKey`
  identifies outages, flow changes and overloads.

`AppHeader` groups desktop commands in **File**, **Edit**, **View**,
**Calculation** and **Help**. Select the case name to change networks.
**View** fits the active map or diagram. The calculation menu marks the
current calculation. On a compact screen, open **Menu** or use the
controls in **Network**. In a shell without a header, `ControlPanel`
provides those controls, including `CaseFileMenu`. Use
`PanelLayout.toolbar` and `PanelLayout.keyOnMap` to locate the controls
and scales.

Pass `caseFiles={false}` to `TellegenProvider` or `TellegenViewer` to
remove the built-in file actions and file drop. Your own file handling
and programmatic ingestion remain available. Configure access to
[agent tools](webmcp.md) separately.

For custom headers, import `MenuBar`, `MenuSpec` and `MenuEntry` from
`@tellegen/svelte` or `@tellegen/svelte/components`. Each `MenuSpec`
has an id, a label and an array of `MenuEntry` items. Use the arrow keys
to move among menus and items, Enter to choose and Escape to dismiss.

```svelte
<script lang="ts">
	import { busColorScale, getController } from '@tellegen/svelte';
	let { theme }: { theme: 'light' | 'dark' } = $props();
	const ctrl = getController();
	const scale = $derived(ctrl.activeDisplay ? busColorScale(ctrl.activeDisplay, theme) : null);
</script>
```

<a id="frontend-package-dark-theme"></a>

#### Dark theme

`<TellegenProvider theme="dark">` (or `<TellegenViewer theme="dark">`) sets
`data-theme="dark"` on the provider's `.tellegen` element, which switches every
token in `styles.css` and sets `color-scheme`, so native controls, scrollbars
and menus match. The `theme` prop is live. The default shell passes the theme
to its map, so the basemap and the overlay palette follow. A custom shell
passes `theme="dark"` to `TellegenMap` itself.

With no `theme` prop, the provider follows `data-theme` on the document root
(`light` or `dark`), including when the host changes it later. With no prop,
no root attribute and no saved viewer choice, it follows the operating
system's `prefers-color-scheme`. The provider leaves `data-theme` off its
element until it mounts, so on a server-rendered page `styles.css` paints the
dark tokens from the first frame when the template's root has
`data-theme="dark"`, or has no `data-theme` and the system prefers dark. Text
tokens keep at least 7:1 against the panel on either ground.

<a id="frontend-package-restyling"></a>

#### Restyling the tokens

The tokens are declared on `.tellegen`, not `:root`. A host that
restyles them overrides them on `.tellegen` or an element inside it; a value
set on `:root` loses to the kit's own. Dark values go under
`.tellegen[data-theme='dark']`.

<a id="frontend-package-opening-a-module-from-memory"></a>

#### Opening a module from memory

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

<a id="frontend-package-engine-package"></a>

### Engine Package

Install:

```sh
npm install @tellegen/engine
```

Use the engine package when you want to build your own UI:

```ts
import { createStudy, formatOf, ingestCase, solveModule } from '@tellegen/engine';
```

`ingestCase` and solvable JSON ingestion return the case as a PowerIO module in
`module_json`. Both `createStudy` and `solveModule` accept that
PowerIO IR module. Geographic transforms update and return the same module.

The engine package resolves its wasm files relative to the package module. Apps
must serve package asset files from `node_modules`; Vite and SvelteKit handle
that path.

<a id="frontend-package-analytics-package"></a>

### Analytics Package

Install:

```sh
npm install @tellegen/analytics
```

The hosted demo uses `createUsageCounter` with a fixed list of feature names
and [explicit opt-in](privacy.md#optional-usage-counts). Importing the package
and mounting `TellegenProvider` send no counts. A host can opt into local
interface callbacks with `onAction` and `onFileImport`. Neither receives file
contents or case details.

```ts
import { createUsageCounter } from '@tellegen/analytics';

const counter = createUsageCounter({
	website: 'your-umami-website-id',
	origins: ['https://example.org'],
	features: ['feature.export']
}, window);
window.addEventListener('storage', (event) => counter.onStorage(event.key, event.newValue));
counter.visit(); // Only with a saved opt-in, once per tab session.
```

Connect the site's unchecked control to `counter.setEnabled(checked)` and
read `counter.status()` to display the effective choice. Call
`counter.track('feature.export')` from an export action. The independent
`createAnalytics` interface remains available for hosts that manage their
own vocabulary and consent flow.

<a id="frontend-package-examples"></a>

### Examples

- `examples/svelte-minimal` imports `@tellegen/svelte` and runs with
  `loadDefaultCases={false}` for local files only.
- `examples/browser-minimal` imports `@tellegen/engine` directly and has no map
  stack.

The [custom Svelte example](https://github.com/eigenergy/tellegen/tree/main/examples/svelte-minimal)
uses the provider, controller, and results component without the demo shell.
Build the example and open `custom.html` to load a distribution case, run power
flow, and inspect its results. `DistributionResults` takes a
`MulticonductorCase` as `caseState` and reads the controller from its enclosing
provider.

The stylesheet applies inside the provider's `.tellegen` element. It does not
reset the host page's links, inputs, body, or theme. Multiple providers can use
different themes.

Downstream apps should not import from `apps/web/src/lib` or from generated wasm
folders.
