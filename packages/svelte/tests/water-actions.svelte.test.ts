import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { WaterCase as WaterNetwork } from '@tellegen/engine';

// The engine's water calls, controlled per test.
const engine = vi.hoisted(() => ({
	boundSignal: null as AbortSignal | null,
	schedule: vi.fn(),
	simulate: vi.fn(),
	bound: vi.fn()
}));
vi.mock('@tellegen/engine', async (importOriginal) => ({
	...(await importOriginal<typeof import('@tellegen/engine')>()),
	scheduleWaterPumps: engine.schedule,
	simulateWater: engine.simulate,
	waterScheduleBound: engine.bound
}));

import {
	WaterActions,
	type WaterScheduleForm
} from '../src/lib/controller/water-actions.svelte.js';
import { WaterCase } from '../src/lib/water.svelte.js';

const network = {
	title: ['Test'],
	flow_units: 'LPS',
	headloss: 'H-W',
	duration: 3600,
	hydraulic_step: 3600,
	pattern_step: 3600,
	nodes: [],
	links: [],
	tanks: [],
	pumps: ['PU'],
	controls: 0,
	rules: false,
	diagnostics: [],
	unsupported: null,
	map_units: 'none',
	crs: null,
	geo: null
} as unknown as WaterNetwork;

const form: WaterScheduleForm = {
	speeds: [{ pump: 'PU', min: 0.5, max: 1.2 }],
	prices: 'Unit',
	minPressure: 0,
	tanksRecover: true,
	formulation: 'nc',
	bound: true
};

const solution = {
	formulation: 'Nc',
	step: 3600,
	nodes: [],
	links: [],
	periods: [],
	tanks: [],
	energy_kwh: 1,
	cost: 1,
	water_cost: 0,
	fit_errors: [],
	refits: 0,
	iterations: 3
};

function actions() {
	return new WaterActions({} as never, {
		disposed: false,
		wasmUrl: 'water.wasm',
		hydrateFallback: async () => {},
		logImport: () => {},
		openFailed: () => {},
		leaveMulti: () => {}
	});
}

describe('water runs', () => {
	beforeEach(() => {
		engine.boundSignal = null;
		engine.schedule.mockReset().mockResolvedValue(solution);
		engine.simulate.mockReset().mockResolvedValue({
			nodes: [],
			links: [],
			steps: [],
			events: [],
			notes: [],
			stopped: false
		});
		// A bound that only ends when its run is stopped.
		engine.bound
			.mockReset()
			.mockImplementation(
				(_url: string, _text: string, _problem: unknown, opts: { signal: AbortSignal }) => {
					engine.boundSignal = opts.signal;
					return new Promise((_, reject) =>
						opts.signal.addEventListener('abort', () => reject(new Error('stopped')))
					);
				}
			);
	});

	it('stops a schedule bound still solving when a new run starts', async () => {
		const water = actions();
		const c = new WaterCase({ id: 'w', label: 'W', fileName: 'w.inp', text: '', network });
		const scheduling = water.schedule(c, form);
		await vi.waitFor(() => expect(c.schedule?.status).toBe('done'));
		// The run reads as finished while its bound keeps solving.
		expect(c.running).toBe(false);
		expect(engine.boundSignal?.aborted).toBe(false);
		await water.simulate(c);
		expect(engine.boundSignal?.aborted).toBe(true);
		await scheduling;
		// Stopped is not failed: the schedule keeps no bound.
		expect(c.schedule?.schedule?.bound).toBeNull();
	});

	it('frees the bound of a schedule that fails', async () => {
		engine.schedule.mockRejectedValue(new Error('infeasible'));
		const water = actions();
		const c = new WaterCase({ id: 'w', label: 'W', fileName: 'w.inp', text: '', network });
		await water.schedule(c, form);
		expect(c.schedule?.status).toBe('failed');
		expect(engine.boundSignal?.aborted).toBe(true);
	});

	it('defaults to the gradient method and points a failed run to the fallbacks', async () => {
		engine.simulate.mockRejectedValue(new Error('GGA: no convergence at 3600 s'));
		const water = actions();
		const c = new WaterCase({ id: 'w', label: 'W', fileName: 'w.inp', text: '', network });
		expect(c.simulationMethod).toBe('Gga');
		await water.simulate(c);
		expect(engine.simulate.mock.calls[0]![2]).toEqual({ method: 'Gga' });
		expect(c.simulation?.status).toBe('failed');
		expect(c.simulation?.notes[1]).toMatch(/with fallbacks/);
		// With the fallbacks already on, there is nothing to suggest.
		c.simulationMethod = 'Automatic';
		await water.simulate(c);
		expect(c.simulation?.notes).toHaveLength(1);
	});

	it('keeps every instant a stopped simulation reported', async () => {
		engine.simulate.mockImplementation(
			(
				_url: string,
				_text: string,
				_options: unknown,
				run: { onProgress: (r: unknown) => void; signal: AbortSignal }
			) => {
				run.onProgress({ Layout: { nodes: ['J'], links: ['P'] } });
				for (const time of [0, 600, 1200])
					run.onProgress({
						Instant: {
							time,
							duration: 3600,
							solver: 'Gga',
							events: 0,
							step: { time, heads: [1], flows: [0], emitter_flows: [0], solver: 'Gga' }
						}
					});
				return new Promise((_, reject) =>
					run.signal.addEventListener('abort', () => reject(new Error('stopped')))
				);
			}
		);
		const water = actions();
		const c = new WaterCase({ id: 'w', label: 'W', fileName: 'w.inp', text: '', network });
		const running = water.simulate(c);
		// Stopped before the 50 ms refresh: the reported instants still land.
		water.stop(c);
		await running;
		expect(c.simulation?.status).toBe('stopped');
		expect(c.simulation?.steps.map((s) => s.time)).toEqual([0, 600, 1200]);
	});
});

describe('bundled examples', () => {
	const example = {
		id: 'town',
		label: 'Town',
		region: 'Water, Somewhere',
		url: '/examples/water/town.inp.gz',
		fileName: 'town.inp'
	};
	const text = '[TITLE]\nTown\n[END]\n';
	const gzip = async (s: string) =>
		new Uint8Array(
			await new Response(
				new Blob([s]).stream().pipeThrough(new CompressionStream('gzip'))
			).arrayBuffer()
		);

	function withHost(waterCases: WaterCase[] = []) {
		const failed = vi.fn();
		const water = new WaterActions({ app: { waterCases } } as never, {
			disposed: false,
			wasmUrl: 'water.wasm',
			hydrateFallback: async () => {},
			logImport: () => {},
			openFailed: failed,
			leaveMulti: () => {}
		});
		const opened: { name: string; text: string }[] = [];
		water.ingest = vi.fn(async (file: File) => {
			opened.push({ name: file.name, text: await file.text() });
			return true;
		});
		water.activate = vi.fn();
		return { water, opened, failed };
	}

	it('opens a gzipped or plain file under its file name', async () => {
		for (const body of [await gzip(text), new TextEncoder().encode(text)]) {
			vi.stubGlobal('fetch', vi.fn(async () => new Response(body)));
			const { water, opened } = withHost();
			expect(await water.openExample(example)).toBe(true);
			expect(opened).toEqual([{ name: 'town.inp', text }]);
			expect(water.loadingExample).toBeNull();
		}
		vi.unstubAllGlobals();
	});

	it('shows the case when the example is open already', async () => {
		const fetch = vi.fn();
		vi.stubGlobal('fetch', fetch);
		const c = new WaterCase({ id: 'w', label: 'Town', fileName: 'town.inp', text, network });
		const { water, opened } = withHost([c]);
		expect(await water.openExample(example)).toBe(true);
		expect(water.activate).toHaveBeenCalledWith(c);
		expect(fetch).not.toHaveBeenCalled();
		expect(opened).toEqual([]);
		vi.unstubAllGlobals();
	});

	it('reports a file that does not load', async () => {
		vi.stubGlobal('fetch', vi.fn(async () => new Response('', { status: 404 })));
		const { water, failed, opened } = withHost();
		expect(await water.openExample(example)).toBe(false);
		expect(failed).toHaveBeenCalledWith('town.inp', expect.any(Error));
		expect(opened).toEqual([]);
		expect(water.loadingExample).toBeNull();
		vi.unstubAllGlobals();
	});
});
