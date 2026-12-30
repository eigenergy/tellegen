import { render } from 'svelte/server';
import { describe, expect, it } from 'vitest';
import type { McOpfInventory, McOpfReport } from '@tellegen/engine';
import McDispatchResult from '../src/lib/components/McDispatchResult.svelte';
import McOpfSettings from '../src/lib/components/McOpfSettings.svelte';
import { DistributionOpf } from '../src/lib/controller/mc-opf.svelte.js';
import { MulticonductorCase } from '../src/lib/state.svelte.js';

type Zone = McOpfReport['scaling_zones'][number];
const source: Zone = {
	buses: ['source', 'feeder'],
	voltage_base_v: 6350,
	power_base_va: 1e6,
	power_rule: 'source_zone',
	weakly_based: false
};
const rated: Zone = {
	buses: ['town', 'street', 'house'],
	voltage_base_v: 230,
	power_base_va: 46_000,
	power_rule: 'branch_ampacity',
	weakly_based: false
};
const unrated: Zone = {
	buses: ['farm', 'shed'],
	voltage_base_v: 240,
	power_base_va: 25_000,
	power_rule: 'transformer_rating',
	weakly_based: true
};
const point: McOpfReport['point'] = {
	method: 'ivr',
	iterations: 12,
	source_kw: 1,
	line_losses_w: 5,
	nodes: [],
	conductors: []
};

const inventory: McOpfInventory = {
	calculation: 'inspect',
	default_objective: 'source_import',
	selection_required: false,
	scope: null,
	channels: []
};
const makeStudy = () =>
	new DistributionOpf(
		new MulticonductorCase({
			id: 'dock',
			label: 'Dock',
			fileName: 'dock.json',
			input: 'network',
			coordsKind: 'planar',
			graph: { buses: [], edges: [] },
			summary: {} as ConstructorParameters<typeof MulticonductorCase>[0]['summary']
		}),
		{
			probeMcOpfWorker: async () => true,
			inspectMcOpf: async () => inventory,
			solveMcOpf: async () => Promise.reject(new Error('not used'))
		}
	);

function html(scaling_zones: Zone[]): string {
	const report: McOpfReport = {
		calculation: 'mc_ac_opf',
		status: 'nonlinear_solution',
		stop_reason: null,
		objective: 'source_import',
		objective_value: 1,
		setpoints: [],
		baseline: null,
		baseline_error: null,
		checked: null,
		check_error: null,
		analysis: {
			network_limits: [],
			device_bounds: [],
			findings: [],
			voltage_errors: [],
			line_errors: [],
			max_voltage_error_v: 0,
			max_current_error_a: 0,
			unmatched_terminals: 0,
			unmatched_conductors: 0,
			unchecked_limits: 0,
			hidden_violations: 0
		},
		scope: null,
		reference: null,
		start: 'case',
		point,
		marginal_status: null,
		scaling_zones,
		max_residual: 1e-9
	};
	return render(McDispatchResult, {
		props: { study: makeStudy(), report }
	}).body;
}
const cells = (body: string) =>
	[...body.matchAll(/<tr[^>]*>(.*?)<\/tr>/gs)]
		.map(([, row]) => [...row.matchAll(/<td[^>]*>(.*?)<\/td>/gs)].map(([, cell]) => text(cell)))
		.filter((row) => row.length);
const text = (markup: string) =>
	markup
		.replace(/<!--.*?-->/gs, '')
		.replace(/<[^>]*>/g, '')
		.replace(/\s+/g, ' ')
		.trim();

describe('the zone bases of a nonlinear dispatch', () => {
	it('lists every zone with its bases and the rule that set them', () => {
		const body = html([source, rated, unrated]);
		expect(text(body)).toContain('Numerical coordinates: 3 zones');
		const rows = cells(body);
		expect(rows.map((row) => row[0])).toEqual(['source', 'town', 'farm']);
		expect(rows.map((row) => row[1])).toEqual(['2', '3', '2']);
		expect(rows.map((row) => row[4])).toEqual([
			'fixed, source zone',
			'line ratings',
			'transformer rating'
		]);
		expect(rows[1][2]).toMatch(/^230\D/);
		expect(rows[1][3]).toMatch(/^46\D/);
	});

	it('warns outside the collapsed list, from the flag in the report', () => {
		const body = html([source, unrated]);
		const warning = body.indexOf('no rated line or switch');
		expect(warning).toBeGreaterThan(-1);
		expect(warning).toBeLessThan(body.indexOf('<details'));
		expect(text(body)).toContain('1 zone has no rated line or switch.');
		expect(text(html([unrated, { ...unrated, buses: ['mill', 'barn'] }]))).toContain(
			'2 zones have no rated line or switch.'
		);
		// The panel does not work the rule out again.
		expect(html([source, { ...unrated, weakly_based: false }])).not.toContain('no rated line');
	});

	it('shows neither without zones', () => {
		const body = html([]);
		expect(body).not.toContain('Numerical coordinates');
		expect(body).not.toContain('no rated line');
	});
});

it('says what the zone settings compare and when the fixed base stays', async () => {
	const study = makeStudy();
	await study.choose('mc_ac_opf', { url: 'worker', current: () => true, enabled: () => true });
	study.coordinates = 'zonal_ampacity';
	const body = text(render(McOpfSettings, { props: { study } }).body);
	expect(body).toContain('Low voltage up to (V, line to line)');
	expect(body).toContain('no isolating transformer touches it');
});
