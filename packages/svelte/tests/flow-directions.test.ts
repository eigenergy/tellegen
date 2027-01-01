import { expect, it } from 'vitest';
import type { NetworkBranch, NetworkBus, SolutionFlow } from '@tellegen/engine';
import {
	carryPhases,
	transferSegments,
	projectTransfers,
	transferPath
} from '../src/lib/flow-directions.js';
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
	expect(segments).toEqual([{ id: 11, a: [1, 0], b: [5, 0], label: '30 MW', rate: 1 }]);
	expect(transferPath(projectTransfers(segments, project, 0, 600, 300).arrows)).toMatch(
		/^M128 10L/
	);
	expect(projectTransfers(segments, ([x]) => ({ x, y: 5 }), 0, 600, 300).arrows).toHaveLength(0);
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

it('advances down the projected segment in either direction and keeps the label fixed', () => {
	for (const direction of [1, -1]) {
		const segments = transferSegments(network, [{ ...flow, mw: 30 * direction }], true, 11);
		const { arrows, label } = projectTransfers(segments, project, 0, 600, 300);
		const tip = (ms: number) => Number(transferPath(arrows, ms).match(/^M([\d.]+) /)![1]);
		expect(tip(600) - tip(0)).toBeCloseTo(30 * direction);
		for (const ms of [0, 500, 2000, 2300, 2400]) {
			expect(tip(ms)).toBeGreaterThan(40);
			expect(tip(ms)).toBeLessThan(200);
		}
		expect(tip(2400)).toBe(tip(0));
		expect(label?.x).toBe(120);
		expect(Math.abs(label!.y - 10)).toBeGreaterThan(20);
	}
});

it('keeps the label and inspector beyond a diagonal arrow throughout its sweep', () => {
	for (const y of [150, 185, 235, 310]) {
		const { arrows, label, focus } = projectTransfers(
			[{ a: [100, 100], b: [220, y], label: '50.2 MW' }],
			([x, y]) => ({ x, y }),
			160,
			400,
			400
		);
		for (let t = 0; t < 2400; t += 30) {
			const coords = transferPath(arrows, t)
				.match(/[\d.]+/g)!
				.map(Number);
			const xs = [coords[0], coords[2], coords[4]];
			const ys = [coords[1], coords[3], coords[5]];
			expect(
				xs.every((x) => x < label!.x - 28) ||
					xs.every((x) => x > label!.x + 28) ||
					ys.every((y) => y < label!.y - 9) ||
					ys.every((y) => y > label!.y + 9)
			).toBe(true);
			expect(Math.max(...xs)).toBeLessThan(focus!.x + focus!.gap - 8);
		}
		expect(label!.x + 28).toBeLessThan(focus!.x + focus!.gap - 8);
	}
});

it('keeps animated arrowheads out of bus markers and skips segments with no space', () => {
	for (const selected of [null, 11]) {
		const segments = transferSegments(network, [flow], true, selected, () => 14);
		const { arrows } = projectTransfers(segments, project, 0, 600, 300);
		for (const t of [0, 2399]) {
			const xs = transferPath(arrows, t)
				.match(/[\d.]+/g)!
				.map(Number)
				.filter((_, i) => i % 2 === 0);
			expect(Math.min(...xs)).toBeGreaterThan(40 + 14);
			expect(Math.max(...xs)).toBeLessThan(200 - 14);
		}
		const short = projectTransfers(segments, ([x]) => ({ x: x * 10, y: 10 }), 0, 600, 300);
		expect(short.arrows).toHaveLength(0);
	}
});

it('retains legible directions above 160 lines but caps the animated path', () => {
	const branches = Array.from({ length: 400 }, (_, id) => ({ ...branch, id }));
	const flows = branches.map(({ id }) => ({ ...flow, branch: id }));
	const segments = transferSegments({ ...network, branches }, flows, true, null);
	expect(projectTransfers(segments, project, 0, 600, 300).arrows).toHaveLength(160);
});

it('keeps an arrow in phase when a neighbouring line leaves the viewport', () => {
	const segments = [
		{ a: [6, 0], b: [9, 0] },
		{ a: [1, 0], b: [4, 0] }
	] satisfies Parameters<typeof projectTransfers>[0];
	const wide = projectTransfers(segments, project, 0, 500, 300);
	const narrow = projectTransfers(segments, project, 0, 200, 300);
	expect(narrow.arrows).toHaveLength(1);
	expect(transferPath(narrow.arrows, 800)).toBe(transferPath(wide.arrows.slice(1), 800));
});

it('moves arrows faster on lines that carry more power', () => {
	const light = { ...branch, id: 12 };
	const segments = transferSegments(
		{ ...network, branches: [branch, light] },
		[flow, { ...flow, branch: 12, mw: 7.5 }],
		true,
		null
	);
	expect(segments.map((s) => s.rate)).toEqual([1.6, 1]);
});

it('keeps every arrow where it is when a new solve changes its speed', () => {
	const light = {
		...branch,
		id: 12,
		path: [[5, 1] as [number, number], [1, 1] as [number, number]]
	};
	const geometry = { ...network, branches: [branch, light] };
	const solve = (first: number, second: number) =>
		transferSegments(
			geometry,
			[
				{ ...flow, mw: first },
				{ ...flow, branch: 12, mw: second }
			],
			true,
			null
		);
	const tips = (segments: ReturnType<typeof transferSegments>, ms: number) =>
		transferPath(
			projectTransfers(segments, ([x, y]) => ({ x: x * 40, y: 10 + y * 40 }), 0, 600, 300).arrows,
			ms
		)
			.split('M')
			.slice(1)
			.map((part) =>
				part
					.split('L')[0]
					.split(' ')
					.map((n) => Math.round(Number(n) * 1000) / 1000)
			);
	// Ten minutes in, the light line becomes the heavier one.
	const time = 601_000;
	const before = solve(30, 7.5);
	const after = carryPhases(solve(7.5, 30), before, time);
	expect(after.map((s) => s.rate)).not.toEqual(before.map((s) => s.rate));
	expect(tips(after, time)).toEqual(tips(before, time));
	// Still moving afterwards, at the new speeds.
	expect(tips(after, time + 200)).not.toEqual(tips(after, time));
});
