/** A water network's map layer and its day, solved ahead of time with EPANET 2.2. */

/** Said once in each view that shows the network's results. Both networks' check.md record
 * EPANET, tellegen-water and WaterModels.jl agreeing within tolerance. */
export const WATER_CHECK =
	'Water network results from EPANET 2.2, computed ahead of time and checked against WaterModels.jl';

/** A place the network delivers to, where a data center's cooling water is drawn. */
export interface WaterSite {
	id: string;
	name: string;
	lon: number;
	lat: number;
	/** Pumping electricity for one more m³ delivered here, kWh/m³. */
	marginalKwhPerM3: number;
	/** How that pumping splits among grid buses, shares summing to 1. */
	busShare: Record<number, number>;
}

export interface WaterFeature {
	type: 'Feature';
	geometry:
		| { type: 'Point'; coordinates: [number, number] }
		| { type: 'LineString'; coordinates: [number, number][] };
	properties: { id: string; kind: string; name?: string };
}

export interface WaterNetwork {
	features: WaterFeature[];
	sites: WaterSite[];
	/** What the pumps and plants draw each hour, MW by bus. */
	loadMwByBus: Record<number, number>[];
	/** Water delivered each hour, m³. */
	deliveredM3: number[];
	/** Pumping electricity each hour, MWh. */
	pumpingMwh: number[];
	/** Lowest pressure in the network each hour, m. */
	minPressureM: number[];
}

/** Map feature kinds, as drawn. */
export type WaterKind = 'pipe' | 'pump' | 'tank' | 'plant' | 'site';

/** The drawn kind of a feature, from the kinds the network files use. */
export function waterKind(f: WaterFeature): WaterKind | null {
	if (f.geometry.type === 'LineString') return 'pipe';
	switch (f.properties.kind) {
		case 'pump':
			return 'pump';
		case 'tank':
		case 'reserve':
			return 'tank';
		case 'source':
		case 'plant':
		case 'reservoir':
			return 'plant';
		case 'delivery':
		case 'site':
			return 'site';
		default:
			return null;
	}
}

type Series = Record<string, number[]>;
interface DayFile {
	format?: string;
	plants?: { id: string; bus: number | null }[];
	baseline: {
		demand_m3_s: number[];
		pressure_min_m: number[];
		pumping_mw: number[];
		bus_mw: Series;
		plant_mw: Series;
	};
	delivered_kwh_per_m3?: Record<string, { pumping: number }>;
	sites: {
		junction: string;
		name: string;
		bus: number;
		lon: number;
		lat: number;
		added_m3_day: number[];
		runs: { bus_mw: Series; plant_mw: Series }[];
		marginal_kwh_per_m3: { pumping: number[] };
	}[];
}

const mean = (v: readonly number[]) => (v.length ? v.reduce((a, b) => a + b, 0) / v.length : 0);

/** The pumps' MW by bus over the day, MW-hours: each bus's draw less the plants on it. */
function pumpingByBus(run: { bus_mw: Series; plant_mw: Series }, plantBus: Map<string, number>) {
	const out = new Map<number, number>();
	for (const [bus, mw] of Object.entries(run.bus_mw))
		out.set(
			+bus,
			mw.reduce((a, b) => a + b, 0)
		);
	for (const [id, mw] of Object.entries(run.plant_mw)) {
		const bus = plantBus.get(id);
		if (bus != null) out.set(bus, (out.get(bus) ?? 0) - mw.reduce((a, b) => a + b, 0));
	}
	return out;
}

/** The network a region's `water/` folder holds (`{name}.geo.json` and `day.json`, written by
 * scripts/datasets/{name}.mjs and water-day.py), or null when the region has none. */
export async function loadWater(root: string, name: string): Promise<WaterNetwork | null> {
	const get = async (file: string) => {
		const response = await fetch(`${root}water/${file}`);
		return response.ok ? response.json() : null;
	};
	const [geo, day] = (await Promise.all([get(`${name}.geo.json`), get('day.json')]).catch(() => [
		null,
		null
	])) as [{ features?: WaterFeature[] } | null, DayFile | null];
	if (!geo || !day?.baseline) return null;
	const base = day.baseline;
	const plantBus = new Map(
		(day.plants ?? []).filter((p) => p.bus != null).map((p) => [p.id, p.bus as number])
	);
	const before = pumpingByBus(base, plantBus);
	const sites: WaterSite[] = day.sites.map((s) => {
		// The pumping for water drawn every day, which the pumps must lift in the end; on one day
		// most of an added draw comes out of storage, so the one-day figure is far smaller.
		const sustained = day.delivered_kwh_per_m3?.[s.junction]?.pumping;
		const marginal = sustained ?? mean(s.marginal_kwh_per_m3.pumping);
		// Where that pumping is drawn: the buses whose pumps work harder for the largest draw.
		const largest = s.runs[s.runs.length - 1];
		const after = largest ? pumpingByBus(largest, plantBus) : new Map<number, number>();
		const more = [...after].map(([bus, mwh]) => [bus, mwh - (before.get(bus) ?? 0)] as const);
		const positive = more.filter(([, d]) => d > 1e-6);
		const sum = positive.reduce((a, [, d]) => a + d, 0);
		const busShare: Record<number, number> =
			sum > 0 ? Object.fromEntries(positive.map(([b, d]) => [b, d / sum])) : { [s.bus]: 1 };
		return {
			id: s.junction,
			name: s.name,
			lon: s.lon,
			lat: s.lat,
			marginalKwhPerM3: marginal,
			busShare
		};
	});
	return {
		features: geo.features ?? [],
		sites,
		loadMwByBus: Array.from({ length: 24 }, (_, h) =>
			Object.fromEntries(Object.entries(base.bus_mw).map(([bus, mw]) => [+bus, mw[h] ?? 0]))
		),
		deliveredM3: base.demand_m3_s.map((q) => q * 3600),
		pumpingMwh: base.pumping_mw,
		minPressureM: base.pressure_min_m
	};
}

/** The nearest site to a point, by distance on the ground. */
export function nearestSite(
	sites: readonly WaterSite[],
	lon: number,
	lat: number
): WaterSite | null {
	let best: { site: WaterSite; d: number } | null = null;
	for (const site of sites) {
		const d = Math.hypot((site.lon - lon) * Math.cos((lat * Math.PI) / 180), site.lat - lat);
		if (!best || d < best.d) best = { site, d };
	}
	return best?.site ?? null;
}
