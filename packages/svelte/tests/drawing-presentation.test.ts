import { expect, it } from 'vitest';
import type { Network, Solution } from '@tellegen/engine';
import { studyDiagramSolution } from '../src/lib/diagram/study-solution.js';
import {
	createDrawing,
	drawingLabel,
	parseDrawing,
	restoreDrawing
} from '../src/lib/diagram/drawing.js';
import {
	connectionLabel,
	connectionStroke,
	drawingResults,
	objectStroke,
	resultLines,
	showConnection,
	showObject,
	type DrawingPresentation
} from '../src/lib/diagram/drawing-presentation.js';

const network = {
	buses: [1, 2].map((id) => ({
		id,
		lon: id,
		lat: 1,
		base_kv: id === 1 ? 110 : 0,
		vmin_pu: 0.95,
		vmax_pu: 1.05,
		substation: id
	})),
	branches: [{ id: 4, from: 1, to: 2, status: 1, path: [] }]
} as Network;
const solution: Solution = {
	objective: null,
	prices: [{ bus: 1, value: 45 }],
	vm: [
		{ bus: 1, value: 1.08 },
		{ bus: 2, value: 0.91 }
	],
	va: [{ bus: 1, value: -Math.PI / 6 }],
	w: [],
	flows: [
		{
			branch: 4,
			mw: 10,
			qf: -2,
			loading: 1.1,
			loading_info: { basis: 'mva', rating: 100, rating_source: 'stated' }
		}
	],
	dispatch: []
};

it('retains legacy choices, accepts per-bus overrides and converts quantities using the current solve', () => {
	const d = createDrawing(network, 'Test');
	const [a, b] = d.objects;
	const settings: DrawingPresentation = {
		busFields: ['voltage', 'angle', 'price'],
		angle: '°',
		price: '¢/kWh',
		voltage: 'kV'
	};
	const live = drawingResults(solution, network);
	expect(resultLines(a, settings, live)).toEqual([
		'Bus 1',
		'118.800 kV',
		'−30.000 °',
		'4.50 ¢/kWh'
	]);
	expect(resultLines(b, settings, live)).toEqual([
		'Bus 2',
		'voltage unavailable',
		'angle unavailable',
		'price unavailable'
	]);
	a.field = 'voltage';
	expect(drawingLabel(a, solution)).toBe('Bus 1: 1.080 pu');
	expect(resultLines(a, settings, live)).toEqual(['Bus 1: 118.800 kV']);
	a.field = 'price';
	expect(drawingLabel(a, solution)).toBe('Bus 1: 45.00 $/MWh');
	a.resultFields = ['angle'];
	a.precision = 2;
	expect(resultLines(a, {}, live)).toEqual(['Bus 1: −0.52 rad']);
	a.resultFields = [];
	expect(resultLines(a, settings, live)).toEqual(['Bus 1']);
});

it('derives voltage from squared results and leaves missing DC and invalid magnitudes unavailable', () => {
	const [a] = createDrawing(network, 'Test').objects;
	a.field = 'voltage';
	for (const formulation of ['socwr', undefined]) {
		const soc = {
			...solution,
			formulation,
			vm: [],
			w: [{ bus: 1, value: 1.21 }]
		};
		expect(drawingLabel(a, soc)).toBe('Bus 1: 1.100 pu');
		expect(drawingLabel(a, { ...soc, w: [{ bus: 1, value: -1 }] })).toContain('unavailable');
	}
	expect(drawingLabel(a, { ...solution, formulation: 'dcpf' })).toContain('unavailable');
	expect(drawingLabel(a, null)).toContain('unavailable');
});

it('honors branch label overrides without assigning a rating to unrated lines', () => {
	const d = createDrawing(network, 'Test'),
		c = d.connections[0],
		f = solution.flows[0];
	d.showFlows = true;
	d.presentation = {
		active: 'kW',
		reactive: 'kVAr',
		showReactive: true,
		showLoading: true
	};
	expect(connectionLabel(d, c, f)).toBe('10000.00 kW, −2000.00 kVAr, 110.00 %');
	d.presentation.loading = 'pu';
	d.resultPrecision = 3;
	c.resultFields = ['loading'];
	expect(connectionLabel(d, c, f)).toBe('1.100 pu');
	for (const loading_info of [
		undefined,
		{ basis: 'mw' as const, rating_source: 'synthesized' as const, rating: 12 }
	]) {
		const flow = { ...f, loading_info };
		expect(connectionLabel(d, c, flow)).toBe('loading unavailable');
		expect(showConnection(c, { connections: 'overloaded' }, flow)).toBe(false);
	}
	c.resultFields = [];
	expect(connectionLabel(d, c, f)).toBe('');
});

it('saves styles, filters and field choices, retaining authoritative switch and branch state', () => {
	const d = createDrawing(network, 'Test'),
		c = d.connections[0],
		f = solution.flows[0];
	const live = drawingResults(solution, network);
	d.presentation = {
		colourBy: 'limits',
		lineColour: '#abcdef',
		group: '1',
		connections: 'overloaded',
		busFields: ['angle'],
		showLoading: true
	};
	d.objects[0].resultFields = ['voltage', 'price'];
	c.resultFields = ['active', 'reactive'];
	expect(showObject(d.objects[0], d)).toBe(true);
	expect(showObject(d.objects[1], d)).toBe(false);
	expect(showObject({ ...d.objects[1], sourceId: undefined }, d)).toBe(true);
	expect(objectStroke(d.objects[0], d.presentation, live)).toMatch(/190, 32, 36/);
	expect(objectStroke(d.objects[1], d.presentation, live)).toMatch(/33, 102, 172/);
	expect(connectionStroke(c, d, f)).toMatch(/179, 38, 30/);
	expect(showConnection(c, d.presentation, f)).toBe(true);
	expect(connectionStroke(c, d, { ...f, loading: 0.2 })).toBe('#abcdef');
	c.connected = false;
	expect(showConnection(c, { connections: 'connected' }, f)).toBe(false);
	expect(showConnection(c, d.presentation, f)).toBe(false);
	expect(connectionLabel(d, c, f)).toBe('');
	const restored = restoreDrawing(
		parseDrawing(JSON.stringify(d), d.network),
		createDrawing(network, 'Fresh')
	);
	expect(restored.presentation).toEqual(d.presentation);
	expect(restored.objects[0].resultFields).toEqual(['voltage', 'price']);
	expect(restored.connections[0].resultFields).toEqual(['active', 'reactive']);
	expect(restored.connections[0].connected).toBe(true);
	expect(JSON.stringify(restored)).not.toContain('loading_info');
});

it('rejects malformed preferences, units and unsafe colour attributes in imported drawings', () => {
	const d = createDrawing(network, 'Test');
	for (const presentation of [
		null,
		[],
		{ angle: 'kV' },
		{ showLoading: 1 },
		{ lineColour: 'url(https://invalid.example)' },
		{ connections: ['all'] },
		{ group: 9 },
		{ busFields: ['price', 'price'] },
		{ unknown: true }
	]) {
		expect(() => parseDrawing(JSON.stringify({ ...d, presentation }), d.network)).toThrow();
	}
	expect(() =>
		parseDrawing(
			JSON.stringify({
				...d,
				objects: [{ ...d.objects[0], resultFields: ['active'] }, d.objects[1]]
			}),
			d.network
		)
	).toThrow();
	expect(() =>
		parseDrawing(
			JSON.stringify({
				...d,
				connections: [{ ...d.connections[0], resultFields: ['price'] }]
			}),
			d.network
		)
	).toThrow();
});

it('uses the stated rating from a saved study for loading labels and the overload filter', () => {
	const d = createDrawing(network, 'Saved study');
	const c = d.connections[0];
	d.presentation = { showLoading: true, connections: 'overloaded' };
	const saved = studyDiagramSolution({
		formulation: 'acpf',
		status: 'feasible',
		flows: [
			{
				branch: 4,
				pf: 110,
				loading: 1.1,
				loading_info: {
					basis: 'mva',
					rating: 100,
					rating_source: 'stated',
					limiting_end: 'from'
				}
			},
			{ branch: 5, pf: 110, loading: 1.1, loading_info: null },
			{
				branch: 6,
				pf: 110,
				loading: 1.1,
				loading_info: {
					basis: 'mva',
					rating: null,
					rating_source: null,
					limiting_end: null
				}
			}
		]
	});
	const [rated, legacy, unrated] = saved.flows;
	expect(drawingResults(saved, network).available.loading).toBe(true);
	expect(rated.loading_info?.limiting_end).toBe('from');
	expect(connectionLabel(d, c, rated)).toBe('110.00 %');
	expect(showConnection(c, d.presentation, rated)).toBe(true);
	for (const flow of [legacy, unrated]) {
		expect(connectionLabel(d, c, flow)).toBe('loading unavailable');
		expect(showConnection(c, d.presentation, flow)).toBe(false);
	}
});
