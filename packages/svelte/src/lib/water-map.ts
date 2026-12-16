import { nearestLongitude } from './antimeridian.js';
import type { WaterView } from './water.svelte.js';

/** Keep the full geometry for bounds, selection and simulation. At city scale
 * many service pipes project inside a single junction marker. */
export function denseWater(view: WaterView): boolean {
	return (
		view.nodes.length > 2000 ||
		view.links.length > 2000 ||
		view.links.reduce((n, l) => n + l.path.length, 0) > 20000
	);
}

type Point = [number, number];

function mercatorY(lat: number): number {
	const phi = (Math.min(85.05113, Math.max(-85.05113, lat)) * Math.PI) / 180;
	return (Math.asinh(Math.tan(phi)) * 180) / Math.PI;
}

/** Drop consecutive bends within one screen pixel of the last retained
 * point. Never drop an endpoint or shortcut a loop that leaves that pixel. */
function pipePath(path: Point[], scale: number): Point[] | null {
	if (path.length < 2) return null;
	const first = path[0]!;
	const last = path[path.length - 1]!;
	let x = first[0];
	let y = mercatorY(first[1]);
	const points = [first];
	for (let i = 1; i < path.length; i++) {
		const p = path[i]!;
		const dx = (nearestLongitude(p[0], x) - x) * scale;
		const py = mercatorY(p[1]);
		const dy = (py - y) * scale;
		if (dx * dx + dy * dy < 1) continue;
		x = p[0];
		y = py;
		points.push(p);
	}
	if (points.length === 1) return null;
	if (points.at(-1) !== last) points.push(last);
	return points.length === path.length ? path : points;
}

/** A zoomed-out map shows one ordinary junction per marker width. Pumps,
 * valves, sources, tanks and selected objects always keep their geometry. */
export function waterMapDetail(
	view: WaterView,
	zoom: number,
	nodeId: string | null,
	linkId: string | null
): WaterView {
	if (!denseWater(view) || !Number.isFinite(zoom)) return view;
	const scale = (512 * 2 ** zoom) / 360;
	const cells = new Set<string>();
	const nodes = view.nodes.filter((n) => {
		if (n.kind !== 'junction' || n.id === nodeId) return true;
		const x = Math.floor((nearestLongitude(n.lon, 0) * scale) / 8);
		const y = Math.floor((mercatorY(n.lat) * scale) / 8);
		const key = x + ',' + y;
		if (cells.has(key)) return false;
		cells.add(key);
		return true;
	});
	const links: WaterView['links'] = [];
	for (const l of view.links) {
		if (l.kind !== 'pipe' || l.closed || l.check_valve || l.id === linkId) {
			links.push(l);
			continue;
		}
		const path = pipePath(l.path, scale);
		if (path) links.push(path === l.path ? l : { ...l, path });
	}
	return { nodes, links };
}
