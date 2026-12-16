import { fetchExample } from '../../offline.js';
import type { Day } from '../shared/hour.js';
import type { Plant } from '../shared/plants.js';

const root = '/examples/uae/';

async function get(asset: string) {
	const response = await fetchExample(root + asset);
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

/** The UAE day, read from `examples/uae/day.json` (Gulf Standard Time). */
export async function loadDay(): Promise<Day> {
	const { demand, solar } = await (await get('day.json')).json();
	return { demand, solar };
}
