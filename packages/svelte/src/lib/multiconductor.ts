/** Pure helpers for the multiconductor viewing path: place a distribution
 * bus/terminal graph onto the map, and the phase/edge/attachment palette the
 * layers and the terminal detail share. No solve, no reactive state here — the
 * `MulticonductorCase` state and the map own those. */

import type {
	DistAttachmentKind,
	DistEdgeKind,
	DistGraph,
	DistGraphAttachment,
	DistGraphBus,
	Topology
} from '@tellegen/engine';
import { placeSyntheticTopology, type PlacementCenter } from './synthetic-layout.js';
import { MAP_PALETTE, type RGBA } from './colors.js';
import { extent, rgbaCss } from './format.js';

/** The calculation's one name in the interface, as the WebMCP tool `solve_multiconductor_pf`
 * and the literature name it. */
export const MC_PF_NAME = 'Multiconductor power flow';
export const MC_PF_UNAVAILABLE_TITLE = 'Multiconductor power flow unavailable';
export const MC_PF_UNAVAILABLE = 'Unavailable for this case';
/** The one wording for a bus left out because its island has no voltage source. */
export const EXCLUDED_ISLAND_BUS = 'No source (excluded)';

/** A bus positioned on the map, carrying its terminal-level detail. */
export interface PlacedMultiBus {
	id: string;
	lon: number;
	lat: number;
	terminals: string[];
	grounded: string[];
	neutral_terminal?: string | null;
	load_kw: number;
	gen_kw: number;
	has_source: boolean;
	/** Distinct attachment kinds on the bus, in a stable order, for the badges. */
	attachmentKinds: DistAttachmentKind[];
	terminalAttachments: Record<string, DistGraphAttachment[]>;
}

/** An edge positioned on the map: a two-point path plus its typed detail. */
export interface PlacedMultiEdge {
	id: string;
	kind: DistEdgeKind;
	from: string;
	to: string;
	conductors: [string, string][];
	closed: boolean;
	n_phases: number;
	path: [number, number][];
}

/** The placed graph the map renders. */
export interface MultiView {
	buses: PlacedMultiBus[];
	edges: PlacedMultiEdge[];
}

const ATTACHMENT_ORDER: DistAttachmentKind[] = ['source', 'generator', 'ibr', 'load', 'shunt'];

/** Flatten a bus's per-terminal attachments to the distinct kinds present, in a
 * stable render order. */
function attachmentKindsOf(bus: DistGraphBus): DistAttachmentKind[] {
	const present = new Set<DistAttachmentKind>();
	for (const list of Object.values(bus.terminal_attachments ?? {})) {
		for (const a of list) present.add(a.kind);
	}
	return ATTACHMENT_ORDER.filter((kind) => present.has(kind));
}

function placedBus(bus: DistGraphBus, lon: number, lat: number): PlacedMultiBus {
	return {
		id: bus.id,
		lon,
		lat,
		terminals: bus.terminals,
		grounded: bus.grounded,
		neutral_terminal: bus.neutral_terminal,
		load_kw: bus.load_kw,
		gen_kw: bus.gen_kw,
		has_source: bus.has_source,
		attachmentKinds: attachmentKindsOf(bus),
		terminalAttachments: bus.terminal_attachments ?? {}
	};
}

/** Case-insensitive lookup from a bus id to its position; the graph stores ids
 * in their source case while edges reference the canonical id, which can differ
 * only in case. */
function positionIndex(
	coords: Map<string, [number, number]>
): (id: string) => [number, number] | undefined {
	const lower = new Map<string, [number, number]>();
	for (const [id, xy] of coords) lower.set(id.toLowerCase(), xy);
	return (id: string) => coords.get(id) ?? lower.get(id.toLowerCase());
}

/** Build the placed view from a coordinate map keyed by bus id. Buses without a
 * position are dropped, and so is any edge missing an endpoint position. */
function viewFrom(graph: DistGraph, coords: Map<string, [number, number]>): MultiView {
	const at = positionIndex(coords);
	const buses: PlacedMultiBus[] = [];
	for (const bus of graph.buses) {
		const xy = at(bus.id);
		if (xy) buses.push(placedBus(bus, xy[0], xy[1]));
	}
	const edges: PlacedMultiEdge[] = [];
	for (const edge of graph.edges) {
		const from = at(edge.from);
		const to = at(edge.to);
		if (!from || !to) continue;
		edges.push({
			id: edge.id,
			kind: edge.kind,
			from: edge.from,
			to: edge.to,
			conductors: edge.conductors,
			closed: edge.closed,
			n_phases: edge.n_phases,
			path: [from, to]
		});
	}
	return { buses, edges };
}

/** Place a geographic graph: each bus's `xy` is `[longitude, latitude]` and
 * drops straight onto the map. */
export function buildGeographicView(graph: DistGraph, layer?: string): MultiView {
	const coords = new Map<string, [number, number]>();
	for (const bus of graph.buses) {
		if (bus.xy) coords.set(bus.id, bus.xy);
	}
	return withRoutes(viewFrom(graph, coords), layer);
}

/** PowerIO puts a bus of its own behind the impedance of an OpenDSS source. The
 * file has no position for it, so it takes that of the bus the source feeds. */
function sourceTerminal(
	graph: DistGraph,
	id: string,
	at: (id: string) => [number, number] | undefined
): [number, number] | undefined {
	if (!/^_pio_vsource_.*_emf$/.test(id)) return;
	const impedance = graph.edges.find((e) => e.from === id);
	return impedance && at(impedance.to);
}

/** Retain native drawing positions; unpositioned buses receive a separate generated layout. */
export function buildDiagramView(graph: DistGraph, layer?: string): MultiView {
	const generated = layoutSynthetic(graph, { lon: 0, lat: 0 });
	const coords = new Map<string, [number, number]>();
	const positioned = graph.buses.filter((bus) => bus.xy?.every(Number.isFinite));
	const at = positionIndex(new Map(positioned.map((bus) => [bus.id, bus.xy!])));
	const offset = positioned.length ? Math.max(...positioned.map((bus) => bus.xy![0])) + 100 : 0;
	for (const bus of graph.buses) {
		const fed = at(bus.id) ?? sourceTerminal(graph, bus.id, at);
		if (fed) coords.set(bus.id, fed);
		else {
			const xy = generated.get(bus.id);
			if (xy) coords.set(bus.id, [offset + xy[0] * 100, xy[1] * 100]);
		}
	}
	return withRoutes(viewFrom(graph, coords), layer);
}

/** Match canonical GeoLayer paths by equipment identity or an unambiguous endpoint pair. */
function withRoutes(view: MultiView, layer?: string): MultiView {
	if (!layer) return view;
	let features: unknown;
	try {
		features = JSON.parse(layer).features;
	} catch {
		return view;
	}
	if (!Array.isArray(features)) return view;
	const routes = new Map<string, [number, number][]>();
	const same = (a: unknown, b: string) =>
		typeof a === 'string' && a.toLowerCase() === b.toLowerCase();
	// Index the edges once by lowercased id and by lowercased directed endpoint
	// pair. A city case carries tens of thousands of routes and edges, so a scan
	// of every edge per feature is quadratic.
	const byId = new Map<string, PlacedMultiEdge[]>();
	const byEnds = new Map<string, Map<string, PlacedMultiEdge[]>>();
	for (const edge of view.edges) {
		const id = edge.id.toLowerCase();
		const from = edge.from.toLowerCase();
		const to = edge.to.toLowerCase();
		const withId = byId.get(id);
		if (withId) withId.push(edge);
		else byId.set(id, [edge]);
		let fromEnds = byEnds.get(from);
		if (!fromEnds) byEnds.set(from, (fromEnds = new Map()));
		const between = fromEnds.get(to);
		if (between) between.push(edge);
		else fromEnds.set(to, [edge]);
	}
	const directed = (from: string, to: string) => byEnds.get(from)?.get(to) ?? [];
	// The edges `same` would match: by id when the feature names one, otherwise
	// by its endpoints in either direction. A self loop's two directions are one
	// set, so it is not counted twice.
	const matching = (id: unknown, from: unknown, to: unknown): PlacedMultiEdge[] => {
		if (id !== undefined) return typeof id === 'string' ? (byId.get(id.toLowerCase()) ?? []) : [];
		if (typeof from !== 'string' || typeof to !== 'string') return [];
		const f = from.toLowerCase();
		const t = to.toLowerCase();
		const forward = directed(f, t);
		return f === t ? forward : [...forward, ...directed(t, f)];
	};
	for (const feature of features) {
		const props = feature?.properties;
		const geometry = feature?.geometry;
		if (!props || geometry?.type !== 'LineString' || !Array.isArray(geometry.coordinates)) continue;
		const points = geometry.coordinates
			.filter(
				(point: unknown) =>
					Array.isArray(point) &&
					point.length >= 2 &&
					Number.isFinite(point[0]) &&
					Number.isFinite(point[1])
			)
			.map((point: number[]): [number, number] => [point[0], point[1]]);
		if (points.length < 2) continue;
		const from = props.from ?? props.bus_from;
		const to = props.to ?? props.bus_to;
		const id = props.id ?? props.uid;
		const matches = matching(id, from, to);
		if (matches.length !== 1) continue;
		const edge = matches[0];
		const reverse = same(from, edge.to) && same(to, edge.from);
		routes.set(edge.id, reverse ? points.reverse() : points);
	}
	return {
		...view,
		edges: view.edges.map((edge) => ({ ...edge, path: routes.get(edge.id) ?? edge.path }))
	};
}

/** Numeric indices address drawing objects only; source identities remain on each object. */
export function multiDiagramNetwork(
	id: string,
	name: string,
	view: MultiView
): import('./api.js').Network {
	const indexes = new Map(view.buses.map((bus, index) => [bus.id.toLowerCase(), index]));
	return {
		id,
		name,
		base_mva: 1,
		coordinate_space: 'diagram',
		synthetic_coords: false,
		buses: view.buses.map((bus, index) => ({
			id: index,
			uid: bus.id,
			name: bus.id,
			lon: bus.lon,
			lat: bus.lat,
			demand_mw: bus.load_kw / 1000,
			gen_mw: bus.gen_kw / 1000
		})),
		branches: view.edges.map((edge, index) => ({
			id: index,
			uid: edge.id,
			from: indexes.get(edge.from.toLowerCase())!,
			to: indexes.get(edge.to.toLowerCase())!,
			path: edge.path,
			rate_mw: 0,
			status: edge.closed ? 1 : 0
		}))
	};
}

/** Whether at least two buses carry a planar `xy`, enough to fit a layout to. */
function hasPlanarCoords(graph: DistGraph): boolean {
	let n = 0;
	for (const bus of graph.buses) if (bus.xy) n++;
	return n >= 2;
}

/** Fit provided planar coordinates into a longitude/latitude box at `center`,
 * preserving the drawing's shape. Mirrors the box the synthetic layout uses so
 * the two placement kinds read at the same scale. Buses without a position are
 * dropped; the map falls back to the layout when too few carry one. */
function projectPlanar(graph: DistGraph, center: PlacementCenter): Map<string, [number, number]> {
	const placed = graph.buses.filter((b) => b.xy);
	const fit = planarFit(
		placed.map((b) => b.xy!),
		center
	);
	const coords = new Map<string, [number, number]>();
	for (const bus of placed) coords.set(bus.id, fit(bus.xy![0], bus.xy![1]));
	return coords;
}

/** The transform that fits planar `points` into a longitude/latitude box at
 * `center`, with one scale for both axes so the drawing keeps its aspect
 * ratio. The box grows with the point count like the synthetic layout's, so
 * fitted and laid-out networks read at the same scale; larger planar y reads
 * as further north. Shared by every network kind with planar coordinates. */
export function planarFit(
	points: readonly (readonly [number, number])[],
	center: PlacementCenter
): (x: number, y: number) => [number, number] {
	const { min: minX, max: maxX } = extent(points.map((p) => p[0]));
	const { min: minY, max: maxY } = extent(points.map((p) => p[1]));
	const s = 0.92 / Math.max(maxX - minX || 1, maxY - minY || 1);
	const cx = (minX + maxX) / 2;
	const cy = (minY + maxY) / 2;
	const span = Math.min(4.5, Math.max(0.32, Math.sqrt(Math.max(points.length, 1)) * 0.08));
	const lonScale = Math.max(Math.cos((center.lat * Math.PI) / 180), 0.25);
	const latSpan = span;
	const lonSpan = span / lonScale;
	return (x, y) => [center.lon + (x - cx) * s * lonSpan, center.lat + (y - cy) * s * latSpan];
}

/** Build a numeric-id `Topology` from the graph so the shared synthetic force
 * layout can lay it out. Bus ids become array indices; the string id rides in
 * `uid`, and edges map their endpoints to those indices. */
function toTopology(graph: DistGraph): {
	topology: Topology;
	idByIndex: string[];
} {
	const idByIndex = graph.buses.map((b) => b.id);
	const indexById = new Map<string, number>();
	graph.buses.forEach((b, i) => indexById.set(b.id.toLowerCase(), i));
	const index = (id: string) => indexById.get(id.toLowerCase());
	const topology: Topology = {
		buses: graph.buses.map((b, i) => ({
			id: i,
			uid: b.id,
			demand_mw: b.load_kw,
			gen_mw: b.gen_kw
		})),
		branches: graph.edges.flatMap((e, i) => {
			const from = index(e.from);
			const to = index(e.to);
			if (from === undefined || to === undefined) return [];
			return [
				{
					id: i,
					uid: e.id,
					from,
					to,
					rate_mw: 0,
					status: e.closed ? 1 : 0
				}
			];
		})
	};
	return { topology, idByIndex };
}

/** Lay the graph out with the shared synthetic layout at `center`, then map
 * the numeric-id result back to string bus ids. Source buses are passed as
 * root hints so a radial feeder's tree layout starts at its substation. */
function layoutSynthetic(graph: DistGraph, center: PlacementCenter): Map<string, [number, number]> {
	const { topology, idByIndex } = toTopology(graph);
	const roots = graph.buses.flatMap((b, i) => (b.has_source ? [i] : []));
	const placed = placeSyntheticTopology(topology, center, { roots });
	const coords = new Map<string, [number, number]>();
	for (const bus of placed.buses) {
		const id = idByIndex[bus.id];
		if (id !== undefined) coords.set(id, [bus.lon, bus.lat]);
	}
	return coords;
}

/** Place a non-geographic graph at a map `center`: fit the provided planar
 * coordinates when the case carries them, otherwise fall back to the shared
 * synthetic force layout. */
export function placeMultiView(graph: DistGraph, center: PlacementCenter): MultiView {
	const coords = hasPlanarCoords(graph)
		? projectPlanar(graph, center)
		: layoutSynthetic(graph, center);
	return viewFrom(graph, coords);
}

// ---------------------------------------------------------------------------
// Palette: phase-colored conductors, edge kinds, attachment badges. The hues
// reuse the app's warm/earth family so the multiconductor view sits beside the
// single-phase view without a palette clash.
// ---------------------------------------------------------------------------

/** Rust, green, and steel-blue for the three phases. Distinct in hue and lightness so they
 * survive color vision deficiency and never read as the nodal value ramp. The neutral/ground
 * return is the theme's `MAP_PALETTE.neutral`. */
const PHASE_A: RGBA = [194, 86, 75, 255];
const PHASE_B: RGBA = [74, 143, 95, 255];
const PHASE_C: RGBA = [63, 111, 187, 255];

/** Color a conductor by its terminal name. OpenDSS node numbers map 1/2/3 to
 * the three phases; a named phase (`a`/`b`/`c`) maps the same way; anything else
 * (neutral `n`, ground, the fourth wire) is the theme's neutral gray. */
export function phaseColor(terminal: string, theme: 'light' | 'dark' = 'light'): RGBA {
	switch (terminal.trim().toLowerCase()) {
		case '1':
		case 'a':
			return PHASE_A;
		case '2':
		case 'b':
			return PHASE_B;
		case '3':
		case 'c':
			return PHASE_C;
		default:
			return MAP_PALETTE[theme].neutral;
	}
}

/** {@link phaseColor} as a CSS color, for markup. */
export const phaseCss = (terminal: string, theme: 'light' | 'dark' = 'light') =>
	rgbaCss(phaseColor(terminal, theme));

/** The display name of a terminal: OpenDSS node numbers 1/2/3/4 and named a/b/c/n read as the
 * phases A/B/C and the neutral N, as does a bus's declared `neutral`; the ground reference reads
 * G. Any other terminal name passes through unchanged. Agent tools and exports (JSON and CSV) keep the
 * source names; this is for what people read. */
export function phaseLabel(terminal: string, neutral?: string | null): string {
	if (neutral && terminal === neutral) return 'N';
	switch (terminal.trim().toLowerCase()) {
		case '1':
		case 'a':
			return 'A';
		case '2':
		case 'b':
			return 'B';
		case '3':
		case 'c':
			return 'C';
		case '4':
		case 'n':
		case 'neutral':
			return 'N';
		case 'ground':
		case 'g':
			return 'G';
		default:
			return terminal;
	}
}

/** A terminal pair as people read it: `A–N`, `A–B`, `C–G`. */
export function pairLabel(pair: readonly [string, string], neutral?: string | null): string {
	return `${phaseLabel(pair[0], neutral)}–${phaseLabel(pair[1], neutral)}`;
}

/** The one wording for a conductor set: `3 phases + N`, `1 phase`. */
export function wiresLabel(phases: number, neutral: boolean): string {
	return `${phases} phase${phases === 1 ? '' : 's'}${neutral ? ' + N' : ''}`;
}

/** True when a terminal is a phase conductor (not a neutral/ground return). */
export function isPhaseTerminal(terminal: string): boolean {
	return ['1', '2', '3', 'a', 'b', 'c'].includes(terminal.trim().toLowerCase());
}

/** Return the explicit neutral conductor in a terminal map. Other non-phase
 * labels are left alone: an arbitrary terminal name is not evidence that the
 * network has a usable neutral reference. */

export function neutralTerminal(terminals: string[], declared?: string | null): string | null {
	if (declared !== undefined) return declared && terminals.includes(declared) ? declared : null;
	return (
		terminals.find((terminal) => ['n', '4', 'neutral'].includes(terminal.trim().toLowerCase())) ??
		null
	);
}

/** Base color for an edge by kind and state. Lines are the warm gray of the
 * single-phase branches; transformers are steel; a switch is amber when closed
 * and a faded red when open. */
export function edgeColor(kind: DistEdgeKind, closed: boolean): RGBA {
	if (kind === 'transformer') return [96, 118, 140, 235];
	if (kind === 'switch') return closed ? [212, 116, 34, 235] : [179, 38, 30, 150];
	return [138, 131, 117, 210];
}

/** Edge stroke width in pixels, growing with conductor count so a three-phase
 * feeder reads heavier than a single-phase lateral. Transformers draw a touch
 * wider to stand out as the equipment they are. */
export function edgeWidth(kind: DistEdgeKind, nPhases: number): number {
	const base = 1.4 + 0.7 * Math.min(Math.max(nPhases, 1), 4);
	return kind === 'transformer' ? base + 1 : base;
}

/** A transformer symbol mark at an edge midpoint, angled along the edge.
 * `angle` is degrees counterclockwise from east in the map plane, with the
 * longitude span compressed by cos(latitude) so the symbol tracks the drawn
 * bearing rather than the coordinate-space one. */
export interface TransformerMark {
	id: string;
	position: [number, number];
	angle: number;
}

const markCache = new WeakMap<PlacedMultiEdge[], TransformerMark[]>();

/** Midpoint marks for the transformer edges of a placed view. Memoized on the
 * edges array, which is stable until the view is replaced, so the map's layer
 * effect can call this every run without regenerating icon attributes. */
export function transformerMarks(edges: PlacedMultiEdge[]): TransformerMark[] {
	const cached = markCache.get(edges);
	if (cached) return cached;
	const marks = computeTransformerMarks(edges);
	markCache.set(edges, marks);
	return marks;
}

function computeTransformerMarks(edges: PlacedMultiEdge[]): TransformerMark[] {
	return edges
		.filter((e) => e.kind === 'transformer')
		.map((e) => {
			const [[x0, y0], [x1, y1]] = e.path;
			const latMid = (y0 + y1) / 2;
			return {
				id: e.id,
				position: [(x0 + x1) / 2, latMid] as [number, number],
				angle: (Math.atan2(y1 - y0, (x1 - x0) * Math.cos((latMid * Math.PI) / 180)) * 180) / Math.PI
			};
		});
}

/** Attachment hues stay clear of the phase colors, so a badge never reads as a phase: wine for a
 * source, mustard for a generator, teal for an inverter. */
const ATTACHMENT_COLOR: Record<DistAttachmentKind, RGBA> = {
	source: [136, 34, 85, 255],
	generator: [204, 153, 34, 255],
	ibr: [68, 170, 153, 255],
	load: [139, 58, 150, 255],
	shunt: [138, 108, 168, 255]
};

/** Badge color for an attachment kind. */
export function attachmentColor(kind: DistAttachmentKind): RGBA {
	return ATTACHMENT_COLOR[kind];
}

/** The schematic can replace either a map or the feeder's original drawing. */
export function schematicAction(schematic: boolean, source: 'map' | 'drawing') {
	if (!schematic) return 'Show schematic';
	return source === 'drawing' ? 'Show drawing' : 'Show map';
}

/** Short label for an attachment kind. */
export function attachmentGlyph(kind: DistAttachmentKind): string {
	switch (kind) {
		case 'source':
			return 'src';
		case 'generator':
			return 'gen';
		case 'ibr':
			return 'ibr';
		case 'load':
			return 'load';
		case 'shunt':
			return 'sh';
	}
}
