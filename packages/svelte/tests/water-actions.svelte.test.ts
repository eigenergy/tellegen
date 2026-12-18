import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { WaterCase as WaterNetwork } from '@tellegen/engine';

// The engine's water calls, controlled per test.
const engine = vi.hoisted(() => ({
	boundSignal: null as AbortSignal | null,
	schedule: vi.fn(),
	simulate: vi.fn(),
	parse: vi.fn(),
	bound: vi.fn()
}));
vi.mock('@tellegen/engine', async (importOriginal) => ({
	...(await importOriginal<typeof import('@tellegen/engine')>()),
	scheduleWaterPumps: engine.schedule,
	parseWaterInp: engine.parse,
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

function actions(waterCases: WaterCase[] = []) {
	return new WaterActions({ app: { waterCases } } as never, {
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
		engine.schedule.mockReset().mockResolvedValue({ kind: 'solved', result: solution });
		engine.simulate.mockReset().mockResolvedValue({
			kind: 'solved',
			result: {
				nodes: [],
				links: [],
				steps: [],
				events: [],
				notes: [],
				stopped: false
			}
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

	it.each(['Unit', 'Network'] as const)(
		'uses file efficiencies for the %s schedule and its bound',
		async (prices) => {
			const c = new WaterCase({ id: 'w', label: 'W', fileName: 'w.inp', text: '', network });
			engine.bound.mockResolvedValueOnce({ lower_bound: 0.5 });
			await actions().schedule(c, { ...form, prices });
			const problem = engine.schedule.mock.calls[0]![2];
			expect(problem).toMatchObject({ prices, energy: { efficiency: 'Network' } });
			expect(engine.bound.mock.calls[0]![2]).toEqual(problem);
		}
	);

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

	it('retains the partial period and original options when the panel changes', async () => {
		const c = new WaterCase({ id: 'w', label: 'W', fileName: 'w.inp', text: '', network });
		const changed = { ...form, bound: false, speeds: [{ pump: 'PU', min: 0.5, max: 1.2 }] };
		engine.schedule.mockResolvedValue({
			kind: 'solved',
			result: {
				...solution,
				duration: 900,
				periods: [{ time: 0, duration: 900 }]
			}
		});
		const pending = actions().schedule(c, changed);
		changed.speeds[0]!.min = 0.75;
		changed.minPressure = 25;
		await pending;
		expect(c.schedule?.duration).toBe(900);
		expect(c.schedule?.options).toEqual({ ...form, bound: false });
	});

	it('stops outstanding bounds when Experimental is switched off', async () => {
		const c = new WaterCase({ id: 'w', label: 'W', fileName: 'w.inp', text: '', network });
		const water = actions([c]);
		c.tools.allow();
		const pending = water.schedule(c, form);
		await vi.waitFor(() => expect(c.schedule?.status).toBe('done'));
		water.pause();
		expect(c.tools.signal).toBeUndefined();
		await pending;
		expect(engine.boundSignal?.aborted).toBe(true);
		expect(c.schedule?.schedule?.bound).toBeNull();
	});

	it('keeps the previous case when a dropped coordinate file has no matches', async () => {
		const app = { parsingFile: false, activeWaterId: 'existing' };
		const openFailed = vi.fn();
		const water = new WaterActions({ app } as never, {
			disposed: false,
			wasmUrl: 'water.wasm',
			hydrateFallback: async () => {},
			logImport: () => {},
			openFailed,
			leaveMulti: () => {}
		});
		water.available = true;
		engine.parse.mockRejectedValueOnce(new Error('no matching elements'));
		expect(
			await water.ingest(new File(['test'], 'w.inp'), [{ name: 'other.csv', layer: '{}' }])
		).toBe(false);
		expect(engine.parse).toHaveBeenCalledTimes(1);
		expect(app.activeWaterId).toBe('existing');
		expect(openFailed).toHaveBeenCalledWith('w.inp + other.csv', expect.any(Error));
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

	it('validates the wall clock limit before either operation starts', async () => {
		const water = actions();
		const c = new WaterCase({ id: 'w', label: 'W', fileName: 'w.inp', text: '', network });
		for (const invalid of [NaN, Infinity, -1, 0, 1e-20, 3e6]) {
			c.timeLimit = invalid;
			await expect(water.simulate(c)).rejects.toThrow(/time limit/);
			await expect(water.schedule(c, form)).rejects.toThrow(/time limit/);
		}
		expect(engine.simulate).not.toHaveBeenCalled();
		expect(engine.schedule).not.toHaveBeenCalled();
		expect(c.running).toBe(false);
	});

	it('keeps a timed simulation, stops the bound with its schedule and permits a retry', async () => {
		const water = actions();
		const c = new WaterCase({ id: 'w', label: 'W', fileName: 'w.inp', text: '', network });
		const stopped = { reason: 'time_limit', elapsed_s: 0.25, phase: 'Hydraulics' };
		const partial = {
			nodes: ['J'],
			links: [],
			events: [],
			notes: [],
			steps: [{ time: 0, heads: [1], flows: [], emitter_flows: [0], solver: 'Gga' }]
		};
		c.timeLimit = 0.25;
		engine.simulate.mockResolvedValueOnce({ kind: 'stopped', stopped, partial });
		await water.simulate(c);
		expect(engine.simulate.mock.calls[0]![3].control).toEqual({ time_limit_s: 0.25 });
		expect(c.simulation?.status).toBe('stopped');
		expect(c.simulation?.steps).toEqual(partial.steps);
		expect(c.simulation?.notes[0]).toMatch(/Time limit reached.*0.25.*Hydraulics/);
		engine.schedule.mockResolvedValueOnce({ kind: 'stopped', stopped, partial: null });
		await water.schedule(c, form);
		expect(engine.schedule.mock.calls[0]![5].control).toEqual({ time_limit_s: 0.25 });
		expect(engine.boundSignal?.aborted).toBe(true);
		expect(c.schedule?.status).toBe('stopped');
		expect(c.schedule?.schedule).toBeUndefined();
		expect(c.shown).toBe('simulation');
		c.timeLimit = undefined;
		await water.simulate(c);
		expect(engine.simulate.mock.calls[1]![3].control).toEqual({});
		expect(c.simulation?.status).toBe('done');
	});

	it('enforces a shared deadline while only the bound is pending', async () => {
		const c = new WaterCase({ id: 'w', label: 'W', fileName: 'w.inp', text: '', network });
		c.timeLimit = 0.005;
		await actions().schedule(c, form);
		expect(engine.boundSignal?.reason.name).toBe('TimeoutError');
		expect(c.schedule?.status).toBe('done');
		expect(c.schedule?.schedule?.bound).toEqual({ error: 'Time limit reached.' });
	});

	it.each(['stopped', 'interrupted'])('keeps every instant on a %s simulation', async (how) => {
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
				run.onProgress({
					event: 'iteration',
					iteration: 12,
					restoration: false,
					objective: 3,
					primal_infeasibility: 1e-5
				});
				return new Promise((resolve, reject) =>
					run.signal.addEventListener('abort', () =>
						how === 'stopped'
							? resolve({
									kind: 'stopped',
									partial: null,
									stopped: {
										reason: 'requested',
										phase: 'Hydraulics',
										elapsed_s: 0.8,
										iterations: 12
									}
								})
							: reject(new Error('stopped'))
					)
				);
			}
		);
		const water = actions();
		const c = new WaterCase({ id: 'w', label: 'W', fileName: 'w.inp', text: '', network });
		const running = water.simulate(c);
		// Stopped before the 50 ms refresh: the reported instants still land.
		expect(c.simulation?.detail).toMatch(/Iteration 12/);
		water.stop(c);
		await running;
		if (how === 'stopped')
			expect(c.simulation?.notes[0]).toMatch(/Stopped on request.*12 iterations/);
		expect(c.simulation?.status).toBe('stopped');
		expect(c.simulation?.steps.map((s) => s.time)).toEqual([0, 600, 1200]);
	});
});

it('a delayed removal cannot replace a newer layer or revoke its access', async () => {
	const c = new WaterCase({ id: 'w', label: 'W', fileName: 'w.inp', text: '', network });
	const water = actions([c]);
	c.geo = { names: ['old.csv'], layers: ['old'] };
	let release!: (value: WaterNetwork) => void;
	const pending = new Promise<WaterNetwork>((resolve) => {
		release = resolve;
	});
	const replacement = { ...network };
	engine.parse.mockReset().mockReturnValueOnce(pending).mockResolvedValueOnce(replacement);
	const removal = water.removeGeo(c);
	const signal: AbortSignal = engine.parse.mock.calls[0]![2].signal;
	const layer = { name: 'new.csv', layer: 'new', diagnostics: [] };
	expect(await water.applyGeo(c, [layer])).toBeNull();
	c.tools.allow();
	const access = c.tools.signal!;
	// A worker reply can already have been queued when cancellation arrives.
	release(network);
	await removal;
	expect(c.geo?.names).toEqual(['new.csv']);
	expect(c.network).toBe(replacement);
	expect(access.aborted).toBe(false);
	expect(signal.aborted).toBe(true);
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
		const app = { waterCases, waterEnabled: true };
		const water = new WaterActions({ app, localSeq: 0 } as never, {
			disposed: false,
			wasmUrl: 'water.wasm',
			hydrateFallback: async () => {},
			logImport: () => {},
			openFailed: failed,
			leaveMulti: () => {}
		});
		const opened: { name: string; text: string }[] = [];
		engine.parse.mockResolvedValue(network);
		water.available = true;
		water.activate = vi.fn((c: WaterCase, add?: boolean) => {
			if (add) {
				waterCases.push(c);
				opened.push({ name: c.fileName, text: c.text });
			}
		});
		return { app, water, opened, failed };
	}

	it('opens a gzipped or plain file under its file name', async () => {
		for (const body of [await gzip(text), new TextEncoder().encode(text)]) {
			vi.stubGlobal(
				'fetch',
				vi.fn(async () => new Response(body))
			);
			const { water, opened } = withHost();
			expect(await water.openExample(example)).toBe(true);
			expect(opened).toEqual([{ name: 'town.inp', text }]);
			expect(water.loadingExample).toBeNull();
		}
		vi.unstubAllGlobals();
	});

	it('reuses a catalog entry without activating a private file of the same name', async () => {
		const fetch = vi.fn(async () => new Response(text));
		vi.stubGlobal('fetch', fetch);
		const local = new WaterCase({ id: 'w', label: 'Local', fileName: 'town.inp', text, network });
		const { water, app } = withHost([local]);
		expect(water.openedExample(example)).toBeUndefined();
		expect(await water.openExample(example)).toBe(true);
		expect(water.openedExample(example)).toBe(app.waterCases[1]);
		expect(await water.openExample({ ...example })).toBe(true);
		expect(water.activate).toHaveBeenLastCalledWith(app.waterCases[1]);
		expect(fetch).toHaveBeenCalledTimes(1);
		expect(water.openedExample({ ...example, url: '/different' })).toBeUndefined();
		vi.unstubAllGlobals();
	});

	it('discards a late response after leaving, pausing or disabling water', async () => {
		for (const action of ['pause', 'leave', 'dispose'] as const) {
			let finish!: (response: Response) => void;
			const fetch = vi.fn(() => new Promise<Response>((resolve) => (finish = resolve)));
			vi.stubGlobal('fetch', fetch);
			const { app, water, opened, failed } = withHost();
			app.waterEnabled = false;
			expect(await water.openExample(example)).toBe(false);
			expect(fetch).not.toHaveBeenCalled();
			app.waterEnabled = true;
			const pending = water.openExample(example);
			water[action]();
			expect(water.loadingExample).toBeNull();
			finish(new Response(text));
			expect(await pending).toBe(false);
			expect(opened).toEqual([]);
			expect(failed).not.toHaveBeenCalled();
		}
		vi.unstubAllGlobals();
	});

	it('cancels an example when its chooser closes, including a late response', async () => {
		const cancel = new AbortController();
		const { water, opened, failed } = withHost();
		let finish!: (response: Response) => void;
		const fetch = vi.fn(() => new Promise<Response>((resolve) => (finish = resolve)));
		vi.stubGlobal('fetch', fetch);
		try {
			const opening = water.openExample(example, cancel.signal);
			cancel.abort();
			finish(new Response(text));
			expect(await opening).toBe(false);
			expect(await water.openExample(example, cancel.signal)).toBe(false);
			expect(fetch).toHaveBeenCalledOnce();
			expect(water.loadingExample).toBeNull();
			expect(opened).toEqual([]);
			expect(failed).not.toHaveBeenCalled();
		} finally {
			vi.unstubAllGlobals();
		}
	});

	it('rejects a corrupt file or an expansion beyond the catalog limit before parsing', async () => {
		for (const bytes of [
			new Uint8Array([0xff]),
			new Uint8Array([31, 139, 0]),
			await gzip('x'.repeat(32 * 1024 * 1024 + 1))
		]) {
			vi.stubGlobal(
				'fetch',
				vi.fn(async () => new Response(bytes))
			);
			const { water, failed, opened } = withHost();
			expect(await water.openExample(example)).toBe(false);
			expect(failed).toHaveBeenCalledOnce();
			expect(opened).toEqual([]);
		}
		vi.unstubAllGlobals();
	});

	it('reports a file that does not load', async () => {
		vi.stubGlobal(
			'fetch',
			vi.fn(async () => new Response('', { status: 404 }))
		);
		const { water, failed, opened } = withHost();
		expect(await water.openExample(example)).toBe(false);
		expect(failed).toHaveBeenCalledWith('town.inp', expect.any(Error));
		expect(opened).toEqual([]);
		expect(water.loadingExample).toBeNull();
		vi.unstubAllGlobals();
	});
});
