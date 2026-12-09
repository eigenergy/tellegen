import { beforeEach, describe, expect, it, vi } from 'vitest';
import {
	createStudy,
	probeAcOpfWorker,
	solveAcOpfModule,
	solveAcScenario,
	exportNetworkCase,
	solveResponseToSolution,
	type SolveResponse
} from '@tellegen/engine';
import { AppState, CaseState, LocalCase } from '../src/lib/state.svelte.js';
import { Controller } from '../src/lib/controller.svelte.js';
import type { TellegenApiClient } from '../src/lib/api.js';

vi.mock('@tellegen/engine', async (importOriginal) => ({
	...(await importOriginal<typeof import('@tellegen/engine')>()),
	createStudy: vi.fn(),
	probeAcOpfWorker: vi.fn(),
	solveAcScenario: vi.fn(),
	exportNetworkCase: vi.fn(),
	solveAcOpfModule: vi.fn()
}));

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

beforeEach(() => vi.resetAllMocks());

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
				],
				undefined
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

	it('requires the installed AC solver', async () => {
		const { app, ctrl, c } = host();
		ctrl.acOpfAvailable = false;
		ctrl.runSolve(c, null);
		await vi.waitFor(() => expect(c.solving).toBe(false));
		expect(solveAcOpfModule).not.toHaveBeenCalled();
		expect(app.error).toContain('AC OPF unavailable');
	});
	it('solves edited demand and ratings directly and keeps the original baseline', async () => {
		const { ctrl, c } = host();
		c.deltas = { 1: 5 };
		c.ratings = { 3: 2 };
		vi.mocked(solveAcScenario).mockResolvedValue({
			response,
			moduleJson: 'edited network'
		});
		vi.mocked(solveAcOpfModule).mockResolvedValue({
			...response,
			objective: 30
		});
		ctrl.runSolve(c, null);
		await vi.waitFor(() => expect(c.solving).toBe(false));
		expect(solveAcScenario).toHaveBeenCalledWith(
			expect.any(String),
			'canonical-instance',
			{ deltas: { 1: 5 }, rates: { 3: 2 } },
			expect.objectContaining({ calculation: 'acopf' }),
			expect.any(AbortSignal)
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
