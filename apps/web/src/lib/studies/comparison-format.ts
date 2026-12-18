import { LOADING_AT_LIMIT, LOADING_ATTENTION, plain, signed } from '@tellegen/svelte';
import type { ComparisonPage, ComparisonRow, ComparisonSpec } from '@tellegen/svelte/webmcp';
import type { configuredComparisons } from './comparisons.js';

export type Service = ReturnType<typeof configuredComparisons>;
export type Site = ReturnType<Service['sites']>[number];
export type Kind = NonNullable<ComparisonSpec['sweep']>['kind'];
export type RankBy = NonNullable<ComparisonSpec['rank_by']>;
export const priorities = {
	generation_cost: 'Lowest generation cost',
	max_loading: 'Lowest maximum line loading',
	min_voltage: 'Highest minimum voltage'
};
export const siteName = (kind: Kind, site: Site) =>
	(kind === 'bus' ? 'Bus ' : 'Line ') + site.number + (site.name ? ', ' + site.name : '');
export const unit = (kind: Kind, calculation: string) =>
	kind === 'branch' && calculation !== 'dcopf' ? 'MVA' : 'MW';

const precision = new Intl.NumberFormat('en', { maximumFractionDigits: 5 });
const rounded = new Intl.NumberFormat('en', { maximumFractionDigits: 2 });
export function format(n: number, delta = false) {
	if (!Number.isFinite(n)) return '—';
	if (n && Math.abs(n) < 0.00001) return (delta && n > 0 ? '+' : '') + n.toExponential(2);
	return (delta ? signed : plain)(n, precision);
}
// Match the line key and the inspector on either side of the rating.
// A solved binding constraint can be slightly above or below 100%.
const loadTolerance = 1 - LOADING_AT_LIMIT;
export function loadingStatus(load: number | null | undefined) {
	if (load == null || !Number.isFinite(load) || load < LOADING_ATTENTION) return null;
	if (load < LOADING_AT_LIMIT) return 'near';
	return load > 1 + loadTolerance ? 'over' : 'at';
}

export function loadingChange(delta: number) {
	if (delta !== 0 && Math.abs(delta) < loadTolerance) return '≈0 pp';
	return readout(delta * 100, false, true) + ' pp';
}

export function resultStatus(row: ComparisonRow) {
	if (row.status === 'infeasible') return 'Infeasible';
	if (row.status === 'failed') return 'Failed';
	if (row.eligible) return 'Qualifies';
	switch (row.ineligible_reason) {
		case 'unserved_demand':
			return 'Demand unserved';
		case 'missing_rank_metric':
			return 'Metric unavailable';
		case 'missing_bus_prices':
			return 'Prices missing';
		case 'price_dispersion_limit':
			return 'LMP dispersion limit exceeded';
		default:
			return 'Outside limits';
	}
}

export function trialChange(kind: Kind, delta: number, formulation: string) {
	return (
		format(delta, true) + ' ' + unit(kind, formulation) + (kind === 'bus' ? ' demand' : ' rating')
	);
}

export function changeText(service: Service, job: string, row: string, formulation: string) {
	return service
		.description(job, row)
		.changes.map(({ kind, id, delta }) => {
			const change = trialChange(kind, delta, formulation);
			return row === id ? change : change + ' at ' + id;
		})
		.join(', ');
}

export const metricKeys = {
	generation_cost: 'generation_cost_per_hour',
	max_loading: 'max_loading',
	min_voltage: 'min_voltage'
} as const;

export function readout(n: number, voltage = false, delta = false) {
	if (voltage || Math.abs(n) < 0.005) return format(n, delta);
	return (delta ? signed : plain)(n, rounded);
}
export function rankingValue(row: ComparisonRow, page: ComparisonPage, rank: RankBy) {
	const key = metricKeys[rank];
	const n = row.metrics?.[key];
	if (n == null) return '—';
	return key === 'max_loading'
		? readout(n * 100) + '%'
		: readout(n, key === 'min_voltage') + ' ' + page.units[key];
}
