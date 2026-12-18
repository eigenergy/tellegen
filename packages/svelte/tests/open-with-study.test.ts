import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { BrowserStudy, IngestedCase } from '@tellegen/engine';

const engine = vi.hoisted(() => ({
	createStudy: vi.fn()
}));
vi.mock('@tellegen/engine', async (importOriginal) => {
	const actual = await importOriginal<typeof import('@tellegen/engine')>();
	return { ...actual, createStudy: engine.createStudy };
});

import { AppState } from '../src/lib/state.svelte.js';
import { Controller } from '../src/lib/controller.svelte.js';

const payload: IngestedCase = {
	name: 'case',
	base_mva: 100,
	n_bus: 2,
	n_branch: 1,
	n_gen: 1,
	load_mw: 50,
	gen_mw: 50,
	has_coords: false,
	coords_kind: 'synthetic_pending',
	diagnostics: [],
	warnings: [],
	module_json: '{"module":"stub"}',
	topology: {
		buses: [
			{ id: 1, uid: null, demand_mw: 0, gen_mw: 50 },
			{ id: 2, uid: null, demand_mw: 50, gen_mw: 0 }
		],
		branches: [{ id: 0, uid: null, from: 1, to: 2, rate_mw: 100 }]
	},
	view: null
};

function fakeStudy(formulation = 'dcopf') {
	return {
		formulation,
		currentSolution: vi.fn(async () => ({})),
		free: vi.fn()
	} as unknown as BrowserStudy & {
		free: ReturnType<typeof vi.fn>;
		currentSolution: ReturnType<typeof vi.fn>;
	};
}

function controller() {
	const app = new AppState();
	vi.spyOn(app, 'requestFrame').mockResolvedValue();
	return new Controller(app, { apiBase: null, loadDefaultCases: false });
}

describe('Controller.openBalancedModule with a Study built ahead', () => {
	beforeEach(() => {
		engine.createStudy.mockReset();
	});

	it('reads a new unedited solution once and commits later edits normally', async () => {
		const ctrl = controller();
		const point = {
			solution: { objective: 10, prices: [], va: [], w: [], flows: [], dispatch: [] },
			iterations: [{ iter: 0, objective: 10, inf_pr: 0, inf_du: 0 }],
			sensitivity: null
		};
		const study = { ...fakeStudy(), commit: vi.fn(async () => point) };
		engine.createStudy.mockResolvedValueOnce(study);
		const local = await ctrl.openBalancedModule({ name: 'new', payload, activate: false });
		ctrl.runSolve(local, null);
		await vi.waitFor(() => expect(local.solving).toBe(false));
		expect(study.currentSolution).not.toHaveBeenCalled();
		expect(study.commit).toHaveBeenCalledExactlyOnceWith(local.id, {}, {}, null);
		expect(local.baseSolution).toEqual(point.solution);
		expect(local.solution).toEqual(point.solution);
		expect(local.iterations).toEqual(point.iterations);
		local.deltas = { 2: 5 };
		ctrl.runSolve(local, null);
		await vi.waitFor(() => expect(local.solving).toBe(false));
		expect(study.commit).toHaveBeenLastCalledWith(local.id, { 2: 5 }, {}, null);
	});

	it('shares the initial read and its iterations with a solve waiting for the supplied study', async () => {
		const ctrl = controller();
		const point = {
			solution: { objective: 10, prices: [], va: [], w: [], flows: [], dispatch: [] },
			iterations: [{ iter: 0, objective: 10, inf_pr: 0, inf_du: 0 }],
			sensitivity: null
		};
		const study = { ...fakeStudy(), commit: vi.fn(async () => point) };
		let finish!: (study: BrowserStudy) => void;
		const local = await ctrl.openBalancedModule({
			name: 'generated',
			payload,
			activate: false,
			study: new Promise((resolve) => (finish = resolve))
		});
		ctrl.runSolve(local, null);
		finish(study);
		await vi.waitFor(() => expect(local.solving).toBe(false));
		expect(study.currentSolution).not.toHaveBeenCalled();
		expect(study.commit).toHaveBeenCalledExactlyOnceWith(local.id, {}, {}, null);
		expect(local.solution).toEqual(point.solution);
		expect(local.iterations).toEqual(point.iterations);
		expect(engine.createStudy).not.toHaveBeenCalled();
	});

	it('uses the given Study for the case instead of building one', async () => {
		const ctrl = controller();
		const study = fakeStudy();
		let finish!: (study: BrowserStudy) => void;
		const local = await ctrl.openBalancedModule({
			name: 'generated',
			payload,
			formulation: 'dcopf',
			study: new Promise((resolve) => (finish = resolve)),
			activate: false
		});
		// A solve that starts while the Study still builds waits for it.
		const first = ctrl.getStudy(local, payload.module_json);
		finish(study);
		expect(await first).toBe(study);
		expect(await ctrl.getStudy(local, payload.module_json)).toBe(study);
		expect(engine.createStudy).not.toHaveBeenCalled();
		expect(study.currentSolution).toHaveBeenCalledTimes(1);
		expect(ctrl.caseStudies.get(local)?.study).toBe(study);

		ctrl.disposeStudy(local);
		expect(study.free).toHaveBeenCalledTimes(1);
	});

	it('builds its own Study when the given one fails', async () => {
		const ctrl = controller();
		const own = fakeStudy();
		engine.createStudy.mockResolvedValueOnce(own);
		const local = await ctrl.openBalancedModule({
			name: 'generated',
			payload,
			formulation: 'dcopf',
			study: Promise.reject(new Error('worker lost')),
			activate: false
		});
		expect(await ctrl.getStudy(local, payload.module_json)).toBe(own);
		expect(engine.createStudy).toHaveBeenCalledTimes(1);
	});

	it.each(['module', 'baseline'])(
		'does not retry a rejected supplied study after the %s changes',
		async (change) => {
			const ctrl = controller();
			let reject!: (error: Error) => void;
			const local = await ctrl.openBalancedModule({
				name: 'prepared',
				payload,
				activate: false,
				study: new Promise((_, fail) => (reject = fail))
			});
			const building = ctrl.getStudy(local, payload.module_json);
			if (change === 'module') local.studyInputJson = 'replacement';
			else local.settings.baselines = { dcopf: { angle_difference: false } };
			reject(new Error('worker lost'));
			expect(await building).toBeNull();
			expect(engine.createStudy).not.toHaveBeenCalled();
			expect(ctrl.studyBuilds.has(local)).toBe(false);
			ctrl.dispose();
		}
	);

	it('frees a Study built for another formulation and builds its own', async () => {
		const ctrl = controller();
		const other = fakeStudy('acpf');
		const own = fakeStudy();
		engine.createStudy.mockResolvedValueOnce(own);
		const local = await ctrl.openBalancedModule({
			name: 'generated',
			payload,
			formulation: 'dcopf',
			study: Promise.resolve(other),
			activate: false
		});
		expect(await ctrl.getStudy(local, payload.module_json)).toBe(own);
		expect(other.free).toHaveBeenCalledTimes(1);
	});

	it('keeps a given Study that ignored settings saved for another calculation, without the notice', async () => {
		const ctrl = controller();
		const notice = { code: 'settings_ignored', message: 'saved settings are for acpf' };
		const island = { code: 'island_deenergized', message: 'island', buses: [2] };
		const study = fakeStudy() as ReturnType<typeof fakeStudy> & {
			commit: ReturnType<typeof vi.fn>;
		};
		study.currentSolution.mockResolvedValue({ diagnostics: [notice, island] });
		Object.assign(study, {
			saveInstanceModule: vi.fn(async () => 'instance'),
			saveSolutionModule: vi.fn(async () => 'solution'),
			currentView: vi.fn(async () => ({ diagnostics: [notice, island] }))
		});
		study.commit = vi.fn(async () => ({
			solution: { diagnostics: [notice, island] },
			iterations: [],
			sensitivity: null
		}));
		const local = await ctrl.openBalancedModule({
			name: 'generated',
			payload,
			formulation: 'dcopf',
			study: Promise.resolve(study),
			activate: false
		});
		expect(await ctrl.getStudy(local, payload.module_json)).toBe(study);
		expect(engine.createStudy).not.toHaveBeenCalled();
		expect(study.free).not.toHaveBeenCalled();
		expect(ctrl.caseStudies.get(local)?.baseSolution.diagnostics).toEqual([island]);

		const record = vi.spyOn(ctrl.app.log, 'record');
		ctrl.runSolve(local, null);
		await vi.waitFor(() => expect(local.solving).toBe(false));
		expect(local.solution?.diagnostics).toEqual([island]);
		const logged = record.mock.calls.flatMap(([entries]) => entries);
		expect(logged.some((e) => e.code === 'settings_ignored')).toBe(false);
		await expect(ctrl.captureSavedCase(local)).resolves.toMatchObject({
			input: 'instance',
			solution: 'solution'
		});
		study.currentSolution.mockResolvedValueOnce({ diagnostics: [notice] });
		expect((await ctrl.captureSavedCase(local)).solution).toBeUndefined();
		expect(study.saveSolutionModule).toHaveBeenCalledOnce();
	});

	it('frees the given Study when the case is removed before it is built', async () => {
		const ctrl = controller();
		const study = fakeStudy();
		let finish!: (study: BrowserStudy) => void;
		const local = await ctrl.openBalancedModule({
			name: 'generated',
			payload,
			formulation: 'dcopf',
			study: new Promise((resolve) => (finish = resolve)),
			activate: false
		});
		const building = ctrl.getStudy(local, payload.module_json);
		ctrl.disposeStudy(local);
		finish(study);
		expect(await building).toBeNull();
		expect(study.free).toHaveBeenCalledTimes(1);
		expect(ctrl.caseStudies.get(local)).toBeUndefined();
	});

	for (const when of ['pending', 'reading', 'ready']) {
		it('disposes an unactivated supplied study when ' + when, async () => {
			const ctrl = controller();
			const study = fakeStudy();
			let supply!: (study: BrowserStudy) => void;
			let resolveRead!: (value: object) => void;
			const reading = new Promise((resolve) => (resolveRead = resolve));
			study.currentSolution.mockReturnValue(reading);
			const local = await ctrl.openBalancedModule({
				name: 'prepared',
				payload,
				activate: false,
				study: new Promise((resolve) => (supply = resolve))
			});
			const building = ctrl.getStudy(local, payload.module_json);
			if (when !== 'pending') {
				supply(study);
				await vi.waitFor(() => expect(study.currentSolution).toHaveBeenCalledOnce());
			}
			if (when === 'ready') {
				resolveRead({});
				expect(await building).toBe(study);
			}
			ctrl.dispose();
			if (when === 'pending') supply(study);
			if (when !== 'ready') {
				resolveRead({});
				expect(await building).toBeNull();
			}
			if (when === 'pending') expect(study.currentSolution).not.toHaveBeenCalled();
			expect(ctrl.caseStudies.has(local)).toBe(false);
			expect(ctrl.studyBuilds.has(local)).toBe(false);
			ctrl.dispose();
			expect(study.free).toHaveBeenCalledTimes(1);
			expect(engine.createStudy).not.toHaveBeenCalled();
		});
	}

	it('a failed first read cannot set a fallback reason on its replacement', async () => {
		const ctrl = controller();
		const local = await ctrl.openBalancedModule({ name: 'new', payload, activate: false });
		const previous = fakeStudy();
		const next = fakeStudy();
		let reject!: (error: Error) => void;
		previous.currentSolution.mockReturnValue(new Promise((_, fail) => (reject = fail)));
		engine.createStudy.mockResolvedValueOnce(previous).mockResolvedValueOnce(next);
		const stale = ctrl.getStudy(local, payload.module_json);
		await vi.waitFor(() => expect(previous.currentSolution).toHaveBeenCalledOnce());
		ctrl.disposeStudy(local);
		expect(await ctrl.getStudy(local, payload.module_json)).toBe(next);
		reject(new Error('Superseded'));
		expect(await stale).toBeNull();
		expect(local.solveFallbackReason).toBeFalsy();
		expect(ctrl.caseStudies.get(local)?.study).toBe(next);
		expect(previous.free).toHaveBeenCalledOnce();
		ctrl.dispose();
		expect(next.free).toHaveBeenCalledOnce();
	});

	for (const initial of [false, true]) {
		it(
			'releases a newly created study on a rejected ' + (initial ? 'commit' : 'read'),
			async () => {
				const ctrl = controller();
				const study = { ...fakeStudy(), commit: vi.fn() };
				const fail = new Error('Initial solution unavailable');
				study.currentSolution.mockRejectedValue(fail);
				study.commit.mockRejectedValue(fail);
				engine.createStudy.mockResolvedValueOnce(study);
				const local = await ctrl.openBalancedModule({ name: 'new', payload, activate: false });
				expect(
					await ctrl.getStudy(local, payload.module_json, initial ? vi.fn() : undefined)
				).toBeNull();
				expect(ctrl.caseStudies.has(local)).toBe(false);
				expect(ctrl.studyBuilds.has(local)).toBe(false);
				ctrl.dispose();
				expect(study.free).toHaveBeenCalledTimes(1);
			}
		);
	}

	it('frees the given Study when the module cannot be opened', async () => {
		const ctrl = controller();
		const study = fakeStudy();
		await expect(
			ctrl.openBalancedModule({ name: 'none', study: Promise.resolve(study) })
		).rejects.toThrow(/needs moduleJson or payload/);
		await Promise.resolve();
		expect(study.free).toHaveBeenCalledTimes(1);
	});
});
