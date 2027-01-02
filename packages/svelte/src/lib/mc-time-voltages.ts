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

const RADIANS = Math.PI / 180;

function phaseVolts(row: Float64Array, p: Phase): number {
	const v = row[p.magnitude];
	if (p.neutralMagnitude < 0) return v;
	const n = row[p.neutralMagnitude];
	const angle = (row[p.angle] - row[p.neutralAngle]) * RADIANS;
	return Math.sqrt(Math.max(0, v * v + n * n - 2 * v * n * Math.cos(angle)));
}

const median = (values: number[]) => values.sort((a, b) => a - b)[values.length >> 1];

export class BusVoltages {
	private readonly phases = new Map<string, Phase[]>();
	/** Rated volts of a phase, by bus. */
	private readonly rated = new Map<string, number>();
	private folded = 0;
	/** The largest distance from the rated voltage over the steps so far, per unit. */
	spread = 0;

	constructor(
		private readonly run: Rows,
		private readonly graph: DistGraph
	) {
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
		for (; this.folded < completed; this.folded++) {
			const row = this.run.channelsAt(this.folded);
			if (this.folded === 0) this.rate(row);
			for (const bus of this.phases.keys()) {
				const pu = this.furthest(row, bus);
				if (pu !== null) this.spread = Math.max(this.spread, Math.abs(pu - 1));
			}
		}
	}

	private furthest(row: Float64Array, bus: string): number | null {
		const rated = this.rated.get(bus);
		if (rated === undefined) return null;
		let worst: number | null = null;
		for (const p of this.phases.get(bus)!) {
			const pu = phaseVolts(row, p) / rated;
			if (worst === null || Math.abs(pu - 1) > Math.abs(worst - 1)) worst = pu;
		}
		return worst;
	}

	/** Per bus, the phase voltage furthest from its rated value at a step. */
	at(step: number): Map<string, number> {
		const row = this.run.channelsAt(step);
		const out = new Map<string, number>();
		for (const bus of this.phases.keys()) {
			const pu = this.furthest(row, bus);
			if (pu !== null) out.set(bus, pu);
		}
		return out;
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
