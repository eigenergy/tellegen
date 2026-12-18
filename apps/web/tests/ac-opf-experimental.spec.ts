import { runCalculation } from './fixtures/calculation.js';
import { openCaseMenu, openSettings } from './fixtures/chrome.js';
import { expect, test } from './fixtures/page-errors.js';
import type { Route } from '@playwright/test';
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import {
	callTool,
	grantCaseAccess,
	CASE3_COORDS,
	CASE3_PLANNING,
	installWebMcpHarness
} from './fixtures/planning-case.js';
import { mockDataRoutes } from './fixtures/backend-case.js';

for (const status of [404, 200]) {
	test(`Choosing AC OPF preserves the DC result when its asset is ${status === 404 ? 'missing' : 'invalid'}`, async ({
		page
	}) => {
		let probes = 0;
		let probeClosed = false;
		page.on('worker', (worker) => {
			if (!worker.url().includes('acopf-worker')) return;
			probes++;
			worker.on('close', () => {
				probeClosed = true;
			});
		});
		let release!: () => void;
		const pending = new Promise<void>((resolve) => (release = resolve));
		await page.context().route('**/experimental-acopf/tellegen_acopf_wasi.wasm', async (route) => {
			await pending;
			await route.fulfill({ status, contentType: 'application/wasm', body: 'invalid WASM' });
		});
		await mockDataRoutes(page);
		await page.goto('/?case=case1');
		const calculation = page.getByRole('combobox', { name: 'Calculation', exact: true });
		const stats = page
			.getByRole('complementary', { name: 'Network', exact: true })
			.locator('dl.stats');
		await expect(stats).toContainText('$1,235/h');
		await expect(calculation).toHaveValue('dcopf');
		await expect(page.locator('.error')).toHaveCount(0);
		expect(probes).toBe(0);
		await runCalculation(page, 'acopf');
		try {
			await expect(calculation).toHaveAttribute('aria-busy', 'true');
			await expect(page.getByRole('status').filter({ hasText: 'Loading…' })).toBeVisible();
			await expect(page.locator('.solvecard')).toHaveAttribute('data-calculation', 'dcopf');
			await expect(stats).toContainText('$1,235/h');
		} finally {
			release();
		}
		await expect.poll(() => probeClosed).toBe(true);
		expect(probes).toBe(1);
		await expect(calculation).toHaveValue('dcopf');
		await expect(calculation).toBeEnabled();
		await expect(calculation.locator('option[value="acopf"]')).toHaveJSProperty('disabled', true);
		await expect(stats).toContainText('Previous DC OPF');
		await expect(stats).toContainText('$1,235/h');
		await expect(calculation).toHaveAttribute('aria-busy', 'false');
		const card = page.locator('.solvecard');
		await expect(card.getByRole('status')).toHaveText('AC OPF failed');
		await card.locator('summary').filter({ hasText: 'Details' }).click();
		await expect(card.getByText('AC OPF solver failed to load')).toBeVisible();
	});
}

for (const mode of ['preview', 'development']) {
	test(`the default ${mode} app runs AC OPF in the isolated WASI worker`, async ({
		page
	}, testInfo) => {
		test.setTimeout(180_000);
		const workers: { closed: boolean }[] = [];
		page.on('worker', (worker) => {
			if (!worker.url().includes('acopf-worker')) return;
			const state = { closed: false };
			workers.push(state);
			worker.on('close', () => {
				state.closed = true;
			});
		});
		await page.route('**/api/compute', (route) => route.fulfill({ json: { enabled: false } }));
		await page.route('**/api/cases', (route) => route.fulfill({ json: [] }));
		const keyedPort = Number(
			process.env.TELLEGEN_KEYED_PORT ?? Number(process.env.TELLEGEN_PREVIEW_PORT ?? 4173) + 2
		);
		await page.goto(mode === 'preview' ? '/' : `http://127.0.0.1:${keyedPort}/`);
		await expect(page.getByRole('button', { name: 'Choose files' })).toBeEnabled();
		await page.locator('input[type="file"][multiple]').setInputFiles([
			{ name: 'case3-coords.csv', mimeType: 'text/csv', buffer: Buffer.from(CASE3_COORDS) },
			{ name: 'case3opf.m', mimeType: 'text/plain', buffer: Buffer.from(CASE3_PLANNING) }
		]);
		const calculation = page.getByRole('combobox', { name: 'Calculation', exact: true });
		await expect(calculation).toBeEnabled({ timeout: 60_000 });
		await expect(calculation).toHaveValue('dcopf');
		await expect(calculation.locator('option[value="acopf"]')).toHaveJSProperty('disabled', false);
		await expect(page.locator('.solvecard')).toHaveAttribute('data-calculation', 'dcopf');
		expect(workers).toHaveLength(0);
		let release!: () => void;
		const pending = new Promise<void>((resolve) => (release = resolve));
		await page.context().route(
			'**/experimental-acopf/tellegen_acopf_wasi.wasm',
			async (route) => {
				await pending;
				await route.continue();
			},
			{ times: 1 }
		);
		await runCalculation(page, 'acopf');
		try {
			await expect(calculation).toHaveAttribute('aria-busy', 'true');
			await expect(page.locator('.solvecard')).toHaveAttribute('data-calculation', 'dcopf');
		} finally {
			release();
		}
		await expect(page.locator('.solvecard')).toHaveAttribute('data-calculation', 'acopf');
		await expect(calculation).toHaveAttribute('aria-busy', 'false');
		await expect(page.locator('.solvecard')).toContainText('NLP iterations', { timeout: 120_000 });
		await expect(calculation).toBeEnabled();
		const variable = page.getByRole('combobox', { name: 'Bus color' });
		await expect(variable).toHaveValue('voltage');
		// The result carries nodal prices alongside the default voltage view.
		await expect(variable.locator('option[value="price"]')).toHaveText('Price');
		await variable.selectOption('price');
		await expect(variable).toHaveValue('price');
		await expect(page.locator('.error')).toHaveCount(0);
		// Write the selected electrical input directly through PowerIO.
		await page.getByRole('button', { name: 'File', exact: true }).click();
		const save = page.getByRole('button', { name: 'Save case', exact: true });
		await expect(save).toBeEnabled();
		await expect(page.getByRole('button', { name: 'Export as', exact: true })).toBeEnabled();
		const downloaded = page.waitForEvent('download');
		await save.click();
		const file = await downloaded;
		expect(file.suggestedFilename()).toMatch(/\.pio\.json$/);
		const saved = JSON.parse(readFileSync((await file.path())!, 'utf8'));
		expect(saved.value.type).toBe('powerio.BalancedNetwork');
		await page.screenshot({ path: testInfo.outputPath('transmission-acopf.png') });
		// The worker that answered the probe holds the compiled module and
		// serves the solve; it stays alive for the next one.
		expect(workers.length).toBe(1);
		expect(workers[0].closed).toBe(false);

		// A second solve reuses that worker and its compiled module: the asset
		// is not fetched again. Each solve still runs in a fresh wasm instance.
		let assetFetches = 0;
		await page.context().route('**/experimental-acopf/tellegen_acopf_wasi.wasm', (route) => {
			assetFetches++;
			return route.continue();
		});
		await runCalculation(page, 'dcopf');
		await expect(calculation).toBeEnabled();
		await runCalculation(page, 'acopf');
		await expect(page.locator('.solvecard')).toHaveAttribute('data-calculation', 'acopf');
		await expect(page.locator('.solvecard')).toContainText('NLP iterations', { timeout: 120_000 });
		expect(workers.length).toBe(1);
		expect(workers[0].closed).toBe(false);
		expect(assetFetches).toBe(0);

		// Removing the case leaves no result and no error. Cancelling a pending
		// solve is covered by the lifecycle test below.
		await openCaseMenu(page);
		await page.locator('.case-chip.local .case-remove').click();
		await expect(page.locator('.solvecard')).toHaveCount(0);
		await expect(page.locator('.error')).toHaveCount(0);
	});
}

test('an AC OPF time limit keeps the accepted solution until a retry succeeds', async ({
	page
}) => {
	test.setTimeout(120_000);
	await page.route('**/api/compute', (route) => route.fulfill({ json: { enabled: false } }));
	await page.route('**/api/cases', (route) => route.fulfill({ json: [] }));
	await page.goto('/');
	await expect(page.getByRole('button', { name: 'Choose files' })).toBeEnabled();
	await page.locator('input[type="file"][multiple]').setInputFiles([
		{ name: 'case3-coords.csv', mimeType: 'text/csv', buffer: Buffer.from(CASE3_COORDS) },
		{ name: 'case3opf.m', mimeType: 'text/plain', buffer: Buffer.from(CASE3_PLANNING) }
	]);
	await expect(page.locator('#formulation-select option[value="acopf"]')).toHaveJSProperty(
		'disabled',
		false,
		{ timeout: 60_000 }
	);
	await runCalculation(page, 'acopf');
	const card = page.locator('.solvecard');
	await expect(card).toContainText('NLP iterations', { timeout: 60_000 });
	await openSettings(page);
	const limit = page.getByLabel('Time limit (s)', { exact: true });
	await expect(limit).toHaveValue('');
	await limit.fill('0');
	await limit.press('Tab');
	await expect(page.getByRole('alert').filter({ hasText: 'Enter a positive time' })).toBeVisible();
	await limit.fill('0.000000001');
	await limit.press('Tab');
	await expect(card).toContainText('AC OPF stopped at the time limit');
	await expect(card).toContainText('Showing the previous result');
	await limit.fill('');
	await limit.press('Tab');
	await expect(card).not.toContainText('AC OPF stopped');
	await expect(card).toContainText('NLP iterations');
	await expect(limit).toBeEnabled();
	await expect(limit).toHaveValue('');
});

test('a backend transmission case switches from cached DC OPF to browser AC OPF', async ({
	page
}, testInfo) => {
	await installWebMcpHarness(page);
	const port = Number(
		process.env.TELLEGEN_MC_PREVIEW_PORT ?? Number(process.env.TELLEGEN_PREVIEW_PORT ?? 4173) + 1
	);
	await page.goto(`http://127.0.0.1:${port}/acopf.html`);
	await page.waitForFunction(() => typeof window.prepareBackendTransmissionCase === 'function');
	const fixture = await page.evaluate(
		(text) => window.prepareBackendTransmissionCase(text),
		CASE3_PLANNING
	);
	const { network, solution, moduleJson, nGen } = fixture;
	await page.route('**/api/compute', (route) => route.fulfill({ json: { enabled: false } }));
	await page.route('**/api/cases', (route) =>
		route.fulfill({
			json: [
				{
					id: network.id,
					name: network.name,
					n_bus: network.buses.length,
					n_branch: network.branches.length,
					n_gen: nGen
				}
			]
		})
	);
	await page.route('**/api/cases/transmission/network', (route) =>
		route.fulfill({ json: network })
	);
	await page.route('**/api/cases/transmission/solution', (route) =>
		route.fulfill({ json: solution })
	);
	let moduleLoads = 0;
	await page.route('**/api/cases/transmission/case', (route) => {
		moduleLoads++;
		return route.fulfill({ contentType: 'application/json', body: moduleJson });
	});
	let serverSolves = 0;
	await page.route('**/api/cases/transmission/solve**', (route) => {
		serverSolves++;
		return route.abort();
	});
	await page.goto('/?case=transmission');
	const calculation = page.getByRole('combobox', { name: 'Calculation', exact: true });
	await expect(calculation).toHaveValue('dcopf');
	await expect(calculation.locator('option[value="acopf"]')).toHaveJSProperty('disabled', false);
	await expect(page.locator('html')).toHaveAttribute('data-webmcp', 'ready');
	const sensitivity = (kind: 'bus' | 'branch') =>
		callTool(page, 'analyze_sensitivity', {
			case_id: network.id,
			target: { kind, element_id: '2' },
			limit: 1
		});
	expect(await sensitivity('bus')).toMatchObject({
		ok: true,
		data: {
			formulation: 'dcopf',
			units: '(objective_unit/MW)/MW',
			responses: [{ value: expect.any(Number) }]
		}
	});
	expect(await sensitivity('branch')).toMatchObject({
		ok: true,
		data: { formulation: 'dcopf', units: '(objective_unit/MW)/MW' }
	});
	await runCalculation(page, 'acopf');
	await expect(page.locator('.solvecard')).toContainText('NLP iterations', { timeout: 120_000 });
	await expect(calculation).toBeEnabled();
	await expect(calculation).toHaveValue('acopf');
	await grantCaseAccess(page);
	expect(await sensitivity('branch')).toMatchObject({
		ok: true,
		data: {
			formulation: 'acopf',
			units: '(objective_unit/MW)/MVA',
			responses: [{ value: expect.any(Number) }]
		}
	});
	expect(moduleLoads).toBeGreaterThan(0);
	expect(serverSolves).toBe(0);
	await expect(page.locator('.error')).toHaveCount(0);
	await page.screenshot({ path: testInfo.outputPath('backend-transmission-acopf.png') });
});

test('imports and solves a retained canonical AC OPF instance', async ({ page }) => {
	test.setTimeout(180_000);
	const port = Number(
		process.env.TELLEGEN_MC_PREVIEW_PORT ?? Number(process.env.TELLEGEN_PREVIEW_PORT ?? 4173) + 1
	);
	await page.goto(`http://127.0.0.1:${port}/acopf.html`);
	await page.waitForFunction(() => typeof window.prepareAcOpfInstance === 'function');
	const moduleJson = await page.evaluate(
		(text) => window.prepareAcOpfInstance(text),
		CASE3_PLANNING
	);
	await page.route('**/api/compute', (route) => route.fulfill({ json: { enabled: false } }));
	await page.route('**/api/cases', (route) => route.fulfill({ json: [] }));
	await page.goto('/');
	await expect(page.getByRole('button', { name: 'Choose files' })).toBeEnabled();
	await page.locator('input[type="file"][multiple]').setInputFiles([
		{ name: 'canonical.pio.json', mimeType: 'application/json', buffer: Buffer.from(moduleJson) },
		{ name: 'case3-coords.csv', mimeType: 'text/csv', buffer: Buffer.from(CASE3_COORDS) }
	]);
	const calculation = page.getByRole('combobox', { name: 'Calculation', exact: true });
	await expect(calculation).toHaveValue('acopf');
	await expect(page.locator('.solvecard')).toContainText('NLP iterations', { timeout: 120_000 });
	await expect(calculation.locator('option[value="dcopf"]')).toHaveJSProperty('disabled', true);
	await expect(page.locator('.error')).toHaveCount(0);
});

test('the controller displays repeatable AC OPF price sensitivity', async ({ page }) => {
	test.setTimeout(180_000);
	const port = Number(
		process.env.TELLEGEN_MC_PREVIEW_PORT ?? Number(process.env.TELLEGEN_PREVIEW_PORT ?? 4173) + 1
	);
	await page.goto(`http://127.0.0.1:${port}/acopf-lifecycle.html`);
	await expect.poll(() => page.evaluate(() => window.acOpfLifecycle?.available())).toBe(true);
	await page.evaluate((text) => window.acOpfLifecycle.start(text), CASE3_PLANNING);
	await expect
		.poll(() => page.evaluate(() => window.acOpfLifecycle.solved()), { timeout: 120_000 })
		.toBe(true);
	const first = await page.evaluate(() => window.acOpfLifecycle.sensitivity());
	expect(first?.values.length).toBe(3);
	expect(first?.values.every((entry) => Number.isFinite(entry.value))).toBe(true);
	expect(await page.evaluate(() => window.acOpfLifecycle.sensitivity())).toEqual(first);
	await page.evaluate(() => window.unmountAcOpfProvider());
});

for (const phase of ['probe', 'solve'] as const) {
	test(`unmounting the provider terminates a pending ${phase} worker`, async ({ page }) => {
		const port = Number(
			process.env.TELLEGEN_MC_PREVIEW_PORT ?? Number(process.env.TELLEGEN_PREVIEW_PORT ?? 4173) + 1
		);
		const workers: { closed: boolean }[] = [];
		page.on('worker', (worker) => {
			if (!worker.url().includes('acopf-worker')) return;
			const state = { closed: false };
			workers.push(state);
			worker.on('close', () => {
				state.closed = true;
			});
		});
		let held: Route | undefined;
		const holdAsset = () =>
			page.context().route('**/tellegen_acopf_wasi.wasm*', (route) => {
				if (route.request().resourceType() !== 'fetch') return route.continue();
				held = route;
			});
		if (phase === 'probe') await holdAsset();
		await page.goto(`http://127.0.0.1:${port}/acopf-lifecycle.html`);
		await page.waitForFunction(() => !!window.acOpfLifecycle);
		if (phase === 'solve') {
			await expect.poll(() => page.evaluate(() => window.acOpfLifecycle.available())).toBe(true);
			// The probed worker would serve the solve from its compiled module
			// without a fetch to hold. Release it so the solve starts a new one.
			expect(await page.evaluate(() => window.acOpfLifecycle.release())).toBe(true);
			await holdAsset();
			await page.evaluate((text) => window.acOpfLifecycle.start(text), CASE3_PLANNING);
		}
		await expect.poll(() => !!held).toBe(true);
		await page.evaluate(() => window.unmountAcOpfProvider());
		await expect.poll(() => workers.length).toBe(phase === 'probe' ? 1 : 2);
		await expect.poll(() => workers.every((worker) => worker.closed)).toBe(true);
		await held!.abort();
		expect(await page.evaluate(() => window.acOpfLifecycle.solved())).toBe(false);
	});
}

test('the AC worker compares independent edits, reopens the applied point and diagnoses a shortage', async ({
	page
}) => {
	test.setTimeout(120_000);
	const port = Number(
		process.env.TELLEGEN_MC_PREVIEW_PORT ?? Number(process.env.TELLEGEN_PREVIEW_PORT ?? 4173) + 1
	);
	// Serve the audited release build through the fixture's own origin.
	const wasm = new URL(
		'../../../target/experimental-acopf/tellegen_acopf_wasi.wasm',
		import.meta.url
	);
	await page
		.context()
		.route('**/scenario-test.wasm', (route) =>
			route.fulfill({ contentType: 'application/wasm', body: readFileSync(wasm) })
		);
	const origin = `http://127.0.0.1:${port}`;
	await page.goto(`${origin}/acopf.html`);
	await page.waitForFunction(() => typeof window.checkAcScenario === 'function');
	const result = await page.evaluate(({ text, url }) => window.checkAcScenario(text, url), {
		text: CASE3_PLANNING,
		url: `${origin}/scenario-test.wasm`
	});
	expect(result.baseline).toEqual(result.repeated);
	expect(result.edited.fully_served).toBe(true);
	expect(result.edited.generation_cost_per_hour!).toBeGreaterThan(
		result.baseline.generation_cost_per_hour!
	);
	expect(result.edited.generation_cost_per_hour).toBeCloseTo(result.applied.objective!, 7);
	expect(result.edited).toEqual(result.reopened);
	expect(result.edited.generation_cost_per_hour).toBeCloseTo(
		result.exchanged.generation_cost_per_hour!,
		6
	);
	expect(result.edited.lmp_stddev).toBeCloseTo(result.exchanged.lmp_stddev!, 6);
	const prices = (result.applied.lmp ?? []).map((row) => row.value);
	const mean = prices.reduce((sum, price) => sum + price, 0) / prices.length;
	expect(result.edited.price_count).toBe(prices.length);
	expect(result.edited.lmp_stddev).toBeCloseTo(
		Math.sqrt(prices.reduce((sum, price) => sum + (price - mean) ** 2, 0) / prices.length),
		8
	);
	expect(result.diagnosis.qualification).toBe('feasible_point');
	expect(result.diagnosis.requested_mw).toBeCloseTo(590);
	expect(result.diagnosis.unserved_mw).toBeGreaterThan(70);
	expect(result.diagnosis.buses.map((b) => b.bus)).toContain(2);
	expect(result.diagnosis.lower_bound_mw).toBeUndefined();
});

// Opt in with a checksum-keyed independent oracle, as acopf_benchmark does.
// Large external datasets remain outside ordinary CI and the repository.
const corpus = process.env.TELLEGEN_ACOPF_CORPUS;
const referencePath = process.env.TELLEGEN_ACOPF_REFERENCE;
for (const name of (
	process.env.TELLEGEN_ACOPF_CASES ??
	'pglib_opf_case14_ieee,pglib_opf_case30_ieee,pglib_opf_case300_ieee'
).split(',')) {
	test(`released POUNCE artifact agrees with the independent oracle: ${name}`, async ({
		page,
		request
	}, testInfo) => {
		test.skip(!corpus || !referencePath, 'requires external cases and checksum-keyed oracle');
		test.setTimeout(600_000);
		const bytes = readFileSync(join(corpus!, `${name}.m`));
		const inputHash = createHash('sha256').update(bytes).digest('hex');
		const reference = JSON.parse(readFileSync(referencePath!, 'utf8')) as {
			provenance: string;
			objectives: Record<string, number>;
		};
		expect(reference.provenance.trim()).not.toBe('');
		const objective = reference.objectives[inputHash];
		expect(Number.isFinite(objective), `missing independent reference for ${inputHash}`).toBe(true);
		const previewPort = Number(process.env.TELLEGEN_PREVIEW_PORT ?? 4173);
		const port = Number(process.env.TELLEGEN_MC_PREVIEW_PORT ?? previewPort + 1);
		const wasmUrl = `http://127.0.0.1:${previewPort}/experimental-acopf/tellegen_acopf_wasi.wasm`;
		const manifestResponse = await request.get(
			wasmUrl.replace('tellegen_acopf_wasi.wasm', 'POUNCE-SOURCE.json')
		);
		expect(manifestResponse.ok()).toBe(true);
		const artifact = await manifestResponse.json();
		const served = await request.get(wasmUrl);
		expect(served.ok()).toBe(true);
		expect(
			createHash('sha256')
				.update(await served.body())
				.digest('hex')
		).toBe(artifact.artifact_sha256);
		const workers: { closed: boolean }[] = [];
		page.on('worker', (worker) => {
			if (!worker.url().includes('acopf-worker')) return;
			const state = { closed: false };
			workers.push(state);
			worker.on('close', () => {
				state.closed = true;
			});
		});
		await page.goto(`http://127.0.0.1:${port}/acopf.html`);
		await page.waitForFunction(() => typeof window.solveAcOpfCase === 'function');
		const started = Date.now();
		const response = await page.evaluate(({ text, url }) => window.solveAcOpfCase(text, url), {
			text: bytes.toString('utf8'),
			url: wasmUrl
		});
		const elapsedMs = Date.now() - started;
		expect(response.formulation).toBe('acopf');
		expect(response.status).toBe('feasible');
		expect(
			Math.abs(response.objective! - objective) / Math.max(1, Math.abs(objective))
		).toBeLessThan(1e-4);
		const iterations = response.iterations;
		if (!iterations || Array.isArray(iterations) || !('nlp_iterations' in iterations))
			throw new Error('missing nonlinear solve diagnostics');
		// Physical mismatch is now MW/MVAr; the oracle cases use a 100 MVA base.
		expect(iterations.primal_residual).toBeLessThan(1e-4);
		expect(iterations.residuals?.active_balance_mw).toBeLessThan(1e-4);
		expect(iterations.residuals?.reactive_balance_mvar).toBeLessThan(1e-4);
		expect(iterations.residuals?.objective_relative_error).toBeLessThan(1e-6);
		expect(iterations.base_restoration_calls).toBeGreaterThanOrEqual(0);
		expect(iterations.base_solver_status).toBeTruthy();
		expect(iterations.total_nlp_iterations).toBeGreaterThanOrEqual(iterations.nlp_iterations);
		expect(iterations.restoration_calls).toBeGreaterThanOrEqual(0);
		// One worker ran the solve and is kept for the next.
		expect(workers.length).toBe(1);
		expect(workers[0].closed).toBe(false);
		await testInfo.attach(`${name}.json`, {
			body: JSON.stringify({
				inputHash,
				artifact,
				provenance: reference.provenance,
				objective,
				elapsedMs,
				response
			}),
			contentType: 'application/json'
		});
	});
}
