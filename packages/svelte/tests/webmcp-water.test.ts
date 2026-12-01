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

function host(enabled = true) {
	const c = new WaterCase({ id: 'water-1', label: 'Test', fileName: 't.inp', text: '', network });
	const app = {
		waterEnabled: enabled,
		waterCases: [c],
		activeWaterId: 'water-1' as string | null,
		get activeWater() {
			return this.waterCases.find((w) => w.id === this.activeWaterId) ?? null;
		},
		preferences: { subscribe: () => () => {} }
	};
	const water = {
		configured: true,
		activate: vi.fn(),
		stop: vi.fn(),
		selectNode: vi.fn((_: string, id: string) => (c.selectedNodeId = id)),
		selectLink: vi.fn(),
		simulate: vi.fn(async () => c.setRun({ ...simulation })),
		schedule: vi.fn()
	};
	const ctrl = { app, water } as unknown as Controller;
	const adapter = createWaterWebMcpAdapter(ctrl, (op) => op());
	return { c, app, water, adapter };
}

const signal = () => new AbortController().signal;

describe('water WebMCP adapter', () => {
	it('describes the displayed case and lists open ones when none is displayed', async () => {
		const { app, adapter } = host();
		expect(await adapter.inspect({}, signal())).toMatchObject({
			case_id: 'water-1',
			nodes: { junctions: 2, reservoirs: 1, tanks: 0 },
			links: { pipes: 1, pumps: 1, valves: 0 },
			demand_lps: 4,
			duration_h: 2
		});
		app.activeWaterId = null;
		expect(await adapter.inspect({}, signal())).toMatchObject({
			displayed: null,
			open: [{ case_id: 'water-1', label: 'Test' }]
		});
	});

	it('refuses while water is off', () => {
		const { adapter } = host(false);
		expect(adapter.available()).toBe(false);
		expect(() => adapter.inspect({}, signal())).toThrow(TellegenToolError);
	});

	it('passes the chosen instant method to the run', async () => {
		const { c, adapter } = host();
		await adapter.simulate({ caseId: 'water-1', method: 'nc' }, signal());
		expect(c.simulationMethod).toBe('Nc');
		await adapter.simulate({ caseId: 'water-1' }, signal());
		expect(c.simulationMethod).toBe('Automatic');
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
		expect(c.simulationMethod).toBe('Automatic');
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
		const { water, adapter } = host();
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
		expect(water.stop).toHaveBeenCalled();
	});
});
