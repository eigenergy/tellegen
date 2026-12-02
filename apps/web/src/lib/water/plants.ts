import type { Network } from '@tellegen/engine';

/** A power-and-water plant: where OpenStreetMap places it and what its operator publishes. */
export interface Plant {
	id: string;
	name: string;
	site: string;
	lon: number;
	lat: number;
	/** OpenStreetMap element, as `way/<id>`; null for a plant the snapshot does not map. */
	osm: string | null;
	/** Published water capacity; null where no source states one. */
	capacity_m3_day: number | null;
	technology: 'reverse osmosis' | 'thermal' | 'thermal and reverse osmosis';
	/** Electricity to make a cubic meter with this plant's technology, kWh. */
	kwh_per_m3: number;
	/** Where the capacity and technology are published. */
	source: string | null;
}

/** A plant with the grid bus it connects at, or null when no bus is within reach. */
export interface SitedPlant extends Plant {
	bus: number | null;
}

const root = '/examples/uae/';

async function get(asset: string) {
	const response = await fetch(root + asset);
	if (!response.ok) throw new Error(`Could not load ${asset} (HTTP ${response.status}).`);
	return response;
}

/** The UAE grid module. A static server may send the gzip file as is or decode it. */
export async function loadModule(): Promise<string> {
	const blob = await (await get('module.json.gz')).blob();
	const header = new Uint8Array(await blob.slice(0, 2).arrayBuffer());
	const stream =
		header[0] === 31 && header[1] === 139
			? blob.stream().pipeThrough(new DecompressionStream('gzip'))
			: blob.stream();
	return new Response(stream).text();
}

export async function loadPlants(): Promise<Plant[]> {
	return (await (await get('plants.json')).json()).plants;
}

const km = (lon: number, lat: number, b: { lon: number; lat: number }) =>
	111.2 * Math.hypot((lon - b.lon) * Math.cos((lat * Math.PI) / 180), lat - b.lat);

/** Each plant with the highest-voltage bus within 2 km, the nearest one breaking a
 * tie; a plant with no bus that close keeps `bus: null`. */
export function sitePlants(plants: readonly Plant[], network: Network): SitedPlant[] {
	const sited: SitedPlant[] = [];
	for (const plant of plants) {
		let best: { id: number; kv: number; d: number } | null = null;
		for (const bus of network.buses) {
			const d = km(plant.lon, plant.lat, bus);
			if (d > 2) continue;
			const kv = bus.base_kv ?? 0;
			if (!best || kv > best.kv || (kv === best.kv && d < best.d)) best = { id: bus.id, kv, d };
		}
		sited.push({ ...plant, bus: best?.id ?? null });
	}
	return sited;
}

/** Electricity cost of a cubic meter, $/m³, from a price in $/MWh. */
export const costPerM3 = (price: number, kwhPerM3: number) => (price * kwhPerM3) / 1000;

/** Average electrical load of producing `m3PerDay`, MW. */
export const waterMw = (m3PerDay: number, kwhPerM3: number) => (m3PerDay * kwhPerM3) / 24 / 1000;
