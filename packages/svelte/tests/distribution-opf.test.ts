import { describe, expect, it, vi } from 'vitest';
import type {
	BrowserMcPfSession,
	McOpfInventory,
	McOpfPoint,
	McOpfReport,
	McOpfRequest
} from '@tellegen/engine';
import { DistributionOpf, dispatchId } from '../src/lib/controller/mc-opf.svelte.js';
import {
	available,
	dispatchMarks,
	dispatchPowers,
	markValue
} from '../src/lib/diagram/dispatch-marks.js';
import { binding, compareViews, deviceIndex } from '../src/lib/diagram/dispatch-insights.js';
import { dispatchBar } from '../src/lib/diagram/phase-bars.js';
import { snapshotFromMcOpf } from '../src/lib/diagram/dispatch.js';
import { MulticonductorCase } from '../src/lib/state.svelte.js';

const target = { kind: 'generator' as const, device: 'roof', channel: 0 };
const inventory: McOpfInventory = {
	calculation: 'inspect',
	default_objective: 'source_import',
	selection_required: false,
	scope: null,
	channels: [
		{
			target,
			bus: 'load',
			terminals: ['a'],
			baseline_w: 250,
			baseline_var: 0,
			active_w: [0, 1000],
			reactive_var: [-500, 500],
			rating_va: 1200,
			rating_a: null
		}
	]
};
const point: McOpfPoint = {
	method: 'lin_dist3_flow',
	iterations: 8,
	source_kw: 1,
	line_losses_w: null,
	nodes: [
		{ bus: 'head', terminal: 'a', voltage_v: 230, angle_rad: null },
		{ bus: 'load', terminal: 'a', voltage_v: 224, angle_rad: null }
	],
	conductors: [
		{
			kind: 'line',
			device: 'run',
			conductor: 0,
			from: { bus: 'head', terminal: 'a', p_w: 1000, q_var: 100, current_a: 4.4 },
			to: { bus: 'load', terminal: 'a', p_w: -1000, q_var: -100, current_a: 4.5 }
		}
	]
};
const ac: McOpfPoint = {
	...point,
	method: 'power_flow',
	line_losses_w: 12,
	nodes: [
		...point.nodes.map((n) => ({ ...n, angle_rad: 0 })),
		{ bus: 'load', terminal: 'n', voltage_v: 1, angle_rad: 0 }
	],
	conductors: [
		{ ...point.conductors[0], from: { ...point.conductors[0].from, p_w: 1012, current_a: 5.1 } }
	]
};
const report: McOpfReport = {
	calculation: 'mc_linear_opf',
	status: 'linear_estimate',
	stop_reason: null,
	reference: 'baseline',
	start: null,
	objective: 'source_import',
	objective_value: 1,
	scope: null,
	analysis: {
		device_bounds: [],
		network_limits: [
			{
				target: {
					owner: 'line',
					element: 'run',
					channel: 0,
					terminals: ['a', 'a'],
					location: 'from'
				},
				quantity: 'current_a',
				side: 'upper',
				state: 'interior',
				value: 4.4,
				limit: 5,
				marginal: 0,
				checked: 5.1,
				checked_violation: true,
				hidden_violation: true
			}
		],
		findings: [],
		voltage_errors: [],
		line_errors: [],
		max_voltage_error_v: 0,
		max_current_error_a: 0.7,
		unmatched_terminals: 1,
		unmatched_conductors: 0,
		hidden_violations: 1,
		unchecked_limits: 0
	},
	setpoints: [],
	baseline: ac,
	baseline_error: null,
	checked: ac,
	check_error: null,
	point,
	marginal_status: null,
	scaling_zones: [],
	max_residual: 1e-12
};

describe('distribution dispatch snapshots', () => {
	const buses = [
		{
			id: 'load',
			terminals: ['a', 'n'],
			neutral: 'n',
			limits: { phaseNeutral: { min: [200], max: [245] } }
		},
		{ id: 'isolated', terminals: ['a'] }
	];
	const edge = {
		id: 'run',
		from: 'load',
		to: 'head',
		fromTerminals: ['a', 'n'],
		toTerminals: ['a', 'n'],
		inService: true
	};
	const branches = [
		{ ...edge, kind: 'line' },
		{ ...edge, kind: 'switch' }
	];
	it('respects the rated end and separates voltage references across views', () => {
		const { points, zones } = compareViews(report, { buses, branches });
		for (const [i, p] of points.entries()) expect(p.peak).toBeCloseTo([102, 88, 102][i]);
		expect(points.map((p) => p.losses)).toEqual([12, null, 12]);
		expect(zones).toEqual(['phase–neutral', 'phase–ground']);
		expect(points.map((p) => p.violations)).toEqual([1, 0, 1]);
		const both = structuredClone(report);
		both.analysis.network_limits[0].target.location = 'both';
		expect(snapshotFromMcOpf(both, 'point', buses, branches)?.branches[0].loading).toBe(90);
		both.analysis.network_limits[0].limit = 0;
		expect(snapshotFromMcOpf(both, 'point', buses, branches)?.branches[0].loading).toBeNull();
	});
	it('addresses device limits by class, name, channel and axis', () => {
		const r = structuredClone(report);
		r.setpoints = [
			{
				target,
				bus: 'load',
				terminals: ['a'],
				baseline_w: 250,
				baseline_var: 0,
				active_w: 500,
				reactive_var: 0,
				bounds_w: [300, 500],
				bounds_var: [0, 0]
			}
		];
		r.analysis.device_bounds = [
			{
				...r.analysis.network_limits[0],
				target: {
					owner: 'generator',
					element: 'roof',
					channel: 0,
					terminals: ['a'],
					location: 'coil'
				},
				quantity: 'active_w',
				state: 'weakly_active',
				marginal: -0.0001
			}
		];
		const idx = deviceIndex(r);
		const row = r.setpoints[0];
		expect(binding(idx.range(row, 'active_w').upper)).toBe(true);
		expect(idx.range(row, 'reactive_var').upper).toBeUndefined();
		for (const changed of [
			{ ...target, kind: 'inverter' as const },
			{ ...target, channel: 1 }
		])
			expect(idx.range({ ...row, target: changed }, 'active_w').upper).toBeUndefined();
		expect(idx.address(r.analysis.device_bounds[0].target)).toEqual({ kind: 'bus', id: 'load' });
		expect(idx.address(r.analysis.network_limits[0].target)).toEqual({ kind: 'edge', id: 'run' });
	});
	it('preserves the sign and three significant figures of small errors', () => {
		expect(markValue(0.014694, true)).toBe('+0.0147');
		expect(markValue(-0.00000008113)).toBe('-8.11e-8');
	});
	it('compares terminal magnitudes and loading in separate units and rejects unavailable modes', () => {
		const r = structuredClone(report);
		r.baseline!.nodes[1].voltage_v = 221;
		const solved = snapshotFromMcOpf(r, 'point', buses, branches)!;
		const layer = dispatchMarks(r, 'change', { buses, branches }, solved);
		expect(layer.busScale).toBe(3);
		expect(layer.buses[0]?.text).toMatch(/a \+3(?:\.0*)? V/);
		expect(layer.edges[0]?.value).toBeCloseTo(-14);
		expect(layer.edgeScale).toBeCloseTo(14);
		expect(layer.edges[1]).toBeUndefined();
		expect(layer.buses[1]).toBeUndefined();
		expect(available('change', r)).toBe(true);
		expect(available('change', { ...r, baseline: null })).toBe(false);
		expect(available('ac-error', { ...r, checked: null })).toBe(false);
		expect(available('binding', { ...r, status: 'stopped' })).toBe(false);
	});
	it('keeps the sign of the largest current error and marks an AC violation before a tight limit', () => {
		const r = structuredClone(report);
		r.analysis.line_errors = [
			{
				device: 'run',
				kind: 'line',
				conductor: 0,
				from_active_error_w: 0,
				to_active_error_w: 0,
				from_reactive_error_var: 0,
				to_reactive_error_var: 0,
				from_current_error_a: 0.12,
				to_current_error_a: -0.18
			}
		];
		const solved = snapshotFromMcOpf(r, 'point', buses, branches)!;
		const error = dispatchMarks(r, 'ac-error', { buses, branches }, solved);
		expect(error.edges[0]?.value).toBe(-0.18);
		expect(error.edges[0]?.text).toContain('1T');
		r.analysis.network_limits.unshift({
			...r.analysis.network_limits[0],
			state: 'at_limit',
			checked_violation: false,
			hidden_violation: false
		});
		const active = dispatchMarks(r, 'binding', { buses, branches }, solved);
		expect(active.edges[0]?.state).toBe('violation');
		expect(active.edges[0]?.text).toContain('!');
		expect(active.edges[1]).toBeUndefined();
	});
	it('projects generation per equipment class and sums changes at a shared bus', () => {
		const r = structuredClone(report);
		const first = {
			target,
			bus: 'load',
			terminals: ['a'],
			baseline_w: 100,
			baseline_var: 2,
			active_w: 120,
			reactive_var: 8,
			bounds_w: [80, 140] as [number, number],
			bounds_var: [0, 10] as [number, number]
		};
		r.setpoints = [first, { ...first, target: { ...target, kind: 'inverter' }, reactive_var: 4 }];
		const view = dispatchPowers(r, 'point');
		expect(view.get(JSON.stringify(['generator', 'roof']))).toEqual({ p: -120, q: -8 });
		expect(view.get(JSON.stringify(['ibr', 'roof']))).toEqual({ p: -120, q: -4 });
		expect(view.has('roof')).toBe(false);
		expect(dispatchPowers(r, 'baseline').get(JSON.stringify(['generator', 'roof']))).toEqual({
			p: -100,
			q: -2
		});
		const solved = snapshotFromMcOpf(r, 'point', buses, branches)!;
		expect(dispatchMarks(r, 'change-q', { buses, branches }, solved).buses[0]?.value).toBe(8);
	});
	it('places the marker and brackets at fixed and narrow bounds', () => {
		expect(dispatchBar(0, 0, 0, 0)).toEqual({ lower: 50, upper: 50, baseline: 50, marker: 50 });
		expect(dispatchBar(300, 500, 250, 500)).toEqual({
			lower: 20,
			upper: 100,
			baseline: 0,
			marker: 100
		});
	});
	it('keeps magnitude-only estimates grounded and never fabricates a neutral, angle or loss', () => {
		const result = snapshotFromMcOpf(report, 'point', buses, branches)!;
		expect(result.kind).toBe('opf-linear');
		expect(result.buses[0].pairs).toEqual([
			{ pair: ['a', 'ground'], zone: 'phase–ground', volts: 224, min: null, max: null }
		]);
		expect(result.buses[1].pairs).toEqual([]);
		expect(result.branches[0].ends[0]?.p).toBe(-1);
		expect(result.branches[0].loading).toBeCloseTo(88);
		expect(result.branches[0].loss).toBeNull();
		expect(result.branches[1].ends).toEqual([null, null]);
	});
	it('reads a measured neutral, both signed ends and the worse terminal current', () => {
		const result = snapshotFromMcOpf(report, 'checked', buses, branches)!;
		expect(result.buses[0].pairs[0]).toMatchObject({
			zone: 'phase–neutral',
			volts: 223,
			min: 200,
			max: 245
		});
		expect(result.branches[0].loading).toBeCloseTo(102);
		expect(result.branches[0].loss?.p).toBeCloseTo(0.012);
		expect(snapshotFromMcOpf({ ...report, checked: null }, 'checked', buses, branches)).toBeNull();
	});
});

function setup() {
	const c = new MulticonductorCase({
		id: 'dock',
		label: 'Dock',
		fileName: 'dock.json',
		input: 'network',
		coordsKind: 'planar',
		graph: { buses: [], edges: [] },
		summary: {} as ConstructorParameters<typeof MulticonductorCase>[0]['summary']
	});
	const host = { url: 'worker', current: () => true, enabled: () => true };
	const api = {
		probeMcOpfWorker: vi.fn(async () => true),
		inspectMcOpf: vi.fn(async () => inventory),
		solveMcOpf: vi.fn(async (_url: string, _json: string, _request: McOpfRequest) => report)
	};
	return { c, api, host, study: new DistributionOpf(c, api) };
}

describe('case-local dispatch', () => {
	it('reads the current edited session and keeps PF state intact through refinement', async () => {
		const { c, api, study, host } = setup();
		const inputModule = vi.fn(async () => 'edited');
		c.mcSession = { inputModule } as unknown as BrowserMcPfSession;
		await study.choose('mc_linear_opf', host);
		expect(api.inspectMcOpf).toHaveBeenCalledWith('worker', 'edited', expect.anything());
		study.toggle(inventory.channels[0], true);
		const selected = study.enabled[dispatchId(target)];
		selected.active_w = [0, 900];
		expect(await study.run()).toBe(true);
		expect(api.solveMcOpf.mock.calls[0][1]).toBe('edited');
		expect(api.solveMcOpf.mock.calls[0][2].dispatch?.controls?.[0].active_w).toEqual([0, 900]);
		expect(study.report?.status).toBe('linear_estimate');
		api.solveMcOpf.mockResolvedValueOnce({
			...report,
			calculation: 'mc_ac_opf',
			status: 'nonlinear_solution'
		});
		expect(await study.run(true)).toBe(true);
		expect(api.solveMcOpf.mock.calls[1][2]).toMatchObject({
			calculation: 'mc_ac_opf',
			options: { start: 'refine', linear: { reference: 'baseline' } }
		});
		expect(inputModule).toHaveBeenCalledTimes(3);
		expect(c.mcInput).toBe('network');
		expect(c.result).toBeNull();
		expect(c.solving).toBe(false);
		c.mcEditRevision++;
		expect(study.report).toBeNull();
		expect(study.inventory).toBeNull();
	});
	it('sends the numerical coordinates only when they differ from the default', async () => {
		const { study, host, api } = setup();
		await study.choose('mc_ac_opf', host);
		expect(await study.run()).toBe(true);
		const sent = () => {
			const request = api.solveMcOpf.mock.calls.at(-1)![2];
			return request.calculation === 'mc_ac_opf' ? request.options?.options : undefined;
		};
		expect(sent()).not.toHaveProperty('scaling');
		study.coordinates = 'zonal_ampacity';
		study.lowVoltage = 690;
		expect(study.report).toBeNull();
		expect(await study.run()).toBe(true);
		expect(sent()?.scaling).toEqual({
			zonal_ampacity: {
				fixed_power_base_va: 1e6,
				fallback_power_base_va: 1e6,
				low_voltage_threshold_v: 690
			}
		});
		study.coordinates = 'per_unit';
		study.perUnitPower = 0;
		expect(await study.run()).toBe(false);
		expect(study.problem).toMatch(/positive power bases/);
		study.restoreDefaults();
		expect(study.coordinates).toBe('global');
		expect(study.problem).toBe('');
	});
	it('rejects invalid ranges and hides a response when the request changes', async () => {
		const { study, host, api } = setup();
		await study.choose('mc_linear_opf', host);
		study.toggle(inventory.channels[0], true);
		const row = study.enabled[dispatchId(target)];
		row.active_w[0] = 1001;
		expect(await study.run()).toBe(false);
		expect(api.solveMcOpf).not.toHaveBeenCalled();
		row.active_w[0] = 0;
		expect(await study.run()).toBe(true);
		study.reference = 'source_propagated';
		expect(study.report).toBeNull();
	});
	it('withholds source-less equipment until a selection and ignores stale replies', async () => {
		const { study, host, c, api } = setup();
		api.inspectMcOpf.mockResolvedValueOnce({ ...inventory, selection_required: true });
		await study.choose('mc_ac_opf', host);
		expect(await study.run()).toBe(false);
		study.energizedOnly = true;
		const late = Promise.withResolvers<McOpfReport>();
		api.solveMcOpf.mockImplementationOnce(() => late.promise);
		const pending = study.run();
		c.revisionGeneration++;
		late.resolve(report);
		expect(await pending).toBe(false);
		expect(c.solving).toBe(false);
		expect(study.report).toBeNull();
	});
	it('stops while loading the reactor and fails closed on an old download', async () => {
		const { study, host, c, api } = setup();
		const gate = Promise.withResolvers<boolean>();
		api.probeMcOpfWorker.mockImplementationOnce(() => gate.promise);
		const pending = study.choose('mc_linear_opf', host);
		study.stop();
		gate.resolve(true);
		await pending;
		expect(api.inspectMcOpf).not.toHaveBeenCalled();
		expect(c.solving).toBe(false);
		api.probeMcOpfWorker.mockResolvedValueOnce(false);
		await study.inspect();
		expect(study.error).toMatch(/unavailable/);
		expect(study.inventory).toBeNull();
	});
});
