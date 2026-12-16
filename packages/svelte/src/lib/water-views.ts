/** The water diagram's views (experimental): what each one shows, the
 * service limits it is judged against, and the per-element states. Pure, so
 * the thresholds are tested without a renderer.
 *
 * Pressures and heads are metres of water, flows m³/s, velocities m/s and
 * headlosses metres per kilometre of pipe. */

import type { WaterCase as WaterNetwork, WaterLink } from '@tellegen/engine';
import { waterHead, type WaterRun } from './water.svelte.js';

export type WaterView = 'network' | 'pressure' | 'head' | 'flow' | 'stress';

/** The views, always offered so users see what the diagram shows. All but
 * Network need a run. */
export const WATER_VIEWS: { value: WaterView; label: string; needsRun: boolean }[] = [
	{ value: 'network', label: 'Network', needsRun: false },
	{ value: 'pressure', label: 'Pressure', needsRun: true },
	{ value: 'head', label: 'Head', needsRun: true },
	{ value: 'flow', label: 'Flow', needsRun: true },
	{ value: 'stress', label: 'Stress', needsRun: true }
];

/** Service limits. The defaults are common design values: a minimum
 * service pressure of about 20 m, a maximum of 80 m, velocities up to 2 m/s
 * and headlosses up to 10 m/km in distribution mains; below 0.05 m/s water
 * stands. Utilities set their own. */
export interface WaterLimits {
	minPressure: number;
	maxPressure: number;
	maxVelocity: number;
	maxHeadloss: number;
	stagnant: number;
}

export const DEFAULT_LIMITS: WaterLimits = {
	minPressure: 20,
	maxPressure: 80,
	maxVelocity: 2,
	maxHeadloss: 10,
	stagnant: 0.05
};

/** A limits record read back from storage: known keys with finite,
 * non-negative values, the defaults otherwise. */
export function readLimits(value: unknown): WaterLimits {
	const out = { ...DEFAULT_LIMITS };
	if (!value || typeof value !== 'object') return out;
	for (const key of Object.keys(DEFAULT_LIMITS) as (keyof WaterLimits)[]) {
		const v = (value as Record<string, unknown>)[key];
		if (
			typeof v === 'number' &&
			Number.isFinite(v) &&
			v >= 0 &&
			(v > 0 || (key !== 'maxVelocity' && key !== 'maxHeadloss'))
		)
			out[key] = v;
	}
	if (out.maxPressure <= out.minPressure) {
		out.minPressure = DEFAULT_LIMITS.minPressure;
		out.maxPressure = DEFAULT_LIMITS.maxPressure;
	}
	return out;
}

/** Mean velocity in a link of diameter `d` (m) carrying `q` (m³/s); null
 * without a diameter (pumps). */
export function velocity(d: number | null, q: number): number | null {
	if (!d || d <= 0) return null;
	return Math.abs(q) / ((Math.PI * d * d) / 4);
}

/** Headloss per kilometre of a pipe whose ends are at heads `a` and `b`;
 * null for links without a length (pumps, valves). */
export function headlossPerKm(length: number | null, a: number, b: number): number | null {
	if (!length || length <= 0) return null;
	return (1000 * Math.abs(a - b)) / length;
}

export type PressureState = 'negative' | 'low' | 'high' | 'ok';

export function pressureState(p: number, limits: WaterLimits): PressureState {
	if (p < 0) return 'negative';
	if (p < limits.minPressure) return 'low';
	if (p > limits.maxPressure) return 'high';
	return 'ok';
}

/** Where `p` lies in the service band: −1 at the minimum, 0 mid-band, +1 at
 * the maximum; beyond ±1 is a violation (as `bandPosition` for voltages). */
export function pressureBand(p: number, limits: WaterLimits): number {
	return (
		(2 * p - limits.minPressure - limits.maxPressure) / (limits.maxPressure - limits.minPressure)
	);
}

export type LinkStress = 'fast' | 'steep' | 'stagnant' | 'ok';

/** A pipe's stress: too fast first (the limit that damages), then too steep
 * a headloss (energy and pressure lost), then standing water (quality). */
export function linkStress(
	v: number | null,
	hl: number | null,
	limits: WaterLimits,
	slowest = v
): LinkStress {
	if (v !== null && v > limits.maxVelocity) return 'fast';
	if (hl !== null && hl > limits.maxHeadloss) return 'steep';
	if (slowest !== null && slowest < limits.stagnant) return 'stagnant';
	return 'ok';
}

/** A tank within a tenth of its range of empty or full. */
export function tankState(head: number, minHead: number, maxHead: number): 'empty' | 'full' | 'ok' {
	const span = maxHead - minHead;
	if (!(span > 0)) return 'ok';
	const f = (head - minHead) / span;
	return f <= 0.1 ? 'empty' : f >= 0.9 ? 'full' : 'ok';
}

/** Extremes over every step of a run, per run node and link index: the
 * lowest and highest pressure, the highest velocity and headloss. */
export interface RunExtremes {
	minPressure: Float64Array;
	maxPressure: Float64Array;
	maxFlow: Float64Array;
	minVelocity: Float64Array;
	tankHead: Float64Array;
	maxVelocity: Float64Array;
	maxHeadloss: Float64Array;
}

/** {@link RunExtremes} of `run`; NaN where a value is not defined (no
 * elevation for a node, no diameter or length for a link, or no instant in
 * which the link carried at least `noFlow`, below which a head difference
 * is no friction loss). */
export function runExtremes(network: WaterNetwork, run: WaterRun, noFlow = 1e-9): RunExtremes {
	const nodeAt = new Map(network.nodes.map((n) => [n.id, n]));
	const linkAt = new Map<string, WaterLink>(network.links.map((l) => [l.id, l]));
	const runNode = new Map(run.nodes.map((id, i) => [id, i]));
	const elevation = Float64Array.from(run.nodes, (id) => {
		const n = nodeAt.get(id);
		return n && n.kind === 'junction' ? n.elevation : NaN;
	});
	const ends = run.links.map((id) => {
		const l = linkAt.get(id);
		return {
			from: l ? (runNode.get(l.from) ?? -1) : -1,
			to: l ? (runNode.get(l.to) ?? -1) : -1,
			d: l?.diameter ?? null,
			length: l?.kind === 'pipe' ? l.length : null
		};
	});
	const tanks = new Map((network.tanks ?? []).map((t) => [t.id, t]));
	const middle = Float64Array.from(run.nodes, (id) => {
		const t = tanks.get(id);
		return t ? (t.min_head + t.max_head) / 2 : NaN;
	});
	const out: RunExtremes = {
		maxFlow: new Float64Array(run.links.length),
		minVelocity: new Float64Array(run.links.length).fill(NaN),
		tankHead: new Float64Array(run.nodes.length).fill(NaN),
		minPressure: new Float64Array(run.nodes.length).fill(NaN),
		maxPressure: new Float64Array(run.nodes.length).fill(NaN),
		maxVelocity: new Float64Array(run.links.length).fill(NaN),
		maxHeadloss: new Float64Array(run.links.length).fill(NaN)
	};
	const lower = (a: Float64Array, i: number, v: number) => {
		if (!(a[i]! <= v)) a[i] = v;
	};
	const higher = (a: Float64Array, i: number, v: number) => {
		if (!(a[i]! >= v)) a[i] = v;
	};
	for (const s of run.steps) {
		for (let i = 0; i < run.nodes.length; i++) {
			const z = elevation[i]!;
			const h = waterHead(s, i);
			if (h === null) continue;
			if (!Number.isNaN(middle[i])) {
				const other = out.tankHead[i]!;
				if (Number.isNaN(other) || Math.abs(h - middle[i]!) > Math.abs(other - middle[i]!))
					out.tankHead[i] = h;
			}
			if (Number.isNaN(z)) continue;
			lower(out.minPressure, i, h - z);
			higher(out.maxPressure, i, h - z);
		}
		for (let k = 0; k < ends.length; k++) {
			const e = ends[k]!;
			const q = s.flows[k];
			if (q === undefined) continue;
			const v = velocity(e.d, q);
			higher(out.maxFlow, k, Math.abs(q));
			if (v !== null) {
				higher(out.maxVelocity, k, v);
				lower(out.minVelocity, k, v);
			}
			if (e.from >= 0 && e.to >= 0 && Math.abs(q) >= noFlow) {
				const from = waterHead(s, e.from);
				const to = waterHead(s, e.to);
				if (from === null || to === null) continue;
				const hl = headlossPerKm(e.length, from, to);
				if (hl !== null) higher(out.maxHeadloss, k, hl);
			}
		}
	}
	return out;
}
