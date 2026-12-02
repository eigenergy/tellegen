/** The water diagram's geometry (experimental): node positions and link
 * paths in drawing units, with the midpoint and direction where a pump or
 * valve symbol sits.
 *
 * `drawing` uses the file's own coordinates (EPANET's X and Y are a
 * drawing), `schematic` a generated layout rooted at the sources. Y grows
 * downward on the canvas, so drawing coordinates are mirrored. A drawing in
 * longitude and latitude is in Web Mercator metres instead, relative to its
 * centre (`mercatorOrigin`), so map tiles can lie under it. */

import type { Topology, WaterCase as WaterNetwork, WaterLink, WaterNode } from '@tellegen/engine';
import { placeSyntheticTopology } from './synthetic-layout.js';
import { forceLayout, forceLayoutAsync } from './force-layout.js';
import { lngLatToMercator } from './diagram/basemap.js';

export { forceLayout, forceLayoutAsync } from './force-layout.js';

export type WaterDiagramLayout = 'drawing' | 'schematic';

export interface DiagramNode extends WaterNode {
	px: number;
	py: number;
}

export interface DiagramLink extends WaterLink {
	path: [number, number][];
	/** Halfway along the path, and the unit direction there (from → to). */
	mid: [number, number];
	dir: [number, number];
}

export interface WaterDiagram {
	nodes: DiagramNode[];
	links: DiagramLink[];
	bounds: [number, number, number, number];
	/** Median link length, drawing units: how dense the drawing is. */
	typicalLength: number;
	/** Nodes left out for want of a position. */
	unplaced: number;
	/** The Web Mercator point (metres, y down) a geographic drawing's
	 * positions are relative to; absent otherwise. */
	mercatorOrigin?: [number, number];
}

/** Whether the file's drawing can be shown: at least two located nodes. */
export function hasDrawing(network: WaterNetwork): boolean {
	return network.nodes.filter((n) => n.x !== null && n.y !== null).length >= 2;
}

/** The schematic's seed (a tree layout rooted at the sources) and the
 * links the forces pull along. */
function schematicSeed(network: WaterNetwork): {
	seed: [number, number][];
	edges: [number, number][];
} {
	const index = new Map(network.nodes.map((n, i) => [n.id, i]));
	const topology: Topology = {
		buses: network.nodes.map((n, i) => ({
			id: i,
			uid: n.id,
			demand_mw: Math.max(n.demand, 0),
			gen_mw: n.kind === 'junction' ? 0 : 1
		})),
		branches: network.links.flatMap((l, i) => {
			const from = index.get(l.from);
			const to = index.get(l.to);
			return from === undefined || to === undefined
				? []
				: [{ id: i, uid: l.id, from, to, rate_mw: 0, status: l.closed ? 0 : 1 }];
		})
	};
	const roots = network.nodes.flatMap((n, i) => (n.kind === 'junction' ? [] : [i]));
	const placed = placeSyntheticTopology(topology, { lon: 0, lat: 0 }, { roots });
	const seed: [number, number][] = network.nodes.map(() => [0, 0]);
	for (const bus of placed.buses) seed[bus.id] = [bus.lon, -bus.lat];
	const edges = topology.branches.map((b) => [b.from, b.to] as [number, number]);
	return { seed, edges };
}

function byNode(network: WaterNetwork, pos: [number, number][]): Map<string, [number, number]> {
	return new Map(network.nodes.map((n, i) => [n.id, pos[i]!]));
}

function schematicPositions(network: WaterNetwork): Map<string, [number, number]> {
	const { seed, edges } = schematicSeed(network);
	return byNode(network, forceLayout(seed, edges));
}

/** {@link waterDiagram}, laying a schematic out in slices that yield to the
 * page (see {@link forceLayoutAsync}). */
export async function waterDiagramAsync(
	network: WaterNetwork,
	layout: WaterDiagramLayout,
	opts: { signal?: AbortSignal; onProgress?: (done: number) => void; geographic?: boolean } = {}
): Promise<WaterDiagram> {
	if (layout === 'drawing') return waterDiagram(network, layout, undefined, opts);
	const { seed, edges } = schematicSeed(network);
	const pos = await forceLayoutAsync(seed, edges, opts);
	return waterDiagram(network, layout, byNode(network, pos));
}

/** The point halfway along `path` and the direction there. */
function midpoint(path: [number, number][]): { mid: [number, number]; dir: [number, number] } {
	let total = 0;
	for (let i = 1; i < path.length; i++)
		total += Math.hypot(path[i]![0] - path[i - 1]![0], path[i]![1] - path[i - 1]![1]);
	let run = 0;
	for (let i = 1; i < path.length; i++) {
		const [ax, ay] = path[i - 1]!;
		const [bx, by] = path[i]!;
		const len = Math.hypot(bx - ax, by - ay);
		if (run + len >= total / 2 && len > 0) {
			const f = (total / 2 - run) / len;
			return {
				mid: [ax + f * (bx - ax), ay + f * (by - ay)],
				dir: [(bx - ax) / len, (by - ay) / len]
			};
		}
		run += len;
	}
	const [a] = path;
	return { mid: a ? [a[0], a[1]] : [0, 0], dir: [1, 0] };
}

export function waterDiagram(
	network: WaterNetwork,
	layout: WaterDiagramLayout,
	/** Schematic positions already laid out. */
	laidOut?: Map<string, [number, number]>,
	/** The file's coordinates are longitude and latitude. */
	{ geographic = false }: { geographic?: boolean } = {}
): WaterDiagram {
	const drawing = layout === 'drawing';
	const mercator = drawing && !laidOut && geographic;
	// Web Mercator metres about the drawing's centre, or the file's own
	// units mirrored.
	let origin: [number, number] = [0, 0];
	if (mercator) {
		let [ax, ay, bx, by] = [Infinity, Infinity, -Infinity, -Infinity];
		for (const n of network.nodes) {
			if (n.x === null || n.y === null) continue;
			const [x, y] = lngLatToMercator(n.x, n.y);
			[ax, ay, bx, by] = [Math.min(ax, x), Math.min(ay, y), Math.max(bx, x), Math.max(by, y)];
		}
		if (ax <= bx) origin = [(ax + bx) / 2, (ay + by) / 2];
	}
	const project = (x: number, y: number): [number, number] => {
		if (!mercator) return [x, 0 - y];
		const [mx, my] = lngLatToMercator(x, y);
		return [mx - origin[0], my - origin[1]];
	};
	const at = laidOut
		? laidOut
		: drawing
			? new Map(
					network.nodes.flatMap((n) =>
						n.x !== null && n.y !== null ? [[n.id, project(n.x, n.y)] as const] : []
					)
				)
			: schematicPositions(network);
	const nodes: DiagramNode[] = network.nodes.flatMap((n) => {
		const p = at.get(n.id);
		return p ? [{ ...n, px: p[0], py: p[1] }] : [];
	});
	const lengths: number[] = [];
	const links: DiagramLink[] = network.links.flatMap((l) => {
		const a = at.get(l.from);
		const b = at.get(l.to);
		if (!a || !b) return [];
		const interior =
			drawing && !laidOut ? l.vertices.map(([x, y]) => project(x!, y!)) : [];
		const path: [number, number][] = [a, ...interior, b];
		lengths.push(Math.hypot(b[0] - a[0], b[1] - a[1]));
		return [{ ...l, path, ...midpoint(path) }];
	});
	let x0 = Infinity;
	let y0 = Infinity;
	let x1 = -Infinity;
	let y1 = -Infinity;
	function include(x: number, y: number) {
		x0 = Math.min(x0, x);
		y0 = Math.min(y0, y);
		x1 = Math.max(x1, x);
		y1 = Math.max(y1, y);
	}
	for (const n of nodes) include(n.px, n.py);
	// A pipe can turn outside the box spanned by its end nodes.
	for (const { path } of links) {
		for (let i = 1; i < path.length - 1; i++) include(...path[i]!);
	}
	if (!nodes.length) x0 = y0 = x1 = y1 = 0;
	lengths.sort((p, q) => p - q);
	return {
		nodes,
		links,
		bounds: [x0, y0, x1, y1],
		typicalLength: lengths[Math.floor(lengths.length / 2)] ?? Math.max(x1 - x0, y1 - y0, 1),
		unplaced: network.nodes.length - nodes.length,
		...(mercator ? { mercatorOrigin: origin } : {})
	};
}

/** A pump's triangle (pointing from → to) or a valve's bow tie at a link's
 * midpoint, `size` drawing units across. */
export function linkSymbol(l: DiagramLink, size: number): [number, number][][] {
	const [mx, my] = l.mid;
	const [ux, uy] = l.dir;
	const [nx, ny] = [-uy, ux];
	const h = size / 2;
	const pt = (a: number, b: number): [number, number] => [
		mx + a * ux + b * nx,
		my + a * uy + b * ny
	];
	if (l.kind === 'pump') return [[pt(-h * 0.6, -h * 0.7), pt(h * 0.8, 0), pt(-h * 0.6, h * 0.7)]];
	if (l.kind === 'valve')
		return [
			[pt(-h, -h * 0.7), pt(0, 0), pt(-h, h * 0.7)],
			[pt(h, -h * 0.7), pt(0, 0), pt(h, h * 0.7)]
		];
	return [];
}

/** A reservoir's square or a tank's upright rectangle, `size` across. With
 * `fill` (0 to 1), a tank's rectangle filled to that level instead. */
export function nodeSymbol(n: DiagramNode, size: number, fill?: number): [number, number][] {
	const w = n.kind === 'tank' ? size * 0.7 : size;
	const h = n.kind === 'tank' ? size * 1.1 : size;
	const top = fill === undefined ? -h / 2 : h / 2 - h * Math.max(0, Math.min(1, fill));
	return [
		[n.px - w / 2, n.py + top],
		[n.px + w / 2, n.py + top],
		[n.px + w / 2, n.py + h / 2],
		[n.px - w / 2, n.py + h / 2]
	];
}

/** A point `a` along and `b` across a link's direction, from its midpoint. */
function along(l: DiagramLink, a: number, b: number): [number, number] {
	const [mx, my] = l.mid;
	const [ux, uy] = l.dir;
	return [mx + a * ux - b * uy, my + a * uy + b * ux];
}

/** A valve's bow tie: two triangles meeting at the link's midpoint, `size`
 * across (the P&ID valve). Drawn filled when the valve is closed. */
export function bowTie(l: DiagramLink, size: number): [number, number][][] {
	const h = size / 2;
	return [
		[along(l, -h, -h * 0.7), along(l, 0, 0), along(l, -h, h * 0.7)],
		[along(l, h, -h * 0.7), along(l, 0, 0), along(l, h, h * 0.7)]
	];
}

/** A regulating valve's pilot (PRV, PSV, FCV, PBV): a stem from the bow
 * tie's waist to a small square, the P&ID sign of a self-acting valve.
 * Returns the stem and the square. */
export function pilot(
	l: DiagramLink,
	size: number
): { stem: [number, number][]; head: [number, number][] } {
	const h = size / 2;
	const s = size * 0.22;
	return {
		stem: [along(l, 0, 0), along(l, 0, -h * 1.15)],
		head: [
			along(l, -s, -h * 1.15),
			along(l, s, -h * 1.15),
			along(l, s, -h * 1.15 - 2 * s),
			along(l, -s, -h * 1.15 - 2 * s)
		]
	};
}

/** A check valve on a pipe: an arrow pointing the way it lets water
 * through, against a bar it stops at, `size` across. */
export function checkMark(l: DiagramLink, size: number): [number, number][][] {
	const h = size / 2;
	return [
		[along(l, -h * 0.7, -h * 0.55), along(l, h * 0.25, 0), along(l, -h * 0.7, h * 0.55)],
		[
			along(l, h * 0.4, -h * 0.6),
			along(l, h * 0.6, -h * 0.6),
			along(l, h * 0.6, h * 0.6),
			along(l, h * 0.4, h * 0.6)
		]
	];
}

/** A reservoir: an open-topped basin with its water line, `size` across.
 * Returns the basin's outline (a path, open at the top) and the water below
 * the line. */
export function basin(
	n: DiagramNode,
	size: number
): { outline: [number, number][]; water: [number, number][] } {
	const w = size / 2;
	const h = size * 0.38;
	const top = n.py - h;
	const bottom = n.py + h;
	const line = n.py - h * 0.35;
	// The walls slope in: the basin is wider at the top.
	const wallAt = (y: number) => w - (0.25 * w * (y - top)) / (bottom - top);
	return {
		outline: [
			[n.px - w, top],
			[n.px - wallAt(bottom), bottom],
			[n.px + wallAt(bottom), bottom],
			[n.px + w, top]
		],
		water: [
			[n.px - wallAt(line), line],
			[n.px + wallAt(line), line],
			[n.px + wallAt(bottom), bottom],
			[n.px - wallAt(bottom), bottom]
		]
	};
}

/** What a marker on the diagram is. */
export type WaterMarkerKind =
	| 'reservoir'
	| 'tank'
	| 'pump'
	| 'regulator'
	| 'valve'
	| 'closed-pipe'
	| 'check';

/** Equipment that stays findable when the diagram is zoomed out: placed by
 * tier, then weight, within a budget (see `placeLandmarks`). */
export interface WaterMarker {
	kind: WaterMarkerKind;
	id: string;
	x: number;
	y: number;
	/** 0.5 sources, 1 pumps and regulating valves (the zones' inlets), 2
	 * other valves and closed pipes (zone boundaries), 3 check valves. Every
	 * tier competes for screen space: utility models can have dozens of
	 * reservoirs. Tier 0 (always shown, see `placeLandmarks`) is left for the
	 * selection; a flagged marker is promoted to 1. */
	tier: number;
	/** Within a tier, larger first: a link's diameter, m. */
	weight: number;
	link?: DiagramLink;
	node?: DiagramNode;
}

const REGULATING = new Set(['PRV', 'PSV', 'FCV', 'PBV']);

/** Whether a valve regulates (holds a pressure, a pressure drop or a flow)
 * rather than throttling (TCV) or following a curve (GPV). */
export const isRegulating = (l: Pick<DiagramLink, 'valve'>) =>
	l.valve !== null && REGULATING.has(l.valve);

/** The diagram's markers, sorted by tier and weight. Pipes and junctions
 * are not markers: they are drawn as lines and dots. */
export function waterMarkers(g: WaterDiagram): WaterMarker[] {
	const out: WaterMarker[] = [];
	for (const n of g.nodes) {
		if (n.kind === 'junction') continue;
		out.push({ kind: n.kind, id: n.id, x: n.px, y: n.py, tier: 0.5, weight: 1, node: n });
	}
	for (const l of g.links) {
		const weight = l.diameter ?? 0;
		const [x, y] = l.mid;
		if (l.kind === 'pump') out.push({ kind: 'pump', id: l.id, x, y, tier: 1, weight, link: l });
		else if (l.kind === 'valve')
			out.push({
				kind: isRegulating(l) ? 'regulator' : 'valve',
				id: l.id,
				x,
				y,
				tier: isRegulating(l) ? 1 : 2,
				weight,
				link: l
			});
		else if (l.closed) out.push({ kind: 'closed-pipe', id: l.id, x, y, tier: 2, weight, link: l });
		else if (l.check_valve) out.push({ kind: 'check', id: l.id, x, y, tier: 3, weight, link: l });
	}
	return out.sort((a, b) => a.tier - b.tier || b.weight - a.weight);
}
