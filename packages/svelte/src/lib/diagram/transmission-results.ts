import type {
	BranchLoading,
	NetworkBranch,
	NetworkBus,
	SolutionFlow,
	Solution,
	SolveDiagnostic
} from '@tellegen/engine';
import type { RGBA } from '../colors.js';
import {
	bindingBranches,
	resultStatus,
	cleanStatus,
	limitWords,
	LOADING_TOLERANCE,
	percent,
	statusWords
} from './verdict.js';

export { LOADING_TOLERANCE };

/** Display tolerances suppress rounding noise; they are not solver feasibility tolerances. */
export const VOLTAGE_TOLERANCE_PU = 1e-5;
export const DEFAULT_LOADING_WARNING = 0.9;
/** Fixed across solves. Values outside the domain clamp; case limits determine violations. */
export const VOLTAGE_DOMAIN = { lo: 0.9, hi: 1.1 } as const;
export const voltageGradient = 'linear-gradient(90deg, #2166ac, #dedbd2, #b66a35)';

export type VoltageState =
	'deenergized' | 'missing' | 'unbounded' | 'invalid-limits' | 'normal' | 'low' | 'high';
export interface VoltageAssessment {
	state: VoltageState;
	/** Distance beyond the violated limit, per unit. */
	exceedance: number;
}

export function assessVoltage(
	value: number | undefined,
	bus: Pick<NetworkBus, 'vmin_pu' | 'vmax_pu'>,
	deenergized = false
): VoltageAssessment {
	const result = (state: VoltageState, exceedance = 0) => ({
		state,
		exceedance
	});
	if (deenergized) return result('deenergized');
	if (value === undefined || !Number.isFinite(value) || value < 0) return result('missing');
	const { vmin_pu: lo, vmax_pu: hi } = bus;
	if (
		(lo !== undefined && (!Number.isFinite(lo) || lo < 0)) ||
		(hi !== undefined && (!Number.isFinite(hi) || hi <= 0)) ||
		(lo !== undefined && hi !== undefined && lo > hi)
	)
		return result('invalid-limits');
	if (lo !== undefined && value < lo - VOLTAGE_TOLERANCE_PU) return result('low', lo - value);
	if (hi !== undefined && value > hi + VOLTAGE_TOLERANCE_PU) return result('high', value - hi);
	return result(lo === undefined && hi === undefined ? 'unbounded' : 'normal');
}

export type LoadingState =
	| 'deenergized'
	| 'inactive'
	| 'missing'
	| 'unknown'
	| 'unrated'
	| 'normal'
	| 'warning'
	| 'at-limit'
	| 'violation';

/** The source rating and solve metadata are separate from the network's editable rating.
 * Legacy responses remain unknown: a topology rating may have changed since that solve.
 * None of these states implies an economically binding constraint. */
export function assessLoading(
	flow: Pick<SolutionFlow, 'loading' | 'loading_info'> | undefined,
	inService: boolean,
	warning = DEFAULT_LOADING_WARNING,
	deenergized = false
): LoadingState {
	if (!Number.isFinite(warning) || warning < 0 || warning >= 1)
		throw new RangeError('Loading warning must be a finite fraction from 0 up to 1');
	if (!inService) return 'inactive';
	if (deenergized) return 'deenergized';
	if (!flow || !Number.isFinite(flow.loading) || flow.loading < 0) return 'missing';
	const info = flow.loading_info;
	if (!info || (info.basis !== 'mw' && info.basis !== 'mva')) return 'unknown';
	if (info.rating_source === 'synthesized' || info.rating === undefined) return 'unrated';
	if (!Number.isFinite(info.rating) || info.rating <= 0 || info.rating_source !== 'stated')
		return 'unknown';
	if (flow.loading > 1 + LOADING_TOLERANCE) return 'violation';
	if (flow.loading >= 1 - LOADING_TOLERANCE) return 'at-limit';
	return flow.loading >= warning ? 'warning' : 'normal';
}

/** States with a percentage against a stated rating (the rest are unknown, unrated or off). */
const RATED_STATES: ReadonlySet<LoadingState> = new Set([
	'normal',
	'warning',
	'at-limit',
	'violation'
]);
export const isRated = (state: LoadingState | undefined) => !!state && RATED_STATES.has(state);

/** Read the committed flow metadata once for the network totals, line list and
 * peak. Use the topology for coverage and status. Its editable ratings may have changed. */
export function flowSummary(
	formulation: string,
	solution: Pick<Solution, 'vm' | 'flows'> & {
		branch_constraints?: Parameters<typeof bindingBranches>[1];
		diagnostics?: readonly Pick<SolveDiagnostic, 'code' | 'buses'>[] | null;
	},
	branches: readonly Pick<NetworkBranch, 'id' | 'status' | 'from' | 'to'>[]
) {
	const flagged = bindingBranches(formulation, solution.branch_constraints);
	const powerFlow = formulation === 'acpf' || formulation === 'dcpf';
	const deenergized = new Set(
		(solution.diagnostics ?? [])
			.filter((d) => d.code === 'island_deenergized')
			.flatMap((d) => d.buses)
	);
	const inactive = new Set<number>();
	const missing = new Set<number>();
	for (const b of branches) {
		if (b.status !== 1 || deenergized.has(b.from) || deenergized.has(b.to)) inactive.add(b.id);
		// PowerIO folds a self-loop into a bus shunt, with no separate flow row.
		else if (b.from !== b.to || !Number.isFinite(b.from)) missing.add(b.id);
	}
	const at = flagged ?? new Set<number>();
	const over = new Set<number>();
	let peak: SolutionFlow | null = null;
	let losses: number | null = null;
	let completeLosses = true;
	let completeLoading = true;
	for (const flow of solution.flows) {
		if (inactive.has(flow.branch)) continue;
		missing.delete(flow.branch);
		// Active power enters the branch at both terminals. Losses do not
		// depend on the availability of a thermal rating.
		if (flow.pt != null && Number.isFinite(flow.mw) && Number.isFinite(flow.pt))
			losses = (losses ?? 0) + (flow.mw + flow.pt);
		else completeLosses = false;
		const state = assessLoading(flow, true);
		if (state === 'missing' && flow.loading_info?.rating_source === 'stated')
			completeLoading = false;
		if (!isRated(state)) continue;
		if (!peak || flow.loading > peak.loading) peak = flow;
		if (state === 'violation') over.add(flow.branch);
		if (!powerFlow && !flagged && state === 'at-limit') at.add(flow.branch);
	}

	let voltage: { min: number; max: number } | null = null;
	for (const { bus, value } of solution.vm ?? []) {
		if (deenergized.has(bus) || !Number.isFinite(value)) continue;
		if (!voltage) voltage = { min: value, max: value };
		else {
			voltage.min = Math.min(voltage.min, value);
			voltage.max = Math.max(voltage.max, value);
		}
	}
	// Keep individual violations and explicit solver flags even if a partial
	// result cannot establish a network maximum, loss or measured count.
	if (missing.size || !completeLoading) peak = null;
	if (missing.size || !completeLosses || !Number.isFinite(losses)) losses = null;
	const limits = powerFlow ? over : at;
	return {
		label:
			over.size && !powerFlow && at.size
				? 'Lines at or over limit'
				: over.size
					? 'Lines over limit'
					: limitWords(formulation).lines,
		flagged: flagged !== null,
		binds: (flow: Pick<SolutionFlow, 'branch' | 'loading'>) => limits.has(flow.branch),
		count: limits.size,
		// Without a stated rating or solver flags there is no count to report.
		reportedCount: flagged || peak ? limits.size : null,
		overloaded: (flow: Pick<SolutionFlow, 'branch' | 'loading'>) => over.has(flow.branch),
		peak,
		stats: {
			voltage,
			losses,
			maxLoading: peak?.loading ?? null,
			overloads: over.size
		}
	};
}

/** DC power flow and DC OPF solve angles only, never voltage magnitudes. */
export const isDc = (formulation: string) => formulation === 'dcopf' || formulation === 'dcpf';

/** Alarm red (#B3261E) for a line at or over its rating; amber only for one near it. */
export function operatingLoadingColor(state: LoadingState): RGBA {
	if (state === 'violation' || state === 'at-limit') return [179, 38, 30, 255];
	if (state === 'warning') return [210, 137, 27, 245];
	if (state === 'normal') return [158, 153, 144, 190];
	return [155, 150, 140, 130];
}

export function operatingVoltageColor(
	value: number | undefined,
	bus: NetworkBus,
	deenergized = false
): RGBA {
	const { state } = assessVoltage(value, bus, deenergized);
	if (
		state === 'missing' ||
		state === 'invalid-limits' ||
		state === 'deenergized' ||
		state === 'unbounded'
	)
		return [180, 175, 165, 160];
	if (state === 'low') return [33, 102, 172, 255];
	if (state === 'high') return [190, 32, 36, 255];
	const t = Math.max(0, Math.min(1, ((value as number) - VOLTAGE_DOMAIN.lo) / 0.2));
	const a = t < 0.5 ? [33, 102, 172] : [222, 219, 210];
	const b = t < 0.5 ? [222, 219, 210] : [182, 106, 53];
	const u = t < 0.5 ? t * 2 : (t - 0.5) * 2;
	return [
		Math.round(a[0] + (b[0] - a[0]) * u),
		Math.round(a[1] + (b[1] - a[1]) * u),
		Math.round(a[2] + (b[2] - a[2]) * u),
		240
	];
}

/** Preserve extrema and their identities rather than hiding a station problem in an average. */
export function stationVoltageSummary(
	buses: NetworkBus[],
	values: ReadonlyMap<number, number>,
	deenergized: ReadonlySet<number> = new Set()
) {
	let min: { bus: number; value: number } | null = null;
	let max: { bus: number; value: number } | null = null;
	let worst: {
		bus: number;
		value: number;
		assessment: VoltageAssessment;
	} | null = null;
	let unknown = 0;
	let disconnected = 0;
	for (const bus of buses) {
		const value = values.get(bus.id);
		const assessment = assessVoltage(value, bus, deenergized.has(bus.id));
		if (assessment.state === 'deenergized') {
			disconnected++;
			continue;
		}
		if (assessment.state === 'missing') {
			unknown++;
			continue;
		}
		if (assessment.state === 'unbounded' || assessment.state === 'invalid-limits') unknown++;
		const entry = { bus: bus.id, value: value as number };
		if (!min || entry.value < min.value) min = entry;
		if (!max || entry.value > max.value) max = entry;
		if (
			assessment.exceedance > 0 &&
			(!worst || assessment.exceedance > worst.assessment.exceedance)
		)
			worst = { ...entry, assessment };
	}
	return { min, max, worst, unknown, disconnected };
}

/** DC never acquires a voltage magnitude from an angle or a nominal-kV column. */
export function operatingVoltages(
	solution: Solution | null,
	formulation: string
): Map<number, number> {
	if (
		!solution ||
		(solution.formulation !== undefined && solution.formulation !== formulation) ||
		isDc(formulation)
	)
		return new Map();
	const values =
		formulation === 'socwr'
			? solution.w.map((v) => ({
					bus: v.bus,
					value: v.value >= 0 ? Math.sqrt(v.value) : NaN
				}))
			: (solution.vm ?? []);
	return new Map(values.map((v) => [v.bus, v.value]));
}

export function operatingContext(
	formulation: string,
	solution: Solution | null,
	solving: boolean,
	error: boolean
) {
	const dc = isDc(formulation);
	const dcBasis = isDc(solution?.formulation ?? formulation);
	const mismatch = !!solution?.formulation && solution.formulation !== formulation;
	return {
		status: resultStatus(solution) ?? '',
		voltage: !dc,
		dcBasis,
		relaxed: formulation === 'socwr',
		/** The result's state in a word or two; empty when it is current. */
		freshness: mismatch
			? 'Out of date'
			: solving
				? 'Solving…'
				: error
					? solution
						? 'Out of date'
						: 'No result'
					: solution
						? ''
						: 'No result',
		stale: solving || error || mismatch,
		/** A result is shown, current or not. */
		solved: !!solution,
		/** The result when it is for the chosen calculation; null for another calculation's. */
		current: mismatch ? null : solution,
		/** What loading is measured against. */
		basis: dcBasis ? 'MW / rating' : 'MVA / rating'
	};
}

/** A short status for a diagram panel: the result's state when it is not current, else the
 * solver's status when it did not fully succeed; null when there is nothing to flag. */
export function freshnessNote(context: ReturnType<typeof operatingContext>): string | null {
	if (context.stale || !context.solved) return context.freshness || null;
	return !context.status || cleanStatus(context.status) ? null : statusWords(context.status);
}

/** A gauge to place: the branch's screen point it describes (`ax`, `ay`). */
export type GaugeCandidate = {
	edge: number;
	ax: number;
	ay: number;
	loading: number;
	state: LoadingState;
	selected: boolean;
};
/** A placed gauge: its box's top-left corner (`x`, `y`), joined to its branch by a leader. */
export type OperatingGauge = GaugeCandidate & { x: number; y: number };

export const GAUGE_WIDTH = 54;
export const GAUGE_HEIGHT = 22;
/** Box offsets from the branch point, tried in order: the four corners close in, then the
 * sides, then the same again further out, so a cluster of flagged branches fans out instead
 * of stacking. A gap keeps the leader visible. */
const GAUGE_OFFSETS: [number, number][] = [10, 36, 64].flatMap((d) => [
	[d, -GAUGE_HEIGHT - d],
	[-GAUGE_WIDTH - d, -GAUGE_HEIGHT - d],
	[d, d],
	[-GAUGE_WIDTH - d, d],
	[d + 6, -GAUGE_HEIGHT / 2],
	[-GAUGE_WIDTH - d - 6, -GAUGE_HEIGHT / 2]
]);
/** Clear space kept between two gauges, and around every flagged branch point. */
const GAUGE_GAP = 6;

/** Fixed-size, local gauges. Selection wins, followed by violations and warnings. Each gauge
 * takes the first free spot around its branch point that covers no other gauge, no other branch
 * point and no `obstacles` point (such as a generator symbol); a gauge with no such spot takes the
 * first one that covers no other gauge. The available canvas rectangle, collisions and the budget
 * limit clutter independently of network size. */
export function placeOperatingGauges(
	candidates: GaugeCandidate[],
	rect: { left: number; top: number; right: number; bottom: number },
	budget: number,
	obstacles: readonly (readonly [number, number])[] = []
): OperatingGauge[] {
	if (budget <= 0) return [];
	const rank = (g: GaugeCandidate) =>
		(g.selected
			? 1e9
			: g.state === 'violation' || g.state === 'at-limit'
				? 1e6
				: g.state === 'warning'
					? 1e4
					: 0) + g.loading;
	const inside = (x: number, y: number, w: number, h: number) =>
		x >= rect.left && x + w <= rect.right && y >= rect.top && y + h <= rect.bottom;
	// The branch point itself must be visible, or the leader would point off screen. Dropping
	// the rest before sorting keeps the sort to what is on screen.
	const sorted = candidates
		.filter((g) => [g.ax, g.ay, g.loading].every(Number.isFinite) && inside(g.ax, g.ay, 0, 0))
		.sort((a, b) => rank(b) - rank(a) || a.edge - b.edge)
		.slice(0, budget * 4);
	const covers = (x: number, y: number, px: number, py: number, pad = GAUGE_GAP) =>
		px > x - pad && px < x + GAUGE_WIDTH + pad && py > y - pad && py < y + GAUGE_HEIGHT + pad;
	const placed: OperatingGauge[] = [];
	const clearOfGauges = (x: number, y: number) =>
		!placed.some(
			(p) =>
				Math.abs(p.x - x) < GAUGE_WIDTH + GAUGE_GAP && Math.abs(p.y - y) < GAUGE_HEIGHT + GAUGE_GAP
		);
	const spot = (g: GaugeCandidate, strict: boolean): [number, number] | null => {
		for (const [dx, dy] of GAUGE_OFFSETS) {
			const x = g.ax + dx;
			const y = g.ay + dy;
			if (!inside(x, y, GAUGE_WIDTH, GAUGE_HEIGHT) || !clearOfGauges(x, y)) continue;
			if (
				strict &&
				(sorted.some((o) => covers(x, y, o.ax, o.ay)) ||
					obstacles.some(([ox, oy]) => covers(x, y, ox, oy, GAUGE_GAP + 6)))
			)
				continue;
			return [x, y];
		}
		return null;
	};
	const left: GaugeCandidate[] = [];
	for (const g of sorted) {
		if (placed.length >= budget) break;
		const at = spot(g, true);
		if (at) placed.push({ ...g, x: at[0], y: at[1] });
		else left.push(g);
	}
	// A crowded branch still gets its gauge, over a neighbour's point if it must.
	for (const g of left) {
		if (placed.length >= budget) break;
		const at = spot(g, false);
		if (at) placed.push({ ...g, x: at[0], y: at[1] });
	}
	return placed;
}

/** Where a gauge's leader meets its box: the nearest point of the box to the branch point. */
export function gaugeLeader(g: OperatingGauge): [number, number] {
	return [
		Math.max(g.x, Math.min(g.ax, g.x + GAUGE_WIDTH)),
		Math.max(g.y, Math.min(g.ay, g.y + GAUGE_HEIGHT))
	];
}

/** A gauge's percentage, to one decimal on every gauge, so neighbours compare at a glance. */
export const gaugeText = percent;

export const loadingStateText: Record<LoadingState, string> = {
	deenergized: 'de-energized',
	inactive: 'out of service',
	missing: 'no data',
	unknown: 'unrated',
	unrated: 'unrated',
	normal: 'normal',
	warning: 'warning',
	'at-limit': 'at rating',
	violation: 'overload'
};

/** Equipment percentage labels are meaningful only against a stated rating. */
export const hasStatedRating = (info: BranchLoading | undefined) =>
	info?.rating_source === 'stated' && Number.isFinite(info.rating) && (info.rating ?? 0) > 0;
