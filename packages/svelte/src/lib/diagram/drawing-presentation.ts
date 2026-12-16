import type { Network, Solution, SolutionFlow } from '@tellegen/engine';
import { plain, rgbaCss } from '../format.js';
import {
	assessLoading,
	assessVoltage,
	isRated,
	operatingLoadingColor,
	operatingVoltageColor,
	operatingVoltages
} from './transmission-results.js';
import type { DrawingDocument, DrawingObject, DrawingConnection } from './drawing.js';

export const busFields = ['voltage', 'angle', 'price'] as const;
export type DrawingBusField = (typeof busFields)[number];

export const branchFields = ['active', 'reactive', 'loading'] as const;
export type DrawingBranchField = (typeof branchFields)[number];

export const units = {
	voltage: ['pu', 'kV'],
	angle: ['rad', '°'],
	price: ['$/MWh', '¢/kWh'],
	active: ['MW', 'kW'],
	reactive: ['MVAr', 'kVAr'],
	loading: ['%', 'pu']
} as const;

export type DrawingPresentation = {
	busFields?: DrawingBusField[];
	showReactive?: boolean;
	showLoading?: boolean;
	colourBy?: 'manual' | 'service' | 'limits';
	lineColour?: string;
	group?: string;
	connections?: 'all' | 'connected' | 'overloaded';
} & { [K in keyof typeof units]?: (typeof units)[K][number] };

export function validFields(value: unknown, allowed: readonly string[]) {
	return (
		Array.isArray(value) &&
		value.length <= allowed.length &&
		value.every((x) => allowed.includes(x)) &&
		new Set(value).size === value.length
	);
}

export function validPresentation(value: unknown): value is DrawingPresentation {
	if (!value || typeof value !== 'object' || Array.isArray(value)) return false;
	return Object.entries(value).every(([key, v]) => {
		switch (key) {
			case 'busFields':
				return validFields(v, busFields);
			case 'showReactive':
			case 'showLoading':
				return typeof v === 'boolean';
			case 'lineColour':
				return typeof v === 'string' && /^#[0-9a-f]{6}$/i.test(v);
			case 'group':
				return typeof v === 'string' && v.length <= 10000;
			case 'colourBy':
				return ['manual', 'service', 'limits'].includes(v);
			case 'connections':
				return ['all', 'connected', 'overloaded'].includes(v);
			default:
				return (
					Object.hasOwn(units, key) &&
					(units[key as keyof typeof units] as readonly string[]).includes(v)
				);
		}
	});
}

const decimalFormats = Array.from(
	{ length: 9 },
	(_, n) =>
		new Intl.NumberFormat('en-US', {
			minimumFractionDigits: n,
			maximumFractionDigits: n,
			useGrouping: false
		})
);
const quantity = (value: number | undefined, precision: number, unit: string, field: string) =>
	value !== undefined && Number.isFinite(value)
		? `${plain(value, decimalFormats[precision])} ${unit}`
		: `${field} unavailable`;

/** Values are derived once for a solve. Only presentation choices go in the drawing. */
export function drawingResults(solution?: Solution | null, network?: Pick<Network, 'buses'>) {
	const voltage = operatingVoltages(
		solution ?? null,
		solution?.formulation ?? (!solution?.vm?.length && solution?.w.length ? 'socwr' : '')
	);
	const angle = new Map(solution?.va.map((v) => [v.bus, v.value]));
	const price = new Map(solution?.prices.map((v) => [v.bus, v.value]));
	const buses = new Map(network?.buses.map((b) => [b.id, b]));
	const flows = new Map(solution?.flows.map((f) => [f.branch, f]));
	const available = {
		voltage: Array.from(voltage.values()).some(Number.isFinite),
		angle: Array.from(angle.values()).some(Number.isFinite),
		price: Array.from(price.values()).some(Number.isFinite),
		active: !!solution?.flows.some((f) => Number.isFinite(f.mw)),
		reactive: !!solution?.flows.some((f) => Number.isFinite(f.qf)),
		loading: !!solution?.flows.some((f) => isRated(assessLoading(f, true)))
	};
	return { voltage, angle, price, buses, flows, available };
}

export type DrawingResults = ReturnType<typeof drawingResults>;

/** A saved v1 single-field choice still takes precedence over new defaults. */
export function objectFields(o: DrawingObject): DrawingBusField[] | undefined {
	return o.resultFields ?? (o.field === 'price' || o.field === 'voltage' ? [o.field] : undefined);
}

export function resultLines(o: DrawingObject, p: DrawingPresentation, values: DrawingResults) {
	const id = o.bus;
	if (id === undefined) return [o.label];
	const fields = objectFields(o) ?? p.busFields;
	if (!fields?.length) return [o.label];
	const results = fields.map((field) => {
		const unit = p[field] ?? units[field][0];
		let value = values[field].get(id);
		if (value !== undefined) {
			if (field === 'voltage') {
				const base = values.buses.get(id)?.base_kv;
				if (value < 0) value = undefined;
				else if (unit === 'kV') value = base && base > 0 ? value * base : undefined;
			} else if (unit === '°') value *= 180 / Math.PI;
			else if (unit === '¢/kWh') value /= 10;
		}
		return quantity(value, o.precision ?? (field === 'price' ? 2 : 3), unit, field);
	});
	return results.length === 1 ? [o.label + ': ' + results[0]] : [o.label, ...results];
}

export function connectionFields(d: DrawingDocument, c: DrawingConnection) {
	return (
		c.resultFields ??
		branchFields.filter((field) =>
			field === 'active'
				? d.showFlows
				: field === 'reactive'
					? d.presentation?.showReactive
					: d.presentation?.showLoading
		)
	);
}

export function connectionLabel(
	d: DrawingDocument,
	c: DrawingConnection,
	flow: SolutionFlow | undefined
) {
	if (c.branch === undefined || !c.connected) return '';
	const p = d.presentation ?? {};
	const fields = connectionFields(d, c);
	const precision = d.resultPrecision ?? 2;
	const labels: string[] = [];
	if (fields.includes('active'))
		labels.push(
			quantity(
				flow && flow.mw * (p?.active === 'kW' ? 1000 : 1),
				precision,
				p?.active ?? 'MW',
				'active power'
			)
		);
	if (fields.includes('reactive'))
		labels.push(
			quantity(
				flow?.qf === undefined ? undefined : flow.qf * (p.reactive === 'kVAr' ? 1000 : 1),
				precision,
				p.reactive ?? 'MVAr',
				'reactive power'
			)
		);
	if (fields.includes('loading')) {
		const value = isRated(assessLoading(flow, c.connected))
			? flow!.loading * (p.loading === 'pu' ? 1 : 100)
			: undefined;
		labels.push(quantity(value, precision, p.loading ?? '%', 'loading'));
	}
	return labels.join(' · ');
}

export function showObject(o: DrawingObject, d: DrawingDocument) {
	return (
		!o.hidden &&
		(!o.sourceId ||
			((!d.station || d.station === o.station) &&
				(!d.presentation?.group || o.group === d.presentation.group)))
	);
}

export function showConnection(c: DrawingConnection, p: DrawingPresentation, flow?: SolutionFlow) {
	if (p.connections === 'connected') return c.connected;
	if (p.connections === 'overloaded') return assessLoading(flow, c.connected) === 'violation';
	return true;
}

export function objectStroke(o: DrawingObject, p: DrawingPresentation, values: DrawingResults) {
	if (p.colourBy === 'service' && o.open) return '#c0392b';
	if (p.colourBy === 'limits' && o.bus !== undefined) {
		const bus = values.buses.get(o.bus),
			voltage = values.voltage.get(o.bus);
		if (bus) {
			const state = assessVoltage(voltage, bus).state;
			if (state === 'low' || state === 'high') return rgbaCss(operatingVoltageColor(voltage, bus));
		}
	}
	return o.colour ?? '#273746';
}

export function connectionStroke(c: DrawingConnection, d: DrawingDocument, flow?: SolutionFlow) {
	const p = d.presentation;
	if (p?.colourBy === 'service' && !c.connected) return '#c0392b';
	if (p?.colourBy === 'limits') {
		const state = assessLoading(flow, c.connected);
		if (state === 'warning' || state === 'at-limit' || state === 'violation')
			return rgbaCss(operatingLoadingColor(state));
	}
	// Preserve the active-power overlay of drawings saved before colour modes.
	if (!p?.colourBy && d.showFlows && flow && flow.loading > 1) return '#c0392b';
	return p?.lineColour ?? '#273746';
}
