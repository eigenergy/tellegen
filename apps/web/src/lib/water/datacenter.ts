import type { SitedPlant } from './plants.js';

export type Cooling = 'evaporative' | 'dry' | 'desalination';

export const COOLING: readonly { id: Cooling; label: string }[] = [
	{ id: 'evaporative', label: 'Evaporative, public water' },
	{ id: 'dry', label: 'Air' },
	{ id: 'desalination', label: 'Evaporative, own water' }
];

export interface Assumptions {
	/** Facility power over IT power with evaporative cooling. */
	pueEvaporative: number;
	/** Facility power over IT power with dry cooling. */
	pueDry: number;
	/** Cooling water evaporated per kWh of IT energy, litres. */
	litresPerKwh: number;
	/** Electricity to desalinate a cubic meter, kWh. */
	kwhPerM3: number;
}

/** What one cooling choice asks of the two systems. */
export interface Footprint {
	cooling: Cooling;
	/** Cooling water taken from the public supply, m³/day. */
	publicWaterM3Day: number;
	/** Cooling water the site makes for itself, m³/day. */
	ownWaterM3Day: number;
	/** Electricity drawn at the site, MW. */
	siteMw: number;
	/** Electricity drawn at the public water plants to make the cooling water, MW. */
	plantMw: number;
	/** Added demand by bus, MW. */
	deltas: Record<number, number>;
}

const add = (deltas: Record<number, number>, bus: number, mw: number) => {
	if (mw > 0) deltas[bus] = (deltas[bus] ?? 0) + mw;
};

/** The footprint of `itMw` of computing at `site`. Public cooling water comes from the
 * listed plants in proportion to their capacity. */
export function footprint(
	cooling: Cooling,
	site: number,
	itMw: number,
	a: Assumptions,
	plants: readonly SitedPlant[]
): Footprint {
	// MW of IT is 1,000 kWh each hour; litres per kWh over 1,000 is m³ per kWh.
	const waterM3Day = cooling === 'dry' ? 0 : itMw * a.litresPerKwh * 24;
	const waterMw = (waterM3Day * a.kwhPerM3) / 24 / 1000;
	const own = cooling === 'desalination';
	const facilityMw = itMw * (cooling === 'dry' ? a.pueDry : a.pueEvaporative);
	const deltas: Record<number, number> = {};
	add(deltas, site, facilityMw + (own ? waterMw : 0));
	if (cooling === 'evaporative') {
		const capacity = plants.reduce((sum, p) => sum + (p.capacity_m3_day ?? 0), 0);
		for (const p of plants)
			if (capacity > 0) add(deltas, p.bus, (waterMw * (p.capacity_m3_day ?? 0)) / capacity);
	}
	return {
		cooling,
		publicWaterM3Day: cooling === 'evaporative' ? waterM3Day : 0,
		ownWaterM3Day: own ? waterM3Day : 0,
		siteMw: facilityMw + (own ? waterMw : 0),
		plantMw: cooling === 'evaporative' ? waterMw : 0,
		deltas
	};
}

/** The water price, $/m³, above which `saving` (which uses less public water and costs
 * more to run) is the cheaper choice. Null when it saves no water or costs no more. */
export function breakEven(
	base: { costPerHour: number; publicWaterM3Day: number },
	saving: { costPerHour: number; publicWaterM3Day: number }
): number | null {
	const water = base.publicWaterM3Day - saving.publicWaterM3Day;
	const cost = (saving.costPerHour - base.costPerHour) * 24;
	return water > 0 && cost > 0 ? cost / water : null;
}
