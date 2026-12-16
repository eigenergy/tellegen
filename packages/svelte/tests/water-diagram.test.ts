import { describe, expect, it } from 'vitest';
import type { WaterCase as WaterNetwork } from '@tellegen/engine';
import {
	basin,
	bowTie,
	checkMark,
	forceLayout,
	hasDrawing,
	isRegulating,
	linkSymbol,
	nodeSymbol,
	pilot,
	waterDiagram,
	waterMarkers
} from '../src/lib/water-diagram.js';
import { lngLatToMercator } from '../src/lib/diagram/basemap.js';
import { fitBounds, maxZoomFor, toScreen } from '../src/lib/diagram/camera.js';

const node = (
	id: string,
	kind: 'junction' | 'reservoir' | 'tank',
	x: number | null,
	y: number | null
) => ({
	id,
	kind,
	x,
	y,
	elevation: 0,
	demand: 0,
	fixed_head: null
});
const link = (
	id: string,
	kind: 'pipe' | 'pump' | 'valve',
	from: string,
	to: string,
	vertices: [number, number][] = []
) => ({
	id,
	kind,
	from,
	to,
	vertices,
	closed: false,
	check_valve: false,
	length: null,
	diameter: null,
	roughness: null,
	minor_loss: null,
	curve: null,
	power: null,
	speed: null,
	valve: null,
	setting: null
});
const network = (
	nodes: ReturnType<typeof node>[],
	links: ReturnType<typeof link>[]
): WaterNetwork => ({
	title: [],
	flow_units: 'LPS',
	headloss: 'H-W',
	duration: 0,
	hydraulic_step: 3600,
	pattern_step: 3600,
	nodes,
	links,
	tanks: [],
	pumps: [],
	controls: 0,
	rules: false,
	diagnostics: [],
	unsupported: null,
	map_units: 'none',
	crs: null,
	geo: null
});

describe('waterDiagram', () => {
	const net = network(
		[node('R', 'reservoir', 0, 0), node('J', 'junction', 100, 0), node('T', 'tank', 100, 100)],
		[link('PU', 'pump', 'R', 'J'), link('P', 'pipe', 'J', 'T', [[150, 50]])]
	);

	it('mirrors drawing Y so up in the file is up on the canvas', () => {
		const d = waterDiagram(net, 'drawing');
		const t = d.nodes.find((n) => n.id === 'T')!;
		expect([t.px, t.py]).toEqual([100, -100]);
		expect(d.bounds).toEqual([0, -100, 150, 0]);
		expect(d.links.find((l) => l.id === 'P')!.path).toEqual([
			[100, 0],
			[150, -50],
			[100, -100]
		]);
	});

	it('draws longitude and latitude in Web Mercator metres about the centre', () => {
		const geo = network(
			[node('R', 'reservoir', 146.8, -19.26), node('J', 'junction', 146.81, -19.25)],
			[link('P', 'pipe', 'R', 'J', [[146.805, -19.255]])]
		);
		const d = waterDiagram(geo, 'drawing', undefined, { geographic: true });
		const [ox, oy] = d.mercatorOrigin!;
		const [rx, ry] = lngLatToMercator(146.8, -19.26);
		const r = d.nodes.find((n) => n.id === 'R')!;
		expect(r.px).toBeCloseTo(rx - ox, 6);
		expect(r.py).toBeCloseTo(ry - oy, 6);
		// North is up (y down), and the centre is the origin.
		const j = d.nodes.find((n) => n.id === 'J')!;
		expect(j.py).toBeLessThan(r.py);
		expect(r.px + j.px).toBeCloseTo(0, 6);
		// About 1.1 km east per 0.01° here, in metres, not degrees.
		expect(j.px - r.px).toBeGreaterThan(1000);
		expect(d.links[0]!.path).toHaveLength(3);
		// A planar drawing keeps its units and has no origin.
		expect(waterDiagram(geo, 'drawing').mercatorOrigin).toBeUndefined();
	});

	it('puts a pump symbol halfway, pointing from → to', () => {
		const d = waterDiagram(net, 'drawing');
		const pump = d.links.find((l) => l.id === 'PU')!;
		expect(pump.mid).toEqual([50, 0]);
		expect(pump.dir).toEqual([1, 0]);
		const [tri] = linkSymbol(pump, 10);
		// The apex lies furthest along the direction of flow.
		expect(Math.max(...tri!.map((p) => p[0]))).toBeGreaterThan(50);
		expect(
			linkSymbol(
				d.links.find((l) => l.id === 'P')!,
				10
			)
		).toEqual([]);
	});

	it('fills the free width of a phone with a small geographic drawing', () => {
		const geo = network(
			[node('R', 'reservoir', -101.53, 34.51), node('J', 'junction', -101.51, 34.51)],
			[link('P', 'pipe', 'R', 'J', [[-101.52, 34.5]])]
		);
		const d = waterDiagram(geo, 'drawing', undefined, { geographic: true });
		const view = { width: 390, height: 844 };
		const free = { left: 60, right: 60, top: 200, bottom: 450 };
		const camera = fitBounds(d.bounds, view, free, maxZoomFor(d.bounds));
		const [a, bend, b] = d.links[0]!.path.map((p) => toScreen(p, camera, view));
		expect(a![0]).toBeCloseTo(free.left);
		expect(b![0]).toBeCloseTo(view.width - free.right);
		expect(bend![0]).toBeCloseTo(view.width / 2);
		expect(bend![1]).toBeLessThanOrEqual(view.height - free.bottom);
	});

	it('fills a tank from the bottom', () => {
		const d = waterDiagram(net, 'drawing');
		const t = d.nodes.find((n) => n.id === 'T')!;
		const full = nodeSymbol(t, 10);
		const half = nodeSymbol(t, 10, 0.5);
		expect(half[2]).toEqual(full[2]);
		expect(half[0]![1]).toBeCloseTo((full[0]![1] + full[2]![1]) / 2);
	});

	it('lays out a network without coordinates as a schematic', () => {
		const bare = network(
			[
				node('R', 'reservoir', null, null),
				node('J1', 'junction', null, null),
				node('J2', 'junction', null, null)
			],
			[link('P1', 'pipe', 'R', 'J1'), link('P2', 'pipe', 'J1', 'J2')]
		);
		expect(hasDrawing(bare)).toBe(false);
		const d = waterDiagram(bare, 'schematic');
		expect(d.nodes).toHaveLength(3);
		expect(d.links).toHaveLength(2);
		expect(d.unplaced).toBe(0);
		expect(waterDiagram(bare, 'drawing').unplaced).toBe(3);
	});
});

describe('forceLayout', () => {
	it('keeps nodes apart and linked nodes about one spacing away, deterministically', () => {
		// A 3×3 grid of pipes, seeded all on one line.
		const seed: [number, number][] = Array.from({ length: 9 }, (_, i) => [i, 0]);
		const edges: [number, number][] = [];
		for (let r = 0; r < 3; r++)
			for (let c = 0; c < 3; c++) {
				const i = 3 * r + c;
				if (c < 2) edges.push([i, i + 1]);
				if (r < 2) edges.push([i, i + 3]);
			}
		const a = forceLayout(seed, edges);
		expect(forceLayout(seed, edges)).toEqual(a);
		let closest = Infinity;
		for (let i = 0; i < 9; i++)
			for (let j = i + 1; j < 9; j++)
				closest = Math.min(closest, Math.hypot(a[i]![0] - a[j]![0], a[i]![1] - a[j]![1]));
		expect(closest).toBeGreaterThan(30);
		for (const [i, j] of edges) {
			const d = Math.hypot(a[i]![0] - a[j]![0], a[i]![1] - a[j]![1]);
			expect(d).toBeGreaterThan(30);
			expect(d).toBeLessThan(300);
		}
	});
});

describe('markers and their symbols', () => {
	const net = network(
		[
			node('R', 'reservoir', 0, 0),
			node('A', 'junction', 100, 0),
			node('B', 'junction', 200, 0),
			node('C', 'junction', 300, 0),
			node('D', 'junction', 400, 0),
			node('E', 'junction', 500, 0)
		],
		[
			{ ...link('PU', 'pump', 'R', 'A') },
			{ ...link('V1', 'valve', 'A', 'B'), valve: 'PRV' as const, diameter: 0.3 },
			{ ...link('V2', 'valve', 'B', 'C'), valve: 'TCV' as const, diameter: 0.2 },
			{ ...link('P1', 'pipe', 'C', 'D'), closed: true },
			{ ...link('P2', 'pipe', 'D', 'E'), check_valve: true },
			link('P3', 'pipe', 'A', 'E')
		]
	);
	const d = waterDiagram(net, 'drawing');

	it('ranks sources, then zone inlets, then boundaries, then check valves', () => {
		const m = waterMarkers(d);
		expect(m.map((x) => [x.id, x.kind])).toEqual([
			['R', 'reservoir'],
			['V1', 'regulator'],
			['PU', 'pump'],
			['V2', 'valve'],
			['P1', 'closed-pipe'],
			['P2', 'check']
		]);
		// Open plain pipes and junctions are lines and dots, not markers.
		expect(m.some((x) => x.id === 'P3' || x.id === 'A')).toBe(false);
		expect(isRegulating({ valve: 'PRV' })).toBe(true);
		expect(isRegulating({ valve: 'TCV' })).toBe(false);
	});

	it('draws the valve, pilot, check and basin glyphs about their element', () => {
		const v1 = d.links.find((l) => l.id === 'V1')!;
		const [left, right] = bowTie(v1, 10);
		// The two triangles meet at the midpoint, one on each side.
		expect(left![1]).toEqual(v1.mid);
		expect(right![1]).toEqual(v1.mid);
		expect(Math.max(...left!.map((p) => p[0]))).toBeLessThanOrEqual(v1.mid[0]);
		expect(Math.min(...right!.map((p) => p[0]))).toBeGreaterThanOrEqual(v1.mid[0]);
		// The pilot stands off the line, to one side.
		const p = pilot(v1, 10);
		expect(p.stem[0]).toEqual(v1.mid);
		expect(Math.abs(p.head[0]![1] - v1.mid[1])).toBeGreaterThan(5);
		// The check valve's arrow points downstream of its bar's upstream edge.
		const p2 = d.links.find((l) => l.id === 'P2')!;
		const [arrow, bar] = checkMark(p2, 10);
		expect(Math.max(...arrow!.map((q) => q[0]))).toBeLessThan(Math.max(...bar!.map((q) => q[0])));
		// The basin is open at the top: its outline's ends are its top corners.
		const r = d.nodes.find((n) => n.id === 'R')!;
		const b = basin(r, 20);
		expect(b.outline[0]![1]).toBeLessThan(b.outline[1]![1]);
		expect(b.outline.at(-1)![1]).toBe(b.outline[0]![1]);
		expect(Math.min(...b.water.map((q) => q[1]))).toBeGreaterThan(b.outline[0]![1]);
	});
});
