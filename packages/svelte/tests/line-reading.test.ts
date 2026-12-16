import { expect, it } from 'vitest';
import type { SolutionFlow } from '@tellegen/engine';
import { lineReading } from '../src/lib/diagram/line-reading.js';

const branch = { from: 1, to: 2, status: 1 };
const dc: SolutionFlow = {
	branch: 20,
	mw: -90,
	loading: 0.9,
	loading_info: { basis: 'mw', rating_source: 'stated', rating: 100 }
};

it('measures remaining capacity against the solved rating and follows negative DC power', () => {
	expect(lineReading(branch, dc, true)).toMatchObject({
		state: 'warning',
		direction: '2 to 1',
		power: { text: '90 MW' },
		rating: { text: '100 MW' },
		margin: { text: '10 MW' }
	});
});

it('distinguishes active power from AC loading and reports a negative margin', () => {
	const ac: SolutionFlow = {
		branch: 20,
		mw: 30,
		pt: -27,
		loading: 1.1,
		loading_info: { basis: 'mva', rating_source: 'stated', rating: 50, limiting_end: 'from' }
	};
	expect(lineReading(branch, ac, false)).toMatchObject({
		state: 'violation',
		direction: '1 to 2',
		power: { text: '30 MW' },
		limitingBus: 1,
		rating: { text: '50 MVA' },
		margin: { text: '-5 MVA' }
	});
	expect(lineReading(branch, { ...ac, pt: 4 }, false).direction).toBe('Into line');
});

it('never infers zero loading, a direction or an unlimited rating from missing data', () => {
	expect(lineReading(branch, undefined, false)).toMatchObject({
		state: 'missing',
		direction: '—',
		power: { text: '—' },
		load: undefined,
		margin: { text: '—' }
	});
	expect(lineReading({ ...branch, status: 0 }, dc, true)).toMatchObject({
		state: 'inactive',
		load: undefined,
		direction: '—'
	});
	expect(lineReading(branch, { ...dc, loading_info: undefined }, false)).toMatchObject({
		state: 'unknown',
		load: undefined,
		direction: '—'
	});
	expect(
		lineReading(
			branch,
			{ ...dc, loading_info: { basis: 'mw', rating_source: 'synthesized', rating: 200 } },
			true
		)
	).toMatchObject({ state: 'unrated', load: undefined });
});
