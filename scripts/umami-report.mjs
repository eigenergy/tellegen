#!/usr/bin/env node
// Read only the hosted demo's monthly event totals. No page, property,
// session or account inventory queries. Reports stay outside the checkout.
import { readFile } from 'node:fs/promises';
import { pathToFileURL } from 'node:url';
import { parseArgs } from 'node:util';

const ENDPOINT = 'https://api.umami.is/v1/websites/41f22b57-b287-42b2-935c-037f82a80020/metrics';
const MINIMUM = 10;
const SETUP = ['feature.tools', 'tools.ready', 'tools.unavailable'];
const FEATURES = [
	'feature.analysis', 'feature.export', 'feature.stop', 'feature.retry',
	'feature.water', 'tools.first_use', ...SETUP
];
const ALLOWED = new Set([
	'visit.first', 'visit.returning', 'import.start', 'import.open',
	'import.error', 'import.result', ...FEATURES
]);

function share(value, total) {
	// Hide small complements too. An exact total and a large count would
	// otherwise expose a small remaining count by subtraction.
	if (!Number.isSafeInteger(total) || !Number.isSafeInteger(value) ||
		value < MINIMUM || total - value < MINIMUM) return null;
	return { count: value, denominator: total, percent: Math.round(100 * (value / total)) };
}

export function summarize(rows) {
	if (!Array.isArray(rows)) throw new Error('Expected event totals');
	const counts = new Map();
	for (const row of rows) {
		if (!ALLOWED.has(row?.x)) continue;
		if (counts.has(row.x) || !Number.isSafeInteger(row.y) || row.y < 0)
			throw new Error('Invalid or duplicate count');
		counts.set(row.x, row.y);
	}
	const returning = counts.get('visit.returning');
	const visits = counts.get('visit.first') + returning;
	const attempts = counts.get('import.start');
	const opened = counts.get('import.open');
	const results = counts.get('import.result');
	const errors = counts.get('import.error');
	// Every sampled setup has exactly one availability outcome. A successful
	// tool call can happen without opening Connect, so first use is independent.
	const [setups, ready, unavailable] = SETUP.map((name) => counts.get(name));
	const publishSetup = setups === ready + unavailable &&
		[setups, ready, unavailable].every((count) => share(count, visits));
	// Hold back the whole funnel if subtracting any two released stages
	// could reveal a small cell, or delivery loss made a stage inconsistent.
	const cells = [results, opened - results, errors, attempts - opened - errors];
	const imports = cells.every((n) => Number.isSafeInteger(n) && n >= MINIMUM)
		? {
			opened: share(opened, attempts),
			firstResult: share(results, attempts),
			openError: share(errors, attempts)
		}
		: null;
	return {
		schema: 'tellegen.usage/2',
		minimumCell: MINIMUM,
		population: 'Opted-in tab sessions. One import attempt per selection or drop.',
		window: 'UTC month or month to date. Seven-day local return flag.',
		limits: 'Delivery loss, tab reuse and consent bias affect estimates. Counts cannot identify people or explain drop-off.',
		imports,
		returningTabs: share(returning, visits),
		sessions: Object.fromEntries(FEATURES.map((name) => [
			name, SETUP.includes(name) && !publishSetup ? null : share(counts.get(name), visits)
		]))
	};
}

export function range(month, now = Date.now()) {
	if (!/^[1-9]\d{3}-(0[1-9]|1[0-2])$/.test(month)) throw new Error('Expected YYYY-MM');
	const [year, index] = month.split('-').map(Number);
	const startAt = Date.UTC(year, index - 1, 1);
	if (startAt > now) throw new Error('The month has not started');
	return { startAt, endAt: Math.min(Date.UTC(year, index, 1) - 1, now) };
}

export async function totals(period, key, request = fetch) {
	if (!key) throw new Error('An API key is required');
	const url = new URL(ENDPOINT);
	url.search = new URLSearchParams({ ...period, type: 'event', limit: 100 });
	const response = await request(url, {
		redirect: 'error', signal: AbortSignal.timeout(15_000),
		headers: { authorization: 'Bearer ' + key, accept: 'application/json' }
	});
	if (!response.ok) throw new Error('Failed to read aggregate counts');
	return response.json();
}

async function main() {
	const { values } = parseArgs({ options: {
		month: { type: 'string', default: new Date().toISOString().slice(0, 7) },
		input: { type: 'string' },
		live: { type: 'boolean' }
	} });
	if ((values.input !== undefined) === Boolean(values.live))
		throw new Error('Choose one input mode');
	const period = range(values.month);
	const rows = values.live
		? await totals(period, process.env.UMAMI_API_KEY)
		: JSON.parse(await readFile(values.input, 'utf8'));
	console.log(JSON.stringify({ month: values.month, ...period, ...summarize(rows) }, null, 2));
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
	main().catch(() => {
		// Never echo an untrusted input path, argument, payload, server message or key.
		console.error('Could not read the monthly totals. Use --input FILE or --live and optionally --month YYYY-MM.');
		process.exitCode = 1;
	});
}
