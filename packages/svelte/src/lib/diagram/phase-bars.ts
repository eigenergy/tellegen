import { pairVoltageLabel, type BranchEnd, type PairVoltage } from './snapshot.js';
import { neutralTerminal, phaseLabel } from '../multiconductor.js';
import { pairState, type VoltageState } from './summary.js';

const clampPercent = (x: number) => Math.max(0, Math.min(100, x));

export interface PairBar {
	pair: [string, string];
	/** The pair as people read it (`A–N`). */
	label: string;
	volts: number;
	state: VoltageState;
	/** Band and marker in percent of the track; the track is the declared band ±25 %. `null`
	 * band when limits are undeclared, then the marker sits mid-track. */
	band: { left: number; width: number } | null;
	marker: number;
}

/** Each pair on its own band, so position reads as margin to the limits rather than volts. */
export function pairBar(p: PairVoltage): PairBar {
	const state = pairState(p);
	if (p.min === null || p.max === null || !(p.max > p.min))
		return {
			pair: p.pair,
			label: pairVoltageLabel(p),
			volts: p.volts,
			state,
			band: null,
			marker: 50
		};
	const span = p.max - p.min;
	const lo = p.min - 0.25 * span;
	const x = (v: number) => (100 * (v - lo)) / (1.5 * span);
	return {
		pair: p.pair,
		label: pairVoltageLabel(p),
		volts: p.volts,
		state,
		band: { left: x(p.min), width: x(p.max) - x(p.min) },
		marker: clampPercent(x(p.volts))
	};
}

export interface ConductorBar {
	terminal: string;
	/** The terminal as people read it (`A`, `N`). */
	label: string;
	amps: number;
	/** Percent of the largest conductor current across both ends. */
	fill: number;
	neutral: boolean;
}

export interface ConductorBars {
	scaleAmps: number;
	ends: ({ p: number; q: number; bars: ConductorBar[] } | null)[];
	/** Neutral current as a percentage of the largest phase current at the first live end. */
	neutralShare: number | null;
}

/** Conductor |I| at both ends on one scale; neutral current is called out as an unbalance signal.
 * `declared` is the from bus's neutral (`null` when it has none); left out, the conductor names
 * decide through {@link neutralTerminal}, as everywhere else. */
export function conductorBars(
	ends: [BranchEnd | null, BranchEnd | null],
	declared?: string | null
): ConductorBars | null {
	const live = ends.filter((e): e is BranchEnd => !!e?.currents.length);
	if (!live.length) return null;
	const neutral =
		declared !== undefined ? declared : neutralTerminal(live[0].currents.map((c) => c.terminal));
	const scaleAmps = Math.max(
		...live.flatMap((e) => e.currents.map((c) => c.amps)).filter(Number.isFinite),
		1e-9
	);
	const first = live[0];
	const n = first.currents.find((c) => c.terminal === neutral);
	const phaseMax = Math.max(
		0,
		...first.currents.filter((c) => c.terminal !== neutral).map((c) => c.amps)
	);
	return {
		scaleAmps,
		ends: ends.map((e) =>
			e?.currents.length
				? {
						p: e.p,
						q: e.q,
						bars: e.currents.map((c) => ({
							terminal: c.terminal,
							label: phaseLabel(c.terminal, neutral),
							amps: c.amps,
							fill: clampPercent((100 * c.amps) / scaleAmps),
							neutral: c.terminal === neutral
						}))
					}
				: null
		),
		neutralShare: n && phaseMax > 0 ? (100 * n.amps) / phaseMax : null
	};
}

/** Leave room for the baseline when a chosen control interval
 * excludes it. Equal bounds meet at a single position. */
export function dispatchBar(low: number, high: number, before: number, after: number) {
	const left = Math.min(before, after, low);
	const right = Math.max(before, after, high);
	const position = (v: number) =>
		left === right ? 50 : clampPercent(((v - left) / (right - left)) * 100);
	return {
		lower: position(low),
		upper: position(high),
		baseline: position(before),
		marker: position(after)
	};
}
