import { expect, it } from 'vitest';
import type { NodeBreakerDrawing } from '@tellegen/engine';
import { busCouplers } from '../src/lib/diagram/bus-couplers.js';

function station(): NodeBreakerDrawing {
	return {
		stations: [{ id: 's', name: 'North' }],
		nodes: ['a', 'b', 'x', 'y', 'z'].map((id) => ({
			id,
			name: id,
			station: 's',
			voltage_level: 'hv',
			nominal_kv: 110,
			bus: 1,
			container: null
		})),
		busbars: [
			{ id: 'a1', node: 'a', name: 'A' },
			{ id: 'b1', node: 'b', name: 'B' }
		],
		switches: [
			{ id: 'q', name: 'Q17', kind: 'breaker', from: 'b', to: 'a', open: false },
			{ id: 'f', name: 'Coupler', kind: 'breaker', from: 'a', to: 'z', open: false }
		],
		connections: [],
		terminals: []
	};
}

it('uses physical busbar nodes independently of names, switch state and calculated buses', () => {
	const d = station();
	expect([...busCouplers(d)]).toEqual(['q']);
	d.switches[0].open = true;
	d.nodes[1].bus = 2;
	expect([...busCouplers(d)]).toEqual(['q']);
	d.switches[0].kind = 'switch';
	expect(busCouplers(d).size).toBe(0);
});

it('requires distinct busbar nodes in the same station and voltage level', () => {
	const d = station();
	d.nodes[0].station = 'other';
	expect(busCouplers(d).size).toBe(0);
	d.nodes[0].station = 's';
	d.nodes[0].voltage_level = 'other';
	expect(busCouplers(d).size).toBe(0);
	d.switches[0].from = 'a';
	expect(busCouplers(d).size).toBe(0);
});

it('follows series disconnectors and internal links but stops at a tap or equipment terminal', () => {
	const d = station();
	d.switches[0].from = 'x';
	d.switches[0].to = 'y';
	d.switches.push({ id: 'd', name: 'D', kind: 'disconnector', from: 'a', to: 'x', open: true });
	d.connections.push({ from: 'y', to: 'b' });
	expect([...busCouplers(d)]).toEqual(['q']);
	d.connections.push({ from: 'y', to: 'z' });
	expect(busCouplers(d).size).toBe(0);
	d.connections.pop();
	d.terminals.push({
		id: 't',
		equipment: 'l',
		kind: 'load',
		node: 'x',
		name: 'Load',
		number: 1,
		connected: true
	});
	expect(busCouplers(d).size).toBe(0);
});
