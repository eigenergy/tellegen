/** Bus voltages of a distribution time simulation, per unit of the rated level. */
import type { BrowserMcSimulation, McChannel } from '@tellegen/engine/simulation';
import type { DistGraph } from '@tellegen/engine';
import { galvanicZones } from './diagram/galvanic-zones.js';
import { neutralTerminal, phaseLabel } from './multiconductor.js';

type Rows = Pick<BrowserMcSimulation, 'info' | 'channelsAt'>;

/** One phase of one bus: where its magnitude and angle, and its neutral's,
 * stand among the recorded channels. -1 is a grounded or absent neutral. */
interface Phase {
	terminal: string;
	magnitude: number;
	angle: number;
	neutralMagnitude: number;
	neutralAngle: number;
}

export interface PhaseTrace {
	terminal: string;
	label: string;
	/** Volts to the neutral, or to ground at a bus without one. */
	volts: Float64Array;
}

/** A bus's lowest and highest phase voltage over a run, per unit, and when. */
export interface VoltageRange {
	lowest: number;
	lowestStep: number;
	highest: number;
	highestStep: number;
}

/** How the phase voltages of all buses are spread at each step, per unit. */
export type FeederBands = Record<'lowest' | 'p5' | 'median' | 'p95' | 'highest', Float32Array>;

/** Per unit of the rated voltage. An open side is infinite. */
export interface VoltageLimits {
	low: number;
	high: number;
}

/** What to measure a change from: the same step of another run, or one fixed
 * step of any run. */
export interface VoltageReference {
	voltages: BusVoltages;
	step: number | null;
}

/** The phase voltage that differs most from its reference, per unit. */
export interface LargestChange {
	bus: string;
	step: number;
	by: number;
}

const RADIANS = Math.PI / 180;

function phaseVolts(row: Float64Array, p: Phase): number {
	const v = row[p.magnitude];
	if (p.neutralMagnitude < 0) return v;
	const n = row[p.neutralMagnitude];
	const angle = (row[p.angle] - row[p.neutralAngle]) * RADIANS;
	return Math.sqrt(Math.max(0, v * v + n * n - 2 * v * n * Math.cos(angle)));
}

const median = (values: number[]) => values.sort((a, b) => a - b)[values.length >> 1];

/** Values from high to low, as the share of a run at or above each level.
 * `points` may differ from the number of values, to draw two runs alike. */
export function durationCurve(values: ArrayLike<number>, points = values.length): Float64Array {
	const sorted = Float64Array.from(values).sort().reverse();
	return Float64Array.from(
		{ length: points },
		(_, k) => sorted[Math.floor(((k + 0.5) * sorted.length) / points)]
	);
}

export class BusVoltages {
	private readonly phases = new Map<string, Phase[]>();
	/** Rated volts of a phase, by bus. */
	private readonly rated = new Map<string, number>();
	/** Where each rated bus's phases stand in a row of `levels`. */
	private readonly slots = new Map<string, [from: number, to: number]>();
	/** Every rated phase voltage at every step taken in, per unit. */
	private readonly levels: Float32Array[] = [];
	private readonly ranges = new Map<string, VoltageRange>();
	private readonly bands: FeederBands;
	private size = 0;
	private counted = { low: NaN, high: NaN, folded: 0, steps: new Map<string, number>() };
	// Weak, so that a closed case's voltages do not stay in memory.
	private matched: { to: WeakRef<BusVoltages>; at: Int32Array } | null = null;
	private changed = {
		to: null as WeakRef<BusVoltages> | null,
		step: null as number | null,
		folded: 0,
		largest: null as LargestChange | null
	};
	/** The largest distance from the rated voltage over the steps so far, per unit. */
	spread = 0;

	constructor(
		private readonly run: Rows,
		private readonly graph: DistGraph
	) {
		const steps = () => new Float32Array(run.info.step_count);
		this.bands = { lowest: steps(), p5: steps(), median: steps(), p95: steps(), highest: steps() };
		const channels = new Map<string, { terminal: string; magnitude: number; angle: number }[]>();
		run.info.channels.forEach((c: McChannel, at) => {
			if (c.element !== null || (c.quantity !== 'voltage_v' && c.quantity !== 'voltage_deg'))
				return;
			const bus = c.bus.toLowerCase();
			let terminals = channels.get(bus);
			if (!terminals) channels.set(bus, (terminals = []));
			let t = terminals.find((t) => t.terminal === c.terminal);
			if (!t) terminals.push((t = { terminal: c.terminal, magnitude: -1, angle: -1 }));
			t[c.quantity === 'voltage_v' ? 'magnitude' : 'angle'] = at;
		});
		for (const bus of graph.buses) {
			const found = channels.get(bus.id.toLowerCase());
			if (!found) continue;
			const neutral = neutralTerminal(bus.terminals, bus.neutral_terminal);
			const n = found.find((t) => t.terminal === neutral);
			this.phases.set(
				bus.id,
				found
					.filter((t) => t !== n && t.magnitude >= 0)
					.map((t) => ({
						terminal: t.terminal,
						magnitude: t.magnitude,
						angle: t.angle,
						neutralMagnitude: n?.magnitude ?? -1,
						neutralAngle: n?.angle ?? -1
					}))
			);
		}
	}

	/** A winding states its line-to-line voltage, or its own if it has one
	 * phase. These are a factor of √3 apart, so the first step tells which one
	 * the phases of its network have. */
	private rate(row: Float64Array) {
		const { buses } = this.graph;
		for (const zone of galvanicZones(this.graph).zones) {
			const nominal = Math.max(0, ...zone.buses.map((i) => buses[i].nominal_voltage ?? 0));
			const volts = zone.buses
				.flatMap((i) => (this.phases.get(buses[i].id) ?? []).map((p) => phaseVolts(row, p)))
				.filter((v) => v > 0);
			if (!nominal || !volts.length) continue;
			const ratio = median(volts) / nominal;
			// Midway between 1 and 1/√3 on a ratio scale.
			const rated = ratio > 3 ** -0.25 ? nominal : nominal / Math.sqrt(3);
			for (const i of zone.buses) this.rated.set(buses[i].id, rated);
		}
	}

	/** Take in the steps up to `completed`. */
	extend(completed: number) {
		for (let step = this.levels.length; step < completed; step++) {
			const row = this.run.channelsAt(step);
			if (step === 0) {
				this.rate(row);
				let at = 0;
				for (const [bus, phases] of this.phases)
					if (this.rated.has(bus) && phases.length)
						this.slots.set(bus, [at, (at += phases.length)]);
				this.size = at;
			}
			const level = new Float32Array(this.size);
			for (const [bus, [from, to]] of this.slots) {
				const phases = this.phases.get(bus)!;
				const rated = this.rated.get(bus)!;
				let range = this.ranges.get(bus);
				if (!range)
					this.ranges.set(
						bus,
						(range = { lowest: Infinity, lowestStep: 0, highest: -Infinity, highestStep: 0 })
					);
				for (let k = from; k < to; k++) {
					const pu = (level[k] = phaseVolts(row, phases[k - from]) / rated);
					if (pu < range.lowest) [range.lowest, range.lowestStep] = [pu, step];
					if (pu > range.highest) [range.highest, range.highestStep] = [pu, step];
				}
			}
			this.levels.push(level);
			if (!this.size) continue;
			const sorted = level.slice().sort();
			const rank = (q: number) => sorted[Math.round(q * (sorted.length - 1))];
			this.bands.lowest[step] = sorted[0];
			this.bands.p5[step] = rank(0.05);
			this.bands.median[step] = rank(0.5);
			this.bands.p95[step] = rank(0.95);
			this.bands.highest[step] = sorted[sorted.length - 1];
			this.spread = Math.max(this.spread, 1 - sorted[0], sorted[sorted.length - 1] - 1);
		}
	}

	/** Per bus, the phase voltage furthest from its rated value at a step. */
	at(step: number): Map<string, number> {
		const level = this.levels[step];
		const out = new Map<string, number>();
		for (const [bus, [from, to]] of this.slots) {
			let worst = level[from];
			for (let k = from + 1; k < to; k++)
				if (Math.abs(level[k] - 1) > Math.abs(worst - 1)) worst = level[k];
			out.set(bus, worst);
		}
		return out;
	}

	/** Every phase of a bus at a step, per unit; empty if it was not recorded. */
	phasesAt(bus: string, step: number): { terminal: string; pu: number }[] {
		const [from] = this.slots.get(bus) ?? [0];
		const phases = this.slots.has(bus) ? this.phases.get(bus)! : [];
		return phases.map((p, k) => ({ terminal: p.terminal, pu: this.levels[step][from + k] }));
	}

	/** Every phase voltage together, over the first `completed` steps; null if
	 * fewer than two buses have one. */
	feeder(completed: number): FeederBands | null {
		if (this.slots.size < 2) return null;
		const { lowest, p5, median, p95, highest } = this.bands;
		const part = (values: Float32Array) => values.subarray(0, completed);
		return {
			lowest: part(lowest),
			p5: part(p5),
			median: part(median),
			p95: part(p95),
			highest: part(highest)
		};
	}

	/** Each bus's lowest and highest phase voltage so far. */
	get extremes(): ReadonlyMap<string, VoltageRange> {
		return this.ranges;
	}

	/** Per bus, the number of steps with a phase voltage outside the limits. */
	outside({ low, high }: VoltageLimits): ReadonlyMap<string, number> {
		if (this.counted.low !== low || this.counted.high !== high)
			this.counted = { low, high, folded: 0, steps: new Map() };
		const { steps } = this.counted;
		for (; this.counted.folded < this.levels.length; this.counted.folded++) {
			const level = this.levels[this.counted.folded];
			for (const [bus, [from, to]] of this.slots)
				for (let k = from; k < to; k++)
					if (level[k] < low || level[k] > high) {
						steps.set(bus, (steps.get(bus) ?? 0) + 1);
						break;
					}
		}
		return steps;
	}

	/** Whether any bus is outside the limits at a step. */
	isOutside(step: number, { low, high }: VoltageLimits): boolean {
		return (
			this.slots.size > 0 && (this.bands.lowest[step] < low || this.bands.highest[step] > high)
		);
	}

	/** The bus with the phase voltage furthest outside the limits at a step. */
	furthestOutside(step: number, { low, high }: VoltageLimits): string | null {
		const level = this.levels[step];
		let worst: string | null = null;
		let excess = 0;
		for (const [bus, [from, to]] of this.slots)
			for (let k = from; k < to; k++) {
				const by = Math.max(low - level[k], level[k] - high);
				if (by > excess) [worst, excess] = [bus, by];
			}
		return worst;
	}

	/** For each place in a row of `levels`, the same phase's in the other run,
	 * or -1. */
	private match(to: BusVoltages): Int32Array {
		if (this.matched?.to.deref() === to) return this.matched.at;
		const at = new Int32Array(this.size).fill(-1);
		for (const [bus, [from]] of this.slots) {
			const other = to.find(bus);
			const slot = other === null ? undefined : to.slots.get(other);
			if (!slot) continue;
			const theirs = to.phases.get(other!)!;
			this.phases.get(bus)!.forEach((phase, k) => {
				const same = theirs.findIndex((p) => p.terminal === phase.terminal);
				if (same >= 0) at[from + k] = slot[0] + same;
			});
		}
		this.matched = { to: new WeakRef(to), at };
		return at;
	}

	/** Per bus, the largest change of a phase voltage at a step. */
	change(step: number, { voltages, step: fixed }: VoltageReference): Map<string, number> {
		const out = new Map<string, number>();
		const level = this.levels[step];
		const base = voltages.levels[fixed ?? step];
		if (!level || !base) return out;
		const at = this.match(voltages);
		for (const [bus, [from, to]] of this.slots)
			for (let k = from; k < to; k++) {
				if (at[k] < 0) continue;
				const by = level[k] - base[at[k]];
				if (Math.abs(by) >= Math.abs(out.get(bus) ?? 0)) out.set(bus, by);
			}
		return out;
	}

	/** The largest change at any step both have; null if they share no phase. */
	largestChange({ voltages, step: fixed }: VoltageReference): LargestChange | null {
		if (this.changed.to?.deref() !== voltages || this.changed.step !== fixed)
			this.changed = { to: new WeakRef(voltages), step: fixed, folded: 0, largest: null };
		const changed = this.changed;
		const end =
			fixed === null ? Math.min(this.levels.length, voltages.levels.length) : this.levels.length;
		for (; changed.folded < end; changed.folded++)
			for (const [bus, by] of this.change(changed.folded, { voltages, step: fixed }))
				if (!changed.largest || Math.abs(by) > Math.abs(changed.largest.by))
					changed.largest = { bus, step: changed.folded, by };
		return changed.largest;
	}

	/** This run's spelling of a bus name, or null if it has no such bus. */
	find(bus: string): string | null {
		if (this.phases.has(bus)) return bus;
		const name = bus.toLowerCase();
		for (const id of this.phases.keys()) if (id.toLowerCase() === name) return id;
		return null;
	}

	ratedVolts(bus: string): number | null {
		return this.rated.get(bus) ?? null;
	}

	/** Every phase of a bus over the first `completed` steps; empty if the bus
	 * was not recorded. */
	traces(bus: string, completed: number): PhaseTrace[] {
		const phases = this.phases.get(bus) ?? [];
		const out = phases.map((p) => ({
			terminal: p.terminal,
			label: phaseLabel(p.terminal),
			volts: new Float64Array(completed)
		}));
		for (let step = 0; step < completed; step++) {
			const row = this.run.channelsAt(step);
			phases.forEach((p, k) => (out[k].volts[step] = phaseVolts(row, p)));
		}
		return out;
	}
}
