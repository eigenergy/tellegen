import type { McDispatchTarget, McOpfLimit, McOpfReport, McOpfSetpoint } from '@tellegen/engine';
import { snapshotFromMcOpf, type DispatchView } from './dispatch.js';
import { snapshotSummary } from './summary.js';
import type { GraphInputs } from './graph-inputs.js';
import type { PairZone } from './snapshot.js';

export const stateLabel = {
	at_limit: 'At limit',
	weakly_active: 'Weakly active',
	near_limit: 'Near limit',
	interior: 'Interior',
	violated: 'Violated',
	not_enforced: 'Not enforced'
} satisfies Record<McOpfLimit['state'], string>;

export const unit = {
	active_w: 'W',
	reactive_var: 'var',
	apparent_va: 'VA',
	current_a: 'A',
	voltage_v: 'V',
	angle_rad: 'rad',
	tap: 'tap'
} satisfies Record<McOpfLimit['quantity'], string>;

export const groups = {
	changed: 'Model changes',
	omitted: 'Omissions',
	representation: 'Representation changes',
	unmodeled: 'Limits outside this model',
	applicability: 'Applicability'
} satisfies Record<McOpfReport['analysis']['findings'][number]['group'], string>;

type Device = Pick<McDispatchTarget, 'device' | 'kind' | 'channel'>;
type Selection = { kind: 'bus' | 'edge'; id: string };
export function deviceKey(d: Device) {
	return JSON.stringify([d.kind, d.device, d.channel]);
}

type LimitKey = McOpfLimit['target'];
function limitKey(t: LimitKey) {
	return JSON.stringify([t.owner, t.element, t.channel]);
}

/** Associate channel limits only with the matching coil, even at repeated device names. */
export function deviceIndex(report: McOpfReport) {
	const bounds = new Map<string, McOpfLimit>();
	for (const row of report.analysis.device_bounds) {
		const { target, quantity, side } = row;
		if (target.location === 'coil') bounds.set(`${limitKey(target)}-${quantity}-${side}`, row);
	}
	const channelBuses = new Map(report.setpoints.map((r) => [deviceKey(r.target), r.bus]));
	return {
		address(t: LimitKey): Selection | null {
			if (t.owner === 'bus') return { kind: 'bus', id: t.element };
			if (t.owner === 'generator' || t.owner === 'inverter') {
				const bus = channelBuses.get(limitKey(t));
				return bus === undefined ? null : { kind: 'bus', id: bus };
			}
			return { kind: 'edge', id: t.element };
		},
		range(r: McOpfSetpoint, quantity: 'active_w' | 'reactive_var') {
			const active = quantity === 'active_w';
			const [low, high] = active ? r.bounds_w : r.bounds_var;
			const before = active ? r.baseline_w : r.baseline_var;
			const after = r[quantity];
			const key = `${deviceKey(r.target)}-${quantity}`;
			return {
				low,
				high,
				before,
				after,
				lower: bounds.get(`${key}-lower`),
				upper: bounds.get(`${key}-upper`)
			};
		}
	};
}

export function binding(row?: McOpfLimit) {
	return row?.state === 'at_limit' || row?.state === 'weakly_active';
}

/** Retain a bounded set of scalars per view, never a cache of extra feeder copies. */
export function compareViews(report: McOpfReport, graph: Pick<GraphInputs, 'buses' | 'branches'>) {
	const views = ['baseline', 'point', 'checked'] as const;
	const zones = new Set<PairZone>();
	const points = views.flatMap((view: DispatchView) => {
		const point = report[view];
		if (!point) return [];
		const snapshot = snapshotFromMcOpf(report, view, graph.buses, graph.branches);
		if (!snapshot) return [];
		const summary = snapshotSummary(snapshot);
		for (const z of summary.zones) zones.add(z.zone);
		const checked =
			summary.loading ||
			snapshot.buses.some((r) => r.pairs.some((p) => p.min !== null && p.max !== null));
		return [
			{
				view,
				source: point.source_kw,
				losses: point.line_losses_w,
				violations: checked ? summary.counts.voltage + summary.counts.overload : null,
				range: summary.zones,
				peak: summary.loading?.value ?? null,
				unbalance: summary.unbalance
			}
		];
	});
	return { points, zones: [...zones] };
}
