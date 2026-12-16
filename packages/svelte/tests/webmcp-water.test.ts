import { describe, expect, it, vi } from 'vitest';
import type { SimulationStep, WaterCase as WaterNetwork } from '@tellegen/engine';
import { TellegenToolError } from '@tellegen/webmcp';
import type { Controller } from '../src/lib/controller.svelte.js';
import { WaterCase, type WaterRun } from '../src/lib/water.svelte.js';
import { createWaterWebMcpAdapter } from '../src/lib/webmcp-water.js';

const node = (id: string, kind: 'junction' | 'reservoir' | 'tank', elevation: number) => ({
	id,
	kind,
	x: null,
	y: null,
	elevation,
	demand: kind === 'junction' ? 0.002 : 0,
	fixed_head: kind === 'junction' ? null : 60
});
const link = (id: string, kind: 'pipe' | 'pump', from: string, to: string) => ({
	id,
	kind,
	from,
	to,
	vertices: [],
	closed: false,
	check_valve: false,
	length: kind === 'pipe' ? 100 : null,
	diameter: kind === 'pipe' ? 0.2 : null,
	roughness: null,
	minor_loss: null,
	curve: null,
	power: null,
	speed: null,
	valve: null,
	setting: null
});
const network: WaterNetwork = {
	title: ['T'],
	flow_units: 'LPS',
	headloss: 'H-W',
	duration: 7200,
	hydraulic_step: 3600,
	pattern_step: 3600,
	nodes: [node('R', 'reservoir', 0), node('J1', 'junction', 10), node('J2', 'junction', 30)],
	links: [link('PU', 'pump', 'R', 'J1'), link('P1', 'pipe', 'J1', 'J2')],
	tanks: [],
	pumps: ['PU'],
	controls: 0,
	rules: false,
	diagnostics: [],
	unsupported: null,
	map_units: 'none',
	crs: null,
	geo: null
};
const step = (time: number, heads: number[], flows: number[]): SimulationStep => ({
	time,
	heads,
	flows,
	emitter_flows: [0, 0, 0],
	solver: 'Content',
	residuals: {} as SimulationStep['residuals'],
	tank_closed: []
});
const simulation: WaterRun = {
	kind: 'simulation',
	nodes: ['R', 'J1', 'J2'],
	links: ['PU', 'P1'],
	steps: [step(0, [60, 50, 40], [0.01, 0.004]), step(3600, [60, 45, 32], [0.02, 0.009])],
	events: [],
	duration: 7200,
	status: 'done',
	notes: [],
	detail: null
};

function host(enabled = true, preauthorized = true) {
	const c = new WaterCase({ id: 'water-1', label: 'Test', fileName: 't.inp', text: '', network });
	const detachReview = c.tools.attachReview();
	if (preauthorized) {
		c.tools.allow();
		vi.spyOn(c.tools, 'review').mockResolvedValue('approved');
	}
	const app = {
		waterEnabled: enabled,
		waterCases: [c],
		activeWaterId: 'water-1' as string | null,
		get activeWater() {
			return this.waterCases.find((w) => w.id === this.activeWaterId) ?? null;
		},
		preferences: { subscribe: () => () => {} }
	};
	// The stop of the run the adapter started, as `stopper` hands it out.
	const stopRun = vi.fn();
	const water = {
		configured: true,
		activate: vi.fn(),
		stop: vi.fn(),
		stopper: vi.fn(() => stopRun),
		selectNode: vi.fn((_: string, id: string) => (c.selectedNodeId = id)),
		selectLink: vi.fn(),
		simulate: vi.fn(async () => c.setRun({ ...simulation })),
		schedule: vi.fn()
	};
	const ctrl = { app, water } as unknown as Controller;
	const adapter = createWaterWebMcpAdapter(ctrl, (op) => op());
	return { c, app, water, adapter, stopRun, detachReview };
}

const signal = () => new AbortController().signal;

describe('water WebMCP adapter', () => {
	it('describes only a displayed and explicitly shared case', async () => {
		const { app, adapter } = host();
		expect(await adapter.inspect({}, signal())).toMatchObject({
			case_id: 'water-1',
			nodes: { junctions: 2, reservoirs: 1, tanks: 0 },
			links: { pipes: 1, pumps: 1, valves: 0 },
			demand_lps: 4,
			duration_h: 2
		});
		app.activeWaterId = null;
		expect(() => adapter.inspect({}, signal())).toThrow('allow water access');
		expect(() => adapter.inspect({ caseId: 'water-1' }, signal())).toThrow('allow water access');
	});

	it('reports a busy or unavailable review without starting a calculation', async () => {
		const { c, water, adapter, detachReview } = host(true, false);
		c.tools.allow();
		const run = () => adapter.simulate({ caseId: c.id }, signal());
		const first = run();
		await expect(run()).rejects.toMatchObject({ code: 'BUSY' });
		detachReview();
		await expect(first).rejects.toMatchObject({ code: 'CANCELLED' });
		await expect(run()).rejects.toMatchObject({ code: 'CASE_UNAVAILABLE' });
		expect(water.simulate).not.toHaveBeenCalled();
	});

	it('revokes pending review without exposing any private case names', async () => {
		const { c, water, adapter } = host(true, false);
		expect(() => adapter.inspect({}, signal())).toThrow('allow water access');
		expect(() =>
			adapter.query({ caseId: 'water-1', elementKind: 'node', limit: 1 }, signal())
		).toThrow('allow water access');
		c.tools.allow();
		const action = adapter.simulate({ caseId: c.id }, signal());
		expect(c.tools.pending?.title).toBe('Run water simulation');
		const old = c.tools.pending;
		c.tools.revoke();
		c.tools.allow();
		old?.answer(true);
		await expect(action).rejects.toMatchObject({ code: 'CANCELLED' });
		expect(c.tools.pending).toBeNull();
		expect(water.simulate).not.toHaveBeenCalled();
	});

	it('confirms the reviewed action only and allows undo before another manual result', async () => {
		const { c, adapter } = host(true, false);
		c.tools.allow();
		const request = { caseId: 'water-1', elementKind: 'node' as const, elementId: 'J1' };
		const action = adapter.select(request, signal());
		expect(c.tools.pending?.details).toEqual(['node J1']);
		request.elementId = 'J2';
		c.tools.pending?.answer(true);
		await action;
		expect(c.selectedNodeId).toBe('J1');
		c.tools.undo();
		expect(c.selectedNodeId).toBeNull();
		const stale = adapter.simulate({ caseId: c.id }, signal());
		c.setRun({ ...simulation });
		c.tools.pending?.answer(true);
		await expect(stale).rejects.toMatchObject({ code: 'STALE_CASE' });
		expect(c.tools.canUndo).toBe(false);
	});

	it('excludes undefined heads from pressures and minima', async () => {
		const { c, water, adapter } = host();
		const index = simulation.nodes.indexOf('J2');
		water.simulate.mockImplementationOnce(async () =>
			c.setRun({
				...simulation,
				steps: simulation.steps.map((s) => ({ ...s, undefined_heads: [index] }))
			})
		);
		const report = await adapter.simulate({ caseId: c.id }, signal());
		expect(report.lowest_pressure).toMatchObject({ node: 'J1' });
		expect(
			await adapter.query(
				{ caseId: c.id, elementKind: 'node', elementIds: ['J2'], limit: 1 },
				signal()
			)
		).toMatchObject({ rows: [{ id: 'J2', pressure_m: null, head_m: null }] });
	});

	it('refuses unknown elements before review and never restores a manual selection', async () => {
		const { c, water, adapter } = host(true, false);
		c.tools.allow();
		await expect(
			adapter.select({ caseId: c.id, elementKind: 'node', elementId: 'X\u202eY' }, signal())
		).rejects.toMatchObject({ code: 'ELEMENT_NOT_FOUND' });
		expect(c.tools.pending).toBeNull();
		water.simulate.mockImplementationOnce(async () => {
			c.selectedNodeId = 'J1';
			c.setRun({ ...simulation });
		});
		const request = adapter.simulate({ caseId: c.id }, signal());
		c.tools.pending!.answer(true);
		await request;
		c.tools.undo();
		expect(c.selectedNodeId).toBe('J1');
		expect(c.simulation).toBeNull();
	});

	it('refuses to replace an outstanding bound or return another run', async () => {
		const { c, water, adapter } = host();
		c.setRun({
			...simulation,
			kind: 'schedule',
			schedule: { bound: 'running' } as NonNullable<WaterRun['schedule']>
		});
		await expect(adapter.simulate({ caseId: c.id }, signal())).rejects.toMatchObject({
			code: 'BUSY'
		});
		c.schedule = null;
		water.simulate.mockImplementationOnce(async () => {
			c.runSequence++;
			await Promise.resolve();
			c.runSequence++;
			c.setRun({ ...simulation });
		});
		await expect(adapter.simulate({ caseId: c.id }, signal())).rejects.toMatchObject({
			code: 'STALE_CASE'
		});
		expect(c.tools.canUndo).toBe(false);
	});

	it('refuses while water is off', () => {
		const { adapter } = host(false);
		expect(adapter.available()).toBe(false);
		expect(() => adapter.inspect({}, signal())).toThrow(TellegenToolError);
	});

	it("runs with the chosen method and leaves the panel's choice alone", async () => {
		const { c, water, adapter } = host();
		const seen: string[] = [];
		water.simulate.mockImplementation(async () => {
			seen.push(c.simulationMethod);
			c.setRun({ ...simulation });
		});
		c.simulationMethod = 'Gga';
		await adapter.simulate({ caseId: 'water-1', method: 'nc' }, signal());
		await adapter.simulate({ caseId: 'water-1' }, signal());
		expect(seen).toEqual(['Nc', 'Gga']);
		expect(c.simulationMethod).toBe('Gga');
	});

	it('refuses a busy case, and a call cancelled in the queue, without switching to it', async () => {
		const { c, app, water, adapter } = host();
		c.setRun({ ...simulation, status: 'running' });
		await expect(adapter.simulate({ caseId: 'water-1' }, signal())).rejects.toMatchObject({
			code: 'BUSY'
		});
		app.activeWaterId = null;
		const abort = new AbortController();
		abort.abort();
		c.setRun({ ...simulation });
		await expect(adapter.simulate({ caseId: 'water-1' }, abort.signal)).rejects.toThrow();
		expect(water.activate).not.toHaveBeenCalled();
		expect(water.simulate).not.toHaveBeenCalled();
	});

	it('fails a run whose case was closed meanwhile', async () => {
		const { app, water, adapter } = host();
		water.simulate.mockImplementationOnce(async () => {
			app.waterCases = [];
		});
		await expect(adapter.simulate({ caseId: 'water-1' }, signal())).rejects.toMatchObject({
			code: 'CASE_NOT_FOUND'
		});
	});

	it('names the queried IDs that are not in the case', async () => {
		const { adapter } = host();
		await adapter.simulate({ caseId: 'water-1' }, signal());
		const found = await adapter.query(
			{ caseId: 'water-1', elementKind: 'node', elementIds: ['J1', 'nope'], limit: 5 },
			signal()
		);
		expect(found).toMatchObject({
			status: 'done',
			total: 1,
			missing_count: 1,
			missing_ids: ['nope']
		});
	});

	it('simulates and summarises the run, then queries an instant', async () => {
		const { c, adapter } = host();
		const summary = await adapter.simulate({ caseId: 'water-1' }, signal());
		expect(summary).toMatchObject({
			case_id: 'water-1',
			status: 'done',
			instants: 2,
			lowest_pressure: { m: 2, node: 'J2', time_h: 1 },
			max_flow_lps: 20,
			solvers: { content: 2 }
		});
		// The panel's default, untouched by a run that names no method.
		expect(c.simulationMethod).toBe('Gga');
		c.stepIndex = 0;
		const rows = await adapter.query(
			{
				caseId: 'water-1',
				elementKind: 'node',
				kinds: ['junction'],
				sortBy: 'pressure_m',
				direction: 'asc',
				limit: 5,
				timeH: 1.5
			},
			signal()
		);
		expect(rows).toMatchObject({
			run: 'simulation',
			time_h: 1,
			total: 2,
			rows: [
				{ id: 'J2', pressure_m: 2 },
				{ id: 'J1', pressure_m: 35 }
			]
		});
		const links = await adapter.query(
			{ caseId: 'water-1', elementKind: 'link', sortBy: 'flow_lps', direction: 'desc', limit: 1 },
			signal()
		);
		// The shown instant (the first) when no time is named.
		expect(links).toMatchObject({ time_h: 0, rows: [{ id: 'PU', flow_lps: 10 }] });
	});

	it('uses the displayed instant across runs with different time steps', async () => {
		const { c, adapter } = host();
		const schedule: WaterRun = {
			...simulation,
			kind: 'schedule',
			steps: [
				step(0, [60, 50, 40], [0.005, 0]),
				step(1200, [60, 45, 33], [0.017, 0]),
				step(5400, [60, 45, 32], [0.022, 0])
			]
		};
		c.setRun(schedule);
		c.setRun(simulation);
		c.stepIndex = 1;
		const request = { caseId: c.id, elementKind: 'link' as const, elementIds: ['PU'], limit: 1 };
		expect(await adapter.query({ ...request, run: 'schedule' }, signal())).toMatchObject({
			time_h: 1200 / 3600,
			rows: [{ flow_lps: 17 }]
		});
		c.shown = 'schedule';
		c.stepIndex = 1;
		expect(await adapter.query({ ...request, run: 'simulation' }, signal())).toMatchObject({
			time_h: 0,
			rows: [{ flow_lps: 10 }]
		});
	});
	it('round trips the instant of a sub-minute hydraulic event', async () => {
		const { c, adapter } = host();
		c.setRun({ ...simulation, steps: simulation.steps.map((s, i) => ({ ...s, time: 43 * i })) });
		c.stepIndex = 1;
		const report = await adapter.inspect({}, signal());
		const shown = report.shown as { time_h: number };
		expect(shown.time_h).toBe(43 / 3600);
		const rows = await adapter.query(
			{ caseId: c.id, elementKind: 'node', elementIds: ['J2'], limit: 1, timeH: shown.time_h },
			signal()
		);
		expect(rows).toMatchObject({ time_h: 43 / 3600, rows: [{ id: 'J2', pressure_m: 2 }] });
	});

	it('selects without toggling an element already selected', async () => {
		const { water, adapter } = host();
		await adapter.select({ caseId: 'water-1', elementKind: 'node', elementId: 'J1' }, signal());
		await adapter.select({ caseId: 'water-1', elementKind: 'node', elementId: 'J1' }, signal());
		expect(water.selectNode).toHaveBeenCalledTimes(1);
		await expect(
			adapter.select({ caseId: 'water-1', elementKind: 'link', elementId: 'nope' }, signal())
		).rejects.toThrow('not in the case');
	});

	it('names unknown pumps and stops a cancelled run', async () => {
		const { water, adapter, stopRun } = host();
		await expect(
			adapter.schedule(
				{
					caseId: 'water-1',
					variableSpeedPumps: [{ pump: 'X', min: 0.5, max: 1 }],
					minimize: 'energy',
					minPressureM: 0,
					tanksRecover: true,
					formulation: 'nc',
					lowerBound: false
				},
				signal()
			)
		).rejects.toThrow('not a pump');
		const abort = new AbortController();
		water.simulate.mockImplementationOnce(async () => {
			abort.abort();
		});
		await expect(adapter.simulate({ caseId: 'water-1' }, abort.signal)).rejects.toThrow();
		// Only the run it started: never `stop`, which stops whatever runs.
		expect(stopRun).toHaveBeenCalled();
		expect(water.stop).not.toHaveBeenCalled();
	});

	it('counts fixed-speed pump hours from power without inventing a multiplier', async () => {
		const { c, water, adapter } = host();
		water.schedule.mockImplementation(async () =>
			c.setRun(
				{
					...simulation,
					kind: 'schedule',
					steps: simulation.steps.map((s, i) => ({
						...s,
						speeds: [],
						pump_power: [['PU', i ? 0 : 1500]]
					})),
					schedule: {
						formulation: 'Nc',
						energy_kwh: 1.5,
						cost: 1.5,
						water_cost: 0,
						prices: 'Unit',
						bound: null,
						tanks: [],
						fit_errors: [],
						refits: 0,
						iterations: 1
					}
				} as WaterRun,
				false
			)
		);
		const result = await adapter.schedule(
			{
				caseId: 'water-1',
				minimize: 'energy',
				minPressureM: 0,
				tanksRecover: true,
				formulation: 'nc',
				lowerBound: false,
				variableSpeedPumps: []
			},
			signal()
		);
		expect(result).toMatchObject({
			pumps: [{ pump: 'PU', energy_kwh: 1.5, running_h: 1, mean_running_speed: null }]
		});
		expect(water.schedule).toHaveBeenCalledWith(c, expect.objectContaining({ speeds: [] }));
		expect(c.tools.review).toHaveBeenCalledWith(
			'Optimise pump schedule',
			expect.arrayContaining([
				expect.stringContaining('timed controls at each period start'),
				expect.stringContaining('skip pressure and tank-level switches'),
				expect.stringContaining('Each pump keeps its speed for the period')
			]),
			expect.any(AbortSignal)
		);
	});

	it('keeps the largest summaries within the tool output budget', async () => {
		// Imported identifiers may exceed the length of EPANET file identifiers.
		const id = (k: string, i: number) => `${k}${i}`.padEnd(110, 'x');
		const pumps = Array.from({ length: 12 }, (_, i) => id('PU', i));
		const tanks = Array.from({ length: 8 }, (_, i) => id('T', i));
		const nodes = [
			node(id('R', 0), 'reservoir', 0),
			...tanks.map((t) => node(t, 'tank', 5)),
			...Array.from({ length: 12 }, (_, i) => node(id('J', i), 'junction', 10))
		];
		const links = [
			...pumps.map((p, i) => link(p, 'pump', id('R', 0), id('J', i))),
			...Array.from({ length: 12 }, (_, i) => link(id('P', i), 'pipe', id('J', i), tanks[i % 8]!))
		];
		const big: WaterNetwork = {
			...network,
			nodes,
			links,
			pumps,
			tanks: tanks.map((t) => ({ id: t }) as WaterNetwork['tanks'][number])
		};
		const { c, water, adapter } = host();
		c.reproject(big);
		expect(c.tools.signal).toBeUndefined();
		c.tools.allow();
		const heads = nodes.map(() => 123.456789);
		const flows = links.map(() => -0.0123456);
		const long = 'n'.repeat(400);
		const steps = Array.from({ length: 50 }, (_, k) => ({
			...step(k * 3600, heads, flows),
			solver: (['Gga', 'Content', 'Nc'] as const)[k % 3]!,
			speeds: pumps.map((p) => [p, 0.987654] as [string, number]),
			pump_power: pumps.map((p) => [p, 98765.4321] as [string, number])
		}));
		const run = (kind: 'simulation' | 'schedule'): WaterRun => ({
			kind,
			nodes: nodes.map((n) => n.id),
			links: links.map((l) => l.id),
			steps,
			events: Array.from({ length: 30 }, () => ({}) as WaterRun['events'][number]),
			duration: 50 * 3600,
			status: 'done',
			notes: [long, long, long],
			detail: null
		});
		water.simulate.mockImplementation(async () => c.setRun(run('simulation')));
		water.schedule.mockImplementation(async () =>
			c.setRun(
				{
					...run('schedule'),
					schedule: {
						formulation: 'Ncd',
						energy_kwh: 123456.789,
						cost: 98765.4321,
						water_cost: 1234.5,
						prices: 'Network',
						bound: { error: long },
						tanks: [],
						fit_errors: [],
						refits: 3,
						iterations: 12345
					}
				} as WaterRun,
				false
			)
		);
		const size = (v: unknown) => JSON.stringify({ ok: true, data: v }).length;
		const simulated = await adapter.simulate({ caseId: 'water-1' }, signal());
		const scheduled = await adapter.schedule(
			{
				caseId: 'water-1',
				minimize: 'cost',
				minPressureM: 0,
				tanksRecover: true,
				formulation: 'ncd',
				lowerBound: true
			},
			signal()
		);
		const queried = await adapter.query(
			{
				caseId: 'water-1',
				run: 'simulation',
				elementKind: 'link',
				elementIds: [pumps[0]!, ...Array.from({ length: 9 }, (_, i) => 'q'.repeat(120) + i)],
				limit: 10
			},
			signal()
		);
		const rows = await adapter.query(
			{ caseId: 'water-1', run: 'schedule', elementKind: 'link', limit: 10 },
			signal()
		);
		for (const v of [simulated, scheduled, queried, rows])
			expect(size(v)).toBeLessThanOrEqual(1450);
	});
});
