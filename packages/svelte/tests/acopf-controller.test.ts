import { beforeEach, describe, expect, it, vi } from 'vitest';
import {
	acScenarioMetrics,
	diagnoseLoadService,
	createStudy,
	probeAcOpfWorker,
	resolveSettings,
	solveAcOpfModule,
	solveAcScenario,
	exportNetworkCase,
	solveAcOpfModuleControlled,
	solveResponseToSolution,
	type ResolvedSettings,
	type SolveResponse
} from '@tellegen/engine';
import { AppState, CaseState, LocalCase } from '../src/lib/state.svelte.js';
import { Controller } from '../src/lib/controller.svelte.js';
import { diagnoseLiveCase } from '../src/lib/controller/diagnose.js';
import { stoppedWords } from '../src/lib/controller/acopf-progress.js';
import {
	createTellegenWebMcpAdapter,
	caseRevision,
	scenarioComparisons
} from '../src/lib/webmcp.js';
import type { TellegenApiClient } from '../src/lib/api.js';

vi.mock('@tellegen/engine', async (importOriginal) => ({
	...(await importOriginal<typeof import('@tellegen/engine')>()),
	acScenarioMetrics: vi.fn(),
	diagnoseLoadService: vi.fn(),
	createStudy: vi.fn(),
	probeAcOpfWorker: vi.fn(),
	solveAcScenario: vi.fn(),
	exportNetworkCase: vi.fn(),
	resolveSettings: vi.fn(),
	solveAcOpfModule: vi.fn(),
	solveAcOpfModuleControlled: vi.fn()
}));

/** The controller solves through the controlled client; these tests script the
 * plain one and check its calls, so the controlled mock forwards to it. AC OPF
 * settings resolve to the case's own (the engine's wasm is not loaded here). */
function forwardMocks() {
	vi.mocked(solveAcOpfModuleControlled).mockImplementation(async (url, input, options = {}) => ({
		kind: 'solved',
		response: options.sensitivities
			? await solveAcOpfModule(
					url,
					input,
					options.signal,
					undefined,
					options.sensitivities,
					options.edits
				)
			: await solveAcOpfModule(url, input, options.signal)
	}));
	vi.mocked(resolveSettings).mockImplementation(
		async (request) =>
			({
				version: 1,
				calculation: request.calculation,
				engine_defaults: {},
				baseline: request.baseline ?? {},
				overrides: request.overrides ?? {},
				effective: { ...request.baseline, ...request.overrides }
			}) as ResolvedSettings
	);
}

function pending<T>() {
	let resolve!: (value: T) => void;
	const promise = new Promise<T>((done) => {
		resolve = done;
	});
	return { promise, resolve };
}

function host() {
	const app = new AppState();
	const api = {
		getCaseModuleJson: vi.fn(async () => {
			throw new Error('HTTP 503');
		})
	};
	const ctrl = new Controller(app, {
		api: api as unknown as TellegenApiClient,
		acOpfWasmUrl: '/experimental-acopf/tellegen_acopf_wasi.wasm'
	});
	ctrl.acOpfAvailable = true;
	const c = new LocalCase({
		id: 'local-acopf',
		label: 'AC OPF',
		fileName: 'case.pio.json',
		formulation: 'acopf',
		studyInputJson: 'canonical-instance'
	});
	app.addLocal(c);
	return { app, ctrl, c };
}

const response: SolveResponse = {
	formulation: 'acopf',
	status: 'feasible',
	objective: 42,
	vm: [{ bus: 1, value: 1.01 }]
};

beforeEach(() => {
	vi.resetAllMocks();
	forwardMocks();
});

describe('AC OPF progress, stops and soft limits', () => {
	const point = {
		reason: 'requested' as const,
		iterations: 9,
		max_violation: 0.003,
		feasible: false,
		response: {
			formulation: 'acopf' as const,
			status: 'stopped' as const,
			objective: 42,
			vm: [{ bus: 1, value: 1.01 }],
			va: null,
			dispatch: null,
			injections: null,
			flows: null,
			residuals: null
		}
	};

	it('records progress while a solve runs, and soft-limit violations after', async () => {
		const { ctrl, c } = host();
		const done = pending<SolveResponse>();
		vi.mocked(solveAcOpfModule).mockReturnValue(done.promise);
		ctrl.runSolve(c, null);
		await vi.waitFor(() => expect(solveAcOpfModuleControlled).toHaveBeenCalledOnce());
		const report = vi.mocked(solveAcOpfModuleControlled).mock.calls[0][2]!.onProgress!;
		report({ event: 'phase', label: 'recovery attempt 1' });
		report({
			event: 'iteration',
			iteration: 4,
			objective: 10,
			primal_infeasibility: 0.5,
			dual_infeasibility: 2,
			barrier: 0.1,
			restoration: false,
			elapsed_s: 1.5
		});
		expect(c.acOpfProgress).toMatchObject({
			phase: 'Retrying (attempt 1)',
			iteration: 4,
			primal: 0.5,
			elapsed: 1.5
		});
		expect(c.iterations).toHaveLength(0);
		done.resolve({
			...response,
			limit_violations: [{ kind: 'thermal', branch: 7, limit: 50, value: 60, amount: 10 }]
		});
		await vi.waitFor(() => expect(c.solving).toBe(false));
		expect(c.acOpfProgress).toBeNull();
		expect(c.acOpfTrace).toMatchObject({
			outcome: 'solved',
			samples: [{ iter: 4, attempt: 'recovery attempt 1', objective: 10, inf_du: 2 }]
		});
		expect(c.solution?.limit_violations?.[0]).toMatchObject({ branch: 7, amount: 10 });
		expect(c.solution?.objective).toBe(42);
	});

	it.each(['failed', 'time_limit', 'iteration_limit'] as const)(
		'archives every report on %s without repainting for each event',
		async (end) => {
			const { ctrl, c } = host();
			vi.mocked(solveAcOpfModuleControlled).mockImplementation(async (_, __, options) => {
				expect(options?.everyIteration).toBe(true);
				const send = options!.onProgress!;
				send({ event: 'phase', label: 'base solve' });
				for (let i = 1; i <= 500; i++) {
					send({
						event: 'iteration',
						iteration: i,
						restoration: i === 250,
						objective: -i,
						primal_infeasibility: 1 / i,
						dual_infeasibility: 2 / i,
						barrier: 0.01,
						elapsed_s: i / 10000
					});
				}
				expect(c.acOpfProgress?.iteration).toBe(1);
				if (end === 'failed') throw new Error('worker failed');
				return { kind: 'stopped', stopped: { ...point, reason: end } };
			});
			ctrl.runSolve(c, null);
			await vi.waitFor(() => expect(c.acOpfTrace?.outcome).toBe(end));
			expect(c.acOpfProgress).toBeNull();
			expect(c.acOpfTrace?.samples).toHaveLength(500);
			expect(c.acOpfTrace?.samples[249]).toMatchObject({ phase: 'Restoration', objective: -250 });
			expect(c.acOpfTrace?.samples.at(-1)?.iter).toBe(500);
		}
	);

	it.each(['stop', 'remove'])(
		'discards the live window on %s and ignores late events',
		async (end) => {
			const { ctrl, c } = host();
			const accepted = [{ iter: 1, objective: 7, inf_pr: 1e-9, inf_du: 0 }];
			c.iterations = accepted;
			c.solution = solveResponseToSolution({ ...response, objective: 7 });
			c.settings.accepted = await resolveSettings({
				calculation: 'acopf',
				overrides: { accuracy: 'tight' }
			});
			vi.mocked(solveAcOpfModuleControlled).mockImplementation((_url, _input, options) => {
				const signal = options!.signal!;
				return new Promise((_resolve, reject) =>
					signal.addEventListener('abort', () => reject(signal.reason))
				);
			});
			ctrl.runSolve(c, null);
			await vi.waitFor(() => expect(solveAcOpfModuleControlled).toHaveBeenCalledOnce());
			const report = vi.mocked(solveAcOpfModuleControlled).mock.calls[0][2]!.onProgress!;
			const step = (iteration: number, restoration = false, primal = 0.01) =>
				report({
					event: 'iteration',
					iteration,
					restoration,
					objective: 9,
					primal_infeasibility: primal,
					dual_infeasibility: 1,
					barrier: 0.01,
					elapsed_s: iteration / 10
				});
			for (let i = 1; i <= 150; i++) step(i);
			expect(c.acOpfProgress?.samples).toHaveLength(96);
			expect(c.acOpfProgress?.samples[0].iter).toBe(55);
			expect(c.acOpfProgress?.constraintTolerance).toBe(1e-10);
			expect(c.iterations).toBe(accepted);
			step(152, true);
			expect(c.acOpfProgress?.samples.slice(-2)).toMatchObject([
				{ iter: 150, phase: 'Regular' },
				{ iter: 152, phase: 'Restoration', objective: 9, inf_du: 1, barrier: 0.01, elapsed_s: 15.2 }
			]);
			expect(c.acOpfProgress?.phase).toBe('Recovering feasibility');
			step(154);
			step(156, false, Number.NaN);
			expect(c.acOpfProgress?.samples.slice(-3).map(s => s.iter)).toEqual([152, 154, 156]);
			step(159);
			report({ event: 'phase', label: 'recovery attempt 1' });
			expect(c.acOpfProgress?.samples).toEqual([]);
			step(161);
			step(165);
			expect(c.acOpfProgress?.samples.map((s) => s.iter)).toEqual([161, 165]);
			if (end === 'stop') {
				ctrl.cancelSettings(c);
				await vi.waitFor(() => expect(c.solving).toBe(false));
				expect(c.acOpfStopped?.lastReport).toEqual({ iteration: 165, primal: 0.01 });
			} else {
				await ctrl.removeLocalCase(c);
				expect(c.acOpfStopped).toBeNull();
			}
			step(169);
			if (end === 'stop') {
				expect(c.acOpfTrace?.outcome).toBe('cancelled');
				expect(c.acOpfTrace?.samples).toHaveLength(156);
				expect(c.acOpfTrace?.samples[0].iter).toBe(1);
				expect(c.acOpfTrace?.samples[150].phase).toBe('Restoration');
				expect(c.acOpfTrace?.samples.at(-1)).toMatchObject({ iter: 165, attempt: 'recovery attempt 1' });
			} else {
				expect(c.acOpfTrace).toBeNull();
			}
			expect(c.acOpfProgress).toBeNull();
			expect(c.iterations).toBe(accepted);
			expect(c.solution?.objective).toBe(7);
		}
	);

	it('keeps the last checkpoint when the user stops a solve, and the previous result', async () => {
		const { ctrl, c } = host();
		c.solution = solveResponseToSolution({ ...response, objective: 7 });
		c.solveBackend = 'pounce-wasi';
		c.solveMs = 123;
		c.solveDetail = '12 NLP iterations';
		vi.mocked(solveAcOpfModuleControlled).mockImplementation((_url, _input, options) => {
			options!.onProgress!({ event: 'checkpoint', point });
			const signal = options!.signal!;
			return new Promise((_resolve, reject) =>
				signal.addEventListener('abort', () => reject(signal.reason))
			);
		});
		ctrl.runSolve(c, null);
		await vi.waitFor(() => expect(solveAcOpfModuleControlled).toHaveBeenCalledOnce());
		expect(ctrl.canCancelSettings(c)).toBe(true);
		ctrl.cancelSettings(c);
		await vi.waitFor(() => expect(c.solving).toBe(false));
		expect(c.acOpfStopped).toEqual(point);
		expect(stoppedWords(point, true)).toContain('Largest residual 3.0e-3');
		expect(c.solution?.objective).toBe(7);
		expect(c).toMatchObject({
			solveBackend: 'pounce-wasi',
			solveMs: 123,
			solveDetail: '12 NLP iterations'
		});
	});

	it.each([true, false])(
		'distinguishes a later report from a saved point (checkpoint %s)',
		async (saved) => {
			const { ctrl, c } = host();
			vi.mocked(solveAcOpfModuleControlled).mockImplementation((_url, _input, options) => {
				if (saved) options!.onProgress!({ event: 'checkpoint', point });
				options!.onProgress!({
					event: 'iteration',
					iteration: 23,
					elapsed_s: 1.6,
					primal_infeasibility: 0.025,
					dual_infeasibility: 0.12,
					barrier: 0.1,
					objective: 42,
					restoration: false
				});
				const signal = options!.signal!;
				return new Promise((_resolve, reject) =>
					signal.addEventListener('abort', () => reject(signal.reason))
				);
			});
			ctrl.runSolve(c, null);
			await vi.waitFor(() => expect(c.acOpfProgress?.iteration).toBe(23));
			ctrl.cancelSettings(c);
			await vi.waitFor(() => expect(c.solving).toBe(false));
			expect(c.acOpfProgress).toBeNull();
			const stop = c.acOpfStopped!;
			const words = stoppedWords(stop, false);
			expect(words).toContain('Last report at iteration 23, infeasibility 2.5e-2');
			expect(words).toContain('No solution was accepted');
			if (saved) {
				expect(stop).toMatchObject(point);
				expect(words).toContain('Checkpoint at iteration 9. Largest residual 3.0e-3');
			} else {
				expect(stop.response).toBeNull();
				expect(stop.max_violation).toBeNull();
				expect(words).toContain('No checkpoint was available');
			}
		}
	);

	it('retries the interrupted settings when the next draft has changed', async () => {
		const { ctrl, c } = host();
		vi.mocked(probeAcOpfWorker).mockResolvedValue(true);
		c.solution = solveResponseToSolution({ ...response, objective: 7 });
		vi.mocked(solveAcOpfModuleControlled)
			.mockResolvedValueOnce({ kind: 'stopped', stopped: { ...point, reason: 'time_limit' } })
			.mockResolvedValueOnce({ kind: 'solved', response });
		await expect(
			ctrl.applySettings(c, 'acopf', { time_limit_s: 0.5 }, c.settings.revision)
		).rejects.toMatchObject({ name: 'AbortError' });
		expect(c.solution.objective).toBe(7);
		await ctrl.updateSettings(c, 'acopf', { time_limit_s: 3 }, c.settings.revision);
		ctrl.retryAcOpf(c);
		await vi.waitFor(() => expect(c.solution?.objective).toBe(42));
		expect(
			vi
				.mocked(solveAcOpfModuleControlled)
				.mock.calls.map((call) => call[2]?.settings?.time_limit_s)
		).toEqual([0.5, 0.5]);
		expect(c.settings.accepted?.effective.time_limit_s).toBe(0.5);
		expect(ctrl.inspectSettings(c).selected.time_limit_s).toBe(3);
		expect(c.acOpfStopped).toBeNull();
	});

	it('clears stopped and violation notices when the calculation changes', async () => {
		const { ctrl, c } = host();
		c.acOpfStopped = point;
		c.solution = solveResponseToSolution({ ...response, limit_violations: [] });
		vi.spyOn(ctrl, 'runSolve').mockImplementation(() => {});
		ctrl.changeFormulation(c, 'dcopf');
		expect(c.acOpfStopped).toBeNull();
		expect(c.solution).toBeNull();
	});

	it('keeps the solver log of a solve and of a solve its limits stopped', async () => {
		const { ctrl, c } = host();
		vi.mocked(solveAcOpfModuleControlled).mockResolvedValue({
			kind: 'solved',
			response: { ...response, solver_log: 'base solve:\nSolve_Succeeded' }
		});
		ctrl.runSolve(c, null);
		await vi.waitFor(() => expect(c.solving).toBe(false));
		expect(c.solution?.solver_log).toBe('base solve:\nSolve_Succeeded');
		vi.mocked(solveAcOpfModuleControlled).mockResolvedValue({
			kind: 'stopped',
			stopped: {
				...point,
				reason: 'iteration_limit',
				response: { ...point.response, solver_log: 'stopped at its iteration limit' }
			}
		});
		ctrl.runSolve(c, null);
		await vi.waitFor(() => expect(c.solving).toBe(false));
		expect(c.acOpfStopped?.response?.solver_log).toBe('stopped at its iteration limit');
		vi.spyOn(ctrl, 'runSolve').mockImplementation(() => {});
		ctrl.changeFormulation(c, 'dcopf');
		expect(c.acOpfStopped).toBeNull();
	});

	it('shows a solve its limits stopped without replacing the result', async () => {
		const { ctrl, c } = host();
		vi.mocked(solveAcOpfModuleControlled).mockResolvedValue({
			kind: 'stopped',
			stopped: { ...point, reason: 'time_limit' }
		});
		ctrl.runSolve(c, null);
		await vi.waitFor(() => expect(c.solving).toBe(false));
		expect(c.acOpfStopped?.reason).toBe('time_limit');
		expect(c.solution).toBeNull();
	});

});

describe('AC OPF controller boundary', () => {
	it('keeps the latest DC choice when a pending AC OPF download finishes', async () => {
		const { ctrl, c } = host();
		c.network = { buses: [{ id: 1 }], branches: [] } as unknown as NonNullable<typeof c.network>;
		c.formulation = 'dcopf';
		c.solution = solveResponseToSolution({ ...response, formulation: 'dcopf', objective: 7 });
		ctrl.acOpfAvailable = false;
		const probe = pending<boolean>();
		vi.mocked(probeAcOpfWorker).mockReturnValueOnce(probe.promise);
		vi.mocked(solveAcOpfModule).mockResolvedValue(response);

		ctrl.changeFormulation(c, 'acopf');
		expect(c.settings.request?.calculation).toBe('acopf');
		expect(probeAcOpfWorker).toHaveBeenCalledOnce();
		ctrl.changeFormulation(c, 'dcopf');
		probe.resolve(true);
		await vi.waitFor(() => expect(c.settings.request).toBeNull());
		await ctrl.loadAcOpf();
		expect(c.formulation).toBe('dcopf');
		expect(c.solution?.objective).toBe(7);
		expect(solveAcOpfModule).not.toHaveBeenCalled();
		ctrl.dispose();
	});

	it('cancels an isolated scenario sweep when the provider disposes its controller', async () => {
		const { ctrl, c } = host();
		c.network = { buses: [], branches: [] } as unknown as NonNullable<typeof c.network>;
		vi.mocked(acScenarioMetrics).mockImplementation(
			(_url, _input, _edits, _settings, signal) =>
				new Promise((_resolve, reject) => {
					signal!.addEventListener('abort', () => reject(signal!.reason), { once: true });
				})
		);
		const service = scenarioComparisons(ctrl);
		const spec = { scenarios: [{ id: 'first' }, { id: 'second' }] };
		const job = await service.start(spec);
		await vi.waitFor(() => expect(acScenarioMetrics).toHaveBeenCalledOnce());
		ctrl.dispose();
		expect(vi.mocked(acScenarioMetrics).mock.calls[0][4]!.aborted).toBe(true);
		await vi.waitFor(() =>
			expect(service.page(job)).toMatchObject({ status: 'cancelled', unfinished: 2 })
		);
		expect(acScenarioMetrics).toHaveBeenCalledOnce();
		await expect(service.start(spec)).rejects.toMatchObject({ name: 'AbortError' });
	});

	it.each(['acopf', 'acpf', 'socwr'] as const)(
		'never sends %s to the DC server when module loading fails',
		async (formulation) => {
			const { app, ctrl } = host();
			const c = new CaseState({
				id: 'backend',
				name: 'Backend',
				n_bus: 3,
				n_branch: 3,
				n_gen: 2
			});
			c.formulation = formulation;
			app.cases = [c];
			const server = vi.spyOn(ctrl, 'serverSolve').mockImplementation(() => {});
			ctrl.runSolve(c, null);
			await vi.waitFor(() => expect(c.solving).toBe(false));
			expect(server).not.toHaveBeenCalled();
			expect(solveAcOpfModule).not.toHaveBeenCalled();
			expect(app.error).toContain('requires its PowerIO module');
			expect(app.error).toContain('HTTP 503');
		}
	);

	it('preserves the DC server fallback', async () => {
		const { ctrl } = host();
		const c = new CaseState({
			id: 'backend',
			name: 'Backend',
			n_bus: 3,
			n_branch: 3,
			n_gen: 2
		});
		const server = vi.spyOn(ctrl, 'serverSolve').mockImplementation(() => {});
		ctrl.runSolve(c, null);
		await vi.waitFor(() => expect(server).toHaveBeenCalledOnce());
	});

	it.each(['bus', 'branch'] as const)(
		'requests AC OPF price sensitivity for a selected %s',
		async (kind) => {
			const { ctrl, c } = host();
			c.network = {
				buses: [{ id: 101 }, { id: 205 }],
				branches: [{ id: 88 }]
			} as unknown as NonNullable<typeof c.network>;
			c.solution = solveResponseToSolution({
				...response,
				lmp: [
					{ bus: 101, value: 2 },
					{ bus: 205, value: 3 }
				],
				flows: [{ branch: 88, pf: 1, loading: 0.2 }]
			});
			c.settings.accepted = await resolveSettings({
				calculation: 'acopf',
				overrides: { opf_start: 'flat' }
			});
			const parameter = kind === 'bus' ? { Demand: 'Active' as const } : ('LineLimit' as const);
			const element = kind === 'bus' ? { Bus: 205 } : { Branch: 88 };
			vi.mocked(solveAcOpfModule).mockResolvedValue({
				...response,
				sensitivities: [
					{
						values: [[0.25], [0.5]],
						rows: [
							{ operand: { Price: 'Active' }, element: { Bus: 101 }, index: 0 },
							{ operand: { Price: 'Active' }, element: { Bus: 205 }, index: 1 }
						],
						cols: [{ parameter, element, index: kind === 'bus' ? 1 : 0 }],
						units: '($/MWh)/MW'
					}
				]
			});
			if (kind === 'bus') await ctrl.selectLocalBus(c.id, 205);
			else await ctrl.selectLocalBranch(c.id, 88);
			expect(solveAcOpfModule).toHaveBeenCalledWith(
				expect.any(String),
				'canonical-instance',
				expect.any(AbortSignal),
				undefined,
				[
					{
						operand: { Price: 'Active' },
						parameter,
						indices: [kind === 'bus' ? 1 : 0]
					}
				],
				undefined
			);
			expect(c.sensitivity?.values).toEqual([
				{ bus: 101, value: 0.25 },
				{ bus: 205, value: 0.5 }
			]);
			const adapter = createTellegenWebMcpAdapter(ctrl);
			const signal = new AbortController().signal;
			const result = await adapter.analyzeSensitivity(
				{
					caseId: c.id,
					target: { kind, elementId: kind === 'bus' ? '205' : '88' },
					limit: 2
				},
				signal
			);
			expect(
				vi.mocked(solveAcOpfModuleControlled).mock.calls.map((call) => call[2]?.settings)
			).toEqual([{ opf_start: 'flat' }, { opf_start: 'flat' }]);
			expect(result.responses).toMatchObject([
				{ legacy_id: 205, value: 0.5 },
				{ legacy_id: 101, value: 0.25 }
			]);
			await expect(
				adapter.previewCaseUpdate(
					{
						caseId: c.id,
						expectedRevision: caseRevision(c),
						mode: 'increment',
						demand: [{ busId: '205', deltaMw: 1 }],
						ratings: [],
						limit: 2
					},
					signal
				)
			).rejects.toMatchObject({ code: 'PREVIEW_UNAVAILABLE' });
			expect(createStudy).not.toHaveBeenCalled();
			ctrl.dispose();
		}
	);

	it('aborts an AC OPF selection when another selection supersedes it', async () => {
		const { ctrl, c } = host();
		c.network = { buses: [], branches: [] } as unknown as NonNullable<typeof c.network>;
		c.solution = solveResponseToSolution({
			...response,
			lmp: [
				{ bus: 101, value: 2 },
				{ bus: 205, value: 3 }
			]
		});
		const first = pending<SolveResponse>();
		vi.mocked(solveAcOpfModule).mockReturnValueOnce(first.promise).mockResolvedValueOnce(response);
		const selected = ctrl.selectLocalBus(c.id, 101);
		const signal = vi.mocked(solveAcOpfModule).mock.calls[0][2]!;
		await ctrl.selectLocalBus(c.id, 205);
		expect(signal.aborted).toBe(true);
		first.resolve(response);
		await selected;
		expect(c.sensitivity).toBeNull();
		ctrl.dispose();
	});

	it('passes the retained canonical module to the worker without building a Study', async () => {
		const { ctrl, c } = host();
		vi.mocked(solveAcOpfModule).mockResolvedValue(response);
		ctrl.runSolve(c, { bus: 1 });
		await vi.waitFor(() => expect(c.solving).toBe(false));
		expect(solveAcOpfModule).toHaveBeenCalledWith(
			'/experimental-acopf/tellegen_acopf_wasi.wasm',
			'canonical-instance',
			expect.any(AbortSignal)
		);
		expect(createStudy).not.toHaveBeenCalled();
		expect(c.solution?.objective).toBe(42);
		expect(c.solveBackend).toBe('pounce-wasi');
	});

	it('keeps native slider bounds around accepted values beyond the default range', () => {
		const { app, ctrl, c } = host();
		c.network = {
			buses: [{ id: 1, demand_mw: 4.7 }],
			branches: [{ id: 2, rate_mw: 30 }]
		} as unknown as NonNullable<typeof c.network>;
		app.selectedBus = 1;
		ctrl.setNearbyRangeAnchor(c, 1, 0);
		c.deltas = { 1: 100 };
		expect(ctrl.sliderMax).toBeGreaterThanOrEqual(100);
		c.deltas = { 1: -4.7 };
		expect(ctrl.sliderMin).toBe(-4.7);
		app.selectedBranch = 2;
		c.ratings = { 2: 100 };
		expect(ctrl.ratingBounds.max).toBeGreaterThanOrEqual(100);
		ctrl.dispose();
	});

	it.each(['WebMCP', 'exact demand', 'demand slider', 'rating slider', 'stopped demand'])(
		'applies a %s edit and updates the sensitivity for the selected equipment',
		async (path) => {
			const { ctrl, c, app } = host();
			const rating = path === 'rating slider';
			c.network = {
				buses: [{ id: 1, demand_mw: 4 }],
				branches: [{ id: 2, rate_mw: 30 }]
			} as unknown as NonNullable<typeof c.network>;
			c.solution = c.baseSolution = solveResponseToSolution({
				...response,
				lmp: [{ bus: 1, value: 2 }],
				flows: [{ branch: 2, pf: 1, loading: 0.2 }]
			});
			const oldColumn = pending<SolveResponse>();
			vi.mocked(solveAcOpfModule)
				.mockReturnValueOnce(oldColumn.promise)
				.mockResolvedValueOnce({
					...response,
					sensitivities: [
						{
							values: [[0.75]],
							rows: [{ operand: { Price: 'Active' }, element: { Bus: 1 }, index: 0 }],
							cols: [
								rating
									? { parameter: 'LineLimit', element: { Branch: 2 }, index: 0 }
									: { parameter: { Demand: 'Active' }, element: { Bus: 1 }, index: 0 }
							],
							units: '($/MWh)/MW'
						}
					]
				});
			const edited = {
				...response,
				lmp: [{ bus: 1, value: 3 }],
				flows: [{ branch: 2, pf: 1, loading: 0.1 }]
			};
			vi.mocked(solveAcScenario).mockResolvedValue({
				response: edited,
				moduleJson: 'edited network'
			});
			const selection = rating ? ctrl.selectLocalBranch(c.id, 2) : ctrl.selectLocalBus(c.id, 1);
			if (path === 'stopped demand') {
				vi.mocked(solveAcOpfModuleControlled).mockResolvedValueOnce({
					kind: 'stopped',
					stopped: {
						reason: 'requested',
						iterations: 0,
						response: null,
						max_violation: null,
						feasible: null
					}
				});
			} else if (path !== 'WebMCP')
				vi.mocked(solveAcOpfModuleControlled).mockResolvedValueOnce({
					kind: 'solved',
					response: edited
				});
			if (!rating) ctrl.setDemandRangeMode('full');
			const selectionSignal = vi.mocked(solveAcOpfModule).mock.calls[0][2]!;
			if (path === 'WebMCP') {
				const result = await createTellegenWebMcpAdapter(ctrl).updateCase(
					{
						caseId: c.id,
						expectedRevision: caseRevision(c),
						mode: 'increment',
						formulation: 'acopf',
						demand: [{ busId: '1', deltaMw: 1 }],
						ratings: []
					},
					new AbortController().signal
				);
				expect(result.formulation).toBe('acopf');
			} else if (rating) await ctrl.commitRating(1);
			else if (path === 'exact demand') ctrl.commitExactDemand(1);
			else ctrl.commitDelta(1);
			expect(selectionSignal.aborted).toBe(true);
			oldColumn.resolve(response);
			await selection;
			await vi.waitFor(() => expect(c.sensitivity?.values).toEqual([{ bus: 1, value: 0.75 }]));
			expect(rating ? app.selectedBranch : app.selectedBus).toBe(rating ? 2 : 1);
			if (path === 'stopped demand') {
				expect(c.acOpfStopped?.reason).toBe('requested');
				expect(c.deltas).toEqual({});
				expect(c.predictedObjective).toBeNull();
				expect(vi.mocked(solveAcOpfModule).mock.calls[1][5]?.deltas ?? {}).toEqual({});
			} else
				expect(vi.mocked(solveAcOpfModule).mock.calls[1][5]).toEqual(
					rating ? { deltas: {}, rates: { 2: 1 } } : { deltas: { 1: 1 }, rates: {} }
				);
			expect(app.previewActive).toBe(false);
			if (!rating) expect(app.demandRangeMode).toBe('full');
			expect(app.error).toBeNull();
			ctrl.dispose();
		}
	);

	it.each(['edited', 'base'])('can stop the %s AC OPF solve', async (stage) => {
		const { ctrl, c, app } = host();
		app.selectedBus = 1;
		app.previewActive = true;
		app.previewDeltaMw = 5;
		c.deltas = { 1: 5 };
		vi.mocked(solveAcOpfModuleControlled).mockImplementation(
			(_url, _input, { signal } = {}) =>
				new Promise((_resolve, reject) =>
					signal!.addEventListener('abort', () => reject(signal!.reason))
				)
		);
		if (stage === 'base')
			vi.mocked(solveAcOpfModuleControlled).mockResolvedValueOnce({ kind: 'solved', response });
		ctrl.runSolve(c, { bus: 1 });
		await vi.waitFor(() =>
			expect(solveAcOpfModuleControlled).toHaveBeenCalledTimes(stage === 'base' ? 2 : 1)
		);
		expect(ctrl.canCancelSettings(c)).toBe(true);
		ctrl.cancelSettings(c);
		await vi.waitFor(() => expect(c.solving).toBe(false));
		expect(ctrl.canCancelSettings(c)).toBe(false);
		expect(app.previewActive).toBe(false);
		expect(app.previewDeltaMw).toBeNull();
		expect(c.acOpfStopped).toMatchObject({ reason: 'requested', response: null });
		expect(stoppedWords(c.acOpfStopped!, false)).toContain('No checkpoint was available');
		expect(app.error).toBeNull();
		expect(c.solution).toBeNull();
		ctrl.dispose();
	});

	it.each(['exact demand', 'demand slider', 'rating slider', 'reset'])(
		'keeps the accepted point and sensitivity when a %s edit is cancelled',
		async (path) => {
			const { ctrl, c, app } = host();
			c.network = {
				buses: [{ id: 1, demand_mw: 90 }],
				branches: [{ id: 2, rate_mw: 30 }]
			} as unknown as NonNullable<typeof c.network>;
			c.baseSolution = solveResponseToSolution({ ...response, objective: 30 });
			const accepted = (c.solution = solveResponseToSolution(response));
			c.deltas = { 1: 5 };
			c.ratings = { 2: 3 };
			c.solveBackend = 'pounce-wasi';
			c.solveDetail = '12 NLP iterations';
			c.solveMs = 20;
			c.settings.calculation = 'dcopf';
			const rating = path === 'rating slider';
			if (rating) app.selectedBranch = 2;
			else app.selectedBus = 1;
			const column = (c.sensitivity = {
				case: c.id,
				operand: 'Price',
				parameter: rating ? 'LineLimit' : 'Demand',
				...(rating ? { branch: 2 } : { bus: 1 }),
				units: '($/MWh)/MW',
				values: [{ bus: 1, value: 0.5 }]
			});
			const revision = caseRevision(c);
			const candidate = pending<SolveResponse>();
			vi.mocked(solveAcOpfModule).mockReturnValue(candidate.promise);
			vi.mocked(solveAcScenario).mockImplementation(async () => ({
				response: await candidate.promise,
				moduleJson: 'edited'
			}));
			if (rating) await ctrl.commitRating(7);
			else if (path === 'reset') ctrl.resetCase(c);
			else if (path === 'exact demand') ctrl.commitExactDemand(12);
			else ctrl.commitDelta(12);
			await vi.waitFor(() => expect(ctrl.canCancelSettings(c)).toBe(true));
			expect(c.solution).toBe(accepted);
			expect(c.sensitivity).toBe(column);
			expect(caseRevision(c)).toBe(revision);
			ctrl.cancelSettings(c);
			candidate.resolve({ ...response, objective: 100 });
			await vi.waitFor(() => expect(c.solving).toBe(false));
			expect(c.deltas).toEqual({ 1: 5 });
			expect(c.ratings).toEqual({ 2: 3 });
			expect(c.solution).toBe(accepted);
			expect(c.sensitivity).toBe(column);
			expect(c.predictedObjective).toBeNull();
			expect(c.solveDetail).toBe('12 NLP iterations');
			expect(c.solveMs).toBe(20);
			expect(c.failedCalculation).toBeNull();
			expect(app.previewActive).toBe(false);
			expect(caseRevision(c)).toBe(revision);
			const adapter = createTellegenWebMcpAdapter(ctrl);
			const signal = new AbortController().signal;
			expect(await adapter.inspectCase(signal)).toMatchObject({
				revision,
				edits: { demand_count: 1, rating_count: 1 },
				solution: { objective: 42 }
			});
			ctrl.dispose();
		}
	);

	it('diagnoses each failed AC proposal while the accepted point keeps its revision', async () => {
		const { ctrl, c, app } = host();
		c.network = {
			buses: [{ id: 1, demand_mw: 90 }],
			branches: [{ id: 2, rate_mw: 30 }]
		} as unknown as NonNullable<typeof c.network>;
		c.solution = c.baseSolution = solveResponseToSolution(response);
		c.ratings = { 2: 3 };
		app.selectedBus = 1;
		const revision = caseRevision(c);
		vi.mocked(solveAcScenario).mockRejectedValue(new Error('infeasible'));
		for (const demand of [12, 18]) {
			ctrl.commitExactDemand(demand);
			await vi.waitFor(() => expect(c.failedCalculation).toBe('acopf'));
			await diagnoseLiveCase(ctrl);
			await diagnoseLiveCase(ctrl);
			expect(vi.mocked(diagnoseLoadService).mock.calls.at(-1)?.[2]).toEqual({
				deltas: { 1: demand },
				rates: { 2: 3 }
			});
			expect(c.deltas).toEqual({});
			expect(c.solution?.objective).toBe(42);
			expect(caseRevision(c)).toBe(revision);
		}
		expect(diagnoseLoadService).toHaveBeenCalledTimes(2);
		ctrl.dispose();
	});

	it.each(['error', 'cancel'])(
		'restarts an interrupted column after an AC edit ends in %s',
		async (end) => {
			const { ctrl, c, app } = host();
			c.network = { buses: [{ id: 1, demand_mw: 90 }], branches: [] } as unknown as NonNullable<
				typeof c.network
			>;
			c.baseSolution = c.solution = solveResponseToSolution({
				...response,
				lmp: [{ bus: 1, value: 3 }]
			});
			app.selectedBus = 1;
			app.sensitivityLoading = true;
			const revision = caseRevision(c);
			const column = {
				case: c.id,
				operand: 'Price',
				parameter: 'Demand',
				bus: 1,
				units: '($/MWh)/MW',
				values: [{ bus: 1, value: 0.5 }]
			};
			const refresh = vi.spyOn(ctrl, 'browserSensitivity').mockResolvedValue(column);
			let rejectCandidate!: (reason: Error) => void;
			const candidate = new Promise<SolveResponse>((_, reject) => {
				rejectCandidate = reject;
			});
			vi.mocked(solveAcOpfModule).mockReturnValue(candidate);
			vi.mocked(solveAcScenario).mockImplementation(async () => ({
				response: await candidate,
				moduleJson: 'edited'
			}));
			ctrl.commitExactDemand(12);
			c.predictedObjective = 123;
			await vi.waitFor(() => expect(ctrl.canCancelSettings(c)).toBe(true));
			if (end === 'cancel') ctrl.cancelSettings(c);
			rejectCandidate(new Error('failed proposal'));
			await vi.waitFor(() => expect(c.solving).toBe(false));
			expect(refresh).toHaveBeenCalledTimes(1);
			expect(c.sensitivity).toBe(column);
			expect(c.predictedObjective).toBeNull();
			expect(caseRevision(c)).toBe(revision);
			ctrl.dispose();
		}
	);

	it('refreshes the current selection after an explicit AC OPF solve', async () => {
		const { ctrl, c, app } = host();
		c.network = {
			buses: [{ id: 1 }, { id: 2 }],
			branches: []
		} as unknown as NonNullable<typeof c.network>;
		app.selectedBus = 1;
		const candidate = pending<SolveResponse>();
		vi.mocked(solveAcOpfModule).mockReturnValue(candidate.promise);
		const column = {
			case: c.id,
			operand: 'Price',
			parameter: 'Demand',
			bus: 2,
			units: '($/MWh)/MW',
			values: [{ bus: 1, value: 0.75 }]
		};
		const refresh = vi.spyOn(ctrl, 'browserSensitivity').mockResolvedValue(column);
		const running = ctrl.runSettings(c);
		await vi.waitFor(() => expect(solveAcOpfModule).toHaveBeenCalledOnce());
		app.selectedBus = 2;
		candidate.resolve({ ...response, lmp: [{ bus: 2, value: 3 }] });
		await running;
		expect(refresh).toHaveBeenCalledWith(c, c.studyInputJson, { bus: 2 }, expect.any(AbortSignal));
		expect(c.sensitivity).toBe(column);
		ctrl.dispose();
	});

	it.each(['analysis', 'update'])(
		'skips WebMCP %s if the case closes during the worker probe',
		async (action) => {
			const { ctrl, c } = host();
			c.network = { buses: [{ id: 1 }], branches: [] } as unknown as NonNullable<typeof c.network>;
			c.solution = solveResponseToSolution({ ...response, lmp: [{ bus: 1, value: 2 }] });
			ctrl.acOpfAvailable = false;
			const probe = pending<boolean>();
			vi.mocked(probeAcOpfWorker).mockReturnValueOnce(probe.promise);
			const signal = new AbortController().signal;
			const adapter = createTellegenWebMcpAdapter(ctrl);
			const running =
				action === 'analysis'
					? adapter.analyzeSensitivity(
							{ caseId: c.id, target: { kind: 'bus', elementId: '1' }, limit: 2 },
							signal
						)
					: adapter.updateCase(
							{
								caseId: c.id,
								expectedRevision: caseRevision(c),
								mode: 'set',
								demand: [],
								ratings: []
							},
							signal
						);
			await vi.waitFor(() => expect(probeAcOpfWorker).toHaveBeenCalledOnce());
			await ctrl.removeLocalCase(c);
			probe.resolve(true);
			await expect(running).rejects.toMatchObject({
				code: action === 'analysis' ? 'STALE_REVISION' : 'NO_ACTIVE_CASE'
			});
			expect(solveAcOpfModule).not.toHaveBeenCalled();
			expect(solveAcScenario).not.toHaveBeenCalled();
			ctrl.dispose();
		}
	);

	it('offers a configured AC solver through WebMCP and loads it when selected', async () => {
		const { ctrl, c } = host();
		ctrl.acOpfAvailable = false;
		c.formulation = 'dcopf';
		c.network = { buses: [], branches: [] } as unknown as NonNullable<typeof c.network>;
		vi.mocked(probeAcOpfWorker).mockResolvedValue(true);
		vi.mocked(solveAcScenario).mockResolvedValue({ response, moduleJson: 'solved' });
		const adapter = createTellegenWebMcpAdapter(ctrl);
		const signal = new AbortController().signal;
		const inspection = await adapter.inspectCase(signal);
		expect(inspection.available_formulations).toContain('acopf');
		await adapter.updateCase(
			{
				caseId: c.id,
				expectedRevision: String(inspection.revision),
				formulation: 'acopf',
				mode: 'set',
				demand: [],
				ratings: []
			},
			signal
		);
		expect(probeAcOpfWorker).toHaveBeenCalledOnce();
		expect(c.formulation).toBe('acopf');
		expect(c.solution?.objective).toBe(42);
		ctrl.dispose();
	});

	it.each([
		{
			name: 'recovered solve',
			recovery: { total_nlp_iterations: 46, recovered_by: 'feral-scaling' },
			expected: '46 NLP iterations (recovered)'
		},
		{
			name: 'legacy solve without recovery diagnostics',
			recovery: {},
			expected: '12 NLP iterations'
		}
	])('reports the complete iteration cost for a $name', async ({ recovery, expected }) => {
		const { ctrl, c } = host();
		vi.mocked(solveAcOpfModule).mockResolvedValue({
			...response,
			iterations: {
				nlp_iterations: 12,
				primal_residual: 1e-9,
				solver_status: 'Solve_Succeeded',
				solver_constraint_violation: 1e-9,
				solver_kkt_error: 1e-9,
				model_fingerprint: 'canonical-model',
				...recovery
			}
		});
		ctrl.runSolve(c, null);
		await vi.waitFor(() => expect(c.solving).toBe(false));
		expect(c.solveDetail).toBe(expected);
		expect(c.solution?.objective).toBe(42);
	});

	it('an explicit settings run retains AC OPF diagnostics and a failed rerun preserves them', async () => {
		const { ctrl, c } = host();
		vi.mocked(solveAcOpfModule).mockResolvedValue({
			...response,
			iterations: {
				nlp_iterations: 12,
				total_nlp_iterations: 46,
				recovered_by: 'feral-scaling',
				primal_residual: 1e-9,
				solver_status: 'Solve_Succeeded',
				solver_constraint_violation: 1e-9,
				solver_kkt_error: 1e-9,
				model_fingerprint: 'canonical-model'
			}
		});
		await ctrl.runSettings(c);
		expect(c.solveDetail).toBe('46 NLP iterations (recovered)');
		const accepted = c.solution;
		vi.mocked(solveAcOpfModule).mockRejectedValue(new Error('candidate failed'));
		await expect(ctrl.runSettings(c)).rejects.toThrow('candidate failed');
		expect(c.solution).toBe(accepted);
		expect(c.solveDetail).toBe('46 NLP iterations (recovered)');
		ctrl.dispose();
	});

	it('aborts a superseded solve and ignores its late result', async () => {
		const { ctrl, c } = host();
		const first = pending<SolveResponse>();
		vi.mocked(solveAcOpfModule).mockReturnValueOnce(first.promise).mockResolvedValueOnce(response);
		ctrl.runSolve(c, null);
		await vi.waitFor(() => expect(solveAcOpfModule).toHaveBeenCalledOnce());
		const signal = vi.mocked(solveAcOpfModule).mock.calls[0][2]!;
		ctrl.runSolve(c, null);
		expect(signal.aborted).toBe(true);
		await vi.waitFor(() => expect(c.solution?.objective).toBe(42));
		first.resolve({ ...response, objective: 99 });
		await first.promise;
		expect(c.solution?.objective).toBe(42);
	});

	it('aborts a removed background case and ignores its late result', async () => {
		const { app, ctrl, c } = host();
		const solve = pending<SolveResponse>();
		vi.mocked(solveAcOpfModule).mockReturnValue(solve.promise);
		ctrl.runSolve(c, null);
		await vi.waitFor(() => expect(solveAcOpfModule).toHaveBeenCalledOnce());
		app.activeLocalId = null;
		await ctrl.removeLocalCase(c);
		expect(vi.mocked(solveAcOpfModule).mock.calls[0][2]!.aborted).toBe(true);
		solve.resolve(response);
		await solve.promise;
		expect(c.solution).toBeNull();
	});

	it('requires the installed AC solver', async () => {
		const { app, ctrl, c } = host();
		ctrl.acOpfAvailable = false;
		vi.mocked(probeAcOpfWorker).mockResolvedValueOnce(false);
		ctrl.runSolve(c, null);
		await vi.waitFor(() => expect(c.solving).toBe(false));
		expect(probeAcOpfWorker).toHaveBeenCalledOnce();
		expect(solveAcOpfModule).not.toHaveBeenCalled();
		expect(app.error).toContain('AC OPF unavailable');
	});
	it('solves edited demand and ratings directly and keeps the original baseline', async () => {
		const { ctrl, c } = host();
		c.deltas = { 1: 5 };
		c.ratings = { 3: 2 };
		vi.mocked(solveAcOpfModuleControlled).mockResolvedValueOnce({ kind: 'solved', response });
		vi.mocked(solveAcOpfModule).mockResolvedValue({
			...response,
			objective: 30
		});
		ctrl.runSolve(c, null);
		await vi.waitFor(() => expect(c.solving).toBe(false));
		expect(solveAcOpfModuleControlled).toHaveBeenNthCalledWith(
			1,
			expect.any(String),
			'canonical-instance',
			expect.objectContaining({
				edits: { deltas: { 1: 5 }, rates: { 3: 2 } },
				signal: expect.any(AbortSignal)
			})
		);
		expect(c.solution?.objective).toBe(42);
		expect(c.baseSolution?.objective).toBe(30);
		expect(createStudy).not.toHaveBeenCalled();
		ctrl.dispose();
	});

	it('starts a declared instance dropped before the asset probe completed', async () => {
		const { ctrl, c } = host();
		const probe = pending<boolean>();
		ctrl.acOpfAvailable = false;
		vi.mocked(probeAcOpfWorker).mockReturnValue(probe.promise);
		const start = vi.spyOn(ctrl, 'maybeStartLocalSolve').mockImplementation(() => {});
		ctrl.probeAcOpf();
		expect(start).not.toHaveBeenCalled();
		probe.resolve(true);
		await ctrl.loadAcOpf();
		await Promise.resolve();
		expect(ctrl.acOpfAvailable).toBe(true);
		expect(start).toHaveBeenCalledWith(c.id);
	});

	it.each(['settings', 'edit'])(
		'retains a feasible AC %s solve when the unedited point is infeasible',
		async (path) => {
			const { ctrl, c } = host();
			c.deltas = { 1: -10 };
			vi.mocked(solveAcOpfModuleControlled).mockResolvedValueOnce({ kind: 'solved', response });
			vi.mocked(solveAcOpfModule).mockRejectedValue(new Error('Infeasible base'));
			if (path === 'settings') await ctrl.runSettings(c);
			else {
				ctrl.runSolve(c, null);
				await vi.waitFor(() => expect(c.solving).toBe(false));
			}
			expect(c.solution?.objective).toBe(42);
			expect(c.baseSolution).toBeNull();
			expect(c.failedCalculation).toBeNull();
			ctrl.dispose();
		}
	);

	it.each(['aborted', 'solved'])('checks for a %s request before downloading', async (reason) => {
		const { ctrl, c } = host();
		c.network = { buses: [{ id: 1 }], branches: [] } as unknown as NonNullable<typeof c.network>;
		const ac = new AbortController();
		const adapter = createTellegenWebMcpAdapter(ctrl);
		const input = { caseId: c.id, expectedRevision: caseRevision(c), format: 'psse' };
		vi.mocked(exportNetworkCase).mockImplementation(async () => {
			if (reason === 'aborted') ac.abort();
			else c.solution = solveResponseToSolution(response);
			return { text: 'data', format: 'psse', extension: 'raw', diagnostics: [] };
		});
		await expect(adapter.files!.exportCase(input, ac.signal)).rejects.toMatchObject(
			reason === 'aborted' ? { name: 'AbortError' } : { code: 'STALE_REVISION' }
		);
		ctrl.dispose();
	});

	it('preserves exporter errors and never builds a second optimizer for AC exports', async () => {
		const { ctrl, c } = host();
		c.deltas = { 1: 5 };
		vi.mocked(exportNetworkCase).mockRejectedValue(new Error('unavailable format'));
		expect(ctrl.caseExportUnavailableReason(c)).toBeNull();
		await expect(ctrl.writeCaseFile(c, 'missing-format')).rejects.toThrow('unavailable format');
		expect(exportNetworkCase).toHaveBeenCalledWith(
			'canonical-instance',
			{ deltas: { 1: 5 }, rates: {} },
			'missing-format'
		);
		expect(createStudy).not.toHaveBeenCalled();
		expect(solveAcScenario).not.toHaveBeenCalled();
		ctrl.dispose();
	});
	it('disposes the probe and ignores late availability', async () => {
		const { ctrl } = host();
		ctrl.acOpfAvailable = false;
		const probe = pending<boolean>();
		vi.mocked(probeAcOpfWorker).mockReturnValue(probe.promise);
		const start = vi.spyOn(ctrl, 'maybeStartLocalSolve');
		ctrl.probeAcOpf();
		const signal = vi.mocked(probeAcOpfWorker).mock.calls[0][2]!;
		ctrl.dispose();
		ctrl.dispose();
		expect(signal.aborted).toBe(true);
		probe.resolve(true);
		await probe.promise;
		expect(ctrl.acOpfAvailable).toBe(false);
		expect(start).not.toHaveBeenCalled();
		ctrl.probeAcOpf();
		expect(probeAcOpfWorker).toHaveBeenCalledOnce();
	});

	it('disposes active and background solves and ignores late results', async () => {
		const { app, ctrl, c } = host();
		const other = new LocalCase({
			id: 'background',
			label: 'Background',
			fileName: 'case.json',
			formulation: 'acopf',
			studyInputJson: '{}'
		});
		app.addLocal(other);
		const solve = pending<SolveResponse>();
		vi.mocked(solveAcOpfModule).mockReturnValue(solve.promise);
		ctrl.runSolve(c, null);
		ctrl.runSolve(other, null);
		await vi.waitFor(() => expect(solveAcOpfModule).toHaveBeenCalledTimes(2));
		ctrl.dispose();
		expect(vi.mocked(solveAcOpfModule).mock.calls.every((call) => call[2]!.aborted)).toBe(true);
		solve.resolve(response);
		await solve.promise;
		expect(c.solution).toBeNull();
		expect(other.solution).toBeNull();
		expect(app.error).toBeNull();
		ctrl.runSolve(c, null);
		expect(solveAcOpfModule).toHaveBeenCalledTimes(2);
	});

	it('does not start a worker after disposal while the input is loading', async () => {
		const { ctrl, c } = host();
		const input = pending<string>();
		vi.spyOn(ctrl, 'ensureStudyInputJson').mockReturnValue(input.promise);
		ctrl.runSolve(c, null);
		ctrl.dispose();
		input.resolve('canonical-instance');
		await input.promise;
		expect(solveAcOpfModule).not.toHaveBeenCalled();
	});
});

it('shares a lazy AC OPF probe across embedded and shell controls', async () => {
	const app = new AppState();
	const ctrl = new Controller(app, {
		apiBase: null,
		loadDefaultCases: false,
		acOpfWasmUrl: '/solver.wasm'
	});
	const probe = pending<boolean>();
	vi.mocked(probeAcOpfWorker).mockReturnValue(probe.promise);
	expect(probeAcOpfWorker).not.toHaveBeenCalled();
	const first = ctrl.loadAcOpf();
	const second = ctrl.loadAcOpf();
	expect(first).toBe(second);
	expect(ctrl.acOpfLoading).toBe(true);
	probe.resolve(true);
	await expect(first).resolves.toBe(true);
	expect(ctrl.acOpfLoading).toBe(false);
	await expect(ctrl.loadAcOpf()).resolves.toBe(true);
	expect(probeAcOpfWorker).toHaveBeenCalledOnce();
	ctrl.dispose();
});

it('reports a failed lazy probe and allows an explicit retry', async () => {
	const app = new AppState();
	const ctrl = new Controller(app, {
		apiBase: null,
		loadDefaultCases: false,
		acOpfWasmUrl: '/solver.wasm'
	});
	vi.mocked(probeAcOpfWorker).mockRejectedValue(new Error('network failed'));
	await expect(ctrl.loadAcOpf()).resolves.toBe(false);
	expect(ctrl.acOpfAvailable).toBe(false);
	expect(ctrl.acOpfLoading).toBe(false);
	vi.mocked(probeAcOpfWorker).mockResolvedValue(true);
	await expect(ctrl.loadAcOpf()).resolves.toBe(true);
	expect(probeAcOpfWorker).toHaveBeenCalledTimes(2);
	ctrl.dispose();
});

describe('calculationOffered for AC OPF', () => {
	function offering(acOpfWasmUrl: string | undefined) {
		const app = new AppState();
		const ctrl = new Controller(app, {
			apiBase: null,
			loadDefaultCases: false,
			acOpfWasmUrl
		});
		const c = new LocalCase({
			id: 'offer',
			label: 'Offer',
			fileName: 'case.pio.json',
			formulation: 'dcopf',
			studyInputJson: 'canonical-instance'
		});
		return { ctrl, c };
	}

	it('offers AC OPF when the asset is configured and not yet probed', () => {
		const { ctrl, c } = offering('/solver.wasm');
		expect(ctrl.acOpfAvailable).toBe(false);
		expect(ctrl.calculationOffered(c, 'acopf')).toBe(true);
		ctrl.dispose();
	});

	it('does not offer AC OPF without the asset', () => {
		const { ctrl, c } = offering(undefined);
		expect(ctrl.calculationOffered(c, 'acopf')).toBe(false);
		ctrl.dispose();
	});

	it('stops offering AC OPF after a failed probe', async () => {
		const { ctrl, c } = offering('/solver.wasm');
		vi.mocked(probeAcOpfWorker).mockResolvedValue(false);
		await expect(ctrl.loadAcOpf()).resolves.toBe(false);
		expect(ctrl.acOpfFailed).toBe(true);
		expect(ctrl.calculationOffered(c, 'acopf')).toBe(false);
		ctrl.dispose();
	});
});
