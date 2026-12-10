import { readFile } from 'node:fs/promises';
import { expect, test } from './fixtures/page-errors.js';
import { runCalculation } from './fixtures/calculation.js';
import {
	CASE3_COORDS,
	CASE3_PLANNING,
	callTool,
	congestCase,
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

test('saved selections survive paging and reset when WebMCP starts a new comparison', async ({
	page
}) => {
	await installWebMcpHarness(page);
	const { caseId, revision } = await congestCase(page);
	const compare = async (names: string[]) => {
		const result = await callTool(page, 'compare_scenarios', {
			case_id: caseId,
			expected_revision: revision,
			spec: { scenarios: names.map((id) => ({ id, demand: [{ bus_id: '2', delta_mw: 1 }] })) }
		});
		expect(result.ok).toBe(true);
	};
	await page.getByRole('button', { name: 'Compare scenarios', exact: true }).click();
	const panel = page.locator('[data-panel=comparisons]');
	const names = Array.from({ length: 11 }, (_, i) => 'Site ' + String(i + 1).padStart(2, '0'));
	await compare(names);
	await expect(panel.getByText(/11 of 11 evaluated/)).toBeVisible();
	await panel.getByRole('checkbox', { name: 'Site 01' }).check();
	await panel.getByRole('button', { name: 'Next results' }).click();
	await panel.getByRole('checkbox', { name: 'Site 11' }).check();
	await panel.getByLabel('Analysis name').fill('Sites on two pages');
	await panel.getByRole('button', { name: 'Save analysis' }).click();
	await expect(panel.getByText('Saved in Saved analyses.')).toBeVisible();
	await compare(['Only site']);
	await expect(panel.getByRole('checkbox', { name: 'Only site' })).not.toBeChecked();
	await expect(panel.getByRole('button', { name: 'Save analysis' })).toBeDisabled();
	const edit = await callTool(page, 'update_case', {
		case_id: caseId,
		expected_revision: revision,
		mode: 'increment',
		demand: [{ bus_id: '1', delta_mw: 1 }]
	});
	expect(edit.ok).toBe(true);
	await expect(panel.getByRole('button', { name: 'Apply Only site' })).toBeDisabled();
	await page.getByRole('button', { name: 'Saved analyses', exact: true }).click();
	const saved = page.locator('[data-panel=studies]');
	await saved
		.getByRole('combobox', { name: 'Saved analysis', exact: true })
		.selectOption({ label: 'Sites on two pages, comparison' });
	await expect(saved.locator('article h4')).toHaveText(['Site 01', 'Site 11']);
});

test('comparison results explain price limits and offer diagnostics for failed trials', async ({
	page
}) => {
	await installWebMcpHarness(page);
	const { caseId, revision } = await congestCase(page);
	await page.getByRole('button', { name: 'Compare scenarios', exact: true }).click();
	const panel = page.locator('[data-panel=comparisons]');
	await expect(panel.getByLabel('Rank by').locator('option[value=min_voltage]')).toHaveCount(0);
	await panel.getByLabel('Bus IDs, separated by commas').fill('2');
	await panel.getByLabel('Change (MW)', { exact: true }).fill('1');
	await panel.getByLabel('Limit network-wide price dispersion').check();
	await panel.getByLabel('Maximum increase in LMP standard deviation (%)').fill('-100');
	await panel.getByRole('button', { name: 'Run comparison' }).click();
	await expect(panel.getByText('Price dispersion exceeds the limit.')).toBeVisible();
	const run = await callTool(page, 'compare_scenarios', {
		case_id: caseId,
		expected_revision: revision,
		spec: {
			scenarios: [
				{ id: 'Unknown bus', demand: [{ bus_id: 'missing', delta_mw: 10 }] },
				{ id: 'Shortfall', demand: [{ bus_id: '2', delta_mw: 1000 }] }
			]
		}
	});
	expect(run.ok).toBe(true);
	await expect(panel.getByText(/2 of 2 evaluated/)).toBeVisible();
	await expect(
		panel
			.locator('article')
			.filter({ hasText: 'Unknown bus' })
			.getByRole('button', { name: 'Diagnose failure' })
	).toHaveCount(0);
	await expect(
		panel
			.locator('article')
			.filter({ hasText: 'Shortfall' })
			.getByRole('button', { name: 'Diagnose failure' })
	).toBeVisible();
	const downloaded = page.waitForEvent('download');
	await panel.getByRole('button', { name: 'Download diagnostics' }).click();
	const file = await downloaded;
	const { comparison } = JSON.parse(await readFile((await file.path())!, 'utf8'));
	expect(comparison.failures.map((row: { scenario_id: string }) => row.scenario_id).sort()).toEqual(
		['Shortfall', 'Unknown bus']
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

test('a solved scenario with a disconnected load is excluded and offers a diagnosis', async ({
	page
}) => {
	await installWebMcpHarness(page);
	await page.route('**/api/cases', (route) => route.fulfill({ json: [] }));
	await page.goto('/');
	await expect(page.getByText('No cases', { exact: true })).toBeVisible();
	const island = CASE3_PLANNING.replace(
		'mpc.bus = [',
		'mpc.bus = [\n 4 1 10 1 0 0 1 1 0 230 1 1.1 0.9;\n 5 1 0 0 0 0 1 1 0 230 1 1.1 0.9;'
	).replace('mpc.branch = [', 'mpc.branch = [\n 4 5 0.01 0.1 0 250 250 250 0 0 1 -360 360;');
	await page
		.locator('input[type=file]')
		.first()
		.setInputFiles([
			{ name: 'disconnected.m', mimeType: 'text/plain', buffer: Buffer.from(island) },
			{
				name: 'disconnected-coords.csv',
				mimeType: 'text/csv',
				buffer: Buffer.from(CASE3_COORDS + '4,34.2,-81.0\n5,34.3,-81.1\n')
			}
		]);
	await runCalculation(page, 'acpf');
	await expect(page.locator('.solvecard')).toHaveAttribute('data-calculation', 'acpf');
	await page.getByRole('button', { name: 'Compare scenarios', exact: true }).click();
	const panel = page.locator('[data-panel=comparisons]');
	await panel.getByLabel('Bus IDs, separated by commas').fill('2');
	await panel.getByLabel('Change (MW)', { exact: true }).fill('1');
	await panel.getByRole('button', { name: 'Run comparison' }).click();
	const row = panel.locator('article');
	await expect(row).toContainText('Some demand was unserved.');
	await expect(row.getByRole('button', { name: 'Diagnose failure' })).toBeVisible();
	await expect(panel.getByRole('button', { name: 'Download diagnostics' })).toBeVisible();
});
