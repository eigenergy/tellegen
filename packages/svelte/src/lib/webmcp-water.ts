/** WebMCP for water networks (experimental): the host side of the
 * `inspect_water_network`, `query_water_network`, `simulate_water`,
 * `optimize_pump_schedule`, and `select_water_element` tools.
 *
 * Results are summaries sized for the tools' output budget: headline
 * numbers, the worst elements, at most a few rows. Runs go through the same
 * actions as the panel, so the user sees them in the app; cancelling a call
 * stops its run. */

import {
	DEFAULT_OUTPUT_BUDGET,
	TellegenToolError,
	type InspectWaterInput,
	type JsonValue,
	type QueryWaterInput,
	type ScheduleWaterInput,
	type SelectWaterInput,
	type SimulateWaterInput,
	type TellegenWaterAdapter,
	type ToolPayload
} from '@tellegen/webmcp';
import type { Controller } from './controller.svelte.js';
import { waterPoint } from './water-tools.svelte.js';
import { scheduleControlNote } from './controller/water-actions.svelte.js';
import {
	waterHead,
	waterStepAt,
	type WaterCase,
	type WaterRun,
	type WaterStep
} from './water.svelte.js';

const round = (v: number, places = 3) => {
	const f = 10 ** places;
	return Math.round(v * f) / f;
};
const hours = (s: number) => s / 3600;
const clip = (s: string, n = 200) => (s.length > n ? `${s.slice(0, n - 1)}…` : s);

function available(ctrl: Controller): boolean {
	return ctrl.app.waterEnabled && ctrl.water.configured;
}

function ensureAvailable(ctrl: Controller) {
	if (!available(ctrl))
		throw new TellegenToolError(
			'WATER_OFF',
			'Water networks are off. Ask the person to turn on Experimental features in Settings.'
		);
}

function findCase(ctrl: Controller, id: string): WaterCase {
	const c = ctrl.app.waterCases.find((w) => w.id === id);
	if (!c)
		throw new TellegenToolError(
			'CASE_NOT_FOUND',
			`No water case ${clip(id, 64)} is open. Call inspect_water_network for the open ones.`
		);
	return c;
}

// Preserve the exact second when a consumer queries a displayed event time.
function stepAt(run: WaterRun, t: number): WaterStep | null {
	const second = Math.round(t);
	const when = Math.abs(t - second) <= Number.EPSILON * Math.max(1, t) * 2 ? second : t;
	return run.steps[waterStepAt(run.steps, when)] ?? null;
}

/** The lowest junction pressure over a run: where, when, how low. */
function lowestPressure(c: WaterCase, run: WaterRun) {
	const index = new Map(run.nodes.map((id, i) => [id, i]));
	let best: { m: number; node: string; time_h: number } | null = null;
	const junctions = c.network.nodes.filter((n) => n.kind === 'junction');
	for (const s of run.steps) {
		for (const n of junctions) {
			const i = index.get(n.id);
			if (i === undefined) continue;
			const h = waterHead(s, i);
			if (h === null) continue;
			const p = h - n.elevation;
			if (!best || p < best.m) best = { m: p, node: n.id, time_h: hours(s.time) };
		}
	}
	return best ? { ...best, m: round(best.m, 2) } : null;
}

/** Instants per solving method, e.g. `{ gga: 25 }`. */
function solverCounts(run: WaterRun): Record<string, number> {
	const out: Record<string, number> = {};
	for (const s of run.steps) {
		const k = String(s.solver).toLowerCase();
		out[k] = (out[k] ?? 0) + 1;
	}
	return out;
}

// Long identifiers and escaping can exhaust the serialized response even
// when the row count is small. Preserve the outcome and full counts.
function bounded(result: ToolPayload): ToolPayload {
	const size = () => JSON.stringify({ ok: true, data: result }).length;
	for (const key of ['rows', 'pumps', 'tanks', 'notes', 'missing_ids']) {
		const entries = result[key];
		if (!Array.isArray(entries)) continue;
		while (entries.length && size() > DEFAULT_OUTPUT_BUDGET) {
			result.output_truncated = true;
			entries.pop();
		}
	}
	if (size() > DEFAULT_OUTPUT_BUDGET)
		return { case_id: result.case_id, status: result.status, output_truncated: true };
	return result;
}

function simulationSummary(c: WaterCase, run: WaterRun): ToolPayload {
	const index = new Map(run.nodes.map((id, i) => [id, i]));
	const tanks = c.network.tanks.slice(0, 5).map((t) => {
		const i = index.get(t.id);
		const z = c.network.nodes.find((n) => n.id === t.id)?.elevation ?? 0;
		// A loop: spreading a long run into Math.min overflows the stack.
		let lo = Infinity;
		let hi = -Infinity;
		if (i !== undefined)
			for (const s of run.steps) {
				const h = waterHead(s, i);
				if (h === null) continue;
				const level = h - z;
				if (level < lo) lo = level;
				if (level > hi) hi = level;
			}
		return {
			tank: t.id,
			min_level_m: lo <= hi ? round(lo, 2) : null,
			max_level_m: lo <= hi ? round(hi, 2) : null
		};
	});
	let maxFlow = 0;
	for (const s of run.steps) for (const q of s.flows) maxFlow = Math.max(maxFlow, Math.abs(q));
	return {
		status: run.status,
		instants: run.steps.length,
		duration_h: hours(run.duration),
		events: run.events.length,
		solvers: solverCounts(run),
		lowest_pressure: lowestPressure(c, run),
		max_flow_lps: round(maxFlow * 1000, 2),
		tank_count: c.network.tanks.length,
		tanks,
		notes: run.notes.slice(0, 2).map((n) => clip(n, 160))
	};
}

function scheduleSummary(c: WaterCase, run: WaterRun): ToolPayload {
	const r = run.schedule;
	if (!r) return { status: run.status, notes: run.notes.slice(0, 2).map((n) => clip(n, 200)) };
	const pumps = c.network.pumps.slice(0, 8).map((pump) => {
		let wh = 0;
		let speed = 0;
		let runningS = 0;
		let timedSpeed = 0;
		for (let k = 0; k < run.steps.length; k++) {
			const s = run.steps[k]!;
			const dt = (run.steps[k + 1]?.time ?? run.duration) - s.time;
			const w = s.pump_power?.find(([id]) => id === pump)?.[1] ?? 0;
			wh += (w * dt) / 3600;
			// A closed pump reports speed zero: the mean is over the time it runs.
			const sp = s.speeds?.find(([id]) => id === pump)?.[1];
			if (sp !== undefined && sp > 0) {
				speed += sp * dt;
				timedSpeed += dt;
				runningS += dt;
			} else if (sp === undefined && w > 0) {
				// A fixed-speed pump has power samples, no decision multiplier.
				runningS += dt;
			}
		}
		return {
			pump,
			energy_kwh: round(wh / 1000, 2),
			running_h: hours(runningS),
			mean_running_speed: timedSpeed ? round(speed / timedSpeed, 3) : null
		};
	});
	const bound = typeof r.bound === 'number' ? r.bound : null;
	return {
		status: run.status,
		formulation: r.formulation,
		periods: run.steps.length,
		energy_kwh: round(r.energy_kwh, 2),
		cost: r.prices === 'Network' ? round(r.cost, 2) : null,
		lower_bound: bound === null ? null : round(bound, 2),
		gap_pct:
			bound !== null &&
			Math.abs(r.cost) > 1e-9 &&
			bound <= r.cost + 1e-7 * Math.max(1, Math.abs(r.cost))
				? round((100 * Math.max(0, r.cost - bound)) / Math.abs(r.cost), 2)
				: null,
		bound_note:
			bound !== null && bound > r.cost + 1e-7 * Math.max(1, Math.abs(r.cost))
				? 'The bound exceeds the schedule objective. Check solver tolerances.'
				: typeof r.bound === 'object' && r.bound
					? clip(r.bound.error, 160)
					: null,
		iterations: r.iterations,
		pump_count: c.network.pumps.length,
		pumps
	};
}

function describe(ctrl: Controller, c: WaterCase): ToolPayload {
	const n = c.network;
	const count = (list: { kind: string }[], kind: string) =>
		list.reduce((a, x) => a + (x.kind === kind ? 1 : 0), 0);
	const step = c.step;
	return {
		case_id: c.id,
		label: clip(c.label, 80),
		file: clip(c.fileName, 80),
		displayed: ctrl.app.activeWaterId === c.id,
		nodes: {
			junctions: count(n.nodes, 'junction'),
			reservoirs: count(n.nodes, 'reservoir'),
			tanks: count(n.nodes, 'tank')
		},
		links: {
			pipes: count(n.links, 'pipe'),
			pumps: count(n.links, 'pump'),
			valves: count(n.links, 'valve')
		},
		demand_lps: round(n.nodes.reduce((a, x) => a + Math.max(x.demand, 0), 0) * 1000, 2),
		duration_h: hours(n.duration),
		hydraulic_step_h: hours(n.hydraulic_step),
		controls: n.controls,
		coordinates: n.crs ? `${n.crs.name} (${n.crs.code})` : c.coordsKind,
		on_map: c.placed,
		unsupported: n.unsupported ? clip(n.unsupported, 160) : null,
		simulation: c.simulation
			? { status: c.simulation.status, instants: c.simulation.steps.length }
			: null,
		schedule: c.schedule?.schedule
			? {
					status: c.schedule.status,
					energy_kwh: round(c.schedule.schedule.energy_kwh, 2)
				}
			: c.schedule
				? { status: c.schedule.status }
				: null,
		shown: step && c.run ? { run: c.run.kind, time_h: hours(step.time) } : null,
		selected: c.selectedNodeId
			? { kind: 'node', id: c.selectedNodeId }
			: c.selectedLinkId
				? { kind: 'link', id: c.selectedLinkId }
				: null
	};
}

function shared(ctrl: Controller, id?: string) {
	ensureAvailable(ctrl);
	const c = ctrl.app.activeWater;
	if (!c || ctrl.app.studyView || (id !== undefined && c.id !== id) || !c.tools.signal)
		throw new TellegenToolError(
			'CASE_UNAVAILABLE',
			'Display the water case and allow water access in its panel.'
		);
	return { c, grant: c.tools.signal };
}

function preview(input: SimulateWaterInput | ScheduleWaterInput | SelectWaterInput, c: WaterCase) {
	if ('elementKind' in input) {
		const exists =
			input.elementKind === 'node'
				? c.nodeById.has(input.elementId)
				: c.linkById.has(input.elementId);
		if (!exists)
			throw new TellegenToolError(
				'ELEMENT_NOT_FOUND',
				`${input.elementKind} ${clip(input.elementId, 64)} is not in the case.`
			);
		return { title: 'Select water element', details: [input.elementKind + ' ' + input.elementId] };
	}
	if (c.network.unsupported)
		throw new TellegenToolError('CASE_UNAVAILABLE', 'The water network has unsupported elements.');
	if (!('minimize' in input))
		return {
			title: 'Run water simulation',
			details: ['Method ' + (input.method ?? c.simulationMethod), 'Replace the current simulation']
		};
	if (!c.network.duration)
		throw new TellegenToolError('CASE_UNAVAILABLE', 'Scheduling requires a positive duration.');
	const pumps = new Set(c.network.pumps);
	if (!pumps.size)
		throw new TellegenToolError('CASE_UNAVAILABLE', 'The case has no pumps to schedule.');
	const unknown = input.variableSpeedPumps?.find((s) => !pumps.has(s.pump));
	if (unknown)
		throw new TellegenToolError(
			'ELEMENT_NOT_FOUND',
			`${clip(unknown.pump, 64)} is not a pump of the case. Its pumps: ${clip([...pumps].join(', '), 160)}.`
		);
	return {
		title: 'Optimise pump schedule',
		details: [
			'Replace the current schedule',
			'Minimise ' + input.minimize + ' using ' + input.formulation.toUpperCase(),
			'Minimum pressure ' + input.minPressureM + ' m',
			input.tanksRecover ? 'Recover tank levels' : 'Allow lower final tank levels',
			input.lowerBound ? 'Compute the lower bound' : 'Skip the lower bound',
			scheduleControlNote,
			'Use file efficiencies (default 75%).',
			...(input.minimize === 'cost' ? ['Peak demand charges are unsupported.'] : []),
			'A speed pattern replaces the stated speed before timed controls apply.',
			...(input.variableSpeedPumps?.length === 0 ? ['Each pump keeps its speed for the period.'] : []),
			...(input.variableSpeedPumps?.map((s) => s.pump + ' speed multiplier ' + s.min + ' to ' + s.max) ?? [
				'All pumps at 0.5 to 1.2 times their speed at each period start'
			])
		]
	};
}

function query(ctrl: Controller, input: QueryWaterInput): ToolPayload {
	ensureAvailable(ctrl);
	const c = findCase(ctrl, input.caseId);
	const kind = input.run ?? c.run?.kind ?? null;
	const run = kind === 'schedule' ? c.schedule : kind === 'simulation' ? c.simulation : null;
	if (input.run && (!run || !run.steps.length))
		throw new TellegenToolError(
			'CASE_DATA_UNAVAILABLE',
			`The case has no ${input.run} results yet. Run ${input.run === 'schedule' ? 'optimize_pump_schedule' : 'simulate_water'} first.`
		);
	const step =
		run && run.steps.length
			? input.timeH !== undefined
				? stepAt(run, input.timeH * 3600)
				: c.step
					? stepAt(run, c.step.time)
					: (run.steps.at(-1) ?? null)
			: null;
	const nodeAt = run ? new Map(run.nodes.map((id, i) => [id, i])) : null;
	const linkAt = run ? new Map(run.links.map((id, i) => [id, i])) : null;
	const ids = input.elementIds ? new Set(input.elementIds) : null;
	const kinds = input.kinds ? new Set(input.kinds) : null;
	type Row = { [k: string]: JsonValue };
	let rows: Row[];
	if (input.elementKind === 'node') {
		rows = c.network.nodes
			.filter((n) => (!ids || ids.has(n.id)) && (!kinds || kinds.has(n.kind)))
			.map((n) => {
				const i = nodeAt?.get(n.id);
				const head = step && i !== undefined ? waterHead(step, i) : null;
				return {
					id: n.id,
					kind: n.kind,
					head_m: head === null ? null : round(head, 2),
					pressure_m: head === null ? null : round(head - n.elevation, 2),
					demand_lps: round(n.demand * 1000, 3)
				};
			});
	} else {
		rows = c.network.links
			.filter((l) => (!ids || ids.has(l.id)) && (!kinds || kinds.has(l.kind)))
			.map((l) => {
				const i = linkAt?.get(l.id);
				const q = step && i !== undefined ? step.flows[i]! : null;
				const area = l.diameter ? (Math.PI * l.diameter * l.diameter) / 4 : null;
				const w = step?.pump_power?.find(([id]) => id === l.id)?.[1];
				return {
					id: l.id,
					kind: l.kind,
					flow_lps: q === null ? null : round(q * 1000, 3),
					velocity_mps: q !== null && area ? round(Math.abs(q) / area, 3) : null,
					power_kw: w === undefined ? null : round(w / 1000, 2)
				};
			});
	}
	if (ids && !rows.length)
		throw new TellegenToolError('ELEMENT_NOT_FOUND', 'None of the named elements is in the case.');
	const found = new Set(rows.map((r) => r.id));
	const missing = ids ? [...ids].filter((id) => !found.has(id)) : [];
	const total = rows.length;
	const sortBy = input.sortBy;
	if (sortBy && sortBy !== 'id') {
		const value = (r: Row) => {
			const v = r[sortBy];
			if (typeof v !== 'number') return null;
			return sortBy === 'flow_lps' ? Math.abs(v) : v;
		};
		const sign = input.direction === 'asc' ? 1 : -1;
		rows.sort((a, b) => {
			const va = value(a);
			const vb = value(b);
			if (va === null) return vb === null ? 0 : 1;
			if (vb === null) return -1;
			return sign * (va - vb);
		});
	} else if (sortBy === 'id') {
		const sign = input.direction === 'asc' ? 1 : -1;
		rows.sort((a, b) => sign * String(a.id).localeCompare(String(b.id)));
	}
	return {
		case_id: c.id,
		run: run ? run.kind : null,
		// A running run's rows are not final.
		status: run ? run.status : null,
		time_h: step ? hours(step.time) : null,
		total,
		rows: rows.slice(0, input.limit),
		// EPANET IDs have at most 31 characters; a few say enough.
		...(missing.length
			? {
					missing_count: missing.length,
					missing_ids: missing.slice(0, 3).map((id) => clip(id, 32))
				}
			: {})
	};
}

/** Run `work` (an action that starts a run of `c` and awaits it): refuse
 * while `c` is busy, then display `c`, and stop that run (only that one) if
 * the call is cancelled. Nothing changes in the app before the busy check.
 * Afterwards `c` must still be open, and water still on. */
async function withStop(
	ctrl: Controller,
	c: WaterCase,
	signal: AbortSignal,
	work: () => Promise<unknown>
) {
	signal.throwIfAborted();
	if (c.running)
		throw new TellegenToolError(
			'BUSY',
			'A simulation or schedule of this case is running in the app. Wait for it to finish, then retry.'
		);
	if (ctrl.app.activeWaterId !== c.id) ctrl.water.activate(c);
	// The action registers its run before its first await.
	const done = work();
	const stop = ctrl.water.stopper(c);
	signal.addEventListener('abort', stop, { once: true });
	// Cancelled while the run started: the listener would never fire.
	if (signal.aborted) stop();
	try {
		await done;
	} finally {
		signal.removeEventListener('abort', stop);
	}
	signal.throwIfAborted();
	ensureAvailable(ctrl);
	if (!ctrl.app.waterCases.includes(c))
		throw new TellegenToolError('CASE_NOT_FOUND', 'The case was closed during the run.');
}

async function simulate(ctrl: Controller, input: SimulateWaterInput, signal: AbortSignal) {
	// Waiting in the queue may have outlived the call.
	signal.throwIfAborted();
	ensureAvailable(ctrl);
	const c = findCase(ctrl, input.caseId);
	if (c.network.unsupported)
		throw new TellegenToolError(
			'CASE_UNAVAILABLE',
			`Cannot be simulated: ${clip(c.network.unsupported)}`
		);
	const method = input.method
		? ({ auto: 'Automatic', gga: 'Gga', content: 'Content', nc: 'Nc' } as const)[input.method]
		: null;
	// Set inside the run, after withStop's busy check, and restored once the
	// run has started: a refused call, or one that names no method, leaves
	// the panel's choice alone.
	await withStop(ctrl, c, signal, () => {
		const chosen = c.simulationMethod;
		if (method) c.simulationMethod = method;
		const run = ctrl.water.simulate(c);
		c.simulationMethod = chosen;
		return run;
	});
	const run = c.simulation;
	if (!run) throw new TellegenToolError('TOOL_FAILED', 'The simulation did not start.');
	if (run.status === 'failed')
		throw new TellegenToolError(
			'TOOL_FAILED',
			`The simulation failed: ${clip(run.notes.join('; '))}`
		);
	return { case_id: c.id, ...simulationSummary(c, run) };
}

async function schedule(ctrl: Controller, input: ScheduleWaterInput, signal: AbortSignal) {
	signal.throwIfAborted();
	ensureAvailable(ctrl);
	const c = findCase(ctrl, input.caseId);
	const speeds =
		input.variableSpeedPumps ?? c.network.pumps.map((pump) => ({ pump, min: 0.5, max: 1.2 }));
	await withStop(ctrl, c, signal, () =>
		ctrl.water.schedule(c, {
			speeds,
			prices: input.minimize === 'cost' ? 'Network' : 'Unit',
			minPressure: input.minPressureM,
			tanksRecover: input.tanksRecover,
			formulation: input.formulation,
			bound: input.lowerBound
		})
	);
	const run = c.schedule;
	if (!run) throw new TellegenToolError('TOOL_FAILED', 'The optimisation did not start.');
	if (run.status === 'failed')
		throw new TellegenToolError(
			'TOOL_FAILED',
			`The optimisation failed: ${clip(run.notes.join('; '))}`
		);
	return { case_id: c.id, ...scheduleSummary(c, run) };
}

function select(ctrl: Controller, input: SelectWaterInput): ToolPayload {
	ensureAvailable(ctrl);
	const c = findCase(ctrl, input.caseId);
	// The panel's actions toggle; only select what is not already selected.
	if (input.elementKind === 'node' && c.selectedNodeId !== input.elementId)
		ctrl.water.selectNode(c.id, input.elementId);
	if (input.elementKind === 'link' && c.selectedLinkId !== input.elementId)
		ctrl.water.selectLink(c.id, input.elementId);
	return { case_id: c.id, selected: { kind: input.elementKind, id: input.elementId } };
}

/** The water part of the WebMCP adapter. `enqueue` serializes the calls
 * that change what the app shows with the adapter's other mutations. */
export function createWaterWebMcpAdapter(
	ctrl: Controller,
	enqueue: <T>(operation: () => Promise<T>) => Promise<T>
): TellegenWaterAdapter {
	async function change<I extends SimulateWaterInput | ScheduleWaterInput | SelectWaterInput>(
		input: I,
		request: AbortSignal,
		work: (ctrl: Controller, input: I, signal: AbortSignal) => Promise<ToolPayload> | ToolPayload
	) {
		request.throwIfAborted();
		const command = structuredClone(input);
		const { c, grant } = shared(ctrl, command.caseId);
		if (c.toolBusy)
			throw new TellegenToolError('BUSY', 'Wait for the current water calculation to finish.');
		const before = waterPoint(c);
		const signal = AbortSignal.any([grant, request]);
		const current = () => {
			signal.throwIfAborted();
			if (shared(ctrl, command.caseId).c !== c || !before.same())
				throw new TellegenToolError(
					'STALE_CASE',
					'The displayed network or result changed. Review a new request.'
				);
		};
		return enqueue(async () => {
			current();
			const { title, details } = preview(command, c);
			const decision = await c.tools.review(title, details, signal);
			if (decision === 'unavailable')
				throw new TellegenToolError('CASE_UNAVAILABLE', 'This host cannot display the water review.');
			if (decision === 'busy')
				throw new TellegenToolError('BUSY', 'Another water request is awaiting review.');
			if (decision !== 'approved')
				throw new TellegenToolError('CANCELLED', 'Water operation cancelled.');
			current();
			const pending = work(ctrl, command, signal);
			const sequence = c.runSequence;
			try {
				const result = await pending;
				signal.throwIfAborted();
				if (c.runSequence !== sequence)
					throw new TellegenToolError('STALE_CASE', 'A newer water run replaced this request.');
				if (shared(ctrl, command.caseId).c !== c)
					throw new TellegenToolError('STALE_CASE', 'The displayed water case changed.');
				return bounded(result);
			} finally {
				if (
					sequence === c.runSequence &&
					!before.same() &&
					!c.toolBusy &&
					ctrl.app.waterCases.includes(c)
				)
					c.tools.remember(before, waterPoint(c), 'elementKind' in command);
			}
		});
	}
	return {
		available: () => available(ctrl),
		onAvailabilityChange(listener) {
			let on = available(ctrl);
			return ctrl.app.preferences.subscribe(() => {
				if (available(ctrl) === on) return;
				on = available(ctrl);
				listener();
			});
		},
		inspect: (input, signal) => {
			signal.throwIfAborted();
			return describe(ctrl, shared(ctrl, input.caseId).c);
		},
		query: (input, signal) => {
			signal.throwIfAborted();
			shared(ctrl, input.caseId);
			return bounded(query(ctrl, input));
		},
		simulate: (input, signal) => change(input, signal, simulate),
		schedule: (input, signal) => change(input, signal, schedule),
		select: (input, signal) => change(input, signal, select)
	};
}
