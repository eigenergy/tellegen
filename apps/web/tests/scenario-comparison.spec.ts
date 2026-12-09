import { readFile } from 'node:fs/promises';
import { expect, test } from './fixtures/page-errors.js';
import {
	CASE3_COORDS,
	CASE3_PLANNING,
	callTool,
	installWebMcpHarness
} from './fixtures/planning-case.js';

test('compare two sites, apply and undo one, and reopen selected results', async ({ page }) => {
	await installWebMcpHarness(page);
	await page.route('**/api/cases', (route) => route.fulfill({ json: [] }));
	await page.goto('/');
	await expect(page.getByText('No cases', { exact: true })).toBeVisible();
	await page
		.locator('input[type=file]')
		.first()
		.setInputFiles([
			{ name: 'case3.m', mimeType: 'text/plain', buffer: Buffer.from(CASE3_PLANNING) },
			{ name: 'case3-coords.csv', mimeType: 'text/csv', buffer: Buffer.from(CASE3_COORDS) }
		]);
	await expect(page.locator('.solvecard')).toHaveAttribute('data-calculation', 'dcopf');
	const revision = async () => {
		const result = await callTool(page, 'inspect_case', {});
		expect(result.ok).toBe(true);
		if (!result.ok) throw new Error(result.error.message);
		expect(typeof result.data.revision).toBe('string');
		return result.data.revision;
	};
	const initial = await revision();
	await page.getByRole('button', { name: 'Compare scenarios', exact: true }).click();
	const panel = page.locator('[data-panel=comparisons]');
	await panel.getByLabel('Bus IDs, separated by commas').fill('1, 2');
	await panel.getByLabel('Change (MW)', { exact: true }).fill('10');
	await panel.getByRole('button', { name: 'Run comparison' }).click();
	await expect(panel.getByRole('status').filter({ hasText: '2 of 2 evaluated' })).toBeVisible();
	expect(await revision()).toBe(initial);
	const sites = panel.locator('article');
	await expect(sites).toHaveCount(2);
	await expect(sites.first()).toContainText('case cost units/h generation cost');
	const first = sites.first();
	await first.getByRole('checkbox').check();
	await first.getByRole('button', { name: /^Apply/ }).click();
	await expect(panel.getByRole('button', { name: 'Undo applied scenario' })).toBeVisible();
	expect(await revision()).not.toBe(initial);
	await panel.getByRole('button', { name: 'Undo applied scenario' }).click();
	await expect(panel.getByText('Restored the previous live case.')).toBeVisible();
	await panel.getByLabel('Analysis name').fill('Two candidate sites');
	await panel.getByRole('button', { name: 'Save analysis' }).click();
	await expect(panel.getByText('Saved in Saved analyses.')).toBeVisible();

	await page.reload();
	await page.getByRole('button', { name: 'Saved analyses', exact: true }).click();
	const saved = page.locator('[data-panel=studies]');
	await saved
		.getByRole('combobox', { name: 'Saved analysis', exact: true })
		.selectOption({ label: 'Two candidate sites, comparison' });
	await expect(saved.getByRole('heading', { name: 'Two candidate sites' })).toBeVisible();
	await expect(saved.locator('article')).toHaveCount(1);
	await expect(saved.locator('article')).toContainText('3 of 3 bus prices available');
	await expect(saved.locator('article')).toContainText(
		'case cost units/MWh LMP standard deviation'
	);
	await saved.getByText('Analysis record', { exact: true }).click();
	await expect(
		saved.getByRole('list', { name: 'Analysis history' }).getByRole('listitem')
	).toHaveText([
		/Comparison started/,
		/Comparison complete/,
		/Scenario applied/,
		/Application undone/
	]);
	const exported = page.waitForEvent('download');
	await saved.getByRole('button', { name: 'Export network', exact: true }).click();
	const file = await exported;
	expect(file.suggestedFilename()).toMatch(/\.pio\.json$/);
	const network = JSON.parse(await readFile((await file.path())!, 'utf8'));
	expect(network.schema).toBe('pio-ir');
	const data = network.value.data.network ?? network.value.data;
	expect(data.loads.reduce((mw: number, load: { p: number }) => mw + load.p, 0)).toBeCloseTo(
		100,
		5
	);
});

test('the failed live solve reports ten MW unserved on demand', async ({ page }) => {
	await page.route('**/api/cases', (route) => route.fulfill({ json: [] }));
	await page.goto('/');
	await expect(page.getByText('No cases', { exact: true })).toBeVisible();
	const limited = CASE3_PLANNING.replace('250 10 0 0', '40 10 0 0').replace(
		'270 10 0 0',
		'40 10 0 0'
	);
	await page
		.locator('input[type=file]')
		.first()
		.setInputFiles([
			{ name: 'capacity-shortfall.m', mimeType: 'text/plain', buffer: Buffer.from(limited) },
			{ name: 'case3-coords.csv', mimeType: 'text/csv', buffer: Buffer.from(CASE3_COORDS) }
		]);
	const solver = page.getByRole('region', { name: 'Solver', exact: true });
	await solver.getByRole('button', { name: 'Diagnose failure' }).click();
	const diagnosis = solver.getByRole('region', { name: 'Load service diagnosis' });
	await expect(diagnosis).toContainText('10 MW unserved');
	await expect(diagnosis).toContainText('80 of 90 MW served');
	await expect(diagnosis).toContainText('Certified minimum');
	await expect(solver.locator('.verdict')).not.toHaveText('Optimal');
});
