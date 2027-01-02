import { describe, expect, it } from 'vitest';
import { DEFAULT_OUTPUT_BUDGET } from '@tellegen/webmcp';
import type { McSimulationProgress } from '@tellegen/engine/simulation';
import type { Controller } from '../src/lib/controller.svelte.js';
import { McTimeSimulation } from '../src/lib/controller/mc-time.svelte.js';
import { createDistributionTimeAdapter } from '../src/lib/webmcp-distribution-time.js';
import { graph, info, rows } from './mc-time-fixture.js';

const totals = {
	retried_steps: 1,
	source_energy_wh: { re: 2000, im: 0 },
	load_energy_wh: { re: 1900, im: 0 },
	loss_energy_wh: { re: 100, im: 0 },
	peak_source_power: { p_w: 1500, step_index: 1, sample_time_s: 7200 },
	lowest_load_voltage: {
		voltage_pu: 0.94321,
		load: 'a',
		branch: 0,
		bus: 'lv',
		step_index: 1,
		sample_time_s: 7200
	},
	highest_load_voltage: null
};

function setup({ experimental = true, source = true } = {}) {
	let completed = 0;
	let stopped = false;
	const c = $state({
		id: 'f',
		graph,
		mcOptions: {},
		mcLoadEdits: [{}],
		solving: false,
		selectedBusId: null,
		selectedEdgeId: null
	}) as Record<string, unknown>;
	const time = new McTimeSimulation(
		c as never,
		(async () => ({
			info,
			channelsAt: (step: number) => rows[step],
			series: () => Float64Array.from({ length: completed }, (_, k) => 3600 * (k + 1)),
			stop: () => (stopped = true),
			free: () => (completed = 0),
			async run(options: { maxSteps?: number; onProgress: (p: McSimulationProgress) => void }) {
				stopped = false;
				const end = Math.min(rows.length, completed + (options.maxSteps ?? Infinity));
				while (completed < end && !stopped) {
					await Promise.resolve();
					completed++;
					options.onProgress({
						completed_steps: completed,
						status: completed === rows.length ? 'finished' : 'running',
						totals
					} as unknown as McSimulationProgress);
				}
			}
		})) as never
	);
	if (source) time.source = { main: 'a.dss', files: () => [] };
	c.time = time;
	const ctrl = {
		app: {
			preferences: { experimental, subscribe: () => () => {} },
			studyView: null,
			activeMulti: c,
			multiCases: [c]
		}
	};
	const adapter = createDistributionTimeAdapter(
		ctrl as unknown as Controller,
		(work) => work(),
		() => 'r1',
		() => ({ case_id: 'f' })
	);
	const input = { caseId: 'f', expectedRevision: 'r1' };
	return {
		adapter,
		time,
		c,
		ctrl,
		input,
		signal: new AbortController().signal
	};
}

describe('the distribution time tools', () => {
	it('run in parts, judge by the limits, and leave the person’s step count alone', async () => {
		const { adapter, time, input, signal } = setup();
		time.steps = 7;
		const part = await adapter.simulate({ ...input, maxSteps: 2, lowerLimitPu: 0.95 }, signal);
		expect(part).toMatchObject({
			status: 'stopped',
			completed_steps: 2,
			step_count: 3,
			load_edits_ignored: 1,
			energy_kwh: { supplied: 2, loads: 1.9, feeder_losses: 0.1 },
			lowest_load_voltage: { voltage_pu: 0.9432, bus: 'lv', time_s: 7200 }
		});
		expect(time.steps).toBe(7);
		const all = await adapter.simulate(input, signal);
		expect(all).toMatchObject({ status: 'finished', completed_steps: 3 });
		// The limit entered with the first call still applies.
		expect(all.outside_limits).toMatchObject({
			low_pu: 0.95,
			high_pu: null,
			time_s: 3600,
			bus_count: 1,
			longest: { bus: 'lv', time_s: 3600 }
		});
	});

	it('read the whole run or one time', async () => {
		const { adapter, time, input, signal } = setup();
		await expect(async () =>
			adapter.query({ caseId: 'f', limit: 5 }, signal)
		).rejects.toMatchObject({ code: 'CASE_DATA_UNAVAILABLE' });
		await adapter.simulate(input, signal);
		const lv = time.recorded!.extremes.get('lv')!;
		const run = (await adapter.query({ caseId: 'f', limit: 1 }, signal)) as never as {
			rows: Record<string, unknown>[];
		};
		expect(run).toMatchObject({ total: 2, returned: 1, time_s: null });
		expect(run.rows[0]).toMatchObject({
			bus_id: lv.lowest < time.recorded!.extremes.get('mv')!.lowest ? 'lv' : 'mv'
		});
		const at = await adapter.query(
			{ caseId: 'f', busIds: ['LV', 'nope'], timeS: 7300, limit: 5 },
			signal
		);
		// 0.9 of the phase voltage, and the neutral 10 V the other way.
		const expected = Number((0.9 + 10 / (400 / Math.sqrt(3))).toFixed(4));
		expect(at).toMatchObject({
			time_s: 7200,
			rows: [{ bus_id: 'lv', phases: [{ terminal: '1', voltage_pu: expected }] }],
			missing_ids: ['nope']
		});
	});

	it('refuse the wrong case, a busy one, one without a script, and while off', async () => {
		const code = async (s: ReturnType<typeof setup>, patch = {}) => {
			try {
				await s.adapter.simulate({ ...s.input, ...patch }, s.signal);
			} catch (error) {
				return (error as { code: string }).code;
			}
		};
		expect(await code(setup(), { caseId: 'g' })).toBe('STALE_CASE');
		expect(await code(setup(), { expectedRevision: 'r0' })).toBe('STALE_REVISION');
		expect(await code(setup({ source: false }))).toBe('CASE_UNAVAILABLE');
		expect(await code(setup({ experimental: false }))).toBe('TIME_SIMULATION_OFF');
		const busy = setup();
		busy.c.solving = true;
		expect(await code(busy)).toBe('BUSY');
		const limits = setup();
		limits.time.highLimit = 0.9;
		expect(await code(limits, { lowerLimitPu: 0.95 })).toBe('INVALID_INPUT');
	});

	it('stop the run when the call is cancelled, and keep its steps', async () => {
		const { adapter, time, input } = setup();
		const call = new AbortController();
		await time.choose(() => true);
		const pending = adapter.simulate(input, call.signal);
		// Each step of the fake run takes a microtask.
		while (!time.completed) await Promise.resolve();
		call.abort();
		await expect(pending).rejects.toThrow();
		expect(time.completed).toBeGreaterThan(0);
		expect(time.finished).toBe(false);
	});

	it('stay within the output budget with long names', async () => {
		const { adapter, c, input, signal } = setup();
		const long = (k: number) => `${'b'.repeat(110)}${k}`;
		c.graph = graph;
		await adapter.simulate(input, signal);
		const answer = await adapter.query(
			{
				caseId: 'f',
				busIds: ['lv', ...Array.from({ length: 9 }, (_, k) => long(k))],
				limit: 10
			},
			signal
		);
		expect(JSON.stringify({ ok: true, data: answer }).length).toBeLessThanOrEqual(
			DEFAULT_OUTPUT_BUDGET
		);
		expect(answer.missing_count).toBe(9);
	});
});
