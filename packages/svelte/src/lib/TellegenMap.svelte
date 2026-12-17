<script lang="ts">
	import WaterTooltip from './components/WaterTooltip.svelte';
	import 'maplibre-gl/dist/maplibre-gl.css';
	import { tick, untrack } from 'svelte';
	import type { Layer, LayerExtension, PickingInfo } from '@deck.gl/core';
	import type { IconLayer, IconLayerProps, PathLayer, ScatterplotLayer } from '@deck.gl/layers';
	import type { MapLibreOverlay } from '@deck.gl/maplibre';
	import type { LngLatBoundsLike, Map as MapLibreMap } from 'maplibre-gl';
	import type { NetworkBranch, NetworkBus } from './api.js';
	import {
		MAP_PALETTE,
		branchColor,
		busMarkerRadius,
		busNeutral,
		busRadiusFor,
		demandStepColor,
		demandSteps,
		priceColor,
		scalarColor,
		scalarDomain,
		sensColor,
		sensFlatColor,
		sensitivityDomain,
		type SensitivityDomain
	} from './colors.js';
	import {
		applyBasemapTuning,
		attachBasemapFallback,
		plainBasemap,
		resolveBasemap,
		type BasemapFallbackReason,
		type BasemapStyle,
		type MapProjection,
		type MapTheme,
		type ResolvedBasemap
	} from './basemap.js';
	import { guardMapRequests } from './map-privacy.svelte.js';
	import { busesForLayers, layerVisibility, type MapLayers } from './map-layers.js';
	import { caseDeltas, caseRatings, displayMetaFor, displaySeriesFor } from './display.js';
	import { declutterBuses, declutterZoom, withBus } from './declutter.js';
	import {
		type CaseState,
		type CameraSnapshot,
		type DisplayMode,
		type LocalCase
	} from './state.svelte.js';
	import {
		attachmentColor,
		edgeColor,
		edgeWidth,
		phaseColor,
		transformerMarks,
		type PlacedMultiBus,
		type PlacedMultiEdge,
		type TransformerMark,
		multiDiagramNetwork,
		neutralTerminal,
		phaseLabel,
		wiresLabel
	} from './multiconductor.js';
	import { NO_FLOW, type PlacedWaterLink, type PlacedWaterNode } from './water.svelte.js';
	import {
		WATER_NODE_FILL,
		waterLinkColor,
		waterLinkTip,
		waterNodeTip,
		waterShown
	} from './water-style.js';
	import { lineReading } from './diagram/line-reading.js';
	import { isDc } from './diagram/transmission-results.js';
	import { projectTransfers, transferSegments } from './flow-directions.js';
	import type { SolutionFlow, WaterLink, WaterNode } from '@tellegen/engine';
	import {
		TRANSFORMER_ICON,
		transformerIconAtlas,
		transformerIconMapping
	} from './transformer-icon.js';
	import { createGlobeHorizon, withGlobeHorizon } from './globe-horizon.js';
	import { foldMapBounds } from './map-bounds.js';
	import { denseWater, waterMapDetail } from './water-map.js';
	import { nearestLongitude, routeBounds, unwrapLongitudePath } from './antimeridian.js';
	import { getAppState, getController } from './context.svelte.js';
	import { displayFmt, priceText, quantity, readable, rgbaCss } from './format.js';
	import { getPanelLayout } from './panels.svelte.js';
	import { BUS_PLACEMENT_RADIUS, nearestWithin } from './bus-placement.js';
	import type { RGBA } from './colors.js';
	import { drawnMark, loadingAfter, markLayers } from './network-marks.js';
	import {
		CHANNEL_TRACK,
		FILL_MIN,
		channelScale,
		channelWidth,
		fillWidth,
		medianSpan
	} from './channels.js';
	import { displayRange } from './map-legend.js';
	import { studyDiagramSolution } from './diagram/study-solution.js';
	import SchematicCanvas from './components/SchematicCanvas.svelte';
	import TransmissionCanvas from './components/TransmissionCanvas.svelte';
	import WaterCanvas from './components/WaterCanvas.svelte';

	const DEFAULT_CAMERA: CameraSnapshot = { center: [-85, 36], zoom: 4.5, bearing: 0, pitch: 0 };

	let {
		onbusclick,
		onlocalbusclick,
		onbranchclick,
		onlocalbranchclick,
		onmultibusclick,
		onmultiedgeclick,
		onplacecase,
		onmapclick,
		mapStyle,
		fallbackMapStyle,
		basemap: basemapProp,
		theme = 'light',
		projection = 'mercator',
		initialCamera = DEFAULT_CAMERA,
		hideBasemapLabels = true,
		cartoApiKey,
		layers: layersProp,
		extraLayers = [],
		dynamicsLayers = [],
		dynamicsTooltip,
		attribution = 'compact',
		declutterMarkers = true,
		flowDirections = false,
		onMapReady,
		onBasemapFallback,
		onBasemapError,
		offlineBasemap,
		basemapTimeoutMs = 8000
	}: {
		onbusclick: (caseId: string, busId: number) => void;
		onlocalbusclick: (caseId: string, busId: number) => void;
		onbranchclick?: (caseId: string, branchId: number) => void;
		onlocalbranchclick?: (caseId: string, branchId: number) => void;
		onmultibusclick: (caseId: string, busId: string) => void;
		onmultiedgeclick?: (caseId: string, edgeId: string) => void;
		onplacecase: (lon: number, lat: number) => void;
		onmapclick: () => void;
		/** A style URL or inline style. Defaults to CARTO for the current theme. */
		mapStyle?: BasemapStyle;
		/** Optional host fallback if the primary style fails. */
		fallbackMapStyle?: BasemapStyle | null;
		/** A whole basemap spec, such as `cartoBasemap(theme, { cartoApiKey })`
		 * returns. When given, it replaces `mapStyle`, `fallbackMapStyle`,
		 * `hideBasemapLabels` and `cartoApiKey`, and its providers name the
		 * styles in fallback and failure reasons. Changing it rebuilds the map in
		 * place and keeps the camera. */
		basemap?: ResolvedBasemap;
		/** Picks the default basemaps and the overlay palette (bus outlines,
		 * hover highlight, unsolved grey). */
		theme?: MapTheme;
		/** Re-applied after every `style.load`, so a basemap switch keeps it. */
		projection?: MapProjection;
		/** Camera for the first paint; read once per mount. */
		initialCamera?: CameraSnapshot;
		/** Hide the basemap's `symbol` layers after every `style.load`. */
		hideBasemapLabels?: boolean;
		/** Optional CARTO key. Restrict it to the hosts serving the map. */
		cartoApiKey?: string;
		/** Which network layers draw: `branches` (lines and transformers),
		 * `buses` (bus markers other than substations, multiconductor buses
		 * included) and `substations` (a generated grid's substation buses and a
		 * display file's substation points). A layer left out is shown. Hiding
		 * branches, or both bus kinds, sets deck.gl's `visible` and keeps the
		 * layer's data; showing only buses or only substations filters the
		 * markers. While one bus kind is shown, a selected bus keeps its marker. */
		layers?: MapLayers;
		/** deck.gl layers drawn after tellegen's own, in the same overlay. */
		extraLayers?: Layer[];
		/** Dynamics playback layers, drawn over tellegen's own and under
		 * `extraLayers`. Changing them never rebuilds the static layers. */
		dynamicsLayers?: Layer[];
		/** Tooltip HTML for a picked dynamics layer object (layer ids `dyn-`). */
		dynamicsTooltip?: (info: PickingInfo) => { html: string } | null;
		/** Attribution control mode. There is no off switch: tile licences
		 * require the credit on screen. */
		attribution?: 'compact' | 'full';
		/** At low zoom, draw one bus marker per crowded spot: a generator before
		 * a substation before any other bus, then the larger bus. Zooming in
		 * shows the rest, and a selected bus always draws. `false` draws every
		 * marker at every zoom. */
		declutterMarkers?: boolean;
		/** Show solved active-power directions on long segments, or on the selected
		 * line alone in large networks. Mercator maps only. Defaults to false. */
		flowDirections?: boolean;
		/** Called once the map and overlay exist, with an optional cleanup. It
		 * fires again after a context-loss or basemap remount, after the previous
		 * cleanup ran. It runs before the first style loads, and a switch to the
		 * fallback basemap does not call it again: the new style drops every
		 * source and layer the host added, so add those on each `style.load`. */
		onMapReady?: (map: MapLibreMap, overlay: MapLibreOverlay) => void | (() => void);
		/** The primary basemap failed and the fallback was requested. The
		 * reason's `from` and `to` name the providers (`'carto'`,
		 * `'openfreemap'` or `'custom'`). */
		onBasemapFallback?: (reason: BasemapFallbackReason) => void;
		/** No basemap can be shown; the network layers still draw. The reason's
		 * `from` names the provider that failed last, and `to` is `null`. */
		onBasemapError?: (reason: BasemapFallbackReason) => void;
		/** A basemap that loads from the page's own host, such as `plainBasemap`
		 * returns: shown when no other basemap can be shown, and when no basemap
		 * style has loaded `basemapTimeoutMs` after the map was made (a slow or
		 * blocked network). Without it, the network layers draw on a plain
		 * background. */
		offlineBasemap?: BasemapStyle;
		/** How long to wait for a basemap style before `offlineBasemap` takes its
		 * place, ms. Default 8000. */
		basemapTimeoutMs?: number;
	} = $props();

	const app = getAppState();
	const ctrl = getController();
	const panels = getPanelLayout();
	/** Dynamics mode on a case with dynamic data attached. */
	const dynamicsView = $derived(app.mode === 'dynamics' && !!ctrl.dynamics.active);
	const diagramCase = $derived(app.studyView ? null : (app.active ?? app.activeLocal));
	const diagramMulti = $derived(
		!app.studyView && app.activeMulti?.coordsKind !== 'geographic' ? app.activeMulti : null
	);
	const multiNetwork = $derived(
		diagramMulti?.view
			? multiDiagramNetwork(diagramMulti.id, diagramMulti.label, diagramMulti.view)
			: null
	);
	const displayedNetwork = $derived(app.studyView?.network ?? diagramCase?.network);
	const diagramNetwork = $derived(
		multiNetwork ?? (displayedNetwork?.coordinate_space === 'diagram' ? displayedNetwork : null)
	);
	/** A multiconductor case shown as a schematic replaces both the map and the diagram canvas. */
	const schematicCase = $derived(
		!app.studyView && app.activeMulti?.graph && app.activeMulti.schematic ? app.activeMulti : null
	);
	/** A water case shown as its diagram, likewise replacing the map. */
	const waterDiagramCase = $derived(
		!app.studyView && app.activeWater?.diagram ? app.activeWater : null
	);
	/** A balanced case shown as a single-line diagram, likewise replacing the map. */
	const txCase = $derived(ctrl.singleLineShown);
	let shownTx: typeof txCase = null;
	$effect(() => {
		const now = txCase;
		const before = shownTx;
		shownTx = now;
		untrack(() => {
			if (
				before &&
				!now &&
				ctrl.activeSolvable === before &&
				!before.schematic &&
				before.lastGeoView
			) {
				app.camera = before.lastGeoView;
				app.cameraHandoff = true;
			}
		});
	});
	// When a case closes its own diagram (Close, Show map), the map continues from the diagram's
	// geographic view. Switching to another case does not: the map frames the new case instead.
	let shownSchematic: typeof schematicCase = null;
	$effect(() => {
		const now = schematicCase;
		const before = shownSchematic;
		shownSchematic = now;
		untrack(() => {
			if (before && !now && app.activeMulti === before && !before.schematic && before.lastGeoView) {
				app.camera = before.lastGeoView;
				app.cameraHandoff = true;
			}
		});
	});
	const diagramCaseId = $derived(
		app.studyView?.caseId ?? diagramMulti?.id ?? diagramCase?.id ?? 'diagram'
	);
	function selectDiagramBus(busId: number) {
		if (diagramMulti?.view) {
			const bus = diagramMulti.view.buses[busId];
			if (bus) onmultibusclick(diagramMulti.id, bus.id);
			return;
		}
		if (app.studyView) {
			app.selectedBranch = null;
			app.selectedBus = busId;
		} else if (app.activeLocal) onlocalbusclick(diagramCaseId, busId);
		else onbusclick(diagramCaseId, busId);
	}
	function selectDiagramBranch(branchId: number) {
		if (diagramMulti?.view) {
			const edge = diagramMulti.view.edges[branchId];
			if (edge) onmultiedgeclick?.(diagramMulti.id, edge.id);
			return;
		}
		if (app.studyView) {
			app.selectedBus = null;
			app.selectedBranch = branchId;
		} else if (app.activeLocal) onlocalbranchclick?.(diagramCaseId, branchId);
		else onbranchclick?.(diagramCaseId, branchId);
	}

	const privacy = app.mapPrivacy;
	// The local style has no sources, fonts, sprites, timeout or fallback.
	// Even a host-provided inline or "offline" style could contain remote URLs.
	const basemap = $derived<ResolvedBasemap>(
		privacy.allowed
			? resolveBasemap({
					basemap: basemapProp,
					mapStyle,
					fallbackMapStyle,
					theme,
					hideBasemapLabels,
					cartoApiKey
				})
			: {
					primary: plainBasemap(theme),
					fallback: null,
					primaryProvider: 'custom',
					fallbackProvider: null,
					hideLabels: true
				}
	);
	// Read as separate values, not one object, so a theme change that resolves
	// to the same styles does not rebuild the map.
	const basemapPrimary = $derived(basemap.primary);
	const basemapFallback = $derived(basemap.fallback);
	const basemapHideLabels = $derived(basemap.hideLabels);
	const basemapPrimaryProvider = $derived(basemap.primaryProvider);
	const basemapFallbackProvider = $derived(basemap.fallbackProvider);
	const palette = $derived(MAP_PALETTE[theme]);
	// Set once a map has existed in this component instance: a rebuild (context
	// loss or basemap change) restores the camera instead of reframing.
	let hadMap = false;
	const CUE_MARGIN_PX = 64;
	const BRANCH_FOCUS_MS = 850;
	const BRANCH_FOCUS_MAX_ZOOM = 9.5;

	// Retire the old map synchronously for every camera/overlay effect. Svelte
	// can run a fit before the attachment cleanup that actually removes it.
	const owner = $derived({ view: privacy.view, external: privacy.allowed });
	let mountedMap = $state.raw<{ owner: typeof owner; map: MapLibreMap } | null>(null);
	const map = $derived(mountedMap?.owner === owner ? mountedMap.map : null);
	let mountedOverlay = $state.raw<MapLibreOverlay | null>(null);
	const overlay = $derived(map && mountedOverlay);
	// Bumped to remount the map after a WebGL context is lost and cannot be
	// repainted in place. See initMap's context-loss handling.
	let mapGen = $state(0);
	// Cap automatic remounts so sustained GPU pressure cannot loop forever.
	let glRebuilds = 0;
	// The zoom the bus markers are thinned at, in quarter steps, so panning
	// never thins them again. A zoom gesture reads it at most every
	// MARKER_ZOOM_SAMPLE_MS, and the end of every zoom reads it at once.
	let markerZoom = $state(declutterZoom(DEFAULT_CAMERA.zoom));
	/** On a phone a whole country fits in a few hundred pixels, so buses sized for the desktop
	 * would merge into one disc and hide the lines: they draw smaller there until the reader zooms
	 * in. Uniform sizing is in metres and shrinks with the map on its own. */
	const phoneBusScale = $derived(
		app.compactLayout && app.busSizing === 'power'
			? Math.min(1, Math.max(0.3, 0.3 + 0.15 * (markerZoom - 4)))
			: 1
	);
	const MARKER_ZOOM_SAMPLE_MS = 150;

	type LayerCtors = {
		PathLayer: typeof PathLayer;
		ScatterplotLayer: typeof ScatterplotLayer;
		IconLayer: typeof IconLayer;
	};
	type CursorState = {
		isDragging: boolean;
		isHovering: boolean;
	};
	let layerCtors = $state.raw<LayerCtors | null>(null);
	// Hides the far side of the globe; built with the deck modules.
	let globeHorizon: LayerExtension | null = null;

	interface CaseDisplay {
		prices: Map<number, number>;
		scalar: Map<number, number>;
		scalarLo: number;
		/** True when every bus has the same displayed price. */
		uniform: boolean;
		scalarHi: number;
		/** The demand steps, under the demand display mode. */
		demandEdges: number[];
		scalarMode: DisplayMode;
		scalarLabel: string;
		scalarUnit: string;
		flows: Map<number, SolutionFlow>;
		mode: 'price' | 'sens' | 'preview';
		sens: Map<number, number>;
		sensDomain: SensitivityDomain | null;
		preview: Map<number, number>;
		previewDomain: SensitivityDomain | null;
		/** Fixed drag normalization (column scale × full slider deflection); the
		 * per-frame previewDomain is degree-1 homogeneous in the step, which would
		 * cancel the step out of the color and freeze the intensity. */
		previewScale: number | null;
	}
	type SolvableCase = CaseState | LocalCase;

	// Everything the accessors need, rebuilt when any case's data moves. The
	// The LMP scale normalizes per network: each case is an islanded network, so
	// within network structure beats cross network color comparability (the
	// panel legend and tooltips carry the actual numbers). Preview values
	// shift individual buses without rescaling.
	const display = $derived.by(() => {
		const active = app.active ?? app.activeLocal;
		const selectedBus = app.selectedBus;
		const selectedBranch = app.selectedBranch;
		// The active case's column for the live selection: the price-demand column at the
		// selected bus, or the price-rating column at the selected branch. Both are
		// bus-keyed value maps, so the color pipeline below is target-agnostic.
		const activeSensitivity =
			active &&
			((selectedBus !== null && active.sensitivity?.bus === selectedBus) ||
				(selectedBranch !== null && active.sensitivity?.branch === selectedBranch))
				? active.sensitivity
				: null;
		const activeDeltas = active ? caseDeltas(active) : {};
		const activeRatings = active ? caseRatings(active) : {};
		// Engine first order preview (Study.preview): predicted per-bus LMP change for
		// the live drag, scoped to this case + selection target. Preferred over the JS
		// gradient shift when present; the gradient path stays for server and browser
		// fallbacks.
		const enginePreview =
			active &&
			app.previewPrices &&
			app.previewPrices.caseId === active.id &&
			('bus' in app.previewPrices.target
				? app.previewPrices.target.bus === selectedBus
				: app.previewPrices.target.branch === selectedBranch)
				? app.previewPrices.delta
				: null;
		const previewStep =
			active && activeSensitivity
				? selectedBus !== null && app.previewDeltaMw !== null
					? app.previewDeltaMw - (activeDeltas[selectedBus] ?? 0)
					: selectedBranch !== null && app.previewRatingMw !== null
						? app.previewRatingMw - (activeRatings[selectedBranch] ?? 0)
						: 0
				: 0;
		const previewing = Boolean(
			active?.solving || app.previewActive || enginePreview || Math.abs(previewStep) >= 0.25
		);

		const perCase = new Map<string, CaseDisplay>();
		const addCase = (c: CaseState | LocalCase) => {
			if (!c.network || !c.solution) return;
			const prices = new Map<number, number>();
			for (const e of c.solution.prices) if (Number.isFinite(e.value)) prices.set(e.bus, e.value);
			// Resolve the active display mode against what this case can show, falling
			// back to LMPs when the chosen mode doesn't apply (e.g. |V| under DC OPF).
			const meta = displayMetaFor(c);
			const activeMeta = meta.find((o) => o.mode === app.displayMode) ?? meta[0] ?? null;
			const scalarMode = activeMeta?.mode ?? 'price';
			const seriesValues = displaySeriesFor(c, scalarMode);
			const scalar = new Map<number, number>();
			for (const e of seriesValues) if (Number.isFinite(e.value)) scalar.set(e.bus, e.value);
			const { lo: scalarLo, hi: scalarHi } = scalarDomain(
				scalarMode,
				seriesValues.map((e) => e.value)
			);
			const flows = new Map<number, SolutionFlow>();
			for (const f of c.solution.flows) flows.set(f.branch, f);

			const sens = new Map<number, number>();
			const preview = new Map<number, number>();
			let domain: SensitivityDomain | null = null;
			const isActive = c === active;
			if (isActive && enginePreview) {
				// Engine preview owns the LMP shift.
				for (const [bus, deltaPrice] of enginePreview) {
					preview.set(bus, deltaPrice);
					prices.set(bus, (prices.get(bus) ?? 0) + deltaPrice);
				}
			}
			if (isActive && activeSensitivity) {
				const values = activeSensitivity.values.map((v) => v.value);
				domain = sensitivityDomain(values);
				for (const v of activeSensitivity.values) {
					sens.set(v.bus, v.value);
				}
				if (!enginePreview && previewStep !== 0) {
					// Fallback first order preview: shift LMPs along the gradient.
					for (const v of activeSensitivity.values) {
						const deltaPrice = v.value * previewStep;
						preview.set(v.bus, deltaPrice);
						prices.set(v.bus, (prices.get(v.bus) ?? 0) + deltaPrice);
					}
				}
			}
			const previewValues = [...preview.values()];
			const previewDomain = previewValues.length > 0 ? sensitivityDomain(previewValues) : null;
			const showPreview = Boolean(
				isActive &&
				previewDomain &&
				(app.previewActive || c.solving || enginePreview || Math.abs(previewStep) >= 0.25)
			);
			// The sensitivity and demand preview overlays are LMP fields. They only paint the map under the price display mode;
			// under angle or |V| the map stays on the chosen scalar and the sensitivity
			// shows in the side panel, so selecting a bus never silently overrides the
			// angle/|V| coloring with the price ramp.
			const sensEligible = scalarMode === 'price';
			// While a sensitivity is still loading for the selected bus, stay in sens
			// mode (renders neutral, not the prior price palette) so the node colors
			// don't flash orange->purple between the old and new selection.
			const mode: 'price' | 'sens' | 'preview' =
				sensEligible && showPreview
					? 'preview'
					: sensEligible &&
						  isActive &&
						  (selectedBus !== null || selectedBranch !== null) &&
						  (domain || app.sensitivityLoading) &&
						  !previewing
						? 'sens'
						: 'price';
			perCase.set(c.id, {
				prices,
				scalar,
				uniform:
					scalarMode === 'price' &&
					seriesValues.length === c.network.buses.length &&
					displayRange(
						'price',
						seriesValues.map((e) => e.value)
					)?.uniform != null,
				scalarLo,
				scalarHi,
				demandEdges: scalarMode === 'demand' ? demandSteps(seriesValues.map((e) => e.value)) : [],
				scalarMode,
				scalarLabel: activeMeta?.label ?? 'Price',
				scalarUnit: activeMeta?.unit ?? '$/MWh',
				flows,
				mode,
				sens,
				sensDomain: domain,
				preview,
				previewDomain,
				previewScale: isActive ? ctrl.previewScale : null
			});
		};
		for (const c of app.cases) addCase(c);
		for (const c of app.localCases) addCase(c);
		return perCase;
	});

	function busFill(caseId: string) {
		const d = display.get(caseId);
		return (bus: NetworkBus): [number, number, number, number] => {
			if (!d) return busNeutral;
			if (d.mode === 'sens') {
				if (!d.sensDomain) return busNeutral;
				if (d.sensDomain.flat) return sensFlatColor(d.sensDomain);
				return sensColor((d.sens.get(bus.id) ?? 0) / d.sensDomain.scale);
			}
			if (d.mode === 'preview') {
				// Fixed drag scale first, so intensity tracks the step. It also bypasses
				// the per-frame domain's flat guard, whose absolute epsilon misreads a
				// structured column at a tiny step as flat. previewScale is null when the
				// committed column itself is flat, which falls through to the flat tint.
				if (d.previewScale) {
					return sensColor((d.preview.get(bus.id) ?? 0) / d.previewScale);
				}
				if (!d.previewDomain) return busNeutral;
				if (d.previewDomain.flat) return sensFlatColor(d.previewDomain);
				return sensColor((d.preview.get(bus.id) ?? 0) / d.previewDomain.scale);
			}
			if (d.scalarMode === 'demand')
				return demandStepColor(d.scalar.get(bus.id) ?? 0, d.demandEdges, theme);
			const value = d.scalar.get(bus.id);
			if (value === undefined) return busNeutral;
			if (d.uniform) return palette.uniform;
			return scalarColor(d.scalarMode, (value - d.scalarLo) / (d.scalarHi - d.scalarLo), theme);
		};
	}

	// A multiconductor bus is badged by its dominant attachment role (source,
	// then generator, IBR, load, shunt); a bus with none stays neutral. The full
	// per-terminal attachment list expands in the selection overlay.
	function multiBusFill(b: PlacedMultiBus): [number, number, number, number] {
		const primary = b.attachmentKinds[0];
		return primary ? attachmentColor(primary) : busNeutral;
	}

	// The `layers` prop read entry by entry, so a host that passes a new object
	// with the same values changes nothing downstream.
	const showBuses = $derived(layersProp?.buses ?? true);
	const showSubstations = $derived(layersProp?.substations ?? true);
	const visibility = $derived(layerVisibility(layersProp));
	const showBranches = $derived(visibility.branches);
	const busesVisible = $derived(visibility.busMarkers);
	const substationPointsVisible = $derived(visibility.substationPoints);
	const multiBusesVisible = $derived(visibility.multiBuses);

	// The buses each bus layer could draw at the current zoom: with
	// `declutterMarkers`, one per crowded spot (see declutterBuses). A generated
	// grid's line taps are left out before thinning, and so are the kinds
	// `layers` hides; its bus kinds rank the buses. Selection is not read here,
	// so selecting a bus thins nothing again.
	const thinnedMarkers = $derived.by(() => {
		const zoom = markerZoom;
		const markers = { buses: showBuses, substations: showSubstations };
		const thin = (buses: NetworkBus[], kinds?: ReadonlyMap<number, string>) => {
			const kept = busesForLayers(buses, kinds, markers);
			return declutterMarkers ? declutterBuses(kept, { zoom, kinds }) : kept;
		};
		const sets = new Map<string, NetworkBus[]>();
		if (app.studyView) {
			// A study of a generated grid splits its markers by the kinds of the
			// case it was opened on, as that case's own view does.
			const caseId = app.studyView.caseId;
			const kinds = app.localCases.find((c) => c.id === caseId)?.busKinds;
			sets.set('study-buses', thin(app.studyView.network.buses, kinds));
			return sets;
		}
		for (const c of app.cases) if (c.network) sets.set(`buses-${c.id}`, thin(c.network.buses));
		for (const c of app.localCases) {
			if (c.view) sets.set(`local-buses-${c.id}`, thin(c.markerBuses, c.busKinds));
		}
		return sets;
	});
	// The data of each bus layer: its thinned buses, plus the selected bus when
	// thinning (or a line tap's missing marker) left it out, so it keeps its
	// marker and selection ring. The arrays keep their identity until the zoom
	// bucket or the selection changes them, so deck.gl does not rebuild the
	// layer's attributes on every redraw.
	const busMarkers = $derived.by(() => {
		const selected = app.selectedBus;
		const sets = new Map<string, NetworkBus[]>();
		const add = (id: string, all: NetworkBus[], pinned: number | null) => {
			const shown = thinnedMarkers.get(id);
			if (shown) sets.set(id, withBus(shown, all, pinned));
		};
		if (app.studyView) {
			add('study-buses', app.studyView.network.buses, selected);
			return sets;
		}
		for (const c of app.cases) {
			if (c.network)
				add(`buses-${c.id}`, c.network.buses, c.id === app.activeCaseId ? selected : null);
		}
		for (const c of app.localCases) {
			if (c.view)
				add(`local-buses-${c.id}`, c.view.buses, c.id === app.activeLocalId ? selected : null);
		}
		return sets;
	});

	// Layers whose click selects something (a bus or a branch); the overlay-level
	// click handler must not treat those clicks as "empty map" and clear the selection.
	function isSelectableLayer(layerId: string | undefined): boolean {
		return Boolean(
			layerId?.startsWith('study-') ||
			layerId?.startsWith('buses-') ||
			layerId?.startsWith('local-buses-') ||
			layerId?.startsWith('branches-') ||
			layerId?.startsWith('local-branches-') ||
			layerId?.startsWith('multi-buses-') ||
			layerId?.startsWith('multi-edges-') ||
			layerId?.startsWith('water-')
		);
	}

	function displayedGeometry(caseId: string) {
		if (app.studyView) return app.studyView.caseId === caseId ? app.studyView.network : null;
		const local = app.localCases.find((c) => c.id === caseId);
		return app.byId(caseId)?.network ?? local?.view ?? local?.network ?? null;
	}
	const selectedBusCue = $derived.by(() => {
		const busId = app.selectedBus;
		const caseId = app.studyView?.caseId ?? app.active?.id ?? app.activeLocal?.id;
		if (!caseId || busId === null) return null;
		const bus = displayedGeometry(caseId)?.buses.find((b) => b.id === busId);
		return bus
			? { key: `${app.studyView?.id ?? caseId}-${bus.id}`, id: bus.id, lon: bus.lon, lat: bus.lat }
			: null;
	});
	const selectedBranchCue = $derived.by(() => {
		const branchId = app.selectedBranch;
		const caseId = app.studyView?.caseId ?? app.active?.id ?? app.activeLocal?.id;
		if (!caseId || branchId === null) return null;
		const branch = displayedGeometry(caseId)?.branches.find((b) => b.id === branchId);
		const path = branch?.path.filter(([lon, lat]) => Number.isFinite(lon) && Number.isFinite(lat));
		return branch && path && path.length >= 2
			? {
					key: `${app.studyView?.id ?? caseId}-${branch.id}`,
					caseId,
					branchId: branch.id,
					path: unwrapLongitudePath(path)
				}
			: null;
	});

	const transfers = $derived.by(() => {
		const c = diagramCase;
		if (
			!flowDirections ||
			projection !== 'mercator' ||
			!showBranches ||
			ctrl.previewing ||
			dynamicsView ||
			c?.schematic ||
			!c?.solution ||
			c.solving ||
			c.failedCalculation ||
			c.acOpfStopped ||
			(c.solveBackend && c.solveMs == null) ||
			(c.solution.formulation && c.solution.formulation !== c.formulation)
		)
			return [];
		const geometry = displayedGeometry(c.id);
		return geometry
			? transferSegments(geometry, c.solution.flows, isDc(c.formulation), app.selectedBranch)
			: [];
	});
	let transferPath = $state.raw<SVGPathElement>();
	let transferLabel = $state.raw<SVGTextElement>();

	function syncTransfers() {
		const active = map;
		if (!active || !transferPath || !transfers.length) return;
		const { clientWidth, clientHeight } = active.getContainer();
		const { path, label } = projectTransfers(
			transfers,
			(p) => active.project(p),
			active.getCenter().lng,
			clientWidth,
			clientHeight
		);
		transferPath.setAttribute('d', path);
		if (transferLabel) {
			transferLabel.style.display = label ? 'block' : 'none';
			if (label) {
				transferLabel.setAttribute('x', String(label.x));
				transferLabel.setAttribute('y', String(label.y));
			}
		}
	}
	let selectedCueEl = $state.raw<HTMLDivElement | null>(null);
	let selectedBranchCueEl = $state.raw<SVGSVGElement | null>(null);
	let selectedBranchHaloPath = $state.raw<SVGPathElement | null>(null);
	let selectedBranchLinePath = $state.raw<SVGPathElement | null>(null);
	let handledFrameSeq = 0;
	let handledCameraSeq = 0;

	// The selected multiconductor bus and its incident edges, whose per-conductor
	// strands and terminal stack the detail overlay draws in screen space.
	const selectedMultiDetail = $derived.by(() => {
		const c = app.activeMulti;
		const busId = c?.selectedBusId ?? null;
		if (!c?.view || busId === null) return null;
		const bus = c.view.buses.find((b) => b.id === busId);
		if (!bus) return null;
		const edges = c.view.edges.filter((e) => e.from === busId || e.to === busId);
		return { key: `${c.id}-${busId}`, bus, edges };
	});
	let multiDetailEl = $state.raw<SVGSVGElement | null>(null);

	/** The screen point of a coordinate in the world copy nearest the camera.
	 * MapLibre projects a longitude in the copy it names, so a point across the
	 * antimeridian from the camera would land a whole world width away. */
	function projectNear(m: MapLibreMap, [lon, lat]: [number, number]) {
		return m.project([nearestLongitude(lon, m.getCenter().lng), lat]);
	}

	function syncSelectedCue() {
		if (!map || !selectedCueEl || !selectedBusCue) return;
		const point = projectNear(map, [selectedBusCue.lon, selectedBusCue.lat]);
		const { clientWidth, clientHeight } = map.getContainer();
		const inRange =
			point.x >= -40 &&
			point.y >= -40 &&
			point.x <= clientWidth + 40 &&
			point.y <= clientHeight + 40;
		selectedCueEl.style.left = `${point.x}px`;
		selectedCueEl.style.top = `${point.y}px`;
		selectedCueEl.style.display = inRange ? 'block' : 'none';
	}

	function syncSelectedBranchCue() {
		if (
			!map ||
			!selectedBranchCueEl ||
			!selectedBranchHaloPath ||
			!selectedBranchLinePath ||
			!selectedBranchCue
		) {
			return;
		}
		const activeMap = map;
		const { clientWidth, clientHeight } = activeMap.getContainer();
		// The path is unwrapped, so one shift by whole turns moves all of it to
		// the world copy nearest the camera without breaking it at the seam.
		const [lon0] = selectedBranchCue.path[0];
		const shift = nearestLongitude(lon0, activeMap.getCenter().lng) - lon0;
		const points = selectedBranchCue.path
			.map(([lon, lat]) => activeMap.project([lon + shift, lat]))
			.filter((p) => Number.isFinite(p.x) && Number.isFinite(p.y));
		if (clientWidth === 0 || clientHeight === 0 || points.length < 2) {
			selectedBranchCueEl.style.display = 'none';
			return;
		}

		let minX = Infinity;
		let minY = Infinity;
		let maxX = -Infinity;
		let maxY = -Infinity;
		const d = points
			.map((p, i) => {
				minX = Math.min(minX, p.x);
				minY = Math.min(minY, p.y);
				maxX = Math.max(maxX, p.x);
				maxY = Math.max(maxY, p.y);
				return `${i === 0 ? 'M' : 'L'}${p.x.toFixed(1)} ${p.y.toFixed(1)}`;
			})
			.join(' ');
		const inRange =
			maxX >= -CUE_MARGIN_PX &&
			maxY >= -CUE_MARGIN_PX &&
			minX <= clientWidth + CUE_MARGIN_PX &&
			minY <= clientHeight + CUE_MARGIN_PX;

		selectedBranchCueEl.setAttribute('viewBox', `0 0 ${clientWidth} ${clientHeight}`);
		selectedBranchCueEl.style.display = inRange ? 'block' : 'none';
		selectedBranchHaloPath.setAttribute('d', d);
		selectedBranchLinePath.setAttribute('d', d);
	}

	const col = (c: RGBA) => rgbaCss(c);

	/** A small ground symbol centered at (x, y): a short stem into three
	 * shrinking bars, the standard earth glyph. */
	function groundGlyph(x: number, y: number): string {
		return (
			`<g class="mc-ground">` +
			`<line x1="${x}" y1="${y - 4}" x2="${x}" y2="${y}"/>` +
			`<line x1="${x - 5}" y1="${y}" x2="${x + 5}" y2="${y}"/>` +
			`<line x1="${x - 3}" y1="${y + 2.5}" x2="${x + 3}" y2="${y + 2.5}"/>` +
			`<line x1="${x - 1.5}" y1="${y + 5}" x2="${x + 1.5}" y2="${y + 5}"/></g>`
		);
	}

	// Draw the selected bus's terminal-level detail in screen space: each incident
	// edge fans into one strand per conductor (offset perpendicular, colored by
	// phase), and the bus expands a stack of terminal badges with ground markers
	// and attachment squares. Rebuilt per frame from map.project, like the branch
	// cue. Bus ids and terminal names come from the file, so they are escaped.
	function syncMultiDetail() {
		if (!map || !multiDetailEl) return;
		const detail = selectedMultiDetail;
		if (!detail) {
			multiDetailEl.style.display = 'none';
			multiDetailEl.innerHTML = '';
			return;
		}
		const m = map;
		const { clientWidth, clientHeight } = m.getContainer();
		if (clientWidth === 0 || clientHeight === 0) {
			multiDetailEl.style.display = 'none';
			return;
		}
		const { bus, edges } = detail;
		const busPt = projectNear(m, [bus.lon, bus.lat]);

		const STRAND_SPACING = 5;
		let strands = '';
		for (const e of edges) {
			const selectedIsFrom = e.from === bus.id;
			const other = selectedIsFrom ? e.path[e.path.length - 1] : e.path[0];
			const b = projectNear(m, other);
			const dx = b.x - busPt.x;
			const dy = b.y - busPt.y;
			const len = Math.hypot(dx, dy) || 1;
			const px = -dy / len;
			const py = dx / len;
			const n = e.conductors.length || Math.max(e.n_phases, 1);
			for (let i = 0; i < n; i++) {
				const pair = e.conductors[i];
				const term = (selectedIsFrom ? pair?.[0] : pair?.[1]) ?? '';
				const off = (i - (n - 1) / 2) * STRAND_SPACING;
				const ax = (busPt.x + px * off).toFixed(1);
				const ay = (busPt.y + py * off).toFixed(1);
				const bx = (b.x + px * off).toFixed(1);
				const by = (b.y + py * off).toFixed(1);
				strands += `<line x1="${ax}" y1="${ay}" x2="${bx}" y2="${by}" stroke="${col(phaseColor(term, theme))}" stroke-width="2.4" stroke-linecap="round" opacity="0.9"/>`;
			}
		}

		// The terminal stack sits to the right of the bus; a leader connects them.
		const terminals = bus.terminals.slice(0, 12);
		const STACK_DX = 26;
		const STACK_DY = 18;
		const sx = busPt.x + STACK_DX;
		const top = busPt.y - ((terminals.length - 1) / 2) * STACK_DY;
		let stack = `<line class="mc-leader" x1="${busPt.x.toFixed(1)}" y1="${busPt.y.toFixed(1)}" x2="${sx.toFixed(1)}" y2="${busPt.y.toFixed(1)}"/>`;
		const neutral = neutralTerminal(bus.terminals, bus.neutral_terminal);
		terminals.forEach((t, k) => {
			const cy = top + k * STACK_DY;
			const grounded = bus.grounded.includes(t);
			const fill = col(phaseColor(t, theme));
			if (grounded) stack += groundGlyph(sx - 14, cy);
			stack += `<circle class="mc-terminal" cx="${sx.toFixed(1)}" cy="${cy.toFixed(1)}" r="6" fill="${fill}"/>`;
			stack += `<text class="mc-term" x="${(sx + 11).toFixed(1)}" y="${(cy + 3.5).toFixed(1)}">${esc(phaseLabel(t, neutral))}</text>`;
			// Attachment squares for elements landing on this terminal.
			const kinds = [...new Set((bus.terminalAttachments[t] ?? []).map((a) => a.kind))];
			kinds.slice(0, 5).forEach((kind, j) => {
				const bxp = sx + 26 + j * 9;
				stack += `<rect x="${bxp.toFixed(1)}" y="${(cy - 4).toFixed(1)}" width="7" height="7" rx="1.5" fill="${col(attachmentColor(kind))}"><title>${esc(kind)}</title></rect>`;
			});
		});

		multiDetailEl.setAttribute('viewBox', `0 0 ${clientWidth} ${clientHeight}`);
		multiDetailEl.style.display = 'block';
		multiDetailEl.innerHTML = `<g class="mc-strands">${strands}</g><g class="mc-stack">${stack}</g>`;
	}

	// Coalesce cue syncs to one per animation frame: 'move' fires for every
	// camera change (including zooms), and each sync reprojects the whole
	// selected branch path.
	let cueSyncScheduled = false;
	function scheduleCueSync() {
		if (cueSyncScheduled) return;
		cueSyncScheduled = true;
		requestAnimationFrame(() => {
			cueSyncScheduled = false;
			syncSelectedCue();
			syncSelectedBranchCue();
			syncTransfers();
			syncMultiDetail();
		});
	}

	/** Camera framing reserves the dock columns and the active compact drawer. */
	function framePadding(width: number, height: number, kind: 'case' | 'branch') {
		const clearance = kind === 'branch' ? 16 : 28;
		if (panels.compact) {
			return {
				top: panels.top + 8,
				left: 24,
				right: 24,
				bottom: Math.min(
					Math.max(app.sheetInset, app.dockInset) + clearance,
					Math.round(height * 0.6)
				)
			};
		}
		const left = panels.dockWidth('left') + 44;
		const right = panels.dockWidth('right') + 44 + panels.keyInset;
		// Reserve both docks and the map's key. Shrink the margins together only when the
		// remaining map would be narrower than 96 pixels.
		const scale = Math.max(0, Math.min(1, (width - 96) / (left + right)));
		return {
			top: panels.top + 16,
			left: left * scale,
			right: right * scale,
			// The dynamics dock covers the bottom of the map during playback.
			bottom: Math.min(Math.max(80, app.dockInset + clearance), Math.round(height * 0.6))
		};
	}

	function branchBounds(path: [number, number][]): LngLatBoundsLike | null {
		return routeBounds(path);
	}

	function prefersReducedMotion(): boolean {
		return (
			typeof window !== 'undefined' && window.matchMedia('(prefers-reduced-motion: reduce)').matches
		);
	}

	function coarsePointer(): boolean {
		return typeof window !== 'undefined' && window.matchMedia('(pointer: coarse)').matches;
	}

	function focusGeometry(points: [number, number][], settle: () => void): boolean {
		if (!map) return false;
		const bounds = branchBounds(points);
		if (!bounds) return false;
		const { clientWidth, clientHeight } = map.getContainer();
		const camera = map.cameraForBounds(bounds, {
			padding: framePadding(clientWidth, clientHeight, 'branch'),
			maxZoom: Math.min(map.getZoom() + 2, BRANCH_FOCUS_MAX_ZOOM)
		});
		if (!camera?.center) return false;
		map.once('moveend', settle);
		map.easeTo({
			center: camera.center,
			zoom: camera.zoom ?? map.getZoom(),
			duration: prefersReducedMotion() ? 0 : BRANCH_FOCUS_MS,
			easing: (t) => 1 - Math.pow(1 - t, 3)
		});
		return true;
	}

	/** Case owning a picked network layer; null for display-only layers. */
	function caseOf(info: PickingInfo): SolvableCase | null {
		const layerId = info.layer?.id;
		if (!layerId) return null;
		const bundled = layerId.match(/^(?:buses|branches)-(.+)$/);
		if (bundled) return app.byId(bundled[1]);
		const local = layerId.match(/^local-(?:buses|branches)-(.+)$/);
		if (local) return app.localCases.find((c) => c.id === local[1]) ?? null;
		return null;
	}

	/** Escape free text from a dropped file before it goes into tooltip html
	 * (deck.gl renders the html string as innerHTML). */
	const esc = (s: string) =>
		s
			.replace(/&/g, '&amp;')
			.replace(/</g, '&lt;')
			.replace(/>/g, '&gt;')
			.replace(/"/g, '&quot;')
			.replace(/'/g, '&#39;');

	// Track the selected object so scrubbing time updates a stationary tip.
	let waterHover = $state.raw<PickingInfo | null>(null);
	function onWaterHover(info: PickingInfo) {
		waterHover = info.object && info.layer?.id.startsWith('water-') ? info : null;
	}
	const waterTip = $derived.by(() => {
		if (!waterHover || !map || !app.waterEnabled || app.studyView) return null;
		const { object, x, y } = waterHover;
		const layer = waterHover.layer?.id ?? '';
		const node = layer.startsWith('water-nodes-');
		if (node ? !multiBusesVisible : !showBranches) return null;
		const c = app.waterCases.find((w) => layer === (node ? 'water-nodes-' : 'water-links-') + w.id);
		if (!c?.view) return null;
		const tip = node ? waterNodeTip(c, object as WaterNode) : waterLinkTip(c, object as WaterLink);
		const el = map.getContainer();
		const left = x > el.clientWidth / 2;
		const above = y > el.clientHeight - app.dockInset - 110;
		const translate =
			(left ? 'calc(-100% - 10px)' : '10px') + ' ' + (above ? 'calc(-100% - 10px)' : '10px');
		return { ...tip, x, y, translate };
	});

	// Deck anchors the tip at the picked pixel. Place it on the side with
	// room for its contents, taking the visible docks and drawer into account.
	// CSS translate works alongside Deck's transform without measuring the tip.
	function tooltip(info: PickingInfo) {
		const content = tooltipContent(info);
		if (!content || !map) return content;
		const { clientWidth, clientHeight } = map.getContainer();
		const left = info.x - (panels.compact ? 0 : panels.dockWidth('left'));
		const right = clientWidth - info.x - (panels.compact ? 0 : panels.dockWidth('right'));
		const below = clientHeight - info.y - Math.max(app.sheetInset, app.dockInset);
		const horizontal = left > right && right < 280 ? 'calc(-100% - 10px)' : '10px';
		const vertical = info.y - panels.top > below && below < 160 ? 'calc(-100% - 10px)' : '10px';
		const width = Math.max(80, Math.min(260, Math.max(left, right) - 20));
		return {
			...content,
			style: { translate: horizontal + ' ' + vertical, maxWidth: width + 'px' }
		};
	}

	function tooltipContent(info: PickingInfo): { html: string } | null {
		const { object } = info;
		if (!object) return null;
		if (info.layer?.id.startsWith('dyn-') && dynamicsTooltip) return dynamicsTooltip(info);
		if (app.studyView && info.layer?.id.startsWith('study-')) {
			const view = app.studyView.solution;
			const id = Number((object as { id: number }).id);
			if (info.layer.id === 'study-branches') {
				const flow = view?.flows?.find((f) => f.branch === id);
				return {
					html: `<b>Branch ${id}</b><br>Saved state: ${esc(app.studyView.label)}${flow ? `<br>P from ${flow.pf.toFixed(3)} MW<br>Loading ${(100 * flow.loading).toFixed(1)}%` : ''}`
				};
			}
			const p = view?.lmp?.find((v) => v.bus === id),
				v = view?.vm?.find((v) => v.bus === id);
			return {
				html: `<b>Bus ${id}</b><br>Saved state: ${esc(app.studyView.label)}${p ? `<br>Price ${p.value.toFixed(2)} $/MWh` : ''}${v ? `<br>Voltage ${v.value.toFixed(5)} pu` : ''}`
			};
		}
		if (info.layer?.id.startsWith('local-subs-')) {
			// PowerWorld .pwd substation: display data only, position inferred from the diagram.
			// The name is free text from a dropped file, so escape it; the number
			// is coerced before interpolation.
			const s = object as { number: number; name: string };
			const named = s.name ? ` ${esc(s.name)}` : '';
			return {
				html: `<div class="tt"><b>Substation ${Number(s.number)}</b>${named}<br>Approximate position</div>`
			};
		}
		const layerId = info.layer?.id;
		if (layerId?.startsWith('multi-edges-')) {
			const e = object as PlacedMultiEdge;
			const state = e.kind === 'switch' ? (e.closed ? '<br>Closed' : '<br>Open') : '';
			return {
				html: `<div class="tt"><b>${esc(e.kind)} ${esc(e.from)}&#8201;&ndash;&#8201;${esc(e.to)}</b><br>${wiresLabel(e.n_phases, e.conductors.length > e.n_phases)}${state}</div>`
			};
		}
		if (layerId?.startsWith('water-')) return null;
		if (layerId?.startsWith('multi-buses-')) {
			const b = object as PlacedMultiBus;
			const roles = b.attachmentKinds.length ? b.attachmentKinds.join(', ') : 'None';
			return {
				html: `<div class="tt"><b>Bus ${esc(b.id)}</b><br>${b.terminals.length} terminals${b.grounded.length ? `, ${b.grounded.length} grounded` : ''}<br>Load ${quantity(b.load_kw, 'kW')}<br>Generation ${quantity(b.gen_kw, 'kW')}<br>Attachments: ${esc(roles)}</div>`
			};
		}
		const c = caseOf(info);
		const d = c ? display.get(c.id) : undefined;
		if ('path' in object) {
			const b = object as NetworkBranch;

			const r = lineReading(
				b,
				d?.flows.get(b.id),
				isDc(c?.solution?.formulation ?? c?.formulation ?? '')
			);
			const power =
				r.transfer.magnitude === undefined
					? ''
					: '<br>' + esc(r.power.text) + ', ' + esc(r.direction);
			const load = r.load === undefined ? r.loading : r.loading + ' of ' + r.rating.text;
			const mark = c && marks?.caseId === c.id ? drawnMark(marks, b.id) : undefined;
			const change = !mark
				? ''
				: mark.state === 'out'
					? '<br>Out of service'
					: `<br>${marks!.basis === 'estimate' ? 'Estimated change' : 'Change'} ${esc(readable(mark.change, marks!.unit, true).text)}`;
			return {
				html: `<div class="tt"><b>Line ${b.id} (${b.from}&#8201;&ndash;&#8201;${b.to})</b>${power}<br>${esc(load)}${change}</div>`
			};
		}
		// A host's own layer (`extraLayers`) gets no bus tooltip.
		if (typeof (object as Partial<NetworkBus>).demand_mw !== 'number') return null;
		const bus = object as NetworkBus;
		const named = bus.name ? ' ' + esc(bus.name) : '';
		if (!c) {
			return {
				html: `<div class="tt"><b>Bus ${bus.id}</b>${named}<br>Load ${bus.demand_mw.toFixed(0)} MW<br>Generation ${bus.gen_mw.toFixed(0)} MW</div>`
			};
		}
		const price = d?.prices.get(bus.id);
		const scalar = d?.scalar.get(bus.id);
		const sens = d?.mode === 'sens' ? d.sens.get(bus.id) : undefined;
		const preview = d?.mode === 'preview' ? d.preview.get(bus.id) : undefined;
		const delta = caseDeltas(c)[bus.id] ?? 0;
		const loadRow =
			delta === 0
				? `Load ${bus.demand_mw.toFixed(0)} MW`
				: `Load ${(bus.demand_mw + delta).toFixed(0)} MW (${delta > 0 ? '+' : ''}${delta.toFixed(0)})`;
		const sensRow =
			sens === undefined
				? ''
				: `<br>Price change per MW ${sens >= 0 ? '+' : ''}${sens.toExponential(2)}`;
		const previewRow =
			preview === undefined
				? ''
				: `<br>Price change ${preview >= 0 ? '+' : ''}${preview.toExponential(2)} $/MWh`;
		// Demand already has its own row below, so the demand colouring shows the price here alone.
		const scalarRow =
			!d || d.scalarMode === 'price' || d.scalarMode === 'demand'
				? `Price ${price === undefined ? '&mdash;' : priceText(price)} $/MWh`
				: `${d.scalarLabel} ${
						scalar === undefined ? '&mdash;' : displayFmt(d.scalarMode, scalar)
					} ${d.scalarUnit}<br>Price ${price === undefined ? '&mdash;' : priceText(price)} $/MWh`;
		return {
			html: `<div class="tt"><b>Bus ${bus.id}</b>${named}<br>${scalarRow}<br>${loadRow}<br>Generation ${bus.gen_mw.toFixed(0)} MW${sensRow}${previewRow}</div>`
		};
	}

	async function loadMapModules() {
		const [maplibre, deckMap, deckCore, layers, workerUrl] = await Promise.all([
			import('maplibre-gl'),
			import('@deck.gl/maplibre'),
			import('@deck.gl/core'),
			import('@deck.gl/layers'),
			// A package export, not a relative import: its `development`
			// condition keeps the worker's `?worker&url` import out of the dev
			// server's pre-bundle (see maplibre-worker.dev.ts).
			import('@tellegen/svelte/maplibre-worker').then((m) => m.maplibreWorkerUrl())
		]);
		// Bundle the worker with its shared imports and configure it before creating a map.
		maplibre.setWorkerUrl(workerUrl);
		return {
			maplibregl: maplibre,
			MapLibreOverlay: deckMap.MapLibreOverlay,
			horizon: createGlobeHorizon(deckCore.LayerExtension),
			PathLayer: layers.PathLayer,
			ScatterplotLayer: layers.ScatterplotLayer,
			IconLayer: layers.IconLayer
		};
	}

	type MapModules = Awaited<ReturnType<typeof loadMapModules>>;

	// The deck overlay options. interleaved:true renders the network into
	// maplibre's own WebGL2 context instead of a second canvas, so the page
	// holds one GL context rather than two. Safari evicts WebGL contexts under
	// memory and tab pressure, and one context survives that far better; the
	// deck layers also inherit maplibre's 4096 canvas clamp. The basemap
	// writes no depth we can trust (on the globe, deck's sphere and maplibre's
	// disagree near the surface), so the overlay always draws on top, and on
	// the globe the horizon extension hides what lies on the far side.
	function buildOverlay(MapLibreOverlay: MapModules['MapLibreOverlay']): MapLibreOverlay {
		const touch = coarsePointer();
		return new MapLibreOverlay({
			interleaved: true,
			layers: [],
			parameters: {
				depthWriteEnabled: false,
				depthCompare: 'always'
			},
			// a small bus draws ~9px across, well under a fingertip
			pickingRadius: touch ? 12 : 0,
			onClick: (info: PickingInfo) => {
				if (!app.placingId && !app.busPlacement && !isSelectableLayer(info.layer?.id)) onmapclick();
			},
			// a touch tooltip opens under the finger and stays until the next tap
			getTooltip: touch ? undefined : tooltip,
			onHover: touch ? undefined : onWaterHover,
			getCursor: ({ isHovering, isDragging }: CursorState) =>
				app.placingId || app.busPlacement
					? 'crosshair'
					: isDragging
						? 'grabbing'
						: isHovering
							? 'pointer'
							: 'grab'
		});
	}

	// Zen and the phone layout collapse the compact attribution to its (i) button;
	// maplibre opens it once its credits arrive. The button still expands it on
	// demand. Leaving zen restores the open state on a wide screen.
	$effect(() => {
		const collapsed = app.zen || app.compactLayout;
		const attrib = map?.getContainer().querySelector('.maplibregl-ctrl-attrib');
		if (!attrib) return;
		const apply = () => attrib.classList.toggle('maplibregl-compact-show', !collapsed);
		if (attrib.classList.contains('maplibregl-compact')) {
			apply();
			return;
		}
		// maplibre turns compact (and open) when the style's credits first load: collapse then.
		const watch = new MutationObserver(() => {
			if (!attrib.classList.contains('maplibregl-compact')) return;
			watch.disconnect();
			apply();
		});
		watch.observe(attrib, { attributes: true, attributeFilter: ['class'] });
		return () => watch.disconnect();
	});

	function initMap(container: HTMLDivElement) {
		const session = owner;
		// Attachments re-run when state they read changes, so reading the
		// resolved basemap and attribution mode here is what rebuilds the map
		// when those props change. The camera is read once: it is initial.
		const spec = {
			primary: basemapPrimary,
			fallback: basemapFallback,
			hideLabels: basemapHideLabels,
			primaryProvider: basemapPrimaryProvider,
			fallbackProvider: basemapFallbackProvider
		};
		const offline = session.external ? offlineBasemap : undefined;
		const compactAttribution = attribution === 'compact';
		const camera = untrack(() => initialCamera);
		const restoreCamera = hadMap;
		hadMap = true;
		let cleanup = () => {};
		let cancelled = false;
		void loadMapModules()
			.then(({ maplibregl, MapLibreOverlay, horizon, PathLayer, ScatterplotLayer, IconLayer }) => {
				if (cancelled || session !== owner) return;
				layerCtors = { PathLayer, ScatterplotLayer, IconLayer };
				globeHorizon = horizon;
				const m = new maplibregl.Map({
					container,
					style: spec.primary,
					transformRequest: guardMapRequests(
						() => !cancelled && session === owner && session.external
					),
					center: camera.center,
					zoom: camera.zoom,
					bearing: camera.bearing,
					pitch: camera.pitch,
					canvasContextAttributes: { antialias: true },
					attributionControl: session.external ? { compact: compactAttribution } : false
				});
				// `setStyle` (the fallback path included) drops the projection and
				// shows every layer again, so both are re-applied on each load.
				const applyStyleExtras = () => {
					m.setProjection({ type: untrack(() => projection) });
					applyBasemapTuning(m, spec);
				};
				m.on('style.load', applyStyleExtras);
				// With no basemap to show, or none yet after the timeout, the offline one
				// takes its place, once.
				let styleArrived = false;
				let offlineShown = false;
				const showOffline = () => {
					if (!offline || offlineShown || cancelled) return;
					offlineShown = true;
					m.setStyle(offline, { diff: false });
				};
				const onStyleArrived = () => (styleArrived = true);
				m.once('style.load', onStyleArrived);
				const offlineTimer = offline
					? setTimeout(
							() => {
								if (!styleArrived) showOffline();
							},
							untrack(() => basemapTimeoutMs)
						)
					: null;
				const detachFallback = attachBasemapFallback(m, spec, {
					onFallback: (reason) => onBasemapFallback?.(reason),
					onFailure: (reason) => {
						onBasemapError?.(reason);
						if (reason.kind !== 'webgl') showOffline();
					}
				});
				const o = buildOverlay(MapLibreOverlay);
				m.addControl(o);
				m.on('click', (e) => {
					if (app.placingId) onplacecase(e.lngLat.lng, e.lngLat.lat);
					else if (app.busPlacement) placeBusNear(e.point.x, e.point.y);
				});
				m.on('mousemove', (e) => {
					if (app.busPlacement) placementHover = placementBusNear(e.point.x, e.point.y);
				});
				m.on('mouseout', () => (placementHover = null));
				m.addControl(new maplibregl.NavigationControl({ showCompass: false }), 'bottom-right');

				// WebGL resilience on Safari. Two failure modes seen in the wild:
				//   1. The canvas backing store is discarded while the tab is idle or
				//      backgrounded, so the map shows blank until something forces a
				//      redraw. A manual window resize fixes it; do that automatically
				//      when the tab returns to the foreground.
				//   2. The whole GL context is lost under pressure. maplibre rebuilds
				//      its painter on restore but not the deck custom layer (its Deck
				//      still holds the dead context), so a clean remount is simplest:
				//      bump mapGen to tear the map down and build it again.
				const repaint = () => {
					if (cancelled) return;
					m.resize();
					m.triggerRepaint();
				};
				const onVisible = () => {
					if (document.visibilityState === 'visible') repaint();
				};
				const syncCues = () => scheduleCueSync();
				let zoomTimer: ReturnType<typeof setTimeout> | null = null;
				const readZoom = () => {
					if (zoomTimer !== null) {
						clearTimeout(zoomTimer);
						zoomTimer = null;
					}
					markerZoom = declutterZoom(m.getZoom());
				};
				const sampleZoom = () => {
					zoomTimer ??= setTimeout(readZoom, MARKER_ZOOM_SAMPLE_MS);
				};
				readZoom();
				const saveCamera = () => {
					if (cancelled || session !== owner) return;
					const center = m.getCenter();
					app.camera = {
						center: [center.lng, center.lat],
						zoom: m.getZoom(),
						bearing: m.getBearing(),
						pitch: m.getPitch()
					};
				};
				m.on('moveend', saveCamera);
				let rebuildTimer: ReturnType<typeof setTimeout> | null = null;
				const clearRebuild = () => {
					if (rebuildTimer !== null) {
						clearTimeout(rebuildTimer);
						rebuildTimer = null;
					}
				};
				// A rebuilt map that holds a live context for a while proves the GPU
				// recovered, so the rebuild budget is forgiven (see below). Clear that
				// pending forgiveness the moment another loss arrives.
				let stabilizeTimer: ReturnType<typeof setTimeout> | null = null;
				const clearStabilize = () => {
					if (stabilizeTimer !== null) {
						clearTimeout(stabilizeTimer);
						stabilizeTimer = null;
					}
				};
				// At most one rebuild per map instance: the 1500ms timer and
				// webglcontextrestored both call rebuild for a single loss, so guard
				// against counting that loss twice against the budget.
				let rebuilt = false;
				const rebuild = () => {
					clearRebuild();
					if (cancelled || rebuilt) return;
					if (glRebuilds >= 6) {
						app.reportError(
							'the map lost its graphics context repeatedly; reload the page to restore it',
							{ title: 'Map failed to start' }
						);
						return;
					}
					rebuilt = true;
					glRebuilds++;
					mapGen++;
				};
				const onContextLost = () => {
					mountedOverlay = null; // stop the layer effect touching a dead overlay
					clearStabilize(); // a fresh loss is not a stable recovery
					rebuildTimer ??= setTimeout(rebuild, 1500);
				};
				document.addEventListener('visibilitychange', onVisible);
				window.addEventListener('focus', repaint);
				window.addEventListener('pageshow', repaint);
				m.on('webglcontextlost', onContextLost);
				m.on('webglcontextrestored', rebuild);
				// 'move' fires for every camera change, including zooms.
				m.on('load', syncCues);
				m.on('move', syncCues);
				m.on('movestart', () => {
					waterHover = null;
				});
				m.on('resize', syncCues);
				// 'zoom' does not fire while the camera only pans.
				m.on('zoom', sampleZoom);
				m.on('zoomend', readZoom);

				mountedMap = { owner: session, map: m };
				mountedOverlay = o;
				// Assign the teardown before host code runs: if onMapReady throws,
				// the map and its window and document listeners are still released.
				let detachReady: void | (() => void);
				cleanup = () => {
					clearRebuild();
					clearStabilize();
					document.removeEventListener('visibilitychange', onVisible);
					window.removeEventListener('focus', repaint);
					window.removeEventListener('pageshow', repaint);
					m.off('load', syncCues);
					m.off('move', syncCues);
					m.off('resize', syncCues);
					m.off('zoom', sampleZoom);
					m.off('zoomend', readZoom);
					if (zoomTimer !== null) clearTimeout(zoomTimer);
					m.off('style.load', applyStyleExtras);
					m.off('style.load', onStyleArrived);
					if (offlineTimer !== null) clearTimeout(offlineTimer);
					detachFallback();
					detachReady?.();
					app.settleFrame();
					m.remove();
					waterHover = null;
					mountedMap = null;
					mountedOverlay = null;
					lastCaseFit = null;
				};
				detachReady = onMapReady?.(m, o);
				// A view closing onto this map (the diagram, from geographic positions) hands it its
				// camera to continue from.
				const handedOff = app.cameraHandoff;
				app.cameraHandoff = false;
				// Frame the active grid once the map is ready. The initial frame request
				// (from the case load) can fire before the async map import finishes and
				// be lost; re-issuing it here ensures the first view is the active case,
				// not the default world view. A rebuilt map opens at the default view
				// too, so it restores the camera the last map saved.
				if ((restoreCamera || handedOff) && app.camera) m.jumpTo(app.camera);
				else if (!app.cameraRequest || app.cameraSeq === handledCameraSeq)
					app.requestFrame(
						app.activeCaseId ?? app.activeLocalId ?? app.activeMultiId ?? app.activeWaterId ?? 'all'
					);
				if (mapGen > 0) {
					// This is a rebuilt map. Once it has held a live context without
					// another loss, zero the budget so the cap only ever catches a tight
					// loss loop, not recoveries spread across a long session.
					stabilizeTimer = setTimeout(() => {
						glRebuilds = 0;
						stabilizeTimer = null;
					}, 10000);
				}
			})
			.catch((e) => {
				if (!cancelled)
					app.reportError(e, {
						title: 'Map failed to start',
						message: `map failed to load: ${e instanceof Error ? e.message : e}`
					});
			});
		return () => {
			cancelled = true;
			cleanup();
		};
	}

	// A projection change applies at once when the style is ready. While a
	// style is still loading (the first paint, or just after a basemap switch)
	// MapLibre throws, and the `style.load` handler above applies it instead.
	$effect(() => {
		const type = projection;
		const m = map;
		if (!m) return;
		try {
			m.setProjection({ type });
		} catch {
			// style not loaded yet; applyStyleExtras runs on style.load
		}
	});

	// Sync deck.gl layers with app state. New layer instances diff cheaply;
	// updateTriggers tell deck.gl when accessor outputs changed. Host layers
	// (`extraLayers`) draw after tellegen's own at both exits.
	//
	// Stored routes keep longitudes in [-180, 180], so a route across the
	// antimeridian is unwrapped before drawing and each segment takes the
	// short way. On the globe deck.gl ignores `wrapLongitude` and needs the
	// unwrapped path itself; on the flat map `wrapLongitude` cuts the path at
	// ±180 so both halves draw in every world copy.
	const waterViews = $derived.by(() => {
		const views = new Map<string, ReturnType<typeof waterMapDetail>>();
		for (const c of app.waterEnabled ? app.waterCases : []) {
			if (!c.view) continue;
			const active = c.id === app.activeWaterId;
			views.set(
				c.id,
				waterMapDetail(
					c.view,
					markerZoom,
					active ? c.selectedNodeId : null,
					active ? c.selectedLinkId : null
				)
			);
		}
		return views;
	});

	// Change ink for the active network: a panel's marks or the selection's
	// demand response. See network-marks.ts.
	const marks = $derived(dynamicsView || !showBranches ? null : ctrl.networkMarks);

	// Channel and fill (channels.ts). Channels open as the view closes in on a
	// network: the scale follows the zoom the markers are thinned at.
	const spans = new WeakMap<readonly NetworkBranch[], number>();
	function channelScaleFor(branches: readonly NetworkBranch[]): number {
		let span = spans.get(branches);
		if (span === undefined) spans.set(branches, (span = medianSpan(branches)));
		return channelScale(markerZoom, span);
	}
	/** A selected line is never thinner than this on screen, so the selection
	 * blue reads. */
	const SELECTED_MIN = 3;
	/** Each case's rating edits, in MW from the stated rating. */
	const ratingEdits = $derived(
		new Map([...app.cases, ...app.localCases].map((c) => [c.id, caseRatings(c)]))
	);
	/** A line's rating in force: the stated rating plus the case's edit. The
	 * channel follows it, as the solved loading does. */
	const ratingOf = (caseId: string, b: NetworkBranch) =>
		b.rate_mw + (ratingEdits.get(caseId)?.[b.id] ?? 0);
	/** The width a line's fill draws at, before the layer's `widthScale`. A
	 * line with a channel fills it by `loading`; one without keeps the same
	 * stroke on screen at every scale. */
	function plainFill(rating: number, b: NetworkBranch, loading: number, scale: number) {
		const channel = b.status === 1 ? channelWidth(rating) : 0;
		return channel ? fillWidth(channel, loading) : fillWidth(0, loading) / scale;
	}
	/** The fill of a line in a case: its solved loading, or the lesser of that
	 * and the loading a mark gives the line, so the mark's ink shows beside the
	 * fill as the part that would be added or freed. */
	function drawnFill(
		caseId: string,
		b: NetworkBranch,
		loading: number,
		selected: boolean,
		scale: number
	) {
		const rating = ratingOf(caseId, b);
		const mark = marks?.caseId === caseId ? drawnMark(marks, b.id) : undefined;
		const after = mark ? loadingAfter(mark, loading, rating) : loading;
		const width = plainFill(rating, b, Math.min(loading, after), scale);
		return selected ? Math.max(width, SELECTED_MIN / scale) : width;
	}
	/** The fill's colour. A line a mark takes out of service draws no fill. */
	function fillColor(caseId: string, b: NetworkBranch, loading: number): RGBA {
		const out = marks?.caseId === caseId && marks.branches.get(b.id)?.state === 'out';
		return out ? [0, 0, 0, 0] : branchColor(loading, b.status === 1);
	}
	const channelLayers = $derived.by((): Layer[] => {
		if (!overlay || !layerCtors) return [];
		const { PathLayer } = layerCtors;
		const track = CHANNEL_TRACK[theme];
		const sets: [string, readonly NetworkBranch[]][] = [];
		if (app.studyView) sets.push(['study', app.studyView.network.branches]);
		else {
			// A case has no channels until its solve returns: nothing fills them
			// yet. Dynamics draws the active local case's lines neutral.
			for (const c of app.cases)
				if (c.network && display.get(c.id)) sets.push([c.id, c.network.branches]);
			for (const c of app.localCases)
				if (c.view && display.get(c.id) && !(dynamicsView && c.id === app.activeLocalId))
					sets.push([c.id, c.view.branches]);
		}
		return sets.map(
			([id, branches]) =>
				new PathLayer<NetworkBranch>({
					id: `channels-${id}`,
					visible: showBranches,
					data: branches as NetworkBranch[],
					getPath: (b) => unwrapLongitudePath(b.path),
					wrapLongitude: true,
					getColor: (b) => (b.status === 1 ? track : [0, 0, 0, 0]),
					getWidth: (b) => channelWidth(ratingOf(id, b)),
					widthUnits: 'pixels',
					widthScale: channelScaleFor(branches),
					capRounded: true,
					jointRounded: true,
					pickable: false,
					updateTriggers: { getColor: [theme], getWidth: [ratingEdits.get(id)] }
				})
		);
	});

	const baseLayers = $derived.by((): Layer[] => {
		if (!overlay || !layerCtors) return [];
		const { PathLayer, ScatterplotLayer, IconLayer } = layerCtors;
		const layers: Layer[] = [];
		const marker = busMarkerRadius(app.busSizing);
		const busScale = phoneBusScale;
		const study = app.studyView;
		if (study) {
			const s = study.solution;
			const mode = app.displayMode;
			const series =
				mode === 'demand'
					? study.network.buses.map((b) => ({ bus: b.id, value: b.demand_mw }))
					: mode === 'angle'
						? (s?.va ?? [])
						: mode === 'voltage'
							? (s?.vm ??
								(s?.w ?? []).map((v) => ({
									...v,
									value: Math.sqrt(Math.max(0, v.value))
								})))
							: (s?.lmp ?? []);
			const values = new Map(series.map((v) => [v.bus, v.value]));
			const domain = scalarDomain(
				mode,
				series.map((v) => v.value)
			);
			const flows = new Map((s?.flows ?? []).map((f) => [f.branch, f.loading]));
			const studyScale = channelScaleFor(study.network.branches);
			layers.push(
				new PathLayer<NetworkBranch>({
					id: 'study-branches',
					visible: showBranches,
					data: study.network.branches,
					getPath: (b) => unwrapLongitudePath(b.path),
					wrapLongitude: true,
					getColor: (b) => branchColor(flows.get(b.id) ?? 0, b.status === 1),
					getWidth: (b) => plainFill(b.rate_mw, b, flows.get(b.id) ?? 0, studyScale),
					widthUnits: 'pixels',
					widthScale: studyScale,
					widthMinPixels: FILL_MIN,
					pickable: true,
					onClick: (info: PickingInfo) => {
						const branch = info.object as NetworkBranch | undefined;
						if (!branch) return false;
						app.selectedBus = null;
						app.selectedBranch = branch.id;
						return true;
					},
					updateTriggers: { getColor: [study], getWidth: [study, studyScale] }
				}),
				new ScatterplotLayer<NetworkBus>({
					id: 'study-buses',
					visible: busesVisible,
					data: busMarkers.get('study-buses') ?? study.network.buses,
					getPosition: (b) => [b.lon, b.lat],
					getRadius: (b) => marker.radius(Math.max(b.demand_mw, b.gen_mw)),
					radiusUnits: marker.radiusUnits,
					radiusMinPixels: marker.radiusMinPixels,
					radiusMaxPixels: marker.radiusMaxPixels,
					radiusScale: busScale,
					getFillColor: (b) => {
						const value = values.get(b.id);
						return value === undefined || !Number.isFinite(value)
							? palette.grey
							: scalarColor(
									mode,
									(value - domain.lo) / Math.max(domain.hi - domain.lo, 1e-12),
									theme
								);
					},
					pickable: true,
					stroked: true,
					getLineColor: palette.outline,
					lineWidthUnits: 'pixels',
					onClick: (info: PickingInfo) => {
						const bus = info.object as NetworkBus | undefined;
						if (!bus) return false;
						app.selectedBranch = null;
						app.selectedBus = bus.id;
						return true;
					},
					updateTriggers: { getFillColor: [study, mode, theme], getRadius: [app.busSizing] }
				})
			);
			return layers;
		}
		for (const c of app.cases) {
			if (!c.network) continue;
			const d = display.get(c.id);
			// Before a solve there is no channel to fill: lines keep a plain stroke.
			const scale = d ? channelScaleFor(c.network.branches) : 1;
			const picked = (b: NetworkBranch) => c.id === app.activeCaseId && b.id === app.selectedBranch;
			layers.push(
				new PathLayer<NetworkBranch>({
					id: `branches-${c.id}`,
					visible: showBranches,
					data: c.network.branches,
					getPath: (b) => unwrapLongitudePath(b.path),
					wrapLongitude: true,
					// The selected branch draws in the selection blue of the bus halo cue,
					// wider, so the price-rating source line reads at a glance.
					getColor: (b) =>
						picked(b) ? palette.selected : fillColor(c.id, b, d?.flows.get(b.id)?.loading ?? 0),
					getWidth: (b) =>
						d
							? drawnFill(c.id, b, d.flows.get(b.id)?.loading ?? 0, picked(b), scale)
							: Math.max(fillWidth(0, 0), picked(b) ? SELECTED_MIN : 0),
					widthUnits: 'pixels',
					widthScale: scale,
					widthMinPixels: FILL_MIN,
					capRounded: true,
					jointRounded: true,
					miterLimit: 2,
					pickable: true,
					autoHighlight: true,
					highlightColor: palette.highlight,
					onClick: (info: PickingInfo) => {
						const branch = info.object as NetworkBranch | undefined;
						if (!branch || !onbranchclick) return false;
						onbranchclick(c.id, branch.id);
						return true;
					},
					updateTriggers: {
						getColor: [display, app.selectedBranch, app.activeCaseId, theme, marks],
						getWidth: [display, app.selectedBranch, app.activeCaseId, marks, scale, ratingEdits]
					}
				}),
				new ScatterplotLayer<NetworkBus>({
					id: `buses-${c.id}`,
					visible: busesVisible,
					data: busMarkers.get(`buses-${c.id}`) ?? c.network.buses,
					getPosition: (b) => [b.lon, b.lat],
					getRadius: (b) => marker.radius(Math.max(b.demand_mw, b.gen_mw)),
					radiusUnits: marker.radiusUnits,
					radiusMinPixels: marker.radiusMinPixels,
					radiusMaxPixels: marker.radiusMaxPixels,
					radiusScale: busScale,
					getFillColor: busFill(c.id),
					stroked: true,
					billboard: true,
					getLineColor: (b) =>
						c.id === app.activeCaseId && b.id === app.selectedBus
							? palette.selected
							: palette.outline,
					getLineWidth: (b) => (c.id === app.activeCaseId && b.id === app.selectedBus ? 2.5 : 1),
					lineWidthUnits: 'pixels',
					pickable: true,
					autoHighlight: true,
					highlightColor: palette.highlightSoft,
					onClick: (info: PickingInfo) => {
						const bus = info.object as NetworkBus | undefined;
						if (!bus) return false;
						if (!app.busPlacement) onbusclick(c.id, bus.id);
						return true;
					},
					updateTriggers: {
						getRadius: [app.busSizing],
						getFillColor: [display, theme],
						getLineColor: [app.selectedBus, app.activeCaseId, theme],
						getLineWidth: [app.selectedBus, app.activeCaseId]
					}
				})
			);
		}
		// Local cases are grey until the browser solve returns. A .pwd display
		// file contributes substation points only, in a cooler slate so they
		// read as diagram derived positions. A generated grid's line taps draw
		// no marker, as their lines show them, unless one is the selected bus
		// (see busMarkers).
		for (const c of app.localCases) {
			if (c.view) {
				// Dynamics draws its own buses; lines stay neutral, not coloured
				// by the steady-state loading.
				const d = c.id === app.activeLocalId && dynamicsView ? undefined : display.get(c.id);
				const scale = d ? channelScaleFor(c.view.branches) : 1;
				layers.push(
					new PathLayer<NetworkBranch>({
						id: `local-branches-${c.id}`,
						visible: showBranches,
						data: c.view.branches,
						getPath: (b) => unwrapLongitudePath(b.path),
						wrapLongitude: true,
						getColor: (b) =>
							c.id === app.activeLocalId && b.id === app.selectedBranch
								? palette.selected
								: d
									? fillColor(c.id, b, d.flows.get(b.id)?.loading ?? 0)
									: palette.greyLine,
						getWidth: (b) =>
							d
								? drawnFill(
										c.id,
										b,
										d.flows.get(b.id)?.loading ?? 0,
										c.id === app.activeLocalId && b.id === app.selectedBranch,
										scale
									)
								: c.id === app.activeLocalId && b.id === app.selectedBranch
									? SELECTED_MIN
									: 1.5,
						widthUnits: 'pixels',
						widthScale: scale,
						widthMinPixels: 1.2,
						capRounded: true,
						jointRounded: true,
						miterLimit: 2,
						pickable: true,
						autoHighlight: true,
						highlightColor: palette.highlight,
						onClick: (info: PickingInfo) => {
							const branch = info.object as NetworkBranch | undefined;
							if (!branch || !onlocalbranchclick) return false;
							onlocalbranchclick(c.id, branch.id);
							return true;
						},
						updateTriggers: {
							getColor: [
								display,
								app.selectedBranch,
								app.activeLocalId,
								theme,
								dynamicsView,
								marks
							],
							getWidth: [
								display,
								app.selectedBranch,
								app.activeLocalId,
								dynamicsView,
								marks,
								scale,
								ratingEdits
							]
						}
					}),
					new ScatterplotLayer<NetworkBus>({
						id: `local-buses-${c.id}`,
						visible: busesVisible,
						data: busMarkers.get(`local-buses-${c.id}`) ?? c.markerBuses,
						getPosition: (b) => [b.lon, b.lat],
						getRadius: (b) => marker.radius(Math.max(b.demand_mw, b.gen_mw)),
						radiusUnits: marker.radiusUnits,
						radiusMinPixels: marker.radiusMinPixels,
						radiusMaxPixels: marker.radiusMaxPixels,
						radiusScale: busScale,
						getFillColor: d ? busFill(c.id) : palette.grey,
						stroked: true,
						billboard: true,
						getLineColor: (b) =>
							c.id === app.activeLocalId && b.id === app.selectedBus
								? palette.selected
								: palette.outline,
						getLineWidth: (b) => (c.id === app.activeLocalId && b.id === app.selectedBus ? 2.5 : 1),
						lineWidthUnits: 'pixels',
						pickable: true,
						autoHighlight: true,
						highlightColor: palette.highlightSoft,
						onClick: (info: PickingInfo) => {
							const bus = info.object as NetworkBus | undefined;
							if (!bus) return false;
							// The map's click handler places at the nearest bus.
							if (!app.busPlacement) onlocalbusclick(c.id, bus.id);
							return true;
						},
						updateTriggers: {
							getRadius: [app.busSizing],
							getFillColor: [display, theme],
							getLineColor: [app.selectedBus, app.activeLocalId, theme],
							getLineWidth: [app.selectedBus, app.activeLocalId]
						}
					})
				);
			}
			if (c.substations) {
				layers.push(
					new ScatterplotLayer<{
						number: number;
						name: string;
						lon: number;
						lat: number;
					}>({
						id: `local-subs-${c.id}`,
						visible: substationPointsVisible,
						data: c.substations.points,
						getPosition: (s) => [s.lon, s.lat],
						getRadius: 5,
						radiusUnits: 'pixels',
						radiusMinPixels: 3,
						getFillColor: palette.substation,
						stroked: true,
						billboard: true,
						getLineColor: palette.substationLine,
						getLineWidth: 1,
						lineWidthUnits: 'pixels',
						pickable: true,
						autoHighlight: true,
						highlightColor: palette.highlightSoft
					})
				);
			}
		}
		// Multiconductor cases (viewing only): the bus graph with edges styled by
		// kind and buses badged by attachment role. Selecting a bus fans its
		// incident conductors and expands its terminal stack in the SVG overlay.
		for (const c of app.multiCases) {
			if (c.coordsKind !== 'geographic' || !c.view) continue;
			const selectedId = c.id === app.activeMultiId ? c.selectedBusId : null;
			const selectedEdgeId = c.id === app.activeMultiId ? c.selectedEdgeId : null;
			layers.push(
				new PathLayer<PlacedMultiEdge>({
					id: `multi-edges-${c.id}`,
					visible: showBranches,
					data: c.view.edges,
					getPath: (e) => unwrapLongitudePath(e.path),
					wrapLongitude: true,
					// The selected edge draws in the selection blue of the branch cue,
					// wider, so its panel detail has an obvious source on the map.
					getColor: (e) =>
						e.id === selectedEdgeId ? [39, 71, 184, 255] : edgeColor(e.kind, e.closed),
					getWidth: (e) => edgeWidth(e.kind, e.n_phases) + (e.id === selectedEdgeId ? 2 : 0),
					widthUnits: 'pixels',
					widthMinPixels: 1.2,
					capRounded: true,
					jointRounded: true,
					miterLimit: 2,
					pickable: true,
					autoHighlight: true,
					highlightColor: palette.highlight,
					onClick: (info: PickingInfo) => {
						const e = info.object as PlacedMultiEdge | undefined;
						if (!e || !onmultiedgeclick) return false;
						onmultiedgeclick(c.id, e.id);
						return true;
					},
					updateTriggers: {
						getColor: [selectedEdgeId],
						getWidth: [selectedEdgeId]
					}
				}),
				// The IEC two-circle symbol at each transformer midpoint, rotated into
				// the edge bearing. Not pickable: hover and click fall through to the
				// transformer edge beneath it.
				new IconLayer<TransformerMark>({
					id: `multi-xfmr-${c.id}`,
					visible: showBranches,
					data: transformerMarks(c.view.edges),
					// deck.gl makes a texture from any image, canvas included, but types
					// iconAtlas as a URL or a Texture.
					iconAtlas: transformerIconAtlas() as unknown as IconLayerProps['iconAtlas'],
					iconMapping: transformerIconMapping,
					getIcon: () => TRANSFORMER_ICON,
					getPosition: (m) => m.position,
					getAngle: (m) => m.angle,
					billboard: false,
					getSize: 16,
					sizeUnits: 'pixels',
					getColor: (m) =>
						m.id === selectedEdgeId ? [39, 71, 184, 255] : edgeColor('transformer', true),
					pickable: false,
					updateTriggers: {
						getColor: [selectedEdgeId]
					}
				}),
				new ScatterplotLayer<PlacedMultiBus>({
					id: `multi-buses-${c.id}`,
					visible: multiBusesVisible,
					data: c.view.buses,
					getPosition: (b) => [b.lon, b.lat],
					getRadius: (b) => busRadiusFor(app.busSizing, Math.max(b.load_kw, b.gen_kw)),
					radiusUnits: 'pixels',
					radiusMinPixels: 3,
					getFillColor: (b) => multiBusFill(b),
					stroked: true,
					billboard: true,
					getLineColor: (b) =>
						selectedId === b.id
							? palette.selected
							: b.has_source
								? [63, 111, 187, 220]
								: palette.outlineStrong,
					getLineWidth: (b) => (selectedId === b.id ? 2.5 : b.has_source ? 2 : 1),
					lineWidthUnits: 'pixels',
					pickable: true,
					autoHighlight: true,
					highlightColor: palette.highlightSoft,
					onClick: (info: PickingInfo) => {
						const bus = info.object as PlacedMultiBus | undefined;
						if (!bus) return false;
						onmultibusclick(c.id, bus.id);
						return true;
					},
					updateTriggers: {
						getRadius: [app.busSizing],
						getLineColor: [selectedId, theme],
						getLineWidth: [selectedId]
					}
				})
			);
		}
		// Water networks (experimental): links styled by kind, nodes by kind.
		// Turning Experimental off hides open water cases with the rest.
		for (const c of app.waterEnabled ? app.waterCases : []) {
			const view = waterViews.get(c.id);
			if (!view) continue;
			const active = c.id === app.activeWaterId;
			// The shown instant of a simulation colours the nodes by pressure and
			// sizes the links by flow; links without flow fade.
			const shown = waterShown(c);
			const selectedNode = active ? c.selectedNodeId : null;
			const selectedLink = active ? c.selectedLinkId : null;
			layers.push(
				new PathLayer<PlacedWaterLink>({
					id: `water-links-${c.id}`,
					visible: showBranches,
					data: view.links,
					getPath: (l) => unwrapLongitudePath(l.path),
					wrapLongitude: true,
					getColor: (l) =>
						l.id === selectedLink
							? [39, 71, 184, 255]
							: waterLinkColor(l.kind, shown ? Math.abs(shown.flow(l.id)) < NO_FLOW : l.closed),
					getWidth: (l) =>
						(shown ? 1.5 + 5 * shown.flowShare(l.id) : l.kind === 'pipe' ? 2 : 4) +
						(l.kind === 'pipe' ? 0 : 1.5) +
						(l.id === selectedLink ? 2 : 0),
					widthUnits: 'pixels',
					widthMinPixels: 1.2,
					capRounded: true,
					jointRounded: true,
					miterLimit: 2,
					pickable: true,
					autoHighlight: true,
					highlightColor: palette.highlight,
					onClick: (info: PickingInfo) => {
						const l = info.object as PlacedWaterLink | undefined;
						if (!l) return false;
						ctrl.water.selectLink(c.id, l.id);
						return true;
					},
					updateTriggers: {
						getColor: [selectedLink, shown?.key],
						getWidth: [selectedLink, shown?.key]
					}
				}),
				new ScatterplotLayer<PlacedWaterNode>({
					id: `water-nodes-${c.id}`,
					visible: multiBusesVisible,
					data: view.nodes,
					getPosition: (n) => [n.lon, n.lat],
					// Junctions grow with results so their pressure colour reads.
					getRadius: (n) => (n.kind === 'junction' ? (shown ? 4.5 : 3) : 7),
					radiusUnits: 'pixels',
					radiusMinPixels: 2.5,
					getFillColor: (n) =>
						shown && n.kind === 'junction'
							? shown.pressureColor(n.id, n.elevation)
							: (WATER_NODE_FILL[n.kind] ?? WATER_NODE_FILL.junction!),
					stroked: true,
					billboard: true,
					getLineColor: (n) => (n.id === selectedNode ? palette.selected : palette.outlineStrong),
					getLineWidth: (n) => (n.id === selectedNode ? 2.5 : 1),
					lineWidthUnits: 'pixels',
					pickable: true,
					autoHighlight: true,
					highlightColor: palette.highlightSoft,
					onClick: (info: PickingInfo) => {
						const n = info.object as PlacedWaterNode | undefined;
						if (!n) return false;
						ctrl.water.selectNode(c.id, n.id);
						return true;
					},
					updateTriggers: {
						getRadius: [!!shown],
						getFillColor: [shown?.key],
						getLineColor: [selectedNode, theme],
						getLineWidth: [selectedNode]
					}
				})
			);
		}
		return layers;
	});

	const markedLayers = $derived.by(() => {
		const geometry = marks && displayedGeometry(marks.caseId);
		if (!marks || !geometry || !layerCtors) return { under: [], over: [] };
		const flows = display.get(marks.caseId)?.flows;
		const edits = ratingEdits.get(marks.caseId);
		return markLayers(layerCtors, marks, geometry, theme, {
			loading: (branch) => flows?.get(branch)?.loading ?? 0,
			rating: (b) => b.rate_mw + (edits?.[b.id] ?? 0),
			scale: channelScaleFor(geometry.branches)
		});
	});
	// The overlay gets tellegen's layers, the dynamics playback layers (a
	// frame of playback recreates only those) and the host's layers last.
	$effect(() => {
		if (!overlay) return;
		// During playback the dynamics layer draws the buses: the static bus
		// colours (price, demand) would read as voltages.
		// In Dynamics mode the steady-state dispatch markers of the case with
		// dynamic data stay off, before a run too.
		const hidden = dynamicsView ? `local-buses-${app.activeLocalId}` : null;
		const base = dynamicsLayers.length
			? baseLayers.filter((l) => !l.id.startsWith('local-buses-'))
			: hidden
				? baseLayers.filter((l) => l.id !== hidden)
				: baseLayers;
		overlay.setProps({
			layers: withGlobeHorizon(
				[
					...channelLayers,
					...markedLayers.under,
					...base,
					...markedLayers.over,
					...dynamicsLayers,
					...extraLayers,
					...placementLayers
				],
				globeHorizon
			)
		});
	});

	$effect(() => {
		if (!map) return;
		map.getCanvas().style.cursor = app.placingId || app.busPlacement ? 'crosshair' : '';
	});

	// Bus placement: the bus nearest the pointer within reach is ringed, and a
	// click or tap places at it.
	let placementHover = $state.raw<NetworkBus | null>(null);
	$effect(() => {
		if (!app.busPlacement) placementHover = null;
	});
	function placementBusNear(x: number, y: number): NetworkBus | null {
		const request = app.busPlacement;
		const m = map;
		if (!request || !m) return null;
		const c =
			app.localCases.find((l) => l.id === request.caseId) ??
			app.cases.find((l) => l.id === request.caseId);
		const buses = c?.network?.buses ?? [];
		const { width, height } = m.getCanvas().getBoundingClientRect();
		const radius = coarsePointer() ? BUS_PLACEMENT_RADIUS.coarse : BUS_PLACEMENT_RADIUS.fine;
		return nearestWithin(
			buses,
			(bus) => {
				if (!Number.isFinite(bus.lon) || !Number.isFinite(bus.lat)) return null;
				const p = m.project([bus.lon, bus.lat]);
				return p.x < -radius || p.y < -radius || p.x > width + radius || p.y > height + radius
					? null
					: [p.x, p.y];
			},
			x,
			y,
			radius
		);
	}
	function placeBusNear(x: number, y: number) {
		const request = app.busPlacement;
		const bus = placementBusNear(x, y);
		if (!request || !bus) return;
		app.busPlacement = null;
		request.place(bus.id);
	}
	const placementLayers = $derived.by((): Layer[] => {
		if (!layerCtors || !app.busPlacement || !placementHover) return [];
		const bus = placementHover;
		return [
			new layerCtors.ScatterplotLayer<NetworkBus>({
				id: 'bus-placement-hover',
				data: [bus],
				getPosition: (b) => [b.lon, b.lat],
				getRadius: 11,
				radiusUnits: 'pixels',
				filled: true,
				getFillColor: [...palette.selected.slice(0, 3), 60] as RGBA,
				stroked: true,
				getLineColor: palette.selected,
				lineWidthUnits: 'pixels',
				getLineWidth: 2.5,
				updateTriggers: { getFillColor: theme, getLineColor: theme }
			})
		];
	});

	$effect(() => {
		if (!map) return;
		void mapGen;
		void selectedBusCue?.key;
		void selectedBranchCue?.key;
		void transfers;
		void selectedMultiDetail?.key;
		void tick().then(scheduleCueSync);
	});

	// Pan the selected bus into the band the sheet leaves. The delay outlasts the
	// sheet's snap transition; sheetInset is read inside the timeout so the effect
	// does not re-run (and re-pan) on every frame of a sheet drag.
	$effect(() => {
		const cue = selectedBusCue;
		if (!map || !cue || !app.compactLayout || app.studyView) return;
		void cue.key;
		const m = map;
		const timer = setTimeout(() => {
			if (m !== map) return;
			const { clientHeight } = m.getContainer();
			const y = m.project([cue.lon, cue.lat]).y;
			const floor = clientHeight - app.sheetInset - CUE_MARGIN_PX;
			const ceiling = 104;
			const dy = y > floor ? y - floor : y < ceiling ? y - ceiling : 0;
			if (dy !== 0) m.panBy([0, dy], { duration: prefersReducedMotion() ? 0 : 320 });
		}, 340);
		return () => clearTimeout(timer);
	});

	function boundsFor(target: string): LngLatBoundsLike | null {
		if (app.studyView) return foldMapBounds(app.studyView.network.buses.map((b) => [b.lon, b.lat]));
		const points: [number, number][] = [];
		const fold = (pts: { lon: number; lat: number }[]) => {
			for (const b of pts) points.push([b.lon, b.lat]);
		};
		for (const c of app.cases) {
			if (!c.network || (target !== 'all' && c.id !== target)) continue;
			fold(c.network.buses);
		}
		for (const c of app.localCases) {
			if (target !== 'all' && c.id !== target) continue;
			if (c.view) fold(c.view.buses);
			if (c.substations) fold(c.substations.points);
		}
		for (const c of app.multiCases) {
			if (c.coordsKind !== 'geographic') continue;
			if (target !== 'all' && c.id !== target) continue;
			if (c.view) fold(c.view.buses);
		}
		for (const c of app.waterEnabled ? app.waterCases : []) {
			if (target !== 'all' && c.id !== target) continue;
			if (c.view) {
				fold(c.view.nodes);
				for (const { path } of c.view.links) {
					for (let i = 1; i + 1 < path.length; i++) points.push(path[i]!);
				}
			}
		}
		return foldMapBounds(points);
	}

	$effect(() => {
		const seq = app.cameraSeq;
		const snapshot = app.cameraRequest;
		if (
			diagramNetwork ||
			schematicCase ||
			txCase ||
			waterDiagramCase ||
			!map ||
			!snapshot ||
			seq === handledCameraSeq
		)
			return;
		handledCameraSeq = seq;
		handledFrameSeq = app.frameSeq;
		map.jumpTo(snapshot);
	});

	// Fly to whatever the header, the initial load, or a branch selection asked
	// for, and settle the request's promise once the camera lands so callers can
	// defer heavy work past the animation. A branch request waits (unhandled)
	// until its cue exists; anything unframeable settles immediately.
	$effect(() => {
		const seq = app.frameSeq;
		if (
			diagramNetwork ||
			schematicCase ||
			txCase ||
			waterDiagramCase ||
			!map ||
			seq === handledFrameSeq
		)
			return;
		const m = map;
		const target = app.frameTarget;
		const settle = () => app.settleFrame();
		if (typeof target === 'object') {
			const geometry = displayedGeometry(target.caseId);
			const bus =
				'busId' in target ? geometry?.buses.find((b) => b.id === target.busId) : undefined;
			const branch =
				'branchId' in target ? geometry?.branches.find((b) => b.id === target.branchId) : undefined;
			handledFrameSeq = seq;
			const points: [number, number][] = bus ? [[bus.lon, bus.lat]] : (branch?.path ?? []);
			if (!focusGeometry(points, settle)) settle();
			return;
		}
		handledFrameSeq = seq;
		const bounds = boundsFor(target);
		if (!bounds) {
			settle();
			return;
		}
		const { clientWidth: w, clientHeight: h } = m.getContainer();
		m.once('moveend', settle);
		const water =
			app.waterEnabled &&
			app.waterCases.some((c) => (target === 'all' || c.id === target) && c.view);
		m.fitBounds(bounds, {
			padding: framePadding(w, h, 'case'),
			duration:
				prefersReducedMotion() ||
				(water && app.waterCases.some((c) => c.view && denseWater(c.view)))
					? 0
					: 1400
		});
		lastCaseFit = { target, inset: untrack(() => app.sheetInset) };
	});

	// On a phone the sheet covers the lower part of the map. When it opens or
	// closes, a case the reader has not moved since it was framed is framed
	// again for the space now free, so a closed sheet leaves no empty band.
	let lastCaseFit: { target: string; inset: number } | null = null;
	$effect(() => {
		const m = map;
		if (!m) return;
		const forget = (event: { originalEvent?: unknown }) => {
			if (event.originalEvent) lastCaseFit = null;
		};
		m.on('movestart', forget);
		return () => {
			m.off('movestart', forget);
		};
	});
	$effect(() => {
		const inset = app.sheetInset;
		const m = map;
		if (!m || !panels.compact) return;
		// Wait for the sheet to settle, so a drag reframes once, not every frame.
		const timer = setTimeout(
			() =>
				untrack(() => {
					if (m !== map) return;
					const fit = lastCaseFit;
					if (!fit || Math.abs(inset - fit.inset) < 40 || selectedBusCue || selectedBranchCue)
						return;
					const bounds = boundsFor(fit.target);
					if (!bounds) return;
					fit.inset = inset;
					const { clientWidth: w, clientHeight: h } = m.getContainer();
					m.fitBounds(bounds, {
						padding: framePadding(w, h, 'case'),
						duration: prefersReducedMotion() ? 0 : 400
					});
				}),
			250
		);
		return () => clearTimeout(timer);
	});
</script>

{#if waterDiagramCase}
	{#key waterDiagramCase.id}
		<WaterCanvas
			c={waterDiagramCase}
			{theme}
			{basemap}
			onclose={() => (waterDiagramCase.diagram = false)}
		/>
	{/key}
{:else if schematicCase}
	<!-- One canvas per graph: its layouts, camera and geometry belong to that graph, so another
	     case, or the same case with coordinates attached, starts afresh. -->
	{#key schematicCase.graph}
		<SchematicCanvas
			mc={schematicCase}
			onselectbus={(id) => {
				if (id !== schematicCase.selectedBusId) onmultibusclick(schematicCase.id, id);
			}}
			onselectedge={(id) => {
				if (id !== schematicCase.selectedEdgeId) onmultiedgeclick?.(schematicCase.id, id);
			}}
			onclose={() => (schematicCase.schematic = false)}
			{theme}
			{basemap}
		/>
	{/key}
{:else if txCase?.network}
	<!-- One canvas per network payload: a new payload (another case, edits that rebuild it, attached
	     coordinates) starts afresh. -->
	{#key txCase.network}
		<TransmissionCanvas
			network={txCase.network}
			solution={txCase.solution}
			caseId={txCase.id}
			label={'label' in txCase ? txCase.label : txCase.name}
			onselectbus={selectDiagramBus}
			onselectbranch={selectDiagramBranch}
			onclear={onmapclick}
			onclose={() => (txCase.schematic = false)}
			ongeoview={(view) => (txCase.lastGeoView = view)}
			{theme}
			{basemap}
		/>
	{/key}
{:else if diagramNetwork}
	{#key diagramNetwork}
		<TransmissionCanvas
			network={diagramNetwork}
			distributionGraph={diagramMulti?.graph ?? undefined}
			caseId={diagramCaseId}
			label={app.studyView?.label ??
				(diagramCase && ('label' in diagramCase ? diagramCase.label : diagramCase.name)) ??
				'Drawing'}
			solution={app.studyView?.solution
				? studyDiagramSolution(app.studyView.solution)
				: diagramCase?.solution}
			onselectbus={selectDiagramBus}
			onselectbranch={selectDiagramBranch}
			onclear={onmapclick}
			{theme}
			{basemap}
		/>
	{/key}
{:else}
	{#key mapGen}
		<div class="map-stage">
			<div
				class="map"
				data-tour="map"
				class:zen={app.zen}
				class:sheet-open={panels.compact && !!panels.drawer}
				{@attach initMap}
			></div>
			{#if !privacy.locked && privacy.view.kind !== 'empty' && !(panels.compact && panels.drawer)}
				<button
					type="button"
					class="map-tiles"
					aria-label="Map tiles"
					aria-pressed={privacy.allowed}
					title={privacy.allowed ? 'Hide map tiles' : 'Show map tiles'}
					onclick={() => privacy.setDisabled(privacy.allowed)}
				>
					<svg
						width="18"
						height="18"
						viewBox="0 0 24 24"
						fill="none"
						stroke="currentColor"
						stroke-width="1.8"
						stroke-linejoin="round"
						aria-hidden="true"
					>
						<path d="M3 5l6-2 6 2 6-2v16l-6 2-6-2-6 2zM9 3v16M15 5v16" />
						{#if !privacy.allowed}<path d="M2 2l20 20" stroke-width="2.5" />{/if}
					</svg>
				</button>
			{/if}
			{#if waterTip}<WaterTooltip tooltip={waterTip} />{/if}
			{#if selectedBusCue}
				{#key selectedBusCue.key}
					<div class="selected-bus-cue" bind:this={selectedCueEl} aria-hidden="true"></div>
				{/key}
			{/if}
			{#if selectedBranchCue}
				{#key selectedBranchCue.key}
					<svg class="selected-branch-cue" bind:this={selectedBranchCueEl} aria-hidden="true">
						<path class="selected-branch-halo" bind:this={selectedBranchHaloPath}></path>
						<path class="selected-branch-line" bind:this={selectedBranchLinePath}></path>
					</svg>
				{/key}
			{/if}
			{#if transfers.length}
				<svg class={['transfer-cues', { selected: !!transfers[0].label }]} aria-hidden="true">
					<path bind:this={transferPath}></path>
					{#if transfers[0].label}<text bind:this={transferLabel} text-anchor="middle">
							{transfers[0].label}
						</text>{/if}
				</svg>
			{/if}
			{#if selectedMultiDetail}
				<!-- Content is built imperatively in syncMultiDetail (screen-space
			     projection); file-derived text is escaped there. -->
				<svg class="multi-detail" bind:this={multiDetailEl} aria-hidden="true"></svg>
			{/if}
		</div>
	{/key}
{/if}

{#if app.placingId && map}
	<button
		type="button"
		class="place-at-center"
		onclick={() => {
			if (!map) return;
			const center = map.getCenter();
			onplacecase(center.lng, center.lat);
		}}
	>
		Place at map center
	</button>
{/if}

<style>
	.map-stage,
	.map {
		position: absolute;
		inset: 0;
	}

	.map {
		background: var(--bg);
	}

	.selected-bus-cue {
		position: absolute;
		z-index: calc(var(--z-chrome) - 1);
		display: none;
		width: 28px;
		height: 28px;
		margin: -14px 0 0 -14px;
		border: 2px solid var(--accent);
		border-radius: 999px;
		background: rgb(var(--accent-rgb) / 0.1);
		box-shadow: 0 0 0 4px rgb(var(--accent-rgb) / 0.14);
		pointer-events: none;
		/* One pop when the selection is made; nothing loops afterwards. */
		animation: selected-bus-pop 320ms var(--ease-out);
	}

	.transfer-cues {
		position: absolute;
		inset: 0;
		width: 100%;
		height: 100%;
		z-index: calc(var(--z-chrome) - 1);
		pointer-events: none;
		fill: var(--ink);
		stroke: var(--paper);
		stroke-linejoin: round;
		stroke-width: 1.5px;
		paint-order: stroke;
	}
	.transfer-cues.selected {
		fill: var(--accent);
		stroke-width: 3px;
	}
	.transfer-cues text {
		display: none;
		font: 600 13px var(--font-sans);
		font-variant-numeric: tabular-nums;
		stroke-width: 4px;
	}
	.selected-branch-cue {
		position: absolute;
		inset: 0;
		z-index: calc(var(--z-chrome) - 1);
		display: none;
		width: 100%;
		height: 100%;
		overflow: visible;
		pointer-events: none;
	}

	.multi-detail {
		position: absolute;
		inset: 0;
		z-index: calc(var(--z-chrome) - 1);
		display: none;
		width: 100%;
		height: 100%;
		overflow: visible;
		pointer-events: none;
	}

	.multi-detail :global(.mc-leader) {
		stroke: rgb(var(--ink-rgb) / 0.35);
		stroke-width: 1;
		stroke-dasharray: 2 2;
	}

	.multi-detail :global(.mc-ground line) {
		stroke: var(--mc-ground-stroke);
		stroke-width: 1.3;
	}

	.multi-detail :global(.mc-terminal) {
		stroke: var(--ink);
		stroke-width: 1.2;
	}

	.multi-detail :global(.mc-term) {
		fill: var(--ink);
		font-family: var(--font-mono);
		font-size: 12px;
	}

	.selected-branch-cue path {
		fill: none;
		stroke-linecap: round;
		stroke-linejoin: round;
		vector-effect: non-scaling-stroke;
	}

	.selected-branch-halo {
		stroke: rgb(var(--accent-rgb) / 0.22);
		stroke-width: 14;
		opacity: 0.82;
		animation: selected-branch-pop 320ms var(--ease-out);
	}

	.selected-branch-line {
		stroke: rgb(var(--accent-rgb) / 0.92);
		stroke-width: 3;
		animation: selected-branch-line-pop 320ms var(--ease-out);
	}

	@keyframes selected-bus-pop {
		0% {
			opacity: 0;
			transform: scale(0.35);
		}
		100% {
			opacity: 1;
			transform: scale(1);
		}
	}

	@keyframes selected-branch-pop {
		0% {
			opacity: 0;
			stroke-width: 4;
		}
		65% {
			opacity: 0.95;
			stroke-width: 18;
		}
		100% {
			opacity: 0.82;
			stroke-width: 14;
		}
	}

	@keyframes selected-branch-line-pop {
		0% {
			opacity: 0;
			stroke-width: 1;
		}
		65% {
			opacity: 1;
			stroke-width: 4;
		}
		100% {
			opacity: 0.95;
			stroke-width: 3;
		}
	}

	/* Keyboard/touch equivalent to clicking the map while placing a local case;
	   sits just above PlacementCue's instruction text so the two don't overlap. */
	.place-at-center {
		position: absolute;
		left: 50%;
		bottom: 92px;
		z-index: var(--z-map-action);
		transform: translateX(-50%);
		padding: 7px 14px;
		background: var(--panel);
		border: 1px solid var(--accent);
		border-radius: var(--radius-control);
		color: var(--text-accent);
		font-family: inherit;
		font-size: 12px;
		cursor: pointer;
		box-shadow: var(--elev-cue);
	}

	@media (max-width: 420px) {
		.place-at-center {
			bottom: 78px;
		}
	}

	.map-stage {
		--controls-bottom: max(
			12px,
			var(--tellegen-timeline-clear, 0px),
			var(--tellegen-sheet-clear, 0px)
		);
		--controls-right: 20px;
		--zoom-size: 29px;
	}

	.map-stage:has(.map-tiles) {
		--tiles-space: calc(var(--zoom-size) + 10px);
	}

	.map-tiles {
		position: absolute;
		right: var(--controls-right);
		bottom: var(--controls-bottom);
		display: grid;
		place-items: center;
		width: calc(var(--zoom-size) + 2px);
		height: calc(var(--zoom-size) + 2px);
		padding: 0;
		background: var(--panel);
		color: var(--ink);
		border: 1px solid var(--line);
		border-radius: var(--radius-control);
		cursor: pointer;
		transition: bottom var(--dur-med) var(--ease-out);
	}

	.map-tiles:hover {
		background: var(--surface-hover);
	}

	.map :global(.maplibregl-ctrl-bottom-right) {
		right: calc(var(--controls-right) + var(--tiles-space, 0px));
		bottom: var(--controls-bottom);
		display: flex;
		flex-direction: row;
		align-items: flex-end;
		gap: 16px;
		transition:
			bottom var(--dur-med) var(--ease-out),
			opacity var(--dur-fast) var(--ease-out);
	}

	.map :global(.maplibregl-ctrl-bottom-right .maplibregl-ctrl) {
		float: none;
		margin: 0;
	}

	.map :global(.maplibregl-ctrl-group) {
		order: 2;
		background: var(--panel);
		border: 1px solid var(--line);
		border-radius: var(--radius-control);
		box-shadow: none;
		overflow: hidden;
	}

	.map :global(.maplibregl-ctrl-group button + button) {
		border-top-color: var(--line);
	}

	/* The group clips its corners, so the focus ring sits inside each button
	   rather than outside, where the clip would cut it to a sliver. */
	.map :global(.maplibregl-ctrl-group button:focus) {
		box-shadow: none;
	}
	.map :global(.maplibregl-ctrl-group button:focus-visible) {
		outline: 2px solid var(--focus-ring);
		outline-offset: -2px;
		border-radius: var(--radius-control);
	}
	.map :global(.maplibregl-ctrl-group button:hover:not(:disabled)) {
		background-color: var(--surface-hover);
	}

	/* maplibre draws its zoom and attribution icons dark; on the dark panel they
	   turn light. */
	:global(.tellegen[data-theme='dark']) .map :global(.maplibregl-ctrl-group .maplibregl-ctrl-icon),
	:global(.tellegen[data-theme='dark']) .map :global(.maplibregl-ctrl-attrib-button) {
		filter: invert(1);
	}

	/* Zen mode keeps the basemap attribution (a licensing requirement) and
	   hides the map controls. Wheel, pinch and keyboard zoom still work. The
	   buttons keep their space so the attribution does not shift. */
	.map.zen + .map-tiles,
	.map.zen :global(.maplibregl-ctrl-group) {
		visibility: hidden;
	}
	/* With the phone sheet open the zoom buttons would crowd the map's edge above it;
	   pinch zoom still works, and the credit stays. */
	.map.sheet-open :global(.maplibregl-ctrl-bottom-right .maplibregl-ctrl-group) {
		display: none;
	}

	.map :global(.maplibregl-ctrl-attrib) {
		order: 1;
		position: relative;
		bottom: 0;
		right: 0;
		width: auto;
		min-width: 0;
		max-width: calc(100vw - 96px);
		box-sizing: border-box;
		background: rgb(var(--paper-rgb) / 0.85);
		border-radius: var(--radius-control);
		color: var(--text-secondary);
		font: 12px / 20px var(--font-sans);
		white-space: nowrap;
		text-align: right;
	}

	.map :global(.maplibregl-ctrl-attrib a) {
		color: var(--text-secondary);
	}

	/* Collapsed and expanded attribution share one explicit height so the (i)
	   button, which is pinned to the control's top edge, holds still when the
	   text toggles. maplibre sizes the collapsed state with min-height and
	   content-box, which the border-box rule above would otherwise shrink. */
	.map :global(.maplibregl-ctrl-attrib.maplibregl-compact) {
		height: 24px;
		min-height: 0;
		box-sizing: border-box;
	}

	.map :global(.maplibregl-ctrl-attrib .maplibregl-ctrl-attrib-inner) {
		line-height: 20px;
	}

	.map :global(.maplibregl-ctrl-attrib.maplibregl-compact .maplibregl-ctrl-attrib-button) {
		width: 24px;
		height: 24px;
	}

	@media (hover: none), (pointer: coarse) {
		/* A long press on the canvas must not raise the iOS callout or magnifier.
		   Scoped to touch so a mouse can still select the attribution text. */
		.map {
			-webkit-touch-callout: none;
			-webkit-tap-highlight-color: transparent;
			user-select: none;
		}

		/* maplibre ships 29px zoom buttons; a fingertip wants 44. */
		.map-stage {
			--zoom-size: 44px;
		}
		.map :global(.maplibregl-ctrl-group button) {
			width: var(--zoom-size);
			height: var(--zoom-size);
		}

		.map :global(.maplibregl-ctrl-group button .maplibregl-ctrl-icon) {
			background-size: 22px 22px;
		}
	}

	.map :global(.deck-tooltip) {
		box-sizing: border-box;
		overflow-wrap: anywhere;
		background: var(--panel) !important;
		border: 1px solid var(--line);
		color: var(--ink) !important;
		font-family: var(--font-display);
		font-size: 12px;
		font-variant-numeric: tabular-nums;
		line-height: 1.5;
		padding: 8px 10px !important;
		border-radius: var(--radius-control);
		box-shadow: var(--elev-tooltip);
	}

	@media (max-width: 760px) {
		.map-stage {
			--controls-right: 12px;
		}
		.map :global(.maplibregl-ctrl-bottom-right) {
			gap: 12px;
		}
		.map :global(.maplibregl-ctrl-attrib) {
			position: relative;
			bottom: auto;
			width: auto;
			min-width: 0;
			right: 0;
			white-space: normal;
		}

		.map :global(.maplibregl-ctrl-bottom-right .maplibregl-ctrl-group) {
			display: flex;
		}
		.map :global(.maplibregl-ctrl-group button + button) {
			border-top: 0;
			border-left: 1px solid var(--line);
		}
	}

	/* Attribution shares the bottom row with touch-sized zoom buttons. When it
	   wraps, its box grows with it, so no provider's name falls outside. */
	@media (max-width: 460px) {
		.map :global(.maplibregl-ctrl-attrib) {
			max-width: calc(100vw - 140px - var(--tiles-space, 0px));
			font-size: 12px;
			white-space: normal;
		}
		.map :global(.maplibregl-ctrl-attrib.maplibregl-compact.maplibregl-compact-show) {
			height: auto;
			min-height: 24px;
		}
	}

	@media (prefers-reduced-motion: reduce) {
		.selected-bus-cue,
		.selected-branch-halo,
		.selected-branch-line {
			animation: none;
		}
	}
</style>
