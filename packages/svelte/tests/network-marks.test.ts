import { describe, expect, it } from 'vitest';
import type { DemandResponse, NetworkBranch, NetworkBus, SolutionFlow } from '@tellegen/engine';
import {
	type ContingencyReading,
	contingencyMarks,
	drawnMark,
	flowSize,
	inked,
	markLayers,
	markWidth,
	markedLoading,
	overRating,
	pointFlows,
	prepareResponse,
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

/** A branch of a DC contingency: `pre` and `post` in MW from its from bus,
 * measured against `rating`. */
const dc = (branch: number, pre: number, post: number, rating: number): ContingencyReading => ({
	branch,
	flow: {
		branch,
		mw: post,
		pt: -post,
		loading: Math.abs(post) / rating,
		loading_info: { basis: 'mw', rating_source: 'stated', rating }
	},
	before: Math.abs(pre) / rating,
	beforeSize: Math.abs(pre)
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
	minimumStepMw: -120,
	maximumStepMw: 120,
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
			statedRating({
				loading_info: {
					basis: 'mw',
					rating_source: 'synthesized',
					rating: 100
				}
			})
		).toBeNull();
		expect(
			statedRating({
				loading_info: { basis: 'mva', rating_source: 'stated', rating: 100 }
			})
		).toBeNull();
		expect(statedRating({})).toBeNull();
	});
});

describe('readResponse', () => {
	it('withholds readings and marks at either bound and outside the trusted interval', () => {
		const bounded = { ...response, minimumStepMw: -4, maximumStepMw: 6 };
		for (const step of [-5, -4, 6, 7, Number.NaN, Infinity]) {
			expect(readResponse(bounded, solution, step)).toBeNull();
			expect(responseMarks('case', bounded, solution, step)).toBeNull();
		}
		expect(readResponse(bounded, solution, -3)?.supply[0].change).toBe(-2.25);
		expect(responseMarks('case', bounded, solution, 5)?.buses.get(1)).toBe(3.75);
		const unsupported = { ...response, maximumStepMw: undefined };
		expect(readResponse(unsupported, solution)).toBeNull();
		expect(responseMarks('case', unsupported, solution)).toBeNull();
		const incomplete = { ...solution, dispatch: solution.dispatch.slice(1) };
		expect(readResponse(response, incomplete)).toBeNull();
		expect(responseMarks('case', response, incomplete)).toBeNull();
	});

	it('distinguishes a small physical step from the derivative at zero', () => {
		expect(readResponse(response, solution, 1e-10)).toMatchObject({ perMw: false, step: 1e-10 });
		expect(responseMarks('case', response, solution, 1e-10)?.unit).toBe('MW');
	});

	it('reads per MW when nothing is dragged', () => {
		const reading = readResponse(response, solution);
		expect(reading).toMatchObject({ bus: 3, step: 1, perMw: true });
		// Generators at one bus are read together.
		expect(reading?.supply).toEqual([
			{ bus: 1, change: 0.75 },
			{ bus: 2, change: 0.25 }
		]);
	});

	it('reads a drag in megawatts, and keeps the largest suppliers', () => {
		const reading = readResponse(response, solution, 20, 1);
		expect(reading).toMatchObject({ step: 20, perMw: false });
		expect(reading?.supply).toEqual([{ bus: 1, change: 15 }]);
	});
});

describe('prepared demand response', () => {
	it('retains the total across small responses without sorting on every edit', () => {
		const dispatch = Array.from({ length: 200 }, (_, gen) => ({ gen, bus: gen + 1, mw: 1 }));
		const column = {
			bus: 201,
			flows: [],
			dispatch: dispatch.map(({ gen }) => ({ gen, value: 0.005 }))
		};
		const point = prepareResponse(column, { dispatch, flows: [] })!;
		const reading = point.reading(-10);
		expect(reading.supply).toHaveLength(4);
		expect(reading.remaining).toBe(196);
		expect(reading.remainingChange).toBeCloseTo(-9.8, 10);
		expect(point.marks('case', -10).buses.get(60)).toBeCloseTo(-0.05);
		expect(point.reading(0).remainingChange).toBeCloseTo(0.98, 10);
	});

	it('sums both signs beyond the first rows and refuses an unknown generator', () => {
		const dispatch = [1, 2, 3, 4, 5, 6].map((gen) => ({ gen, bus: gen, mw: 1 }));
		const slopes = [0.6, 0.3, 0.2, -0.15, 0.1, -0.05];
		const column = {
			bus: 1,
			flows: [],
			dispatch: slopes.map((value, i) => ({ gen: i + 1, value }))
		};
		expect(
			prepareResponse(column, { dispatch, flows: [] })!.reading(2).remainingChange
		).toBeCloseTo(0.1);
		expect(prepareResponse(column, { dispatch: dispatch.slice(1), flows: [] })).toBeNull();
	});
});

describe('responseMarks', () => {
	it('measures a flow that reverses by the change in its size', () => {
		// Line 2 at −30 with −0.4 per MW relieved by a fall of 100: −30 → +10.
		expect(responseMarks('case', response, solution, -100)!.branches.get(2)?.change).toBeCloseTo(
			-20,
			12
		);
	});

	it('marks every responding line and bus, and flags a line past its rating', () => {
		const marks = responseMarks('case', response, solution, 60)!;
		expect(marks).toMatchObject({
			caseId: 'case',
			basis: 'estimate',
			scale: 60,
			unit: 'MW'
		});
		// Line 2: −30 − 24 = −54, past its 50 MW rating.
		expect(marks.branches.get(2)).toMatchObject({ state: 'over' });
		expect(marks.branches.get(1)?.state).toBeUndefined();
		expect(marks.buses.get(1)).toBeCloseTo(45, 12);
		expect(marks.buses.get(2)).toBeCloseTo(15, 12);
	});

	it('states the marks per megawatt when nothing is dragged', () => {
		const marks = responseMarks('case', response, solution)!;
		expect(marks).toMatchObject({ scale: 1, unit: 'MW per MW' });
		expect(marks.branches.get(1)?.change).toBeCloseTo(0.6, 12);
	});

	it('scales to the largest change when a step moves flows by more than itself', () => {
		const congested: DemandResponse = {
			...response,
			flows: [{ branch: 1, value: -8 }]
		};
		// Line 1: 40 → 0 for a 5 MW step.
		expect(responseMarks('case', congested, solution, 5)!.scale).toBe(40);
	});
});

describe('contingencyMarks', () => {
	// A triangle with branch 1 out. Branch 2 reverses from 10 MW towards its
	// from bus to 30 MW away from it, on 250 MW. Branch 3 ends at 90 MW on 60.
	const marks = contingencyMarks('case', {
		label: 'Contingency 1',
		out: [1],
		readings: [dc(1, 40, 0, 250), dc(2, -10, 30, 250), dc(3, 50, 90, 60)]
	});

	it('is an operating point of its own, named for the contingency', () => {
		expect(marks).toMatchObject({
			basis: 'solved',
			unit: 'MW',
			point: 'Contingency 1',
			scale: 40
		});
		expect(marks.buses.size).toBe(0);
	});

	it('keeps each branch’s post-contingency flow, rating and base-case loading', () => {
		const two = marks.branches.get(2)!;
		expect(two.change).toBe(20);
		expect(two.state).toBeUndefined();
		expect(two.reading).toMatchObject({ before: 0.04, beforeSize: 10 });
		expect(two.reading!.flow).toMatchObject({ mw: 30, pt: -30, loading: 0.12 });
		expect(marks.branches.get(3)).toMatchObject({ change: 40, state: 'over' });
	});

	it('leaves a branch it takes out with no reading, whatever the study lists for it', () => {
		expect(marks.branches.get(1)).toEqual({ change: 0, state: 'out' });
	});

	it('supplies the point’s flows, and none for the branch out of service', () => {
		const flows = pointFlows(marks)!;
		expect([...flows.keys()].sort()).toEqual([2, 3]);
		expect(flows.get(2)).toMatchObject({ mw: 30, pt: -30 });
		// Marks for a change to the live solution are no operating point.
		expect(pointFlows(responseMarks('case', response, solution, 5))).toBeNull();
		expect(pointFlows(null)).toBeNull();
	});

	it('reads over from the rating, never from a reporting threshold', () => {
		// 100 MW on 110 is listed by a 50% threshold and is under its rating.
		const under = contingencyMarks('case', {
			label: 'Contingency 1',
			out: [],
			readings: [dc(3, 66.667, 100, 110)]
		});
		expect(under.branches.get(3)?.state).toBeUndefined();
		// 100 MW on 90 is over its rating though a 150% threshold omits it.
		const over = contingencyMarks('case', {
			label: 'Contingency 1',
			out: [],
			readings: [dc(3, 66.667, 100, 90)]
		});
		expect(over.branches.get(3)?.state).toBe('over');
	});

	it('measures an AC branch at its more loaded end, in either orientation', () => {
		// The to end is the larger: 65.89 MVA in the base case and 71.94 after.
		const ends = { mw: 58.2, qf: -8.9, pt: -55.4, qt: 45.9 };
		const reading = (flip: boolean): ContingencyReading => ({
			branch: 3,
			flow: {
				branch: 3,
				...(flip ? { mw: ends.pt, qf: ends.qt, pt: ends.mw, qt: ends.qf } : ends),
				loading: 0.5995,
				loading_info: {
					basis: 'mva',
					rating_source: 'stated',
					rating: 120,
					limiting_end: flip ? 'from' : 'to'
				}
			},
			before: 0.5491,
			beforeSize: 65.89
		});
		const size = Math.hypot(55.4, 45.9);
		expect(flowSize(reading(false).flow)).toBeCloseTo(size, 12);
		expect(flowSize(reading(true).flow)).toBeCloseTo(size, 12);
		for (const flip of [false, true]) {
			const mark = contingencyMarks('case', {
				label: 'Contingency 1',
				out: [],
				readings: [reading(flip)],
				unit: 'MVA'
			}).branches.get(3)!;
			expect(mark.change).toBeCloseTo(size - 65.89, 12);
			expect(mark.state).toBeUndefined();
		}
	});

	it('separates the displayed base rating from the common scale for changes', () => {
		const sample = { ...dc(3, 66, 72, 140), before: 66 / 120 };
		const marks = contingencyMarks('case', {
			label: 'C1',
			out: [],
			readings: [sample],
			ratingSet: 'B',
			baseRatingSet: 'A'
		});
		const mark = marks.branches.get(3)!;
		expect(mark.reading?.before).toBeCloseTo(0.55);
		expect(markedLoading(mark, 0.75, 90).before).toBeCloseTo(66 / 140);
		expect(mark.change).toBeCloseTo(6);
	});

	it('uses the monitored physical end on a three-winding leg and rejects invalid data', () => {
		const flow = {
			mw: 3,
			qf: 4,
			pt: -3,
			qt: -6,
			loading_info: { basis: 'mva' as const, limiting_end: 'from' as const }
		};
		expect(flowSize(flow)).toBe(5);
		const reading = dc(3, 20, 30, 40);
		const bad = [
			{ ...reading, beforeSize: -1 },
			{ ...reading, flow: { ...reading.flow, loading: Infinity } },
			{ ...reading, flow: { ...reading.flow, qt: NaN } }
		];
		for (const item of bad) {
			const marks = contingencyMarks('case', { label: 'C1', out: [], readings: [item] });
			expect(pointFlows(marks)?.size).toBe(0);
		}
	});

	it('draws a branch without a rating with a flow and no loading', () => {
		const unrated: ContingencyReading = {
			branch: 4,
			flow: { branch: 4, mw: 20, pt: -20, loading: 0 },
			before: null,
			beforeSize: 5
		};
		const mark = contingencyMarks('case', {
			label: 'Contingency 1',
			out: [],
			readings: [unrated]
		}).branches.get(4)!;
		expect(mark).toMatchObject({ change: 15, state: undefined });
		expect(markedLoading(mark, 0.9, 400)).toEqual({
			before: 0,
			after: 0,
			rating: 0
		});
	});
});

describe('overRating', () => {
	it('is true past the rating and for any flow on a stated rating of zero', () => {
		expect(overRating(rated(1, 101, 100))).toBe(true);
		expect(overRating(rated(1, 100, 100))).toBe(false);
		const zero = (mw: number): SolutionFlow => ({
			branch: 1,
			mw,
			loading: 0,
			loading_info: { basis: 'mw', rating_source: 'stated', rating: 0 }
		});
		expect(overRating(zero(5))).toBe(true);
		expect(overRating(zero(0))).toBe(false);
		expect(overRating({ branch: 1, mw: 500, loading: 0 })).toBe(false);
	});
});

describe('markWidth', () => {
	it('never draws a real change thinner than two pixels, nor wider than nine', () => {
		expect(markWidth(0)).toBe(2);
		expect(markWidth(0.25)).toBe(5.5);
		expect(markWidth(-4)).toBe(9);
	});
});

describe('markedLoading', () => {
	it('moves the live loading by an estimate’s change as a share of the live rating', () => {
		expect(markedLoading({ change: 30 }, 0.5, 100)).toEqual({
			before: 0.5,
			after: 0.8,
			rating: 100
		});
		expect(markedLoading({ change: -80 }, 0.5, 100).after).toBe(0);
		expect(markedLoading({ change: 60 }, 0.5, 100).after).toBeCloseTo(1.1, 12);
	});
	it('leaves a line without a rating at its solved loading', () => {
		expect(markedLoading({ change: 30 }, 0.2, 0)).toEqual({
			before: 0.2,
			after: 0.2,
			rating: 0
		});
	});
	it('takes all three from a reading, and nothing from the live solution', () => {
		// The study's base case has 66.667 MW on the branch where the live OPF
		// has 38.889. Adding the study's change to the live loading would read
		// 65.66% for a branch the study solved at 90.91%.
		const mark = contingencyMarks('case', {
			label: 'Contingency 1',
			out: [],
			readings: [dc(3, 66.667, 100, 110)]
		}).branches.get(3)!;
		const at = markedLoading(mark, 38.889 / 110, 250);
		expect(at.rating).toBe(110);
		expect(at.before).toBeCloseTo(0.60606, 5);
		expect(at.after).toBeCloseTo(0.90909, 5);
	});
});

describe('drawnMark', () => {
	const marks = contingencyMarks('case', {
		label: 'Contingency 1',
		out: [1],
		readings: [dc(2, 10, 60, 100), dc(3, 10, 10.5, 100), dc(4, 90, 120, 100)]
	});
	it('draws a state at any size and every branch with a reading of its own', () => {
		expect(drawnMark(marks, 1)?.state).toBe('out');
		expect(drawnMark(marks, 4)?.state).toBe('over');
		expect(drawnMark(marks, 2)?.change).toBe(50);
		expect(drawnMark(marks, 3)?.reading).toBeDefined();
		expect(drawnMark(marks, 9)).toBeUndefined();
	});
	it('inks a change only above a fiftieth of the scale, and an overload always', () => {
		expect(inked(marks.branches.get(2)!, marks.scale)).toBe(true);
		expect(inked(marks.branches.get(3)!, marks.scale)).toBe(false);
		expect(inked({ change: 0, state: 'over' }, marks.scale)).toBe(true);
	});
	it('draws an estimate’s change only when it is inked', () => {
		const estimate = responseMarks('case', response, solution, 100)!;
		expect(drawnMark(estimate, 1)?.change).toBeCloseTo(60, 12);
		const faint: DemandResponse = {
			...response,
			flows: [{ branch: 1, value: 0.001 }]
		};
		expect(drawnMark(responseMarks('case', faint, solution, 100)!, 1)).toBeUndefined();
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
	// Line 1 is out, line 2 gains 50 MW on a 100 MW rating and line 3 barely
	// moves.
	const marks = contingencyMarks('case', {
		label: 'Contingency 1',
		out: [1],
		readings: [dc(2, 30, 80, 100), dc(3, 10, 10.2, 100)]
	});
	const layers = (
		scale = 1,
		rating?: (b: NetworkBranch) => number,
		selected: number | null = null
	) => {
		const { under, over } = markLayers(ctors, marks, geometry, 'light', {
			rating,
			scale,
			selected,
			selectedColor: [1, 2, 3, 255]
		});
		const all = [...under, ...over] as unknown as Stub[];
		return Object.fromEntries(all.map((l) => [l.id, l.props]));
	};

	it('draws only the lines out of service and the buses that change', () => {
		const { under, over } = markLayers(ctors, marks, geometry, 'light');
		expect(under.map((l) => l.id)).toEqual(['marks-out-case', 'marks-out-core-case']);
		expect(over.map((l) => l.id)).toEqual(['marks-buses-case']);
		const out = geometry.branches[0];
		expect(layers()['marks-out-case'].data).toEqual([out]);
		expect(layers()['marks-out-core-case'].data).toEqual([out]);
	});

	it('keeps an empty channel legible when channels draw small', () => {
		const small = layers(0.3);
		const out = geometry.branches[0];
		// Layer widths are multiplied by the scale.
		const core = small['marks-out-core-case'].getWidth(out) * 0.3;
		const rim = small['marks-out-case'].getWidth(out) * 0.3;
		expect(core).toBeGreaterThanOrEqual(4);
		expect(rim - core).toBeCloseTo(3.5);
	});

	it('outlines a selected branch out of service in the selection colour, and keeps it empty', () => {
		const out = geometry.branches[0];
		const rim = (selected: number | null) => layers(1, undefined, selected)['marks-out-case'];
		expect(rim(1).getColor(out)).toEqual([1, 2, 3, 255]);
		expect(rim(2).getColor(out)).not.toEqual([1, 2, 3, 255]);
		expect(layers(1, undefined, 1)['marks-out-core-case'].data).toEqual([out]);
	});

	it('follows an edited rating', () => {
		const out = geometry.branches[0];
		expect(layers()['marks-out-core-case'].getWidth(out)).toBeCloseTo(5.5);
		expect(layers(1, () => 400)['marks-out-core-case'].getWidth(out)).toBeCloseTo(11);
	});
});
