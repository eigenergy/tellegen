// The UAE Water panel's figures and its solve cache: run with `node --experimental-strip-types`
// after `npm run build:engine`.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { registerHooks, stripTypeScriptTypes } from 'node:module';
import { join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { gunzipSync } from 'node:zlib';
import { compileModule } from 'svelte/compiler';

// The app imports its TypeScript siblings as `.js`, as the bundler expects; here they are `.ts`.
registerHooks({
	resolve: (specifier, context, next) =>
		next(
			/^\.\.?\//.test(specifier) && specifier.endsWith('.js') && context.parentURL?.endsWith('.ts')
				? specifier.replace(/\.js$/, '.ts')
				: specifier,
			context
		)
});
const water = new URL('../src/lib/demos/shared/', import.meta.url);
const { DEFAULT_ASSUMPTIONS, DEFAULT_CENTER, costPerMw, dayPrices, footprint } = await import(
	new URL('datacenter.ts', water).href
);
const { hourModule } = await import(new URL('hour.ts', water).href);
const { sitePlants } = await import(new URL('plants.ts', water).href);
const { placeName } = await import(new URL('../uae/places.ts', water).href);
const { ASSUMPTIONS } = await import(new URL('../uae/assumptions.ts', water).href);

/** The scenario module with its runes compiled, beside its siblings so its imports resolve. */
async function loadScenario() {
	const source = readFileSync(new URL('scenario.svelte.ts', water), 'utf8');
	const { js } = compileModule(stripTypeScriptTypes(source), {
		filename: 'scenario.svelte.js',
		generate: 'client'
	});
	// Inside the app, so `svelte` resolves from its node_modules.
	const root = fileURLToPath(new URL('../.svelte-kit/', import.meta.url));
	mkdirSync(root, { recursive: true });
	const dir = mkdtempSync(join(root, 'water-panel-'));
	const file = join(dir, 'scenario.js');
	writeFileSync(
		file,
		js.code
			.replace(/from '\.\/(\w+)\.js'/g, (_, name) => `from '${new URL(`${name}.ts`, water).href}'`)
			// The studies are not built here; the cache and the default state are what is tested.
			.replace(
				/import \{\s*createStudy[^}]*\} from '@tellegen\/engine';/,
				'const createStudy = null;'
			)
	);
	try {
		return await import(pathToFileURL(file).href);
	} finally {
		rmSync(dir, { recursive: true, force: true });
	}
}

const asset = (name) => new URL(`../static/examples/uae/${name}`, import.meta.url);
const moduleJson = gunzipSync(readFileSync(asset('module.json.gz'))).toString('utf8');
const day = JSON.parse(readFileSync(asset('day.json'), 'utf8'));
const data = JSON.parse(moduleJson).value.data;
const network = {
	buses: data.buses.map((b) => ({
		id: b.id,
		lon: b.location.x,
		lat: b.location.y,
		base_kv: b.base_kv
	}))
};
/** The UAE region as the scenario reads it. */
const UAE_REGION = { center: DEFAULT_CENTER, assumptions: DEFAULT_ASSUMPTIONS };
const plants = sitePlants(
	JSON.parse(readFileSync(asset('plants.json'), 'utf8')).plants,
	network.buses
);

test('revealing a slide keeps an unchanged electrical placement', async () => {
	const { Scenario } = await loadScenario();
	const scenario = new Scenario({}, {}, UAE_REGION);
	const empty = scenario.centers;
	scenario.only(null);
	assert.equal(scenario.centers, empty);
	scenario.only(96, 'evaporative');
	const placement = scenario.centers;
	scenario.only(96, 'evaporative');
	assert.equal(scenario.centers, placement);
	scenario.only(96, 'dry');
	assert.equal(scenario.selected.cooling, 'dry');
	scenario.only(140, 'dry');
	assert.equal(scenario.selected.bus, 140);
	scenario.only(null);
	assert.equal(scenario.selected, null);
});

test('the page opens on a 400 kV substation in Abu Dhabi with public water cooling', async () => {
	const bus = data.buses.find((b) => b.id === DEFAULT_CENTER.bus);
	assert.equal(bus.base_kv, 400);
	assert.equal(placeName(bus.location.x, bus.location.y), 'Abu Dhabi');
	const { Scenario } = await loadScenario();
	const scenario = new Scenario({ reportError() {} }, {}, UAE_REGION);
	scenario.add(140);
	scenario.assumptions.pueDry = 2;
	scenario.reset();
	assert.deepEqual(
		scenario.centers.map((c) => ({ ...c })),
		[{ id: 1, bus: 96, itMw: 100, cooling: 'evaporative' }]
	);
	assert.equal(scenario.selectedId, 1);
	assert.deepEqual({ ...scenario.assumptions }, DEFAULT_ASSUMPTIONS);
});

test('recycled water uses the same water, none of it public, at 1.5 kWh/m³ drawn at the site', () => {
	const f = footprint('recycled', 96, 100, DEFAULT_ASSUMPTIONS, plants);
	assert.equal(f.publicWaterM3Day, 0);
	assert.ok(Math.abs(f.recycledWaterM3Day - 5400) < 1e-9);
	assert.equal(f.plantMw, 0);
	// 5,400 m³ a day at 1.5 kWh/m³ is 8,100 kWh a day, 0.3375 MW on average.
	assert.ok(Math.abs(f.siteMw - 125 - 0.3375) < 1e-9);
	assert.deepEqual(Object.keys(f.deltas), ['96']);
});

test('the hand check: 100 MW of computing cooled by evaporation', () => {
	const f = footprint('evaporative', 96, 100, DEFAULT_ASSUMPTIONS, plants);
	assert.equal(f.facilityMw, 125);
	// 125,000 kW for 24 hours at 1.8 L/kWh.
	assert.ok(Math.abs(f.publicWaterM3Day - 5400) < 1e-9);
	assert.equal(footprint('dry', 96, 100, DEFAULT_ASSUMPTIONS, plants).publicWaterM3Day, 0);
});

test('a solved hour is reused for the same demand, whatever the order it is given in', async () => {
	const { HourCache, deltasKey } = await import(new URL('hours.ts', water).href);
	assert.equal(deltasKey({ 2: 1.5, 1: 3 }), deltasKey({ 1: 3, 2: 1.5000000001 }));
	assert.equal(deltasKey({ 1: 3, 4: 0 }), deltasKey({ 1: 3 }));
	let runs = 0;
	const cache = new HourCache(async (hour, deltas) => {
		runs++;
		return deltas[9] === 1 ? null : { cost: hour, prices: new Map() };
	});
	assert.equal((await cache.get(3, { 1: 2, 5: 1 })).cost, 3);
	await cache.get(3, { 5: 1, 1: 2 });
	await cache.get(4, { 1: 2, 5: 1 });
	assert.equal(runs, 2, 'a different hour is a different solve');
	// A failure is remembered too, so an unservable choice is not solved again.
	assert.equal(await cache.get(0, { 9: 1 }), null);
	assert.equal(await cache.get(0, { 9: 1 }), null);
	assert.equal(runs, 3);
	assert.deepEqual([cache.hits, cache.misses], [2, 3]);
});

test('every assumption names its source or says it is an assumption', () => {
	const recorded = readFileSync(
		new URL('../../../scripts/datasets/uae-source.json', import.meta.url),
		'utf8'
	);
	for (const a of ASSUMPTIONS) {
		assert.ok(a.key || a.value, a.label);
		if (a.source) assert.ok(recorded.includes(JSON.stringify(a.source)), `${a.label}: ${a.source}`);
		if (a.key) assert.ok(a.key in DEFAULT_ASSUMPTIONS, a.label);
	}
});

// One more MW of computing, priced at each hour's prices, against solving the day again with
// one more MW: cost per day at P + 1 minus cost per day at P, over 24 hours.
const engine = new URL('../../../packages/engine/dist/wasm-pkg/', import.meta.url);
test(
	'the cost of one more MW matches a re-solve with one more MW',
	{ skip: !existsSync(new URL('tellegen.js', engine)) && 'build the engine first' },
	async () => {
		const wasm = await import(new URL('tellegen.js', engine).href);
		wasm.initSync({ module: readFileSync(new URL('tellegen_bg.wasm', engine)) });
		const studies = day.demand.map(
			(_, hour) => new wasm.Study(hourModule(moduleJson, day, hour), 'dcopf')
		);
		const base = studies.map((s) => JSON.parse(s.solution()).objective);
		const solveDay = (deltas) => {
			const edits = Object.entries(deltas).map(([bus, p_mw]) => ({
				kind: 'add_load',
				bus: +bus,
				p_mw
			}));
			const hours = studies.map(
				(s) => JSON.parse(s.replace_edits(JSON.stringify(edits), '')).solution
			);
			return {
				cost: hours.reduce((sum, h, i) => sum + h.objective - base[i], 0),
				prices: hours.map((h) => new Map(h.lmp.map((p) => [p.bus, p.value])))
			};
		};
		const cases = [
			[96, 'evaporative', 113716],
			[96, 'dry', 126571],
			[96, 'desalination', 113722],
			[96, 'recycled', null],
			[140, 'evaporative', 134416]
		];
		for (const [bus, cooling, published] of cases) {
			const at = (mw) => footprint(cooling, bus, mw, DEFAULT_ASSUMPTIONS, plants).deltas;
			const now = solveDay(at(100));
			// The cost per day the panel shows, as the brief's script figures give it.
			if (published !== null)
				assert.ok(Math.abs(now.cost - published) < 1, `${cooling} at ${bus}: ${now.cost}`);
			const perMw = costPerMw(at(1), now.prices);
			const resolved = (solveDay(at(101)).cost - now.cost) / 24;
			assert.ok(
				Math.abs(perMw - resolved) < 1e-3 * Math.abs(resolved),
				`${cooling} at ${bus}: ${perMw} vs ${resolved}`
			);
			const average = dayPrices(now.prices);
			assert.ok(average.get(bus) > 0);
		}
		for (const s of studies) s.free();
	}
);
