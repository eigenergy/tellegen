import type { BranchRatingDeltas, DemandDeltas } from './api.js';
import { angleGradient, demandGradient, priceGradient } from './colors.js';
import { CaseState, type DisplayMode, type SolvableCase } from './state.svelte.js';

/** One bus-color variable the panel and map can show, without its per-bus values.
 * The values for the active mode are fetched separately via `displaySeriesFor`, so
 * inactive modes never build an array nobody reads. */
export type DisplayOption = {
	mode: DisplayMode;
	label: string;
	unit: string;
	copy: string;
	gradient: string;
};

// Both a live case and a read-only study supply this minimal view. The
// latter already stores the edited demand in the snapshot's bus records.
export type DisplayCase = Pick<
	SolvableCase,
	'id' | 'network' | 'solution' | 'formulation' | 'deltas' | 'solving' | 'failedCalculation'
>;

/** The calculation control follows the latest choice, including the
 * optional solver download and settings validation. Until solving starts
 * the user can still supersede a request by choosing another calculation. */
export function calculationChoice(c: SolvableCase) {
	const request = c.settings.request;
	return {
		id: (c.solving ? c.settings.explicitRun?.calculation : request?.calculation) ?? c.formulation,
		busy: c.solving || !!request,
		starting: !!request && !c.solving
	};
}

/** Variables present in the current result. Power flow has no LMP values. */
export function displayMetaFor(c: DisplayCase | null): DisplayOption[] {
	if (!c?.solution) return [];
	const options: DisplayOption[] = [];
	if (c.formulation !== 'acpf' && c.solution.prices.some((p) => Number.isFinite(p.value))) {
		options.push({
			mode: 'price',
			label: 'Price',
			unit: '$/MWh',
			copy: 'Price',
			// The legend follows the map's theme: styles.css sets the dark ramp.
			gradient: `var(--tellegen-price-ramp, ${priceGradient})`
		});
	}
	if (c.solution.vm?.length || c.solution.w.length > 0) {
		options.push({
			mode: 'voltage',
			label: 'Voltage',
			unit: 'pu',
			copy: 'Voltage',
			// The map paints |V| on the price ramp, dark ramp included.
			gradient: `var(--tellegen-price-ramp, ${priceGradient})`
		});
	}
	if (c.solution.va.length > 0) {
		options.push({
			mode: 'angle',
			label: 'Angle',
			unit: 'rad',
			copy: 'Voltage angle',
			gradient: angleGradient
		});
	}
	// Last, so a mode the result cannot show still falls back to a result variable.
	if (c.network?.buses.length) {
		options.push({
			mode: 'demand',
			label: 'Demand',
			unit: 'MW',
			copy: 'Demand',
			gradient: demandGradient
		});
	}
	return options;
}

/** Bus LMPs, voltage angles in radians, voltage magnitudes in per unit, or
 * demand in MW with the case's committed changes. SOCWR supplies squared
 * voltages, which are converted to magnitudes here. The price series includes
 * only buses with finite prices, keyed by their electrical IDs. */
export function displaySeriesFor(
	c: DisplayCase | null,
	mode: DisplayMode
): { bus: number; value: number }[] {
	const sol = c?.solution;
	if (!c || !sol) return [];
	if (mode === 'demand') {
		const deltas = c.deltas ?? {};
		return (c.network?.buses ?? []).map((b) => ({
			bus: b.id,
			value: b.demand_mw + (deltas[b.id] ?? 0)
		}));
	}
	if (mode === 'angle') return sol.va;
	if (mode === 'voltage') {
		if (sol.vm?.length) return sol.vm;
		return sol.w.map((s) => ({
			bus: s.bus,
			value: Math.sqrt(Math.max(0, s.value))
		}));
	}
	// Resolve partial results by electrical ID. Omit unknown and non-finite
	// entries so an unpriced bus stays neutral in the map and diagram.
	const buses = c.network?.buses;
	if (!sol.prices.length) return [];
	if (
		!buses?.length ||
		(buses.length === sol.prices.length && sol.prices.every((p, i) => p.bus === buses[i].id))
	) {
		return sol.prices
			.filter((p) => Number.isFinite(p.value))
			.map(({ bus, value }) => ({ bus, value }));
	}
	const byId = new Map<number, number>();
	for (const { bus, value } of sol.prices) if (Number.isFinite(value)) byId.set(bus, value);
	const matched: { bus: number; value: number }[] = [];
	for (const { id: bus } of buses) {
		const value = byId.get(bus);
		if (value !== undefined) matched.push({ bus, value });
	}
	return matched;
}

/** The committed demand deltas for a case (MW from base, keyed by bus). A backend
 * case always carries a deltas map; a local case defaults to an empty one. */
export function caseDeltas(c: SolvableCase): DemandDeltas {
	return c instanceof CaseState ? c.deltas : (c.deltas ?? {});
}

/** The committed branch rating deltas for a case (MW from base, keyed by branch).
 * The rating counterpart of `caseDeltas`. */
export function caseRatings(c: SolvableCase): BranchRatingDeltas {
	return c instanceof CaseState ? c.ratings : (c.ratings ?? {});
}

export function priceChangeUnit(units: string | undefined, denominator: 'MW' | 'MVA') {
	return dollarUnits(units ?? '($/MWh)/MW').replace(
		/\(\$\/MWh\)\/(MW|MVA)\b/,
		() => '$/MWh per ' + denominator
	);
}

/** Engine cost units in dollars. MATPOWER generator costs are in $/h, so an objective is in $/h
 * and a price (objective per MW) is in $/MWh. */
export function dollarUnits(units: string): string {
	return units
		.replace(/objective[_ ]units?\/MW\b/g, '$/MWh')
		.replace(/objective[_ ]units?/g, '$/h');
}
