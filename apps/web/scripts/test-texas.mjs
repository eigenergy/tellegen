// The Texas day and its precomputed prices, as the page reads them.
import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
import { registerHooks } from 'node:module';
import { test } from 'node:test';
import { gunzipSync } from 'node:zlib';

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

const { hourModule, dayTotals } = await import('../src/lib/demos/shared/hour.ts');
const asset = (name) =>
	JSON.parse(
		gunzipSync(readFileSync(new URL(`../static/examples/texas/${name}`, import.meta.url))).toString(
			'utf8'
		)
	);
const caseModule = asset('module.json.gz');
const moduleJson = JSON.stringify(caseModule);
const day = asset('day.json.gz');
const prices = asset('prices.json.gz');
const total = (loads) => loads.filter((l) => l.in_service !== false).reduce((s, l) => s + l.p, 0);

test('each hour sets the PGLearn demand at its buses and keeps the rest', () => {
	const ids = new Set(day.busMw.busIds);
	const others = total(caseModule.value.data.loads.filter((l) => !ids.has(l.bus)));
	for (const hour of [0, 15]) {
		const loads = JSON.parse(hourModule(moduleJson, day, hour)).value.data.loads;
		const expected = others + day.busMw.mw[hour].reduce((a, b) => a + b, 0);
		assert.ok(Math.abs(total(loads) - expected) < 1e-6, `hour ${hour}`);
	}
	const totals = dayTotals(moduleJson, day);
	assert.equal(totals.length, 24);
	// 15 July 2020 peaks at about 70 GW in hour 15.
	const peak = totals.reduce((best, h, i) => (h.demandMw > totals[best].demandMw ? i : best), 0);
	assert.equal(peak, 15);
	assert.ok(totals[15].demandMw > 69000 && totals[15].demandMw < 72000);
});

test('the precomputed prices cover every bus in every hour', () => {
	const buses = caseModule.value.data.buses.map((b) => b.id);
	assert.deepEqual(prices.busIds, buses);
	assert.equal(prices.baseCost.length, 24);
	assert.equal(prices.lmp.length, 24);
	for (const hour of prices.lmp) {
		assert.equal(hour.length, buses.length);
		assert.ok(hour.every(Number.isFinite));
	}
});

// The water networks' files come from scripts/datasets/{texas,uae}-water.mjs and water-day.py.
const { loadWater } = await import('../src/lib/demos/shared/water.ts');
const waterFiles = (region) => async (url) => {
	const path = new URL(`../static${url}`, import.meta.url);
	return existsSync(path) ? new Response(readFileSync(path)) : new Response(null, { status: 404 });
};
for (const region of ['texas', 'uae']) {
	test(`the ${region} water network reads as the page uses it`, async () => {
		const fetch0 = globalThis.fetch;
		globalThis.fetch = waterFiles(region);
		try {
			const net = await loadWater(`/examples/${region}/`, `${region}-water`);
			assert.ok(net);
			assert.ok(net.features.length > 0);
			assert.equal(net.loadMwByBus.length, 24);
			assert.equal(net.deliveredM3.length, 24);
			const raw = JSON.parse(
				readFileSync(new URL(`../static/examples/${region}/water/day.json`, import.meta.url))
			);
			for (const site of net.sites) {
				const shares = Object.values(site.busShare);
				assert.ok(Math.abs(shares.reduce((a, b) => a + b, 0) - 1) < 1e-9, site.name);
				// The pumping a sustained draw needs, apart from making the water.
				// With the per-bus split, all the energy in a m³ (pumping, and making it in the UAE);
				// before it, the pumping a sustained draw needs.
				const d = raw.delivered_kwh_per_m3[site.id];
				if (raw.delivered_by_bus?.[site.id])
					assert.ok(Math.abs(site.marginalKwhPerM3 - d.total) < 0.01 * d.total + 1e-3, site.name);
				else assert.equal(site.marginalKwhPerM3, d.pumping);
				assert.equal(site.pumpingKwhPerM3, d.pumping);
			}
		} finally {
			globalThis.fetch = fetch0;
		}
	});
}

test('Abu Dhabi uses the delivered electricity at four buses without counting desalination twice', async () => {
	const { footprint, DEFAULT_ASSUMPTIONS } = await import('../src/lib/demos/shared/datacenter.ts');
	const fetch0 = globalThis.fetch;
	globalThis.fetch = waterFiles('uae');
	const net = await loadWater('/examples/uae/', 'uae-water').finally(
		() => (globalThis.fetch = fetch0)
	);
	const plants = net.plants.map((p) => ({
		...p,
		capacity_m3_day: p.capacityM3Day,
		kwh_per_m3: 3.5
	}));
	assert.ok(plants.length);
	const supply = { siteOf: (bus) => net.siteByBus.get(bus) };
	const site = footprint('evaporative', 96, 100, DEFAULT_ASSUMPTIONS, plants, supply);
	assert.equal(site.waterSite.id, 'D-ABU-DHABI-ISLAND');
	assert.equal(site.waterSite.includesProduction, true);
	assert.equal(site.waterM3Day, 5400);
	assert.equal(site.deltas[96], 125);
	// Stored kWh per delivered cubic meter, including production.
	const energy = { 9: 0.0727, 28: 2.04, 29: 1.3, 31: 0.088 };
	assert.equal(Object.keys(site.deltas).length, 5);
	for (const [bus, kwh] of Object.entries(energy)) {
		assert.ok(Math.abs(site.deltas[bus] - (kwh * 5400) / 24000) < 1e-9);
	}
	assert.ok(Math.abs(site.plantMw - (3.5007 * 5400) / 24000) < 1e-9);
	assert.ok(Math.abs(site.pumpMw - (0.233 * 5400) / 24000) < 1e-9);
});

test('city water at Round Rock is treated at the three plants and pumped from Howard Lane', async () => {
	const { footprint } = await import('../src/lib/demos/shared/datacenter.ts');
	const { localSite } = await import('../src/lib/demos/shared/water.ts');
	const fetch0 = globalThis.fetch;
	globalThis.fetch = waterFiles('texas');
	const net = await loadWater('/examples/texas/', 'texas-water').finally(
		() => (globalThis.fetch = fetch0)
	);
	assert.deepEqual(
		net.plants.map((p) => p.name),
		['Davis WTP', 'Ullrich WTP', 'Handcox WTP']
	);
	const plants = net.plants.map((p) => ({
		...p,
		capacity_m3_day: p.capacityM3Day,
		kwh_per_m3: 0
	}));
	const a = {
		pueEvaporative: 1.25,
		pueDry: 1.4,
		litresPerKwh: 1.8,
		kwhPerM3Treatment: 0.2,
		kwhPerM3Recycled: 0.8
	};
	const local = localSite(net);
	const supply = { siteOf: (bus) => net.siteByBus.get(bus) ?? local };
	const city = footprint('evaporative', 140185, 100, a, plants, supply);
	assert.equal(city.waterSite.name, 'Howard Lane Reservoirs and Pump Station');
	assert.equal(city.waterM3Day, 125 * 1.8 * 24);
	// Treatment at 0.2 kWh/m³ at the plants' buses, and Howard Lane's pumping.
	const treatment = (city.waterM3Day * 0.2) / 24 / 1000;
	const pumping = (city.waterM3Day * city.waterSite.marginalKwhPerM3) / 24 / 1000;
	assert.ok(Math.abs(city.plantMw - treatment - pumping) < 1e-9);
	for (const p of net.plants) assert.ok(city.deltas[p.bus] > 0, p.name);
	// Far from Austin, the local utility treats and pumps it at the site's own bus.
	const far = caseModule.value.data.buses.find((b) => !net.siteByBus.has(b.id)).id;
	const away = footprint('evaporative', far, 100, a, plants, supply);
	assert.ok(away.waterSite.local);
	assert.deepEqual(Object.keys(away.deltas).map(Number), [far]);
	// Reclaimed water draws its treatment at the site; air takes no water.
	const reclaimed = footprint('recycled', 140185, 100, a, plants, supply);
	assert.ok(Math.abs(reclaimed.siteMw - 125 - (reclaimed.waterM3Day * 0.8) / 24 / 1000) < 1e-9);
	assert.equal(footprint('dry', 140185, 100, a, plants, supply).waterM3Day, 0);
});
