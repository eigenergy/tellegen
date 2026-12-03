import { beforeEach, describe, expect, it, vi } from 'vitest';
import {
	createStudy,
	probeAcOpfWorker,
	resolveSettings,
	solveAcOpfModule,
	solveAcOpfModuleControlled,
	solveResponseToSolution,
	type ResolvedSettings,
	type SolveResponse
} from '@tellegen/engine';
import { AppState, CaseState, LocalCase } from '../src/lib/state.svelte.js';
import { Controller } from '../src/lib/controller.svelte.js';
import type { TellegenApiClient } from '../src/lib/api.js';

vi.mock('@tellegen/engine', async (importOriginal) => ({
	...(await importOriginal<typeof import('@tellegen/engine')>()),
	createStudy: vi.fn(),
	probeAcOpfWorker: vi.fn(),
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
		response: await solveAcOpfModule(url, input, options.signal)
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
		response
	};

	it('records progress while a solve runs, and soft-limit violations after', async () => {
		const { ctrl, c } = host();
		const done = pending<SolveResponse>();
		let report: ((event: unknown) => void) | undefined;
		vi.mocked(solveAcOpfModuleControlled).mockImplementation(async (_url, _input, options) => {
			report = options?.onProgress as (event: unknown) => void;
			return { kind: 'solved', response: await done.promise };
		});
		ctrl.runSolve(c, null);
		await vi.waitFor(() => expect(report).toBeDefined());
		report!({ event: 'phase', label: 'recovery attempt 1' });
		report!({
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
		expect(c.iterations).toHaveLength(1);
		done.resolve({
			...response,
			limit_violations: [{ kind: 'thermal', branch: 7, limit: 50, value: 60, amount: 10 }]
		});
		await vi.waitFor(() => expect(c.solving).toBe(false));
		expect(c.acOpfProgress).toBeNull();
		expect(c.limitViolations).toEqual([
			{ kind: 'thermal', branch: 7, limit: 50, value: 60, amount: 10 }
		]);
		expect(c.solution?.objective).toBe(42);
	});

	it('keeps the last checkpoint when the user stops a solve, and the previous result', async () => {
		const { ctrl, c } = host();
		c.solution = solveResponseToSolution({ ...response, objective: 7 });
		c.solveBackend = 'pounce-wasi';
		c.solveMs = 123;
		c.solveDetail = '12 NLP iterations';
		let report: ((event: unknown) => void) | undefined;
		vi.mocked(solveAcOpfModuleControlled).mockImplementation(
			(_url, _input, options) =>
				new Promise((_resolve, reject) => {
					report = options?.onProgress as (event: unknown) => void;
					options?.signal?.addEventListener('abort', () =>
						reject(new DOMException('AC OPF solve cancelled', 'AbortError'))
					);
				})
		);
		ctrl.runSolve(c, null);
		await vi.waitFor(() => expect(report).toBeDefined());
		report!({ event: 'checkpoint', point });
		expect(ctrl.canCancelSettings(c)).toBe(true);
		ctrl.cancelSettings(c);
		await vi.waitFor(() => expect(c.solving).toBe(false));
		expect(c.acOpfStopped).toEqual(point);
		expect(c.solution?.objective).toBe(7);
		// The card describes the result on screen again, not a failure.
		expect([c.solveBackend, c.solveMs, c.solveDetail]).toEqual([
			'pounce-wasi',
			123,
			'12 NLP iterations'
		]);
	});

	it('clears stopped and violation notices when the calculation changes', async () => {
		const { ctrl, c } = host();
		c.acOpfStopped = point;
		c.limitViolations = [{ kind: 'thermal', branch: 1, limit: 1, value: 2, amount: 1 }];
		vi.spyOn(ctrl, 'runSolve').mockImplementation(() => {});
		ctrl.changeFormulation(c, 'dcopf');
		expect(c.acOpfStopped).toBeNull();
		expect(c.limitViolations).toBeNull();
	});

	it('keeps the solver log of a solve and of a solve its limits stopped', async () => {
		const { ctrl, c } = host();
		vi.mocked(solveAcOpfModuleControlled).mockResolvedValue({
			kind: 'solved',
			response: { ...response, solver_log: 'base solve:\nSolve_Succeeded' }
		});
		ctrl.runSolve(c, null);
		await vi.waitFor(() => expect(c.solving).toBe(false));
		expect(c.solverLog).toBe('base solve:\nSolve_Succeeded');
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
		expect(c.solverLog).toBe('stopped at its iteration limit');
		vi.spyOn(ctrl, 'runSolve').mockImplementation(() => {});
		ctrl.changeFormulation(c, 'dcopf');
		expect(c.solverLog).toBeNull();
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
			c.network = { buses: [], branches: [] } as unknown as NonNullable<typeof c.network>;
			c.solution = solveResponseToSolution({
				...response,
				lmp: [
					{ bus: 101, value: 2 },
					{ bus: 205, value: 3 }
				],
				flows: [{ branch: 88, pf: 1, loading: 0.2 }]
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
				]
			);
			expect(c.sensitivity?.values).toEqual([
				{ bus: 101, value: 0.25 },
				{ bus: 205, value: 0.5 }
			]);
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

	it.each(['unavailable', 'edited'] as const)(
		'fails closed when the case is %s',
		async (reason) => {
			const { app, ctrl, c } = host();
			if (reason === 'unavailable') ctrl.acOpfAvailable = false;
			else c.deltas = { 1: 5 };
			ctrl.runSolve(c, null);
			await vi.waitFor(() => expect(c.solving).toBe(false));
			expect(solveAcOpfModule).not.toHaveBeenCalled();
			expect(app.error).toContain(
				reason === 'unavailable' ? 'AC OPF unavailable' : 'needs the unedited case'
			);
		}
	);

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

	it('rejects save/export before attempting to create an unsupported Study', async () => {
		const { app, ctrl, c } = host();
		expect(ctrl.caseExportUnavailableReason(c)).toContain('not supported yet');
		await ctrl.saveCaseModule(c);
		expect(app.error).toContain('Saving and exporting AC OPF');
		await expect(ctrl.exportCaseAs(c, 'matpower')).resolves.toEqual([]);
		expect(createStudy).not.toHaveBeenCalled();
		c.formulation = 'dcopf';
		expect(ctrl.caseExportUnavailableReason(c)).toBeNull();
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
		const ctrl = new Controller(app, { apiBase: null, loadDefaultCases: false, acOpfWasmUrl });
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
