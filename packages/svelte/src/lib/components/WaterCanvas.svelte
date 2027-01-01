<script lang="ts">
	import { labelFont } from '../label-font.svelte.js';
	import WaterTooltip from './WaterTooltip.svelte';
	/** The water diagram (experimental): the network in its own drawing or a
	 * generated layout, with tank, reservoir, pump, and valve symbols, labels,
	 * selection, and the shown instant of a run, in place of the map. */
	import type { Deck, OrthographicView, OrthographicViewState, PickingInfo } from '@deck.gl/core';
	import { onMount, tick, untrack } from 'svelte';
	import { getAppState, getController } from '../context.svelte.js';
	import { placeLandmarks } from '../diagram/landmarks.js';
	import { pressureZones, traceToSupply, zoneName } from '../water-zones.js';
	import {
		DEFAULT_LIMITS,
		WATER_VIEWS,
		headlossPerKm,
		linkStress,
		pressureBand,
		pressureState,
		readLimits,
		runExtremes,
		tankState,
		velocity,
		type LinkStress,
		type PressureState,
		type WaterLimits,
		type WaterView
	} from '../water-views.js';
	import { priceColor, priceGradient, sensColor, sensGradient } from '../colors.js';
	import { sequential } from '../palette.svelte.js';
	import { placeLabels, type LabelState } from '../diagram/value-labels.js';
	import {
		fitBounds,
		zoomAtCenter,
		freeInsets,
		maxZoomFor,
		MIN_ZOOM,
		type DiagramCamera
	} from '../diagram/camera.js';
	import { getPanelLayout } from '../panels.svelte.js';
	import type { WaterCase } from '../water.svelte.js';
	import {
		basin,
		bowTie,
		checkMark,
		hasDrawing,
		isRegulating,
		linkSymbol,
		nodeSymbol,
		pilot,
		waterDiagram,
		waterMarkers,
		type WaterMarker,
		waterDiagramAsync,
		type DiagramLink,
		type DiagramNode,
		type WaterDiagram,
		type WaterDiagramLayout
	} from '../water-diagram.js';
	import {
		WATER_NODE_FILL,
		waterLinkColor,
		waterLinkTip,
		waterNodeTip,
		waterShown,
		zoneColor
	} from '../water-style.js';
	import { quantity } from '../format.js';
	import type { RGBA } from '../colors.js';
	import { NO_FLOW } from '../water.svelte.js';
	import { BASEMAP_STYLE } from '../diagram/basemap.js';
	import { basemapCredit, type BasemapSpec } from '../basemap.js';
	import { BasemapUnderlay } from './schematic/basemap-underlay.svelte.js';
	import { StoredFlag } from './schematic/view-prefs.svelte.js';

	/** Without a basemap from the map: the keyless CARTO style. */
	const DEFAULT_BASEMAP: BasemapSpec = {
		primary: BASEMAP_STYLE,
		fallback: null,
		hideLabels: false,
		primaryProvider: 'carto',
		fallbackProvider: null
	};

	let {
		c,
		theme = 'light',
		basemap: basemapSpec = DEFAULT_BASEMAP,
		onclose
	}: {
		c: WaterCase;
		theme?: 'light' | 'dark';
		/** The main map's basemap, so both backgrounds look the same. */
		basemap?: BasemapSpec;
		onclose: () => void;
	} = $props();

	const app = getAppState();
	const ctrl = getController();
	const panels = getPanelLayout();

	const drawable = $derived(hasDrawing(c.network));
	let layout = $state<WaterDiagramLayout>('drawing');
	$effect.pre(() => {
		if (!drawable && layout === 'drawing') layout = 'schematic';
	});
	let labels = $state(true);
	/** The diagram on screen. A drawing is immediate; a schematic is laid out
	 * in slices that keep the page responsive, the previous diagram staying
	 * up meanwhile. */
	let geometry = $state.raw<WaterDiagram | null>(null);
	/** Layout progress (0 to 1) while a schematic is laid out. */
	let layingOut = $state<number | null>(null);
	let layoutError = $state<string | null>(null);
	/** The file's coordinates are longitude and latitude (named, or as
	 * stated): the drawing is then in Web Mercator, over map tiles. */
	const geographic = $derived(c.coordsKind === 'geographic');
	$effect(() => {
		const network = c.network;
		const which = layout;
		if (which === 'drawing') {
			geometry = waterDiagram(network, which, undefined, { geographic });
			layingOut = null;
			return;
		}
		const abort = new AbortController();
		layingOut = 0;
		waterDiagramAsync(network, which, {
			signal: abort.signal,
			onProgress: (done) => (layingOut = done)
		}).then(
			(g) => {
				if (abort.signal.aborted) return;
				geometry = g;
				layingOut = null;
				layoutError = null;
			},
			(e: unknown) => {
				// A cancelled layout is replaced by the next; a failed one says so
				// and keeps the previous diagram.
				if (abort.signal.aborted) return;
				layingOut = null;
				layoutError = e instanceof Error ? e.message : String(e);
			}
		);
		return () => abort.abort();
	});
	// Layer data that changes only with the diagram: built once per diagram,
	// so a zoom or a new instant hands deck.gl the same arrays and it
	// recomputes only the attributes whose triggers changed.
	const junctions = $derived(geometry?.nodes.filter((n) => n.kind === 'junction') ?? []);
	/** Sources, pumps, valves, closed pipes and check valves, by tier. */
	const markers = $derived(geometry ? waterMarkers(geometry) : []);

	let canvas = $state<HTMLCanvasElement | null>(null);
	let toolbarHeight = $state(0);
	let legendHeight = $state(0);
	let legendWidth = $state(0);
	let legendOpen = $state(false);
	let keyboardTarget: HTMLDivElement;
	let more: HTMLDetailsElement | undefined = $state();
	let restoreSheet = false;
	// Close the sheet on entry into a compact viewport. Reopening it
	// afterwards is a deliberate choice, even while the diagram stays open.
	$effect(() => {
		if (!panels.compact) return;
		untrack(() => {
			if (panels.drawer === 'network') {
				restoreSheet = true;
				panels.drawer = null;
			}
		});
	});
	onMount(() => {
		const before = document.activeElement;
		const opened = c;
		const host = keyboardTarget.closest('.tellegen');
		const stage = keyboardTarget.parentElement;
		keyboardTarget.focus({ preventScroll: true });
		const dismiss = (event: KeyboardEvent) => {
			if (event.key !== 'Escape' || !more?.open || !more.contains(event.target as Node)) return;
			event.preventDefault();
			more.open = false;
			more.querySelector('summary')?.focus();
		};
		stage?.addEventListener('keydown', dismiss);
		return () => {
			stage?.removeEventListener('keydown', dismiss);
			const restore =
				restoreSheet && panels.compact && !panels.drawer && app.activeWater === opened;
			if (restore) panels.drawer = 'network';
			if (!stage?.contains(document.activeElement) && document.activeElement !== document.body)
				return;
			// A compact sheet remounts its button after the diagram closes.
			// Leave focus alone when another action already moved it.
			void tick().then(() => {
				if (
					app.activeWater !== opened ||
					opened.diagram ||
					(document.activeElement !== document.body && !stage?.contains(document.activeElement))
				)
					return;
				const opener =
					before instanceof HTMLElement && before.isConnected && before !== document.body
						? before
						: host?.querySelector<HTMLButtonElement>('[data-testid="water-diagram-toggle"]');
				opener?.focus({ preventScroll: true });
			});
		};
	});
	let width = $state(0);
	let height = $state(0);
	let deck = $state.raw<Deck<OrthographicView> | null>(null);
	let modules: {
		core: typeof import('@deck.gl/core');
		layers: typeof import('@deck.gl/layers');
	} | null = null;
	let camera = $state<DiagramCamera>({ target: [0, 0, 0], zoom: 0 });

	/** Map tiles under a geographic drawing, as on the main map and in the
	 * multiconductor diagram: they fade in with the drawing and out with the
	 * schematic, which is not geography. */
	const basemapPref = new StoredFlag('tellegen.water.basemap', ['on', 'off'], true);
	let mapBox = $state<HTMLDivElement>();
	const basemapWanted = $derived(
		basemapPref.value && layout === 'drawing' && !!geometry?.mercatorOrigin
	);
	const underlay = new BasemapUnderlay(() => ({
		allowed: app.mapPrivacy.allowed,
		wanted: basemapWanted,
		container: mapBox,
		spec: basemapSpec,
		origin: geometry?.mercatorOrigin ?? null,
		camera,
		size: [width, height]
	}));

	const toolLeft = $derived(
		panels.compact
			? 'var(--tellegen-dock-left, 12px)'
			: `calc(var(--tellegen-dock-left, 16px) + ${panels.dockWidth('left') + 8}px)`
	);
	const freeArea = () =>
		freeInsets({
			compact: panels.compact,
			top: panels.top,
			dockWidth: (side) => panels.dockWidth(side),
			sheetInset: app.sheetInset
		});
	/** Fit the drawing in the free area, below the toolbar and the legend,
	 * with room for the symbols and labels at the edges. */
	const fitInsets = () => {
		const free = freeArea();
		const beside = panels.compact && legendOpen && height < 480 && width > 580;
		return {
			top: panels.top + 8 + toolbarHeight + 6 + (beside ? 0 : legendHeight) + 34,
			right: free.right + (panels.compact ? 48 : 40),
			// On a phone the sheet inset already includes the dock below it.
			bottom: panels.compact
				? Math.max(free.bottom, app.dockInset) + 16
				: free.bottom + app.dockInset + 24,
			left: free.left + 32 + (beside ? legendWidth : 0)
		};
	};
	const fit = () => {
		const bounds = geometry?.bounds ?? [0, 0, 1, 1];
		return fitBounds(bounds, { width, height }, fitInsets(), maxZoomFor(bounds));
	};

	/** deck.gl ignores an initial view identical to the previous request,
	 * even after the user has panned or zoomed away from it. */
	let cameraSeq = 0;
	let moved = false;
	function setCamera(next: DiagramCamera, fitting = false) {
		moved = !fitting;
		hover = null;
		camera = next;
		const view: OrthographicViewState & { seq: number } = {
			...next,
			seq: ++cameraSeq,
			minZoom: MIN_ZOOM,
			maxZoom: maxZoomFor(geometry?.bounds ?? [0, 0, 1, 1])
		};
		deck?.setProps({ initialViewState: view });
	}

	/** Drawing units per screen pixel, and whether junctions are far enough
	 * apart on screen to draw (`dots`) and to name (`legible`). Both flip
	 * rarely, so what depends on them is rebuilt only then. */
	const dots = $derived(geometry ? geometry.typicalLength * 2 ** camera.zoom > 7 : false);
	const legible = $derived(geometry ? geometry.typicalLength * 2 ** camera.zoom > 34 : false);

	/** The markers placed for the current view: sources always, then by tier
	 * within the budget, one per screen cell; the selection is always shown. */
	const MARKER_BUDGET = 60;
	const placed: WaterMarker[] = $derived.by(() => {
		const all = markers;
		const [w, h] = [width, height];
		const { target, zoom } = camera;
		const sel = c.selectedLinkId ?? c.selectedNodeId;
		if (!all.length || !w || !h) return [];
		const scale = 2 ** zoom;
		const toScreen = (x: number, y: number): [number, number] => [
			(x - target[0]) * scale + w / 2,
			(y - target[1]) * scale + h / 2
		];
		const ranked = sel
			? [...all.filter((m) => m.id === sel).map((m) => ({ ...m, tier: 0 })), ...all]
			: all;
		const seen = new Set<string>();
		return placeLandmarks(ranked, toScreen, {
			width: w,
			height: h,
			budget: MARKER_BUDGET
		}).filter((m) => {
			const key = `${m.kind}:${m.id}`;
			if (seen.has(key)) return false;
			seen.add(key);
			return true;
		});
	});

	/** Junction labels only near the view: a window twice its size, moved
	 * only when the view leaves it, so panning does not re-lay text out for
	 * a network of tens of thousands of junctions every frame. */
	let labelWindow = $state.raw<[number, number, number, number] | null>(null);
	$effect(() => {
		const { target, zoom } = camera;
		if (!dots || !width || !height) {
			labelWindow = null;
			return;
		}
		const half = [width / 2 ** zoom / 2, height / 2 ** zoom / 2];
		const view = [
			target[0] - half[0]!,
			target[1] - half[1]!,
			target[0] + half[0]!,
			target[1] + half[1]!
		];
		const win = untrack(() => labelWindow);
		if (win && view[0]! >= win[0] && view[1]! >= win[1] && view[2]! <= win[2] && view[3]! <= win[3])
			return;
		labelWindow = [
			target[0] - 2 * half[0]!,
			target[1] - 2 * half[1]!,
			target[0] + 2 * half[0]!,
			target[1] + 2 * half[1]!
		];
	});
	const inWindow = (x: number, y: number, win: [number, number, number, number]) =>
		x >= win[0] && x <= win[2] && y >= win[1] && y <= win[3];
	/** The previous list while its key is unchanged, so deck.gl keeps its
	 * laid-out text while the view pans. */
	function keep<T>(
		cache: { key: string; value: T[]; source?: unknown },
		key: string,
		make: () => T[],
		source: unknown = geometry
	): T[] {
		if (cache.key !== key || cache.source !== source) {
			cache.source = source;
			cache.key = key;
			cache.value = make();
		}
		return cache.value;
	}
	const nodeLabelCache = { key: '', value: [] as DiagramNode[] };
	const linkLabelCache = { key: '', value: [] as DiagramLink[] };
	const placedKey = (pick: (m: WaterMarker) => boolean) =>
		placed
			.filter(pick)
			.map((m) => m.id)
			.join('\u0000');
	const labelled = $derived.by(() => {
		const key = [
			geometry?.bounds.join(),
			labels,
			labelWindow?.join(),
			legible,
			c.selectedNodeId,
			legible || !zoneLabels.length,
			placedKey((m) => !!m.node)
		].join('|');
		return keep(nodeLabelCache, key, () => nodeLabels());
	});
	function nodeLabels(): DiagramNode[] {
		const selected = geometry?.nodes.filter((n) => n.id === c.selectedNodeId) ?? [];
		if (!labels) return selected;
		// Zoomed out, the zone labels name the supplies; sources are named
		// once junctions are, or always if there are no zone labels.
		const sources =
			legible || !zoneLabels.length ? placed.flatMap((m) => (m.node ? [m.node] : [])) : [];
		const win = labelWindow;
		const near =
			win && legible
				? junctions.filter((n) => n.id !== c.selectedNodeId && inWindow(n.px, n.py, win))
				: [];
		return [...sources.filter((n) => n.id !== c.selectedNodeId), ...near, ...selected];
	}
	const linkLabels = $derived.by(() => {
		const key = [
			geometry?.bounds.join(),
			labels,
			labelWindow?.join(),
			legible,
			c.selectedLinkId,
			placedKey((m) => !!m.link)
		].join('|');
		return keep(linkLabelCache, key, () => linkLabelList());
	});
	function linkLabelList(): DiagramLink[] {
		const selected = geometry?.links.filter((l) => l.id === c.selectedLinkId) ?? [];
		if (!labels) return selected;
		const marked = placed.flatMap((m) => (m.link && m.id !== c.selectedLinkId ? [m.link] : []));
		const win = labelWindow;
		const pipes =
			win && legible && (geometry?.links.length ?? 0) < 4000
				? (geometry?.links.filter(
						(l) =>
							l.kind === 'pipe' &&
							!l.closed &&
							!l.check_valve &&
							l.id !== c.selectedLinkId &&
							inWindow(l.mid[0], l.mid[1], win)
					) ?? [])
				: [];
		return [...marked, ...pipes, ...selected];
	}

	const shown = $derived(c.step ? waterShown(c) : null);
	const tankRange = $derived(new Map(c.network.tanks.map((t) => [t.id, t])));

	/** Pressure zones, as stated: coloured and named while no run is shown. */
	const zones = $derived(pressureZones(c.network));
	/** Each zone with junctions: its label's anchor (the junction nearest
	 * the zone's centre) and its size. */
	const zoneAnchors = $derived.by(() => {
		const g = geometry;
		if (!g) return [];
		const at = new Map(g.nodes.map((n) => [n.id, n]));
		return zones.zones.flatMap((z) => {
			const js = z.nodes.flatMap((id) => {
				const n = at.get(id);
				return n && n.kind === 'junction' ? [n] : [];
			});
			if (js.length < 3) return [];
			const mx = js.reduce((a, n) => a + n.px, 0) / js.length;
			const my = js.reduce((a, n) => a + n.py, 0) / js.length;
			let best = js[0]!;
			for (const n of js)
				if (Math.hypot(n.px - mx, n.py - my) < Math.hypot(best.px - mx, best.py - my)) best = n;
			return [{ zone: z.index, x: best.px, y: best.py, tier: 1, weight: js.length }];
		});
	});
	/** A zone's hydraulic grade: the median junction head at the shown
	 * instant, else its highest reservoir or tank head. */
	function zoneGrade(index: number): number | null {
		const z = zones.zones[index];
		if (!z) return null;
		const s = shown;
		if (s) {
			const heads = z.nodes.flatMap((id) => {
				const h = c.nodeById.get(id)?.kind === 'junction' ? s.head(id) : null;
				return h === null ? [] : [h];
			});
			if (!heads.length) return null;
			heads.sort((a, b) => a - b);
			return heads[Math.floor(heads.length / 2)]!;
		}
		const fixed = z.sources.flatMap((id) => {
			const h = c.nodeById.get(id)?.fixed_head;
			return h === null || h === undefined ? [] : [h];
		});
		return fixed.length ? Math.max(...fixed) : null;
	}
	/** Zone labels for the view: while zoomed out (junction names take over
	 * as they become legible), the largest zones first, one per wide cell. */
	let zoneLabels = $state.raw<{ zone: number; x: number; y: number; text: string }[]>([]);
	$effect(() => {
		const anchors = zoneAnchors;
		const { target, zoom } = camera;
		const [w, h] = [width, height];
		void shown?.key;
		if (!labels || legible || drawn !== 'network' || !anchors.length || !w || !h) {
			zoneLabels = [];
			return;
		}
		const scale = 2 ** zoom;
		const toScreen = (x: number, y: number): [number, number] => [
			(x - target[0]) * scale + w / 2,
			(y - target[1]) * scale + h / 2
		];
		zoneLabels = placeLandmarks(anchors, toScreen, {
			width: w,
			height: h,
			cell: 70,
			budget: 24
		}).map((a) => {
			const z = zones.zones[a.zone]!;
			const grade = untrack(() => zoneGrade(a.zone));
			return {
				zone: a.zone,
				x: a.x,
				y: a.y,
				text: grade === null ? zoneName(z) : `${zoneName(z)}, HGL ${quantity(grade, 'm')}`
			};
		});
	});

	/** "Trace to supply": the hovered junction (else the selected one) and
	 * the way water reaches it, along the shown instant's flows or, without
	 * a run, the shortest paths in its zone. */
	const tracePref = new StoredFlag('tellegen.water.trace', ['on', 'off'], true);
	// The downstream end can change while the pointer stays over a pipe.
	const hoverNode = $derived.by(() => {
		const hit = hover?.hit;
		if (!hit) return null;
		if (hit.kind === 'node') return hit.id;
		const link = linkById.get(hit.id);
		if (!link) return null;
		return (shown?.flow(link.id) ?? 0) < 0 ? link.from : link.to;
	});
	const traceFrom = $derived(tracePref.value ? (hoverNode ?? c.selectedNodeId) : null);
	const trace = $derived.by(() => {
		const from = traceFrom;
		if (!from || c.nodeById.get(from)?.kind !== 'junction') return null;
		const s = shown;
		return traceToSupply(c.network, zones, from, s ? (id) => s.flow(id) : undefined, NO_FLOW);
	});
	const geometryLinks = $derived(new Map(geometry?.links.map((l) => [l.id, l]) ?? []));
	const traced = $derived(
		trace ? [...trace.links].flatMap((id) => geometryLinks.get(id) ?? []) : []
	);

	// ===== Views: what the diagram shows of a run =====
	const VIEW_KEY = 'tellegen.water.view';
	const LIMITS_KEY = 'tellegen.water.limits';
	function stored(key: string): string | null {
		try {
			return globalThis.localStorage?.getItem(key) ?? null;
		} catch {
			return null;
		}
	}
	function store(key: string, value: string) {
		try {
			globalThis.localStorage?.setItem(key, value);
		} catch {
			// Storage may be denied; the choice lasts the session.
		}
	}
	let view = $state<WaterView>(
		WATER_VIEWS.find((v) => v.value === stored(VIEW_KEY))?.value ?? 'network'
	);
	function setView(next: WaterView) {
		limitMessage = '';
		if (panels.compact) legendOpen = false;
		view = next;
		store(VIEW_KEY, next);
	}
	let limits = $state<WaterLimits>(
		readLimits(
			(() => {
				try {
					return JSON.parse(stored(LIMITS_KEY) ?? 'null');
				} catch {
					return null;
				}
			})()
		)
	);
	let limitMessage = $state('');
	function setLimit(key: keyof WaterLimits, input: HTMLInputElement) {
		const value = input.valueAsNumber;
		const invalidPressure =
			(key === 'minPressure' && value >= limits.maxPressure) ||
			(key === 'maxPressure' && value <= limits.minPressure);
		const positive = key === 'maxVelocity' || key === 'maxHeadloss';
		if (!Number.isFinite(value) || value < 0 || invalidPressure || (positive && value === 0)) {
			input.value = String(limits[key]);
			limitMessage = invalidPressure
				? 'The lower pressure must be below the upper pressure.'
				: positive
					? 'Enter a positive limit.'
					: 'Enter a nonnegative limit.';
			return;
		}
		limitMessage = '';
		const next = { ...limits, [key]: value };
		limits = next;
		store(LIMITS_KEY, JSON.stringify(next));
	}
	const limitsKey = $derived(JSON.stringify(limits));
	/** Extremes over the run instead of the shown instant. */
	const worstPref = new StoredFlag('tellegen.water.worst', ['on', 'off'], false);
	/** The view drawn: a state view needs a run on screen. */
	const drawn = $derived<WaterView>(shown ? view : 'network');
	const worst = $derived(worstPref.value && drawn !== 'network' && drawn !== 'head');
	const extremes = $derived(worst && c.run ? runExtremes(c.network, c.run, NO_FLOW) : null);
	const linkEnds = $derived(new Map(c.network.links.map((l) => [l.id, l])));

	/** A junction's pressure in the drawn view: at the shown instant, or over
	 * the run the extreme further from the middle of the service band. */
	function pressureOf(id: string, elevation: number): number | null {
		const s = shown;
		if (!s) return null;
		if (extremes) {
			const i = c.runIndex?.nodes.get(id);
			if (i === undefined) return null;
			const lo = extremes.minPressure[i]!;
			const hi = extremes.maxPressure[i]!;
			if (Number.isNaN(lo)) return null;
			return Math.abs(pressureBand(lo, limits)) >= Math.abs(pressureBand(hi, limits)) ? lo : hi;
		}
		return s.pressure(id, elevation);
	}
	function magnitude(l: DiagramLink) {
		const i = c.runIndex?.links.get(l.id);
		return extremes && i !== undefined ? extremes.maxFlow[i]! : Math.abs(shown?.flow(l.id) ?? 0);
	}
	function level(id: string) {
		const i = c.runIndex?.nodes.get(id);
		if (drawn === 'stress' && extremes && i !== undefined) {
			const h = extremes.tankHead[i]!;
			return Number.isNaN(h) ? null : h;
		}
		return shown?.head(id) ?? null;
	}
	function stressOf(l: DiagramLink) {
		const i = c.runIndex?.links.get(l.id);
		return linkStress(
			velocityOf(l),
			headlossOf(l),
			limits,
			extremes && i !== undefined ? extremes.minVelocity[i] : undefined
		);
	}
	function velocityOf(l: DiagramLink): number | null {
		const s = shown;
		if (!s) return null;
		if (extremes) {
			const k = c.runIndex?.links.get(l.id);
			const v = k === undefined ? NaN : extremes.maxVelocity[k]!;
			return Number.isNaN(v) ? null : v;
		}
		return velocity(l.diameter, s.flow(l.id));
	}
	function headlossOf(l: DiagramLink): number | null {
		const s = shown;
		if (!s || l.kind !== 'pipe') return null;
		if (extremes) {
			const k = c.runIndex?.links.get(l.id);
			const v = k === undefined ? NaN : extremes.maxHeadloss[k]!;
			return Number.isNaN(v) ? null : v;
		}
		// No flow, no friction: a shut link's head difference is not a loss.
		if (Math.abs(s.flow(l.id)) < NO_FLOW) return null;
		const a = s.head(l.from);
		const b = s.head(l.to);
		return a === null || b === null ? null : headlossPerKm(l.length, a, b);
	}
	/** The Head view's ramp: the shown instant's junction heads from the 2nd
	 * to the 98th percentile, so one high source does not wash the rest out;
	 * heads beyond take the ends of the ramp. */
	const headRange = $derived.by(() => {
		const s = shown;
		if (!s || drawn !== 'head') return null;
		const heads: number[] = [];
		for (const n of junctions) {
			const h = s.head(n.id);
			if (h !== null && Number.isFinite(h)) heads.push(h);
		}
		if (!heads.length) return null;
		heads.sort((a, b) => a - b);
		const at = (p: number) => heads[Math.round(p * (heads.length - 1))]!;
		return { lo: at(0.02), hi: at(0.98) };
	});
	/** Largest pipe diameter, for the Network view's widths. */
	const maxDiameter = $derived(
		Math.max(1e-3, ...c.network.links.map((l) => (l.kind === 'pipe' ? (l.diameter ?? 0) : 0)))
	);

	const DANGER: RGBA = [179, 38, 30, 255];
	const WARNING: RGBA = [176, 120, 0, 255];
	const HIGH: RGBA = [96, 40, 150, 255];
	const STAGNANT: RGBA = [96, 150, 205, 230];
	const FAINT: RGBA = [150, 158, 168, 130];
	const PRESSURE_INK: Record<PressureState, RGBA | null> = {
		negative: [110, 16, 16, 255],
		low: DANGER,
		high: HIGH,
		ok: null
	};
	const STRESS_INK: Record<LinkStress, RGBA> = {
		fast: DANGER,
		steep: WARNING,
		stagnant: STAGNANT,
		ok: FAINT
	};

	/** Counts for the legend: how many elements each limit flags. */
	const flagged = $derived.by(() => {
		const counts = { negative: 0, low: 0, high: 0, fast: 0, steep: 0, stagnant: 0 };
		if (!shown || drawn === 'network' || drawn === 'head') return counts;
		void limitsKey;
		if (drawn === 'pressure' || drawn === 'stress')
			for (const n of junctions) {
				const p = pressureOf(n.id, n.elevation);
				if (p === null) continue;
				const st = pressureState(p, limits);
				if (st !== 'ok') counts[st]++;
			}
		if (drawn === 'stress' || drawn === 'flow')
			for (const l of geometry?.links ?? []) {
				if (l.kind !== 'pipe') continue;
				const st = stressOf(l);
				if (st !== 'ok') counts[st]++;
			}
		return counts;
	});

	/** Value labels for the drawn view, worst first: every candidate, sorted
	 * once per instant; each frame places those near the view. */
	type ValueLabel = {
		id: string;
		x: number;
		y: number;
		text: string;
		state: LabelState;
		priority: number;
	};
	const valueCandidates = $derived.by((): ValueLabel[] => {
		const g = geometry;
		if (!g || !shown || drawn === 'network' || drawn === 'head') return [];
		void limitsKey;
		void shown.key;
		const out: ValueLabel[] = [];
		if (drawn === 'pressure' || drawn === 'stress')
			for (const n of junctions) {
				const p = pressureOf(n.id, n.elevation);
				if (p === null) continue;
				const st = pressureState(p, limits);
				if (drawn === 'stress' && st === 'ok') continue;
				out.push({
					id: n.id,
					x: n.px,
					y: n.py,
					text: quantity(p, 'm'),
					state: st === 'ok' ? 'normal' : 'violation',
					priority: Math.abs(pressureBand(p, limits))
				});
			}
		if (drawn === 'flow' || drawn === 'stress')
			for (const l of g.links) {
				const v = velocityOf(l);
				const hl = headlossOf(l);
				const st = stressOf(l);
				// Standing water is a tint, not a label: most mains run slowly at night.
				if (drawn === 'stress' && (st === 'ok' || st === 'stagnant')) continue;
				if (v === null) continue;
				out.push({
					id: l.id,
					x: l.mid[0],
					y: l.mid[1],
					text:
						drawn === 'stress' && st === 'steep' && hl !== null
							? `${hl.toFixed(1)} m/km`
							: `${v.toFixed(2)} m/s`,
					// The Flow view ranks by speed alone; Stress by its limits.
					state:
						drawn === 'flow'
							? st === 'fast'
								? 'violation'
								: 'normal'
							: st === 'fast' || st === 'steep'
								? 'violation'
								: 'warning',
					priority: drawn === 'flow' ? v : (hl ?? 0) / limits.maxHeadloss + v / limits.maxVelocity
				});
			}
		const severity = { violation: 2, warning: 1, normal: 0 };
		return out.sort((a, b) => severity[b.state] - severity[a.state] || b.priority - a.priority);
	});
	const valueLabelCache = { key: '', value: [] as ValueLabel[] };
	const valueLabels = $derived.by(() => {
		const all = valueCandidates;
		const { target, zoom } = camera;
		const [w, h] = [width, height];
		if (!labels || !all.length || !w || !h) {
			return [];
		}
		const scale = 2 ** zoom;
		// The worst 2000, or those near a zoomed-in view: enough to fill the
		// budget, few enough to place every frame.
		const win = labelWindow;
		const pool = win ? all.filter((c) => inWindow(c.x, c.y, win)) : all.slice(0, 2000);
		const placedLabels = placeLabels(
			pool.map((c) => ({
				...c,
				screen: [(c.x - target[0]) * scale + w / 2, (c.y - target[1]) * scale + h / 2] as [
					number,
					number
				]
			})),
			{ width: w, height: h, margin: [0, 8, 0, 12] }
		);
		return keep(
			valueLabelCache,
			placedLabels.map((p) => p.id).join('\u0000') + `|${all.length}`,
			() =>
				placedLabels.map(({ id, x, y, text, state, priority }) => ({
					id,
					x,
					y,
					text,
					state,
					priority
				})),
			all
		);
	});
	/** Flow arrows near a zoomed-in view, in the Flow view. */
	const arrows = $derived.by(() => {
		const win = labelWindow;
		const s = shown;
		if (worst || drawn !== 'flow' || !win || !s || !geometry) return [];
		void s.key;
		return geometry.links.filter(
			(l) => inWindow(l.mid[0], l.mid[1], win) && Math.abs(s.flow(l.id)) >= NO_FLOW
		);
	});

	type Hit = { kind: 'node'; id: string } | { kind: 'link'; id: string };
	type Poly = { polygon: [number, number][]; color: RGBA; line?: RGBA; hit: Hit };
	type Line = { path: [number, number][]; color: RGBA; hit: Hit };

	function layers() {
		const g = geometry;
		if (!modules || !g) return [];
		const { PathLayer, ScatterplotLayer, SolidPolygonLayer, PolygonLayer, TextLayer } =
			modules.layers;
		const unit = 2 ** -camera.zoom;
		const s = shown;
		const selNode = c.selectedNodeId;
		const selLink = c.selectedLinkId;
		const ink: RGBA = theme === 'dark' ? [230, 233, 238, 255] : [30, 34, 40, 255];
		const paper: RGBA = theme === 'dark' ? [24, 27, 32, 255] : [255, 255, 255, 255];
		const selected: RGBA = [39, 71, 184, 255];
		const water: RGBA = [86, 150, 214, 230];
		const key = `${s?.key}|${selNode}|${selLink}|${theme}|${sequential.id}`;
		/** No flow at the shown instant, else closed as stated. */
		const isShut = (l: DiagramLink) => (s ? magnitude(l) < NO_FLOW : l.closed);
		/** Without a run, pipes inside a zone take its colour. */
		const zoneOf = (l: DiagramLink) => (s ? undefined : zones.linkZone.get(l.id));
		const v = drawn;
		/** Equipment keeps its kind's colour in every view. */
		const kindColor = (l: DiagramLink): RGBA => {
			const z = l.kind === 'pipe' && !l.closed ? zoneOf(l) : undefined;
			return z === undefined ? waterLinkColor(l.kind, isShut(l)) : zoneColor(z);
		};
		const linkColor = (l: DiagramLink): RGBA => {
			if (l.id === selLink) return selected;
			if (l.kind !== 'pipe' || v === 'network') return kindColor(l);
			if (v === 'flow') {
				const vel = velocityOf(l);
				if (vel === null || isShut(l)) return FAINT;
				return vel > limits.maxVelocity
					? DANGER
					: priceColor(0.15 + 0.85 * Math.min(1, vel / limits.maxVelocity), theme);
			}
			if (v === 'stress') return STRESS_INK[stressOf(l)];
			if (v === 'head' && s) {
				// The mean of its ends' heads: the grade reads at every zoom,
				// before junction dots appear.
				const a = s.head(l.from);
				const b = s.head(l.to);
				const r = headRange;
				if (a === null || b === null || !r) return FAINT;
				const t = r.hi > r.lo ? ((a + b) / 2 - r.lo) / (r.hi - r.lo) : 1;
				return priceColor(0.1 + 0.9 * Math.min(1, Math.max(0, t)), theme);
			}
			return FAINT;
		};
		const linkWidth = (l: DiagramLink): number => {
			const extra = l.id === selLink ? 2 : 0;
			if (l.kind !== 'pipe') return 2.5 + extra;
			if (v === 'network')
				return 0.8 + 3.2 * Math.sqrt(Math.min(1, (l.diameter ?? 0) / maxDiameter)) + extra;
			if (v === 'flow') {
				const max = c.runScale?.maxFlow ?? 0;
				return 1.2 + (max > 0 ? (5 * magnitude(l)) / max : 0) + extra;
			}
			if (v === 'stress') {
				// Thick for the hard limits; standing water is a soft tint
				// (most mains run slowly at night).
				const st = stressOf(l);
				return (st === 'fast' || st === 'steep' ? 3.5 : 1.2) + extra;
			}
			return (v === 'head' ? 1.6 : 1.2) + extra;
		};
		/** A junction's colour and whether it is flagged (drawn at any zoom). */
		const nodeStyle = (n: DiagramNode): { fill: RGBA; flag: boolean } => {
			if (v === 'network' || !s) {
				const z = zones.nodeZone.get(n.id);
				return { fill: z === undefined ? WATER_NODE_FILL.junction! : zoneColor(z), flag: false };
			}
			if (v === 'head') {
				const h = s.head(n.id);
				const r = headRange;
				if (h === null || !r) return { fill: FAINT, flag: false };
				const t = r.hi > r.lo ? (h - r.lo) / (r.hi - r.lo) : 1;
				return { fill: priceColor(0.1 + 0.9 * Math.min(1, Math.max(0, t)), theme), flag: false };
			}
			if (v === 'flow') return { fill: FAINT, flag: false };
			const p = pressureOf(n.id, n.elevation);
			if (p === null) return { fill: FAINT, flag: false };
			const st = pressureState(p, limits);
			const ink = PRESSURE_INK[st];
			if (ink) return { fill: ink, flag: true };
			return { fill: v === 'stress' ? FAINT : sensColor(pressureBand(p, limits)), flag: false };
		};
		const viewKey = `${key}|${v}|${worst}|${limitsKey}`;
		// Neutral, so the halo reads over every zone and state colour.
		const traceInk: RGBA = theme === 'dark' ? [255, 255, 255, 110] : [20, 24, 30, 95];

		// Markers placed for this view, in screen-sized symbols.
		const fills: Poly[] = [];
		const outlines: Poly[] = [];
		const lines: Line[] = [];
		const rings: WaterMarker[] = [];
		const tanks: DiagramNode[] = [];
		for (const m of placed) {
			const hit: Hit = m.link ? { kind: 'link', id: m.id } : { kind: 'node', id: m.id };
			const l = m.link;
			if (m.kind === 'reservoir' && m.node) {
				const b = basin(m.node, 20 * unit);
				const color = m.id === selNode ? selected : (WATER_NODE_FILL.reservoir ?? ink);
				fills.push({ polygon: b.water, color: water, hit });
				lines.push({ path: b.outline, color, hit });
			} else if (m.kind === 'tank' && m.node) tanks.push(m.node);
			else if (m.kind === 'pump' && l) {
				rings.push(m);
				for (const polygon of linkSymbol(l, 11 * unit))
					fills.push({ polygon, color: linkColor(l), hit });
			} else if ((m.kind === 'regulator' || m.kind === 'valve') && l) {
				const color = linkColor(l);
				// P&ID: an open valve's bow tie is hollow, a closed one filled.
				for (const polygon of bowTie(l, 13 * unit))
					outlines.push({ polygon, color: isShut(l) ? color : paper, line: color, hit });
				if (m.kind === 'regulator') {
					const p = pilot(l, 13 * unit);
					lines.push({ path: p.stem, color, hit });
					outlines.push({ polygon: p.head, color: paper, line: color, hit });
				}
			} else if (m.kind === 'closed-pipe' && l) {
				// A closed pipe is a shut boundary valve: a small filled bow tie.
				const color = l.id === selLink ? selected : ink;
				for (const polygon of bowTie(l, 9 * unit))
					outlines.push({ polygon, color, line: color, hit });
			} else if (m.kind === 'check' && l)
				for (const polygon of checkMark(l, 10 * unit))
					fills.push({ polygon, color: linkColor(l), hit });
		}
		const levels: Poly[] = tanks.flatMap((n) => {
			const t = tankRange.get(n.id);
			const h = level(n.id);
			if (!t || h === null || !(t.max_head > t.min_head)) return [];
			const f = (h - t.min_head) / (t.max_head - t.min_head);
			return [
				{
					polygon: nodeSymbol(n, 18 * unit, f),
					color: WATER_NODE_FILL.tank!,
					hit: { kind: 'node' as const, id: n.id }
				}
			];
		});
		const placedKey = placed.length ? `${placed[0]!.id}|${placed.length}|${unit}` : '';

		return [
			// The trace: a wide halo under the links it follows.
			new PathLayer<DiagramLink>({
				id: 'w-trace',
				data: traced,
				getPath: (l) => l.path,
				getColor: traceInk,
				getWidth: 10,
				widthUnits: 'pixels',
				capRounded: true,
				jointRounded: true,
				updateTriggers: { getColor: theme }
			}),
			new PathLayer<DiagramLink>({
				id: 'w-links',
				data: g.links,
				getPath: (l) => l.path,
				getColor: linkColor,
				getWidth: linkWidth,
				widthUnits: 'pixels',
				capRounded: true,
				jointRounded: true,
				pickable: true,
				autoHighlight: true,
				highlightColor: [255, 200, 60, 160],
				updateTriggers: { getColor: viewKey, getWidth: viewKey }
			}),
			// Flow arrows: one per link near the view, pointing downstream.
			new SolidPolygonLayer<DiagramLink>({
				id: 'w-arrows',
				data: arrows,
				getPolygon: (l) => {
					const q = s?.flow(l.id) ?? 0;
					const tri = linkSymbol({ ...l, kind: 'pump' }, 8 * unit)[0]!;
					// Reversed flow: the triangle mirrored about the midpoint.
					return q >= 0
						? tri
						: tri.map(([x, y]) => [2 * l.mid[0] - x, 2 * l.mid[1] - y] as [number, number]);
				},
				getFillColor: ink,
				updateTriggers: { getPolygon: `${unit}|${s?.key}`, getFillColor: theme }
			}),
			// Junctions: dots once they are apart on screen; the selection
			// always. Hidden dots keep their place, so the arrays never change.
			new ScatterplotLayer<DiagramNode>({
				id: 'w-junctions',
				data: junctions,
				getPosition: (n) => [n.px, n.py],
				getRadius: (n) => {
					if (n.id === selNode) return s ? 6.5 : 5;
					const { flag } = nodeStyle(n);
					return flag ? (dots ? 4.5 : 3) : dots ? (s ? 4.5 : 3.5) : 0;
				},
				radiusUnits: 'pixels',
				getFillColor: (n) => nodeStyle(n).fill,
				stroked: true,
				getLineColor: (n) => (n.id === selNode ? selected : [70, 80, 92, 220]),
				getLineWidth: (n) => (n.id === selNode ? 2.5 : 1),
				lineWidthUnits: 'pixels',
				pickable: true,
				autoHighlight: true,
				highlightColor: [255, 200, 60, 200],
				updateTriggers: {
					getRadius: `${viewKey}|${dots}`,
					getFillColor: viewKey,
					getLineColor: key,
					getLineWidth: key
				}
			}),
			new ScatterplotLayer<WaterMarker>({
				id: 'w-pump-rings',
				data: rings,
				getPosition: (m) => m.link!.mid,
				getRadius: 9,
				radiusUnits: 'pixels',
				getFillColor: paper,
				stroked: true,
				getLineColor: (m) => linkColor(m.link!),
				getLineWidth: 2,
				lineWidthUnits: 'pixels',
				pickable: true,
				updateTriggers: { getLineColor: key, getFillColor: theme }
			}),
			new PolygonLayer<DiagramNode>({
				id: 'w-tanks',
				data: tanks,
				getPolygon: (n) => nodeSymbol(n, 18 * unit),
				getFillColor: () => (levels.length ? paper : WATER_NODE_FILL.tank!),
				stroked: true,
				getLineColor: (n) => {
					if (n.id === selNode) return selected;
					const t = tankRange.get(n.id);
					const h = level(n.id);
					if (v === 'stress' && t && h !== null && tankState(h, t.min_head, t.max_head) !== 'ok')
						return DANGER;
					return WATER_NODE_FILL.tank!;
				},
				getLineWidth: (n) => (n.id === selNode ? 3 : 2),
				lineWidthUnits: 'pixels',
				pickable: true,
				updateTriggers: {
					getPolygon: unit,
					getFillColor: key,
					getLineColor: viewKey,
					getLineWidth: key
				}
			}),
			new SolidPolygonLayer<Poly>({
				id: 'w-tank-levels',
				data: levels,
				getPolygon: (p) => p.polygon,
				getFillColor: (p) => p.color
			}),
			new PolygonLayer<Poly>({
				id: 'w-marker-outlines',
				data: outlines,
				getPolygon: (p) => p.polygon,
				getFillColor: (p) => p.color,
				stroked: true,
				getLineColor: (p) => p.line ?? p.color,
				getLineWidth: 1.6,
				lineWidthUnits: 'pixels',
				pickable: true,
				updateTriggers: { getFillColor: `${key}|${placedKey}` }
			}),
			new SolidPolygonLayer<Poly>({
				id: 'w-marker-fills',
				data: fills,
				getPolygon: (p) => p.polygon,
				getFillColor: (p) => p.color,
				pickable: true
			}),
			new PathLayer<Line>({
				id: 'w-marker-lines',
				data: lines,
				getPath: (p) => p.path,
				getColor: (p) => p.color,
				getWidth: 2,
				widthUnits: 'pixels',
				capRounded: true,
				jointRounded: true,
				pickable: true
			}),
			new TextLayer<ValueLabel>({
				id: 'w-value-labels',
				data: valueLabels,
				getPosition: (l) => [l.x, l.y],
				getText: (l) => l.text,
				getSize: 11,
				sizeUnits: 'pixels',
				getColor: (l) => (l.state === 'violation' ? DANGER : l.state === 'warning' ? WARNING : ink),
				getPixelOffset: [8, 0],
				getTextAnchor: 'start',
				getAlignmentBaseline: 'center',
				fontFamily: labelFont(),
				fontWeight: 600,
				outlineWidth: 3,
				outlineColor: paper,
				fontSettings: { sdf: true },
				updateTriggers: { getColor: theme, outlineColor: theme }
			}),
			new TextLayer<(typeof zoneLabels)[number]>({
				id: 'w-zone-labels',
				data: zoneLabels,
				getPosition: (z) => [z.x, z.y],
				getText: (z) => z.text,
				getSize: 12,
				sizeUnits: 'pixels',
				getColor: (z) => {
					const [r, g2, b] = zoneColor(z.zone);
					// Darkened for text on paper.
					return theme === 'dark' ? [r, g2, b, 255] : [r * 0.7, g2 * 0.7, b * 0.7, 255];
				},
				getTextAnchor: 'middle',
				getAlignmentBaseline: 'center',
				fontFamily: labelFont(),
				fontWeight: 600,
				outlineWidth: 4,
				outlineColor: paper,
				fontSettings: { sdf: true },
				updateTriggers: { getColor: theme, outlineColor: theme }
			}),
			new TextLayer<DiagramNode>({
				id: 'w-node-labels',
				data: labelled,
				getPosition: (n) => [n.px, n.py],
				getText: (n) => n.id,
				getSize: (n) => (n.kind === 'junction' ? 12 : 13),
				sizeUnits: 'pixels',
				getColor: ink,
				getPixelOffset: (n) => [0, n.kind === 'junction' ? -11 : -18],
				getTextAnchor: 'middle',
				getAlignmentBaseline: 'bottom',
				fontFamily: labelFont(),
				fontWeight: 600,
				outlineWidth: 2,
				outlineColor: paper,
				fontSettings: { sdf: true },
				updateTriggers: { getColor: theme, outlineColor: theme }
			}),
			new TextLayer<DiagramLink>({
				id: 'w-link-labels',
				data: linkLabels,
				getPosition: (l) => l.mid,
				// A regulating valve carries its type beside its name: engineers
				// tell a PRV from a gate valve at a glance.
				getText: (l) =>
					isRegulating(l) && !l.id.toUpperCase().includes(l.valve!) ? `${l.valve} ${l.id}` : l.id,
				getSize: 12,
				sizeUnits: 'pixels',
				getColor: (l) => (l.kind === 'pipe' ? ink : linkColor(l)),
				// Beside the link, on its normal, so a label never sits on the line.
				getPixelOffset: (l) => {
					const d = l.kind === 'pipe' ? 6 : 14;
					return [-l.dir[1] * d, l.dir[0] * d];
				},
				getTextAnchor: (l) => (-l.dir[1] > 0.5 ? 'start' : -l.dir[1] < -0.5 ? 'end' : 'middle'),
				getAlignmentBaseline: (l) =>
					l.dir[0] > 0.5 ? 'top' : l.dir[0] < -0.5 ? 'bottom' : 'center',
				fontFamily: labelFont(),
				fontWeight: 600,
				outlineWidth: 2,
				outlineColor: paper,
				fontSettings: { sdf: true },
				updateTriggers: { getColor: key, outlineColor: theme }
			})
		];
	}

	function hitOf(info: PickingInfo): Hit | null {
		if (info.index < 0 || !info.object) return null;
		const id = info.layer?.id ?? '';
		if (id === 'w-links') return { kind: 'link', id: (info.object as DiagramLink).id };
		if (id === 'w-pump-rings') return { kind: 'link', id: (info.object as WaterMarker).id };
		if (id === 'w-marker-outlines' || id === 'w-marker-fills' || id === 'w-marker-lines')
			return (info.object as Poly | Line).hit;
		if (id === 'w-junctions' || id === 'w-tanks')
			return { kind: 'node', id: (info.object as DiagramNode).id };
		return null;
	}

	const nodeById = $derived(c.nodeById);
	const linkById = $derived(c.linkById);
	// deck.gl's built-in tooltip only refreshes on a pointer move. Keep the
	// pick, so a stationary pointer follows playback and keyboard scrubbing.
	let hover = $state.raw<{ hit: Hit; x: number; y: number } | null>(null);
	const tooltip = $derived.by(() => {
		if (!hover) return null;
		const { hit, x, y } = hover;
		const tip =
			hit.kind === 'node'
				? nodeById.get(hit.id) && waterNodeTip(c, nodeById.get(hit.id)!)
				: linkById.get(hit.id) && waterLinkTip(c, linkById.get(hit.id)!);
		if (!tip) return null;
		const free = freeArea();
		const left = x > (width + free.left - free.right) / 2;
		const above = y > height - Math.max(free.bottom, app.dockInset) - 110;
		const translate = `${left ? 'calc(-100% - 10px)' : '10px'} ${above ? 'calc(-100% - 10px)' : '10px'}`;
		return { ...tip, x, y, translate };
	});

	function onHover(info: PickingInfo) {
		const hit = hitOf(info);
		hover = hit ? { hit, x: info.x, y: info.y } : null;
	}

	// Build the renderer once the canvas exists.
	$effect(() => {
		if (!canvas || deck) return;
		const element = canvas;
		let cancelled = false;
		Promise.all([import('@deck.gl/core'), import('@deck.gl/layers')]).then(([core, lyr]) => {
			if (cancelled) return;
			modules = { core, layers: lyr };
			camera = fit();
			deck = new core.Deck({
				canvas: element,
				onLoad: () => {
					element.tabIndex = -1;
				},
				width: '100%',
				height: '100%',
				views: new core.OrthographicView({ id: 'water-diagram', flipY: true }),
				initialViewState: {
					...camera,
					minZoom: MIN_ZOOM,
					maxZoom: maxZoomFor(geometry?.bounds ?? [0, 0, 1, 1])
				},
				controller: { doubleClickZoom: true },
				pickingRadius: 6,
				getCursor: ({ isDragging, isHovering }) =>
					isDragging ? 'grabbing' : isHovering ? 'pointer' : 'grab',
				onViewStateChange: ({ viewState }) => {
					moved = true;
					hover = null;
					const v = viewState as OrthographicViewState;
					camera = { target: v.target as [number, number, number], zoom: v.zoom as number };
				},
				onClick: (info: PickingInfo) => {
					const hit = hitOf(info);
					if (!hit) return;
					if (hit.kind === 'node') ctrl.water.selectNode(c.id, hit.id);
					else ctrl.water.selectLink(c.id, hit.id);
				},
				onHover,
				layers: layers()
			});
		});
		return () => {
			cancelled = true;
		};
	});
	$effect(() => () => deck?.finalize());

	// Re-render on anything the layers read: symbols scale with the zoom.
	$effect(() => {
		void [
			geometry,
			placed,
			labelled,
			linkLabels,
			dots,
			traced,
			zoneLabels,
			valueLabels,
			arrows,
			drawn,
			worst,
			limitsKey,
			headRange,
			shown?.key,
			c.selectedNodeId,
			c.selectedLinkId,
			theme
		];
		deck?.setProps({ layers: layers() });
	});
	// A new diagram (another layout, the network read again) fits afresh.
	let fittedFor: WaterDiagram | null = null;
	$effect(() => {
		const g = geometry;
		const seq = app.frameSeq;
		if (!deck || !width || !height || !g) return;
		if (fittedFor !== g) {
			fittedFor = g;
			moved = false;
		}
		// Adapt the initial fit as the toolbar, timeline and sheet change.
		// A pan or zoom puts the camera under manual control until Fit.
		const next = fit();
		const requested = app.framePending && !app.studyView && app.activeWater === c && c.diagram;
		if (!moved || (requested && (app.frameTarget === 'all' || app.frameTarget === c.id)))
			setCamera(next, true);
		if (requested) app.settleFrame(seq);
	});

	/** Arrow keys move between views, as in any radio group. */
	function viewKey(e: KeyboardEvent) {
		const step =
			e.key === 'ArrowRight' || e.key === 'ArrowDown'
				? 1
				: e.key === 'ArrowLeft' || e.key === 'ArrowUp'
					? -1
					: 0;
		if (!step) return;
		e.preventDefault();
		const i = WATER_VIEWS.findIndex((o) => o.value === view);
		setView(WATER_VIEWS[(i + step + WATER_VIEWS.length) % WATER_VIEWS.length]!.value);
		const group = e.currentTarget as HTMLElement | null;
		queueMicrotask(() => group?.querySelector<HTMLElement>('[aria-checked="true"]')?.focus());
	}

	/** Screen pixels an arrow key pans, and zoom levels a +/- key steps. */
	const PAN_PX = 60;
	const ZOOM_STEP = 0.5;
	function onkeydown(e: KeyboardEvent) {
		const scale = 2 ** camera.zoom;
		const [x, y] = camera.target;
		const pan = (dx: number, dy: number) =>
			setCamera({ ...camera, target: [x + dx / scale, y + dy / scale, 0] });
		const zoom = (dz: number) =>
			setCamera(
				zoomAtCenter(camera, dz, fitInsets(), maxZoomFor(geometry?.bounds ?? [0, 0, 1, 1]))
			);
		switch (e.key) {
			case 'f':
			case 'F':
				setCamera(fit(), true);
				break;
			case 'Escape':
				onclose();
				break;
			case 'ArrowLeft':
				pan(-PAN_PX, 0);
				break;
			case 'ArrowRight':
				pan(PAN_PX, 0);
				break;
			case 'ArrowUp':
				pan(0, -PAN_PX);
				break;
			case 'ArrowDown':
				pan(0, PAN_PX);
				break;
			case '+':
			case '=':
				zoom(ZOOM_STEP);
				break;
			case '-':
			case '_':
				zoom(-ZOOM_STEP);
				break;
			default:
				return;
		}
		e.preventDefault();
	}
</script>

<div class="water-stage" bind:clientWidth={width} bind:clientHeight={height}>
	<!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions (The canvas pans with the arrow keys, zooms with + and -, fits with F, and closes with Escape.) -->
	<div
		class="canvas"
		bind:this={keyboardTarget}
		role="application"
		aria-label="Water network diagram: arrow keys pan, plus and minus zoom, F fits, Escape closes"
		tabindex="0"
		{onkeydown}
	>
		<div
			class="basemap"
			bind:this={mapBox}
			style:opacity={underlay.opacity}
			aria-hidden="true"
		></div>
		<canvas tabindex="-1" bind:this={canvas}></canvas>
		{#if tooltip}
			<WaterTooltip {tooltip} />
		{/if}
	</div>
	<!-- The toolbar and the chips below it in one column, so a wrapped
	     toolbar (narrow windows, phones) pushes the legend down. -->
	<div class="overlay" style:top="{panels.top + 8}px" style:left={toolLeft}>
		<div
			class="toolbar"
			bind:offsetHeight={toolbarHeight}
			role="toolbar"
			aria-label="Water diagram"
		>
			<div class="segmented" role="group" aria-label="Layout">
				<button
					aria-pressed={layout === 'drawing'}
					disabled={!drawable}
					onclick={() => (layout = 'drawing')}
				>
					Drawing
				</button>
				<button aria-pressed={layout === 'schematic'} onclick={() => (layout = 'schematic')}>
					Schematic
				</button>
			</div>
			{#snippet toggles()}
				{#if layout === 'drawing' && geographic && app.mapPrivacy.allowed}
					<label class="check">
						<input
							type="checkbox"
							checked={basemapPref.value}
							onchange={(e) => basemapPref.set(e.currentTarget.checked)}
						/>
						Basemap
					</label>
				{/if}
				<label class="check"><input type="checkbox" bind:checked={labels} /> Labels</label>
				<label class="check" title="Hover or select a junction to trace the way water reaches it">
					<input
						type="checkbox"
						checked={tracePref.value}
						onchange={(e) => tracePref.set(e.currentTarget.checked)}
					/> Trace to supply
				</label>
			{/snippet}
			{#if panels.compact}
				<!-- A phone: one row, the view as a menu, the toggles behind ⋯. -->
				<select
					class="view-select"
					aria-label="View"
					value={view}
					onchange={(e) => setView(e.currentTarget.value as WaterView)}
				>
					{#each WATER_VIEWS as option (option.value)}
						<option value={option.value}>{option.label}</option>
					{/each}
				</select>
				<details class="more" bind:this={more}>
					<summary aria-label="More diagram options">⋯</summary>
					<div class="more-menu">
						{@render toggles()}
						<button onclick={() => setCamera(fit(), true)}>Fit</button>
					</div>
				</details>
			{:else}
				{@render toggles()}
				<div
					class="segmented"
					role="radiogroup"
					aria-label="View"
					tabindex="-1"
					onkeydown={viewKey}
				>
					{#each WATER_VIEWS as option (option.value)}
						<button
							role="radio"
							aria-checked={view === option.value}
							tabindex={view === option.value ? 0 : -1}
							title={option.needsRun && !shown ? 'Simulate to see this view' : undefined}
							onclick={() => setView(option.value)}
						>
							{option.label}
						</button>
					{/each}
				</div>
				<button onclick={() => setCamera(fit(), true)} title="Fit the drawing (F)">Fit</button>
			{/if}
			{#if layingOut !== null}<span class="note" role="status">
					<!-- Tenths: a status region read out at every percent floods. -->
					Laying out the schematic… {Math.floor(10 * layingOut) * 10}%
				</span>{/if}
			{#if layoutError}<span class="note" role="alert">
					The schematic layout failed: {layoutError}
				</span>{/if}
			{#if geometry?.unplaced}<span class="note" role="status">
					No position: {geometry.unplaced}
				</span>{/if}
			<button onclick={onclose} data-testid="water-diagram-close">Close</button>
		</div>
		<div class="chips">
			<div
				class="water-legend"
				bind:offsetHeight={legendHeight}
				bind:offsetWidth={legendWidth}
				data-testid="water-legend"
				class:collapsed={panels.compact && !legendOpen}
			>
				{#if panels.compact}
					<button
						class="legend-toggle"
						aria-expanded={legendOpen}
						onclick={() => (legendOpen = !legendOpen)}
					>
						{legendOpen ? 'Hide legend' : 'Legend'}{!legendOpen && worst ? ' (worst)' : ''}
					</button>
				{/if}
				{#if !panels.compact || legendOpen}
					{#if view !== 'network' && !shown}
						<span class="grey">Simulate to see {view}; showing the network.</span>
					{:else if drawn === 'network'}
						{#if shown}Width: diameter, colour: link kind{:else}Colour: pressure zone, width:
							diameter{/if}
					{:else if drawn === 'pressure'}
						Pressure <i style:background={sensGradient}></i>
						<label>
							below <input
								type="number"
								min="0"
								step="1"
								value={limits.minPressure}
								onchange={(e) => setLimit('minPressure', e.currentTarget)}
							/> m
						</label>
						<label>
							above <input
								type="number"
								min="0"
								step="1"
								value={limits.maxPressure}
								onchange={(e) => setLimit('maxPressure', e.currentTarget)}
							/> m
						</label>
						<span class="count low">{flagged.low + flagged.negative} low</span>
						<span class="count high">{flagged.high} high</span>
					{:else if drawn === 'head'}
						Head <span>≤{headRange ? quantity(headRange.lo, 'm') : '–'}</span><i
							style:background={priceGradient}
						></i><span>≥{headRange ? quantity(headRange.hi, 'm') : '–'}</span>
					{:else if drawn === 'flow'}
						Velocity <i style:background={priceGradient}></i>
						<label>
							to <input
								type="number"
								min="0"
								step="0.1"
								value={limits.maxVelocity}
								onchange={(e) => setLimit('maxVelocity', e.currentTarget)}
							/> m/s
						</label>
						<span class="grey">
							{worst ? 'width: peak flow' : 'width: flow; arrows show direction when zoomed in'}
						</span>
						<span class="count low">{flagged.fast} too fast</span>
					{:else if drawn === 'stress'}
						<span class="swatch" style:background="rgb(184 50 42)"></span>
						<label>
							faster than <input
								type="number"
								min="0"
								step="0.1"
								value={limits.maxVelocity}
								onchange={(e) => setLimit('maxVelocity', e.currentTarget)}
							/>
							m/s ({flagged.fast})
						</label>
						<span class="swatch" style:background="rgb(178 94 0)"></span>
						<label>
							losing over <input
								type="number"
								min="0"
								step="1"
								value={limits.maxHeadloss}
								onchange={(e) => setLimit('maxHeadloss', e.currentTarget)}
							/>
							m/km ({flagged.steep})
						</label>
						<span class="swatch" style:background="rgb(96 150 205)"></span>
						<label>
							standing below <input
								type="number"
								min="0"
								step="0.01"
								value={limits.stagnant}
								onchange={(e) => setLimit('stagnant', e.currentTarget)}
							/>
							m/s ({flagged.stagnant})
						</label>
						<span class="count low">
							{flagged.low + flagged.negative + flagged.high} junctions outside
							{limits.minPressure}–{limits.maxPressure} m
						</span>
					{/if}
					{#if shown && (view === 'pressure' || view === 'flow' || view === 'stress')}
						<label class="check" title="The extremes over every instant of the run">
							<input
								type="checkbox"
								checked={worstPref.value}
								onchange={(e) => worstPref.set(e.currentTarget.checked)}
							/> Worst over the run
						</label>
					{/if}
					{#if limitMessage}<span role="alert">{limitMessage}</span>{/if}
					{#if drawn !== 'network' && limitsKey !== JSON.stringify(DEFAULT_LIMITS)}
						<button
							class="reset-limits"
							onclick={() => {
								limitMessage = '';
								limits = { ...DEFAULT_LIMITS };
								store(LIMITS_KEY, JSON.stringify(limits));
							}}
						>
							Default limits
						</button>
					{/if}
				{/if}
			</div>
			{#if trace && traceFrom}
				<div class="water-legend" data-testid="water-trace">
					{traceFrom} ← {trace.supplies.length
						? trace.supplies.slice(0, 3).join(', ') +
							(trace.supplies.length > 3 ? ` +${trace.supplies.length - 3}` : '')
						: 'no supply'}
				</div>
			{/if}
		</div>
	</div>
	{#if app.mapPrivacy.allowed && underlay.opacity > 0}
		<p
			class="attribution"
			style:opacity={underlay.opacity}
			style:right="{panels.compact ? 12 : panels.dockWidth('right') + 24}px"
			style:bottom="{(panels.compact ? Math.max(app.sheetInset, app.dockInset) : app.dockInset) +
				8}px"
		>
			{basemapCredit(underlay.provider)}
		</p>
	{/if}
</div>

<style>
	.water-stage {
		position: absolute;
		inset: 0;
		background: var(--bg);
		color: var(--ink);
	}
	.canvas,
	canvas {
		position: absolute;
		inset: 0;
		width: 100%;
		height: 100%;
	}
	.basemap {
		position: absolute;
		inset: 0;
		pointer-events: none;
	}
	.attribution {
		position: absolute;
		margin: 0;
		padding: 1px 6px;
		font: 12px var(--font-sans);
		color: var(--text-secondary);
		background: color-mix(in srgb, var(--panel) 80%, transparent);
		border-radius: var(--radius-control);
		pointer-events: none;
	}
	.canvas:focus-visible {
		outline: 2px solid var(--accent-fill);
		outline-offset: -2px;
	}
	.overlay {
		position: absolute;
		display: flex;
		flex-direction: column;
		align-items: flex-start;
		gap: 6px;
		max-width: calc(100% - 24px);
		pointer-events: none;
	}
	.overlay > .toolbar {
		position: static;
		pointer-events: auto;
		max-width: 100%;
	}
	.chips {
		display: flex;
		flex-direction: column;
		align-items: flex-start;
		gap: 6px;
		max-width: 100%;
		pointer-events: none;
	}
	.overlay > *,
	.chips > * {
		flex: none;
	}
	.chips .water-legend {
		position: static;
		/* Not a percentage: the column is only as wide as its children. */
		max-width: min(760px, calc(100vw - 48px));
		pointer-events: auto;
	}
	.toolbar,
	.water-legend {
		position: absolute;
		display: flex;
		flex-wrap: wrap;
		gap: 6px;
		align-items: center;
		max-width: calc(100% - 24px);
		padding: 5px;
		font-size: 12px;
		background: var(--panel, var(--panel));
		border: 1px solid var(--line);
		border-radius: var(--radius-control);
		box-shadow: var(--elev-1);
	}
	.toolbar button {
		font: inherit;
		color: var(--ink);
		background: var(--panel);
		border: 1px solid var(--border-strong);
		border-radius: var(--radius-control);
		padding: 4px 8px;
		cursor: pointer;
	}
	.toolbar button:disabled {
		opacity: 0.45;
		cursor: default;
	}
	@media (max-width: 360px) {
		.toolbar button {
			padding-inline: 4px;
		}
	}
	.segmented {
		display: flex;
	}
	.segmented button {
		border-radius: 0;
	}
	.segmented button:first-child {
		border-radius: var(--radius-control) 0 0 var(--radius-control);
	}
	.segmented button:last-child {
		border-left: none;
		border-radius: 0 var(--radius-control) var(--radius-control) 0;
	}
	.segmented button[aria-pressed='true'] {
		background: var(--accent-fill);
		border-color: var(--accent-fill);
		color: var(--on-accent);
	}
	.check {
		display: flex;
		align-items: center;
		gap: 4px;
	}
	.note,
	.grey {
		color: var(--text-secondary);
		padding: 0 4px;
	}
	.view-select {
		font: inherit;
		color: var(--ink);
		background: var(--panel);
		border: 1px solid var(--line);
		border-radius: var(--radius-control);
		padding: 4px 6px;
	}
	.more {
		position: relative;
	}
	.more summary {
		list-style: none;
		cursor: pointer;
		padding: 4px 10px;
		border: 1px solid var(--line);
		border-radius: var(--radius-control);
		background: var(--panel);
	}
	.more summary::-webkit-details-marker {
		display: none;
	}
	.water-legend.collapsed {
		padding: 2px;
	}
	.legend-toggle {
		padding: 3px 6px;
	}
	@media (max-width: 480px), (max-height: 480px) {
		.chips .water-legend {
			max-height: min(32vh, 180px);
			overflow-y: auto;
		}
		.overlay > .toolbar {
			gap: 4px;
		}
	}
	@media (min-width: 581px) and (max-height: 479px) {
		.chips .water-legend:not(.collapsed) {
			max-width: min(36vw, 320px);
		}
	}
	.more-menu {
		position: absolute;
		top: calc(100% + 4px);
		right: 0;
		z-index: 2;
		display: flex;
		flex-direction: column;
		align-items: flex-start;
		gap: 8px;
		padding: 8px;
		background: var(--panel, var(--panel));
		border: 1px solid var(--line);
		border-radius: var(--radius-control);
		box-shadow: var(--elev-1);
		white-space: nowrap;
	}
	.segmented button[aria-checked='true'] {
		background: var(--accent-fill);
		border-color: var(--accent-fill);
		color: var(--on-accent);
	}
	.water-legend input[type='number'] {
		width: 4.2em;
		font: inherit;
		padding: 1px 3px;
		border: 1px solid var(--border-strong);
		border-radius: var(--radius-control);
		background: var(--panel);
		color: var(--ink);
	}
	.water-legend label {
		display: inline-flex;
		align-items: center;
		gap: 3px;
	}
	.swatch {
		display: inline-block;
		width: 14px;
		height: 4px;
		border-radius: 2px;
	}
	.count {
		font-variant-numeric: tabular-nums;
		color: var(--text-secondary);
	}
	.reset-limits {
		font: inherit;
		color: var(--ink);
		background: var(--panel);
		border: 1px solid var(--line);
		border-radius: var(--radius-control);
		padding: 2px 6px;
		cursor: pointer;
	}
	.water-legend i {
		display: inline-block;
		width: 90px;
		height: 8px;
		border-radius: 2px;
	}
</style>
