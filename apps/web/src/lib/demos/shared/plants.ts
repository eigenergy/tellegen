/** Where a bus is, and its voltage. */
export interface BusPlace {
	id: number;
	lon: number;
	lat: number;
	base_kv?: number | null;
}

/** Every bus's place, read from a powerio module. */
export function busesOf(moduleJson: string): BusPlace[] {
	const { buses } = JSON.parse(moduleJson).value.data as {
		buses: { id: number; base_kv?: number | null; location?: { x: number; y: number } | null }[];
	};
	return buses.flatMap((b) =>
		b.location ? [{ id: b.id, lon: b.location.x, lat: b.location.y, base_kv: b.base_kv }] : []
	);
}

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
	technology:
		'reverse osmosis' | 'thermal' | 'thermal and reverse osmosis' | 'surface water treatment';
	/** Electricity to make a cubic meter with this plant's technology, kWh. */
	kwh_per_m3: number;
	/** Where the capacity and technology are published. */
	source: string | null;
	/** The grid bus it is placed at, where its data names one. */
	bus?: number | null;
}

/** A plant with the grid bus it connects at, or null when no bus is within reach. */
export interface SitedPlant extends Plant {
	bus: number | null;
}

const km = (lon: number, lat: number, b: { lon: number; lat: number }) =>
	111.2 * Math.hypot((lon - b.lon) * Math.cos((lat * Math.PI) / 180), lat - b.lat);

/** Each plant with the highest-voltage bus within 2 km, the nearest one breaking a
 * tie; a plant with no bus that close keeps `bus: null`. */
export function sitePlants(plants: readonly Plant[], buses: readonly BusPlace[]): SitedPlant[] {
	const sited: SitedPlant[] = [];
	for (const plant of plants) {
		if (plant.bus != null) {
			sited.push({ ...plant, bus: plant.bus });
			continue;
		}
		let best: { id: number; kv: number; d: number } | null = null;
		for (const bus of buses) {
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
