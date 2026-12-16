import { describe, expect, it, vi } from 'vitest';
import type {
	BrowserMcPfSession,
	McOpfInventory,
	McOpfPoint,
	McOpfReport,
	McOpfRequest
} from '@tellegen/engine';
import { DistributionOpf, dispatchId } from '../src/lib/controller/mc-opf.svelte.js';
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
	it('keeps magnitude-only estimates grounded and never fabricates a neutral, angle or loss', () => {
		const result = snapshotFromMcOpf(report, 'point', buses, branches)!;
		expect(result.kind).toBe('opf-linear');
		expect(result.buses[0].pairs).toEqual([
			{ pair: ['a', 'ground'], zone: 'phase–ground', volts: 224, min: null, max: null }
		]);
		expect(result.buses[1].pairs).toEqual([]);
		expect(result.branches[0].ends[0]?.p).toBe(-1);
		expect(result.branches[0].loading).toBeCloseTo(90);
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
