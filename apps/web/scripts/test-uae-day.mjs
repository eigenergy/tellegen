// The UAE case and its day: run with `node --experimental-strip-types`.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { existsSync } from 'node:fs';
import { gunzipSync } from 'node:zlib';
import { hourModule } from '../src/lib/demos/shared/hour.ts';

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

// The build doubles the ratings of links and transformers MapToGrid added, so that only
// mapped lines limit flows. Check that claim: every hour solves, with nothing added and with
// 140 MW (100 MW of computing) at an Abu Dhabi, an Umm Al Nar and a Dubai bus, and none of
// those branches is at its limit.
const engine = new URL('../../../packages/engine/dist/wasm-pkg/', import.meta.url);
assert.ok(
	existsSync(new URL('tellegen.js', engine)),
	'build the engine first (npm run build:engine)'
);
const wasm = await import(new URL('tellegen.js', engine).href);
wasm.initSync({ module: readFileSync(new URL('tellegen_bg.wasm', engine)) });
const provenance = JSON.parse(readFileSync(asset('provenance.json'), 'utf8'));
const added = new Set(provenance.rescaled_branches.uids);
assert.equal(added.size, provenance.rescaled_branches.uids.length);
for (const site of [null, 96, 32, 140]) {
	for (let hour = 0; hour < 24; hour++) {
		const module = JSON.parse(hourModule(moduleJson, day, hour));
		const { loads, branches } = module.value.data;
		if (site !== null) loads.push({ ...loads[0], bus: site, p: 140, q: 0, uid: 'check' });
		const where = `${site === null ? 'base case' : `140 MW at bus ${site}`}, hour ${hour}`;
		let result;
		try {
			result = JSON.parse(
				wasm.solve_module(JSON.stringify(module), JSON.stringify({ formulation: 'dcopf' }))
			);
		} catch (error) {
			assert.fail(`${where} does not solve: ${error.message}`);
		}
		assert.equal(result.status, 'optimal', where);
		for (const flow of result.flows) {
			const uid = branches[flow.branch - 1].uid;
			assert.ok(!(added.has(uid) && flow.loading >= 0.999), `${uid} at its limit, ${where}`);
		}
	}
}

console.log('UAE case and day: ok');
