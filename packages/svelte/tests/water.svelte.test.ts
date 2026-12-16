import { waterMapDetail } from '../src/lib/water-map.js';
import { describe, expect, it } from 'vitest';
import type { SimulationStep, WaterCase as WaterNetwork } from '@tellegen/engine';
import {
	WaterCase,
	durationLabel,
	elapsedLabel,
	looksProjected,
	placeWaterView,
	waterCoordsKind,
	waterHead,
	waterRunScale,
	waterStepAt,
	type WaterRun
} from '../src/lib/water.svelte.js';
import { scheduleProblem } from '../src/lib/controller/water-actions.svelte.js';
import {
	NO_PRESSURE,
	UNDEFINED_PRESSURE,
	waterLinkTip,
	waterNodeTip,
	waterShown
} from '../src/lib/water-style.js';

const node = (id: string, kind: 'junction' | 'reservoir' | 'tank', x: number, y: number) => ({
	id,
	kind,
	x,
	y,
	elevation: kind === 'junction' ? 10 : 0,
	demand: kind === 'junction' ? 0.01 : 0,
	fixed_head: kind === 'junction' ? null : 50
});
const link = (id: string, from: string, to: string) => ({
	id,
	kind: 'pipe' as const,
	from,
	to,
	vertices: [],
	closed: false,
	check_valve: false,
	length: 100,
	diameter: 0.3,
	roughness: 100,
	minor_loss: 0,
	curve: null,
	power: null,
	speed: null,
	valve: null,
	setting: null
});

function network(coords: [number, number][]): WaterNetwork {
	return {
		title: ['Test'],
		flow_units: 'LPS',
		headloss: 'H-W',
		duration: 7200,
		hydraulic_step: 3600,
		pattern_step: 3600,
		nodes: [
			node('R', 'reservoir', ...coords[0]!),
			node('J1', 'junction', ...coords[1]!),
			node('J2', 'junction', ...coords[2]!)
		],
		links: [link('P1', 'R', 'J1'), link('P2', 'J1', 'J2')],
		tanks: [],
		pumps: [],
		controls: 0,
		rules: false,
		diagnostics: [],
		unsupported: null,
		map_units: 'none',
		crs: null,
		geo: null
	};
}

const step = (time: number, heads: number[], flows: number[]): SimulationStep => ({
	time,
	heads,
	flows,
	emitter_flows: heads.map(() => 0),
	solver: 'Content',
	residuals: {} as SimulationStep['residuals'],
	tank_closed: []
});

describe('elapsedLabel', () => {
	it('counts days from one and shows the time of day', () => {
		expect(elapsedLabel(0)).toBe('Day 1 00:00');
		expect(elapsedLabel(6 * 3600 + 30 * 60)).toBe('Day 1 06:30');
		expect(elapsedLabel(86_400 + 3600)).toBe('Day 2 01:00');
		expect(elapsedLabel(45)).toBe('Day 1 00:00:45');
		expect(elapsedLabel(86_400 + 3601)).toBe('Day 2 01:00:01');
	});
});

describe('durationLabel', () => {
	it('preserves individual seconds and short final steps', () => {
		expect(durationLabel(0)).toBe('0 s');
		expect(durationLabel(1)).toBe('1 s');
		expect(durationLabel(45)).toBe('45 s');
		expect(durationLabel(225)).toBe('3 min 45 s');
		expect(durationLabel(3661)).toBe('1 h 1 min 1 s');
	});

	it('reads minutes, hours, and whole days', () => {
		expect(durationLabel(1800)).toBe('30 min');
		expect(durationLabel(86_400)).toBe('24 h');
		expect(durationLabel(7 * 86_400)).toBe('7 days');
		expect(durationLabel(2.5 * 86_400)).toBe('60 h');
	});
});

describe('waterStepAt', () => {
	it('uses the timestamps of events and partial periods', () => {
		const steps = [0, 45, 47, 90, 105].map((t) => step(t, [], []));
		expect([0, 44, 45, 46, 47, 88, 90, 104, 105, 108].map((t) => waterStepAt(steps, t))).toEqual([
			0, 0, 1, 1, 2, 2, 3, 3, 4, 4
		]);
	});
});

describe('water placement', () => {
	it('reads small longitude and latitude extents as geographic', () => {
		const net = network([
			[153.0, -27.5],
			[153.01, -27.5],
			[153.02, -27.49]
		]);
		expect(waterCoordsKind(net)).toBe('geographic');
		const c = new WaterCase({
			id: 'w',
			label: 'W',
			fileName: 'w.inp',
			text: '',
			network: net
		});
		expect(c.placed).toBe(true);
		expect(c.view?.links[0]?.path).toEqual([
			[153.0, -27.5],
			[153.01, -27.5]
		]);
	});

	it('fits a planar drawing at the placement point', () => {
		const net = network([
			[0, 0],
			[1000, 0],
			[2000, 500]
		]);
		expect(waterCoordsKind(net)).toBe('planar');
		const view = placeWaterView(net, 'planar', { lon: 10, lat: 50 });
		expect(view.nodes).toHaveLength(3);
		for (const n of view.nodes) {
			expect(Math.abs(n.lon - 10)).toBeLessThan(1);
			expect(Math.abs(n.lat - 50)).toBeLessThan(1);
		}
	});
});

describe('placement by map units and coordinate system', () => {
	const mga: [number, number][] = [
		[478982, 7870391],
		[479482, 7870391],
		[479982, 7870891]
	];

	it('treats MGA metres as planar, hinting at a coordinate system', () => {
		const net = network(mga);
		expect(waterCoordsKind(net)).toBe('planar');
		expect(looksProjected(net)).toBe(true);
		expect(
			looksProjected(
				network([
					[0, 0],
					[1000, 0],
					[2000, 500]
				])
			)
		).toBe(false);
	});

	it('draws converted coordinates where they are', () => {
		const net = {
			...network([
				[146.8, -19.26],
				[146.805, -19.26],
				[146.81, -19.255]
			]),
			crs: {
				code: 'EPSG:7855',
				name: 'GDA2020 / MGA zone 55',
				source: 'caller'
			}
		};
		expect(waterCoordsKind(net)).toBe('geographic');
		expect(looksProjected(net)).toBe(false);
	});

	it('follows the backdrop units', () => {
		// DEGREES spanning more than the heuristic allows are still geographic.
		const wide = {
			...network([
				[140, -20],
				[146, -20],
				[150, -25]
			]),
			map_units: 'degrees' as const
		};
		expect(waterCoordsKind(wide)).toBe('geographic');
		// Small METERS coordinates are not longitude and latitude.
		const metres = {
			...network([
				[1, 1],
				[2, 1],
				[2, 2]
			]),
			map_units: 'meters' as const
		};
		expect(waterCoordsKind(metres)).toBe('planar');
	});

	it('moves a case onto the map when its coordinate system is named', () => {
		const c = new WaterCase({
			id: 'w',
			label: 'W',
			fileName: 'w.inp',
			text: '',
			network: network(mga)
		});
		expect(c.placed).toBe(false);
		c.reproject({
			...network([
				[146.8, -19.26],
				[146.805, -19.26],
				[146.81, -19.255]
			]),
			crs: {
				code: 'EPSG:7855',
				name: 'GDA2020 / MGA zone 55',
				source: 'caller'
			}
		});
		expect(c.coordsKind).toBe('geographic');
		expect(c.view?.nodes[0]).toMatchObject({ lon: 146.8, lat: -19.26 });
	});
});

describe('the case run scale', () => {
	it('folds a growing run to the same ranges as a full pass', () => {
		const net = network([
			[0, 0],
			[1, 0],
			[2, 0]
		]);
		const c = new WaterCase({
			id: 'w',
			label: 'W',
			fileName: 'w.inp',
			text: '',
			network: net
		});
		const nodes = ['R', 'J1', 'J2'];
		const links = ['P1', 'P2'];
		const steps = [step(0, [50, 40, 30], [0.02, -0.01])];
		const run = (s: SimulationStep[]): WaterRun => ({
			kind: 'simulation',
			nodes,
			links,
			steps: s,
			events: [],
			duration: 7200,
			status: 'running',
			notes: [],
			detail: null
		});
		c.setRun(run(steps.slice()));
		expect(c.runScale).toEqual({
			minPressure: 20,
			maxPressure: 30,
			maxFlow: 0.02
		});
		steps.push(step(3600, [50, 45, 5], [0.03, 0.005]));
		c.setRun(run(steps.slice()));
		expect(c.runScale).toEqual(waterRunScale(run(steps), net));
		// A different run starts afresh.
		c.setRun({
			...run([step(0, [50, 41, 39], [0.001, 0.001])]),
			nodes: [...nodes]
		});
		expect(c.runScale).toEqual({
			minPressure: 29,
			maxPressure: 31,
			maxFlow: 0.001
		});
	});
});

describe('waterRunScale', () => {
	it('excludes only masked heads in run order and restores them on reconnection', () => {
		const net = network([
			[0, 0],
			[1, 0],
			[2, 0]
		]);
		const j2 = net.nodes[2]!;
		j2.demand = 0;
		const c = new WaterCase({
			id: 'w',
			label: 'W',
			fileName: 'w.inp',
			text: '',
			network: net
		});
		const disconnected = {
			...step(45, [10, 50, 10], [0, 0]),
			undefined_heads: [0, 2]
		};
		const run: WaterRun = {
			kind: 'simulation',
			nodes: ['J2', 'R', 'J1'],
			links: ['P1', 'P2'],
			steps: [disconnected],
			events: [],
			duration: 105,
			status: 'running',
			notes: [],
			detail: null
		};
		c.setRun(run);
		expect(c.runScale).toEqual({
			minPressure: null,
			maxPressure: null,
			maxFlow: 0
		});
		const shown = waterShown(c)!;
		expect(shown.head('J1')).toBeNull();
		expect(shown.head('R')).toBe(50);
		expect(shown.pressure('J2', j2.elevation)).toBeNull();
		expect(shown.pressureColor('J2', j2.elevation)).toEqual(UNDEFINED_PRESSURE);
		expect(waterNodeTip(c, j2).lines.join('\n')).toContain('Head undefined\nPressure undefined');

		c.setRun({
			...run,
			steps: [disconnected, step(90, [30, 50, 40], [0.01, -0.02])]
		});
		c.stepIndex = 1;
		expect(c.runScale).toEqual({
			minPressure: 20,
			maxPressure: 30,
			maxFlow: 0.02
		});
		expect(waterShown(c)?.pressure('J2', j2.elevation)).toBe(20);
		expect(waterNodeTip(c, j2).lines.join('\n')).toContain('Pressure 20');
		c.stepIndex = 0;
		expect(waterShown(c)?.head('J2')).toBeNull();
	});

	it('preserves real zero head and zero pressure in older runs', () => {
		const net = network([
			[0, 0],
			[1, 0],
			[2, 0]
		]);
		const c = new WaterCase({
			id: 'w',
			label: 'W',
			fileName: 'w.inp',
			text: '',
			network: net
		});
		const instant = step(0, [0, 10, 20], [0, 0]);
		expect(waterHead(instant, 0)).toBe(0);
		expect(waterHead({ ...instant, undefined_heads: [] }, 0)).toBe(0);
		c.setRun({
			kind: 'simulation',
			nodes: ['R', 'J1', 'J2'],
			links: ['P1', 'P2'],
			steps: [instant],
			events: [],
			duration: 0,
			status: 'done',
			notes: [],
			detail: null
		});
		expect(waterShown(c)?.pressure('J1', 10)).toBe(0);
		expect(waterShown(c)?.pressureColor('J1', 10)).toEqual(NO_PRESSURE);
		expect(waterNodeTip(c, net.nodes[1]!).lines.join('\n')).toContain('Pressure 0');
	});

	it('spans junction pressure and the largest flow over every step', () => {
		const net = network([
			[0, 0],
			[1, 0],
			[2, 0]
		]);
		const run: WaterRun = {
			kind: 'simulation',
			nodes: ['R', 'J1', 'J2'],
			links: ['P1', 'P2'],
			steps: [step(0, [50, 40, 30], [0.02, -0.01]), step(3600, [50, 45, 5], [0.03, 0.005])],
			events: [],
			duration: 7200,
			status: 'done',
			notes: [],
			detail: null
		};
		// Junctions sit at 10 m; the reservoir's head is not a pressure.
		expect(waterRunScale(run, net)).toEqual({
			minPressure: -5,
			maxPressure: 35,
			maxFlow: 0.03
		});
	});
});

it('keeps names as plain text in shared tooltips', () => {
	const text = waterNodeTip(null, node('<node & "J">', 'junction', 0, 0));
	expect(text.title).toContain('<node & "J">');
	const pump = {
		...link('P', 'R', '<J>'),
		kind: 'pump' as const,
		curve: '<curve>'
	};
	const detail = waterLinkTip(null, pump);
	expect(detail.lines.join(' ')).toContain('<J>');
	expect(detail.lines.join(' ')).toContain('<curve>');
});

describe('switching between a simulation and a schedule', () => {
	const run = (kind: 'simulation' | 'schedule', times: number[]): WaterRun => ({
		kind,
		nodes: ['R', 'J1', 'J2'],
		links: ['P1', 'P2'],
		steps: times.map((t) => step(t, [50, 40, 30], [0.02, 0.01])),
		events: [],
		duration: 7200,
		status: 'done',
		notes: [],
		detail: null
	});

	it('keeps both runs and shows the instant at or before the current time', () => {
		const c = new WaterCase({
			id: 'w',
			label: 'W',
			fileName: 'w.inp',
			text: '',
			network: network([
				[0, 0],
				[1, 0],
				[2, 0]
			])
		});
		c.setRun(run('simulation', [0, 1800, 3600, 5400]));
		c.stepIndex = 2;
		c.setRun(run('schedule', [0, 3600]), false);
		expect(c.shown).toBe('simulation');
		c.show('schedule');
		expect(c.run?.kind).toBe('schedule');
		expect(c.step?.time).toBe(3600);
		c.stepIndex = 0;
		c.show('simulation');
		expect(c.step?.time).toBe(0);
		expect(c.simulation).not.toBeNull();
	});

	it('restyles when another run of as many steps is shown', () => {
		const c = new WaterCase({
			id: 'w',
			label: 'W',
			fileName: 'w.inp',
			text: '',
			network: network([
				[0, 0],
				[1, 0],
				[2, 0]
			])
		});
		c.setRun(run('simulation', [0, 3600]));
		c.setRun(run('schedule', [0, 3600]), false);
		c.stepIndex = 1;
		const simulation = waterShown(c)?.key;
		c.show('schedule');
		c.stepIndex = 1;
		expect(waterShown(c)?.key).not.toBe(simulation);
	});
});

describe('scheduleProblem', () => {
	it('maps the panel options onto the engine problem', () => {
		expect(
			scheduleProblem({
				speeds: [{ pump: '9', min: 0.5, max: 1.2 }],
				prices: 'Network',
				minPressure: 14,
				tanksRecover: false,
				formulation: 'ncd',
				bound: true
			})
		).toEqual({
			energy: {
				efficiency: 'Network',
				min_pressure: 14,
				speeds: [{ pump: '9', min: 0.5, max: 1.2 }]
			},
			prices: 'Network',
			tanks_recover: false
		});
	});
});

describe('the experimental gate', () => {
	it('hides open water cases while Experimental is off, and restores them', async () => {
		const { AppState } = await import('../src/lib/state.svelte.js');
		const app = new AppState();
		app.waterConfigured = true;
		app.preferences.update({ experimental: true }, false);
		const c = new WaterCase({
			id: 'w',
			label: 'W',
			fileName: 'w.inp',
			text: '',
			network: network([
				[0, 0],
				[0.001, 0],
				[0.002, 0]
			])
		});
		app.addWater(c);
		expect(app.activeWater).toBe(c);
		c.tools.allow();
		const grant = c.tools.signal;
		app.activeWaterId = null;
		expect(grant?.aborted).toBe(true);
		app.activeWaterId = c.id;
		expect(c.tools.signal).toBeUndefined();
		c.tools.allow();
		const other = c.tools.signal;
		app.studyView = {} as NonNullable<typeof app.studyView>;
		expect(other?.aborted).toBe(true);
		app.studyView = null;
		expect(c.tools.signal).toBeUndefined();
		app.preferences.update({ experimental: false }, false);
		expect(app.activeWater).toBeNull();
		expect(app.waterCases).toHaveLength(1);
		app.preferences.update({ experimental: true }, false);
		expect(app.activeWater).toBe(c);
	});

	it('requires a new map grant after a geometry change and blocks mixed cases', async () => {
		const { AppState, LocalCase } = await import('../src/lib/state.svelte.js');
		const app = new AppState();
		const maps = app.mapPrivacy;
		maps.initialize({ getItem: () => null } as unknown as Storage, () => true);
		app.waterConfigured = true;
		app.preferences.update({ experimental: true }, false);
		const c = new WaterCase({
			id: 'w',
			label: 'Hill',
			fileName: 'w.inp',
			text: '',
			network: network([
				[0, 0],
				[0.001, 0],
				[0.002, 0]
			])
		});
		app.addWater(c);
		expect(maps.view).toEqual({ kind: 'case', label: 'Hill' });
		expect(maps.allowed).toBe(false);
		maps.setAllowed(maps.offer, true);
		expect(maps.allowed).toBe(true);
		c.reproject(
			network([
				[-86, 34],
				[-86.1, 34],
				[-86.2, 34]
			])
		);
		expect(maps.allowed).toBe(false);
		maps.setAllowed(maps.offer, true);
		const example = new LocalCase({
			id: 'x',
			label: 'public',
			fileName: 'x.m',
			view: { buses: [], branches: [] }
		});
		maps.markExampleGeometry(example);
		app.activeWaterId = null;
		app.addLocal(example);
		expect(maps.view.kind).toBe('mixed');
		expect(maps.offer).toBeNull();
		expect(maps.allowed).toBe(false);
		app.removeWater(c.id);
		expect(maps.allowed).toBe(true);
	});
	it('does not place, or fall back to, a hidden water case', async () => {
		const { AppState } = await import('../src/lib/state.svelte.js');
		const app = new AppState();
		app.waterConfigured = true;
		app.preferences.update({ experimental: true }, false);
		// Planar: it waits for a click on the map.
		const c = new WaterCase({
			id: 'w',
			label: 'W',
			fileName: 'w.inp',
			text: '',
			network: network([
				[0, 0],
				[1000, 0],
				[2000, 500]
			])
		});
		const other = new WaterCase({
			id: 'w2',
			label: 'W2',
			fileName: 'w2.inp',
			text: '',
			network: c.network
		});
		app.addWater(other);
		app.addWater(c);
		expect(app.placingId).toBe('w');
		app.preferences.update({ experimental: false }, false);
		expect(app.placingId).toBeNull();
		// Closing the hidden active case does not activate the other one.
		app.removeWater('w');
		expect(app.activeWaterId).toBeNull();
		expect(app.placingWaterId).toBeNull();
	});

	it('needs a host that supplies the water engine', async () => {
		const { AppState } = await import('../src/lib/state.svelte.js');
		const app = new AppState();
		app.preferences.update({ experimental: true }, false);
		expect(app.waterEnabled).toBe(false);
		app.waterConfigured = true;
		expect(app.waterEnabled).toBe(true);
	});
});

describe('dense water networks', () => {
	it('keeps sources, selected equipment and both ends of a visible bend without mutating the study', () => {
		const n = network([
			[179.999999, 12],
			[-179.999999, 12],
			[-179.99999, 12]
		]);
		const view = placeWaterView(n, 'geographic', { lon: 0, lat: 0 });
		expect(waterMapDetail(view, 3, null, null)).toBe(view);
		const a = view.links[0]!;
		const b = view.links[1]!;
		const pump = { ...b, kind: 'pump' as const, id: 'pump' };
		const loop = {
			...a,
			id: 'loop',
			path: [a.path[0]!, [179.9, 12], [179.9000001, 12], a.path[1]!] as [number, number][]
		};
		const dense = {
			nodes: [
				...view.nodes,
				...Array.from({ length: 2100 }, (_, i) => ({
					...view.nodes[1]!,
					id: 'pipe-' + i
				}))
			],
			links: [
				a,
				b,
				pump,
				{ ...a, id: 'check', check_valve: true },
				{ ...a, id: 'shut', closed: true },
				loop
			]
		};
		const detail = waterMapDetail(dense, 10, 'J2', b.id);
		expect(detail.nodes.map((n) => n.id)).toEqual(['R', 'J1', 'J2']);
		expect(detail.links.map((l) => l.id)).toEqual([b.id, 'pump', 'check', 'shut', 'loop']);
		expect(detail.links.at(-1)!.path).toEqual([a.path[0], [179.9, 12], a.path[1]]);
		expect(loop.path).toHaveLength(4);
		expect(dense.links[0]).toBe(a);
		expect(waterMapDetail(dense, 21, null, null).links[0]).toBe(a);
	});
});
