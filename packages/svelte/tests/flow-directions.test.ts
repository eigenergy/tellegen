import { expect, it } from 'vitest';
import type { NetworkBranch, NetworkBus, SolutionFlow } from '@tellegen/engine';
import { transferSegments, projectTransfers } from '../src/lib/flow-directions.js';
const bus = (id: number, lon: number): NetworkBus => ({ id, lon, lat: 0, demand_mw: 0, gen_mw: 0 });
const branch: NetworkBranch = {
	id: 11,
	from: 1,
	to: 2,
	status: 1,
	path: [
		[5, 0],
		[1, 0],
		[0, 0]
	],
	rate_mw: 120
};
const network = { buses: [bus(1, 0), bus(2, 5)], branches: [branch] };
const flow: SolutionFlow = { branch: 11, mw: 30, loading: 0.25 };
const project = ([x]: number[]) => ({ x: x * 40, y: 10 });

it('uses electrical direction even on a reversed path and places the label on a real segment', () => {
	const segments = transferSegments(network, [flow], true, 11);
	expect(segments).toEqual([{ a: [1, 0], b: [5, 0], label: '30 MW' }]);
	expect(projectTransfers(segments, project, 0, 600, 300).path).toMatch(/^M128 10L/);
	expect(projectTransfers(segments, ([x]) => ({ x, y: 5 }), 0, 600, 300).path).toBe('');
	expect(transferSegments(network, [{ ...flow, mw: -50 }], true, null)[0].a[0]).toBe(5);
});

it('does not imply an AC transfer without consistent end signs, on a loop or out of service', () => {
	for (const pt of [undefined, 10, 0])
		expect(transferSegments(network, [{ ...flow, pt }], false, null)).toEqual([]);
	const ac = [{ ...flow, pt: -25 }];
	expect(transferSegments(network, ac, false, null)).toHaveLength(1);
	for (const change of [{ status: 0 }, { to: 1 }])
		expect(
			transferSegments({ ...network, branches: [{ ...branch, ...change }] }, ac, false, null)
		).toEqual([]);
});

it('keeps only a selected line on large grids', () => {
	const large = {
		...network,
		branches: [branch, ...Array.from({ length: 10000 }, (_, i) => ({ ...branch, id: i + 100 }))]
	};
	expect(transferSegments(large, [flow], true, null)).toEqual([]);
	expect(transferSegments(large, [flow], true, 11)).toHaveLength(1);
});
