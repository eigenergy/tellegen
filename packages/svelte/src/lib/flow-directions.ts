import type { NetworkBranch, NetworkBus, SolutionFlow } from '@tellegen/engine';
import { nearestLongitude, unwrapLongitudePath } from './antimeridian.js';
import { transferReading } from './diagram/transmission-transfer.js';
import { readable } from './format.js';

type Geometry = { buses: NetworkBus[]; branches: NetworkBranch[] };
type Segment = { a: [number, number]; b: [number, number]; label?: string };
type XY = { x: number; y: number };
const MAX_LINES = 160;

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
	selected: number | null
) {
	const result: Segment[] = [];
	function add(branch: NetworkBranch, from?: NetworkBus, to?: NetworkBus, flow?: SolutionFlow) {
		if (!from || !to || !flow || branch.status !== 1) return;
		const reading = transferReading(flow, dc);
		if (!reading.direction) return;
		const part = segment(branch, from, to, reading.direction);
		if (part)
			result.push({
				...part,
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
	return result;
}

export function projectTransfers(
	segments: Segment[],
	project: (p: [number, number]) => XY,
	center: number,
	width: number,
	height: number
) {
	let path = '';
	let label: XY | undefined;
	for (const { a, b, label: text } of segments) {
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
		const unit = (text ? 8 : 5) / length;
		const u = unit * dx,
			v = unit * dy;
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
		if (text && length >= 85) {
			label = Math.abs(dy) < Math.abs(dx) ? { x, y: y - 15 } : { x: x + 42, y: y + 4 };
		}
	}
	return { path, label };
}
