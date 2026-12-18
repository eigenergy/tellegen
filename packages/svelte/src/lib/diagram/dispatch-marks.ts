import type { McOpfLimit, McOpfReport } from '@tellegen/engine';
import { sensColor, type RGBA } from '../colors.js';
import { quantity } from '../format.js';
import { snapshotFromMcOpf, type DispatchView } from './dispatch.js';
import { deviceIndex } from './dispatch-insights.js';
import type { GraphInputs } from './graph-inputs.js';
import type { ResultSnapshot } from './snapshot.js';
import type { LabelState } from './value-labels.js';

export const dispatchModes = {
	change: 'Change in voltage and loading',
	'change-q': 'Change in reactive generation',
	binding: 'Binding limits',
	'ac-error': 'AC error'
} as const;

export type DispatchMode = keyof typeof dispatchModes;
export function isDispatchMode(mode: string): mode is DispatchMode {
	return Object.hasOwn(dispatchModes, mode);
}
export function available(mode: string, report?: McOpfReport | null) {
	switch (mode) {
		case 'change':
			return !!report?.baseline;
		case 'binding':
			return (
				!!report &&
				report.status !== 'stopped' &&
				!!(report.analysis.network_limits.length || report.analysis.device_bounds.length)
			);
		case 'change-q':
			return !!report?.setpoints.length;
		case 'ac-error':
			return !!report?.checked;
		default:
			return true;
	}
}

type Label = { text: string; state: LabelState; priority: number; value: number; color: RGBA };
function activeLimit(row: McOpfLimit): Label | null {
	const severity =
		row.hidden_violation || row.checked_violation || row.state === 'violated'
			? 4
			: row.state === 'at_limit'
				? 3
				: row.state === 'weakly_active'
					? 2
					: row.state === 'near_limit'
						? 1
						: 0;
	if (!severity) return null;
	const marker = ['', '△', '◇', '◆', '!'][severity];
	const color: RGBA[] = [
		[0, 0, 0, 0],
		[40, 138, 123, 255],
		[49, 125, 201, 255],
		[216, 133, 18, 255],
		[212, 58, 60, 255]
	];
	const channel = row.target.terminals.join('–') || String(row.target.channel + 1);
	const side = row.side === 'upper' ? 'max' : 'min';
	return {
		text: `${marker} ${channel} ${side}`,
		state: severity === 4 ? 'violation' : severity >= 2 ? 'warning' : 'normal',
		value: severity,
		priority: severity,
		color: color[severity]
	};
}
const edgeKey = (kind: string | undefined, name: string) => JSON.stringify([kind, name]);

// Preserve three significant digits on small feeder errors. A displayed
// zero must agree with a zero on the associated color scale.
export function markValue(value: number, signed = false) {
	const magnitude = Math.abs(value);
	if (magnitude > 0 && magnitude < 0.001)
		return (signed && value > 0 ? '+' : '') + value.toExponential(2);
	if (magnitude > 0 && magnitude < 1)
		return quantity(value, '', { signed, decimals: 2 - Math.floor(Math.log10(magnitude)) });
	return quantity(value, '', { signed, figures: 3 });
}
function setPeak(map: Map<string, Label>, key: string, value: number, label: string, unit: string) {
	if (!Number.isFinite(value) || (map.get(key)?.priority ?? -1) >= Math.abs(value)) return;
	map.set(key, {
		text: `${label} ${markValue(value, true)} ${unit}`.trim(),
		value,
		priority: Math.abs(value),
		state: 'normal',
		color: sensColor(0)
	});
}
function normalize(map: Map<string, Label>) {
	let scale = 0;
	for (const item of map.values()) scale = Math.max(scale, item.priority);
	for (const item of map.values()) {
		item.priority = scale ? item.priority / scale : 0;
		item.color = sensColor(scale ? item.value / scale : 0);
	}
	return map.size ? scale : null;
}
type Axes = Pick<GraphInputs, 'buses' | 'branches'>;

/** Use signed terminal values at the largest absolute change. Buses and
 * branches have different units and each gets its own symmetric scale. */
export function dispatchMarks(
	report: McOpfReport,
	mode: DispatchMode,
	graph: Axes,
	point: ResultSnapshot
) {
	const buses = new Map<string, Label>();
	const edges = new Map<string, Label>();
	if (mode === 'binding') {
		const index = deviceIndex(report);
		function insert(row: McOpfLimit) {
			const mark = activeLimit(row);
			if (!mark) return;
			const address = index.address(row.target);
			if (!address) return;
			const map = address.kind === 'bus' ? buses : edges;
			const key = address.kind === 'bus' ? address.id : edgeKey(row.target.owner, address.id);
			if ((map.get(key)?.priority ?? -1) < mark.priority) map.set(key, mark);
		}
		report.analysis.network_limits.forEach(insert);
		report.analysis.device_bounds.forEach(insert);
	} else if (mode === 'change-q') {
		const q = new Map<string, number>();
		for (const row of report.setpoints)
			q.set(row.bus, (q.get(row.bus) ?? 0) + row.reactive_var - row.baseline_var);
		for (const [id, value] of q) setPeak(buses, id, value, '', 'var');
	} else if (mode === 'ac-error') {
		for (const r of report.analysis.voltage_errors)
			setPeak(buses, r.bus, r.error_v, r.terminal, 'V');
		for (const r of report.analysis.line_errors) {
			const k = edgeKey(r.kind, r.device);
			setPeak(edges, k, r.from_current_error_a, `${r.conductor + 1}F`, 'A');
			setPeak(edges, k, r.to_current_error_a, `${r.conductor + 1}T`, 'A');
		}
	} else if (mode === 'change' && report.baseline) {
		const original = new Map(
			report.baseline.nodes.map((r) => [JSON.stringify([r.bus, r.terminal]), r.voltage_v])
		);
		for (const r of report.point.nodes) {
			const v = original.get(JSON.stringify([r.bus, r.terminal]));
			if (v !== undefined) setPeak(buses, r.bus, r.voltage_v - v, r.terminal, 'V');
		}
		const baseline = snapshotFromMcOpf(report, 'baseline', graph.buses, graph.branches);
		baseline?.branches.forEach((before, i) => {
			const after = point.branches[i];
			const branch = graph.branches[i];
			if (before.loading !== null && after.loading !== null)
				setPeak(edges, edgeKey(branch.kind, branch.id), after.loading - before.loading, '', 'pp');
		});
	}
	return {
		busScale: mode === 'binding' ? null : normalize(buses),
		edgeScale: mode === 'binding' ? null : normalize(edges),
		buses: graph.buses.map((b) => buses.get(b.id)),
		edges: graph.branches.map((e) => edges.get(edgeKey(e.kind, e.id)))
	};
}

/** The drawing reads consumption as positive. Sum each generating device's
 * channels once and keep the class in the key, even on a name collision. */
export function dispatchPowers(report: McOpfReport, view: DispatchView) {
	const out = new Map<string, { p: number; q: number }>();
	for (const row of report.setpoints) {
		const key = JSON.stringify([
			row.target.kind === 'inverter' ? 'ibr' : 'generator',
			row.target.device
		]);
		const value = out.get(key) ?? { p: 0, q: 0 };
		value.p -= view === 'baseline' ? row.baseline_w : row.active_w;
		value.q -= view === 'baseline' ? row.baseline_var : row.reactive_var;
		out.set(key, value);
	}
	return out;
}
