import assert from 'node:assert/strict';
import { test } from 'node:test';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { range, summarize, totals } from './umami-report.mjs';

function sample(edits = {}) {
	return Object.entries({
		'visit.first': 70, 'visit.returning': 30, 'feature.water': 25,
		'feature.tools': 60, 'tools.ready': 50, 'tools.unavailable': 10,
		'tools.first_use': 30, 'feature.export': 2,
		'import.start': 120, 'import.open': 80, 'import.result': 60,
		'import.error': 20, ...edits
	}).map(([x, y]) => ({ x, y }));
}

test('first result uses attempts and adoption and returns use eligible visits', () => {
	const report = summarize(sample({ 'unlisted.EVENT': 500, 'constructor': 100 }));
	assert.deepEqual(report.imports.firstResult, { count: 60, denominator: 120, percent: 50 });
	assert.equal(report.imports.opened.percent, 67);
	assert.equal(report.imports.openError.percent, 17);
	assert.equal(report.returningTabs.percent, 30);
	assert.equal(report.sessions['feature.water'].percent, 25);
	assert.equal(report.sessions['tools.first_use'].percent, 30);
	assert.equal(report.sessions['tools.unavailable'].percent, 10);
	assert.equal(report.sessions['feature.export'], null);
	assert.doesNotMatch(JSON.stringify(report), /unlisted|constructor/);
});

test('withhold linked setup counts together when a difference would expose a small cell', () => {
	for (const [total, ready, unavailable] of [
		[21, 20, 1], [21, 1, 20], [18, 20, 10], [55, 20, 25], [91, 60, 31]
	]) {
		const { sessions } = summarize(sample({
			'feature.tools': total, 'tools.ready': ready, 'tools.unavailable': unavailable
		}));
		for (const name of ['feature.tools', 'tools.ready', 'tools.unavailable'])
			assert.equal(sessions[name], null);
		assert.equal(sessions['tools.first_use'].count, 30);
	}
});

test('hide small complements, inconsistent and missing samples', () => {
	for (const edits of [
		{ 'import.open': 67 }, { 'import.start': 101 },
		{ 'import.result': 4 }, { 'import.error': 3 }, { 'import.open': 130 }
	]) assert.equal(summarize(sample(edits)).imports, null);
	for (const n of [0, 1, 9, 91, 100, 120])
		assert.equal(summarize(sample({ 'feature.water': n })).sessions['feature.water'], null);
	assert.equal(summarize(sample({ 'visit.first': 9 })).returningTabs, null);
	assert.equal(summarize([]).imports, null);
	assert.equal(summarize([]).returningTabs, null);
	assert.throws(() => summarize([...sample(), ...sample()]));
	for (const n of [NaN, -1, 1.1, '20', 2 ** 53])
		assert.throws(() => summarize(sample({ 'import.open': n })));
});

test('only one fixed event metrics endpoint receives credentials', async () => {
	const window = range('2024-02', Date.UTC(2025, 0));
	assert.equal(window.endAt + 1, Date.UTC(2024, 2));
	assert.throws(() => range('2024-13'));
	assert.throws(() => range('2025-01', 0));
	const requests = [];
	const result = await totals(window, 'fixture', async (url, init) => {
		requests.push(url);
		assert.equal(init.redirect, 'error');
		assert.equal(init.headers.authorization, 'Bearer fixture');
		return { ok: true, json: () => sample() };
	});
	assert.equal(requests.length, 1);
	assert.equal(requests[0].origin, 'https://api.umami.is');
	assert.match(requests[0].pathname, /^\/v1\/websites\/41f22b57-[\da-f-]+\/metrics$/);
	assert.equal(requests[0].searchParams.get('type'), 'event');
	assert.equal(requests[0].searchParams.get('endAt'), String(window.endAt));
	assert.doesNotMatch(requests[0].href, /fixture/);
	assert.deepEqual(result, sample());
	await assert.rejects(totals(window, 'fixture', async () => ({ ok: false })));
});

test('the default command is offline and never repeats invalid input', () => {
	const script = fileURLToPath(new URL('./umami-report.mjs', import.meta.url));
	for (const args of [[], ['--input', 'SENTINEL_missing.json'], ['--base', 'https://SENTINEL.invalid']]) {
		const result = spawnSync(process.execPath, [script, ...args], { encoding: 'utf8', env: {} });
		assert.equal(result.status, 1);
		assert.equal(result.stdout, '');
		assert.doesNotMatch(result.stderr, /SENTINEL/);
	}
});
