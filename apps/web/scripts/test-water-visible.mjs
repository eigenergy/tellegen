import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { gunzipSync } from 'node:zlib';
import init, { Study } from '../../../packages/engine/dist/wasm-pkg/tellegen.js';
import { createPowerWaterStudy } from '@tellegen/engine/power-water';
import {
	breakEven,
	defaultSettings,
	makeModel,
	regions,
	scenarioFor,
	summarize
} from '../src/lib/studies/water-visible-model.ts';

const root = new URL('../static/examples/water-visible/', import.meta.url);
const plain = (name) => readFileSync(new URL(name, root), 'utf8');
const unpack = (name) => gunzipSync(readFileSync(new URL(name, root))).toString('utf8');
const fixture = (site, mw) => JSON.parse(unpack('presets/' + site + '-' + mw + '.json.gz')).results;
function close(actual, expected, tolerance = 1e-6) {
	assert.ok(
		Math.abs(actual - expected) <= tolerance,
		`${actual} compared with ${expected} (tolerance ${tolerance})`
	);
}
await init({
	module_or_path: readFileSync(
		new URL('../../../packages/engine/dist/wasm-pkg/tellegen_bg.wasm', import.meta.url)
	)
});
test('Every preset conserves water, separates treatment categories and reconciles the daily screening value', () => {
	for (const [region, data] of Object.entries(regions))
		for (const { id } of data.sites)
			for (const load of [50, 320]) {
				const rows = fixture(id, load);
				for (const [option, r] of Object.entries(rows)) {
					assert.equal(r.hours.length, 24);
					for (const [i, h] of r.hours.entries()) {
						const { baseline: b, scenario: s } = h;
						close(
							s.reservoirSupplyM3 - s.storageChangeM3,
							s.municipalDeliveredM3 + s.deliveredCoolingM3,
							0.005
						);
						close(s.tankEndM3 - s.tankStartM3, s.storageChangeM3, 1e-7);
						if (i) close(r.hours[i - 1].scenario.tankEndM3, s.tankStartM3);
						close(h.dedicatedM3, option === 'supply' ? 25 : 0);
						close(h.supplyKwh, h.dedicatedM3 * 4);
						close(
							h.municipalProductionDeltaKwh,
							(s.reservoirProductionM3 - b.reservoirProductionM3) *
								data.municipalProduction.kwhPerM3
						);
						close(s.requestedCoolingM3 + h.dedicatedM3, option === 'dry' ? 0 : load * 1.2);
						assert.equal(h.lmp === null, h.costUsd === null);
						assert.equal(h.prices === null, h.costUsd === null);
						if (option === 'dry') {
							assert.deepEqual(s, b);
							assert.equal(h.conditional, false);
						}
					}
					assert.equal(
						summarize(r).lowPressureHours,
						r.hours.filter((h) =>
							['3', '4', '5', '6', '7'].some((j) => h.scenario.minimumPressureM[j] < 20)
						).length
					);
				}
				if (load === 50) {
					for (const choice of ['dry', 'supply']) {
						const compare = breakEven(rows.wet, rows[choice]);
						const sum = rows[choice].hours.reduce(
							(s, h, i) => s + h.costUsd - rows.wet.hours[i].costUsd,
							0
						);
						const displaced = choice === 'dry' ? 1440 : 600;
						close(compare.avoidedM3, displaced);
						close(compare.value, sum / displaced, 1e-7);
						close(compare.costDeltaUsd, sum, 1e-6);
					}
				} else assert.equal(breakEven(rows.wet, rows.supply).kind, 'unavailable');
			}
});

async function independent() {
	const region = 'abu-dhabi';
	const moduleJson = unpack('module.json.gz');
	const network = JSON.parse(unpack('network.json.gz'));
	const loadByBus = new Map(network.buses.map((b) => [b.id, b.demand_mw]));
	const day = JSON.parse(plain('august-profile.json'));
	const siteData = regions[region].sites.map((s) => [s.bus, s.id]);
	const pumps = regions[region].pumpBuses;
	const indices = JSON.parse(unpack('presets/' + region + '-baseline.json.gz')).busIds;
	const ref = new Study(moduleJson, 'dcopf');
	const solve = (edits) =>
		JSON.parse(
			ref.replace_edits(
				JSON.stringify(
					Object.entries(edits).map(([b, p_mw]) => ({ kind: 'add_load', bus: Number(b), p_mw }))
				),
				'[]'
			)
		).solution;
	try {
		for (const hour of [0, 16, 22]) {
			const edits = {};
			const adjust = (e, b, delta) => {
				e[b] = (e[b] ?? 0) + delta;
			};
			for (const [bus, mw] of loadByBus)
				if (mw > 0) adjust(edits, bus, (mw * day.mw[hour]) / Math.max(...day.mw) - mw);
			const refBase = solve(edits);
			for (const [bus, id] of siteData) {
				for (const [mode, r] of Object.entries(fixture(id, 50))) {
					const h = r.hours[hour];
					const testEdits = { ...edits };
					adjust(testEdits, bus, mode === 'dry' ? 70 : 62.5);
					if (mode === 'supply') adjust(testEdits, bus, (25 * 4) / 1000);
					for (const [p, b] of Object.entries(pumps))
						adjust(testEdits, b, (h.scenario.pumpKwh[p] - h.baseline.pumpKwh[p]) / 1000);
					adjust(
						testEdits,
						pumps[1],
						((h.scenario.reservoirProductionM3 - h.baseline.reservoirProductionM3) * 3) / 1000
					);
					const output = solve(testEdits);
					close(refBase.objective, h.baselineCostUsd, 0.015);
					close(refBase.lmp.find((v) => v.bus === bus).value, h.baselineLmp, 0.0001);
					close(output.objective, h.costUsd, 0.015);
					const prices = Buffer.from(h.prices, 'base64');
					const exact = new Map(output.lmp.map((p) => [p.bus, p.value]));
					indices.forEach((b, i) => close(exact.get(b), prices.readDoubleLE(i * 8), 0.00015));
					close(exact.get(bus), h.lmp, 0.0001);
				}
			}
		}
	} finally {
		ref.free();
	}
}
test('Both Abu Dhabi connections match independent dispatch costs and full nodal vectors', () =>
	independent());
test('Edited supply saturates at facility demand, zero load recovers baseline, and unserved or equal water has no threshold', async () => {
	const region = 'abu-dhabi',
		site = 'musaffah',
		opts = defaultSettings(region);
	const model = makeModel(
		region,
		JSON.parse(unpack('network.json.gz')),
		unpack('module.json.gz'),
		plain('municipal.inp'),
		JSON.parse(plain('august-profile.json'))
	);
	const session = await createPowerWaterStudy(model);
	try {
		const run = (mode, extra) =>
			session.run(scenarioFor(mode, region, site, { ...opts, ...extra }));
		const zero = await run('supply', { itMw: 0 });
		for (const h of zero.hours) {
			assert.equal(h.lmp, h.baselineLmp);
			assert.equal(h.costUsd, h.baselineCostUsd);
			assert.deepEqual(h.scenario, h.baseline);
			assert.equal(h.dedicatedM3, 0);
		}
		assert.equal(breakEven(zero, zero).kind, 'unavailable');
		const full = await run('supply', { capacityM3Day: 2000, supplyKwhM3: 0 });
		for (const h of full.hours) {
			close(h.dedicatedM3, 60);
			close(h.supplyKwh, 0);
			assert.deepEqual(h.scenario, h.baseline);
		}
		const reference = fixture(site, 50).wet;
		assert.equal(breakEven(reference, full).kind, 'savings');
		const stressed = fixture(site, 320);
		assert.ok(stressed.wet.hours.every((h) => h.costUsd !== null));
		assert.ok(stressed.wet.hours.some((h) => h.conditional));
		assert.match(breakEven(stressed.wet, stressed.dry).reason, /cooling/);
	} finally {
		session.free();
	}
});

test('Custom cooling loads keep their hydraulic day when a scenario price is unavailable', async () => {
	const region = 'abu-dhabi';
	const site = 'abu-dhabi-city';
	const model = makeModel(
		region,
		JSON.parse(unpack('network.json.gz')),
		unpack('module.json.gz'),
		plain('municipal.inp'),
		JSON.parse(plain('august-profile.json'))
	);
	const study = await createPowerWaterStudy(model);
	try {
		for (const option of ['wet', 'dry', 'supply']) {
			const r = await study.run(
				scenarioFor(option, region, site, { ...defaultSettings(region), itMw: 40 })
			);
			assert.equal(r.hours.length, 24);
			assert.ok(r.hours.some((h) => Number.isFinite(h.lmp)));
			close(
				r.hours.reduce((v, h) => v + h.dedicatedM3 + h.scenario.requestedCoolingM3, 0),
				option === 'dry' ? 0 : 1152
			);
			for (const h of r.hours) {
				assert.equal(h.dispatchFailure === undefined, h.lmp !== null);
				assert.equal(h.prices === null, h.lmp === null);
			}
		}
	} finally {
		study.free();
	}
	const reference = fixture(site, 50).wet;
	const partial = {
		...reference,
		hours: reference.hours.map((h, i) =>
			i === 2
				? { ...h, dispatchFailure: 'nonconvergence', lmp: null, costUsd: null, prices: null }
				: h
		)
	};
	assert.equal(summarize(partial).nonconvergedHours, 1);
	assert.equal(summarize(partial).infeasibleHours, 0);
	assert.equal(summarize(partial).dispatchCostUsd, null);
	assert.match(breakEven(reference, partial).reason, /did not converge/);
	assert.equal(summarize(fixture(site, 320).wet).infeasibleHours, 24);
});

test('OpenStreetMap provenance, operating-day topology and slide values match the packaged model', () => {
	const generated = JSON.parse(unpack('generation.json.gz'));
	const { report, request, workshop } = generated;
	assert.equal(request.source, 'osm');
	assert.equal(request.fidelity, 'high');
	assert.equal(request.density, 'high');
	assert.equal(request.osm.voltage_floor_kv, 33);
	assert.ok(report.provenance.osm.elements > 0);
	assert.ok(!report.provenance.fallback_from);
	const raw = JSON.parse(unpack('maptogrid-export.json.gz')).value.data;
	const working = JSON.parse(unpack('module.json.gz')).value.data;
	for (const key of Object.keys(raw).filter((k) => k !== 'loads'))
		assert.deepEqual(raw[key], working[key]);
	const total = (model) => model.loads.filter((l) => l.in_service).reduce((a, b) => a + b.p, 0);
	close(total(working), workshop.operatingPeakMw);
	close(total(raw), workshop.rawPeakMw);
	assert.equal(
		workshop.operatingPeakMw,
		Math.max(...JSON.parse(plain('august-profile.json')).mw) / 2
	);
	const chart = JSON.parse(
		readFileSync(new URL('../static/water-visible/slides/price-day.json', import.meta.url), 'utf8')
	);
	const rows = fixture('abu-dhabi-city', 50).wet.hours;
	assert.deepEqual(
		chart,
		rows.map((h) => ({ hour: h.hour, baseline: h.baselineLmp, withFacility: h.lmp }))
	);
});
