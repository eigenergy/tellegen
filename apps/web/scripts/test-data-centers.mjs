import { test } from 'node:test';
import assert from 'node:assert/strict';
import { registerHooks } from 'node:module';

// The app imports its TypeScript siblings as `.js`, as the bundler expects; here they are `.ts`.
registerHooks({
	resolve: (specifier, context, next) =>
		next(
			specifier.startsWith('./') && specifier.endsWith('.js') && context.parentURL?.endsWith('.ts')
				? specifier.replace(/\.js$/, '.ts')
				: specifier,
			context
		)
});
const { centersDeltas, footprint, sumDeltas } =
	await import('../src/lib/demos/shared/datacenter.ts');
const { sitePlants } = await import('../src/lib/demos/shared/plants.ts');

const a = { pueEvaporative: 1.25, pueDry: 1.4, litresPerKwh: 1.8, kwhPerM3: 3.5 };
const plant = (id, lon, capacity) => ({
	id,
	name: id,
	site: id,
	lon,
	lat: 24,
	osm: 'way/1',
	capacity_m3_day: capacity,
	technology: 'reverse osmosis',
	kwh_per_m3: 3.5,
	source: null
});
const network = {
	buses: [
		{ id: 1, lon: 54, lat: 24, base_kv: 400 },
		{ id: 2, lon: 54.005, lat: 24, base_kv: 132 },
		{ id: 9, lon: 56, lat: 24, base_kv: 400 }
	]
};

test('a plant without a bus within 2 km keeps a null bus instead of dropping out', () => {
	const sited = sitePlants([plant('near', 54.001, 100), plant('far', 55, 100)], network.buses);
	assert.deepEqual(
		sited.map((p) => [p.id, p.bus]),
		[
			['near', 1],
			['far', null]
		]
	);
});

test('public cooling water draws power only at plants on the grid', () => {
	const plants = sitePlants([plant('near', 54.001, 100), plant('far', 55, 900)], network.buses);
	const { deltas, plantMw } = footprint('evaporative', 9, 100, a, plants);
	assert.deepEqual(Object.keys(deltas).map(Number).sort(), [1, 9]);
	assert.ok(Math.abs(deltas[1] - plantMw) < 1e-9);
});

test('the demand of several data centers adds up bus by bus', () => {
	const plants = sitePlants([plant('near', 54.001, 100)], network.buses);
	const centers = [
		{ id: 1, bus: 9, itMw: 100, cooling: 'dry' },
		{ id: 2, bus: 9, itMw: 50, cooling: 'evaporative' },
		{ id: 3, bus: 2, itMw: 20, cooling: 'desalination' }
	];
	const total = centersDeltas(centers, a, plants);
	const parts = centers.map((c) => footprint(c.cooling, c.bus, c.itMw, a, plants).deltas);
	assert.deepEqual(total, sumDeltas(parts));
	assert.ok(Math.abs(total[9] - (100 * 1.4 + 50 * 1.25)) < 1e-9);
	assert.ok(total[1] > 0, 'the evaporative one draws at the plant');
	assert.deepEqual(centersDeltas([], a, plants), {});
});

test('summing leaves its inputs untouched', () => {
	const one = { 1: 2 };
	assert.deepEqual(sumDeltas([one, { 1: 3, 4: 1 }]), { 1: 5, 4: 1 });
	assert.deepEqual(one, { 1: 2 });
});
