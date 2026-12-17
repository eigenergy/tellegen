import { describe, expect, it } from 'vitest';
import type { DemandResponse, NetworkBranch, NetworkBus, SolutionFlow } from '@tellegen/engine';
import {
	drawnMark,
	loadingAfter,
	markLayers,
	markWidth,
	outageMarks,
	readResponse,
	responseMarks,
	statedRating
} from '../src/lib/network-marks.js';

const rated = (branch: number, mw: number, rating: number): SolutionFlow => ({
	branch,
	mw,
	loading: Math.abs(mw) / rating,
	loading_info: { basis: 'mw', rating_source: 'stated', rating }
});

// Bus 3 takes the step. Line 1 carries 0.6 of it forward, line 2 carries 0.4
// against its solved direction, and line 3 has no stated rating.
const solution = {
	flows: [
		rated(1, 40, 100),
		rated(2, -30, 50),
		{ branch: 3, mw: 10, loading: 0, loading_info: undefined } as SolutionFlow
	],
	dispatch: [
		{ gen: 1, bus: 1, mw: 80 },
		{ gen: 2, bus: 2, mw: 20 },
		{ gen: 3, bus: 2, mw: 5 }
	]
};
const response: DemandResponse = {
	bus: 3,
	flows: [
		{ branch: 1, value: 0.6 },
		{ branch: 2, value: -0.4 },
		{ branch: 3, value: 1 }
	],
	dispatch: [
		{ gen: 1, value: 0.75 },
		{ gen: 2, value: 0.25 },
		{ gen: 3, value: 0 }
	]
};

describe('statedRating', () => {
	it('accepts only a stated rating in MW', () => {
		expect(statedRating(rated(1, 0, 100))).toBe(100);
		expect(
			statedRating({ loading_info: { basis: 'mw', rating_source: 'synthesized', rating: 100 } })
		).toBeNull();
		expect(
			statedRating({ loading_info: { basis: 'mva', rating_source: 'stated', rating: 100 } })
		).toBeNull();
		expect(statedRating({})).toBeNull();
	});
});

describe('readResponse', () => {
	it('reads per MW when nothing is dragged', () => {
		const reading = readResponse(response, solution);
		expect(reading).toMatchObject({ bus: 3, step: 1, perMw: true });
		// Generators at one bus are read together.
		expect(reading.supply).toEqual([
			{ bus: 1, change: 0.75 },
			{ bus: 2, change: 0.25 }
		]);
	});

	it('reads a drag in megawatts, and keeps the largest suppliers', () => {
		const reading = readResponse(response, solution, 20, 1);
		expect(reading).toMatchObject({ step: 20, perMw: false });
		expect(reading.supply).toEqual([{ bus: 1, change: 15 }]);
	});
});

describe('responseMarks', () => {
	it('measures a flow that reverses by the change in its size', () => {
		// Line 2 at −30 with −0.4 per MW relieved by a fall of 100: −30 → +10.
		expect(responseMarks('case', response, solution, -100).branches.get(2)?.change).toBeCloseTo(
			-20,
			12
		);
	});

	it('marks every responding line and bus, and flags a line past its rating', () => {
		const marks = responseMarks('case', response, solution, 60);
		expect(marks).toMatchObject({ caseId: 'case', basis: 'estimate', scale: 60, unit: 'MW' });
		// Line 2: −30 − 24 = −54, past its 50 MW rating.
		expect(marks.branches.get(2)).toMatchObject({ state: 'over' });
		expect(marks.branches.get(1)?.state).toBeUndefined();
		expect(marks.buses.get(1)).toBeCloseTo(45, 12);
		expect(marks.buses.get(2)).toBeCloseTo(15, 12);
	});

	it('states the marks per megawatt when nothing is dragged', () => {
		const marks = responseMarks('case', response, solution);
		expect(marks).toMatchObject({ scale: 1, unit: 'MW per MW' });
		expect(marks.branches.get(1)?.change).toBeCloseTo(0.6, 12);
	});

	it('scales to the largest change when a step moves flows by more than itself', () => {
		const congested: DemandResponse = { ...response, flows: [{ branch: 1, value: -8 }] };
		// Line 1: 40 → 0 for a 5 MW step.
		expect(responseMarks('case', congested, solution, 5).scale).toBe(40);
	});
});

describe('outageMarks', () => {
	it('marks the outage out, the overload over, and scales to the largest change', () => {
		const marks = outageMarks('case', {
			out: [1],
			over: [2],
			flows: [
				{ branch: 1, before: 40, after: 0 },
				{ branch: 2, before: -30, after: -55 },
				{ branch: 3, before: 10, after: -4 }
			]
		});
		expect(marks).toMatchObject({ basis: 'solved', scale: 25, unit: 'MW' });
		expect(marks.branches.get(1)).toEqual({ change: 0, state: 'out' });
		expect(marks.branches.get(2)).toEqual({ change: 25, state: 'over' });
		expect(marks.branches.get(3)).toEqual({ change: -6, state: undefined });
		expect(marks.buses.size).toBe(0);
	});
});

describe('markWidth', () => {
	it('never draws a real change thinner than two pixels, nor wider than nine', () => {
		expect(markWidth(0)).toBe(2);
		expect(markWidth(0.25)).toBe(5.5);
		expect(markWidth(-4)).toBe(9);
	});
});

describe('loadingAfter', () => {
	it('adds the change as a share of the rating, and never falls below empty', () => {
		expect(loadingAfter({ change: 30 }, 0.5, 100)).toBeCloseTo(0.8, 12);
		expect(loadingAfter({ change: -80 }, 0.5, 100)).toBe(0);
		expect(loadingAfter({ change: 60 }, 0.5, 100)).toBeCloseTo(1.1, 12);
	});
	it('leaves a line without a rating at its solved loading', () => {
		expect(loadingAfter({ change: 30 }, 0.2, 0)).toBe(0.2);
	});
});

describe('drawnMark', () => {
	const marks = outageMarks('case', {
		out: [1],
		over: [4],
		flows: [
			{ branch: 2, before: 10, after: 60 },
			{ branch: 3, before: 10, after: 10.5 }
		]
	});
	it('draws a state at any size and a change only above a fiftieth of the scale', () => {
		expect(drawnMark(marks, 1)?.state).toBe('out');
		expect(drawnMark(marks, 4)?.state).toBe('over');
		expect(drawnMark(marks, 2)?.change).toBe(50);
		expect(drawnMark(marks, 3)).toBeUndefined();
		expect(drawnMark(marks, 9)).toBeUndefined();
	});
});

describe('markLayers', () => {
	// Stand-ins for the deck.gl layers: each keeps the props it was given.
	class Stub {
		id: string;
		constructor(public props: Record<string, any>) {
			this.id = props.id;
		}
	}
	const ctors = { PathLayer: Stub, ScatterplotLayer: Stub } as never;
	const branch = (id: number, rate_mw: number) =>
		({
			id,
			from: id,
			to: id + 1,
			status: 1,
			rate_mw,
			path: [
				[0, 0],
				[1, 0]
			]
		}) as NetworkBranch;
	const bus = (id: number) => ({ id, lon: id, lat: 0 }) as NetworkBus;
	const geometry = {
		branches: [branch(1, 100), branch(2, 100), branch(3, 100), branch(4, 0)],
		buses: [bus(1), bus(2)]
	};
	// Line 1 is out, line 2 gains 50 MW on a 100 MW rating, line 3 barely
	// moves and line 4 has no rating.
	const marks = outageMarks('case', {
		out: [1],
		flows: [
			{ branch: 2, before: 30, after: 80 },
			{ branch: 3, before: 10, after: 10.2 },
			{ branch: 4, before: 0, after: 50 }
		]
	});
	const loading = (id: number) => (id === 2 ? 0.3 : 0.1);
	const layers = (scale = 1, rating?: (b: NetworkBranch) => number) => {
		const { under, over } = markLayers(ctors, marks, geometry, 'light', { loading, rating, scale });
		const all = [...under, ...over] as unknown as Stub[];
		return Object.fromEntries(all.map((l) => [l.id, l.props]));
	};

	it('keeps every branch as data and gives an unmarked or outaged line no ink', () => {
		const { 'marks-case': tint, 'marks-edge-case': edge } = layers();
		expect(tint.data).toBe(geometry.branches);
		expect(edge.data).toBe(geometry.branches);
		for (const b of [geometry.branches[0], geometry.branches[2]]) {
			expect(tint.getWidth(b)).toBe(0);
			expect(tint.getColor(b)[3]).toBe(0);
			expect(edge.getWidth(b)).toBe(0);
		}
	});

	it('tints the channel and draws the edge at the greater of the two loadings', () => {
		const { 'marks-case': tint, 'marks-edge-case': edge } = layers();
		const line = geometry.branches[1];
		expect(tint.getWidth(line)).toBeCloseTo(5.5);
		expect(tint.getColor(line)[3]).toBeGreaterThan(0);
		// 0.3 before, 0.8 after: the edge is 0.8 of the 5.5 px channel.
		expect(edge.getWidth(line)).toBeCloseTo(4.4);
	});

	it('follows an edited rating', () => {
		const { 'marks-case': tint, 'marks-edge-case': edge } = layers(1, () => 400);
		const line = geometry.branches[1];
		expect(tint.getWidth(line)).toBeCloseTo(11);
		// 50 MW is an eighth of 400: 0.3 → 0.425 of an 11 px channel.
		expect(edge.getWidth(line)).toBeCloseTo(0.425 * 11);
	});

	it('keeps an unrated line and an empty channel legible when channels draw small', () => {
		const small = layers(0.3);
		const unrated = geometry.branches[3];
		// Layer widths are multiplied by the scale: these come out the same on screen.
		expect(small['marks-case'].getWidth(unrated) * 0.3).toBeCloseTo(
			layers()['marks-case'].getWidth(unrated)
		);
		expect(small['marks-edge-case'].getWidth(unrated)).toBe(0);
		const out = geometry.branches[0];
		expect(small['marks-out-core-case'].data).toEqual([out]);
		const core = small['marks-out-core-case'].getWidth(out) * 0.3;
		const rim = small['marks-out-case'].getWidth(out) * 0.3;
		expect(core).toBeGreaterThanOrEqual(4);
		expect(rim - core).toBeCloseTo(3.5);
	});

	it('draws the empty channel under the network and rings above it', () => {
		const { under, over } = markLayers(ctors, marks, geometry, 'light', { loading });
		expect(under.map((l) => l.id)).toEqual([
			'marks-case',
			'marks-edge-case',
			'marks-out-case',
			'marks-out-core-case'
		]);
		expect(over.map((l) => l.id)).toEqual(['marks-buses-case']);
	});
});
