// The UAE case and its day: run with `node --experimental-strip-types`.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { gunzipSync } from 'node:zlib';
import { hourModule } from '../src/lib/water/day.ts';

const asset = (name) => new URL(`../static/examples/uae/${name}`, import.meta.url);
const moduleJson = gunzipSync(readFileSync(asset('module.json.gz'))).toString('utf8');
const day = JSON.parse(readFileSync(asset('day.json'), 'utf8'));
const plants = JSON.parse(readFileSync(asset('plants.json'), 'utf8')).plants;
const data = JSON.parse(moduleJson).value.data;

assert.equal(data.base_frequency, 50);
assert.equal(day.demand.length, 24);
assert.equal(day.solar.length, 24);
assert.equal(day.demand[day.peak_hour], 1);

// One generator per station, each with the capacity the build script recorded.
const uids = data.generators.map((g) => g.uid);
assert.equal(new Set(uids).size, uids.length);
for (const g of data.generators) assert.ok(g.extras?.uae?.capacity_mw > 0, g.uid);

const total = (d) => d.loads.reduce((sum, l) => sum + l.p, 0);
for (let hour = 0; hour < 24; hour++) {
	const at = JSON.parse(hourModule(moduleJson, day, hour)).value.data;
	assert.ok(Math.abs(total(at) - total(data) * day.demand[hour]) < 1e-6);
	for (const g of at.generators.filter((g) => g.energy_source === 'solar')) {
		assert.ok(Math.abs(g.pmax - g.extras.uae.capacity_mw * day.solar[hour]) < 1e-9);
		if (day.solar[hour] === 0) assert.equal(g.pmax, 0, `solar at night, hour ${hour}`);
	}
}
assert.equal(day.solar[0], 0);
assert.equal(day.solar[23], 0);

// Every water plant says what it uses and where that is published.
for (const p of plants) {
	assert.ok(['reverse osmosis', 'thermal', 'thermal and reverse osmosis'].includes(p.technology));
	assert.ok(p.kwh_per_m3 > 0 && p.capacity_m3_day > 0 && p.source?.startsWith('https://'), p.id);
}

console.log('UAE case and day: ok');
