/** A water network's map layer and its day, solved ahead of time with EPANET 2.2. */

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
	/** Whether WaterModels.jl confirmed the EPANET results. */
	checked: boolean;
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

const numbers = (v: unknown, n = 24): number[] =>
	Array.isArray(v) ? v.map(Number) : typeof v === 'number' ? Array(n).fill(v) : [];

/** The network under `root` (`water/geo.json` and `water/day.json`), or null when the
 * region has none yet. */
export async function loadWater(root: string): Promise<WaterNetwork | null> {
	const get = async (name: string) => {
		const response = await fetch(`${root}water/${name}`);
		return response.ok ? response.json() : null;
	};
	const [geo, day] = await Promise.all([get('geo.json'), get('day.json')]).catch(() => [
		null,
		null
	]);
	if (!geo || !day) return null;
	const marginal = (s: Record<string, unknown>) => {
		const v = numbers(s.marginal_kwh_per_m3);
		return v.length ? v.reduce((a, b) => a + b, 0) / v.length : 0;
	};
	return {
		features: geo.features ?? [],
		sites: (day.sites ?? []).map((s: Record<string, unknown>) => ({
			id: String(s.id),
			name: String(s.name ?? s.id),
			lon: Number(s.lon),
			lat: Number(s.lat),
			marginalKwhPerM3: marginal(s),
			busShare: Object.fromEntries(
				Object.entries((s.marginal_mw_by_bus ?? {}) as Record<string, number>).map(([b, v]) => [
					+b,
					Number(v)
				])
			)
		})),
		loadMwByBus: (day.load_mw_by_bus ?? []).map((h: Record<string, number>) =>
			Object.fromEntries(Object.entries(h).map(([b, v]) => [+b, Number(v)]))
		),
		deliveredM3: numbers(day.delivered_m3),
		pumpingMwh: numbers(day.pumping_mwh),
		minPressureM: numbers(day.min_pressure_m),
		checked: day.check?.watermodels === 'passed'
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
