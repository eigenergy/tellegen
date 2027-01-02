<script lang="ts">
	import { coarsePointer, tooltipStyle } from './tooltip.js';
	import { resultPendingOrFailed } from './controller/case-revision.js';
	import WaterTooltip from './components/WaterTooltip.svelte';
	import 'maplibre-gl/dist/maplibre-gl.css';
	import { tick, untrack } from 'svelte';
	import { sequential } from './palette.svelte.js';
	import { prefersReducedMotion } from 'svelte/motion';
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
		sensColor,
		sensFlatColor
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
	import { inspectedBusText, inspectedLineText, lineReading } from './diagram/line-reading.js';
	import { assessLoading, isDc, isRated } from './diagram/transmission-results.js';
	import {
		carryPhases,
		projectTransfers,
		transferPath,
		transferSegments
	} from './flow-directions.js';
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
	import {
		inspectorBounds,
		visibleMiddle,
		type Point,
		type SelectionAnchor
	} from './selection-anchor.js';
	import { getAppState, getController, useDistributionView } from './context.svelte.js';
	import {
		demandText,
		displayFmt,
		priceText,
		quantity,
		readable,
		rgbaCss,
		signedSmall
	} from './format.js';
	import { getPanelLayout } from './panels.svelte.js';
	import { BUS_PLACEMENT_RADIUS, nearestWithin } from './bus-placement.js';
	import type { RGBA } from './colors.js';
	import { dispatchByBus } from './diagram/transmission-inspection.js';
	import { drawnMark, markLayers, pointFlows } from './network-marks.js';
	import { FILL_MIN, channelScale, fillWidth, medianSpan } from './channels.js';
	import {
		type LineStroke,
		SELECTED_MIN,
		bandProps,
		createBandsExtension,
		lineStroke,
		plainStroke
	} from './line-stroke.js';
	import { displayRange } from './map-legend.js';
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
		/** Animate active-power directions on long segments, or on the selected
		 * line alone in large networks. Reduced motion keeps the arrows still.
		 * Mercator maps only. Defaults to false. */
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
		/** Milliseconds before switching to `offlineBasemap` or retrying a
		 * stalled default CARTO map once. Default 8000. */
		basemapTimeoutMs?: number;
	} = $props();

	const app = getAppState();
	const ctrl = getController();
	useDistributionView('maps');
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
	// The first usable frame should contain the network, even if style and
	// geometry finish loading in a different order.
	let firstFit = true;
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
	let lineBands: LayerExtension | null = null;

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
		field?: typeof ctrl.priceField;
		loading?: boolean;
	}
	type SolvableCase = CaseState | LocalCase;

	// Change ink for the active network: a panel's marks or the selection's
	// demand response. See network-marks.ts.
	const marks = $derived.by(() => (dynamicsView || app.studyView ? null : ctrl.networkMarks));
	// Keep input and dispatch joins outside the per-frame colour update.
	const generation = $derived.by(() => {
		const result = new Map<string, Map<number, number>>();
		if (app.studyView) {
			const saved = ctrl.displayCase;
			if (saved?.solution) result.set(saved.id, dispatchByBus(saved.solution.dispatch));
			return result;
		}
		for (const c of [...app.cases, ...app.localCases]) {
			if (c.solution && !resultPendingOrFailed(c))
				result.set(c.id, dispatchByBus(c.solution.dispatch));
		}
		return result;
	});
	// A contingency replaces the solution, including its dispatch. Without a
	// bus injection for that operating point draw a uniform marker.
	const point = $derived(marks?.point ? { caseId: marks.caseId, flows: pointFlows(marks)! } : null);

	function power(c: SolvableCase, bus: NetworkBus) {
		if (point?.caseId === c.id) return 0;
		const demand = bus.demand_mw + (caseDeltas(c)[bus.id] ?? 0);
		const dispatch = generation.get(c.id);
		return Math.max(demand, dispatch ? (dispatch.get(bus.id) ?? 0) : bus.gen_mw);
	}

	// Network geometry, solved values and each case's scale stay fixed
	// throughout a drag. Only the selected case's price field changes.
	const baseDisplay = $derived.by(() => {
		const perCase = new Map<string, CaseDisplay>();
		const addCase = (c: NonNullable<typeof ctrl.displayCase>) => {
			const inspected = point?.caseId === c.id ? point.flows : null;
			if (!c.network || (!inspected && !c.solution)) return;
			const active = c === ctrl.displayCase;
			const meta = active ? ctrl.displayOptions : displayMetaFor(c);
			const selected = active ? ctrl.activeDisplay : null;
			const mode = selected ?? meta.find((o) => o.mode === app.displayMode) ?? meta[0];
			const scalarMode = mode?.mode ?? 'price';
			// A named contingency can change loads or drop an island. Only
			// measurements of this operating point can colour its buses.
			const series = inspected ? [] : (selected?.values ?? displaySeriesFor(c, scalarMode));
			const scalar = new Map<number, number>();
			for (const e of series) if (Number.isFinite(e.value)) scalar.set(e.bus, e.value);
			const prices = scalarMode === 'price' ? scalar : new Map<number, number>();
			if (prices !== scalar && !inspected)
				for (const e of c.solution!.prices)
					if (Number.isFinite(e.value)) prices.set(e.bus, e.value);
			const range = inspected
				? null
				: active
					? ctrl.displayStats
					: displayRange(
							scalarMode,
							series.map((e) => e.value)
						);
			const flows = inspected ?? new Map<number, SolutionFlow>();
			if (!inspected) for (const f of c.solution!.flows) flows.set(f.branch, f);
			perCase.set(c.id, {
				prices,
				scalar,
				uniform:
					scalarMode === 'price' &&
					scalar.size === c.network.buses.length &&
					range?.uniform != null,
				scalarLo: range?.lo.value ?? 0,
				scalarHi: range?.hi.value ?? 1,
				demandEdges: scalarMode === 'demand' ? demandSteps(series.map((e) => e.value)) : [],
				scalarMode,
				scalarLabel: mode?.label ?? 'Price',
				scalarUnit: mode?.unit ?? '$/MWh',
				flows
			});
		};
		if (app.studyView) {
			if (ctrl.displayCase) addCase(ctrl.displayCase);
		} else {
			for (const c of [...app.cases, ...app.localCases]) {
				if (point?.caseId === c.id || !resultPendingOrFailed(c)) addCase(c);
			}
		}
		return perCase;
	});

	const display = $derived.by(() => {
		const base = baseDisplay;
		const id = app.studyView ? undefined : ctrl.activeSolvable?.id;
		if (!id || id === point?.caseId) return base;
		const d = base.get(id);
		if (d?.scalarMode !== 'price') return base;
		const field = ctrl.priceField;
		const loading = app.sensitivityLoading;
		if (!field && !loading) return base;
		const result = new Map(base);
		result.set(id, { ...d, field, loading });
		return result;
	});

	function busFill(caseId: string) {
		const d = display.get(caseId);
		return (bus: NetworkBus): [number, number, number, number] => {
			if (!d) return busNeutral;
			if (d.field) {
				const change = d.field.valueAt(bus.id);
				if (change === undefined) return busNeutral;
				return d.field.scale ? sensColor(change / d.field.scale) : sensFlatColor(d.field);
			}
			if (d.loading) return busNeutral;
			const value = d.scalar.get(bus.id);
			if (value === undefined) return busNeutral;
			if (d.scalarMode === 'demand') return demandStepColor(value, d.demandEdges, theme);
			if (d.uniform) return palette.uniform ?? palette.grey;
			return scalarColor(d.scalarMode, (value - d.scalarLo) / (d.scalarHi - d.scalarLo), theme);
		};
	}

	// A multiconductor bus is badged by its dominant attachment role (source,
	// then generator, IBR, load, shunt); a bus with none stays neutral. The full
	// per-terminal attachment list expands in the selection overlay.
	function multiBusFill(
		b: PlacedMultiBus,
		voltages: ReadonlyMap<string, RGBA> | null
	): [number, number, number, number] {
		if (voltages) return voltages.get(b.id) ?? busNeutral;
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
	const selectedRoute = $derived.by(() => {
		const branchId = app.selectedBranch;
		const caseId = app.studyView?.caseId ?? app.active?.id ?? app.activeLocal?.id;
		if (!caseId || branchId === null || !showBranches) return null;
		const branch = displayedGeometry(caseId)?.branches.find((b) => b.id === branchId);
		const path = branch?.path.filter(([lon, lat]) => Number.isFinite(lon) && Number.isFinite(lat));
		return branch && path && path.length >= 2
			? {
					key: `${app.studyView?.id ?? caseId}-${branch.id}`,
					caseId,
					branchId: branch.id,
					branch,
					path: unwrapLongitudePath(path)
				}
			: null;
	});

	// Keep the open channel hollow, but still bring it into view on selection.
	const selectedBranchCue = $derived(
		selectedRoute &&
			marks?.caseId === selectedRoute.caseId &&
			marks.branches.get(selectedRoute.branchId)?.state === 'out'
			? null
			: selectedRoute
	);

	// The last set drawn, so a re-solve carries each arrow on from where it is.
	let drawnTransfers: ReturnType<typeof transferSegments> = [];
	const transfers = $derived.by(() => {
		const next = currentTransfers();
		carryPhases(
			next,
			drawnTransfers,
			untrack(() => flowTime)
		);
		drawnTransfers = next;
		return next;
	});
	function currentTransfers() {
		if (!overlay || !flowDirections || projection !== 'mercator' || !showBranches) return [];
		const radius = (mw: number) => (busesVisible ? busRadiusFor(app.busSizing, mw) : 0);
		if (app.studyView) {
			const saved = ctrl.displayCase;
			const dispatch = generation.get(app.studyView.caseId);
			return saved?.solution
				? transferSegments(
						app.studyView.network,
						saved.solution.flows,
						isDc(app.studyView.formulation),
						app.selectedBranch,
						(b) => radius(Math.max(b.demand_mw, dispatch ? (dispatch.get(b.id) ?? 0) : b.gen_mw))
					)
				: [];
		}
		const c = diagramCase;
		if (!c || c.schematic) return [];
		const marker = (bus: NetworkBus) => radius(power(c, bus));
		if (point?.caseId === c.id) {
			// The inspected point's own direction and size. Both ends are stated.
			const geometry = displayedGeometry(c.id);
			return geometry
				? transferSegments(geometry, [...point.flows.values()], false, app.selectedBranch, marker)
				: [];
		}
		if (
			ctrl.previewing ||
			dynamicsView ||
			!c.solution ||
			resultPendingOrFailed(c) ||
			c.acOpfStopped
		)
			return [];
		const geometry = displayedGeometry(c.id);
		return geometry
			? transferSegments(
					geometry,
					c.solution.flows,
					isDc(c.formulation),
					app.selectedBranch,
					marker
				)
			: [];
	}
	let projectionCache = $state.raw<{
		segments: typeof transfers;
		screen: ReturnType<typeof projectTransfers>;
	}>();
	// Hide old coordinates immediately on a new selection or overlay. The
	// next cue sync projects the replacement onto its own camera.
	const projected = $derived(
		projectionCache?.segments === transfers ? projectionCache.screen : undefined
	);
	let flowTime = $state(0);
	/** Explanatory motion: the viewer's Motion setting and the system's
	 * reduced-motion preference must both allow it. */
	const animate = $derived(app.preferences.motion && !prefersReducedMotion.current);
	const moving = $derived(!!projected?.arrows.length && !app.flowPaused && animate);
	$effect(() => {
		if (!moving) return;
		let frame = requestAnimationFrame(advance);
		function advance(now: number) {
			flowTime = now;
			frame = requestAnimationFrame(advance);
		}
		return () => cancelAnimationFrame(frame);
	});

	function syncTransfers() {
		const active = map;
		if (!active || !transfers.length) {
			projectionCache = undefined;
			return;
		}
		const { clientWidth, clientHeight } = active.getContainer();
		const screen = projectTransfers(
			transfers,
			(p) => active.project(p),
			active.getCenter().lng,
			clientWidth,
			clientHeight,
			phoneBusScale
		);
		projectionCache = { segments: transfers, screen };
	}
	let selectedCueEl = $state.raw<HTMLDivElement | null>(null);
	let selectedBranchCueEl = $state.raw<SVGSVGElement | null>(null);
	let selectedBranchHaloPath = $state.raw<SVGPathElement | null>(null);
	let selectedBranchLinePath = $state.raw<SVGPathElement | null>(null);
	// A short or colocated branch can vanish inside the 14 px selection halo.
	let shortLine = $state.raw<{ key: string; x: number; y: number; dx: number; dy: number } | null>(
		null
	);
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

	function syncSelectedCue(): Point | undefined {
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
		return point;
	}

	function syncSelectedBranchCue(rect: DOMRect): Point | null {
		if (!map || !selectedRoute) return null;
		const activeMap = map;
		const { clientWidth, clientHeight } = activeMap.getContainer();
		// The path is unwrapped, so one shift by whole turns moves all of it to
		// the world copy nearest the camera without breaking it at the seam.
		const [lon0] = selectedRoute.path[0];
		const shift = nearestLongitude(lon0, activeMap.getCenter().lng) - lon0;
		const points = selectedRoute.path
			.map(([lon, lat]) => activeMap.project([lon + shift, lat]))
			.filter((p) => Number.isFinite(p.x) && Number.isFinite(p.y));
		if (clientWidth === 0 || clientHeight === 0 || points.length < 2) {
			shortLine = null;
			if (selectedBranchCueEl) selectedBranchCueEl.style.display = 'none';
			return null;
		}

		const anchor = visibleMiddle(points, {
			left: usable.left - rect.left,
			right: usable.right - rect.left,
			top: usable.top - rect.top,
			bottom: usable.bottom - rect.top
		});
		// An open branch keeps its hollow stroke during inspection.
		if (
			!selectedBranchCueEl ||
			!selectedBranchHaloPath ||
			!selectedBranchLinePath ||
			!selectedBranchCue
		) {
			shortLine = null;
			return anchor;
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
		if (inRange && Math.hypot(maxX - minX, maxY - minY) <= 14) {
			const x = (minX + maxX) / 2;
			const y = (minY + maxY) / 2;
			const left = panels.compact ? 0 : panels.dockWidth('left');
			const right = clientWidth - (panels.compact ? 0 : panels.dockWidth('right'));
			const dx = Math.max(left + 64, Math.min(right - 64, x)) - x;
			const dy = y - panels.top - panels.keyInset > 76 ? -56 : 56;
			shortLine = { key: selectedBranchCue.key, x, y, dx, dy };
		} else shortLine = null;
		return anchor;
	}

	const usable = $derived(inspectorBounds(panels, app));

	/** Reuse the screen coordinates of the cue, including at the antimeridian. */
	function syncSelection() {
		let next: SelectionAnchor | null = null;
		if (map && (selectedBusCue || selectedRoute)) {
			const rect = map.getContainer().getBoundingClientRect();
			const point = selectedBusCue ? syncSelectedCue() : syncSelectedBranchCue(rect);
			if (point && Number.isFinite(point.x) && Number.isFinite(point.y)) {
				next = { x: Math.round(rect.left + point.x), y: Math.round(rect.top + point.y) };
			}
			// On a bent route the animated segment may be far from the
			// route midpoint. Follow that segment while it is visible.
			const focus = projected?.focus;
			if (!selectedBusCue && focus) {
				const x = Math.round(rect.left + focus.x);
				const y = Math.round(rect.top + focus.y);
				if (x >= usable.left && x <= usable.right && y >= usable.top && y <= usable.bottom)
					next = { x, y, gap: focus.gap };
			}
		}
		const last = app.selectionAnchor;
		if (next?.x !== last?.x || next?.y !== last?.y || next?.gap !== last?.gap)
			app.selectionAnchor = next;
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
			syncTransfers();
			syncSelection();
			syncMultiDetail();
		});
	}

	/** Camera framing reserves the dock columns and the active compact drawer. */
	function framePadding(width: number, height: number, kind: 'case' | 'branch') {
		const clearance = kind === 'branch' ? 16 : 28;
		// The bar sits above the sheet and playback controls. A placement
		// instruction takes one additional line directly above it.
		const actions = panels.mapActionHeight
			? panels.mapActionHeight + (app.busPlacement || app.placingId ? 64 : 24)
			: 0;
		if (panels.compact) {
			const top = panels.top + 8;
			// Keep the 46 px tile switch and its 4 px sheet gap clear of
			// fitted buses. A tap at a bus must never change tile permission.
			const bottom = Math.max(app.sheetInset, app.dockInset) + Math.max(CUE_MARGIN_PX, actions);
			// A raised sheet in landscape can leave less than one row
			// above the controls. Fit between them instead, keeping the
			// network centred and clear of the collapsed attribution too.
			const limit = Math.max(0, height - top - 64);
			const side = bottom > limit ? Math.min(112, Math.floor(width / 3)) : 24;
			return { top, left: side, right: side, bottom: Math.min(bottom, limit) };
		}
		const left = panels.dockWidth('left') + 44;
		const right = panels.dockWidth('right') + 44;
		// Reserve both docks. Shrink the margins together only when the
		// remaining map would be narrower than 96 pixels.
		const scale = Math.max(0, Math.min(1, (width - 96) / (left + right)));
		return {
			// Give the topmost bus the same clearance from the scales as from
			// the side panels, including its selection ring and pointer.
			top:
				Math.max(panels.top, app.headerInset + panels.keyInset) +
				(kind === 'case' && panels.keyInset ? 44 : 16),
			left: left * scale,
			right: right * scale,
			// The dynamics dock covers the bottom of the map during playback.
			bottom: Math.min(
				Math.max(80, app.dockInset + Math.max(clearance, actions)),
				Math.round(height * 0.6)
			)
		};
	}

	function branchBounds(path: [number, number][]): LngLatBoundsLike | null {
		return routeBounds(path);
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
		map.stop();
		map.once('moveend', settle);
		map.easeTo({
			center: camera.center,
			zoom: camera.zoom ?? map.getZoom(),
			duration: prefersReducedMotion.current ? 0 : BRANCH_FOCUS_MS,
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
		if (app.busPlacement || app.placingId) return null;
		const content = tooltipContent(info);
		if (!content || !map) return content;
		const { clientWidth, clientHeight } = map.getContainer();
		return {
			...content,
			style: tooltipStyle(
				info,
				{ width: clientWidth, height: clientHeight },
				{
					left: panels.compact ? 0 : panels.dockWidth('left'),
					right: panels.compact ? 0 : panels.dockWidth('right'),
					top: panels.top,
					bottom: Math.max(app.sheetInset, app.dockInset)
				}
			)
		};
	}

	// The drawing can put a bus or parallel path beneath a short line.
	// Use the same five-pixel centre for inspection and selection.
	function pinnedBranch(info: PickingInfo, caseId?: string) {
		if (app.busPlacement || app.placingId) return null;
		return shortLine &&
			selectedBranchCue &&
			selectedBranchCue.key === shortLine.key &&
			selectedBranchCue.caseId === caseId &&
			Math.hypot(info.x - shortLine.x, info.y - shortLine.y) <= 5
			? selectedBranchCue.branch
			: null;
	}

	function selectEquipment(
		info: PickingInfo,
		caseId: string,
		source: 'study' | 'local' | 'hosted',
		kind: 'bus' | 'branch'
	): boolean {
		// On touch the pick radius often covers both a bus and its line.
		// A placement consumes the entire click, whatever Deck picked.
		if (app.busPlacement || app.placingId) return true;
		const object = info.object as NetworkBus | NetworkBranch | undefined;
		if (!object) return false;
		if (pinnedBranch(info, caseId)) return true;
		if (source === 'study') {
			app.selectedBus = kind === 'bus' ? object.id : null;
			app.selectedBranch = kind === 'branch' ? object.id : null;
		} else if (kind === 'bus') {
			(source === 'local' ? onlocalbusclick : onbusclick)(caseId, object.id);
		} else {
			const select = source === 'local' ? onlocalbranchclick : onbranchclick;
			if (!select) return false;
			select(caseId, object.id);
		}
		return true;
	}

	function tooltipContent(info: PickingInfo): { html: string } | null {
		const { object } = info;
		if (!object) return null;
		if (info.layer?.id.startsWith('dyn-') && dynamicsTooltip) return dynamicsTooltip(info);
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
		const saved = info.layer?.id.startsWith('study-') ? app.studyView : null;
		const c = saved ? ctrl.displayCase : caseOf(info);
		const state = saved ? '<br>Saved state ' + esc(saved.label) : '';
		const inInspector =
			panels.selectionInspectorShown &&
			c &&
			(!!saved || c.id === (app.active ?? app.activeLocal)?.id);
		const d = c ? display.get(c.id) : undefined;
		const pinned = pinnedBranch(info, c?.id);
		if (pinned || 'path' in object) {
			const b = pinned ?? (object as NetworkBranch);
			if (inInspector && b.id === app.selectedBranch) return null;
			const title = `<b>Line ${b.id} (${b.from}&#8201;&ndash;&#8201;${b.to})</b>` + state;
			const mark = c && marks?.caseId === c.id ? drawnMark(marks, b.id) : undefined;
			const inspected = c && point?.caseId === c.id ? marks! : null;
			if (inspected) {
				const lines = inspectedLineText(b, inspected).map(esc).join('<br>');
				return { html: `<div class="tt">${title}<br>${lines}</div>` };
			}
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
			const change = !mark
				? ''
				: mark.state === 'out'
					? '<br>Out of service'
					: `<br>${marks!.basis === 'estimate' ? 'Estimated change' : 'Change'} ${esc(readable(mark.change, marks!.unit, true).text)}`;
			return {
				html: `<div class="tt">${title}${power}<br>${esc(load)}${change}</div>`
			};
		}
		// A host's own layer (`extraLayers`) gets no bus tooltip.
		if (typeof (object as Partial<NetworkBus>).demand_mw !== 'number') return null;
		const bus = object as NetworkBus;
		if (inInspector && bus.id === app.selectedBus) return null;
		const named = (bus.name ? ' ' + esc(bus.name) : '') + state;
		if (!c) {
			return {
				html: `<div class="tt"><b>Bus ${bus.id}</b>${named}<br>Load ${bus.demand_mw.toFixed(0)} MW<br>Generation ${bus.gen_mw.toFixed(0)} MW</div>`
			};
		}
		if (point?.caseId === c.id) {
			const lines = inspectedBusText(bus.id, marks!).map(esc).join('<br>');
			return { html: `<div class="tt"><b>Bus ${bus.id}</b>${named}<br>${lines}</div>` };
		}
		const price = d?.prices.get(bus.id);
		const scalar = d?.scalar.get(bus.id);
		const change = d?.field?.valueAt(bus.id);
		const delta = c.deltas[bus.id] ?? 0;
		const loadRow =
			'Demand ' +
			esc(demandText(bus.demand_mw, delta)) +
			(delta ? ' (' + esc(readable(delta, 'MW', true).exact) + ')' : '');
		const generated = d ? (generation.get(c.id)?.get(bus.id) ?? 0) : undefined;
		if (!d)
			return {
				html:
					'<div class="tt"><b>Bus ' +
					bus.id +
					'</b>' +
					named +
					'<br>' +
					loadRow +
					'<br>' +
					(c.solving ? 'Solving…' : 'No result') +
					'</div>'
			};
		const changeRow =
			change === undefined || !d.field
				? ''
				: '<br>Price change ' + esc(signedSmall(change)) + ' ' + esc(d.field.unit);
		const estimate =
			d.field?.preview && change !== undefined && price !== undefined
				? '<br>Estimated price ' + priceText(price + change) + ' $/MWh'
				: '';
		const priceRow = d.prices.size
			? 'Price ' + (price === undefined ? '&mdash;' : priceText(price)) + ' $/MWh'
			: '';
		const scalarRow =
			d.scalarMode === 'price' || d.scalarMode === 'demand'
				? priceRow
				: esc(d.scalarLabel) +
					' ' +
					(scalar === undefined ? '&mdash;' : displayFmt(d.scalarMode, scalar)) +
					' ' +
					esc(d.scalarUnit) +
					(priceRow ? '<br>' + priceRow : '');
		return {
			html: `<div class="tt"><b>Bus ${bus.id}</b>${named}${scalarRow ? '<br>' + scalarRow : ''}<br>${loadRow}<br>Generation ${esc(readable(generated, 'MW').text)}${changeRow}${estimate}</div>`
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
			bands: createBandsExtension(deckCore.LayerExtension),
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
	function buildOverlay(
		MapLibreOverlay: MapModules['MapLibreOverlay'],
		m: MapLibreMap
	): MapLibreOverlay {
		const touch = coarsePointer();
		return new MapLibreOverlay({
			interleaved: true,
			// MapLibre can draw a resized frame before Deck measures its new
			// viewport. Redraw once at the measured size so the network and
			// screen-space arrows agree even without another pointer event.
			onResize: () => m.triggerRepaint(),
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
		let cleanup = () => {};
		let cancelled = false;
		void loadMapModules()
			.then(({ maplibregl, MapLibreOverlay, horizon, bands, ...ctors }) => {
				if (cancelled || session !== owner) return;
				layerCtors = ctors;
				globeHorizon = horizon;
				lineBands = bands;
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
				const retryCarto = spec.primaryProvider === 'carto' && !spec.fallback && !offline;
				const detachFallback = attachBasemapFallback(
					m,
					spec,
					{
						onFallback: (reason) => onBasemapFallback?.(reason),
						onFailure: (reason) => {
							onBasemapError?.(reason);
							if (reason.kind !== 'webgl') showOffline();
						}
					},
					retryCarto ? { retryAfterMs: untrack(() => basemapTimeoutMs) } : undefined
				);
				const o = buildOverlay(MapLibreOverlay, m);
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
				const syncCues = () => {
					m.triggerRepaint();
					scheduleCueSync();
				};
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
				const saveCamera = (event: { originalEvent?: unknown }) => {
					if (cancelled || session !== owner) return;
					// Finish an automatic fit even if the style is offline. MapLibre
					// already redraws each user move. Requesting another frame there
					// draws the entire network twice during a slow pan.
					if (!event.originalEvent) m.triggerRepaint();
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
				m.on('move', scheduleCueSync);
				m.on('movestart', () => {
					waterHover = null;
				});
				m.on('resize', syncCues);
				// 'zoom' does not fire while the camera only pans.
				m.on('zoom', sampleZoom);
				m.on('zoomend', readZoom);

				hadMap = true;
				firstFit = true;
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
					m.off('move', scheduleCueSync);
					m.off('moveend', saveCamera);
					m.off('resize', syncCues);
					m.off('zoom', sampleZoom);
					m.off('zoomend', readZoom);
					if (zoomTimer !== null) clearTimeout(zoomTimer);
					m.off('style.load', applyStyleExtras);
					m.off('style.load', onStyleArrived);
					if (offlineTimer !== null) clearTimeout(offlineTimer);
					detachFallback();
					detachReady?.();
					app.settleFrame(handledFrameSeq);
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
				if ((restoreCamera || handedOff) && app.camera) {
					m.jumpTo(app.camera);
					firstFit = false;
				} else if (!app.framePending && (!app.cameraRequest || app.cameraSeq === handledCameraSeq))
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

	// Channel and fill (channels.ts). Channels open as the view closes in on a
	// network: the scale follows the zoom the markers are thinned at.
	const spans = new WeakMap<readonly NetworkBranch[], number>();
	function channelScaleFor(branches: readonly NetworkBranch[]): number {
		let span = spans.get(branches);
		if (span === undefined) spans.set(branches, (span = medianSpan(branches)));
		return channelScale(markerZoom, span);
	}
	/** Each case's rating edits, in MW from the stated rating. */
	const ratingEdits = $derived(
		new Map([...app.cases, ...app.localCases].map((c) => [c.id, caseRatings(c)]))
	);
	/** `stroke`, worked out once for each line: a layer reads a line's stroke
	 * for its colour, its width and each of its bands. */
	function once(stroke: (b: NetworkBranch) => LineStroke): (b: NetworkBranch) => LineStroke {
		const strokes = new WeakMap<NetworkBranch, LineStroke>();
		return (b) => {
			let drawn = strokes.get(b);
			if (!drawn) strokes.set(b, (drawn = stroke(b)));
			return drawn;
		};
	}
	/** The stroke of each line of a solved case (line-stroke.ts): its channel,
	 * its fill and the mark an analysis draws on it, in one layer. */
	function solvedStroke(
		caseId: string,
		flows: ReadonlyMap<number, SolutionFlow>,
		scale: number,
		picked: (b: NetworkBranch) => boolean,
		minPixels: number
	) {
		const marked = marks?.caseId === caseId ? marks : null;
		// Under an inspected point a line without a reading has no loading and no
		// channel: nothing of the live solution is drawn beside the point's flows.
		return once((b) => {
			const flow = !marked?.point ? flows.get(b.id) : undefined;
			const rated = flow && isRated(assessLoading(flow, b.status === 1));
			return lineStroke(b, {
				theme,
				scale,
				loading: rated ? flow.loading : 0,
				rating: rated ? flow.loading_info!.rating! : 0,
				mark: marked ? drawnMark(marked, b.id) : undefined,
				markScale: marked?.scale,
				selected: picked(b) ? palette.selected : null,
				minPixels
			});
		});
	}
	/** A branch layer's props for `stroke`, and the values they depend on. */
	/** After a solve, bus colours ease from the old operating point to the new
	 * one, so the eye sees which prices moved. Off while a drag previews, where
	 * colours must follow the pointer, and off without motion. */
	const settle = $derived(
		animate && !ctrl.previewing
			? {
					getFillColor: {
						duration: 600,
						easing: (t: number) => 1 - (1 - t) ** 3
					}
				}
			: undefined
	);

	function strokeProps(stroke: (b: NetworkBranch) => LineStroke, depends: unknown[]) {
		return {
			getColor: (b: NetworkBranch) => stroke(b).color,
			getWidth: (b: NetworkBranch) => stroke(b).width,
			...bandProps(lineBands!, stroke),
			updateTriggers: {
				getColor: depends,
				getWidth: depends,
				getBands: depends,
				getEdgeColor: depends,
				getTrackColor: depends
			}
		};
	}

	const baseLayers = $derived.by((): Layer[] => {
		if (!overlay || !layerCtors) return [];
		const { PathLayer, ScatterplotLayer, IconLayer } = layerCtors;
		const layers: Layer[] = [];
		const marker = busMarkerRadius(app.busSizing);
		const busScale = phoneBusScale;
		const study = app.studyView;
		if (study) {
			const dispatch = generation.get(study.caseId);
			const d = display.get(study.caseId);
			const studyScale = channelScaleFor(study.network.branches);
			layers.push(
				new PathLayer<NetworkBranch>({
					id: 'study-branches',
					visible: showBranches,
					data: study.network.branches,
					getPath: (b) => unwrapLongitudePath(b.path),
					wrapLongitude: true,
					...strokeProps(
						d
							? solvedStroke(
									study.caseId,
									d.flows,
									studyScale,
									(b) => b.id === app.selectedBranch,
									FILL_MIN
								)
							: once(() => plainStroke(1.5, palette.greyLine, studyScale)),
						[study, studyScale, theme, app.selectedBranch]
					),
					widthUnits: 'pixels',
					widthScale: studyScale,
					widthMinPixels: FILL_MIN,
					pickable: true,
					onClick: (info: PickingInfo) => selectEquipment(info, study.caseId, 'study', 'branch')
				}),
				new ScatterplotLayer<NetworkBus>({
					id: 'study-buses',
					visible: busesVisible,
					data: busMarkers.get('study-buses') ?? study.network.buses,
					getPosition: (b) => [b.lon, b.lat],
					getRadius: (b) =>
						marker.radius(Math.max(b.demand_mw, dispatch ? (dispatch.get(b.id) ?? 0) : b.gen_mw)),
					radiusUnits: marker.radiusUnits,
					radiusMinPixels: marker.radiusMinPixels,
					radiusMaxPixels: marker.radiusMaxPixels,
					radiusScale: busScale,
					getFillColor: busFill(study.caseId),
					pickable: true,
					stroked: true,
					getLineColor: palette.outline,
					lineWidthUnits: 'pixels',
					onClick: (info: PickingInfo) => selectEquipment(info, study.caseId, 'study', 'bus'),
					updateTriggers: {
						getFillColor: [study, d?.scalarMode, theme, sequential.id],
						getRadius: [app.busSizing, study]
					}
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
					...strokeProps(
						d
							? solvedStroke(c.id, d.flows, scale, picked, FILL_MIN)
							: once((b) =>
									picked(b)
										? plainStroke(SELECTED_MIN, palette.selected)
										: plainStroke(fillWidth(0, 0), branchColor(0, b.status === 1))
								),
						[d?.flows, app.selectedBranch, app.activeCaseId, theme, marks, scale]
					),
					widthUnits: 'pixels',
					widthScale: scale,
					widthMinPixels: FILL_MIN,
					capRounded: true,
					jointRounded: true,
					miterLimit: 2,
					pickable: true,
					autoHighlight: true,
					highlightColor: palette.highlight,
					onClick: (info: PickingInfo) => selectEquipment(info, c.id, 'hosted', 'branch')
				}),
				new ScatterplotLayer<NetworkBus>({
					id: `buses-${c.id}`,
					visible: busesVisible,
					data: busMarkers.get(`buses-${c.id}`) ?? c.network.buses,
					getPosition: (b) => [b.lon, b.lat],
					getRadius: (b) => marker.radius(power(c, b)),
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
					onClick: (info: PickingInfo) => selectEquipment(info, c.id, 'hosted', 'bus'),
					transitions: settle,
					updateTriggers: {
						getRadius: [app.busSizing, generation, c.deltas, point?.caseId],
						getFillColor: [d, theme, sequential.id],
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
				const picked = (b: NetworkBranch) =>
					c.id === app.activeLocalId && b.id === app.selectedBranch;
				layers.push(
					new PathLayer<NetworkBranch>({
						id: `local-branches-${c.id}`,
						visible: showBranches,
						data: c.view.branches,
						getPath: (b) => unwrapLongitudePath(b.path),
						wrapLongitude: true,
						...strokeProps(
							d
								? solvedStroke(c.id, d.flows, scale, picked, 1.2)
								: once((b) =>
										picked(b)
											? plainStroke(SELECTED_MIN, palette.selected)
											: plainStroke(1.5, palette.greyLine)
									),
							[d?.flows, app.selectedBranch, app.activeLocalId, theme, dynamicsView, marks, scale]
						),
						widthUnits: 'pixels',
						widthScale: scale,
						widthMinPixels: 1.2,
						capRounded: true,
						jointRounded: true,
						miterLimit: 2,
						pickable: true,
						autoHighlight: true,
						highlightColor: palette.highlight,
						onClick: (info: PickingInfo) => selectEquipment(info, c.id, 'local', 'branch')
					}),
					new ScatterplotLayer<NetworkBus>({
						id: `local-buses-${c.id}`,
						visible: busesVisible,
						data: busMarkers.get(`local-buses-${c.id}`) ?? c.markerBuses,
						getPosition: (b) => [b.lon, b.lat],
						getRadius: (b) => marker.radius(power(c, b)),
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
						onClick: (info: PickingInfo) => selectEquipment(info, c.id, 'local', 'bus'),
						transitions: settle,
						updateTriggers: {
							getRadius: [app.busSizing, generation, c.deltas, point?.caseId],
							getFillColor: [d, theme, sequential.id],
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
			// The shown step of a time simulation colours the buses by voltage.
			const voltages = c.time.colors;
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
						if (app.busPlacement || app.placingId) return true;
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
					getFillColor: (b) => multiBusFill(b, voltages),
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
						if (app.busPlacement || app.placingId) return true;
						const bus = info.object as PlacedMultiBus | undefined;
						if (!bus) return false;
						onmultibusclick(c.id, bus.id);
						return true;
					},
					updateTriggers: {
						getRadius: [app.busSizing],
						getFillColor: [voltages],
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
						if (app.busPlacement || app.placingId) return true;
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
						if (app.busPlacement || app.placingId) return true;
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
		if (!marks || !showBranches || !geometry || !layerCtors) return { under: [], over: [] };
		const edits = ratingEdits.get(marks.caseId);
		return markLayers(layerCtors, marks, geometry, theme, {
			rating: (b) => (marks?.point ? 0 : b.rate_mw + (edits?.[b.id] ?? 0)),
			scale: channelScaleFor(geometry.branches),
			selected: app.selectedBranch,
			selectedColor: palette.selected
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
		void selectedRoute?.key;
		if (selectedRoute) void usable;
		void transfers;
		void phoneBusScale;
		void selectedMultiDetail?.key;
		void tick().then(scheduleCueSync);
	});

	// Only a selection or layout change can start a reveal. A manual camera
	// move cancels it, so the user can pan away to inspect something else.
	$effect(() => {
		const cue = selectedBusCue;
		const route = selectedRoute;
		const m = map;
		void app.selectionFocus;
		if (!m || (!cue && !route) || app.zen) return;
		const width = panels.viewportWidth;
		const height = panels.viewportHeight;
		const frame = framePadding(width, height, 'branch');
		const compact = panels.compact;
		const bottom = compact ? Math.max(app.sheetInset, app.dockInset) + CUE_MARGIN_PX : frame.bottom;
		// Frame uses the same visible rectangle as the selection pointer.
		const bounds = panels.selectionOnMap ? usable : null;
		const left = Math.max(frame.left, bounds?.left ?? 0);
		const right = Math.min(
			width - Math.max(frame.right, compact ? 46 : 106),
			bounds?.right ?? width
		);
		const top = frame.top + (compact ? 52 : 20);
		const floor = Math.min(height - bottom, bounds?.bottom ?? height);
		if (right <= left || floor <= top) return;
		const reveal = () => {
			if (m !== map) return;
			if (m.isMoving()) {
				m.once('moveend', reveal);
				return;
			}
			const duration = prefersReducedMotion.current ? 0 : 320;
			if (route) {
				// A phone sheet can cover even a route whose midpoint is
				// visible. Keep the whole route, including both ends, clear.
				const offset = nearestLongitude(route.path[0][0], m.getCenter().lng) - route.path[0][0];
				const visible = route.path.every(([lon, lat]) => {
					const { x, y } = m.project([lon + offset, lat]);
					return x >= left - 1 && x <= right + 1 && y >= top - 1 && y <= floor + 1;
				});
				if (visible) return;
				const bounds = branchBounds(route.path);
				if (!bounds) return;
				const camera = m.cameraForBounds(bounds, {
					padding: { left, right: width - right, top, bottom },
					bearing: m.getBearing(),
					maxZoom: m.getZoom()
				});
				if (camera?.center) m.easeTo({ center: camera.center, zoom: camera.zoom, duration });
				return;
			}
			if (!cue) return;
			const point = projectNear(m, [cue.lon, cue.lat]);
			// Give a newly revealed bus room for its connections.
			const shift = (p: number, start: number, end: number) => {
				const inset = Math.min((end - start) / 4, 96);
				return p < start ? p - start - inset : p > end ? p - end + inset : 0;
			};
			const dx = shift(point.x, left, right);
			const dy = shift(point.y, top, floor);
			if (Number.isFinite(dx + dy) && (Math.abs(dx) > 1 || Math.abs(dy) > 1))
				m.panBy([dx, dy], { duration });
		};
		// Wait for the sheet, panel and MapLibre resize to settle.
		const timer = setTimeout(reveal, compact ? 340 : 180);
		const cancel = () => {
			clearTimeout(timer);
			m.off('moveend', reveal);
		};
		const onMove = (event: { originalEvent?: unknown }) => {
			if (event.originalEvent) cancel();
		};
		m.on('movestart', onMove);
		return () => {
			m.off('movestart', onMove);
			cancel();
		};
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
		firstFit = false;
		lastCaseFit = null;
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
		// A diagram may already have handled this request before returning to the map.
		if (!app.framePending) {
			handledFrameSeq = seq;
			return;
		}
		const m = map;
		const target = app.frameTarget;
		const settle = () => app.settleFrame(seq);
		if (typeof target === 'object') {
			lastCaseFit = null;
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
		// Stopping the previous flight fires its own moveend. Finish it
		// before installing the listener for this fit.
		m.stop();
		m.once('moveend', settle);
		const water =
			app.waterEnabled &&
			app.waterCases.some((c) => (target === 'all' || c.id === target) && c.view);
		const padding = framePadding(w, h, 'case');
		m.fitBounds(bounds, {
			padding,
			duration:
				firstFit ||
				prefersReducedMotion.current ||
				(water && app.waterCases.some((c) => c.view && denseWater(c.view)))
					? 0
					: seq === layoutFrame
						? 400
						: 1400
		});
		firstFit = false;
		lastCaseFit = { target, padding, width: w, height: h };
	});

	// Keep the automatically fitted case clear of a new dock or phone
	// sheet. A manual pan, a saved view or a selection owns its own camera.
	let lastCaseFit: {
		target: string;
		padding: ReturnType<typeof framePadding>;
		width: number;
		height: number;
	} | null = null;
	let layoutFrame = 0;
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
		const m = map;
		if (!m || selectedBusCue || selectedRoute) return;
		const { viewportWidth: width, viewportHeight: height } = panels;
		const padding = framePadding(width, height, 'case');
		// Wait for resizing to finish, then route the fit through the same
		// request as Fit case so an immediate save waits for its final camera.
		const fit = lastCaseFit;
		if (!fit) return;
		// A small upward drag can move the map control over a bus.
		if (
			fit.width === width &&
			fit.height === height &&
			fit.padding.left === padding.left &&
			fit.padding.right === padding.right &&
			fit.padding.top === padding.top &&
			fit.padding.bottom === padding.bottom
		)
			return;
		return app.scheduleLayoutFit(() => {
			if (fit !== lastCaseFit || m !== map || app.frameSeq !== handledFrameSeq) return;
			void app.requestFrame(fit.target);
			layoutFrame = app.frameSeq;
		});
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
			solution={ctrl.displayCase?.solution}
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
			{#if !privacy.locked && privacy.offered}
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
					<div class="selected-bus-cue" bind:this={selectedCueEl} aria-hidden="true">
						{#if ctrl.priceField && animate}
							<!-- A sensitivity is a disturbance spreading out from this bus: two
							     rings say so once, as the field appears, and then rest. -->
							<span class="ripple"></span><span class="ripple late"></span>
						{/if}
					</div>
				{/key}
			{/if}
			{#if selectedBranchCue}
				{#key selectedBranchCue.key}
					<svg class="selected-branch-cue" bind:this={selectedBranchCueEl} aria-hidden="true">
						<path class="selected-branch-halo" bind:this={selectedBranchHaloPath}></path>
						<path class="selected-branch-line" bind:this={selectedBranchLinePath}></path>
						{#if shortLine && shortLine.key === selectedBranchCue.key}
							{@const pin = shortLine}
							<g class="short-line" transform={`translate(${pin.x} ${pin.y})`}>
								<line x1="0" y1="0" x2={pin.dx} y2={pin.dy * 0.78} />
								<circle r="5" />
								<text x={pin.dx} y={pin.dy} dy="0.35em" text-anchor="middle">
									Line {selectedBranchCue.branchId}
								</text>
							</g>
						{/if}
					</svg>
				{/key}
			{/if}
			{#if transfers.length && projected}
				<svg class={['transfer-cues', { selected: !!transfers[0].label }]} aria-hidden="true">
					<path d={transferPath(projected.arrows, moving ? flowTime : undefined)}></path>
					{#if transfers[0].label && projected.label}
						<text
							x={projected.label.x}
							y={projected.label.y}
							text-anchor="middle"
							dominant-baseline="central"
						>
							{transfers[0].label}
						</text>
					{/if}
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
		z-index: var(--z-map-mark);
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
		z-index: var(--z-map-mark);
		pointer-events: none;
		fill: var(--ink);
		stroke: var(--panel);
		stroke-linejoin: round;
		stroke-width: 1.5px;
		paint-order: stroke;
	}
	.transfer-cues.selected {
		fill: var(--accent);
		stroke-width: 3px;
	}
	.transfer-cues text {
		font: 600 13px var(--font-sans);
		font-variant-numeric: tabular-nums;
		stroke-width: 4px;
	}
	.selected-branch-cue {
		position: absolute;
		inset: 0;
		z-index: var(--z-map-mark);
		display: none;
		width: 100%;
		height: 100%;
		overflow: visible;
		pointer-events: none;
	}

	.multi-detail {
		position: absolute;
		inset: 0;
		z-index: var(--z-map-mark);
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
		font-family: var(--font-sans);
		font-size: 12px;
	}

	.selected-branch-cue path {
		fill: none;
		stroke-linecap: round;
		stroke-linejoin: round;
		vector-effect: non-scaling-stroke;
	}

	.short-line {
		fill: var(--accent);
		stroke: var(--panel);
		stroke-width: 2px;
	}
	.short-line line {
		stroke: var(--accent);
		stroke-width: 1.5px;
	}
	.short-line text {
		font: 600 var(--fs-body) var(--font-sans);
		font-variant-numeric: tabular-nums;
		stroke-linejoin: round;
		stroke-width: 4px;
		paint-order: stroke;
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

	.ripple {
		position: absolute;
		inset: -2px;
		border: 1.5px solid var(--accent);
		border-radius: 999px;
		opacity: 0;
		animation: sensitivity-ripple 1.4s var(--ease-settle) both;
	}
	.ripple.late {
		animation-delay: 0.22s;
	}
	@keyframes sensitivity-ripple {
		0% {
			opacity: 0.7;
			transform: scale(1);
		}
		100% {
			opacity: 0;
			transform: scale(9);
		}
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
		color: var(--accent);
		font-family: inherit;
		font-size: 12px;
		cursor: pointer;
		box-shadow: var(--elev-1);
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

	/* Move the credits and tile switch with the sheet. A separate slide
	   can leave them temporarily covered by the panel toolbar. */
	.map.sheet-open + .map-tiles,
	.map.sheet-open :global(.maplibregl-ctrl-bottom-right) {
		transition-property: opacity;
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
		outline: 2px solid var(--accent);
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
		background: rgb(var(--panel-rgb) / 0.85);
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
		.ripple {
			display: none;
		}
		.selected-bus-cue,
		.selected-branch-halo,
		.selected-branch-line {
			animation: none;
		}
	}
</style>
