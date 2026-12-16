import { fetchExample } from '../../offline.js';
import type { Day } from '../shared/hour.js';
import type { Precomputed } from '../shared/region.js';

const root = '/examples/texas/';

/** A file under `examples/texas/`. A static server may send a gzip file as is or decode it. */
async function text(asset: string): Promise<string> {
	const response = await fetchExample(root + asset);
	if (!response.ok) throw new Error(`Could not load ${asset} (HTTP ${response.status}).`);
	const blob = await response.blob();
	const header = new Uint8Array(await blob.slice(0, 2).arrayBuffer());
	const stream =
		header[0] === 31 && header[1] === 139
			? blob.stream().pipeThrough(new DecompressionStream('gzip'))
			: blob.stream();
	return new Response(stream).text();
}

const json = async <T>(asset: string) => JSON.parse(await text(asset)) as T;

/** Texas7k as tellegen-server serves it (`case7000`), written by scripts/datasets/texas.mjs. */
export async function loadModule(): Promise<string> {
	return text('module.json.gz');
}

/** 15 July 2020 from PGLearn Texas7k: demand at each load bus, each hour. */
export async function loadDay(): Promise<Day> {
	const { demand, solar, busMw } = await json<Day>('day.json.gz');
	return { demand, solar, busMw };
}

/** Each hour's dispatch cost and prices, solved ahead of time. */
export async function loadPrecomputed(): Promise<Precomputed> {
	const { busIds, baseCost, lmp } = await json<Precomputed>('prices.json.gz');
	return { busIds, baseCost, lmp };
}
