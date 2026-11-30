import { validateApiResult, type Network } from '@tellegen/engine';
import type { PowerWaterHour, PowerWaterResult } from '@tellegen/engine/power-water';
import {
	defaultSettings,
	investments,
	makeModel,
	regions,
	scenarioFor,
	type Comparison,
	type DayProfile,
	type Investment,
	type RegionId,
	type Settings
} from './majlis-cases.js';
export * from './majlis-cases.js';

const root = '/examples/power-water/';
async function sha256(text: string) {
	const hash = await crypto.subtle.digest('SHA-256', new TextEncoder().encode(text));
	return Array.from(new Uint8Array(hash), (b) => b.toString(16).padStart(2, '0')).join('');
}
async function response(url: string, signal: AbortSignal) {
	const r = await fetch(url, { signal });
	if (!r.ok) throw new Error(`Could not load ${url} (HTTP ${r.status}).`);
	return r;
}
// A static server may serve the gzip container directly or decode its Content-Encoding.
async function compressedText(asset: string, signal: AbortSignal) {
	const blob = await (await response(root + asset, signal)).blob();
	const header = new Uint8Array(await blob.slice(0, 2).arrayBuffer());
	const stream =
		header[0] === 31 && header[1] === 139
			? blob.stream().pipeThrough(new DecompressionStream('gzip'))
			: blob.stream();
	return new Response(stream).text();
}
const networks = new Map<RegionId, Network>();
export async function loadNetwork(regionId: RegionId, signal: AbortSignal): Promise<Network> {
	signal.throwIfAborted();
	const cached = networks.get(regionId);
	if (cached) return cached;
	const texas = regionId === 'texas';
	const raw = texas
		? await (await response('/api/cases/case7000/network', signal)).json()
		: JSON.parse(await compressedText('abu-dhabi/network.json.gz', signal));
	const network = validateApiResult<Network>('http_network', raw);
	if (network.id !== (texas ? 'case7000' : 'uae-majlis') || network.synthetic_coords)
		throw new Error('Missing geographic case for the selected region.');
	signal.throwIfAborted();
	networks.set(regionId, network);
	return network;
}

interface Baseline {
	version: number;
	modelKey: string;
	moduleSha256: string;
	busIds: number[];
	baselinePrices: Float64Array[];
}
interface StoredHour extends Omit<PowerWaterHour, 'prices' | 'baselinePrices'> {
	prices: string | null;
}
interface StoredResult extends Omit<PowerWaterResult, 'hours' | 'busIds'> {
	hours: StoredHour[];
}
interface Preset {
	version: number;
	regionId: RegionId;
	modelKey: string;
	siteId: string;
	settings: Settings;
	results: Record<Investment, StoredResult>;
}
const nativeLittleEndian = new Uint8Array(new Uint16Array([1]).buffer)[0] === 1;
function unpack(str: string, length: number) {
	const raw = atob(str);
	if (raw.length !== length * 8) throw new Error('Incomplete nodal price vector in the preset.');
	const bytes = Uint8Array.from(raw, (ch) => ch.charCodeAt(0));
	if (nativeLittleEndian) return new Float64Array(bytes.buffer);
	const view = new DataView(bytes.buffer);
	return Float64Array.from({ length }, (_, i) => view.getFloat64(i * 8, true));
}
const baselines = new Map<RegionId, Baseline>();
async function baselineFor(region: RegionId, signal: AbortSignal) {
	const cached = baselines.get(region);
	if (cached) return cached;
	const data = JSON.parse(
		await compressedText('presets/' + region + '-baseline.json.gz', signal)
	) as Omit<Baseline, 'baselinePrices'> & { baselinePrices: string[] };
	if (data.version !== 1 || data.baselinePrices.length !== 24 || !data.busIds.length)
		throw new Error('Unsupported baseline preset.');
	const baseline = {
		...data,
		baselinePrices: data.baselinePrices.map((v) => unpack(v, data.busIds.length))
	};
	signal.throwIfAborted();
	baselines.set(region, baseline);
	return baseline;
}
const settingsEqual = (a: Settings, b: Settings) =>
	Object.keys(a).every((key) => a[key as keyof Settings] === b[key as keyof Settings]);
const saved = new Map<string, Comparison>();
async function presetComparison(
	region: RegionId,
	site: string,
	settings: Settings,
	signal: AbortSignal
) {
	const key = site + '-' + settings.itMw;
	const cached = saved.get(key);
	if (cached) return cached;
	const [base, file] = await Promise.all([
		baselineFor(region, signal),
		compressedText('presets/' + key + '.json.gz', signal)
	]);
	const pack = JSON.parse(file) as Preset;
	if (
		pack.version !== base.version ||
		pack.modelKey !== base.modelKey ||
		pack.regionId !== region ||
		pack.siteId !== site ||
		!settingsEqual(settings, pack.settings)
	)
		throw new Error('The investment preset and model inputs do not match.');
	const result = {} as Comparison;
	for (const k of investments) {
		const record = pack.results[k];
		if (record.hours.length !== 24) throw new Error('Incomplete hourly investment preset.');
		const hours = record.hours.map((h, i) => {
			if (h.hour !== i) throw new Error('Investment preset hours are out of order.');
			return {
				...h,
				baselinePrices: base.baselinePrices[i],
				prices: h.prices === null ? null : unpack(h.prices, base.busIds.length)
			};
		});
		result[k] = { ...record, busIds: base.busIds, hours };
	}
	signal.throwIfAborted();
	saved.set(key, result);
	return result;
}

export async function loadComparison(
	region: RegionId,
	site: string,
	settings: Settings,
	signal: AbortSignal,
	onProgress?: (text: string) => void
): Promise<Comparison> {
	signal.throwIfAborted();
	if (
		!Object.values(settings).every((x) => Number.isFinite(x) && x >= 0) ||
		settings.wetPue < 1 ||
		settings.dryPue < 1
	)
		throw new Error('Enter finite nonnegative values and PUE of at least one.');
	// Validate site identity before using it as a local asset name.
	scenarioFor('wet', region, site, settings);
	if (
		(settings.itMw === 50 || settings.itMw === 320) &&
		settingsEqual(settings, { ...defaultSettings(region), itMw: settings.itMw })
	) {
		onProgress?.('Loading verified comparison');
		return presetComparison(region, site, settings, signal);
	}
	onProgress?.('Opening local models');
	const texas = region === 'texas';
	const [api, network, moduleJson, waterInp, profile, base] = await Promise.all([
		import('@tellegen/engine/power-water'),
		loadNetwork(region, signal),
		texas
			? response('/api/cases/case7000/case', signal).then((r) => r.text())
			: compressedText('abu-dhabi/module.json.gz', signal),
		response(root + 'municipal.inp', signal).then((r) => r.text()),
		texas
			? compressedText('texas7k-2020-07-15.json.gz', signal).then(
					(s) => JSON.parse(s) as DayProfile
				)
			: response(root + 'abu-dhabi/august-profile.json', signal).then(
					(r) => r.json() as Promise<DayProfile>
				),
		baselineFor(region, signal)
	]);
	const moduleHash = await sha256(moduleJson);
	const modelKey = await sha256(JSON.stringify([moduleHash, waterInp, profile, regions[region]]));
	if (moduleHash !== base.moduleSha256 || modelKey !== base.modelKey)
		throw new Error(
			'The local model inputs have changed. Regenerate the cooling comparison presets.'
		);
	signal.throwIfAborted();
	const study = await api.createPowerWaterStudy(
		makeModel(region, network, moduleJson, waterInp, profile)
	);
	try {
		const results = {} as Comparison;
		for (const [i, option] of investments.entries()) {
			results[option] = await study.run(scenarioFor(option, region, site, settings), {
				signal,
				onProgress: (n) => onProgress?.(`Solving investment ${i + 1}/3 · hour ${n}/24`)
			});
		}
		return results;
	} finally {
		study.free();
	}
}
