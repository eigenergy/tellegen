import { describe, expect, it } from 'vitest';
import type { WaterCase as WaterNetwork, WaterLink, WaterNode } from '@tellegen/engine';
import { isBoundary, pressureZones, traceToSupply, zoneName } from '../src/lib/water-zones.js';

const node = (id: string, kind: WaterNode['kind'] = 'junction'): WaterNode => ({
	id,
	kind,
	x: null,
	y: null,
	elevation: 0,
	demand: 0,
	fixed_head: kind === 'junction' ? null : 50
});
const link = (
	id: string,
	from: string,
	to: string,
	extra: Partial<WaterLink> = {}
): WaterLink => ({
	id,
	kind: 'pipe',
	from,
	to,
	vertices: [],
	closed: false,
	check_valve: false,
	length: 100,
	diameter: 0.2,
	roughness: 100,
	minor_loss: 0,
	curve: null,
	power: null,
	speed: null,
	valve: null,
	setting: null,
	...extra
});
const network = (nodes: WaterNode[], links: WaterLink[]): WaterNetwork => ({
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

// A reservoir feeds a loop (A, B, C); a PRV feeds a lower zone (D, E); a
// pump lifts into a third (F); a closed pipe joins B to E.
const net = network(
	[
		node('R', 'reservoir'),
		node('A'),
		node('B'),
		node('C'),
		node('D'),
		node('E'),
		node('F')
	],
	[
		link('P1', 'R', 'A'),
		link('P2', 'A', 'B'),
		link('P3', 'B', 'C'),
		link('P4', 'C', 'A'),
		link('V1', 'C', 'D', { kind: 'valve', valve: 'PRV' }),
		link('P5', 'D', 'E'),
		link('X', 'B', 'E', { closed: true }),
		link('PU', 'E', 'F', { kind: 'pump' })
	]
);

describe('pressure zones', () => {
	const z = pressureZones(net);

	it('splits at regulating valves, pumps and closed links', () => {
		expect(z.zones.map((x) => [...x.nodes].sort())).toEqual([
			['A', 'B', 'C', 'R'],
			['D', 'E'],
			['F']
		]);
		expect(isBoundary(net.links.find((l) => l.id === 'X')!)).toBe(true);
		expect(isBoundary(link('T', 'A', 'B', { kind: 'valve', valve: 'TCV' }))).toBe(false);
		// Boundary links are in no zone.
		for (const id of ['V1', 'X', 'PU']) expect(z.linkZone.has(id)).toBe(false);
	});

	it('names each zone by its sources, else by its inlets', () => {
		expect(z.zones.map(zoneName)).toEqual(['Zone 1 · R', 'Zone 2 · V1', 'Zone 3 · PU']);
		expect(z.zones[1]!.inlets).toEqual(['V1']);
		const lone = pressureZones(network([node('A'), node('B')], [link('P', 'A', 'B')]));
		expect(zoneName(lone.zones[0]!)).toBe('Zone 1 · unsupplied');
	});
});

describe('trace to supply', () => {
	const z = pressureZones(net);

	it('without flows, follows the shortest paths in the zone to its supply', () => {
		const t = traceToSupply(net, z, 'B');
		expect(t.supplies).toEqual(['R']);
		expect([...t.links].sort()).toEqual(['P1', 'P2']);
		// Below the PRV, the trace stops at the PRV.
		const e = traceToSupply(net, z, 'E');
		expect(e.supplies).toEqual(['V1']);
		expect([...e.links].sort()).toEqual(['P5', 'V1']);
	});

	it('with flows, follows every link that carries water towards the junction', () => {
		// R feeds A; A feeds B directly and through C (P4 runs C → A reversed).
		const q: Record<string, number> = { P1: 1, P2: 0.6, P3: -0.4, P4: -0.4, V1: 0, P5: 0 };
		const t = traceToSupply(net, z, 'B', (id) => q[id] ?? null);
		expect([...t.links].sort()).toEqual(['P1', 'P2', 'P3', 'P4']);
		expect(t.supplies).toEqual(['R']);
		// A link carrying no water is not followed.
		const none = traceToSupply(net, z, 'E', (id) => q[id] ?? null);
		expect(none.links.size).toBe(0);
	});
});
