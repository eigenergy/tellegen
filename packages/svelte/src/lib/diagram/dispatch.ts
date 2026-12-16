import type { McOpfPoint, McOpfReport } from '@tellegen/engine';
import { neutralTerminal } from '../multiconductor.js';
import {
	GROUND,
	busSnapshot,
	type BranchEnd,
	type BranchSnapshot,
	type BusSnapshot,
	type ResultSnapshot,
	type SnapshotBranch,
	type SnapshotBus
} from './snapshot.js';

/** Each point belongs to the same immutable feeder and channel selection. */
export type DispatchView = 'baseline' | 'point' | 'checked';
type Wire = McOpfPoint['conductors'][number];
type Terminal = McOpfPoint['nodes'][number];

function voltageRows(bus: SnapshotBus, values: Map<string, Terminal> | undefined): BusSnapshot {
	const neutral = neutralTerminal(bus.terminals, bus.neutral);
	const phasors = (name: string) => {
		const node = values?.get(name);
		if (!node || node.angle_rad === null) return undefined;
		return {
			re: node.voltage_v * Math.cos(node.angle_rad),
			im: node.voltage_v * Math.sin(node.angle_rad)
		};
	};
	// A Kron-reduced or magnitude-only point cannot supply a return phasor.
	// Its terminal values are relative to ground. Leave pair limits off those rows.
	const projected = !neutral || phasors(neutral) ? busSnapshot(bus, phasors) : null;
	if (projected?.pairs.length) return projected;
	const result: BusSnapshot = { pairs: [], unbalance: projected?.unbalance ?? null };
	for (const terminal of bus.terminals) {
		const node = values?.get(terminal);
		if (!node || terminal === neutral) continue;
		const ground = bus.limits?.phaseGround?.find((b) => b.terminal === terminal);
		result.pairs.push({
			pair: [terminal, GROUND],
			zone: 'phase–ground',
			volts: node.voltage_v,
			min: ground?.min ?? null,
			max: ground?.max ?? null
		});
	}
	return result;
}

function end(rows: Wire[], bus: string, names: string[]): BranchEnd | null {
	const ports = rows.flatMap((row) => [row.from, row.to]).filter((p) => p.bus === bus);
	const map = new Map(ports.map((p) => [p.terminal, p]));
	if (!ports.length || map.size !== ports.length) return null;
	const currents = names.flatMap((terminal) => {
		const port = map.get(terminal);
		return port ? [{ terminal, amps: port.current_a }] : [];
	});
	if (currents.length !== ports.length) return null;
	return {
		p: ports.reduce((sum, p) => sum + p.p_w, 0) / 1000,
		q: ports.reduce((sum, p) => sum + p.q_var, 0) / 1000,
		currents
	};
}

function branchSnapshot(
	b: SnapshotBranch,
	wires: Wire[],
	estimated: boolean,
	primary: boolean,
	limits: McOpfReport['analysis']['network_limits']
): BranchSnapshot {
	const from = b.inService ? end(wires, b.from, b.fromTerminals) : null;
	const to = b.inService ? end(wires, b.to, b.toTerminals) : null;
	const row: BranchSnapshot = {
		ends: [from, to],
		loading: null,
		basis: null,
		primary,
		loss: from && to && primary && !estimated ? { p: from.p + to.p, q: from.q + to.q } : null
	};
	if (!from || !to) return row;
	const index = new Map(wires.map((w) => [w.conductor, w]));
	for (const l of limits) {
		const wire = index.get(l.target.channel);
		if (!wire || !(l.limit > 0) || l.side !== 'upper') continue;
		const amps = l.quantity === 'current_a';
		if (!amps && l.quantity !== 'apparent_va') continue;
		const location = l.target.location;
		for (const port of location === 'from'
			? [wire.from]
			: location === 'to'
				? [wire.to]
				: [wire.from, wire.to]) {
			const value = amps ? port.current_a : Math.hypot(port.p_w, port.q_var);
			const ratio = (100 * value) / l.limit;
			if (!Number.isFinite(ratio) || (row.loading !== null && ratio <= row.loading)) continue;
			row.loading = ratio;
			row.basis = amps
				? 'Maximum conductor current against rating'
				: 'Maximum conductor apparent power against rating';
		}
	}
	return row;
}

export function dispatchLabel(report: McOpfReport, view: DispatchView): string {
	const formulation = report.calculation === 'mc_linear_opf' ? 'LinDist3Flow' : 'IVR';
	if (view === 'baseline') return 'Baseline AC power flow';
	if (view === 'checked') return `AC replay of ${formulation} dispatch`;
	if (report.status === 'stopped') return 'Stopped IVR iterate, unverified';
	return report.status === 'linear_estimate'
		? 'Linear estimate (LinDist3Flow)'
		: 'Nonlinear solution (IVR)';
}

/** The same result feeds the workbench, conductor detail, schematic and CSV.
 * Missing measurements stay missing on every view, including excluded islands. */
export function snapshotFromMcOpf(
	report: McOpfReport,
	view: DispatchView,
	buses: SnapshotBus[],
	branches: SnapshotBranch[]
): ResultSnapshot | null {
	const point = report[view];
	if (!point) return null;
	const estimated = point.method === 'lin_dist3_flow';
	const nodes = new Map<string, Map<string, Terminal>>();
	for (const n of point.nodes) {
		let bus = nodes.get(n.bus);
		if (!bus) nodes.set(n.bus, (bus = new Map()));
		bus.set(n.terminal, n);
	}
	const key = (kind: string | undefined, id: string) => JSON.stringify([kind, id]);
	const byId = new Map<string, Wire[]>();
	for (const c of point.conductors) {
		const k = key(c.kind, c.device);
		let rows = byId.get(k);
		if (!rows) byId.set(k, (rows = []));
		rows.push(c);
	}
	const ratings = new Map<string, McOpfReport['analysis']['network_limits']>();
	for (const limit of report.analysis.network_limits) {
		const k = key(limit.target.owner, limit.target.element);
		let group = ratings.get(k);
		if (!group) ratings.set(k, (group = []));
		group.push(limit);
	}
	const seen = new Set<string>();
	const provenance = [
		dispatchLabel(report, view),
		`Dispatch status ${report.status}`,
		`Source import ${point.source_kw} kW`,
		`Objective ${report.objective}`
	];
	if (report.scope)
		provenance.push(`${report.scope.excluded_bus_count} source-less buses excluded`);
	if (view !== 'baseline' && !report.checked) provenance.push('AC check unavailable');
	if (estimated) provenance.push('Terminal magnitudes only. No line losses or voltage angles.');
	return {
		kind: report.calculation === 'mc_linear_opf' ? 'opf-linear' : 'opf-nonlinear',
		label: dispatchLabel(report, view),
		provenance,
		iterations: point.iterations,
		buses: buses.map((bus) => voltageRows(bus, nodes.get(bus.id))),
		branches: branches.map((branch) => {
			const k = key(branch.kind, branch.id);
			const primary = !seen.has(k);
			seen.add(k);
			return branchSnapshot(branch, byId.get(k) ?? [], estimated, primary, ratings.get(k) ?? []);
		})
	};
}
