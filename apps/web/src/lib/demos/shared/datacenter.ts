import { waterMw, type SitedPlant } from './plants.js';
import type { WaterSite } from './water.js';

/** The water network a region's public supply runs through: the site that serves each
 * bus. */
export interface WaterSupply {
	siteOf(bus: number): WaterSite | null;
}

export type Cooling = 'evaporative' | 'dry' | 'desalination' | 'recycled';

/** A cooling choice as a region names it. */
export interface CoolingChoice {
	id: Cooling;
	label: string;
}

/** The UAE's choices in the order they are shown, from no water to the most public water. */
export const COOLING: readonly CoolingChoice[] = [
	{ id: 'dry', label: 'Air cooled' },
	{ id: 'evaporative', label: 'Public water' },
	{ id: 'desalination', label: 'Own desalination' },
	{ id: 'recycled', label: 'Recycled water' }
];

/** The page's opening state: one data center at a 400 kV substation on Abu Dhabi island,
 * cooled with public water. */
export const DEFAULT_CENTER = { bus: 96, itMw: 100, cooling: 'evaporative' } as const;

/** No source gives the two power ratios for the UAE: they are assumptions, and the
 * panel lists them as such. 1.8 L/kWh is the 2016 US average (LBNL), not a UAE figure. */
export const DEFAULT_ASSUMPTIONS: Readonly<Assumptions> = {
	pueEvaporative: 1.25,
	pueDry: 1.4,
	litresPerKwh: 1.8,
	kwhPerM3: 3.5,
	kwhPerM3Recycled: 1.5
};

export interface Assumptions {
	/** Facility power over IT power with evaporative cooling. */
	pueEvaporative: number;
	/** Facility power over IT power with dry cooling. */
	pueDry: number;
	/** Cooling water evaporated per kWh the site uses, litres. */
	litresPerKwh: number;
	/** Electricity for the site's own reverse osmosis unit to make a cubic meter, kWh; only
	 * where a region offers that choice. */
	kwhPerM3?: number;
	/** Electricity to treat a cubic meter at the public water plants, kWh; when set, it is
	 * used for every plant in place of the plant's own figure. */
	kwhPerM3Treatment?: number;
	/** Electricity to treat a cubic meter of wastewater for reuse and deliver it, kWh. */
	kwhPerM3Recycled: number;
}

/** One data center placed on the grid. */
export interface DataCenter {
	/** Its number in the list, from 1. */
	id: number;
	bus: number;
	/** Computing load, MW. */
	itMw: number;
	cooling: Cooling;
}

/** What one cooling choice asks of the two systems. */
export interface Footprint {
	cooling: Cooling;
	/** Cooling water taken from the public supply, m³/day. */
	publicWaterM3Day: number;
	/** Cooling water the site makes for itself, m³/day. */
	ownWaterM3Day: number;
	/** Treated wastewater used for cooling, m³/day. */
	recycledWaterM3Day: number;
	/** All the cooling water, m³/day. */
	waterM3Day: number;
	/** Electricity drawn at the site, MW: computing and cooling, and the site's own
	 * desalination or recycled water when it uses them. */
	siteMw: number;
	/** Electricity for computing and cooling alone, MW. */
	facilityMw: number;
	/** Electricity drawn at the public water plants to make the cooling water and at the
	 * pumps to deliver it, MW. */
	plantMw: number;
	/** The pumping part of `plantMw`, MW. */
	pumpMw: number;
	/** The water network site that delivers public cooling water, if any. */
	waterSite: WaterSite | null;
	/** Added demand by bus, MW. */
	deltas: Record<number, number>;
}

const add = (deltas: Record<number, number>, bus: number, mw: number) => {
	if (mw > 0) deltas[bus] = (deltas[bus] ?? 0) + mw;
};

/** The footprint of `itMw` of computing at `site`. Public cooling water comes from the
 * listed plants in proportion to their capacity, each at its own electricity per m³, and
 * where the region has a water network, is delivered at its nearest site with that site's
 * extra pumping, split among the pumps' buses. The
 * treatment plants recycled water comes from are not in the grid model, so the electricity
 * to treat and deliver it is drawn at the site's substation. */
export function footprint(
	cooling: Cooling,
	site: number,
	itMw: number,
	a: Assumptions,
	plants: readonly SitedPlant[],
	water: WaterSupply | null = null
): Footprint {
	const facilityMw = itMw * (cooling === 'dry' ? a.pueDry : a.pueEvaporative);
	// MW for a day is 24,000 kWh; litres per kWh over 1,000 is m³ per kWh.
	const waterM3Day = cooling === 'dry' ? 0 : facilityMw * a.litresPerKwh * 24;
	const own = cooling === 'desalination';
	const recycled = cooling === 'recycled';
	const ownMw = own
		? waterMw(waterM3Day, a.kwhPerM3 ?? 0)
		: recycled
			? waterMw(waterM3Day, a.kwhPerM3Recycled)
			: 0;
	const deltas: Record<number, number> = {};
	add(deltas, site, facilityMw + ownMw);
	let plantMw = 0;
	const waterSite = cooling === 'evaporative' ? (water?.siteOf(site) ?? null) : null;
	// A delivery point whose energy already counts making the water leaves the plants out.
	if (cooling === 'evaporative' && !waterSite?.includesProduction) {
		// Only plants on the grid draw power for it.
		const connected = plants.filter((p) => p.bus !== null && p.capacity_m3_day);
		const capacity = connected.reduce((sum, p) => sum + (p.capacity_m3_day ?? 0), 0);
		const kwh = (p: SitedPlant) => a.kwhPerM3Treatment ?? p.kwh_per_m3;
		if (waterSite?.local && connected.length) {
			// Outside the modelled network the local utility treats it, at the plants' average.
			const mean = connected.reduce((sum, p) => sum + kwh(p) * p.capacity_m3_day!, 0) / capacity;
			const mw = waterMw(waterM3Day, mean);
			add(deltas, site, mw);
			plantMw += mw;
		} else
			for (const p of connected) {
				const mw = waterMw((waterM3Day * p.capacity_m3_day!) / capacity, kwh(p));
				add(deltas, p.bus!, mw);
				plantMw += mw;
			}
	}
	let pumpMw = 0;
	if (waterSite) {
		const total = waterMw(waterM3Day, waterSite.marginalKwhPerM3);
		for (const [bus, share] of Object.entries(waterSite.busShare))
			add(deltas, waterSite.local ? site : +bus, total * share);
		pumpMw = waterMw(waterM3Day, waterSite.pumpingKwhPerM3);
		plantMw += total;
	}
	return {
		cooling,
		publicWaterM3Day: cooling === 'evaporative' ? waterM3Day : 0,
		ownWaterM3Day: own ? waterM3Day : 0,
		recycledWaterM3Day: recycled ? waterM3Day : 0,
		waterM3Day,
		siteMw: facilityMw + ownMw,
		facilityMw,
		plantMw,
		pumpMw,
		waterSite,
		deltas
	};
}

/** The water price, $/m³, above which `saving` (which uses less public water and costs
 * more to run) is the cheaper choice. Null when it saves no water or costs no more. */
export function breakEven(
	base: { costPerDay: number; publicWaterM3Day: number },
	saving: { costPerDay: number; publicWaterM3Day: number }
): number | null {
	const water = base.publicWaterM3Day - saving.publicWaterM3Day;
	const cost = saving.costPerDay - base.costPerDay;
	return water > 0 && cost > 0 ? cost / water : null;
}

/** The demand changes of several footprints added bus by bus, MW. */
export function sumDeltas(parts: Iterable<Record<number, number>>): Record<number, number> {
	const total: Record<number, number> = {};
	for (const part of parts)
		for (const [bus, mw] of Object.entries(part)) total[+bus] = (total[+bus] ?? 0) + mw;
	return total;
}

/** The demand every data center in `centers` adds with its chosen cooling, MW by bus. */
export function centersDeltas(
	centers: readonly DataCenter[],
	a: Assumptions,
	plants: readonly SitedPlant[],
	water: WaterSupply | null = null
): Record<number, number> {
	return sumDeltas(
		centers.map((c) => footprint(c.cooling, c.bus, c.itMw, a, plants, water).deltas)
	);
}

/** Average price at each bus over the hours that solved, $/MWh. */
export function dayPrices(
	hours: readonly (ReadonlyMap<number, number> | null)[]
): Map<number, number> {
	const sum = new Map<number, number>();
	const solved = hours.filter((h) => h !== null);
	for (const prices of solved)
		for (const [bus, price] of prices) sum.set(bus, (sum.get(bus) ?? 0) + price / solved.length);
	return sum;
}

/** What one more MW of computing costs, $/MWh: in each hour, the price at every bus times
 * the demand one MW adds there (`perMw`, MW by bus), averaged over the day. Null when an
 * hour has no prices. */
export function costPerMw(
	perMw: Record<number, number>,
	hours: readonly (ReadonlyMap<number, number> | null)[]
): number | null {
	if (hours.length === 0) return null;
	let total = 0;
	for (const prices of hours) {
		if (!prices) return null;
		for (const [bus, mw] of Object.entries(perMw)) {
			const price = prices.get(+bus);
			if (price === undefined) return null;
			total += price * mw;
		}
	}
	return total / hours.length;
}
