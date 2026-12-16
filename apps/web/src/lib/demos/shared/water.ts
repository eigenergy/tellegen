import { fetchExample } from '../../offline.js';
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
	/** Electricity for one more m³ delivered here, kWh/m³: the pumping, and where
	 * `includesProduction`, making the water at the plants too. */
	marginalKwhPerM3: number;
	/** The pumping part of `marginalKwhPerM3`, kWh/m³. */
	pumpingKwhPerM3: number;
	/** How that electricity splits among grid buses, shares summing to 1. */
	busShare: Record<number, number>;
	/** Whether `marginalKwhPerM3` already counts making the water (the UAE's desalination),
	 * so the region's plants are not counted again. */
	includesProduction?: boolean;
	/** Outside the modelled network: treatment and pumping at the data center's own
	 * substation, at the network's average. */
	local?: true;
}

/** A water plant in the network, as the power file places it. */
export interface WaterPlant {
	id: string;
	name: string;
	lon: number;
	lat: number;
	bus: number;
	capacityM3Day: number | null;
	/** The lake or source it draws from, where the file says. */
	source: string | null;
}

export interface WaterFeature {
	type: 'Feature';
	geometry:
		| { type: 'Point'; coordinates: [number, number] }
		| { type: 'LineString'; coordinates: [number, number][] };
	properties: {
		id: string;
		kind: string;
		name?: string;
		capacity_mgd?: number;
		capacity_m3_day?: number;
		lake?: string;
	};
}

export interface WaterNetwork {
	features: WaterFeature[];
	/** Every delivery point a data center can draw from. */
	sites: WaterSite[];
	/** The delivery point that serves each grid bus near the network. */
	siteByBus: Map<number, WaterSite>;
	plants: WaterPlant[];
	/** What the pumps and plants draw each hour, MW by bus. This is already inside each
	 * region's demand, so it is shown, not added. */
	loadMwByBus: Record<number, number>[];
	/** Water delivered each hour, m³. */
	deliveredM3: number[];
	/** Pumping electricity each hour, MWh. */
	pumpingMwh: number[];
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
	plants?: { id: string; name: string; reservoir: string; bus: number | null }[];
	baseline: {
		demand_m3_s: number[];
		pumping_mw: number[];
		bus_mw: Series;
		plant_mw: Series;
	};
	delivered_kwh_per_m3?: Record<
		string,
		{ pumping: number; production: number | null; total: number }
	>;
	/** Each delivery point's electricity per m³, split among the buses of the pumps and
	 * plants its water passes through, kWh/m³ by bus. */
	delivered_by_bus?: Record<string, Record<string, number>>;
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

interface PowerFile {
	data_center_junctions: {
		junction: string;
		name: string;
		lon: number;
		lat: number;
		bus: number;
	}[];
	by_bus: Record<string, { junction: string; km: number }>;
}

const MGD = 3785.41;

/** The network a region's `water/` folder holds (`{name}.geo.json`, `{name}-power.json` and
 * `day.json`, written by scripts/datasets/{name}.mjs and water-day.py), or null when the
 * region has none. */
export async function loadWater(root: string, name: string): Promise<WaterNetwork | null> {
	const get = async (file: string) => {
		const response = await fetchExample(`${root}water/${file}`);
		return response.ok ? response.json() : null;
	};
	const [geo, power, day] = (await Promise.all([
		get(`${name}.geo.json`),
		get(`${name}-power.json`),
		get('day.json')
	]).catch(() => [null, null, null])) as [
		{ features?: WaterFeature[] } | null,
		PowerFile | null,
		DayFile | null
	];
	if (!geo || !power || !day?.baseline) return null;
	const base = day.baseline;
	const plantBus = new Map(
		(day.plants ?? []).filter((p) => p.bus != null).map((p) => [p.id, p.bus as number])
	);
	const before = pumpingByBus(base, plantBus);
	const runs = new Map(day.sites.map((s) => [s.junction, s]));
	const sites: WaterSite[] = power.data_center_junctions.map((j) => {
		// The pumping for water drawn every day, which the pumps must lift in the end; on one day
		// most of an added draw comes out of storage, so the one-day figure is far smaller.
		const run = runs.get(j.junction);
		const sustained = day.delivered_kwh_per_m3?.[j.junction]?.pumping;
		const marginal = sustained ?? (run ? mean(run.marginal_kwh_per_m3.pumping) : 0);
		// Where that pumping is drawn: the buses whose pumps work harder for the largest draw,
		// where the day was solved with one; otherwise the delivery point's own substation.
		const largest = run?.runs[run.runs.length - 1];
		const after = largest ? pumpingByBus(largest, plantBus) : new Map<number, number>();
		const more = [...after].map(([bus, mwh]) => [bus, mwh - (before.get(bus) ?? 0)] as const);
		const positive = more.filter(([, d]) => d > 1e-6);
		const sum = positive.reduce((a, [, d]) => a + d, 0);
		const busShare: Record<number, number> =
			sum > 0 ? Object.fromEntries(positive.map(([b, d]) => [b, d / sum])) : { [j.bus]: 1 };
		// Where the network day splits the energy in each m³ among buses, that wins: it covers
		// pumping and making the water, on the day's mean flows.
		const split = day.delivered_by_bus?.[j.junction];
		const delivered = day.delivered_kwh_per_m3?.[j.junction];
		if (split && delivered) {
			const entries = Object.entries(split).filter(([, k]) => k > 0);
			const total = entries.reduce((a, [, k]) => a + k, 0);
			if (total > 0)
				return {
					id: j.junction,
					name: j.name,
					lon: j.lon,
					lat: j.lat,
					marginalKwhPerM3: total,
					pumpingKwhPerM3: delivered.pumping,
					busShare: Object.fromEntries(entries.map(([b, k]) => [+b, k / total])),
					includesProduction: delivered.production != null
				};
		}
		return {
			id: j.junction,
			name: j.name,
			lon: j.lon,
			lat: j.lat,
			marginalKwhPerM3: marginal,
			pumpingKwhPerM3: marginal,
			busShare
		};
	});
	const byId = new Map(sites.map((s) => [s.id, s]));
	const siteByBus = new Map<number, WaterSite>();
	for (const [bus, { junction }] of Object.entries(power.by_bus)) {
		const site = byId.get(junction);
		if (site) siteByBus.set(+bus, site);
	}
	const features = geo.features ?? [];
	const sources = new Map(
		features.filter((f) => f.properties.kind === 'source').map((f) => [f.properties.id, f])
	);
	const plants: WaterPlant[] = (day.plants ?? []).flatMap((p) => {
		const f = sources.get(p.reservoir);
		if (!f || f.geometry.type !== 'Point' || p.bus == null) return [];
		const props = f.properties;
		return [
			{
				id: p.id,
				name: p.name,
				lon: f.geometry.coordinates[0],
				lat: f.geometry.coordinates[1],
				bus: p.bus,
				capacityM3Day:
					props.capacity_m3_day ??
					(props.capacity_mgd == null ? null : Math.round(props.capacity_mgd * MGD)),
				source: props.lake ?? null
			}
		];
	});
	return {
		features,
		sites,
		siteByBus,
		plants,
		loadMwByBus: Array.from({ length: 24 }, (_, h) =>
			Object.fromEntries(Object.entries(base.bus_mw).map(([bus, mw]) => [+bus, mw[h] ?? 0]))
		),
		deliveredM3: base.demand_m3_s.map((q) => q * 3600),
		pumpingMwh: base.pumping_mw
	};
}

/** The site for a bus outside the network: the network's average pumping, drawn at the
 * bus. */
export function localSite(net: WaterNetwork): WaterSite {
	const pumping = net.sites.length
		? net.sites.reduce((a, s) => a + s.pumpingKwhPerM3, 0) / net.sites.length
		: 0;
	return {
		id: 'local',
		name: 'Local supply',
		lon: NaN,
		lat: NaN,
		marginalKwhPerM3: pumping,
		pumpingKwhPerM3: pumping,
		busShare: { 0: 1 },
		local: true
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
