// The Texas day and its precomputed prices, as the page reads them.
import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
import { test } from 'node:test';
import { gunzipSync } from 'node:zlib';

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

test('the water system draw is added at its buses', () => {
	const bus = day.busMw.busIds[0];
	const plain = JSON.parse(hourModule(moduleJson, day, 3)).value.data.loads;
	const wet = JSON.parse(
		hourModule(moduleJson, { ...day, waterMw: Array(24).fill({ [bus]: 7 }) }, 3)
	).value.data.loads;
	assert.ok(Math.abs(total(wet) - total(plain) - 7) < 1e-6);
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
	const present = existsSync(
		new URL(`../static/examples/${region}/water/day.json`, import.meta.url)
	);
	test(`the ${region} water network reads as the page uses it`, { skip: !present }, async () => {
		const fetch0 = globalThis.fetch;
		globalThis.fetch = waterFiles(region);
		try {
			const net = await loadWater(`/examples/${region}/`, `${region}-water`);
			assert.ok(net);
			assert.ok(net.features.length > 0);
			assert.equal(net.loadMwByBus.length, 24);
			assert.equal(net.deliveredM3.length, 24);
			assert.ok(net.minPressureM.every((p) => p > 0));
			const raw = JSON.parse(
				readFileSync(new URL(`../static/examples/${region}/water/day.json`, import.meta.url))
			);
			for (const site of net.sites) {
				const shares = Object.values(site.busShare);
				assert.ok(Math.abs(shares.reduce((a, b) => a + b, 0) - 1) < 1e-9, site.name);
				// The pumping a sustained draw needs, apart from making the water.
				assert.equal(site.marginalKwhPerM3, raw.delivered_kwh_per_m3[site.id].pumping);
			}
		} finally {
			globalThis.fetch = fetch0;
		}
	});
}
