import { render } from 'svelte/server';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import DemandSlider from '../src/lib/components/DemandSlider.svelte';
import RatingSlider from '../src/lib/components/RatingSlider.svelte';

// The readout under each slider once an edit has solved: the solved change in cost, and the
// prediction beside it when the edit had one.
const state = vi.hoisted(() => ({
	app: {} as Record<string, unknown>,
	ctrl: {} as Record<string, unknown>
}));
vi.mock('../src/lib/context.svelte.js', () => ({
	getAppState: () => state.app,
	getController: () => state.ctrl
}));

beforeEach(() => {
	state.app = { selectedBus: 2, selectedBranch: null, demandRangeMode: 'local' };
	state.ctrl = {
		activeSolvable: { id: 'case' },
		activeFormulation: 'dcopf',
		selectedBusData: { id: 2, demand_mw: 10 },
		sliderDisabled: false,
		sliderMin: -5,
		sliderMax: 5,
		sliderValue: 2,
		sliderCurrent: () => 2,
		committedDelta: 2,
		ratingBounds: { min: -8, max: 8, disabled: false },
		ratingSliderValue: 2,
		ratingSliderCurrent: () => 2,
		committedRating: 2,
		predictedDeltaObj: null,
		previewing: false,
		isPerturbed: () => true,
		solvedChange: 5,
		gradientScore: null
	};
});

const text = (html: string) =>
	html
		.replace(/<[^>]*>/g, ' ')
		.replace(/\s+/g, ' ')
		.trim();

describe.each([
	['demand', DemandSlider],
	['rating', RatingSlider]
] as const)('the %s slider', (_, Slider) => {
	it('shows the solved change of an edit without a prediction', () => {
		const shown = text(render(Slider).body);
		expect(shown).toContain('Solved +5 $/h');
		expect(shown).not.toContain('Predicted');
	});

	it('sets the prediction beside the solved change', () => {
		state.ctrl.gradientScore = { pred: 4.5, exact: 5 };
		expect(text(render(Slider).body)).toContain('Predicted +4.5 $/h Solved +5 $/h');
	});

	it('shows no change in cost while the edit solves', () => {
		state.ctrl.solvedChange = null;
		expect(text(render(Slider).body)).not.toContain('Solved');
	});
});
