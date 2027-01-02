/** WebMCP for OpenDSS time simulations (experimental): the host side of the
 * `simulate_distribution_time` and `query_distribution_time` tools. Runs go
 * through the case's own simulation, so the person sees them in the panel. */
import {
	DEFAULT_OUTPUT_BUDGET,
	TellegenToolError,
	type JsonValue,
	type QueryDistributionTimeInput,
	type SimulateDistributionTimeInput,
	type TellegenDistributionTimeAdapter,
	type ToolPayload
} from '@tellegen/webmcp';
import type { McVoltageExtreme } from '@tellegen/engine/simulation';
import type { Controller } from './controller.svelte.js';
import type { MulticonductorCase } from './state.svelte.js';

const round = (v: number, places: number) => Number(v.toFixed(places));
const pu = (v: number) => round(v, 4);
const clip = (s: string, n: number) => (s.length > n ? `${s.slice(0, n - 1)}…` : s);

type Row = { [key: string]: JsonValue };

const extreme = (at: McVoltageExtreme | null | undefined) =>
	at
		? {
				voltage_pu: pu(at.voltage_pu),
				bus: clip(at.bus, 64),
				load: clip(at.load, 64),
				time_s: at.sample_time_s
			}
		: null;

/** The state of a case's run, in the words of the tools. */
export function timeStatus(c: MulticonductorCase): string {
	const { time } = c;
	if (time.phase !== 'idle') return time.phase;
	if (time.failure) return 'failed';
	if (time.finished) return 'finished';
	return time.completed ? 'stopped' : 'not_run';
}

function summary(c: MulticonductorCase): ToolPayload {
	const { time } = c;
	const info = time.info!;
	const totals = time.progress?.totals;
	const { limits, outside, failure } = time;
	return {
		status: timeStatus(c),
		completed_steps: time.completed,
		step_count: info.step_count,
		step_s: info.step_s,
		...(totals && time.completed
			? {
					retried_steps: totals.retried_steps,
					lowest_load_voltage: extreme(totals.lowest_load_voltage),
					highest_load_voltage: extreme(totals.highest_load_voltage),
					peak_supply: totals.peak_source_power && {
						p_kw: round(totals.peak_source_power.p_w / 1000, 3),
						time_s: totals.peak_source_power.sample_time_s
					},
					energy_kwh: {
						supplied: round(totals.source_energy_wh.re / 1000, 3),
						loads: round(totals.load_energy_wh.re / 1000, 3),
						feeder_losses: round(totals.loss_energy_wh.re / 1000, 3)
					}
				}
			: {}),
		outside_limits:
			limits && outside
				? {
						low_pu: time.lowLimit,
						high_pu: time.highLimit,
						time_s: outside.total,
						bus_count: outside.buses.size,
						longest: outside.longest && {
							bus: clip(outside.longest, 64),
							time_s: outside.most
						}
					}
				: null,
		...(failure
			? {
					failure: {
						step: failure.step_index + 1,
						time_s: failure.sample_time_s,
						message: clip(failure.message, 200)
					}
				}
			: {}),
		// The simulation reads the script, not the case's edited loads.
		load_edits_ignored: c.mcLoadEdits.length,
		import_notes: info.warnings.length
	};
}

export function createDistributionTimeAdapter(
	ctrl: Controller,
	enqueue: <T>(operation: () => Promise<T>) => Promise<T>,
	revision: () => string,
	context: (c: MulticonductorCase) => ToolPayload
): TellegenDistributionTimeAdapter {
	const available = () => ctrl.app.preferences.experimental;

	/** The displayed case, if it is the one named and has a time study. */
	function named(caseId: string, expectedRevision?: string): MulticonductorCase {
		if (!available())
			throw new TellegenToolError(
				'TIME_SIMULATION_OFF',
				'Time simulation is off. Ask the person to turn on Experimental features in Settings.'
			);
		const c = ctrl.app.studyView ? null : ctrl.app.activeMulti;
		if (!c || c.id !== caseId)
			throw new TellegenToolError(
				'STALE_CASE',
				'The displayed case is not the one named. Call inspect_case before retrying.'
			);
		if (expectedRevision !== undefined && expectedRevision !== revision())
			throw new TellegenToolError(
				'STALE_REVISION',
				'The displayed case changed. Call inspect_case before retrying.'
			);
		if (!c.time.source)
			throw new TellegenToolError(
				'CASE_UNAVAILABLE',
				'This case has no OpenDSS script to simulate. Ask the person to open the .dss file, with the files it reads.'
			);
		return c;
	}

	async function simulate(input: SimulateDistributionTimeInput, signal: AbortSignal) {
		signal.throwIfAborted();
		const c = named(input.caseId, input.expectedRevision);
		const { time } = c;
		if (time.phase !== 'idle' || c.solving)
			throw new TellegenToolError(
				'BUSY',
				'A calculation of this case is running in the app. Wait for it to finish, then retry.'
			);
		const steps = time.steps;
		const abort = () => (time.phase === 'reading' ? time.close() : time.stop());
		signal.addEventListener('abort', abort, { once: true });
		try {
			if (input.lowerLimitPu !== undefined) time.lowLimit = input.lowerLimitPu;
			if (input.upperLimitPu !== undefined) time.highLimit = input.upperLimitPu;
			if (time.limitsProblem) throw new TellegenToolError('INVALID_INPUT', time.limitsProblem);
			if (input.controlsOff !== undefined) time.controlsOff = input.controlsOff;
			time.everyBus = true;
			time.steps = input.maxSteps ?? null;
			await time.choose(available);
			signal.throwIfAborted();
			await time.run();
		} finally {
			signal.removeEventListener('abort', abort);
			time.steps = steps;
		}
		signal.throwIfAborted();
		if (!ctrl.app.multiCases.includes(c))
			throw new TellegenToolError('CASE_NOT_FOUND', 'The case was closed during the run.');
		if (time.error || !time.info)
			throw new TellegenToolError(
				'TOOL_FAILED',
				clip(time.error || 'The simulation did not start.', 400)
			);
		return { ...context(c), ...summary(c) };
	}

	function query(input: QueryDistributionTimeInput): ToolPayload {
		const c = named(input.caseId, input.expectedRevision);
		const { time } = c;
		const voltages = time.recorded;
		if (!time.completed || !voltages)
			throw new TellegenToolError(
				'CASE_DATA_UNAVAILABLE',
				'The case has no time simulation results yet. Run simulate_distribution_time first.'
			);
		const at = (step: number) => time.times[step];
		const step = input.timeS === undefined ? null : time.stepAt(input.timeS);
		const missing: string[] = [];
		const buses = input.busIds?.flatMap((id) => {
			const found = voltages.find(id);
			if (found !== null && voltages.extremes.has(found)) return [found];
			missing.push(id);
			return [];
		}) ?? [...voltages.extremes.keys()];
		if (!buses.length)
			throw new TellegenToolError(
				'ELEMENT_NOT_FOUND',
				'None of the named buses has a recorded voltage. Omit bus_ids to rank all buses.'
			);
		const ranked = [...new Set(buses)].map((bus) => {
			if (step === null) {
				const range = voltages.extremes.get(bus)!;
				return { bus, lowest: range.lowest, highest: range.highest };
			}
			const levels = voltages.phasesAt(bus, step).map((p) => p.pu);
			return { bus, lowest: Math.min(...levels), highest: Math.max(...levels) };
		});
		const { outside } = time;
		if (input.sortBy === 'outside_s' && !outside)
			throw new TellegenToolError(
				'INVALID_INPUT',
				'outside_s needs voltage limits. Set them with simulate_distribution_time.'
			);
		const key = (r: (typeof ranked)[number]) =>
			input.sortBy === 'highest_pu'
				? -r.highest
				: input.sortBy === 'outside_s'
					? -(outside!.buses.get(r.bus) ?? 0)
					: r.lowest;
		// Buses named by the caller stay in the order given.
		if (!input.busIds || input.sortBy) ranked.sort((a, b) => key(a) - key(b));
		const rows = ranked.slice(0, input.limit).map(({ bus }): Row => {
			const range = voltages.extremes.get(bus)!;
			return {
				bus_id: bus,
				rated_v: round(voltages.ratedVolts(bus)!, 2),
				...(step === null
					? {
							lowest_pu: pu(range.lowest),
							lowest_time_s: at(range.lowestStep),
							highest_pu: pu(range.highest),
							highest_time_s: at(range.highestStep)
						}
					: {
							phases: voltages
								.phasesAt(bus, step)
								.map((p) => ({ terminal: p.terminal, voltage_pu: pu(p.pu) }))
						}),
				...(outside ? { outside_s: outside.buses.get(bus) ?? 0 } : {})
			};
		});
		const result: ToolPayload = {
			...context(c),
			status: timeStatus(c),
			completed_steps: time.completed,
			time_s: step === null ? null : at(step),
			total: ranked.length,
			returned: rows.length,
			rows,
			...(missing.length
				? {
						missing_count: missing.length,
						missing_ids: missing.slice(0, 3).map((m) => clip(m, 32))
					}
				: {})
		};
		// Long names must not push the answer over the budget.
		while (
			rows.length &&
			JSON.stringify({ ok: true, data: result }).length > DEFAULT_OUTPUT_BUDGET
		) {
			rows.pop();
			result.returned = rows.length;
			result.output_truncated = true;
		}
		return result;
	}

	return {
		available,
		onAvailabilityChange(listener) {
			let on = available();
			return ctrl.app.preferences.subscribe(() => {
				if (available() === on) return;
				on = available();
				listener();
			});
		},
		simulate: (input, signal) => enqueue(() => simulate(input, signal)),
		query: (input, signal) => {
			signal.throwIfAborted();
			return query(input);
		}
	};
}
