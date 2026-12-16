import {
	drawingPort,
	type DrawingConnection,
	type DrawingDocument,
	type DrawingObject,
	type DrawingPoint as Point
} from './drawing.js';
import { taperedLane } from './shared-routes.js';

interface Box {
	left: number;
	top: number;
	right: number;
	bottom: number;
}
interface Obstacle extends Box {
	id: string;
}
interface Segment extends Box {
	a: Point;
	b: Point;
}

function segment(a: Point, b: Point): Segment {
	return {
		a,
		b,
		left: Math.min(a[0], b[0]),
		top: Math.min(a[1], b[1]),
		right: Math.max(a[0], b[0]),
		bottom: Math.max(a[1], b[1])
	};
}

/** Keep local route checks local. Unusually long segments or large imported
 * symbols go into a shared list instead of allocating millions of buckets. */
class Index<T extends Box> {
	private cells = new Map<string, T[]>();
	private large: T[] = [];
	private all: T[] = [];
	private keys(box: Box) {
		const cell = (n: number) => Math.floor(n / 180);
		const x0 = cell(box.left),
			x1 = cell(box.right),
			y0 = cell(box.top),
			y1 = cell(box.bottom);
		if ((x1 - x0 + 1) * (y1 - y0 + 1) > 256) return null;
		const keys: string[] = [];
		for (let x = x0; x <= x1; x++) for (let y = y0; y <= y1; y++) keys.push(x + ':' + y);
		return keys;
	}
	add(item: T) {
		this.all.push(item);
		const keys = this.keys(item);
		if (!keys) this.large.push(item);
		else
			for (const key of keys) {
				const list = this.cells.get(key);
				if (list) list.push(item);
				else this.cells.set(key, [item]);
			}
	}
	near(box: Box) {
		const keys = this.keys(box);
		if (!keys) return this.all;
		const results = new Set(this.large);
		for (const key of keys) for (const item of this.cells.get(key) ?? []) results.add(item);
		return results;
	}
}

function obstacle(o: DrawingObject): Obstacle {
	const angle = (o.rotation * Math.PI) / 180;
	const cos = Math.abs(Math.cos(angle)),
		sin = Math.abs(Math.sin(angle));
	const w = Math.max(o.width / 2, 20),
		h = Math.max(o.height / 2, 25);
	const dx = cos * w + sin * h + 8,
		dy = sin * w + cos * h + 8;
	const box = { id: o.id, left: o.x - dx, top: o.y - dy, right: o.x + dx, bottom: o.y + dy };
	for (const port of o.ports) {
		const x = o.x + port.x * Math.cos(angle) - port.y * Math.sin(angle);
		const y = o.y + port.x * Math.sin(angle) + port.y * Math.cos(angle);
		box.left = Math.min(box.left, x - 6);
		box.right = Math.max(box.right, x + 6);
		box.top = Math.min(box.top, y - 6);
		box.bottom = Math.max(box.bottom, y + 6);
	}
	return box;
}

/** Reserve locked equipment before placing anything. A displaced object may
 * land on a later slot, so reserve the new positions as the layout proceeds. */
export function reserveDrawingPositions(document: DrawingDocument) {
	const occupied = new Index<Obstacle>();
	for (const o of document.objects) if (o.locked && o.sourceId) occupied.add(obstacle(o));
	return (object: DrawingObject, x: number, y: number) => {
		if (object.locked) return;
		const box = obstacle(object);
		box.left += x - object.x;
		box.right += x - object.x;
		box.top += y - object.y;
		box.bottom += y - object.y;
		// Each downward shift clears at least one previously occupied slot.
		for (let pass = 0; pass < document.objects.length; pass++) {
			let shift = 0;
			for (const o of occupied.near(box)) {
				if (box.left < o.right && box.right > o.left && box.top < o.bottom && box.bottom > o.top) {
					shift = Math.max(shift, Math.ceil((o.bottom - box.top + 12) / 10) * 10);
				}
			}
			if (!shift || y + shift > 1e9) break;
			box.top += shift;
			box.bottom += shift;
			y += shift;
		}
		occupied.add(box);
		object.x = x;
		object.y = y;
	};
}

// Intersect the open horizontal and vertical parameter intervals of a segment.
// Running along the edge of the padded rectangle is safe.
function hits(s: Segment, o: Box) {
	if (s.right <= o.left || s.left >= o.right || s.bottom <= o.top || s.top >= o.bottom)
		return false;
	const dx = s.b[0] - s.a[0],
		dy = s.b[1] - s.a[1];
	if (!dx || !dy) return true;
	const x0 = (o.left - s.a[0]) / dx,
		x1 = (o.right - s.a[0]) / dx;
	const y0 = (o.top - s.a[1]) / dy,
		y1 = (o.bottom - s.a[1]) / dy;
	return (
		Math.max(Math.min(x0, x1), Math.min(y0, y1)) < Math.min(Math.max(x0, x1), Math.max(y0, y1))
	);
}

const same = (a: Point, b: Point) => a[0] === b[0] && a[1] === b[1];
const cross = (a: Point, b: Point, c: Point) =>
	(b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);

const overlapCost = 2000;

/** A shared endpoint is free, a crossing costs a detour, and retracing a wire
 * is more expensive because it obscures both circuits. */
function penalty(s: Segment, t: Segment) {
	if (s.right < t.left || s.left > t.right || s.bottom < t.top || s.top > t.bottom) return 0;
	const u = cross(s.a, s.b, t.a),
		v = cross(s.a, s.b, t.b);
	if (!u && !v)
		return Math.min(s.right, t.right) > Math.max(s.left, t.left) ||
			Math.min(s.bottom, t.bottom) > Math.max(s.top, t.top)
			? overlapCost
			: 0;
	if (same(s.a, t.a) || same(s.a, t.b) || same(s.b, t.a) || same(s.b, t.b)) return 0;
	return u * v <= 0 && cross(t.a, t.b, s.a) * cross(t.a, t.b, s.b) <= 0 ? 700 : 0;
}

const lanePitch = 14;

interface Wire {
	connection: DrawingConnection;
	a: Point;
	b: Point;
	reversed: boolean;
	length: number;
	lane: number;
	outside?: Point[];
	bundle?: { halfWidth: number; path?: Point[] | null };
}

function wires(document: DrawingDocument, objects: Map<string, DrawingObject>) {
	const groups = new Map<string, Wire[]>();
	for (const connection of document.connections) {
		const from = objects.get(connection.from),
			to = objects.get(connection.to);
		if (!from || !to) continue;
		const reversed = from.id > to.id;
		const key = JSON.stringify(reversed ? [to.id, from.id] : [from.id, to.id]);
		const start = drawingPort(from, connection.fromPort),
			end = drawingPort(to, connection.toPort);
		const a = reversed ? end : start,
			b = reversed ? start : end;
		const group = groups.get(key) ?? [];
		group.push({
			connection,
			a,
			b,
			reversed,
			length: Math.hypot(b[0] - a[0], b[1] - a[1]),
			lane: 0
		});
		groups.set(key, group);
	}
	const sorted: Wire[] = [];
	for (const group of groups.values()) {
		// Sort conductors along the normal before spreading. Reversed branches
		// are restored to their source direction after routing.
		const { a, b } = group[0];
		group.sort(
			(s, t) => cross(a, b, s.a) - cross(a, b, t.a) || cross(a, b, s.b) - cross(a, b, t.b)
		);
		const bundle =
			group.length > 1 && group.every((w) => same(w.a, a) && same(w.b, b))
				? { halfWidth: ((group.length - 1) * lanePitch) / 2 }
				: undefined;
		for (const [i, w] of group.entries()) {
			w.bundle = bundle;
			w.lane = (i - (group.length - 1) / 2) * lanePitch;
			sorted.push(w);
		}
	}
	return sorted.sort((s, t) => s.length - t.length);
}

// A bent wire in a bundle follows the same corners as its neighbours.
// The candidate bends are orthogonal, so the two normals meet at their sum.
function offsetBends(path: Point[], lane: number) {
	if (!lane) return path.slice(1, -1);
	const first = taperedLane(path[0], path[1], lane, 32);
	const last = taperedLane(path.at(-2)!, path.at(-1)!, lane, 32);
	const bends = [first.path[1]];
	let before = first.dir;
	for (let i = 1; i < path.length - 1; i++) {
		const [x, y] = path[i];
		const after = taperedLane(path[i], path[i + 1], lane, 32).dir;
		bends.push([x - lane * (before[1] + after[1]), y + lane * (before[0] + after[0])]);
		before = after;
	}
	bends.push(last.path[2]);
	return bends;
}

/** Long links that close a ring can cross a whole stack of feeders twice.
 * Offer nested paths around the nearest outer edge. Start closest to that
 * edge so the access runs also stay clear of one another. */
function perimeter(wires: Wire[], box: Box) {
	for (const vertical of [true, false]) {
		const start = vertical ? box.left : box.top;
		const end = vertical ? box.right : box.bottom;
		const along = (w: Wire) => (vertical ? w.a[0] : w.a[1]);
		for (const sign of [-1, 1]) {
			const side = wires.filter(
				(w) =>
					w.length > 200 &&
					along(w) === (vertical ? w.b[0] : w.b[1]) &&
					(along(w) < (start + end) / 2 ? -1 : 1) === sign
			);
			side.sort((a, b) => sign * (along(b) - along(a)));
			for (const [i, w] of side.entries()) {
				const pad = 24 + lanePitch * i;
				const outer = (sign < 0 ? start : end) + sign * pad;
				const low = (vertical ? box.top : box.left) - pad;
				const high = (vertical ? box.bottom : box.right) + pad;
				const x = along(w);
				w.outside = vertical
					? [
							[x, low],
							[outer, low],
							[outer, high],
							[x, high]
						]
					: [
							[low, x],
							[low, outer],
							[high, outer],
							[high, x]
						];
				if (vertical ? w.a[1] > w.b[1] : w.a[0] > w.b[0]) w.outside.reverse();
			}
		}
	}
}

function expand(box: Box, margin: number): Box {
	return margin
		? {
				left: box.left - margin,
				top: box.top - margin,
				right: box.right + margin,
				bottom: box.bottom + margin
			}
		: box;
}

function detour(
	w: Wire,
	symbols: Index<Obstacle>,
	placed: Index<Segment>,
	bounds: Box,
	margin = 0
): Point[] | undefined {
	const { a, b, lane, connection: c } = w;
	let cost = Infinity;
	let best: Point[] | undefined;
	let { left, top, right, bottom } = segment(a, b);
	const include = (box: Box) => {
		left = Math.min(left, box.left);
		top = Math.min(top, box.top);
		right = Math.max(right, box.right);
		bottom = Math.max(bottom, box.bottom);
	};
	function tryPath(...bends: Point[]) {
		const path = [a, ...bends, b].filter((p, i, list) => i === 0 || !same(list[i - 1], p));
		if (
			path.length < 2 ||
			path.some((p) => p.some((x) => !Number.isFinite(x) || Math.abs(x) > 1e9))
		)
			return;
		let score = 12 * (path.length - 2);
		for (let i = 1; i < path.length; i++) {
			const s = segment(path[i - 1], path[i]);
			// A bundle needs room on both sides of its centre line and at
			// its corners. Short runs can reverse when the lanes are offset.
			const length = Math.hypot(s.right - s.left, s.bottom - s.top);
			if (margin && path.length > 2 && length <= 2 * margin) return;
			for (let j = 1; j < i - 1; j++) {
				const earlier = segment(path[j - 1], path[j]);
				if (margin ? hits(s, expand(earlier, 2 * margin)) : penalty(s, earlier)) return;
			}
			for (const o of symbols.near(expand(s, margin))) {
				if (o.id === c.from || o.id === c.to) continue;
				const box = expand(o, margin);
				if (hits(s, box)) {
					include(box);
					return;
				}
			}
			score += length;
			if (score >= cost) return;
			for (const t of placed.near(s)) {
				const extra = penalty(s, t);
				if (extra) {
					if (path.length === 2) include(t);
					score += extra;
					if (score >= cost) return;
				}
			}
		}
		if (score < cost) {
			cost = score;
			best = path;
		}
	}
	if (same(a, b)) {
		const d = 80 + Math.abs(lane),
			side = lane < 0 ? -d : d;
		tryPath([a[0] + side, a[1]], [a[0] + side, a[1] + d], [a[0], a[1] + d]);
		return best;
	}
	if (w.bundle?.path) {
		tryPath(...offsetBends(w.bundle.path, lane));
		if (best) return best;
	}
	if (lane) tryPath(...taperedLane(a, b, lane, 32).path.slice(1, -1));
	else tryPath();
	if (cost <= w.length + 60) return best;

	const across = (x: number) => tryPath([x, a[1]], [x, b[1]]);
	const down = (y: number) => tryPath([a[0], y], [b[0], y]);
	if (a[0] !== b[0] && a[1] !== b[1]) {
		if (!lane) {
			tryPath([a[0], b[1]]);
			tryPath([b[0], a[1]]);
		}
		across((a[0] + b[0]) / 2 + lane);
		down((a[1] + b[1]) / 2 + lane);
	}
	// Pass between columns and rows without following a shared trunk.
	// In a packed grid the clear strip between adjacent symbols is centred
	// half a pitch from the corresponding terminal.
	const dx = Math.sign(b[0] - a[0]) || 1,
		dy = Math.sign(b[1] - a[1]) || 1;
	const turn = 2 * margin + 12;
	const gapX = Math.max(90, turn) + lane,
		gapY = Math.max(55, turn) + lane;
	for (const along of [1, -1]) {
		const x = a[0] + along * dx * gapX,
			y = a[1] + along * dy * gapY;
		if (a[1] !== b[1]) across(x);
		if (a[0] !== b[0]) down(y);
		const u = b[0] - dx * gapX,
			v = b[1] - dy * gapY;
		tryPath([x, a[1]], [x, v], [b[0], v]);
		tryPath([a[0], y], [u, y], [u, b[1]]);
	}
	// Each failed candidate expands the envelope to include the obstacle.
	// Bound the work even if a locked symbol covers a terminal completely.
	for (let pass = 0; pass < 4; pass++) {
		const before = [left, top, right, bottom];
		const padX = Math.max(70, turn) + Math.abs(lane);
		const padY = Math.max(42, turn) + Math.abs(lane);
		const xs = [left - padX, right + padX];
		const ys = [top - padY, bottom + padY];
		for (const x of xs) if (a[1] !== b[1]) across(x);
		for (const y of ys) if (a[0] !== b[0]) down(y);
		if (cost > w.length + 500)
			for (const x of xs)
				for (const y of ys) {
					tryPath([x, a[1]], [x, y], [b[0], y]);
					tryPath([a[0], y], [x, y], [x, b[1]]);
				}
		if (best || before.every((n, i) => n === [left, top, right, bottom][i])) break;
	}
	if (w.outside && cost > w.length + 1000) tryPath(...w.outside);
	// When both terminal columns are obstructed, turn out of each one.
	// Try two nearby gaps first, one row beyond the immediate neighbours.
	if (cost > w.length + overlapCost) {
		const rows = [a[1] + dy * 3 * gapY, b[1] - dy * 3 * gapY];
		const between = (x: number, u: number, ys: number[]) => {
			if (x === u) return;
			for (const y of ys) tryPath([x, a[1]], [x, y], [u, y], [u, b[1]]);
		};
		between(a[0] + dx * gapX, b[0] - dx * gapX, rows);
		// Bound the wider search to wires with no clear route. Include
		// staggered columns and a route outside the entire drawing.
		if (!best) {
			const pad = Math.max(60, turn) + Math.abs(lane);
			const ys = [top - pad, bottom + pad, bounds.top - pad, bounds.bottom + pad, ...rows];
			const shifts = [-gapX, gapX, -1.5 * gapX, 1.5 * gapX];
			for (const i of shifts) for (const j of shifts) between(a[0] + i, b[0] + j, ys);
		}
	}
	return best;
}

/** Replace bends, never ports or endpoints. If a terminal is boxed in, keep
 * its previous route and let the editor report the number of blocked wires. */
export function routeDrawing(document: DrawingDocument): number {
	const symbols = new Index<Obstacle>(),
		placed = new Index<Segment>();
	const objects = new Map(document.objects.map((o) => [o.id, o]));
	const box = { left: Infinity, top: Infinity, right: -Infinity, bottom: -Infinity };
	for (const o of objects.values())
		if (o.kind !== 'image' && o.kind !== 'frame') {
			const symbol = obstacle(o);
			symbols.add(symbol);
			box.left = Math.min(box.left, symbol.left);
			box.right = Math.max(box.right, symbol.right);
			box.top = Math.min(box.top, symbol.top);
			box.bottom = Math.max(box.bottom, symbol.bottom);
		}
	let blocked = 0;
	const sorted = wires(document, objects);
	perimeter(sorted, box);
	for (const wire of sorted) {
		if (wire.bundle && wire.bundle.path === undefined) {
			// Try a common corridor once. A narrow exit may still allow
			// separate routes, which the ordinary per-wire pass will try.
			wire.bundle.path =
				detour({ ...wire, lane: 0 }, symbols, placed, box, wire.bundle.halfWidth) ?? null;
		}
		const path = detour(wire, symbols, placed, box);
		if (!path) {
			blocked++;
			continue;
		}
		for (let i = 1; i < path.length; i++) placed.add(segment(path[i - 1], path[i]));
		wire.connection.bends = (wire.reversed ? path.reverse() : path).slice(1, -1);
	}
	return blocked;
}

/** Keep branch labels on the longest visible run of a routed wire. */
export function drawingRunMiddle(points: Point[], labelSize = 0, characters = 0): Point {
	let longest = -1,
		mid = points[0];
	for (let i = 1; i < points.length; i++) {
		const [x, y] = points[i - 1],
			[u, v] = points[i];
		const length = Math.hypot(x - u, y - v);
		if (length > longest) {
			longest = length;
			// Offset perpendicular to the run so the wire stays clear of the text.
			const side = u < x ? -1 : 1;
			const nx = (side * (y - v)) / (length || 1),
				ny = Math.abs(x - u) / (length || 1);
			const offset = labelSize * (0.75 + Math.abs(nx) * characters * 0.32);
			mid = [(x + u) / 2 + nx * offset, (y + v) / 2 + ny * offset + labelSize * 0.4];
		}
	}
	return mid;
}
