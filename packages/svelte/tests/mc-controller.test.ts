import { describe, expect, it, vi } from 'vitest';
import {
	summarizeMcPfResult,
	DEFAULT_MC_PF_OPTIONS,
	type AppliedMcGeoCase,
	type BrowserMcInput,
	type BrowserMcPfSession,
	type DistGraph,
	type IngestedDistCase,
	type McLoadBranchState,
	type McPfDetail,
	type McPfResult,
	type McPfSummary,
	type McStudySnapshot
} from '@tellegen/engine';
import { AppState, MulticonductorCase } from '../src/lib/state.svelte.js';
import { Controller } from '../src/lib/controller.svelte.js';
import { createTellegenWebMcpAdapter } from '../src/lib/webmcp.js';
import { createApiClient } from '../src/lib/api.js';
import { buildDiagramView, buildGeographicView } from '../src/lib/multiconductor.js';

const graph: DistGraph = {
	buses: ['source', 'load'].map((id, i) => ({
		id,
		terminals: ['1', 'n'],
		grounded: ['n'],
		xy: [1000 + i * 50, 2000 + i * 20],
		load_kw: i * 10,
		gen_kw: 0,
		has_source: i === 0
	})),
	edges: [
		{
			id: 'line',
			kind: 'line',
			from: 'source',
			to: 'load',
			conductors: [['1', '1']],
			closed: true,
			n_phases: 1
		}
	]
};
const result: McPfResult = {
	converged: true,
	voltage_valid: true,
	min_voltage_pu: 0.98,
	max_voltage_pu: 1,
	voltage_violations: [],
	iterations: 3,
	factorization_count: 1,
	matrix_dimension: 2,
	matrix_nonzeros: 4,
	voltage_change: 1e-9,
	physical_kcl_residual: 1e-10,
	scaled_kcl_residual: 1e-11,
	terminals: [
		{
			bus: 'load',
			terminal: '1',
			voltage: { re: 230, im: 5 },
			current_into_network: { re: 5, im: 1 },
			power_into_network: { re: 1155, im: -205 }
		}
	],
	element_ports: [],
	source_reactions: []
};
const summary = summarizeMcPfResult(result);
/** The summary a live session reports after its `solve`-th solve. */
const live = (solve: number, patch: Partial<McPfSummary> = {}): McPfSummary => ({
	...summarizeMcPfResult(result, solve),
	...patch
});
function payload(input = 'input'): IngestedDistCase {
	return {
		module_json: input,
		mc_pf_enabled: true,
		mc_pf_supported: true,
		mc_pf_unavailable_reason: null,
		name: 'feeder',
		model: 'multiconductor',
		graph,
		coords_kind: 'planar',
		coords_space: 'diagram',
		has_coords: true,
		placed_buses: 2,
		n_bus: 2,
		n_edge: 1,
		n_line: 1,
		n_switch: 0,
		n_transformer: 0,
		n_load: 1,
		n_generator: 0,
		n_ibr: 0,
		n_source: 1,
		n_shunt: 0,
		load_kw: 10,
		gen_kw: 0,
		base_frequency: 60,
		diagnostics: []
	};
}
function host(metadata: Partial<IngestedDistCase> = {}) {
	const app = new AppState();
	const solve = vi.fn(async () => result);
	const apply = vi.fn(async (): Promise<AppliedMcGeoCase> => ({
		...payload('with-geo'),
		report: {
			matched_buses: 2,
			matched_branches: 1,
			unmatched_features: 0,
			notes: []
		}
	}));
	const ctrl = new Controller(app, {
		mcTransport: { solveMcModule: solve, applyMcGeo: apply }
	});
	vi.spyOn(app, 'requestFrame').mockResolvedValue();
	const c = new MulticonductorCase({
		id: 'mc',
		label: 'Feeder',
		fileName: 'private.json',
		summary: { ...payload(), ...metadata },
		graph,
		coordsKind: 'planar',
		view: buildDiagramView(graph)
	});
	app.addMulti(c);
	return { app, ctrl, c, solve, apply };
}

function hosted() {
	const { app, ctrl, c: local, solve } = host();
	const summary = {
		id: 'feeder',
		name: 'Hosted feeder',
		model: 'multiconductor' as const,
		distribution: {
			pf_options: {
				voltage_envelope: false,
				max_iterations: 500,
				tolerance: 1e-7,
				absolute_kcl_tolerance: 1e-5
			}
		},
		n_bus: 2,
		n_branch: 1,
		n_gen: 0
	};
	const getCases = vi.fn(async () => [summary]);
	const getCaseModuleJson = vi.fn(async () => 'hosted-input');
	const ingest = vi.fn(async () => payload('hosted-input'));
	const getNetwork = vi.fn(async () => {
		throw new Error('Distribution must not fetch balanced endpoints');
	});
	ctrl.api = {
		...createApiClient(),
		getCases,
		getCaseModuleJson,
		getNetwork,
		getComputeStatus: async () => ({ enabled: false })
	};
	ctrl.mcTransport.ingestDistCaseBytes = ingest;
	return {
		app,
		ctrl,
		local,
		solve,
		summary,
		getCases,
		getCaseModuleJson,
		ingest,
		getNetwork
	};
}

describe('hosted distribution catalogue', () => {
	it.each(['fetch', 'ingest'])(
		'revokes a tool selection during %s and discards late results',
		async (phase) => {
			const { app, ctrl, local, summary, ingest } = hosted();
			app.hostedDistributionCases = [summary];
			const grant = new AbortController();
			const input = { free: vi.fn(), moduleJson: vi.fn() } as unknown as BrowserMcInput;
			let proceed!: () => void;
			const delayed = new Promise<void>((resolve) => {
				proceed = resolve;
			});
			let request: AbortSignal | undefined;
			ctrl.api!.getCaseModuleJson = async (_, signal) => {
				request = signal;
				if (phase === 'fetch') await delayed;
				return 'hosted-input';
			};
			ingest.mockImplementation(async () => {
				await delayed;
				return { ...payload(), module_json: undefined, input_retained: true, input };
			});
			const cases = createTellegenWebMcpAdapter(ctrl).cases!;
			const pending = cases.selectCase({ caseId: summary.id }, grant.signal);
			await vi.waitFor(() =>
				expect(phase === 'fetch' ? request : ingest.mock.calls[0]).toBeDefined()
			);
			expect(ctrl.loadingHostedDistribution).toBe(summary.id);
			grant.abort();
			expect(request?.aborted).toBe(true);
			expect(ctrl.loadingHostedDistribution).toBeNull();
			proceed();
			await expect(pending).rejects.toMatchObject({ name: 'AbortError' });
			expect(ingest).toHaveBeenCalledTimes(phase === 'fetch' ? 0 : 1);
			expect(input.free).toHaveBeenCalledTimes(phase === 'fetch' ? 0 : 1);
			expect(app.activeMulti).toBe(local);
			expect(app.multiCases).toEqual([local]);
			expect(app.error).toBeNull();
			expect(app.errorRetry).toBeNull();
		}
	);

	it('does not clear a newer hosted load when an aborted request settles late', async () => {
		const { app, ctrl, local, summary, getCaseModuleJson } = hosted();
		app.hostedDistributionCases = [summary, { ...summary, id: 'other' }];
		let first!: (text: string) => void;
		let next!: (text: string) => void;
		getCaseModuleJson
			.mockImplementationOnce(
				() =>
					new Promise((resolve) => {
						first = resolve;
					})
			)
			.mockImplementationOnce(
				() =>
					new Promise((resolve) => {
						next = resolve;
					})
			);
		const grant = new AbortController();
		const obsolete = ctrl.activateHostedDistribution(summary.id, grant.signal);
		grant.abort();
		const current = ctrl.activateHostedDistribution('other');
		first('old');
		await obsolete;
		expect(ctrl.loadingHostedDistribution).toBe('other');
		expect(app.activeMulti).toBe(local);
		next('new');
		await current;
		expect(app.activeMulti?.id).toBe('other');
		expect(ctrl.loadingHostedDistribution).toBeNull();
	});

	it('opens a distribution-only catalogue and calculates through the existing browser path', async () => {
		const { app, ctrl, solve, getCaseModuleJson, ingest, getNetwork } = hosted();
		await ctrl.load();
		expect(app.cases).toHaveLength(0);
		expect(app.activeMulti).toMatchObject({
			id: 'feeder',
			label: 'Hosted feeder',
			hosted: true,
			mcInput: 'hosted-input'
		});
		expect(ingest).toHaveBeenCalledWith(new TextEncoder().encode('hosted-input'), 'pio', {
			retain: true
		});
		expect(app.activeMulti?.mcOptions).toMatchObject({
			voltage_envelope: false,
			max_iterations: 500,
			tolerance: 1e-7,
			absolute_kcl_tolerance: 1e-5
		});
		expect(getNetwork).not.toHaveBeenCalled();
		expect(solve).not.toHaveBeenCalled();
		const feeder = app.activeMulti!;
		await ctrl.solveMultiCase(feeder);
		expect(feeder.result).toEqual(summary);
		expect(solve).toHaveBeenLastCalledWith(
			'hosted-input',
			{
				...DEFAULT_MC_PF_OPTIONS,
				voltage_envelope: false,
				max_iterations: 500,
				tolerance: 1e-7,
				absolute_kcl_tolerance: 1e-5
			},
			expect.any(AbortSignal)
		);
		await ctrl.solveMultiCase(feeder, { max_iterations: 600 });
		expect(feeder.mcOptions).toMatchObject({
			voltage_envelope: false,
			max_iterations: 600
		});
		await ctrl.solveMultiCase(feeder);
		expect(solve).toHaveBeenLastCalledWith(
			'hosted-input',
			feeder.mcOptions,
			expect.any(AbortSignal)
		);
		await ctrl.activateHostedDistribution('feeder');
		expect(app.activeMulti).toBe(feeder);
		expect(getCaseModuleJson).toHaveBeenCalledTimes(1);
	});

	it('removes hosted feeders from the browser and restores them without duplicating local cases', async () => {
		const { app, ctrl, local } = hosted();
		await ctrl.load();
		await ctrl.removeMultiCase(app.activeMulti!);
		expect(app.hostedDistributionCases).toHaveLength(0);
		expect(ctrl.hiddenDefaults.has('feeder')).toBe(true);
		expect(app.multiCases).toEqual([local]);
		ctrl.restoreDefaultCases();
		await ctrl.load();
		expect(app.multiCases).toHaveLength(2);
		expect(app.multiCases.filter((c) => c.hosted)).toHaveLength(1);
		expect(app.multiCases).toContain(local);
		await ctrl.load();
		expect(app.multiCases).toHaveLength(2);
	});

	it('does not steal selection after another case is selected during ingestion', async () => {
		const { app, ctrl, local, summary, ingest } = hosted();
		app.hostedDistributionCases = [summary];
		let complete!: (value: IngestedDistCase) => void;
		ingest.mockImplementation(
			() =>
				new Promise((resolve) => {
					complete = resolve;
				})
		);
		const pending = ctrl.activateHostedDistribution(summary.id);
		await vi.waitFor(() => expect(ingest).toHaveBeenCalled());
		ctrl.activateMulti(local);
		expect(ctrl.loadingHostedDistribution).toBeNull();
		const input = { free: vi.fn(), moduleJson: vi.fn() } as unknown as BrowserMcInput;
		complete({ ...payload(), module_json: undefined, input_retained: true, input });
		await pending;
		expect(input.free).toHaveBeenCalledOnce();
		expect(app.activeMulti).toBe(local);
		expect(app.multiCases).toEqual([local]);
		expect(app.error).toBeNull();
	});

	it('keeps unavailable entries visible and reports browser ingestion failures with retry', async () => {
		const { app, ctrl, summary, getCases, ingest, getCaseModuleJson } = hosted();
		getCases.mockResolvedValue([
			{ ...summary, unavailable_reason: 'Missing file' } as typeof summary
		]);
		await ctrl.load();
		expect(app.hostedDistributionCases[0].unavailable_reason).toBe('Missing file');
		expect(getCaseModuleJson).not.toHaveBeenCalled();
		app.hostedDistributionCases = [summary];
		ingest.mockRejectedValueOnce(new Error('Cannot parse module'));
		await ctrl.activateHostedDistribution(summary.id);
		expect(app.error).toContain('Cannot parse module');
		expect(app.errorRetry).toBeTypeOf('function');
		await app.errorRetry!();
		expect(app.activeMulti?.id).toBe(summary.id);
	});

	it('discards an in-flight hosted ingest when its controller is disposed', async () => {
		const { app, ctrl, local, summary, ingest, getCaseModuleJson } = hosted();
		app.hostedDistributionCases = [summary];
		let complete!: (value: IngestedDistCase) => void;
		ingest.mockImplementation(
			() =>
				new Promise((resolve) => {
					complete = resolve;
				})
		);
		const pending = ctrl.activateHostedDistribution(summary.id);
		await vi.waitFor(() => expect(ingest).toHaveBeenCalled());
		ctrl.dispose();
		const input = { free: vi.fn(), moduleJson: vi.fn() } as unknown as BrowserMcInput;
		complete({ ...payload(), module_json: undefined, input_retained: true, input });
		await pending;
		expect(input.free).toHaveBeenCalledOnce();
		expect(app.multiCases).toEqual([local]);
		expect(ctrl.loadingHostedDistribution).toBeNull();
		expect(app.error).toBeNull();
		await ctrl.activateHostedDistribution(summary.id);
		expect(getCaseModuleJson).toHaveBeenCalledTimes(1);
	});

	it('releases retained hosted inputs when the catalogue reloads', async () => {
		const { app, ctrl, ingest } = hosted();
		const first = { free: vi.fn(), moduleJson: vi.fn() } as unknown as BrowserMcInput;
		const second = { free: vi.fn(), moduleJson: vi.fn() } as unknown as BrowserMcInput;
		ingest.mockResolvedValueOnce({
			...payload(),
			module_json: undefined,
			input: first,
			input_retained: true
		});
		await ctrl.load();
		expect(app.activeMulti?.mcInput).toBe(first);
		expect(first.free).not.toHaveBeenCalled();
		ingest.mockResolvedValueOnce({
			...payload(),
			module_json: undefined,
			input: second,
			input_retained: true
		});
		ctrl.restoreDefaultCases();
		await ctrl.load();
		expect(first.free).toHaveBeenCalledOnce();
		expect(app.activeMulti?.mcInput).toBe(second);
		ctrl.dispose();
		expect(second.free).toHaveBeenCalledOnce();
	});

	it('reports a missing backend without starting a hosted request', async () => {
		const { app, ctrl, local, summary, ingest, getCaseModuleJson } = hosted();
		app.hostedDistributionCases = [summary];
		ctrl.api = null;
		await ctrl.activateHostedDistribution(summary.id);
		expect(app.error).toBe('Hosted feeder needs the tellegen server');
		expect(app.multiCases).toEqual([local]);
		expect(getCaseModuleJson).not.toHaveBeenCalled();
		expect(ingest).not.toHaveBeenCalled();
	});
});
describe('multiconductor calculation and coordinates', () => {
	it('restores saved results once without moving the camera or changing display mode', async () => {
		const { app, ctrl } = host();
		const ingest = vi.fn(async () => payload());
		ctrl.mcTransport.ingestDistCaseBytes = ingest;
		const frame = vi.spyOn(app, 'requestFrame');
		const before = app.multiCases.length;
		const mode = app.displayMode;
		const saved: McStudySnapshot = {
			schema: 'tellegen-mc-pf-study',
			version: 1,
			id: 'saved-restore',
			title: 'Saved feeder',
			formulation: 'mc_ac_pf',
			input_module: 'input',
			solution_module: 'solution',
			options: {},
			result
		};
		const first = await ctrl.restoreMultiSnapshot(saved);
		const second = await ctrl.restoreMultiSnapshot(saved);
		expect(second).toBe(first);
		expect(app.multiCases).toHaveLength(before + 1);
		expect(ingest).toHaveBeenCalledTimes(1);
		expect(ingest).toHaveBeenCalledWith(new TextEncoder().encode('input'), 'pio', { retain: true });
		expect(frame).not.toHaveBeenCalled();
		expect(app.displayMode).toBe(mode);
		expect(app.activeMulti).toBe(first);
		expect(first.mcFullResult).toBe(result);
		expect(first.mcSnapshot).toBe(saved);
		ctrl.dispose();
	});

	it('retains a fixed-point session and automatically warm-solves load edits', async () => {
		vi.useFakeTimers();
		try {
			const { ctrl, c, solve } = host();
			const loads: McLoadBranchState[] = [
				{
					load: 'customer',
					bus: 'load',
					branch: 0,
					p_w: 10_000,
					q_var: 2_000,
					base_p_w: 10_000,
					base_q_var: 2_000
				}
			];
			const edited = live(2, { iterations: 1 });
			const editedFull = { ...result, iterations: 1 };
			const snapshot = (value: McPfResult): McStudySnapshot => ({
				schema: 'tellegen-mc-pf-study',
				version: 1,
				id: 'live',
				title: 'Feeder',
				formulation: 'mc_ac_pf',
				input_module: 'edited-input',
				solution_module: 'solution',
				options: {},
				result: value
			});
			const replaceLoadPowers = vi.fn(async () => edited);
			const page = (solve_count: number): McPfDetail => ({
				solve_count,
				terminals: result.terminals,
				element_ports: [],
				element_port_total: 0
			});
			const detail = vi.fn(async () => page(2));
			const session = {
				initialSummary: live(1),
				lastTiming: {
					engine_ms: 3,
					round_trip_ms: 4,
					parse_ms: 0.1,
					payload_chars: 600
				},
				result: vi.fn(async () => result),
				loadBranches: vi.fn(async () => loads),
				replaceLoadPowers,
				detail,
				input: vi.fn(async () => 'edited-input'),
				snapshot: vi.fn(async () =>
					snapshot(replaceLoadPowers.mock.calls.length ? editedFull : result)
				),
				free: vi.fn()
			} as unknown as BrowserMcPfSession;
			ctrl.mcTransport.createMcPfSession = vi.fn(async () => session);

			await ctrl.solveMultiCase(c);
			expect(solve).not.toHaveBeenCalled();
			expect(c.mcSession).toBe(session);
			expect(c.mcLoadBranches).toEqual(loads);
			// The session's own summary is the result; nothing else is fetched.
			expect(c.result).toEqual(live(1));
			expect(session.result).not.toHaveBeenCalled();

			ctrl.queueMultiLoadPower(c, 'customer', 0, 11_000, 2_100);
			await vi.advanceTimersByTimeAsync(200);
			expect(replaceLoadPowers).toHaveBeenCalledWith([
				{ load: 'customer', branch: 0, p_w: 11_000, q_var: 2_100 }
			]);
			expect(c.result).toEqual(edited);
			// One round trip per edit: the queued state already holds the
			// confirmed branch powers, so they are not fetched again.
			expect(session.loadBranches).toHaveBeenCalledTimes(1);
			expect(c.mcLoadBranches[0]).toMatchObject({ p_w: 11_000, q_var: 2_100 });
			expect(session.result).not.toHaveBeenCalled();
			expect(c.mcTiming).toMatchObject({ engine_ms: 3, payload_chars: 600 });
			expect(c.mcInput).toBe('input');
			expect(c.mcSnapshot).toBeNull();
			expect(session.snapshot).not.toHaveBeenCalled();
			// Detail pages come from the session and must describe this solve.
			expect(await ctrl.multiResultDetail(c, { bus: 'load' })).toEqual(page(2));
			expect(detail).toHaveBeenCalledWith({ bus: 'load' });
			detail.mockResolvedValueOnce(page(1));
			expect(await ctrl.multiResultDetail(c, { bus: 'load' })).toBeNull();
			expect(await ctrl.snapshotMultiCase(c)).toEqual(snapshot(editedFull));
			expect(c.mcSnapshot).toEqual(snapshot(editedFull));
			expect(c.solving).toBe(false);
		} finally {
			vi.useRealTimers();
		}
	});

	it('releases the edit flags when a fresh solve replaces the session mid-flush', async () => {
		vi.useFakeTimers();
		try {
			const { ctrl, c } = host();
			const loads: McLoadBranchState[] = [
				{
					load: 'customer',
					bus: 'load',
					branch: 0,
					p_w: 10_000,
					q_var: 2_000,
					base_p_w: 10_000,
					base_q_var: 2_000
				}
			];
			let finishReplace!: (value: McPfSummary) => void;
			const first = {
				initialSummary: live(1),
				result: vi.fn(async () => result),
				loadBranches: vi.fn(async () => loads),
				replaceLoadPowers: vi.fn(
					() => new Promise<McPfSummary>((resolve) => (finishReplace = resolve))
				),
				input: vi.fn(async () => 'input'),
				snapshot: vi.fn(),
				free: vi.fn()
			} as unknown as BrowserMcPfSession;
			const second = {
				initialSummary: live(1),
				result: vi.fn(async () => result),
				loadBranches: vi.fn(async () => loads),
				replaceLoadPowers: vi.fn(async () => live(2, { iterations: 2 })),
				input: vi.fn(async () => 'input'),
				snapshot: vi.fn(),
				free: vi.fn()
			} as unknown as BrowserMcPfSession;
			let finishCreate!: (value: BrowserMcPfSession) => void;
			const create = vi
				.fn<() => Promise<BrowserMcPfSession>>()
				.mockResolvedValueOnce(first)
				.mockImplementationOnce(
					() => new Promise<BrowserMcPfSession>((resolve) => (finishCreate = resolve))
				);
			ctrl.mcTransport.createMcPfSession = create;

			await ctrl.solveMultiCase(c);
			expect(c.mcSession).toBe(first);

			// An explicit re-solve is in flight while the user edits a load
			// against the retained session.
			const resolve = ctrl.solveMultiCase(c);
			ctrl.queueMultiLoadPower(c, 'customer', 0, 11_000, 2_100);
			await vi.advanceTimersByTimeAsync(200);
			expect(first.replaceLoadPowers).toHaveBeenCalledTimes(1);
			expect(c.mcEditRunning).toBe(true);

			// The solve finishes first and installs a new session; the stale
			// flush then completes against the replaced one.
			finishCreate(second);
			await resolve;
			expect(c.mcSession).toBe(second);
			finishReplace(live(2));
			await vi.advanceTimersByTimeAsync(0);
			expect(c.mcEditRunning).toBe(false);
			expect(c.solving).toBe(false);

			// Later edits still reach the live session.
			ctrl.queueMultiLoadPower(c, 'customer', 0, 12_000, 2_100);
			await vi.advanceTimersByTimeAsync(200);
			expect(second.replaceLoadPowers).toHaveBeenCalledWith([
				{ load: 'customer', branch: 0, p_w: 12_000, q_var: 2_100 }
			]);
			expect(c.mcEditRunning).toBe(false);
			expect(c.solving).toBe(false);
		} finally {
			vi.useRealTimers();
		}
	});

	it('drops a session that stops answering and offers a full re-solve', async () => {
		vi.useFakeTimers();
		try {
			const { ctrl, c, app } = host();
			const loads: McLoadBranchState[] = [
				{
					load: 'customer',
					bus: 'load',
					branch: 0,
					p_w: 10_000,
					q_var: 2_000,
					base_p_w: 10_000,
					base_q_var: 2_000
				}
			];
			const dead = new Error('engine worker failed');
			let alive = true;
			const session = {
				initialSummary: live(1),
				result: vi.fn(async () => result),
				loadBranches: vi.fn(async () => {
					if (!alive) throw dead;
					return loads;
				}),
				replaceLoadPowers: vi.fn(async () => {
					alive = false;
					throw dead;
				}),
				input: vi.fn(async () => 'input'),
				snapshot: vi.fn(),
				free: vi.fn()
			} as unknown as BrowserMcPfSession;
			ctrl.mcTransport.createMcPfSession = vi.fn(async () => session);

			await ctrl.solveMultiCase(c);
			ctrl.queueMultiLoadPower(c, 'customer', 0, 11_000, 2_100);
			await vi.advanceTimersByTimeAsync(200);
			expect(app.error).toBe('engine worker failed');
			expect(c.mcSession).toBeNull();
			expect(session.free).toHaveBeenCalled();
			expect(c.mcEditRunning).toBe(false);
			expect(c.solving).toBe(false);
			expect(app.errorRetry).not.toBeNull();
		} finally {
			vi.useRealTimers();
		}
	});

	it('detects solve scope on load without preparing until the context-sensitive action is run', async () => {
		const exclusions = [
			{
				buses: ['unpowered'],
				equipment: [{ kind: 'load', name: 'unsupplied' }]
			}
		];
		const { ctrl, c, solve } = host({
			mc_excluded_islands: exclusions,
			mc_energized_only: false
		});
		const scope = c.mcPreparedScope;
		const prepare = vi.fn(async () => ({
			module_json: 'full-with-selection',
			network_scope: scope,
			excluded_islands: exclusions
		}));
		ctrl.mcTransport.prepareMcEnergizedNetwork = prepare;
		expect(c.mcSolveLabel).toBe('Solve energized network');
		expect(c.mcEnergizedOnly).toBe(false);
		expect(c.mcInput).toBe('input');
		expect(c.mcPreparedScope?.excluded_load_count).toBe(1);
		expect(solve).not.toHaveBeenCalled();
		expect(prepare).not.toHaveBeenCalled();
		// Import-time detection must not silently alter the generic solver API.
		solve.mockRejectedValueOnce(new Error('island has no voltage source'));
		await expect(ctrl.solveMultiCase(c)).rejects.toThrow('island has no voltage source');
		expect(prepare).not.toHaveBeenCalled();
		expect(c.mcEnergizedOnly).toBe(false);
		c.mcOptions.max_iterations = 500;
		await ctrl.solveMultiCase(c, c.mcOptions, undefined, c.mcRequiresEnergizedSolve);
		expect(prepare).toHaveBeenCalledWith('input');
		expect(solve).toHaveBeenCalledWith(
			'full-with-selection',
			{ ...DEFAULT_MC_PF_OPTIONS, max_iterations: 500 },
			expect.any(AbortSignal)
		);
		expect(c.mcEnergizedOnly).toBe(true);
		ctrl.dispose();
	});

	it('keeps explicit island selection and the full graph across a failed solve and retry', async () => {
		const { ctrl, c, solve } = host();
		const originalGraph = c.graph;
		const exclusions = [
			{
				buses: ['unpowered'],
				equipment: [{ kind: 'load', name: 'unsupplied' }]
			}
		];
		const scope = {
			excluded_island_count: 1,
			excluded_bus_count: 1,
			excluded_equipment_count: 1,
			excluded_load_count: 1
		};
		const prepare = vi.fn().mockResolvedValue({
			module_json: 'full-with-selection',
			network_scope: scope,
			excluded_islands: exclusions
		});
		ctrl.mcTransport.prepareMcEnergizedNetwork = prepare;
		await ctrl.solveMultiCase(c);
		expect(prepare).not.toHaveBeenCalled();
		const previous = c.result;
		const completed = c.mcCompletedSolveSeq;
		expect(completed).toBeGreaterThan(0);
		solve.mockRejectedValueOnce(new Error('did not converge'));
		await expect(ctrl.solveMultiCase(c, {}, undefined, true)).rejects.toThrow('did not converge');
		expect(c.mcCompletedSolveSeq).toBe(completed);
		expect(c.graph).toBe(originalGraph);
		expect(c.result).toBe(previous);
		expect(c.mcExcludedIslands).toEqual(exclusions);
		expect(c.mcEnergizedOnly).toBe(true);
		expect(c.mcOptions).toEqual(DEFAULT_MC_PF_OPTIONS);
		solve.mockResolvedValueOnce({
			...result,
			network_scope: scope,
			excluded_islands: exclusions
		});
		await ctrl.solveMultiCase(c);
		expect(solve).toHaveBeenLastCalledWith(
			'full-with-selection',
			DEFAULT_MC_PF_OPTIONS,
			expect.any(AbortSignal)
		);
		expect(c.mcInput).toBe('full-with-selection');
		expect(c.graph).toBe(originalGraph);
		expect(c.result?.network_scope).toEqual(scope);
		ctrl.dispose();
	});

	it('persists selected settings across retries while failed runs retain the previous result', async () => {
		const { ctrl, c, solve } = host();
		await ctrl.solveMultiCase(c, { v_min_pu: 0.7, max_iterations: 150 });
		const previous = c.result;
		solve.mockRejectedValueOnce(new Error('did not converge'));
		await expect(ctrl.solveMultiCase(c, { damping: 0.5 })).rejects.toThrow('did not converge');
		expect(c.result).toBe(previous);
		expect(c.mcOptions).toMatchObject({
			v_min_pu: 0.7,
			damping: 0.5,
			max_iterations: 150
		});
		await ctrl.solveMultiCase(c);
		expect(solve).toHaveBeenLastCalledWith('input', c.mcOptions, expect.any(AbortSignal));
		const count = solve.mock.calls.length;
		await expect(ctrl.solveMultiCase(c, { v_min_pu: 0.2 })).rejects.toThrow('Vlow');
		expect(solve.mock.calls.length).toBe(count);
		expect(c.mcOptions.v_min_pu).toBe(0.7);
		ctrl.dispose();
	});

	it('an unavailable case rejects a solve without changing its selected settings', async () => {
		const { ctrl, c, solve } = host({
			mc_pf_supported: false,
			mc_pf_unavailable_reason: 'unsupported equipment'
		});
		const revision = c.settings.revision;
		await expect(ctrl.solveMultiCase(c, { damping: 0.5 })).rejects.toThrow('unsupported equipment');
		expect(solve).not.toHaveBeenCalled();
		expect(c.mcOptions).toEqual(DEFAULT_MC_PF_OPTIONS);
		expect(c.settings.revision).toBe(revision);
		ctrl.dispose();
	});

	it('refuses a full-network solve once the retained input carries the island selection', async () => {
		const exclusions = [
			{ buses: ['unpowered'], equipment: [{ kind: 'load', name: 'unsupplied' }] }
		];
		const { ctrl, c, solve } = host({ mc_excluded_islands: exclusions });
		ctrl.mcTransport.prepareMcEnergizedNetwork = vi.fn(async () => ({
			module_json: 'full-with-selection',
			network_scope: c.mcPreparedScope,
			excluded_islands: exclusions
		}));
		await ctrl.solveMultiCase(c, c.mcOptions, undefined, true);
		expect(c.mcInput).toBe('full-with-selection');
		const count = solve.mock.calls.length;
		await expect(ctrl.solveMultiCase(c, {}, undefined, false)).rejects.toThrow(
			'Already energized only'
		);
		expect(solve.mock.calls.length).toBe(count);
		expect(c.mcEnergizedOnly).toBe(true);
		ctrl.dispose();
	});

	it('an imported input that carries the selection cannot be solved as the full network', async () => {
		const { ctrl, c, solve } = host({ mc_energized_only: true });
		await expect(ctrl.solveMultiCase(c, {}, undefined, false)).rejects.toThrow(
			'Already energized only'
		);
		expect(solve).not.toHaveBeenCalled();
		ctrl.dispose();
	});

	it('records terminal results and rejects concurrent work', async () => {
		const { ctrl, c, solve } = host();
		const pending = ctrl.solveMultiCase(c, { tolerance: 1e-8 });
		await expect(ctrl.solveMultiCase(c)).rejects.toThrow('Already running');
		expect(await pending).toEqual(summary);
		expect(solve).toHaveBeenCalledWith(
			'input',
			{ ...DEFAULT_MC_PF_OPTIONS, tolerance: 1e-8 },
			expect.any(AbortSignal)
		);
		// Without a session the full result is kept for on-demand detail.
		expect(c.result).toEqual(summary);
		expect(c.mcFullResult).toBe(result);
		expect(await ctrl.multiResultDetail(c, { bus: 'load' })).toMatchObject({
			terminals: result.terminals,
			element_port_total: 0
		});
		expect(c.revisionGeneration).toBe(1);
		expect(c.solving).toBe(false);
	});
	it('rejects unsupported retained physics before calling the engine', async () => {
		const { app, ctrl, c, solve } = host();
		c.summary = {
			...payload(),
			mc_pf_unavailable_reason: 'Unsupported load model'
		};
		await expect(ctrl.solveMultiCase(c)).rejects.toThrow('Unsupported load model');
		expect(solve).not.toHaveBeenCalled();
		expect(app.error).toBe('Unsupported load model');
	});
	it('keeps prior results without notices on intentional cancellation', async () => {
		const { app, ctrl, c, solve } = host();
		c.result = summary;
		let finish!: (r: McPfResult) => void;
		solve.mockImplementationOnce(
			() =>
				new Promise((resolve) => {
					finish = resolve;
				})
		);
		const abort = new AbortController();
		const pending = ctrl.solveMultiCase(c, {}, abort.signal);
		abort.abort();
		finish({ ...result, iterations: 6 });
		await expect(pending).rejects.toMatchObject({ name: 'AbortError' });
		expect(c.result).toEqual(summary);
		expect(c.solving).toBe(false);
		expect(app.error).toBeNull();
	});
	it('solves from the module the engine kept and frees each replaced one', async () => {
		const { app, ctrl, solve, apply } = host();
		const kept = (text: string) =>
			({ free: vi.fn(), moduleJson: vi.fn(async () => text) }) as unknown as BrowserMcInput;
		const imported = kept('imported-ir');
		const edited = kept('edited-ir');
		const c = new MulticonductorCase({
			id: 'kept',
			label: 'City',
			fileName: 'city.bmopf.json',
			summary: { ...payload(), module_json: undefined, input_retained: true },
			input: imported,
			graph,
			coordsKind: 'planar',
			view: buildDiagramView(graph)
		});
		app.addMulti(c);
		expect(c.mcPfSupported).toBe(true);
		const session = {
			initialSummary: live(1),
			loadBranches: vi.fn(async () => []),
			input: vi.fn(async () => edited),
			snapshot: vi.fn(),
			free: vi.fn()
		} as unknown as BrowserMcPfSession;
		const create = vi.fn(async () => session);
		ctrl.mcTransport.createMcPfSession = create;

		await ctrl.solveMultiCase(c);
		// The handle itself reaches the engine; no IR text is written.
		expect(create).toHaveBeenCalledWith(imported, DEFAULT_MC_PF_OPTIONS, expect.any(AbortSignal));
		expect(imported.moduleJson).not.toHaveBeenCalled();
		expect(solve).not.toHaveBeenCalled();

		// A second solve starts from the session's edited input, kept in the
		// engine, which then replaces the imported module.
		await ctrl.solveMultiCase(c);
		expect(create).toHaveBeenLastCalledWith(edited, DEFAULT_MC_PF_OPTIONS, expect.any(AbortSignal));
		expect(c.mcInput).toBe(edited);
		expect(imported.free).toHaveBeenCalledTimes(1);
		expect(edited.free).not.toHaveBeenCalled();

		// Coordinates attach to IR text: the kept module is written once and
		// released when the text replaces it.
		app.activeMultiId = c.id;
		session.snapshot = vi.fn(async () => {
			throw new Error('snapshots are not under test');
		});
		c.result = null;
		await ctrl.applyMultiGeoLayers(c, [{ name: 'coords', layer: 'layer', diagnostics: [] }]);
		expect(apply).toHaveBeenCalledWith('edited-ir', 'layer');
		expect(edited.free).toHaveBeenCalledTimes(1);
		expect(c.mcInput).toBe('with-geo');

		const removed = kept('removed-ir');
		c.mcInput = removed;
		await ctrl.removeMultiCase(c);
		expect(removed.free).toHaveBeenCalledTimes(1);
		expect(c.mcInput).toBeNull();
	});
	it('keeps energized preparation in the engine across success, failure and cancellation', async () => {
		const { ctrl, c } = host();
		const kept = () => ({ free: vi.fn(), moduleJson: vi.fn() }) as unknown as BrowserMcInput;
		const original = kept();
		const selected = kept();
		const edited = kept();
		const failedSelection = kept();
		const cancelledSelection = kept();
		c.mcInput = original;
		const session = {
			initialSummary: live(1),
			loadBranches: vi.fn(async () => []),
			input: vi.fn(async () => edited),
			free: vi.fn()
		} as unknown as BrowserMcPfSession;
		const create = vi
			.fn()
			.mockResolvedValueOnce(session)
			.mockRejectedValueOnce(new Error('solve failed'));
		ctrl.mcTransport.createMcPfSession = create;
		const prepare = vi
			.fn()
			.mockResolvedValueOnce({ input: selected, network_scope: null, excluded_islands: [] })
			.mockResolvedValueOnce({ input: failedSelection, network_scope: null, excluded_islands: [] });
		ctrl.mcTransport.prepareMcEnergizedNetwork = prepare;
		await ctrl.solveMultiCase(c, {}, undefined, true);
		expect(prepare).toHaveBeenCalledWith(original);
		expect(create).toHaveBeenCalledWith(selected, DEFAULT_MC_PF_OPTIONS, expect.any(AbortSignal));
		expect(original.free).toHaveBeenCalledOnce();
		expect(c.mcInput).toBe(selected);
		const accepted = c.result;
		await expect(ctrl.solveMultiCase(c)).rejects.toThrow('solve failed');
		expect(prepare).toHaveBeenLastCalledWith(edited);
		expect(edited.free).toHaveBeenCalledOnce();
		expect(failedSelection.free).toHaveBeenCalledOnce();
		expect(selected.free).not.toHaveBeenCalled();
		expect(c.result).toBe(accepted);
		expect(c.mcSession).toBe(session);
		const abort = new AbortController();
		session.input = vi.fn(async () => kept());
		prepare.mockImplementationOnce(async () => {
			abort.abort();
			return { input: cancelledSelection, network_scope: null, excluded_islands: [] };
		});
		await expect(ctrl.solveMultiCase(c, {}, abort.signal)).rejects.toMatchObject({
			name: 'AbortError'
		});
		expect(cancelledSelection.free).toHaveBeenCalledOnce();
		for (const input of [original, selected, edited, failedSelection, cancelledSelection])
			expect(input.moduleJson).not.toHaveBeenCalled();
		ctrl.dispose();
	});

	it('frees an edited input taken for a solve that fails', async () => {
		const { ctrl, c } = host();
		const edited = { free: vi.fn(), moduleJson: vi.fn() } as unknown as BrowserMcInput;
		const first = {
			initialSummary: live(1),
			loadBranches: vi.fn(async () => []),
			input: vi.fn(async () => edited),
			free: vi.fn()
		} as unknown as BrowserMcPfSession;
		ctrl.mcTransport.createMcPfSession = vi
			.fn<() => Promise<BrowserMcPfSession>>()
			.mockResolvedValueOnce(first)
			.mockResolvedValueOnce({ ...first, initialSummary: live(1, { converged: false }) });
		await ctrl.solveMultiCase(c);
		await expect(ctrl.solveMultiCase(c)).rejects.toThrow('did not converge');
		expect(edited.free).toHaveBeenCalledTimes(1);
		expect(c.mcInput).toBe('input');
		expect(c.mcSession).toBe(first);
	});
	it('does not accept a result computed from a changed input', async () => {
		const { ctrl, c, solve } = host();
		c.result = summary;
		let finish!: (r: McPfResult) => void;
		solve.mockImplementationOnce(
			() =>
				new Promise((resolve) => {
					finish = resolve;
				})
		);
		const pending = ctrl.solveMultiCase(c);
		c.mcInput = 'changed';
		finish({ ...result, iterations: 6 });
		await expect(pending).rejects.toThrow('Case changed during the calculation');
		expect(c.result).toEqual(summary);
	});
	it('updates matched coordinates without changing electrical results and refuses a changed selection', async () => {
		const { app, ctrl, c, apply } = host();
		c.result = summary;
		await ctrl.applyMultiGeoLayers(c, [
			{ name: 'private.geojson', layer: 'layer', diagnostics: [] }
		]);
		expect(c.mcInput).toBe('with-geo');
		expect(c.result).toEqual(summary);
		expect(c.view!.buses[0].lon).toBe(1000);
		app.activeMultiId = null;
		await expect(
			ctrl.applyMultiGeoLayers(c, [{ name: 'other', layer: 'other', diagnostics: [] }])
		).rejects.toThrow('Wrong case');
		expect(app.activeMultiId).toBeNull();
		expect(apply).toHaveBeenCalledTimes(1);
	});
	it('updates all coordinates on the saved network without recalculating power flow', async () => {
		const { ctrl, c, solve } = host();
		const snapshot: McStudySnapshot = {
			schema: 'tellegen-mc-pf-study',
			version: 1,
			id: 'saved',
			title: 'Feeder',
			formulation: 'mc_ac_pf',
			input_module: 'input',
			solution_module: 'solution',
			options: {},
			result
		};
		const saveSolve = vi.fn(async () => snapshot);
		ctrl.mcTransport.solveMcStudy = saveSolve;
		await ctrl.solveMultiCase(c);
		expect(saveSolve).toHaveBeenCalledWith(
			'input',
			expect.any(String),
			'Feeder',
			DEFAULT_MC_PF_OPTIONS,
			expect.any(AbortSignal)
		);
		expect(solve).not.toHaveBeenCalled();
		expect(c.mcSnapshot).toBe(snapshot);
		c.mcSavedAt = 'saved';
		const applySnapshot = vi.fn(async () => ({
			...snapshot,
			input_module: 'with-geo',
			solution_module: 'solution-with-geo'
		}));
		ctrl.mcTransport.applyMcStudyGeo = applySnapshot;
		const solved = c.result;
		expect(solved).toEqual(summary);
		await ctrl.applyMultiGeoLayers(c, [{ name: 'coordinates', layer: 'layer', diagnostics: [] }]);
		expect(c.result).toBe(solved);
		expect(c.mcFullResult).toBe(result);
		expect(c.mcSnapshot).toMatchObject({
			input_module: 'with-geo',
			solution_module: 'solution-with-geo',
			result
		});
		expect(c.mcSnapshot!.id).not.toBe('saved');
		expect(c.mcSavedAt).toBeNull();
		expect(saveSolve).toHaveBeenCalledTimes(1);
		const before = c.mcSnapshot;
		applySnapshot.mockRejectedValueOnce(new Error('No coordinates matched'));
		await expect(
			ctrl.applyMultiGeoLayers(c, [{ name: 'other', layer: 'other', diagnostics: [] }])
		).rejects.toThrow('No coordinates');
		expect(c.mcSnapshot).toBe(before);
		expect(c.mcInput).toBe('with-geo');
	});
	it('keeps result detail from the saved snapshot when coordinates replace a live session', async () => {
		const { ctrl, c } = host();
		const editedFull = { ...result, iterations: 1 };
		const saved: McStudySnapshot = {
			schema: 'tellegen-mc-pf-study',
			version: 1,
			id: 'live',
			title: 'Feeder',
			formulation: 'mc_ac_pf',
			input_module: 'edited-input',
			solution_module: 'solution',
			options: {},
			result: editedFull
		};
		const session = {
			initialSummary: live(1),
			loadBranches: vi.fn(async () => []),
			detail: vi.fn(),
			snapshot: vi.fn(async () => saved),
			free: vi.fn()
		} as unknown as BrowserMcPfSession;
		ctrl.mcTransport.createMcPfSession = vi.fn(async () => session);
		ctrl.mcTransport.applyMcStudyGeo = vi.fn(async (snapshot: McStudySnapshot) => ({
			...snapshot,
			input_module: 'with-geo'
		}));
		await ctrl.solveMultiCase(c);
		await ctrl.applyMultiGeoLayers(c, [{ name: 'coordinates', layer: 'layer', diagnostics: [] }]);
		expect(session.free).toHaveBeenCalled();
		expect(c.mcSession).toBeNull();
		expect(c.mcFullResult).toBe(editedFull);
		expect(await ctrl.multiResultDetail(c, { bus: 'load' })).toMatchObject({
			terminals: editedFull.terminals
		});
		expect(session.detail).not.toHaveBeenCalled();
	});
	it('preserves raw drawing positions and full routed paths', () => {
		const layer = JSON.stringify({
			features: [
				{
					properties: { from: 'source', to: 'load' },
					geometry: {
						type: 'LineString',
						coordinates: [
							[1000, 2000],
							[1025, 2017],
							[1050, 2020]
						]
					}
				}
			]
		});
		const view = buildDiagramView(graph, layer);
		expect(view.buses.map((b) => [b.lon, b.lat])).toEqual([
			[1000, 2000],
			[1050, 2020]
		]);
		expect(view.edges[0].path).toEqual([
			[1000, 2000],
			[1025, 2017],
			[1050, 2020]
		]);
		expect(buildGeographicView(graph, layer).edges[0].path).toEqual(view.edges[0].path);
		const parallel = {
			...graph,
			edges: [...graph.edges, { ...graph.edges[0], id: 'parallel' }]
		};
		expect(buildDiagramView(parallel, layer).edges.every((edge) => edge.path.length === 2)).toBe(
			true
		);
	});
});

describe('written equipment settings', () => {
	it('creates an independent case and retains the original input and diagnostics', async () => {
		const { app, ctrl, c } = host({
			mc_pf_supported: false,
			mc_fixed_controls_available: true,
			mc_pf_unavailable_reason: 'Automatic control retained'
		});
		const original = c.mcInput;
		const prepare = vi.fn(async () => ({ ...payload('fixed-settings'), mc_fixed_controls: true }));
		ctrl.mcTransport.prepareMcFixedControls = prepare;
		const next = await ctrl.useWrittenEquipmentSettings(c);
		expect(prepare).toHaveBeenCalledWith('input');
		expect(app.multiCases).toContain(c);
		expect(next.id).not.toBe(c.id);
		expect(next.label).toBe('Feeder — fixed settings');
		expect(next.summary?.mc_fixed_controls).toBe(true);
		expect(c.mcInput).toBe(original);
		expect(c.summary?.mc_pf_unavailable_reason).toBe('Automatic control retained');
	});
	it.each(['removed', 'disposed', 'changed'])(
		'discards a completed conversion when its source is %s',
		async (reason) => {
			const { app, ctrl, c } = host({ mc_fixed_controls_available: true });
			let finish!: (value: IngestedDistCase) => void;
			const prepare = vi.fn(
				() =>
					new Promise<IngestedDistCase>((resolve) => {
						finish = resolve;
					})
			);
			ctrl.mcTransport.prepareMcFixedControls = prepare;
			const pending = ctrl.useWrittenEquipmentSettings(c);
			await vi.waitFor(() => expect(prepare).toHaveBeenCalledOnce());
			if (reason === 'removed') app.removeMulti(c.id);
			else if (reason === 'disposed') ctrl.dispose();
			else c.revisionGeneration++;
			const free = vi.fn();
			finish({
				...payload('prepared'),
				mc_fixed_controls: true,
				input: { free } as unknown as IngestedDistCase['input']
			});
			await expect(pending).rejects.toMatchObject({ name: 'AbortError' });
			expect(free).toHaveBeenCalledOnce();
			expect(app.multiCases.some((item) => item.summary?.mc_fixed_controls)).toBe(false);
		}
	);
	it('does not prepare cases with unrelated unsupported features', async () => {
		const { ctrl, c } = host({ mc_fixed_controls_available: false });
		const prepare = vi.fn();
		ctrl.mcTransport.prepareMcFixedControls = prepare;
		await expect(ctrl.useWrittenEquipmentSettings(c)).rejects.toThrow('not available');
		expect(prepare).not.toHaveBeenCalled();
	});
});
