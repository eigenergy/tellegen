import { describe, expect, it, vi } from 'vitest';
import type { BrowserStudy, DemandResponse, Solution } from '@tellegen/engine';
import { Controller } from '../src/lib/controller.svelte.js';
import { AppState, LocalCase } from '../src/lib/state.svelte.js';
import { caseRevision } from '../src/lib/controller/case-revision.js';

const column = {
	case: 'local-1',
	operand: 'Price',
	parameter: 'Demand',
	bus: 2,
	units: '($/MWh)/MW',
	values: [{ bus: 2, value: 0.01 }]
};
const response: DemandResponse = {
	bus: 2,
	minimumStepMw: -12,
	maximumStepMw: 3,
	dispatch: [{ gen: 1, value: 1 }],
	flows: [{ branch: 1, value: 1 }]
};

function host() {
	const app = new AppState();
	const ctrl = new Controller(app, { apiBase: null, loadDefaultCases: false });
	const c = new LocalCase({
		id: column.case,
		fileName: 'case.m',
		label: 'Two buses',
		studyInputJson: '{}'
	});
	c.network = {
		buses: [
			{ id: 1, demand_mw: 0 },
			{ id: 2, demand_mw: 10 }
		],
		branches: [{ id: 1, from: 1, to: 2, rate_mw: 13, status: 1 }]
	} as NonNullable<typeof c.network>;
	const solved = {
		formulation: 'dcopf',
		objective: 50,
		dispatch: [{ gen: 1, bus: 1, mw: 10 }],
		va: [],
		w: [],
		prices: [{ bus: 2, value: 5 }],
		flows: [{ branch: 1, mw: 10, loading: 10 / 13 }]
	} as Solution;
	c.solution = c.baseSolution = solved;
	app.localCases = [c];
	app.activeLocalId = c.id;
	const study = {
		free: vi.fn(),
		commit: vi.fn(),
		preview: vi.fn(),
		sensitivity: vi.fn(async () => column),
		currentSolution: vi.fn(async () => solved),
		demandResponse: vi.fn(async () => response),
		saveInstanceModule: vi.fn(async () => '{}'),
		currentView: vi.fn(async () => ({})),
		saveModule: vi.fn(async () => '{}'),
		saveSolutionModule: vi.fn()
	};
	ctrl.caseStudies.set(c, {
		study: study as unknown as BrowserStudy,
		formulation: 'dcopf',
		studyInputJson: '{}',
		baseSolution: solved
	});
	const select = () => ctrl.selectLocalBus(c.id, 2);
	return { app, ctrl, c, study, select };
}

const ratingColumn = {
	case: column.case,
	operand: 'Price',
	parameter: 'fmax',
	branch: 1,
	units: '($/MWh)/MVA',
	values: [{ bus: 2, value: -3 }]
};

function pendingRating() {
	const { app, ctrl, c, study } = host();
	app.selectedBranch = 1;
	c.sensitivity = ratingColumn;
	let release!: () => void;
	study.preview.mockImplementationOnce(async () => {
		await new Promise<void>((resolve) => (release = resolve));
		return { objectiveDelta: -6 };
	});
	study.commit.mockResolvedValue({
		solution: c.solution,
		iterations: [],
		sensitivity: ratingColumn
	});
	ctrl.setRatingPreview(1);
	const first = ctrl.commitRating(1);
	return { app, ctrl, c, study, first, release };
}

/** Holds every solve until `release`, as on a large case, so edits can land while one runs. */
function holdCommits(
	study: ReturnType<typeof host>['study'],
	solution: Solution,
	sensitivity: typeof column | typeof ratingColumn
) {
	const held: (() => void)[] = [];
	study.commit.mockImplementation(
		() =>
			new Promise((resolve) => held.push(() => resolve({ solution, iterations: [], sensitivity })))
	);
	return () => held.splice(0).forEach((resume) => resume());
}

it('shows a fixed scale for a rating edit and clears the field when the display changes', () => {
	const { ctrl, app, c, study } = host();
	study.preview.mockResolvedValue({ objectiveDelta: -5 });
	app.selectedBranch = 1;
	c.sensitivity = {
		...ratingColumn,
		values: [
			{ bus: 1, value: 0.05 },
			{ bus: 2, value: -0.1 }
		]
	};
	const base = ctrl.displayStats;
	const scale = ctrl.previewScale;
	expect(scale).toBeGreaterThan(0);
	expect(ctrl.priceField?.unit).toBe('$/MWh per MW');
	for (const step of [-3, 2, 3]) {
		ctrl.setRatingPreview(step);
		expect(ctrl.displayStats).toBe(base);
		expect(ctrl.priceField?.scale).toBe(scale);
		expect(ctrl.priceField?.preview).toBe(true);
		expect(ctrl.priceField?.valueAt(2)).toBeCloseTo(-0.1 * step);
	}
	app.displayMode = 'demand';
	expect(ctrl.priceField).toBeNull();
	ctrl.dispose();
});

it('labels clipped tails on the correct side of a signed price scale', () => {
	const { ctrl, c, app, study } = host();
	app.selectedBranch = 1;
	study.preview.mockResolvedValue({ objectiveDelta: -5 });
	const values = Array.from({ length: 200 }, (_, bus) => ({ bus, value: bus ? 0.01 : 1 }));
	c.sensitivity = { ...ratingColumn, values };
	expect(ctrl.priceField).toMatchObject({ clippedLow: false, clippedHigh: true });
	ctrl.setRatingPreview(-4);
	expect(ctrl.priceField).toMatchObject({ clippedLow: true, clippedHigh: false });
	ctrl.dispose();
});

it('commits only the latest rating while the same slope is pending', async () => {
	const { ctrl, study, first, release } = pendingRating();
	ctrl.setRatingPreview(2);
	const second = ctrl.commitRating(2);
	release();
	await Promise.all([first, second]);
	await vi.waitFor(() => expect(study.commit).toHaveBeenCalledOnce());
	expect(ctrl.committedRating).toBe(2);
	expect(study.commit.mock.calls[0][2]).toEqual({ 1: 2 });
	expect(study.preview).toHaveBeenCalledOnce();
	ctrl.dispose();
});

it.each(['cancel', 'reselect', 'dispose'] as const)(
	'discards a pending rating after %s',
	async (action) => {
		const { app, ctrl, c, study, first, release } = pendingRating();
		if (action === 'cancel') {
			ctrl.setRatingPreview(0);
			ctrl.finishRatingInput(0);
		} else if (action === 'reselect') {
			ctrl.clearSelection();
			app.selectedBranch = 1;
			c.sensitivity = ratingColumn;
		} else ctrl.dispose();
		release();
		await first;
		expect(ctrl.committedRating).toBe(0);
		expect(study.commit).not.toHaveBeenCalled();
		if (action !== 'dispose') {
			expect(app.previewPrices).toBeNull();
			expect(ctrl.previewObjective).toBeNull();
			expect(ctrl.previewing).toBe(false);
		}
		ctrl.dispose();
	}
);

it('restores the committed prices and objective on a small rating nudge', async () => {
	const { app, c, ctrl, study } = host();
	c.ratings = { 1: 1 };
	c.sensitivity = ratingColumn;
	app.selectedBranch = 1;
	study.preview.mockResolvedValue({ objectiveDelta: -6 });
	ctrl.setRatingPreview(1.1);
	await vi.waitFor(() => expect(ctrl.previewObjective?.objectiveDelta).toBeCloseTo(-0.6));
	expect(app.previewPrices?.delta.get(2)).toBeCloseTo(-0.3);
	ctrl.finishRatingInput(1.1);
	expect(app.previewPrices).toBeNull();
	expect(ctrl.previewObjective).toBeNull();
	expect(ctrl.previewing).toBe(false);
	expect(ctrl.ratingSliderValue).toBe(1);
	expect(study.commit).not.toHaveBeenCalled();
	ctrl.dispose();
});

it('takes the rating derivative at a full MW even near the slider dead zone', async () => {
	const { app, c, ctrl, study } = host();
	c.ratings = { 1: -0.9 };
	app.selectedBranch = 1;
	study.preview.mockResolvedValue({ objectiveDelta: -30 });
	ctrl.setRatingPreview(0.1);
	expect(study.preview).toHaveBeenCalledWith({}, { 1: 1 - 0.9 });
	expect(ctrl.ratingStep).toBeCloseTo(0.9);
	await vi.waitFor(() => expect(ctrl.predictedDeltaObj).toBeCloseTo(-27));
	ctrl.setRatingPreview(2);
	expect(ctrl.predictedDeltaObj).toBeCloseTo(-87);
	expect(study.preview).toHaveBeenCalledOnce();
	ctrl.dispose();
});

it('previews and commits a fine demand edit when stepping back towards zero', async () => {
	const { ctrl, c, study, select } = host();
	c.deltas = { 2: 0.54 };
	await select();
	study.commit.mockResolvedValue({ solution: c.solution, iterations: [], sensitivity: column });
	ctrl.setSliderPreview(0.04);
	expect(ctrl.responseStep).toBe(-0.5);
	expect(ctrl.previewDeltas(c, 2, 0.04)).toEqual({ 2: 0.04 });
	ctrl.finishDemandInput(0.04);
	await vi.waitFor(() => expect(c.solving).toBe(false));
	expect(study.commit).toHaveBeenCalledWith(c.id, { 2: 0.04 }, {}, { bus: 2 });
	expect(ctrl.committedDelta).toBe(0.04);
	ctrl.setSliderPreview(0);
	expect(ctrl.sliderValue).toBe(0.04);
	expect(ctrl.responseStep).toBe(0);
	expect(ctrl.previewDeltas(c, 2, 0)).toEqual({});
	ctrl.dispose();
});

describe('demand response lifetime', () => {
	it('withholds response and price changes when only reduced tolerances were met', async () => {
		const { ctrl, c, app, select, study } = host();
		c.solution = {
			...c.solution!,
			diagnostics: [{ code: 'reduced_accuracy', buses: [], message: 'Reduced accuracy' }]
		};
		await select();
		expect(ctrl.selectedResponse).toBeNull();
		expect(ctrl.selectedSensitivity).toBeNull();
		expect(study.demandResponse).not.toHaveBeenCalled();
		expect(ctrl.sliderDisabled).toBe(false);
		app.selectedBus = null;
		app.selectedBranch = 1;
		c.sensitivity = ratingColumn;
		expect(ctrl.selectedSensitivity).toBeNull();
		ctrl.dispose();
	});

	it('can request a fresh derivative of the accepted point after staging settings', async () => {
		const { ctrl, c, study, select } = host();
		study.commit.mockResolvedValue({ solution: c.solution, iterations: [], sensitivity: null });
		ctrl.runSolve(c, null);
		await vi.waitFor(() => expect(c.solving).toBe(false));
		await select();
		expect(ctrl.selectedResponse).toBe(response);
		const initial = caseRevision(c);
		c.settings.revision++;
		expect(caseRevision(c)).not.toBe(initial);
		expect(ctrl.selectedResponse).toBe(response);
		expect(ctrl.selectedSensitivity).toBe(column);
		expect(ctrl.networkMarks).not.toBeNull();
		expect(study.demandResponse).toHaveBeenCalledOnce();
		ctrl.clearSelection();
		c.settings.revision++;
		await select();
		expect(study.demandResponse).toHaveBeenCalledTimes(2);
		expect(ctrl.selectedResponse).toBe(response);
		expect(study.commit).toHaveBeenCalledOnce();
		ctrl.dispose();
	});

	it('keeps a cost comparison on the edited bus and accepted revision', async () => {
		const { app, c, ctrl, select, study } = host();
		await select();
		study.commit.mockResolvedValue({
			solution: { ...c.solution, objective: 55 },
			iterations: [],
			sensitivity: column
		});
		ctrl.commitDelta(1);
		await vi.waitFor(() => expect(ctrl.gradientScore?.exact).toBe(5));
		c.settings.revision++;
		expect(ctrl.gradientScore?.exact).toBe(5);
		app.selectedBus = 1;
		expect(ctrl.gradientScore).toBeNull();
		app.selectedBus = null;
		app.selectedBranch = 1;
		expect(ctrl.gradientScore).toBeNull();
		app.selectedBranch = null;
		app.selectedBus = 2;
		expect(ctrl.gradientScore?.exact).toBe(5);
		c.solution = { ...c.solution!, objective: 52 };
		expect(ctrl.gradientScore).toBeNull();
		ctrl.dispose();
	});

	it.each(['slider', 'typed value'] as const)(
		'shows the solved change of a demand edit by %s made while the last one solves',
		async (input) => {
			const { c, ctrl, select, study } = host();
			await select();
			const release = holdCommits(study, { ...c.solution!, objective: 55 }, column);
			ctrl.commitDelta(1);
			expect(c.predictedObjective).not.toBeNull();
			await vi.waitFor(() => expect(study.commit).toHaveBeenCalledOnce());
			if (input === 'slider') {
				ctrl.setSliderPreview(2);
				ctrl.finishDemandInput(2);
			} else ctrl.commitExactDemand(2);
			// The first edit retired the point a prediction is read at.
			expect(c.predictedObjective).toBeNull();
			await vi.waitFor(() => expect(study.commit).toHaveBeenCalledTimes(2));
			release();
			await vi.waitFor(() => expect(c.solving).toBe(false));
			expect(ctrl.committedDelta).toBe(2);
			expect(ctrl.solvedChange).toBe(5);
			expect(ctrl.gradientScore).toBeNull();
			ctrl.dispose();
		}
	);

	it('shows the solved change of a rating edit made while the last one solves', async () => {
		const { app, c, ctrl, study } = host();
		app.selectedBranch = 1;
		c.sensitivity = ratingColumn;
		study.preview.mockResolvedValue({ objectiveDelta: -6 });
		const release = holdCommits(study, { ...c.solution!, objective: 44 }, ratingColumn);
		ctrl.setRatingPreview(1);
		await ctrl.commitRating(1);
		expect(c.predictedObjective).toBe(-6);
		await vi.waitFor(() => expect(study.commit).toHaveBeenCalledOnce());
		ctrl.setRatingPreview(2);
		ctrl.finishRatingInput(2);
		await vi.waitFor(() => expect(study.commit).toHaveBeenCalledTimes(2));
		expect(c.predictedObjective).toBeNull();
		release();
		await vi.waitFor(() => expect(c.solving).toBe(false));
		expect(ctrl.committedRating).toBe(2);
		expect(ctrl.solvedChange).toBe(-6);
		expect(ctrl.gradientScore).toBeNull();
		ctrl.dispose();
	});

	it('resumes a bus selected during the first solve exactly once', async () => {
		const { c, ctrl, study, select } = host();
		const solution = c.solution;
		c.solution = null;
		let finish!: () => void;
		study.commit.mockImplementationOnce(async () => {
			await new Promise<void>((resolve) => (finish = resolve));
			return { solution, iterations: [], sensitivity: null };
		});
		ctrl.runSolve(c, null);
		await vi.waitFor(() => expect(study.commit).toHaveBeenCalledOnce());
		await select();
		expect(study.demandResponse).not.toHaveBeenCalled();
		finish();
		await vi.waitFor(() => expect(ctrl.selectedResponse).toBe(response));
		expect(study.sensitivity).toHaveBeenCalledOnce();
		expect(study.demandResponse).toHaveBeenCalledOnce();
		expect(study.commit).toHaveBeenCalledOnce();
		ctrl.dispose();
	});

	it('previews only inside the open interval and never repeats the engine work on drag', async () => {
		const { ctrl, study, app, select } = host();
		await select();
		expect(ctrl.responseReading?.perMw).toBe(true);
		expect(ctrl.priceField?.preview).toBe(false);
		expect(ctrl.priceField?.valueAt(2)).toBeCloseTo(0.01);
		const base = ctrl.displayStats;
		const summary = ctrl.sensSummary;
		for (const step of [1, -1, 2, -10]) {
			ctrl.setSliderPreview(step);
			expect(ctrl.responseReading?.step).toBe(step);
			expect(app.previewPrices?.delta.get(2)).toBeCloseTo(0.01 * step);
			expect(ctrl.priceField?.valueAt(2)).toBeCloseTo(0.01 * step);
			expect(ctrl.priceField?.valueAt(1)).toBeUndefined();
			expect(ctrl.priceField?.mean).toBeCloseTo(0.01 * step);
			expect(ctrl.priceField?.unit).toBe('$/MWh');
			expect(ctrl.displayStats).toBe(base);
			expect(ctrl.sensSummary).toBe(summary);
			expect(ctrl.predictedDeltaObj).toBeCloseTo(5 * step + 0.005 * step * step);
		}
		for (const step of [3, 4, -11, -12]) {
			ctrl.setSliderPreview(step);
			expect(ctrl.responseReading).toBeNull();
			expect(ctrl.selectedSensitivity).toBeNull();
			expect(app.previewPrices).toBeNull();
			expect(ctrl.priceField).toBeNull();
			expect(ctrl.predictedDeltaObj).toBeNull();
			expect(ctrl.networkMarks).toBeNull();
		}
		ctrl.setSliderPreview(1);
		expect(ctrl.responseReading?.step).toBe(1);
		expect(study.demandResponse).toHaveBeenCalledOnce();
		expect(study.commit).not.toHaveBeenCalled();
		expect(study.preview).not.toHaveBeenCalled();
		ctrl.dispose();
	});

	it.each(['edits', 'ratings', 'settings', 'replacement', 'close', 'dispose', 'failed'] as const)(
		'retires a pending result on %s',
		async (kind) => {
			const { ctrl, c, study, select } = host();
			let done!: (r: DemandResponse) => void;
			study.demandResponse.mockReturnValueOnce(new Promise<DemandResponse>((r) => (done = r)));
			const request = select();
			await vi.waitFor(() => expect(study.demandResponse).toHaveBeenCalledOnce());
			if (kind === 'edits') c.deltas = { 2: 4 };
			if (kind === 'ratings') c.ratings = { 1: 5 };
			if (kind === 'settings') c.settings.revision++;
			if (kind === 'replacement') c.solution = { ...c.solution! };
			if (kind === 'close') ctrl.disposeStudy(c);
			if (kind === 'dispose') ctrl.dispose();
			if (kind === 'failed') c.failedCalculation = 'dcopf';
			done(response);
			await request;
			expect(ctrl.selectedResponse).toBeNull();
			expect(ctrl.selectedSensitivity).toBeNull();
			expect(ctrl.networkMarks).toBeNull();
			expect(ctrl.predictedDeltaObj).toBeNull();
			ctrl.dispose();
		}
	);

	it('ignores an old reply even when the same bus and cached price column are reselected', async () => {
		const { ctrl, study, select } = host();
		let done!: (r: DemandResponse) => void;
		study.demandResponse.mockReturnValueOnce(new Promise<DemandResponse>((r) => (done = r)));
		const first = select();
		await vi.waitFor(() => expect(study.demandResponse).toHaveBeenCalledOnce());
		ctrl.clearSelection();
		await select();
		done({ ...response, maximumStepMw: 22 });
		await first;
		expect(ctrl.selectedResponse?.maximumStepMw).toBe(3);
		ctrl.dispose();
	});

	it('retires accepted estimates when their inputs change or a column is cleared', async () => {
		const { ctrl, c, select } = host();
		await select();
		expect(ctrl.selectedResponse).toBe(response);
		c.ratings = { 1: -1 };
		expect(ctrl.selectedResponse).toBeNull();
		expect(ctrl.canSaveSolution(c)).toBe(false);
		c.ratings = {};
		expect(ctrl.selectedResponse).toBeNull();
		ctrl.clearPointSensitivity(c);
		expect(c.sensitivity).toBeNull();
		ctrl.dispose();
	});

	it('does not accept a balanced response that lacks constraint bounds', async () => {
		const { ctrl, select, study } = host();
		study.demandResponse.mockResolvedValue({
			...response,
			maximumStepMw: undefined,
			minimumStepMw: undefined
		});
		await select();
		expect(ctrl.responseMarks).toBeNull();
		expect(ctrl.selectedSensitivity).toBeNull();
		ctrl.dispose();
	});

	it('never interrupts a running solve with a case export', async () => {
		const { ctrl, c, study } = host();
		c.solving = true;
		expect(ctrl.caseExportUnavailableReason(c)).toContain('Wait for');
		await expect(ctrl.writeCaseFile(c, 'matpower')).rejects.toThrow('Wait for');
		c.solving = false;
		vi.spyOn(ctrl, 'getStudy').mockImplementationOnce(async () => {
			c.solving = true;
			return study as unknown as BrowserStudy;
		});
		await expect(ctrl.writeCaseFile(c, 'pio-module')).rejects.toThrow('changed');
		expect(study.commit).not.toHaveBeenCalled();
		expect(study.saveModule).not.toHaveBeenCalled();
		ctrl.dispose();
	});

	it('checks the revision after the module is written and before download', async () => {
		const { ctrl, c, study, select } = host();
		await select();
		const download = vi.fn();
		study.saveModule.mockImplementationOnce(async () => {
			c.deltas = { 2: 5 };
			return '{}';
		});
		await expect(ctrl.writeCaseFile(c, 'pio-module', undefined, download)).rejects.toThrow(
			'changed'
		);
		expect(study.commit).not.toHaveBeenCalled();
		expect(download).not.toHaveBeenCalled();
		ctrl.dispose();
	});

	it.each([false, true])(
		'checks host edits before capture with a recorded revision of %s',
		async (record) => {
			const { c, ctrl, study } = host();
			if (record) ctrl.caseStudies.get(c)!.revision = caseRevision(c);
			c.ratings = { 1: -2 };
			expect(ctrl.canSaveSolution(c)).toBe(false);
			await expect(ctrl.captureSavedCase(c)).rejects.toThrow(/solve again/i);
			expect(study.saveSolutionModule).not.toHaveBeenCalled();
			ctrl.dispose();
		}
	);

	it('checks the point between writing the input and saving the solution', async () => {
		const { c, ctrl, study } = host();
		study.saveInstanceModule.mockImplementationOnce(async () => {
			c.deltas = { 2: 5 };
			return '{}';
		});
		await expect(ctrl.captureSavedCase(c)).rejects.toThrow(/changed/);
		expect(study.saveSolutionModule).not.toHaveBeenCalled();
		ctrl.dispose();
	});

	it('never captures a previous solution as a study of a failed edit', async () => {
		const { c, ctrl, study } = host();
		c.ratings = { 1: -10 };
		c.failedCalculation = 'dcopf';
		await expect(ctrl.captureSavedCase(c)).rejects.toThrow(/reset|solve again/i);
		expect(study.saveSolutionModule).not.toHaveBeenCalled();
		ctrl.dispose();
	});

	it('contains save failures and rejects a result superseded during capture', async () => {
		const { ctrl, c, app, study } = host();
		vi.spyOn(ctrl, 'captureSavedCase')
			.mockRejectedValueOnce(new Error('unavailable'))
			.mockImplementationOnce(async () => {
				c.ratings = { 1: 3 };
				return { input: '{}', solution: '{}' };
			});
		await expect(ctrl.saveSolutionModule(c)).resolves.toBeUndefined();
		expect(app.error).toContain('unavailable');
		await ctrl.saveSolutionModule(c);
		expect(app.error).toContain('changed');
		expect(study.commit).not.toHaveBeenCalled();
		ctrl.dispose();
	});

	it('retires the old point immediately on commit, including when the solve fails', async () => {
		const { ctrl, c, app, study, select } = host();
		await select();
		const before = caseRevision(c);
		study.commit.mockRejectedValueOnce(new Error('DC OPF solve infeasible'));
		ctrl.commitExactDemand(20);
		expect(caseRevision(c)).not.toBe(before);
		expect(ctrl.selectedResponse).toBeNull();
		await vi.waitFor(() => expect(c.solving).toBe(false));
		expect(c.failedCalculation).toBe('dcopf');
		expect(c.sensitivity).toBeNull();
		expect(ctrl.predictedDeltaObj).toBeNull();
		expect(ctrl.canSaveSolution(c)).toBe(false);
		await expect(ctrl.saveSolutionModule(c)).resolves.toBeUndefined();
		expect(app.error).toContain('Solve the current DC OPF case');
		expect(study.saveSolutionModule).not.toHaveBeenCalled();
		expect(study.commit).toHaveBeenCalledTimes(1);
		ctrl.dispose();
	});
});
