import type { StudyWorkspace } from '../../../apps/web/src/lib/studies/workspace.svelte.js';
import { describe, expect, it, vi } from 'vitest';
import type { Controller, Network, SolvableCase, StudyDisplaySnapshot } from '../src/lib/index.js';
import { LocalCase } from '../src/lib/state.svelte.js';
import { inPolygon } from '../src/lib/scenario-comparison.js';
import { CaseSettings } from '../src/lib/settings.svelte.js';
import { DEFAULT_OUTPUT_BUDGET, createTellegenTools } from '@tellegen/webmcp';
import {
	webMcpSessionId,
	caseRevision,
	createTellegenWebMcpAdapter,
	scenarioComparisons
} from '../src/lib/webmcp.js';
import type { PlanningActivityStore } from '../../../apps/web/src/lib/webmcp/planning-activity.svelte.js';
import type { CaseSummary } from '@tellegen/engine';

vi.mock('@tellegen/engine', async (original) => ({
	...(await original<typeof import('@tellegen/engine')>()),
	createStudy: vi.fn(() => {
		throw new Error('Unexpected solve');
	})
}));

function host() {
	const network: Network = {
		id: 'case-a',
		name: 'Case A',
		base_mva: 100,
		synthetic_coords: false,
		buses: [1, 2].map((id) => ({
			id,
			lon: -100 + id,
			lat: 35,
			demand_mw: id * 10,
			gen_mw: 100
		})),
		branches: [
			{
				id: 1,
				from: 1,
				to: 2,
				rate_mw: 100,
				status: 1,
				path: [
					[-99, 35],
					[-98, 35]
				]
			}
		]
	};
	const live = {
		id: 'case-a',
		name: 'Case A',
		network,
		formulation: 'dcopf',
		revisionGeneration: 0,
		settings: new CaseSettings(),
		deltas: { 1: 9 },
		ratings: {},
		solving: false,
		solution: {
			objective: 600,
			prices: [
				{ bus: 1, value: 50 },
				{ bus: 2, value: 1 }
			],
			va: [],
			w: [],
			flows: [],
			dispatch: []
		}
	} as unknown as SolvableCase;
	const second = { ...live, id: 'case-b', name: 'Case B' };
	const saved: StudyDisplaySnapshot = {
		id: 'state-1',
		studyId: 'study-1',
		caseId: live.id,
		revision: 3,
		label: 'Lower demand',
		formulation: 'dcopf',
		network: {
			...network,
			buses: network.buses.map((b) => ({ ...b, demand_mw: b.demand_mw - 2 }))
		},
		solution: {
			formulation: 'dcopf',
			status: 'optimal',
			objective: 250,
			lmp: [
				{ bus: 1, value: 2 },
				{ bus: 2, value: 7 }
			]
		},
		baseDemandMw: { '1': 10, '2': 20 }
	};
	const app = {
		studyView: saved as StudyDisplaySnapshot | null,
		cases: [live, second],
		hostedDistributionCases: [] as CaseSummary[],
		localCases: [],
		multiCases: [],
		activeCaseId: live.id,
		activeLocalId: null,
		activeMultiId: null,
		activeMulti: null,
		preferences: { experimental: false },
		selectedBus: null as number | null,
		selectedBranch: null as number | null,
		byId(id: string) {
			return this.cases.find((c) => c.id === id);
		},
		requestFrame: vi.fn(async () => {})
	};
	const ctrl = {
		app,
		disposalSignal: new AbortController().signal,
		get activeSolvable() {
			return app.byId(app.activeCaseId) ?? null;
		},
		caseName: () => 'Case A',
		caseStudies: new Map(),
		studyUnavailable: new WeakMap(),
		isBackendCase: (c: SolvableCase) => app.cases.includes(c),
		ensureStudyInputJson: vi.fn(async () => null),
		activateCase: vi.fn(async (id: string) => {
			app.studyView = null;
			app.activeCaseId = id;
		}),
		clearSelection: vi.fn()
	};
	return { ctrl: ctrl as unknown as Controller, app, live, saved };
}
const signal = () => new AbortController().signal;

describe('Comparison workspace', () => {
	it('uses canonical site IDs, live edits and only editable equipment', () => {
		const { ctrl, live, app } = host();
		const service = scenarioComparisons(ctrl);
		expect(service.sites('bus')).toEqual([]);
		app.studyView = null;
		const network = live.network!;
		network.buses[0].uid = '2';
		network.buses[1].name = 'South';
		network.buses.push({ ...network.buses[1], id: 3, editable: false });
		network.branches.push({ ...network.branches[0], id: 2, rate_mw: 0 });
		live.ratings = { 1: 7 };
		expect(service.sites('bus')).toEqual([
			{ id: '2', number: 1, name: '', current: 19 },
			{ id: 'bus:2', number: 2, name: 'South', current: 20 }
		]);
		expect(service.sites('branch')).toEqual([
			{ id: 'branch:1', number: 1, name: '1 to 2', current: 107 }
		]);
		live.formulation = 'acpf';
		expect(service.sites('branch')).toEqual([]);
	});

	it('keeps the submitted ranking and changes separate from tool pages', async () => {
		const { ctrl, app } = host();
		app.studyView = null;
		const service = scenarioComparisons(ctrl);
		const id = await service.start({
			rank_by: 'max_loading',
			max_lmp_stddev_ratio: 1.1,
			sweep: { kind: 'bus', delta_mw: 4, ids: ['1'] }
		});
		const detail = service.description(id, 'bus:1');
		expect(detail).toMatchObject({
			rankBy: 'max_loading',
			priceRatio: 1.1,
			changes: [{ kind: 'bus', id: 'bus:1', delta: 4 }]
		});
		detail.changes[0].delta = 0;
		expect(service.description(id, 'bus:1').changes[0].delta).toBe(4);
		expect(service.page(id)).not.toHaveProperty('changes');
	});
});

describe('WebMCP displayed-state context', () => {
	it('filters before reading labels, counting or paging cases and before selection', async () => {
		const { ctrl, app, live } = host();
		app.studyView = null;
		Object.defineProperty(app.cases[1], 'name', {
			get() {
				throw new Error('Private label accessed');
			}
		});
		const adapter = createTellegenWebMcpAdapter(ctrl, undefined, undefined, (c) => c === live);
		expect(await adapter.cases!.listCases({ offset: 0, limit: 1 }, signal())).toMatchObject({
			cases: [{ case_id: live.id }],
			total: 1,
			next_offset: null
		});
		for (const caseId of ['case-b', 'missing'])
			await expect(adapter.cases!.selectCase({ caseId }, signal())).rejects.toMatchObject({
				code: 'CASE_NOT_FOUND'
			});
		expect(ctrl.activateCase).not.toHaveBeenCalled();
	});

	it('checks unopened hosted cases before disclosure or activation', async () => {
		const { ctrl, app, live } = host();
		app.studyView = null;
		const summary: CaseSummary = {
			id: 'feeder',
			model: 'multiconductor',
			name: 'Feeder',
			n_bus: 3,
			n_gen: 1,
			n_branch: 2
		};
		app.hostedDistributionCases.push(summary);
		const activateHostedDistribution = vi.fn(async (_id: string) => {});
		Object.assign(ctrl, { activateHostedDistribution });
		let include = false;
		const api = createTellegenWebMcpAdapter(
			ctrl,
			undefined,
			undefined,
			(c) => c === live || (include && c === summary)
		).cases!;
		const list = () => api.listCases({ offset: 0, limit: 10 }, signal());
		const choose = () => api.selectCase({ caseId: summary.id }, signal());
		expect(await list()).toMatchObject({
			total: 1,
			cases: [{ case_id: live.id }]
		});
		await expect(choose()).rejects.toMatchObject({ code: 'CASE_NOT_FOUND' });
		expect(activateHostedDistribution).not.toHaveBeenCalled();
		include = true;
		expect(await list()).toMatchObject({ total: 2 });
		await choose();
		expect(activateHostedDistribution).toHaveBeenCalledTimes(1);
		expect(activateHostedDistribution.mock.calls[0][0]).toBe(summary.id);
		include = false;
		summary.unavailable_reason = 'hidden';
		await expect(choose()).rejects.toMatchObject({ code: 'CASE_NOT_FOUND' });
	});

	it('hides saved identifiers and checks the actual view after activation', async () => {
		const { ctrl, app, live, saved } = host();
		const api = createTellegenWebMcpAdapter(ctrl, undefined, undefined, (c) => c === live).cases!;
		const list = () => api.listCases({ offset: 0, limit: 10 }, signal());
		const expectedRevision = String((await list()).revision);
		expect(expectedRevision).not.toContain(saved.id);
		expect((await list()).revision).toBe(expectedRevision);
		vi.mocked(ctrl.activateCase).mockImplementationOnce(async () => {
			app.studyView = null;
			app.activeCaseId = app.cases[1].id;
		});
		const choose = () => api.selectCase({ caseId: live.id, expectedRevision }, signal());
		await expect(choose()).rejects.toMatchObject({ code: 'CASE_UNAVAILABLE' });
		await expect(choose()).rejects.toMatchObject({ code: 'STALE_REVISION' });
	});

	it('binds an Undo preview to the same object, revision and live view', () => {
		const { ctrl, app, live, saved } = host();
		app.studyView = null;
		const jobs = scenarioComparisons(ctrl);
		const previous = { demand: { 1: 3 }, ratings: {} };
		const id = jobs.recordApplied(live, previous);
		expect(jobs.previewChange(id)).toMatchObject(previous);
		app.studyView = saved;
		expect(jobs.previewChange(id)).toBeNull();
		app.studyView = null;
		app.cases[0] = { ...live } as SolvableCase;
		expect(jobs.previewChange(id)).toBeNull();
		app.cases[0] = live;
		live.settings.revision++;
		expect(jobs.previewChange(id)).toBeNull();
	});

	it('includes a decimal point on a shared boundary and distinguishes the interior of a hole', () => {
		const a = [-122.2, 37.9];
		const b = [-122.1, 38];
		const lower = [a, b, [-122.1, 37.9]];
		const upper = [a, b, [-122.2, 38]];
		const outer = [
			[-123, 37],
			[-121, 37],
			[-121, 39],
			[-123, 39]
		];
		const x = -122.15;
		expect(inPolygon(x, 37.95, [lower])).toBe(true);
		expect(inPolygon(x, 37.95, [upper])).toBe(true);
		expect(inPolygon(x, 37.949999, [lower])).toBe(true);
		expect(inPolygon(x, 37.950001, [lower])).toBe(false);
		expect(inPolygon(x, 37.95, [outer, upper])).toBe(true);
		expect(inPolygon(x, 37.949999, [outer, upper])).toBe(true);
		expect(inPolygon(x, 37.950001, [outer, upper])).toBe(false);
	});
	it('honors an embedding host that explicitly requires capacity proposal approval', async () => {
		const { ctrl, app, live } = host();
		app.studyView = null;
		const revision = caseRevision(live);
		const proposal = {
			proposalId: 'plan',
			sessionId: webMcpSessionId(),
			caseId: live.id,
			revision,
			activityId: 'test',
			createdAt: 0,
			changes: [{ branchId: 'branch:1', legacyId: 1, deltaMw: 2 }]
		};
		const planning = {
			proposal,
			entries: [],
			stage: vi.fn(),
			append: vi.fn(),
			subscribe: () => () => {},
			isApproved: vi.fn(() => false),
			commitApplied: vi.fn()
		};
		const adapter = createTellegenWebMcpAdapter(ctrl, planning);
		await expect(
			adapter.planning!.applyCapacityPlan(
				{ caseId: live.id, expectedRevision: revision, proposalId: 'plan' },
				signal()
			)
		).rejects.toMatchObject({ code: 'APPROVAL_REQUIRED' });
		expect(planning.isApproved).toHaveBeenCalledWith(proposal);
		expect(planning.commitApplied).not.toHaveBeenCalled();
	});
	it('invalidates mutation tokens when next-run settings change', async () => {
		const { ctrl, app, live } = host();
		app.studyView = null;
		const adapter = createTellegenWebMcpAdapter(ctrl);
		const before = await adapter.inspectCase(signal());
		live.settings.revision++;
		const after = await adapter.inspectCase(signal());
		expect(after.revision).not.toBe(before.revision);
		await expect(
			adapter.resetCase(
				{
					caseId: live.id,
					expectedRevision: String(before.revision)
				},
				signal()
			)
		).rejects.toMatchObject({ code: 'STALE_REVISION' });
	});

	it('fits comparison regions and live edits in the inspect_case response budget', async () => {
		const { ctrl, app, live } = host();
		app.studyView = null;
		live.deltas = Object.fromEntries(
			Array.from({ length: 8 }, (_, i) => [i + 1, 1000.1234567890123])
		);
		live.ratings = { ...live.deltas };
		vi.mocked(ctrl.ensureStudyInputJson).mockResolvedValue('{}');
		const region = 'a-geographical-region-for-comparison'.repeat(3);
		scenarioComparisons(ctrl).configureCase(live.id, { regions: { [region]: [] } });
		const result = await createTellegenWebMcpAdapter(ctrl).inspectCase(signal());
		expect(result.comparison_regions).toEqual([region]);
		expect(JSON.stringify({ ok: true, data: result }).length).toBeLessThanOrEqual(
			DEFAULT_OUTPUT_BUDGET
		);
	});

	it('keeps inspect_case usable when an embedding host provides many named regions', async () => {
		const { ctrl, app, live } = host();
		app.studyView = null;
		scenarioComparisons(ctrl).configureCase(live.id, {
			regions: Object.fromEntries(
				Array.from({ length: 100 }, (_, i) => [`comparison-region-${i}`, []])
			)
		});
		const result = await createTellegenWebMcpAdapter(ctrl).inspectCase(signal());
		expect(result.comparison_region_count).toBe(100);
		expect(result.comparison_regions).toContain('comparison-region-0');
		expect(JSON.stringify({ ok: true, data: result }).length).toBeLessThanOrEqual(
			DEFAULT_OUTPUT_BUDGET
		);
	});

	it('pages completed rows and the run summary after a verbose worker failure', async () => {
		const { ctrl } = host();
		const service = scenarioComparisons(ctrl);
		const metrics = {
			generation_cost_per_hour: 752160.5139561775,
			bus_count: 8870,
			price_count: 8870,
			lmp_mean: 17.334867130708425,
			lmp_min: -8.206809808117091,
			lmp_max: 25.981417043404857,
			lmp_stddev: 1.6197041833503103,
			max_loading: 0.9999999999999537,
			min_voltage: null,
			fully_served: true
		};
		const failure = {
			kind: 'worker' as const,
			operation: 'study_scenario_metrics',
			stage: 'execute',
			evidence: { elapsed_ms: 43.69999999925494, error_name: 'RuntimeError', event: 'error' }
		};
		const error =
			'The solver worker stopped unexpectedly while computing the exact electrical operating point for this scenario.';
		const job = '2c38e77f-0d84-47b0-bb94-b646bf423678';
		const rows: ReturnType<typeof service.page>['rows'] = [
			{
				id: 'complete',
				status: 'solved',
				eligible: true,
				metrics,
				duration_ms: 406.43214242424244,
				can_diagnose: false
			},
			{
				id: 'failed',
				status: 'failed',
				eligible: false,
				error,
				code: 'internal',
				failure: {
					...failure,
					equipment: { bus_ids: ['substation:1/internal-bus:34'], branch_ids: [] }
				},
				can_diagnose: true
			}
		];
		vi.spyOn(service, 'page').mockImplementation((id, offset = 0, limit = 10) => ({
			id,
			case_id: 'cats',
			formulation: 'dcopf',
			can_apply: true,
			can_undo: false,
			status: 'failed',
			baseline: metrics,
			units: {
				generation_cost_per_hour: 'USD/h',
				lmp_stddev: 'USD/MWh',
				max_loading: 'fraction',
				min_voltage: 'pu'
			},
			total: 1166,
			completed: 2,
			successful: 1,
			infeasible: 0,
			failed: 1,
			unfinished: 1164,
			qualified: 1,
			missing_coordinates: 0,
			rows: rows.slice(offset, offset + limit),
			error,
			failure: { ...failure, code: 'internal' }
		}));
		const tool = createTellegenTools(createTellegenWebMcpAdapter(ctrl)).find(
			(t) => t.name === 'scenario_results'
		)!;
		const read = async (offset: number, limit: number) => {
			const reply = await tool.execute({ job_id: job, offset, limit });
			expect(JSON.stringify(reply).length).toBeLessThanOrEqual(DEFAULT_OUTPUT_BUDGET);
			return reply;
		};
		expect(await read(0, 1)).toMatchObject({
			ok: true,
			data: { rows: [{ id: 'complete', metrics }], next_offset: 1 }
		});
		expect(await read(1, 1)).toMatchObject({
			ok: true,
			data: { rows: [{ id: 'failed', failure }], summary_omitted: true, next_offset: null }
		});
		expect(await read(0, 0)).toMatchObject({
			ok: true,
			data: { rows: [], baseline: metrics, error, failure, next_offset: null }
		});
	});

	it('reports solver binding flags independently from measured loading', async () => {
		const { ctrl, app, live } = host();
		app.studyView = null;
		const adapter = createTellegenWebMcpAdapter(ctrl);
		const check = async (count: number | null) => {
			expect(await adapter.inspectCase(signal())).toMatchObject({
				solution: { binding_branches: count }
			});
		};
		live.solution = {
			...live.solution!,
			flows: [
				{
					branch: 1,
					loading: 1.1,
					mw: 110,
					loading_info: { basis: 'mw', rating: 100, rating_source: 'stated' }
				}
			]
		};
		await check(null);
		live.solution = {
			...live.solution,
			branch_constraints: [{ branch: 1, enforced: false, binding: false }]
		};
		await check(0);
		live.solution = {
			...live.solution,
			branch_constraints: [{ branch: 1, enforced: true, binding: true }]
		};
		await check(1);
		live.solving = true;
		await check(null);
		live.solving = false;
		live.formulation = 'acpf';
		await check(null);
	});

	it('qualifies stated branch limits and preserves unavailable rating information', async () => {
		const { ctrl, app, live } = host();
		app.studyView = null;
		const adapter = createTellegenWebMcpAdapter(ctrl);
		const query = {
			caseId: live.id,
			elementKind: 'branch' as const,
			fields: ['loading_state', 'rating_source'],
			sortBy: 'id' as const,
			direction: 'asc' as const,
			limit: 1
		};
		const read = () => adapter.queryNetwork(query, signal());
		const flow = {
			branch: 1,
			loading: 1 + 2.35e-13,
			mw: 100,
			loading_info: {
				basis: 'mw' as const,
				rating: 100,
				rating_source: 'stated' as const
			}
		};
		const check = async (loading_state: string, rating_source: string | null) => {
			expect(await read()).toMatchObject({
				elements: [{ loading_state, rating_source }]
			});
		};
		await check('missing', null);
		live.solution = { ...live.solution!, flows: [flow] };
		await check('at-limit', 'stated');
		live.solution = {
			...live.solution!,
			flows: [{ ...flow, loading: 1.00002 }]
		};
		await check('violation', 'stated');
		live.solution = {
			...live.solution!,
			flows: [
				{
					...flow,
					loading: 1.2,
					loading_info: { ...flow.loading_info, rating_source: 'synthesized' }
				}
			]
		};
		await check('unrated', 'synthesized');
		live.solution = {
			...live.solution!,
			flows: [{ branch: 1, loading: 1.2, mw: 120 }]
		};
		await check('unknown', null);
		live.solution = {
			...live.solution!,
			flows: [{ ...flow, loading_info: { basis: 'mw' } }]
		};
		await check('unrated', null);
		live.solution = {
			...live.solution!,
			flows: [flow],
			diagnostics: [{ code: 'island_deenergized', message: 'Island', buses: [2] }]
		};
		await check('deenergized', 'stated');
		live.solving = true;
		await expect(async () => read()).rejects.toMatchObject({
			code: 'CASE_SOLVING'
		});
	});

	it('uses the saved solve rating independently of the live calculation', async () => {
		const { ctrl, saved } = host();
		saved.solution = {
			...saved.solution!,
			flows: [
				{
					branch: 1,
					pf: 150,
					loading: 1.5,
					loading_info: { basis: 'mw', rating: 100, rating_source: 'stated' }
				}
			]
		};
		const adapter = createTellegenWebMcpAdapter(ctrl);
		expect(
			await adapter.queryNetwork(
				{
					caseId: saved.caseId,
					elementKind: 'branch',
					direction: 'desc',
					limit: 1,
					fields: ['loading', 'loading_state', 'rating_source']
				},
				signal()
			)
		).toMatchObject({
			state_id: saved.id,
			elements: [{ loading: 1.5, loading_state: 'violation', rating_source: 'stated' }]
		});
	});

	it('keeps failed input edits readable without reporting the previous solution', async () => {
		const { ctrl, app, live, saved } = host();
		app.studyView = null;
		const adapter = createTellegenWebMcpAdapter(ctrl);
		live.ratings = { 1: -10 };
		live.failedCalculation = 'dcopf';
		live.solveSeq = 2;
		live.solveMs = null;
		live.solveBackend = 'clarabel-wasm';
		const branch = {
			caseId: live.id,
			elementKind: 'branch' as const,
			sortBy: 'id' as const,
			direction: 'asc' as const,
			limit: 1
		};
		expect(await adapter.inspectCase(signal())).toMatchObject({
			failed_calculation: 'dcopf',
			edits: { rating_count: 1 },
			solution: { objective: null, objective_delta: null, binding_branches: null }
		});
		expect(
			await adapter.queryNetwork({ ...branch, fields: ['rating_mw'] }, signal())
		).toMatchObject({ elements: [{ rating_mw: 90 }] });
		for (const fields of [['loading'], ['flow_mw'], ['loading_state']]) {
			await expect(adapter.queryNetwork({ ...branch, fields }, signal())).rejects.toMatchObject({
				code: 'METRIC_UNAVAILABLE'
			});
		}
		await expect(
			adapter.queryNetwork(
				{ ...branch, elementKind: 'bus', fields: ['price', 'generation_mw'] },
				signal()
			)
		).rejects.toMatchObject({ code: 'METRIC_UNAVAILABLE' });
		app.studyView = saved;
		expect(await adapter.inspectCase(signal())).toMatchObject({
			state_id: saved.id,
			solution: { objective: 250 }
		});
	});

	it('prevents price pages from mixing solutions, including during and after a failed live solve', async () => {
		const { ctrl, app, live } = host();
		app.studyView = null;
		const adapter = createTellegenWebMcpAdapter(ctrl);
		const prices = {
			caseId: live.id,
			elementKind: 'bus' as const,
			fields: ['price'],
			sortBy: 'id' as const,
			direction: 'asc' as const,
			limit: 1
		};
		live.solving = true;
		live.solveSeq = 2;
		const during = caseRevision(live);
		expect(await adapter.inspectCase(signal())).toMatchObject({
			solving: true,
			solution: { objective: null, objective_delta: null, binding_branches: null }
		});
		await expect(async () => adapter.queryNetwork(prices, signal())).rejects.toMatchObject({
			code: 'CASE_SOLVING'
		});
		expect(
			await adapter.queryNetwork({ ...prices, fields: ['demand_mw'] }, signal())
		).toMatchObject({ revision: during });
		live.solving = false;
		live.solveBackend = 'clarabel-wasm';
		live.solveMs = null;
		await expect(async () => adapter.queryNetwork(prices, signal())).rejects.toMatchObject({
			code: 'METRIC_UNAVAILABLE'
		});
		live.solution = {
			...live.solution!,
			prices: [
				{ bus: 1, value: 3 },
				{ bus: 2, value: 8 }
			]
		};
		live.solveMs = 10;
		await expect(async () =>
			adapter.queryNetwork({ ...prices, offset: 1, expectedRevision: during }, signal())
		).rejects.toMatchObject({ code: 'STALE_REVISION' });
		expect(await adapter.queryNetwork(prices, signal())).toMatchObject({
			elements: [{ price: 3 }]
		});
	});

	it('measures the final serialized cursor before admitting a network row', async () => {
		const { ctrl, app, live } = host();
		app.studyView = null;
		const bus = { ...live.network!.buses[0], uid: 'x' };
		live.network = { ...live.network!, buses: [bus] };
		const adapter = createTellegenWebMcpAdapter(ctrl);
		const query = () =>
			adapter.queryNetwork(
				{
					caseId: live.id,
					elementKind: 'bus',
					fields: ['source_uid'],
					sortBy: 'id',
					direction: 'asc',
					limit: 1
				},
				signal()
			);
		const length = (data: unknown) => JSON.stringify({ ok: true, data }).length;
		bus.uid += 'x'.repeat(DEFAULT_OUTPUT_BUDGET - length(await query()));
		expect(length(await query())).toBe(DEFAULT_OUTPUT_BUDGET);
		bus.uid += 'x';
		await expect(async () => query()).rejects.toMatchObject({ code: 'OUTPUT_TOO_LARGE' });
	});

	it('reserves source UIDs before assigning fallbacks to legacy rows', async () => {
		const { ctrl, app, live } = host();
		app.studyView = null;
		const network = live.network!;
		const uids = ['bus:2', null, '2', 'bus:2#1'];
		live.network = {
			...network,
			buses: uids.map((uid, index) => ({ ...network.buses[0], id: index + 1, uid }))
		};
		const adapter = createTellegenWebMcpAdapter(ctrl);
		const query = (id: string) =>
			adapter.queryNetwork(
				{
					caseId: live.id,
					elementKind: 'bus',
					elementIds: [id],
					fields: ['legacy_id', 'source_uid'],
					sortBy: 'id',
					direction: 'asc',
					limit: 1
				},
				signal()
			);
		for (const [index, id] of ['bus:2', 'bus:2#2', '2', 'bus:2#1'].entries()) {
			expect(await query(id)).toMatchObject({
				matched: 1,
				elements: [{ element_id: id, legacy_id: index + 1, source_uid: uids[index] }]
			});
		}
		app.selectedBus = 2;
		expect(await adapter.inspectCase(signal())).toMatchObject({
			selection: { kind: 'bus', element_id: 'bus:2#2' }
		});
	});

	it('keeps the public bus ID when a hosted view starts returning numeric source UIDs', async () => {
		const { ctrl, app, live } = host();
		app.studyView = null;
		const adapter = createTellegenWebMcpAdapter(ctrl);
		const query = (id: string) =>
			adapter.queryNetwork(
				{
					caseId: live.id,
					elementKind: 'bus',
					elementIds: [id],
					fields: ['legacy_id', 'source_uid'],
					sortBy: 'id',
					direction: 'asc',
					limit: 1
				},
				signal()
			);
		for (const uid of [undefined, '2']) {
			live.network = {
				...live.network!,
				buses: live.network!.buses.map((bus) => (bus.id === 2 ? { ...bus, uid } : bus))
			};
			for (const id of ['bus:2', '2']) {
				expect(await query(id)).toMatchObject({
					matched: 1,
					elements: [{ element_id: 'bus:2', legacy_id: 2, source_uid: uid ?? null }]
				});
			}
		}
	});

	it('validates field names on empty pages and distinguishes optional bus fields from branch fields', async () => {
		const { ctrl, live } = host();
		const adapter = createTellegenWebMcpAdapter(ctrl);
		for (const [field, offset] of [
			['made_up_column', 10],
			['area', 0]
		] as const) {
			await expect(async () =>
				adapter.queryNetwork(
					{
						caseId: live.id,
						elementKind: 'branch',
						fields: [field],
						offset,
						direction: 'asc',
						limit: 2
					},
					signal()
				)
			).rejects.toMatchObject({ code: 'INVALID_INPUT' });
		}
		expect(
			await adapter.queryNetwork(
				{ caseId: live.id, elementKind: 'bus', fields: ['area'], direction: 'asc', limit: 2 },
				signal()
			)
		).toMatchObject({ elements: [{ area: null }, { area: null }] });
	});

	it('restricts declared AC power flow instances before changing edits or solving', async () => {
		const { ctrl, app, live } = host();
		app.studyView = null;
		const local = new LocalCase({
			id: live.id,
			label: 'AC power flow case',
			fileName: 'case.pio.json',
			formulation: 'acpf',
			declaredFormulation: 'acpf'
		});
		local.network = live.network;
		local.solution = { ...live.solution!, objective: null, prices: [] };
		local.deltas = live.deltas;
		app.cases[0] = local;
		const adapter = createTellegenWebMcpAdapter(ctrl);
		const inspected = await adapter.inspectCase(signal());
		expect(inspected.available_formulations).toEqual(['acpf']);
		vi.mocked(ctrl.ensureStudyInputJson).mockClear();
		await expect(
			adapter.updateCase(
				{
					caseId: local.id,
					expectedRevision: String(inspected.revision),
					formulation: 'dcopf',
					mode: 'increment',
					demand: [{ busId: '1', deltaMw: 5 }],
					ratings: []
				},
				signal()
			)
		).rejects.toMatchObject({ code: 'FORMULATION_UNAVAILABLE' });
		expect(local.formulation).toBe('acpf');
		expect(local.deltas).toBe(live.deltas);
		expect(local.deltas).toEqual({ 1: 9 });
		expect(ctrl.ensureStudyInputJson).not.toHaveBeenCalled();
	});

	it('keeps all enabled calculations available for a plain local network', async () => {
		const { ctrl, app, live } = host();
		app.studyView = null;
		const local = new LocalCase({
			id: live.id,
			label: 'Network',
			fileName: 'case.m'
		});
		local.network = live.network;
		app.cases[0] = local;
		const inspected = await createTellegenWebMcpAdapter(ctrl).inspectCase(signal());
		// AC OPF is off until its solver loads; the rule itself is the engine's.
		expect(inspected.available_formulations).toEqual(['dcopf', 'acpf', 'socwr']);
	});

	it('checks the final ratings before changing the formulation and applying the edits', async () => {
		const { ctrl, app, live } = host();
		app.studyView = null;
		live.ratings = { 1: 5 };
		const update = {
			caseId: live.id,
			expectedRevision: caseRevision(live),
			formulation: 'acpf',
			mode: 'set' as const,
			demand: [],
			ratings: [] as { branchId: string; deltaMw: number }[]
		};
		const adapter = createTellegenWebMcpAdapter(ctrl);
		await expect(adapter.updateCase(update, signal())).rejects.toMatchObject({
			code: 'FORMULATION_UNAVAILABLE'
		});
		vi.mocked(ctrl.ensureStudyInputJson).mockResolvedValue(null);
		await expect(
			adapter.updateCase({ ...update, ratings: [{ branchId: '1', deltaMw: 0 }] }, signal())
		).rejects.toMatchObject({ code: 'CASE_DATA_UNAVAILABLE' });
		expect(ctrl.ensureStudyInputJson).toHaveBeenCalledWith(live);
		expect(live.ratings).toEqual({ 1: 5 });
	});

	it('reads original geographic coordinates once across legacy hosted query pages', async () => {
		const { ctrl, app, live } = host();
		app.studyView = null;
		const raw = JSON.stringify({
			value: { data: { buses: [1, 2].map((id) => ({ id, location: { x: -81, y: 34 } })) } }
		});
		vi.mocked(ctrl.ensureStudyInputJson).mockImplementation(
			async () => (live.studyInputJson = raw)
		);
		const adapter = createTellegenWebMcpAdapter(ctrl);
		const request = {
			caseId: live.id,
			elementKind: 'bus' as const,
			fields: ['legacy_id', 'lon', 'lat'],
			sortBy: 'id' as const,
			direction: 'asc' as const,
			limit: 1
		};
		const parsed = vi.spyOn(JSON, 'parse');
		try {
			for (const offset of [0, 1]) {
				expect(await adapter.queryNetwork({ ...request, offset }, signal())).toMatchObject({
					elements: [{ legacy_id: offset + 1, lon: -81, lat: 34 }]
				});
			}
			expect(ctrl.ensureStudyInputJson).toHaveBeenCalledTimes(1);
			expect(parsed.mock.calls.filter(([input]) => input === raw)).toHaveLength(1);
		} finally {
			parsed.mockRestore();
		}
	});

	it('ranks AC power flow voltages and reports unavailable LMP analysis', async () => {
		const { ctrl, app, live, saved } = host();
		app.studyView = null;
		live.formulation = 'acpf';
		live.solution = {
			...live.solution!,
			objective: null,
			prices: [],
			vm: [
				{ bus: 1, value: 1.01 },
				{ bus: 2, value: 0.97 }
			]
		};
		const adapter = createTellegenWebMcpAdapter(ctrl);
		const query = {
			caseId: live.id,
			elementKind: 'bus' as const,
			fields: ['legacy_id', 'voltage_pu', 'price'],
			sortBy: 'voltage_pu' as const,
			direction: 'asc' as const,
			limit: 1
		};
		expect(await adapter.queryNetwork(query, signal())).toMatchObject({
			units: { voltage: 'pu', lmp: null },
			elements: [{ legacy_id: 2, voltage_pu: 0.97, price: null }]
		});
		await expect(
			Promise.resolve().then(() => adapter.queryNetwork({ ...query, sortBy: 'price' }, signal()))
		).rejects.toMatchObject({ code: 'METRIC_UNAVAILABLE' });
		await expect(
			adapter.analyzeSensitivity(
				{ caseId: live.id, target: { kind: 'bus', elementId: '1' }, limit: 1 },
				signal()
			)
		).rejects.toMatchObject({ code: 'SENSITIVITY_UNAVAILABLE' });
		saved.formulation = 'acpf';
		saved.solution = {
			formulation: 'acpf',
			status: 'converged',
			objective: null,
			vm: [
				{ bus: 1, value: 0.92 },
				{ bus: 2, value: 1.02 }
			]
		};
		app.studyView = saved;
		expect(await adapter.queryNetwork(query, signal())).toMatchObject({
			state_id: saved.id,
			elements: [{ legacy_id: 1, voltage_pu: 0.92, price: null }]
		});
		expect(ctrl.ensureStudyInputJson).not.toHaveBeenCalled();
	});

	it('offers in-memory capacity planning from a solved server case with or without a saved workspace', () => {
		const { ctrl, app, live } = host();
		app.studyView = null;
		const activity = { subscribe: vi.fn() } as unknown as PlanningActivityStore;
		const workspace = {} as StudyWorkspace;
		const adapter = createTellegenWebMcpAdapter(ctrl, activity, workspace);
		expect(adapter.planning!.planningAvailable()).toBe(true);
		expect(ctrl.caseStudies.has(live)).toBe(false);
		expect(ctrl.ensureStudyInputJson).not.toHaveBeenCalled();
		expect(createTellegenWebMcpAdapter(ctrl, activity).planning!.planningAvailable()).toBe(true);
		ctrl.studyUnavailable.set(live, 'Browser solver is unavailable');
		expect(adapter.planning!.planningAvailable()).toBe(false);
	});

	it('queries a saved SOCWR voltage from its squared-voltage result', async () => {
		const { ctrl, live, saved } = host();
		saved.formulation = 'socwr';
		saved.solution = {
			formulation: 'socwr',
			status: 'optimal',
			w: [
				{ bus: 1, value: 0.9604 },
				{ bus: 2, value: 1.0201 }
			]
		};
		const result = await createTellegenWebMcpAdapter(ctrl).queryNetwork(
			{
				caseId: live.id,
				elementKind: 'bus',
				sortBy: 'voltage_pu',
				direction: 'asc',
				limit: 1
			},
			signal()
		);
		expect(result).toMatchObject({
			elements: [{ legacy_id: 1, voltage_pu: 0.98 }]
		});
	});

	it('reads a saved state without recording evidence or changing its revision', async () => {
		const { ctrl, saved } = host();
		const document = { id: saved.studyId, revision: 3 };
		const workspace = {
			document,
			captureCaseEvidence: () => ({}),
			recordCaseEvidence: async () => {
				document.revision++;
			}
		} as unknown as StudyWorkspace;
		const result = await createTellegenWebMcpAdapter(ctrl, undefined, workspace).inspectCase(
			signal()
		);
		expect(result).toMatchObject({
			study_revision: saved.revision,
			revision: 'study-1:state-1',
			state_id: 'state-1'
		});
	});

	it('pages projected rows at one electrical revision without skipping tied values', async () => {
		const { ctrl, live } = host();
		const adapter = createTellegenWebMcpAdapter(ctrl);
		const input = {
			caseId: live.id,
			elementKind: 'bus' as const,
			sortBy: 'id' as const,
			direction: 'asc' as const,
			fields: ['price'],
			limit: 1
		};
		const first = await adapter.queryNetwork(input, signal());
		expect(first.next_offset).toBe(1);
		expect(Object.keys((first.elements as Record<string, unknown>[])[0]).sort()).toEqual([
			'element_id',
			'price'
		]);
		const second = await adapter.queryNetwork(
			{ ...input, expectedRevision: String(first.revision), offset: 1 },
			signal()
		);
		expect(second.next_offset).toBeNull();
		expect(second.elements).not.toEqual(first.elements);
		await expect(async () =>
			adapter.queryNetwork({ ...input, expectedRevision: 'old' }, signal())
		).rejects.toThrow(/changed between pages/);
	});

	it('inspects and ranks the saved state, without solving or reading live edits', async () => {
		const { ctrl, live, saved } = host();
		const adapter = createTellegenWebMcpAdapter(ctrl);
		const inspected = await adapter.inspectCase(signal());
		expect(inspected).toMatchObject({
			case_id: live.id,
			state_id: saved.id,
			study_id: saved.studyId,
			revision: 'study-1:state-1',
			editable: false,
			solution: { objective: 250 }
		});
		const result = await adapter.queryNetwork(
			{
				caseId: live.id,
				elementKind: 'bus',
				sortBy: 'price',
				direction: 'desc',
				limit: 1
			},
			signal()
		);
		expect(result).toMatchObject({
			state_id: saved.id,
			units: { lmp: 'objective units/MW' },
			elements: [
				{
					element_id: 'bus:2',
					price: 7,
					demand_mw: 18,
					base_demand_mw: 20,
					editable: false
				}
			]
		});
		expect(ctrl.ensureStudyInputJson).not.toHaveBeenCalled();
		expect(live.deltas).toEqual({ 1: 9 });
	});

	it.each(['bus', 'branch'] as const)(
		'acknowledges the original %s focus without borrowing the next case’s column',
		async (kind) => {
			const { ctrl, app, live } = host();
			app.studyView = null;
			const revision = caseRevision(live);
			const abort = new AbortController();
			const select = vi.fn(async (caseId: string, id: number) => {
				expect(caseId).toBe(live.id);
				await ctrl.activateCase('case-b');
				Object.assign(ctrl, { selectedSensitivity: { case: 'case-b', [kind]: id } });
				abort.abort(); // Selection already committed.
			});
			Object.assign(ctrl, { selectBus: select, selectBranch: select });
			const adapter = createTellegenWebMcpAdapter(ctrl);
			const elementId = `${kind}:1`;
			const result = await adapter.focusNetwork(
				{ caseId: live.id, target: { kind, elementId } },
				abort.signal
			);
			expect(result).toMatchObject({
				case_id: live.id,
				revision,
				focused: { kind, element_id: elementId },
				sensitivity_loaded: false
			});
			expect(app.activeCaseId).toBe('case-b');
			expect(select).toHaveBeenCalledOnce();
		}
	);

	it.each([1, 2])(
		'checks bus %i against the requested target before reporting sensitivity',
		async (bus) => {
			const { ctrl, app, live } = host();
			app.studyView = null;
			Object.assign(ctrl, {
				selectBus: async () => {
					app.selectedBus = bus;
					Object.assign(ctrl, { selectedSensitivity: { case: live.id, bus } });
				}
			});
			const adapter = createTellegenWebMcpAdapter(ctrl);
			const result = await adapter.focusNetwork(
				{ caseId: live.id, target: { kind: 'bus', elementId: 'bus:1' } },
				signal()
			);
			expect(result.sensitivity_loaded).toBe(bus === 1);
		}
	);

	it('reports the case that received dynamic data even after another case opens', async () => {
		const { ctrl, app, live } = host();
		const file = { fileName: 'a.dyr', text: 'model', replaceDynamics: false };
		const attachments: Record<string, unknown> = {};
		Object.assign(app, {
			studyView: null,
			activeLocal: { id: live.id, studyInputJson: '{}' },
			dynamicsEnabled: true,
			log: { entries: [] }
		});
		Object.assign(ctrl, {
			dynamics: {
				attachments,
				attach: async () => {
					attachments[live.id] = {
						...file,
						status: 'ready',
						inspection: { generators: [], sources: [], notes: [] }
					};
					await ctrl.activateCase('case-b');
				}
			}
		});
		const adapter = createTellegenWebMcpAdapter(ctrl);
		expect(await adapter.files!.importCase(file, signal())).toMatchObject({
			case_id: live.id,
			attached_to: live.id,
			revision: caseRevision(live)
		});
		expect(app.activeCaseId).toBe('case-b');
	});

	it('returns the applied revision if a comparison listener switches cases', async () => {
		const { ctrl, app, live } = host();
		app.studyView = null;
		vi.spyOn(scenarioComparisons(ctrl), 'apply').mockImplementationOnce(async () => {
			live.revisionGeneration++;
			await ctrl.activateCase('case-b');
		});
		const result = await createTellegenWebMcpAdapter(ctrl).comparison!(
			'control_comparison',
			{ action: 'apply', case_id: live.id, expected_revision: caseRevision(live), job_id: 'job' },
			signal()
		);
		expect(result.revision).toBe(caseRevision(live));
		expect(app.activeCaseId).toBe('case-b');
	});

	it('focuses a saved bus without selecting or changing the live case', async () => {
		const { ctrl, app } = host();
		const adapter = createTellegenWebMcpAdapter(ctrl);
		await adapter.focusNetwork(
			{ caseId: 'case-a', target: { kind: 'bus', elementId: 'bus:2' } },
			signal()
		);
		expect(app.selectedBus).toBe(2);
		expect(app.studyView?.id).toBe('state-1');
		expect(app.requestFrame).toHaveBeenCalledWith({
			caseId: 'case-a',
			busId: 2
		});
		expect(ctrl.clearSelection).not.toHaveBeenCalled();
	});

	it('represents unsolved saved cases without borrowing the live solution', async () => {
		const { ctrl, app, saved } = host();
		app.studyView = { ...saved, solution: null };
		const adapter = createTellegenWebMcpAdapter(ctrl);
		expect(await adapter.inspectCase(signal())).toMatchObject({
			state_id: saved.id,
			solution: null
		});
		const result = await adapter.queryNetwork(
			{ caseId: 'case-a', elementKind: 'bus', direction: 'desc', limit: 1 },
			signal()
		);
		expect(result.elements).toMatchObject([{ price: null, demand_mw: 18 }]);
		await expect(
			Promise.resolve().then(() =>
				adapter.queryNetwork(
					{
						caseId: 'case-a',
						elementKind: 'bus',
						sortBy: 'price',
						direction: 'desc',
						limit: 1
					},
					signal()
				)
			)
		).rejects.toMatchObject({ code: 'METRIC_UNAVAILABLE' });
	});

	it('rejects live reset and edits while a saved state is displayed', async () => {
		const { ctrl, live } = host();
		const adapter = createTellegenWebMcpAdapter(ctrl);
		await expect(
			adapter.resetCase({ caseId: live.id, expectedRevision: 'study-1:state-1' }, signal())
		).rejects.toMatchObject({ code: 'SAVED_STATE_READ_ONLY' });
		await expect(
			adapter.updateCase(
				{
					caseId: live.id,
					expectedRevision: 'study-1:state-1',
					mode: 'increment',
					demand: [{ busId: '1', deltaMw: 5 }],
					ratings: []
				},
				signal()
			)
		).rejects.toMatchObject({ code: 'SAVED_STATE_READ_ONLY' });
		expect(live.deltas).toEqual({ 1: 9 });
	});

	it('selects the requested case through the controller and exits saved-state inspection', async () => {
		const { ctrl, app } = host();
		const adapter = createTellegenWebMcpAdapter(ctrl);
		const listed = await adapter.cases!.listCases({ offset: 0, limit: 1 }, signal());
		expect(listed).toMatchObject({
			cases: [{ case_id: 'case-a' }],
			next_offset: 1,
			total: 2
		});
		const next = await adapter.cases!.listCases({ offset: 1, limit: 1 }, signal());
		expect(next).toMatchObject({
			cases: [{ case_id: 'case-b' }],
			next_offset: null
		});
		expect(
			await adapter.cases!.selectCase(
				{ caseId: 'case-b', expectedRevision: String(listed.revision) },
				signal()
			)
		).toMatchObject({ case_id: 'case-b', selected: true, state_id: null });
		expect(ctrl.activateCase).toHaveBeenCalledWith('case-b');
		expect(app.studyView).toBeNull();
	});

	it('keeps unavailable configured cases in the catalogue and rejects selection', async () => {
		const { ctrl, app } = host();
		Object.assign(app.cases[1], {
			network: null,
			unavailableReason: 'Case data is missing'
		});
		const adapter = createTellegenWebMcpAdapter(ctrl);
		const listed = await adapter.cases!.listCases({ offset: 1, limit: 1 }, signal());
		expect(listed).toMatchObject({
			total: 2,
			cases: [
				{
					case_id: 'case-b',
					availability: 'unavailable',
					reason: 'Case data is missing'
				}
			]
		});
		await expect(adapter.cases!.selectCase({ caseId: 'case-b' }, signal())).rejects.toMatchObject({
			code: 'CASE_UNAVAILABLE',
			message: 'Case data is missing'
		});
		expect(ctrl.activateCase).not.toHaveBeenCalled();
		expect(app.studyView?.id).toBe('state-1');
	});

	it('rejects cancelled, stale, and unknown case selections before changing the view', async () => {
		const { ctrl, app } = host();
		const adapter = createTellegenWebMcpAdapter(ctrl);
		await expect(
			adapter.cases!.selectCase({ caseId: 'case-b', expectedRevision: 'old' }, signal())
		).rejects.toMatchObject({ code: 'STALE_REVISION' });
		await expect(adapter.cases!.selectCase({ caseId: 'missing' }, signal())).rejects.toMatchObject({
			code: 'CASE_NOT_FOUND'
		});
		const abort = new AbortController();
		abort.abort();
		await expect(
			adapter.cases!.selectCase({ caseId: 'case-b' }, abort.signal)
		).rejects.toMatchObject({ name: 'AbortError' });
		expect(ctrl.activateCase).not.toHaveBeenCalled();
		expect(app.studyView?.id).toBe('state-1');
	});

	it('reports unsolved distribution data without inventing prices', async () => {
		const { ctrl, app } = host();
		const multi = {
			id: 'dist-1',
			label: 'Feeder',
			placed: true,
			graph: {
				buses: [{ id: 'source', terminals: ['a'], load_kw: 1200, gen_kw: 3000 }],
				edges: []
			},
			view: { buses: [], edges: [] }
		};
		Object.assign(app, {
			studyView: null,
			activeCaseId: null,
			activeMultiId: multi.id,
			activeMulti: multi,
			multiCases: [multi]
		});
		const adapter = createTellegenWebMcpAdapter(ctrl);
		expect(await adapter.cases!.listCases({ offset: 0, limit: 10 }, signal())).toMatchObject({
			cases: expect.arrayContaining([
				{
					case_id: 'dist-1',
					name: 'Feeder',
					kind: 'distribution',
					availability: 'ready',
					calculation: 'display_only',
					selected: true
				}
			])
		});
		expect(await adapter.inspectCase(signal())).toMatchObject({
			case_id: multi.id,
			editable: false,
			calculation: 'multiconductor_ac_pf',
			can_solve: false
		});
		expect(
			await adapter.queryNetwork(
				{ caseId: multi.id, elementKind: 'bus', direction: 'desc', limit: 1 },
				signal()
			)
		).toMatchObject({ elements: [{ element_id: 'source', demand_mw: 1.2 }] });
		await expect(
			Promise.resolve().then(() =>
				adapter.queryNetwork(
					{
						caseId: multi.id,
						elementKind: 'bus',
						sortBy: 'price',
						direction: 'desc',
						limit: 1
					},
					signal()
				)
			)
		).rejects.toMatchObject({ code: 'METRIC_UNAVAILABLE' });
	});

	it('checks queued selection cancellation immediately before dispatch', async () => {
		const { ctrl, app } = host();
		let release!: () => void;
		vi.mocked(ctrl.activateCase).mockImplementationOnce(async (id) => {
			app.studyView = null;
			app.activeCaseId = id;
			await new Promise<void>((resolve) => {
				release = resolve;
			});
		});
		const adapter = createTellegenWebMcpAdapter(ctrl);
		const first = adapter.cases!.selectCase({ caseId: 'case-b' }, signal());
		await Promise.resolve();
		const abort = new AbortController();
		const second = adapter.cases!.selectCase({ caseId: 'case-a' }, abort.signal);
		abort.abort();
		release();
		await first;
		await expect(second).rejects.toMatchObject({ name: 'AbortError' });
		expect(ctrl.activateCase).toHaveBeenCalledTimes(1);
		expect(app.activeCaseId).toBe('case-b');
	});
});

it('solves the displayed MC case through its controller and queries terminal volts', async () => {
	const { ctrl, app } = host();
	const mc = {
		id: 'mc-case',
		label: 'Feeder',
		revisionGeneration: 0,
		settings: new CaseSettings(),
		moduleJson: '{}',
		summary: { mc_pf_enabled: true, mc_pf_supported: true },
		solveMs: 12,
		graph: {
			buses: [{ id: 'src', terminals: ['a'], load_kw: 0, gen_kw: 0 }],
			edges: []
		},
		result: null as unknown
	};
	Object.assign(app, {
		studyView: null,
		activeCaseId: null,
		activeMultiId: mc.id,
		activeMulti: mc
	});
	const solve = vi.fn(async () => {
		const result = {
			converged: true,
			iterations: 3,
			physical_kcl_residual: 1e-8,
			scaled_kcl_residual: 0.1,
			terminal_count: 1
		};
		mc.result = result;
		mc.revisionGeneration++;
		return result;
	});
	// Terminal values arrive as interleaved numeric arrays.
	const terminalTable = vi.fn(async () => ({
		ids: [['src', 'a']],
		voltages: Float64Array.of(230, 0),
		currents: Float64Array.of(1, 0)
	}));
	Object.assign(ctrl, { solveMultiCase: solve, multiTerminalTable: terminalTable });
	const adapter = createTellegenWebMcpAdapter(ctrl);
	await expect(
		adapter.solveMulticonductorPowerFlow!(
			{ caseId: mc.id, expectedRevision: 'old', maxIterations: 10 },
			signal()
		)
	).rejects.toMatchObject({ code: 'STALE_REVISION' });
	expect(solve).not.toHaveBeenCalled();
	const initial = await adapter.inspectCase(signal());
	const solved = await adapter.solveMulticonductorPowerFlow!(
		{
			caseId: mc.id,
			expectedRevision: String(initial.revision),
			maxIterations: 10
		},
		signal()
	);
	expect(solved).toMatchObject({
		converged: true,
		terminal_count: 1,
		revision: 'mc:mc-case:1',
		units: { voltage: 'V', lmp: null }
	});
	const values = await adapter.queryNetwork(
		{
			caseId: mc.id,
			elementKind: 'bus',
			sortBy: 'voltage_v',
			direction: 'desc',
			limit: 1
		},
		signal()
	);
	expect(values).toMatchObject({
		elements: [
			{
				element_id: 'src',
				voltage_v: 230,
				terminal_values: [{ terminal: 'a', voltage_v: 230, current_a: 1 }]
			}
		]
	});
	// A committed solve still has a receipt if the user changes views before delivery.
	Object.assign(ctrl, {
		solveMultiCase: async () => {
			const result = await solve();
			app.activeMulti = null;
			await ctrl.activateCase('case-b');
			return result;
		}
	});
	const next = await adapter.solveMulticonductorPowerFlow!(
		{ caseId: mc.id, expectedRevision: String(solved.revision) },
		signal()
	);
	expect(next).toMatchObject({
		case_id: mc.id,
		revision: 'mc:mc-case:2',
		units: { voltage: 'V', lmp: null }
	});
	expect(app.activeCaseId).toBe('case-b');
});
