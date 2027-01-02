import { describe, expect, it, vi } from 'vitest';
import type { ImportedCollectionCase } from '@tellegen/engine';
import type { McSimulationProgress } from '@tellegen/engine/simulation';
import { storedZip } from '../../../apps/web/tests/fixtures/collection-zip.js';
import { storedZipFiles } from '../src/lib/collection-files.js';
import { CollectionImport } from '../src/lib/collection-import.svelte.js';
import { McTimeSimulation, type McTimeSource } from '../src/lib/controller/mc-time.svelte.js';
import { graph, info, rows } from './mc-time-fixture.js';

function fakeRun() {
	let completed = 0;
	let stopped = false;
	const at = (): McSimulationProgress =>
		({
			completed_steps: completed,
			status: completed === rows.length ? 'finished' : 'running',
			totals: {}
		}) as McSimulationProgress;
	return {
		info,
		channelsAt: (step: number) => rows[step],
		series: () => Float64Array.from({ length: completed }, (_, k) => 3600 * (k + 1)),
		stop: vi.fn(() => (stopped = true)),
		free: vi.fn(),
		async run(options: { maxSteps?: number; onProgress?: (p: McSimulationProgress) => void }) {
			stopped = false;
			const end = Math.min(rows.length, completed + (options.maxSteps ?? Infinity));
			while (completed < end) {
				await Promise.resolve();
				completed++;
				options.onProgress?.(at());
				if (stopped) break;
			}
			return at();
		}
	};
}
function simulation() {
	const made: { run: ReturnType<typeof fakeRun>; request: unknown }[] = [];
	const owner = $state({
		graph,
		mcOptions: { max_iterations: 50 },
		selectedBusId: null as string | null,
		selectedEdgeId: null as string | null
	});
	const time = new McTimeSimulation(
		owner as never,
		(async (_f: unknown, _m: unknown, r: unknown) => {
			const run = fakeRun();
			made.push({ run, request: r });
			return run;
		}) as never
	);
	time.source = { main: 'a.dss', files: () => [] };
	return { time, owner, made };
}

describe('a time simulation of a case', () => {
	it('runs, goes on after a shortened run, and starts again after a changed setting', async () => {
		const { time, owner, made } = simulation();
		await time.choose(() => true);
		expect(time.info?.step_count).toBe(3);
		time.steps = 2;
		await time.run();
		expect([time.completed, time.resumes, time.stepIndex]).toEqual([2, true, 1]);
		time.seek(0);
		expect(time.stepAt(7000)).toBe(0);
		time.steps = null;
		await time.run();
		expect([time.completed, time.finished, made.length]).toEqual([3, true, 1]);
		expect(time.colors?.size).toBe(2);

		owner.selectedBusId = 'lv';
		expect(time.selected?.traces).toHaveLength(1);
		expect(time.stale).toBe(false);
		time.everyBus = false;
		expect(time.stale).toBe(true);
		await time.run();
		expect(made).toHaveLength(2);
		expect(made[0].run.free).toHaveBeenCalled();
		expect(made[1].request).toMatchObject({ record: { voltages: ['lv'] } });
	});

	it('keeps the recorded bus while a run can go on', async () => {
		const { time, owner, made } = simulation();
		await time.choose(() => true);
		time.everyBus = false;
		expect(time.problem).toContain('Select the bus');
		await time.run();
		expect(time.completed).toBe(0);
		owner.selectedBusId = 'lv';
		time.steps = 1;
		await time.run();
		owner.selectedBusId = 'mv';
		expect([time.resumes, time.problem]).toEqual([true, '']);
		const before = made.length;
		time.steps = null;
		await time.run();
		expect([time.finished, made.length]).toEqual([true, before]);
		await time.run();
		expect(made.at(-1)!.request).toMatchObject({ record: { voltages: ['mv'] } });
	});

	it('takes over from a dispatch calculation', async () => {
		const { time, owner } = simulation();
		const leave = vi.fn();
		Object.assign(owner, { dispatch: { leave } });
		await time.choose(() => true);
		expect(leave).toHaveBeenCalledOnce();
	});

	it('judges the run by limits once they are entered, and colours the map by it', async () => {
		const { time, owner } = simulation();
		await time.choose(() => true);
		await time.run();
		expect([time.limits, time.outside]).toEqual([null, null]);
		time.view = 'outside';
		expect(time.view).toBe('step');

		time.lowLimit = 1.1;
		time.highLimit = 1;
		expect(time.limitsProblem).toContain('below the upper');
		time.lowLimit = 95;
		expect(time.limitsProblem).toContain('per unit');
		time.lowLimit = 0.95;
		time.highLimit = null;
		expect(time.outside).toMatchObject({ total: 3600, longest: 'lv', most: 3600 });
		expect(time.view).toBe('outside');
		expect(time.colors!.get('mv')).not.toEqual(time.colors!.get('lv'));
		const outside = time.colors!.get('lv');
		time.view = 'lowest';
		expect(time.colors!.get('lv')).not.toEqual(outside);

		time.seek(2);
		time.showNextOutside();
		expect([time.stepIndex, owner.selectedBusId]).toEqual([1, 'lv']);
		time.seek(0);
		time.showLongest();
		expect(time.stepIndex).toBe(1);
		expect(time.selected?.range).toMatchObject({ lowestStep: 1 });
		expect(time.stale).toBe(false);
	});

	it('compares with another run and with one of its own times', async () => {
		const [{ time, owner }, { time: other }] = [simulation(), simulation()];
		await time.choose(() => true);
		await time.run();
		expect(time.comparison).toBeNull();
		time.compare({ sim: other, label: 'B', step: null });
		// The other case has no results yet.
		expect([time.comparison, time.view]).toEqual([null, 'step']);
		await other.choose(() => true);
		await other.run();
		expect(time.sameSteps(other)).toBe(true);
		expect(time.view).toBe('change');
		expect(time.comparison!.largest!.by).toBe(0);
		owner.selectedBusId = 'lv';
		expect(time.comparedTraces[0].volts).toHaveLength(3);
		other.close();
		expect([time.comparison, time.comparedTraces]).toEqual([null, []]);

		time.compare({ sim: time, label: 'Day 1 01:00', step: 0 });
		expect(time.comparison!.largest).toMatchObject({ bus: 'lv', step: 1 });
		time.seek(1);
		expect(time.colors!.get('lv')).not.toEqual(time.colors!.get('mv'));
		owner.selectedBusId = null;
		time.showLargestChange();
		expect([owner.selectedBusId, time.stepIndex]).toEqual(['lv', 1]);
		time.compare(null);
		expect([time.comparison, time.view]).toEqual([null, 'step']);
	});

	it('hides with the experimental switch, and keeps the steps of a stopped run', async () => {
		const { time, made } = simulation();
		let on = $state(true);
		await time.choose(() => on);
		const running = time.run();
		time.stop();
		await running;
		expect(made[0].run.stop).toHaveBeenCalled();
		expect(time.completed).toBe(1);
		on = false;
		expect([time.active, time.completed, time.colors]).toEqual([false, 0, null]);
		time.close();
		expect(made[0].run.free).toHaveBeenCalled();
	});

	it('keeps the reason of a script that cannot run', async () => {
		const time = new McTimeSimulation(
			{ graph, mcOptions: {}, selectedBusId: null, selectedEdgeId: null } as never,
			(async () => {
				throw new Error('RegControl.tap is on');
			}) as never
		);
		time.source = { main: 'a.dss', files: () => [] };
		await time.choose(() => true);
		expect([time.error, time.phase, time.info]).toEqual(['RegControl.tap is on', 'idle', null]);
	});
});

it('keeps the files of an OpenDSS case for its simulation', async () => {
	const bytes = new Uint8Array(storedZip({ 'a/Master.dss': 'clear', 'a/day.csv': '1\n2' }));
	const session = {
		inspection: {
			entries: [{ path: 'a/Master.dss', bytes: 5 }],
			candidates: ['a/Master.dss', 'a/Other.dss'].map((primary) => ({
				selection: { primary, format: 'dss' },
				status: 'selectable'
			}))
		},
		ingest: async () => ({ kind: 'multiconductor', payload: {} }) as ImportedCollectionCase,
		sourceZip: vi.fn(async () => bytes),
		originalZip: vi.fn(),
		free: vi.fn(),
		cancel: vi.fn()
	};
	const sources: (McTimeSource | undefined)[] = [];
	const model = new CollectionImport((_label, _result, source) => sources.push(source), {
		zip: vi.fn(),
		files: async () => session
	} as never);
	await model.start(async () => [
		{ path: 'a/Master.dss', file: new File(['clear'], 'Master.dss') }
	]);
	model.rows.forEach((row) => (row.checked = true));
	await model.importSelected();
	model.close();
	expect(session.sourceZip).toHaveBeenCalledTimes(1);
	expect(sources.map((s) => s?.main)).toEqual(['a/Master.dss', 'a/Other.dss']);
	const files = sources[0]!.files();
	expect(files.map((f) => [f.path, new TextDecoder().decode(f.bytes)])).toEqual([
		['a/Master.dss', 'clear'],
		['a/day.csv', '1\n2']
	]);
	expect(() => storedZipFiles(new Uint8Array(30))).toThrow('could not be read');
});
