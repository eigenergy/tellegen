import { expect, it } from 'vitest';
import type { Network } from '../src/lib/api.js';
import {
	arrangeDrawing,
	createDrawing,
	drawingBounds,
	drawingPaths,
	drawingPort,
	parseDrawing,
	restoreDrawing,
	type DrawingPoint as Point
} from '../src/lib/diagram/drawing.js';
import { compactDrawing } from '../src/lib/diagram/drawing-layout.js';
import { drawingRunMiddle, routeDrawing } from '../src/lib/diagram/drawing-routing.js';

function drawing(points: Point[], edges: [number, number][]) {
	const network = {
		buses: points.map(([lon, lat], id) => ({ id, name: `Bus ${id}`, lon, lat })),
		branches: edges.map(([from, to], id) => ({ id, from, to, status: 1, path: [] })),
		coordinate_space: 'diagram'
	} as Network;
	const doc = createDrawing(network, 'Test');
	for (const [i, object] of doc.objects.entries()) [object.x, object.y] = points[i];
	return doc;
}

function feeder(count: number, fan: number) {
	return drawing(
		Array.from({ length: count }, () => [0, 0]),
		Array.from({ length: count - 1 }, (_, i) => [Math.floor(i / fan), i + 1])
	);
}

it('packs a bushy feeder deterministically without moving annotations, losing ports or changing identifiers', () => {
	const d = feeder(1000, 3);
	arrangeDrawing(d);
	const previous = drawingBounds(d);
	d.objects.push({
		...d.objects[0],
		sourceId: undefined,
		id: 'frame',
		kind: 'frame',
		x: 600,
		y: 280
	});
	const reference = structuredClone(d);
	expect(compactDrawing(d)).toBe(0);
	expect(Math.max(...drawingBounds(d).slice(2))).toBeLessThan(previous[3] / 4);
	checkBusbars(d);
	expect(new Set(d.objects.slice(0, -1).map((o) => [o.x, o.y].join(','))).size).toBe(1000);
	expect(d.objects.at(-1)).toEqual(reference.objects.at(-1));
	const saved = JSON.stringify(d);
	expect(restoreDrawing(parseDrawing(saved, d.network), reference)).toEqual(d);
	compactDrawing(d);
	expect(JSON.stringify(d)).toBe(saved);
});

it('keeps locked positions and separates disconnected trees', () => {
	const d = drawing(
		[
			[777, 555],
			[0, 0],
			[0, 0],
			[0, 0]
		],
		[
			[0, 1],
			[2, 3]
		]
	);
	d.objects[0].locked = true;
	compactDrawing(d);
	expect(d.objects[0]).toMatchObject({ x: 777, y: 555 });
	expect(d.objects[2].y).toBeGreaterThan(d.objects[1].y);
});

it('clears a rotated symbol and its extended ports while preserving custom endpoints', () => {
	const d = drawing(
		[
			[0, 0],
			[400, 0],
			[200, 0]
		],
		[[0, 1]]
	);
	d.objects[0].rotation = 90;
	d.connections[0].fromPort = 'out';
	d.connections[0].toPort = 'in';
	d.objects[2].rotation = 90;
	d.objects[2].width = 160;
	d.objects[2].ports[0].x = -100;
	const original = structuredClone(d.objects);
	expect(routeDrawing(d)).toBe(0);
	const [{ points }] = drawingPaths(d);
	expect(d.objects).toEqual(original);
	expect(points[0]).toEqual(drawingPort(d.objects[0], 'out'));
	expect(points.at(-1)).toEqual([385, 0]);
	const [x, y] = drawingRunMiddle(points);
	expect(Math.abs(y)).toBeGreaterThan(80);
	expect(x).toBeGreaterThan(100);
	expect(x).toBeLessThan(300);
});

it('escapes both terminal rows when a single jog would cross another busbar', () => {
	const d = drawing(
		[
			[0, 0],
			[540, 0],
			[0, -110],
			[0, 110],
			[540, -110],
			[540, 110],
			[270, 0],
			[-180, 0],
			[720, 0]
		],
		[[0, 1]]
	);
	d.objects[6].rotation = 90;
	expect(routeDrawing(d)).toBe(0);
	checkBusbars(d);
	// Check the full height of the vertical busbar in the middle.
	const [{ points }] = drawingPaths(d);
	const crossing = points.findIndex(([x]) => x >= 270);
	expect(crossing).toBeGreaterThan(0);
	const [x, y] = points[crossing - 1],
		[u, v] = points[crossing];
	expect(Math.abs(y + ((270 - x) / (u - x)) * (v - y))).toBeGreaterThan(50);
});

it('preserves bends and reports a blocked port when locked symbols overlap', () => {
	const d = drawing(
		[
			[0, 0],
			[600, 0],
			[0, 0]
		],
		[[0, 1]]
	);
	d.connections[0].bends = [[21, 54]];
	d.objects[2].locked = true;
	expect(routeDrawing(d)).toBe(1);
	expect(d.connections[0].bends).toEqual([[21, 54]]);
});

it('detours around a crossing instead of introducing a false junction', () => {
	const d = drawing(
		[
			[0, 0],
			[240, 240],
			[0, 240],
			[240, 0]
		],
		[
			[0, 1],
			[2, 3]
		]
	);
	expect(routeDrawing(d)).toBe(0);
	const [first, second] = drawingPaths(d);
	expect(first.points).toHaveLength(2);
	expect(second.points.length).toBeGreaterThan(2);
	// The first wire is y=x between 0 and 240. Check the finite segment,
	// including either end, against every leg of the rerouted second wire.
	for (let i = 1; i < second.points.length; i++) {
		const [x, y] = second.points[i - 1],
			[u, v] = second.points[i];
		const t = (y - x) / (u - x - v + y);
		const intersection = x + t * (u - x);
		expect(t >= 0 && t <= 1 && intersection >= 0 && intersection <= 240).toBe(false);
	}
});

it('tapers opposite-direction circuits to their actual terminals with equal spacing', () => {
	const d = drawing(
		[
			[0, 0],
			[300, 0]
		],
		[
			[0, 1],
			[1, 0],
			[0, 1]
		]
	);
	expect(routeDrawing(d)).toBe(0);
	const paths = drawingPaths(d);
	expect(paths.map((p) => drawingRunMiddle(p.points))).toEqual([
		[150, -14],
		[150, 0],
		[150, 14]
	]);
	expect(paths[1].points).toEqual([
		[300, 0],
		[0, 0]
	]);
	expect(paths[0].points[0]).toEqual([0, 0]);
	expect(paths[2].points.at(-1)).toEqual([300, 0]);
});

it('routes a wide fan through gaps without encountering unrelated busbars', () => {
	const d = feeder(65, 64);
	expect(compactDrawing(d)).toBe(0);
	checkBusbars(d);
});

function checkBusbars(d: ReturnType<typeof drawing>) {
	for (const { connection, points } of drawingPaths(d)) {
		for (const o of d.objects) {
			if (o.id === connection.from || o.id === connection.to) continue;
			for (let i = 1; i < points.length; i++) {
				const [x, y] = points[i - 1],
					[u, v] = points[i];
				if (y === v) {
					if (y === o.y && Math.min(x, u) <= o.x + 50 && Math.max(x, u) >= o.x - 50)
						throw new Error('Wire along ' + o.id);
				} else {
					const t = (o.y - y) / (v - y);
					if (t >= 0 && t <= 1 && Math.abs(x + t * (u - x) - o.x) <= 50)
						throw new Error('Wire through ' + o.id);
				}
			}
		}
	}
}

it('reserves locked slots before placing unlocked equipment', () => {
	const d = feeder(3, 1);
	d.objects[0].locked = true;
	d.objects[0].x = 280;
	d.objects[0].y = 100;
	expect(compactDrawing(d)).toBe(0);
	expect(d.objects[0]).toMatchObject({ x: 280, y: 100 });
	expect(d.objects[1].y).toBeGreaterThan(160);
	expect(d.objects[2].y).toBeGreaterThan(d.objects[1].y + 60);
});

it('keeps detours on parallel lanes around a third busbar', () => {
	const d = drawing(
		[
			[0, 0],
			[600, 0],
			[300, 0]
		],
		[
			[0, 1],
			[1, 0],
			[0, 1]
		]
	);
	expect(routeDrawing(d)).toBe(0);
	const heights = drawingPaths(d).map((p) => drawingRunMiddle(p.points)[1]);
	expect(heights.every((y) => Math.abs(y) > 20)).toBe(true);
	expect(Math.abs(heights[0] - heights[1])).toBe(14);
	expect(Math.abs(heights[2] - heights[1])).toBe(14);
});

function crossings(d: ReturnType<typeof drawing>, includeSharedEnds = false) {
	const segments = drawingPaths(d).flatMap(({ points, connection }) =>
		points.slice(1).map((b, i) => ({ a: points[i], b, connection }))
	);
	const side = (a: Point, b: Point, p: Point) =>
		(b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
	let count = 0;
	for (let i = 0; i < segments.length; i++) {
		const { a, b, connection: c } = segments[i];
		for (let j = 0; j < i; j++) {
			const { a: p, b: q, connection: r } = segments[j];
			if (c === r) continue;
			if (
				!includeSharedEnds &&
				(c.from === r.from || c.to === r.to || c.from === r.to || c.to === r.from)
			)
				continue;
			if (side(a, b, p) * side(a, b, q) < 0 && side(p, q, a) * side(p, q, b) < 0) count++;
		}
	}
	return count;
}

it('reduces proper crossings in the 1,000-bus mesh without passing through symbols', () => {
	// Same graph as the browser fixture. Long links join opposite ends
	// of a layer and need space outside the interior of the network.
	const count = 1000,
		columns = Math.ceil(Math.sqrt(count));
	const d = drawing(
		Array.from({ length: count }, () => [0, 0]),
		[
			...Array.from({ length: count - 1 }, (_, i): [number, number] => [i, i + 1]),
			...Array.from({ length: count - columns }, (_, i): [number, number] => [i, i + columns])
		]
	);
	arrangeDrawing(d);
	const previous = crossings(d);
	expect(previous).toBeGreaterThan(0);
	expect(compactDrawing(d)).toBe(0);
	expect(crossings(d)).toBeLessThan(previous / 2);
	checkBusbars(d);
});

it('clears a column of locked busbars longer than 32 slots', () => {
	const slots: Point[] = Array.from({ length: 40 }, (_, i) => [100, 100 + 80 * i]);
	const d = drawing([[400, 100], ...slots], []);
	for (const o of d.objects.slice(1)) o.locked = true;
	expect(compactDrawing(d)).toBe(0);
	expect(d.objects.slice(1).map((o) => [o.x, o.y])).toEqual(slots);
	expect(d.objects[0].y).toBeGreaterThan(slots.at(-1)![1] + 60);
});

it('keeps parallel lanes separate when only the outside lane would hit a busbar', () => {
	const d = drawing(
		[
			[0, 0],
			[600, 20],
			[480, -20]
		],
		[
			[0, 1],
			[1, 0]
		]
	);
	expect(routeDrawing(d)).toBe(0);
	expect(crossings(d, true)).toBe(0);
	checkBusbars(d);
});
