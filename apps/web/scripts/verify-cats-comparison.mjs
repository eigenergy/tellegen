// Run with the built site and locally saved responses from tellegen.dev/api/cases/cats.
import { chromium } from '@playwright/test';
import { createServer } from 'node:http';
import { createHash } from 'node:crypto';
import { createReadStream } from 'node:fs';
import { readFile, stat, writeFile } from 'node:fs/promises';
import { dirname, extname, resolve, sep } from 'node:path';
import { fileURLToPath } from 'node:url';
import assert from 'node:assert/strict';

const [prefix, output] = process.argv.slice(2);
if (!prefix || !output)
	throw new Error('Pass the case fixture filename prefix and an output JSON path.');
const root = resolve(dirname(fileURLToPath(import.meta.url)), '../build');
const catalog = JSON.parse(await readFile(prefix + '-catalog.json')).filter(
	(item) => item.id === 'cats'
);
const mime = {
	'.html': 'text/html',
	'.js': 'text/javascript',
	'.json': 'application/json',
	'.wasm': 'application/wasm',
	'.css': 'text/css',
	'.svg': 'image/svg+xml',
	'.woff2': 'font/woff2'
};
const server = createServer(async (req, res) => {
	try {
		const path = new URL(req.url, 'http://localhost').pathname;
		if (path === '/api/cases' || path === '/api/compute') {
			res.writeHead(200, { 'Content-Type': 'application/json' });
			res.end(JSON.stringify(path === '/api/cases' ? catalog : { enabled: false }));
			return;
		}
		const route = /^\/api\/cases\/cats\/(network|solution|case|snapshot)$/.exec(path);
		const file = route
			? prefix + '-' + route[1] + '.json'
			: resolve(root, '.' + (path === '/' ? '/index.html' : path));
		if (!route && !file.startsWith(root + sep)) {
			res.writeHead(403).end();
			return;
		}
		const details = await stat(file);
		res.writeHead(200, {
			'Content-Length': details.size,
			'Content-Type': mime[extname(file)] ?? 'application/octet-stream'
		});
		createReadStream(file).pipe(res);
	} catch {
		res.writeHead(404).end();
	}
});
await new Promise((done) => server.listen(0, '127.0.0.1', done));
const browser = await chromium.launch({
	args: ['--enable-features=WebMCP', '--enable-experimental-web-platform-features']
});
try {
	const page = await browser.newPage();
	page.on('pageerror', (e) => console.error('page:', e.message));
	await page.addInitScript(() => {
		localStorage.setItem('tellegen.tours', 'off');
		const context = document.modelContext;
		const register = context.registerTool.bind(context);
		const sizes = new Map();
		window.registeredDefinitionBytes = sizes;
		context.registerTool = (tool, options) => {
			sizes.set(tool.name, new TextEncoder().encode(JSON.stringify(tool)).length);
			return register(tool, options);
		};
	});
	await page.goto('http://127.0.0.1:' + server.address().port + '/?case=cats', {
		waitUntil: 'domcontentloaded'
	});
	await page.waitForFunction(
		async () =>
			(await document.modelContext?.getTools())?.some((t) => t.name === 'compare_scenarios'),
		{},
		{ timeout: 90000 }
	);
	const call = (name, args = {}) =>
		page.evaluate(
			async ({ name, args }) => {
				const ctx = document.modelContext;
				const tool = (await ctx.getTools()).find((t) => t.name === name);
				if (!tool) throw new Error('Missing browser tool ' + name);
				const value = await ctx.executeTool(tool, args);
				const response = typeof value === 'string' ? JSON.parse(value) : value;
				if (!response.ok) throw new Error(name + ': ' + JSON.stringify(response.error));
				return response.data;
			},
			{ name, args }
		);
	let before;
	for (let i = 0; i < 120; i++) {
		try {
			before = await call('inspect_case');
			if (before.case_id === 'cats' && before.revision) break;
		} catch (e) {
			if (i === 119) throw e;
		}
		await new Promise((done) => setTimeout(done, 500));
	}
	console.log('case', JSON.stringify(before));
	const registration = await page.evaluate(async () => {
		const tools = await document.modelContext.getTools();
		const encoder = new TextEncoder();
		const schemas = (key) => {
			const reported = tools.map((t) => t[key]).filter((schema) => schema != null);
			return {
				count: reported.length,
				bytes: reported.reduce(
					(sum, schema) => sum + encoder.encode(JSON.stringify(schema)).length,
					0
				)
			};
		};
		return {
			count: tools.length,
			input_schemas: schemas('inputSchema'),
			output_schemas: schemas('outputSchema'),
			definition_bytes: tools.reduce(
				(sum, tool) => sum + window.registeredDefinitionBytes.get(tool.name),
				0
			)
		};
	});
	assert.ok(
		Number.isSafeInteger(registration.definition_bytes) &&
			registration.definition_bytes >=
				registration.input_schemas.bytes + registration.output_schemas.bytes,
		'Missing browser registration measurements'
	);
	console.log('registration', JSON.stringify(registration));
	const ctx = { case_id: 'cats', expected_revision: before.revision };
	const run = await call('compare_scenarios', {
		...ctx,
		spec: {
			sweep: { kind: 'bus', region: 'bay-area', delta_mw: 100 },
			rank_by: 'generation_cost',
			max_lmp_stddev_ratio: 1.1
		}
	});
	assert.ok(run.job_id);
	console.log('started', JSON.stringify(run));
	let page1,
		last = -1;
	do {
		page1 = await call('scenario_results', { job_id: run.job_id, limit: 1 });
		if (Math.floor(page1.completed / 25) > last || page1.status !== 'running') {
			last = Math.floor(page1.completed / 25);
			console.log('solved', page1.completed, page1.total, page1.status, page1.error ?? '');
		}
		if (page1.status === 'running') await new Promise((done) => setTimeout(done, 2500));
	} while (page1.status === 'running');
	page1 = await call('scenario_results', { job_id: run.job_id, limit: 0 });
	assert.equal(page1.status, 'complete', page1.error);
	assert.equal(page1.unfinished, 0);
	const results = [];
	let offset = 0;
	while (true) {
		const result = await call('scenario_results', { job_id: run.job_id, offset, limit: 50 });
		assert.ok(result.rows.length > 0);
		results.push(...result.rows);
		if (result.next_offset === null) break;
		assert.ok(result.next_offset > offset);
		offset = result.next_offset;
	}
	const winners = results.slice(0, 5);
	assert.equal(winners.length, 5);
	const native = JSON.parse(
		await readFile(
			new URL('../../../validation/evidence/studies/cats-siting/native.json', import.meta.url)
		)
	);
	assert.equal(page1.completed, native.candidate_count);
	assert.equal(before.source_digest, 'sha256:' + native.sha256.powerio_input);
	assert.equal(page1.qualified, native.eligible);
	assert.equal(page1.infeasible, native.infeasible);
	assert.equal(page1.failed, native.nonconverged);
	const ids = results
		.map((row) => {
			const match = /^bus:(\d+)$/.exec(row.id);
			assert.ok(match, 'unexpected CATS bus ID ' + row.id);
			return Number(match[1]);
		})
		.sort((a, b) => a - b);
	assert.equal(ids.length, native.candidate_count);
	assert.equal(new Set(ids).size, ids.length);
	const candidateDigest = createHash('sha256').update(JSON.stringify(ids)).digest('hex');
	assert.equal(candidateDigest, native.sha256.candidate_ids);
	const references = new Map(native.top_five.map((ref) => ['bus:' + ref.bus, ref]));
	assert.deepEqual(new Set(winners.map((row) => row.id)), new Set(references.keys()));
	for (const [i, row] of winners.entries()) {
		const ref = references.get(row.id);
		assert.ok(row.eligible && row.metrics.fully_served);
		assert.equal(row.metrics.solver_termination, ref.solver_termination);
		assert.equal(row.metrics.price_count, native.bus_count);
		assert.equal(row.metrics.missing_price_count, 0);
		assert.ok(row.metrics.lmp_stddev <= 1.1 * page1.baseline.lmp_stddev);
		if (i > 0)
			assert.ok(
				winners[i - 1].metrics.generation_cost_per_hour <= row.metrics.generation_cost_per_hour
			);
		assert.ok(Math.abs(row.metrics.generation_cost_per_hour - ref.total_cost_per_hour) < 1e-5);
		assert.ok(Math.abs(row.metrics.lmp_stddev - ref.lmp_stddev) < 1e-9);
	}
	const after = await call('inspect_case');
	for (const field of [
		'case_id',
		'revision',
		'source_digest',
		'formulation',
		'network',
		'edits',
		'solution'
	]) {
		assert.deepEqual(after[field], before[field], 'live ' + field + ' changed');
	}
	assert.equal(page1.baseline.bus_count, native.bus_count);
	assert.equal(page1.baseline.missing_price_count, 0);
	assert.ok(Math.abs(page1.baseline.lmp_stddev - native.base_lmp_stddev) < 1e-12);
	assert.equal(page1.baseline.generation_cost_per_hour, native.base_cost_per_hour);
	const saved = await call('save_analysis', {
		job_id: run.job_id,
		title: 'Bay Area 100 MW candidates',
		scenario_ids: winners.map((row) => row.id)
	});
	assert.ok(saved.analysis_id);
	await page.reload({ waitUntil: 'domcontentloaded' });
	await page.getByRole('button', { name: 'Saved analyses', exact: true }).click();
	const library = page.locator('[data-panel=studies]');
	await library
		.getByRole('combobox', { name: 'Saved analysis', exact: true })
		.selectOption({ label: 'Bay Area 100 MW candidates, comparison' });
	await library.locator('article h4').first().waitFor();
	assert.deepEqual(
		await library.locator('article h4').allTextContents(),
		winners.map((row) => row.id)
	);
	const { rows, job_id, id, next_offset, returned, truncated, can_undo, ...counts } = page1;
	await writeFile(
		output,
		JSON.stringify(
			{
				browser: browser.version(),
				baseline_revision_preserved: true,
				baseline_edits_and_solution_preserved: true,
				saved_top_five_reopened: true,
				registration,
				candidate_ids_sha256: candidateDigest,
				...counts,
				top_five: winners.slice(0, 5)
			},
			null,
			2
		) + '\n'
	);
} finally {
	await browser.close();
	server.close();
}
