# Embed the Svelte viewer

<a id="framework-quickstart"></a>
<a id="frontend-package"></a>
<a id="frontend-package-framework-packages"></a>
<a id="framework-packages"></a>
<a id="frontend-package-svelte-ui-package"></a>
<a id="svelte-ui-package"></a>

Use `TellegenViewer` to give a Svelte application a network view, file
picker, inspector and calculation controls. It opens local files without
a backend. For an application with its own controls or another UI
framework, [start with the engine](browser-example.md).

## Install

In a Svelte 5 application, install the viewer and its map dependencies.
Check [updating an existing host](#updating-an-existing-host) first if
the browser already holds saved studies.

```sh
npm install @tellegen/svelte maplibre-gl @deck.gl/core @deck.gl/layers @deck.gl/maplibre
```

## Svelte viewer

Render the viewer in a page or the root component of the application.
Import the package stylesheet once.

```svelte
<script lang="ts">
  import { TellegenViewer } from "@tellegen/svelte";
  import "@tellegen/svelte/styles.css";
</script>

<TellegenViewer />
```

Start your app and open
[case3.m](https://github.com/eigenergy/tellegen/blob/main/python/tellegen/mcp/examples/case3.m).
Look for three buses and three lines. With DC OPF selected, the
generation cost rounds to **627 per hour** and line 3 has the highest
loading at **83.6%**. Compare [the same calculation without a viewer](browser-example.md#check-the-result).
The [minimal Svelte app](https://github.com/eigenergy/tellegen/tree/main/examples/svelte-minimal)
shows the complete entry point, host stylesheet and Vite setup.

The viewer accepts up to 32 files per batch, with a 128 MiB limit on
both the total and each file. The engine resolves its workers and
WebAssembly files relative to the installed modules. Vite and SvelteKit
handle this during a build. Serve the [complete output](deployment.md).

<a id="privacy-boundary"></a>

Dropped files stay in the browser for local calculations. Geographic
views request [map tiles](#frontend-package-basemap) by default. A host
can disable external maps with `externalMaps={false}`. Sending files to
an HTTP API or sharing case data with an agent needs a separate decision
by the host and user.

## Customize the viewer

| Task | Start with |
| --- | --- |
| Keep state across routes | [Provider and shell](#provider-and-shell) |
| Supply a network from memory | [Open a module](#opening-a-module-from-memory) |
| Arrange panels and commands | [Custom shells](#custom-shells) and [command registry](#command-palette-and-zen-mode) |
| Customize the map | [Basemap and layers](#basemap), [legend](#map-legend) and [theme](#dark-theme) |
| Explain a model | [Interactive equations](learn-more.md) |
| Expose tools to a browser agent | [WebMCP adapter](#optional-webmcp-adapter) |

The viewer accepts these options.

| Property | Purpose |
| --- | --- |
| `apiBase`, `loadDefaultCases` | Server base URL and catalogue access. Defaults are `null` and `false` |
| `acOpfWasmUrl`, `waterWasmUrl` | [Optional solver assets](deployment.md#separate-ac-opf-and-water-downloads) |
| `waterExamples` | Host-supplied [water networks](water-networks.md#host-a-water-example) |
| `dynamicsExample` | Enables the host’s dynamics example command. Defaults to `false` |
| `docsHref`, `orgHref`, `orgLabel`, `showFooter` | Documentation and organization links. The footer starts hidden |
| `caseFiles` | Built-in file commands and file drop. Defaults to `true` |
| `menuLinks` | Extra `{ label, href }` entries in Help |
| `distributionResultsPanel` | Panel ID for distribution results. Defaults to Network |
| `theme` | `light` or `dark`, otherwise follow the host or operating system |
| `cartoApiKey`, `externalMaps`, `emptyMapTiles` | Style key, permission to use [external maps](#basemap) and tiles on the empty map |
| `onAction`, `onFileImport` | Optional [usage callbacks](#analytics-package) |

`theme`, `cartoApiKey`, `externalMaps`, `emptyMapTiles` and `caseFiles`
follow their props.
Remount the viewer to change the other options. To add a server
catalogue, replace the viewer element in the example with

```svelte
<TellegenViewer apiBase="/tellegen/api" loadDefaultCases={true} />
```

### Updating an existing host

Before upgrading, [export any studies](studies.md#save-reopen-and-continue)
you may need after a rollback. `IndexedDbStudyStore` upgrades the browser
database on first open. It reads existing studies and converts each on its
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

## Provider and shell

To keep cases across route changes, mount `TellegenProvider` in a
persistent layout. Render `TellegenShell` in the page. These two
components share the controller through Svelte context.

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

The Network panel opens with the shell. On a phone or a single-line
diagram, selecting a bus or branch brings the panel forward. On the map,
`SelectionInspector` normally follows the selection. To present your own
inspector instead, turn off `followSelection`. The Network tab stays
available and its values still update.

```svelte
<TellegenShell networkPanel={{ open: false, followSelection: false }} />
```

`ControlPanel`, mounted in a custom shell, takes the same two settings as
`initiallyOpen` and `followSelection`.

A host that shows some of the Network panel's parts elsewhere can leave
them out. Each of these is on by default, in `networkPanel` and as a
`ControlPanel` prop. A section left with nothing to show is not drawn.

| Setting | Part it shows |
| --- | --- |
| `calculation` | The calculation selector and its **Learn more** button |
| `solveCard` | The calculation's result and progress (`SolveCard`) |
| `displayControls` | The bus colour switch, the scales and the size key |

```svelte
<TellegenShell networkPanel={{ calculation: false, solveCard: false }} />
```

The provider owns the controller and its cases. Unmounting it disposes the
controller, which frees every case's browser Study and multiconductor session
in the engine worker, so a provider that should keep its cases across pages
belongs in a layout that stays mounted.

<a id="frontend-package-command-palette-and-zen-mode"></a>

### Command palette and zen mode

Press **Cmd+K** (Ctrl+K on Windows and Linux), or the **Commands** button in
the header, to open the command palette. Type to filter. Each word you type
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
command. `registerSource` adds a function the palette calls each time it
filters. In this example the host supplies `exportReport`, `scenarios`
and `load`.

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

### First-visit tour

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

### Placing at a bus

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
button. `BusColorLegend` uses the active display. Set `compact` when
space beside the map is tight.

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

`CalculationSettings` shows the options of the calculation for the active
case, or for its `currentCase`, and applies a change at once. Below them a
status line reports the run. With `runStatus={false}` it leaves out the
run's progress, its Stop or Cancel, and a failed run's message, for a host
that reports the run itself. A transmission case names a calculation that
failed in `failedCalculation`. It still shows settings not applied yet, a
calculation unavailable for the case and settings the engine rejects before
the run. A calculation with no options and no status renders nothing. Its padding and
bottom margin are `--tellegen-calculation-padding` (default 0) and
`--tellegen-calculation-margin` (default 16px).

<a id="frontend-package-custom-shells"></a>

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

A floating panel takes the height it was given, from a drag, a resize or
its default. With `fitContent` a floating panel ends where its content
does, and that height is the most it takes. A docked panel always fits its
content. The layout is saved in `localStorage` under `PANEL_LAYOUT_KEY`. A
host that clears its own saved preferences can remove that key too.

When a panel closes, focus moves to its toolbar button. Without the toolbar,
focus goes back to the control that had focus when the panel opened. If there
is none, it goes to the panel's dock, a region named "Left panels" or "Right
panels". On narrow screens that region is the drawer, named "Panels".

A shell that shows `app.error` itself can also read `app.errorDetail`. When
it is set, `app.error` is a message written for people, and the detail holds
the technical text behind it. `NotificationCenter` shows that text in a
collapsed disclosure.

<a id="frontend-package-optional-webmcp-adapter"></a>

### Optional WebMCP adapter

Hosts that expose browser tools can install the optional `@tellegen/webmcp`
peer and import the shared controller adapter from its own entry point:

```sh
npm install @tellegen/webmcp
```

```ts
import { getController } from '@tellegen/svelte';
import { createTellegenWebMcpAdapter } from '@tellegen/svelte/webmcp';

const adapter = createTellegenWebMcpAdapter(getController());
```

Pass this adapter to `registerTellegenWebMcp` from `@tellegen/webmcp`, with the
host's model context and lifecycle signal. Registration remains the host's
responsibility. Choose the adapter methods to expose, such as inspection,
queries, sensitivity, focus, preview, updates and reset. The shared adapter handles
revision guards, serialized mutations, validation bounds, and output budgets.
Agent calculations retain the displayed result’s accepted settings.
The `caseFiles` setting does not grant or revoke agent access.
Omit `files` from the registered adapter to exclude `import_case`
and `export_case`. The former opens text the agent supplies. The latter
exports the displayed live case with its committed edits.

The entry point also exports `caseRevision` and structural host interfaces
for planning activities and saved-study evidence. Optional host arguments
connect these features to the host's own persistence and approval workflow.
Importing the ordinary viewer entry point does not load this adapter or
require the optional WebMCP peer. See the [package guide](https://github.com/eigenergy/tellegen/tree/main/packages/svelte)
for the host contract.

<a id="frontend-package-basemap"></a>

## Basemap

Geographic views, including files and saved studies, use CARTO Positron in
the light theme and Dark Matter in the dark theme. The browser sends CARTO
the area in view and its IP address. **Map tiles** beside the zoom controls
turns the background off or on. The browser remembers the choice.

Set `externalMaps={false}` on `TellegenProvider` or `TellegenViewer` to
disable external maps. `getMapPrivacy().allowed` reflects whether the
current view can request tiles.

The map shows no tiles until a case or study opens. A host whose empty map
is in use, such as a world map to choose a region on, sets `emptyMapTiles`
on `TellegenProvider` or `TellegenViewer` to show tiles and their credits
there too. `externalMaps={false}` and the visitor's **Map tiles** choice
still turn them off. Hosts are responsible for any requests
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
- `layers`: `{ branches, buses, substations }`, each `true` when left out.
  `branches` covers lines and transformers. `substations` covers a generated
  grid's substation buses and a display file's substation points; `buses`
  covers every other bus marker, multiconductor buses included. Hiding
  branches, or all bus markers, keeps the layer's data; showing only buses or
  only substations filters the markers. While one bus kind is shown, a
  selected bus keeps its marker.
- Enable `flowDirections` on `TellegenMap` or `TellegenShell` to animate active
  power arrows on long, visible Mercator line segments. The map shows up to
  160 arrows. Networks above 2,000 lines show only the selected line's arrow.
  Select a line for its direction and larger terminal MW magnitude. A missing
  or ambiguous direction leaves the line unmarked. The scales include a pause
  control. Reduced motion keeps the arrows still.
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

Serve a local land layer for use when configured styles fail or a
response exceeds `basemapTimeoutMs` (8,000 ms by default). After the
browser mounts, pass
`plainBasemap(theme, new URL('/land.geojson', location.href).href)` as
`offlineBasemap` to `TellegenMap`. For `TellegenShell`, pass a function
that takes the theme and returns the same specification.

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

### Map legend

`MapKey` places collapsible scales at the top right of the available map.
`ControlPanel` shows the scales when the window is too narrow or the
shell omits `MapKey`. For [engineering interpretation](read-network.md),
check the units and operating point before comparing two marks.

For a custom legend, call `getController()` during component initialization
under `TellegenProvider`. Read the following values reactively, in order.

1. **Contingency.** While `ctrl.inspectedPoint` is present, hide the
   live bus scale and response. Use the inspected point's rating set,
   monitoring basis and units. To start inspection, assign the result
   of `contingencyMarks` to `AppState.networkMarks`. Supply the study's
   own base and post-contingency readings and out-of-service branches.
   `MarksKey` identifies outages, flow changes and overloads. Clear
   the marks when inspection ends.
2. **Price change.** If `ctrl.priceField` is present, use its
   `valueAt(bus)`, `unit` and `scale` together. A null scale means the
   response is uniform at display precision. Label saturated ends with
   `clippedLow` and `clippedHigh`. The scale stays fixed during a drag,
   while the values show the estimated change in dollars per MWh.
3. **Base display.** When `ctrl.activeDisplay` is available, pass it and
   the theme to `busColorScale(display, theme)`. The result contains
   stops, gradient, label, unit and endpoints. It is `null` without a
   finite value. `uniform` holds a number or `null`. Zero is a valid
   uniform value. Verify price coverage before labeling a price as
   uniform across the network. `ctrl.displayStats` performs this check.

Use `scalarStops`, `scalarGradient` and `displayRange` for individual
parts of a scale. Report observed minima and maxima separately from
clipped endpoints. For demand, read the exact MW breakpoints in
`scale.demand.edges` when available.

`lineLoadingKey(formulation)` exposes loading colors and starting
fractions. `branchLoadingGradient` supplies a CSS gradient. The package
exports `LOADING_ATTENTION`, `LOADING_AT_LIMIT`, `LOADING_BASE`,
`LOADING_AMBER` and `LOADING_RED`. `channelWidth(rating)` gives the track
width, `fillWidth(channel, loading)` the fill and `channelScale(zoom, span)`
the map’s zoom factor. Use `LineSample` beside a reading to match the map.
A reporting threshold in a contingency study does not change a rating.

`SelectionInspector` follows the selected bus or the visible part of a
branch on the map. It shows readings and, when the case supports edits,
a demand or rating control. The Network panel provides these controls on
phones and diagrams and in shells without the inspector.
`PanelLayout.selectionOnMap` tells a host where the readout belongs.
`AppState.selectionAnchor` gives its position in page pixels.

### Menus and shortcuts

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

<a id="frontend-package-dark-theme"></a>

### Dark theme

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
`data-theme="dark"`, or has no `data-theme` and the system prefers dark.
Check text, focus indicators and control outlines on both backgrounds
after overriding the theme.

<a id="frontend-package-restyling"></a>

### Restyling the tokens

The tokens are declared on `.tellegen`, not `:root`. A host that
restyles them overrides them on `.tellegen` or an element inside it; a value
set on `:root` loses to the kit's own. Dark values go under
`.tellegen[data-theme='dark']`.

<a id="frontend-package-opening-a-module-from-memory"></a>

## Opening a module from memory

Use `openBalancedModule` to open a PowerIO module directly. Capture the
controller when the child component initializes. Call the returned
function when the user chooses a network.

```ts
import { getController } from '@tellegen/svelte';

export function makeNetworkOpener() {
  const controller = getController();
  return (name: string, moduleJson: string) =>
    controller.openBalancedModule({ name, moduleJson });
}
```

To reuse an `ingestCase` result, pass `{ name, payload }`. A synthetic
grid session can call `session.ingestWithStudy('dcopf')` and spread the
result into `openBalancedModule` with `name` and `formulation: 'dcopf'`.
The controller takes ownership of the supplied study. If a geographic
layer changes the module, the controller releases that study and builds
a replacement from the updated input.

| Option | Effect |
| --- | --- |
| `geoLayer` | Attach a `.geo.json` document when the network lacks coordinates |
| `formulation` | Select the calculation for this module |
| `study` | Reuse a matching study already starting on a worker |
| `activate` | Defaults to `true`. Use `false` to prepare the case without adding it |
| `frame` | Defaults to `true`. Use `false` to retain the camera |

With `activate: false`, keep the returned local case. Call
`ctrl.disposeStudy(local)` if you discard it without activating it.
Disposing the controller also releases studies that never became active.

`replaceLocalCase(previous, { name, payload })` preserves the case's
slot and calculation, plus the display mode and selected bus when
supported. It releases the previous study. With `loadDefaultCases={false}`
the controller fetches no cases on `load()`. With `apiBase={null}` it has
no server client.

<a id="frontend-package-engine-package"></a>

<a id="engine-flow"></a>

## Engine package

Use [the browser example](browser-example.md) to run a calculation
without a viewer. Install `@tellegen/engine` directly when importing
its functions. `ingestCase` returns a PowerIO `module_json` for
`createStudy` and `solveModule`.

### JSON drops

For a file that can contain several types of JSON, classify and parse it
in one engine request. A PowerIO module can contain a balanced network
or a distribution feeder.

```ts
import { ingestJsonDrop } from '@tellegen/engine';

export async function openJson(file: File) {
  const input = new Uint8Array(await file.arrayBuffer());
  const result = await ingestJsonDrop(input);
  if (result.kind === 'unknown' || result.kind === 'ambiguous') {
    throw new Error('Cannot identify this JSON network.');
  }
  return result.payload;
}
```

Use `kind` for the document family and `format` for the interchange
format. For a PowerIO module, `kind` is `module` and `format` is `null`.
See [case and display helpers](engine-api.md#case-and-display-helpers).

<a id="frontend-package-analytics-package"></a>

## Analytics package

To collect optional usage counts, install the independent package.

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

## Examples

From a [local development setup](https://github.com/eigenergy/tellegen/blob/main/docs/README.md#run-the-application-locally),
run either example at the repository root.

```sh
npm --workspace @tellegen/example-svelte-minimal run dev
npm --workspace @tellegen/example-browser-minimal run dev
```

The [browser example](https://github.com/eigenergy/tellegen/tree/main/examples/browser-minimal)
uses the engine directly and has no map dependency.

The [custom Svelte example](https://github.com/eigenergy/tellegen/tree/main/examples/svelte-minimal)
uses the provider, controller, and results component without the demo shell.
Build the example and open `custom.html` to load a distribution case, run power
flow, and inspect its results. `DistributionResults` takes the active
`MulticonductorCase` as `caseState` and reads the controller from its enclosing
provider. The overview shows branch losses and exports bus or branch results
as CSV. The schematic control appears when the host mounts `TellegenMap`.

The stylesheet applies inside the provider's `.tellegen` element. It does not
reset the host page's links, inputs, body, or theme. Multiple providers can use
different themes.

Import the public packages. Application internals and generated
WebAssembly directories are outside the supported interface.
