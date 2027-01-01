import type { NetworkBranch, NetworkBus, SolutionFlow } from '@tellegen/engine';
import { nearestLongitude, unwrapLongitudePath } from './antimeridian.js';
import { transferReading } from './diagram/transmission-transfer.js';
import { readable } from './format.js';

type Geometry = { buses: NetworkBus[]; branches: NetworkBranch[] };
type Segment = {
	/** The branch this arrow rides, to follow it from one solve to the next. */
	id?: number;
	a: [number, number];
	b: [number, number];
	label?: string;
	radius?: number;
	/** Relative arrow speed: power carried, against the heaviest line shown. */
	rate?: number;
	/** Where the arrow's loop starts, as a fraction of its sweep. Defaults to a
	 * stagger by route order. */
	phase?: number;
};
type XY = { x: number; y: number };
const MAX_ARROWS = 160;
const MAX_LINES = 2000;

function distance(p: [number, number], bus: NetworkBus) {
	const dx = (nearestLongitude(p[0], bus.lon) - bus.lon) * Math.cos((bus.lat * Math.PI) / 180);
	return Math.hypot(dx, p[1] - bus.lat);
}

/** Respect the route's own order, which need not be the electrical from/to order.
 * Skip loops and routes that do not distinguish the two endpoints. */
function segment(branch: NetworkBranch, from: NetworkBus, to: NetworkBus, direction: number) {
	if (branch.path.length < 2 || branch.path.length > 128 || from.id === to.id) return;
	const path = unwrapLongitudePath(branch.path);
	const first = path[0],
		last = path[path.length - 1];
	const df = distance(last, from) - distance(first, from);
	const dt = distance(first, to) - distance(last, to);
	if (!(df * dt > 1e-14)) return;

	// Use a real segment, never the chord between the stations.
	const scale = Math.cos((from.lat * Math.PI) / 180);
	let length = 0,
		index = 0;
	for (let i = 1; i < path.length; i++) {
		const dx = (path[i][0] - path[i - 1][0]) * scale;
		const dy = path[i][1] - path[i - 1][1];
		const size = dx * dx + dy * dy;
		if (size > length) {
			length = size;
			index = i;
		}
	}
	if (!index) return;
	const a = path[index - 1],
		b = path[index];
	return df * direction > 0 ? { a, b } : { a: b, b: a };
}

/** For large networks keep only the selection. Never index a whole case for one arrow. */
export function transferSegments(
	network: Geometry,
	flows: SolutionFlow[],
	dc: boolean,
	selected: number | null,
	radius?: (bus: NetworkBus) => number
) {
	const result: Segment[] = [];
	function add(branch: NetworkBranch, from?: NetworkBus, to?: NetworkBus, flow?: SolutionFlow) {
		if (!from || !to || !flow || branch.status !== 1) return;
		const reading = transferReading(flow, dc);
		if (!reading.direction) return;
		const part = segment(branch, from, to, reading.direction);
		if (part)
			result.push({
				id: branch.id,
				...part,
				rate: reading.magnitude,
				radius: radius && Math.max(radius(from), radius(to)),
				label: selected === null ? undefined : readable(reading.magnitude, 'MW').text
			});
	}
	if (selected !== null) {
		const b = network.branches.find((b) => b.id === selected);
		if (b)
			add(
				b,
				network.buses.find((bus) => bus.id === b.from),
				network.buses.find((bus) => bus.id === b.to),
				flows.find((flow) => flow.branch === selected)
			);
	} else if (
		network.branches.length <= MAX_LINES &&
		network.buses.length <= 2 * MAX_LINES &&
		flows.length <= MAX_LINES
	) {
		const buses = new Map(network.buses.map((b) => [b.id, b]));
		const lookup = new Map(flows.map((f) => [f.branch, f]));
		for (const b of network.branches) add(b, buses.get(b.from), buses.get(b.to), lookup.get(b.id));
	}
	// Arrows move at a speed that grows with the power they carry, on a square
	// root so a light line still visibly moves: the map reads as a flow field.
	const heaviest = Math.max(0, ...result.map((s) => s.rate ?? 0));
	for (const s of result)
		s.rate =
			heaviest > 0 && selected === null ? 0.4 + 1.2 * Math.sqrt((s.rate ?? 0) / heaviest) : 1;
	return result;
}

/** Where an arrow's loop starts: its own phase, else a stagger by route order. */
function startPhase(segment: Segment, index: number) {
	return segment.phase ?? (index * 0.618) % 1;
}

/** A new solve changes each arrow's speed. Speed multiplies the running clock,
 * so a new rate alone would jump every arrow to wherever that rate would have
 * put it by now. Fold the position each line's arrow has reached at `time` into
 * the phase its new speed continues from, so the arrows carry on from where
 * they are. Lines new to the set keep their stagger. */
export function carryPhases(next: Segment[], previous: Segment[], time: number) {
	const before = new Map<number, { segment: Segment; index: number }>();
	for (const [index, segment] of previous.entries())
		if (segment.id !== undefined) before.set(segment.id, { segment, index });
	for (const [index, segment] of next.entries()) {
		const old = segment.id === undefined ? undefined : before.get(segment.id);
		if (!old) continue;
		const reached = (time / 2400) * (old.segment.rate ?? 1) + startPhase(old.segment, old.index);
		const phase = (reached - (time / 2400) * (segment.rate ?? 1)) % 1;
		segment.phase = phase < 0 ? phase + 1 : phase;
	}
	return next;
}

type Arrow = XY & {
	u: number;
	v: number;
	travel: number;
	length: number;
	phase: number;
	rate: number;
};

/** Project only when the camera or operating point changes. Animation uses
 * these screen coordinates without waking MapLibre or rebuilding Deck layers. */
export function projectTransfers(
	segments: Segment[],
	project: (p: [number, number]) => XY,
	center: number,
	width: number,
	height: number,
	markerScale = 1
) {
	const arrows: Arrow[] = [];
	let label: XY | undefined;
	let focus: (XY & { gap: number }) | undefined;
	for (const [i, segment] of segments.entries()) {
		const { a, b, label: text, radius = 0, rate = 1 } = segment;
		const shift = nearestLongitude(a[0], center) - a[0];
		const start = project([a[0] + shift, a[1]]);
		const end = project([b[0] + shift, b[1]]);
		const x = (start.x + end.x) / 2,
			y = (start.y + end.y) / 2;
		if (!(x > 0 && x < width && y > 0 && y < height)) continue;
		const dx = end.x - start.x,
			dy = end.y - start.y;
		const length = Math.hypot(dx, dy);
		if (length < (text ? 30 : 46)) continue;
		const halfSize = text ? 8 : 5;
		const unit = halfSize / length;
		// Keep the tip and tail clear of both buses. Limit the travel on
		// long lines so a selected arrow stays close to its fixed MW label.
		const clearance = Math.max(text ? 5 : 10, radius * markerScale + 3);
		const sweep = Math.min(120, length - 2 * (halfSize + clearance));
		if (sweep < 0) continue;
		const travel = sweep / halfSize;
		// Stagger by route order so panning another arrow off screen, or
		// sorting by visible length, never changes this arrow's position.
		const phase = startPhase(segment, i);
		arrows.push({ x, y, u: unit * dx, v: unit * dy, length, travel, phase, rate });
		if (text) {
			// Keep the inspector beyond the full sweep and its pointer.
			let extent = sweep / 2 + 12;
			if (length >= 85) {
				// Offset along the normal by the projection of the label's
				// half-width and half-height, plus the arrowhead and halo.
				const halfWidth = text.length * 4.5;
				const sign = Math.abs(dx) > Math.abs(dy) ? Math.sign(dx) : Math.sign(dy);
				const nx = (sign * dy) / length,
					ny = (-sign * dx) / length;
				const offset = 15 + Math.abs(nx) * halfWidth + Math.abs(ny) * 10;
				label = { x: x + nx * offset, y: y + ny * offset };
				extent = Math.max(extent, Math.abs(nx * offset) + halfWidth, Math.abs(ny * offset) + 10);
			}
			focus = { x, y, gap: Math.ceil(extent) + 12 };
		}
	}
	if (arrows.length > MAX_ARROWS) {
		arrows.sort((a, b) => b.length - a.length);
		arrows.length = MAX_ARROWS;
	}
	return { arrows, label, focus };
}

/** One SVG path for the whole map. Stagger the loops and keep their phase
 * independent of zoom, so arrows don't jump backwards while a line grows.
 * Without a clock, centre each arrow. */
export function transferPath(arrows: Arrow[], time?: number) {
	let path = '';
	for (const arrow of arrows) {
		const { u, v, travel } = arrow;
		const phase = time === undefined ? 0.5 : ((time / 2400) * arrow.rate + arrow.phase) % 1;
		const offset = (phase - 0.5) * travel;
		const x = arrow.x + u * offset;
		const y = arrow.y + v * offset;
		path +=
			'M' +
			(x + u) +
			' ' +
			(y + v) +
			'L' +
			(x - u - v * 0.9) +
			' ' +
			(y - v + u * 0.9) +
			'L' +
			(x - u + v * 0.9) +
			' ' +
			(y - v - u * 0.9) +
			'Z';
	}
	return path;
}
