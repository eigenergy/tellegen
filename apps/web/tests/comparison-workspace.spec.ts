import type { Page } from '@playwright/test';
import { expect, test } from './fixtures/page-errors.js';
import { CASE3_COORDS, CASE3_PLANNING } from './fixtures/planning-case.js';
import { nextControlKey, openCaseMenu, showNetwork } from './fixtures/chrome.js';
import { runCalculation } from './fixtures/calculation.js';

async function addCase(page: Page, name: string, data = CASE3_PLANNING) {
	await page.locator('header input[type=file]').setInputFiles([
		{
			name: name + '.m',
			mimeType: 'text/plain',
			buffer: Buffer.from(data.replace('case3test', name))
		},
		{ name: name + '.csv', mimeType: 'text/csv', buffer: Buffer.from(CASE3_COORDS) }
	]);
	await expect(page.locator('.solvecard')).toHaveAttribute('data-calculation', 'dcopf');
}

async function compare(page: Page) {
	const tab = page.getByRole('button', { name: 'Compare scenarios', exact: true });
	if ((await tab.getAttribute('aria-pressed')) !== 'true') await tab.click();
	const panel = page.locator('[data-panel=comparisons]');
	await expect(panel).toBeVisible();
	return panel;
}

test.beforeEach(async ({ page }) => {
	await page.route('**/api/cases', (route) => route.fulfill({ json: [] }));
	await page.goto('/');
	await expect(page.getByRole('button', { name: 'Choose files' })).toBeEnabled();
	await addCase(page, 'north');
});

test('mapped selection, loading changes and labels track the chosen alternatives', async ({
	page
}) => {
	const search = page.getByRole('combobox', { name: 'Bus lookup' });
	await search.fill('2');
	await search.press('Enter');
	await expect(page.locator('.selected-bus-cue')).toBeVisible();
	const panel = await compare(page);
	await panel.getByRole('button', { name: 'Add selected Bus 2' }).click();
	await expect(panel.getByRole('checkbox', { name: 'Bus 2' })).toBeChecked();
	await panel.getByRole('checkbox', { name: 'Bus 1' }).check();
	await panel.getByRole('checkbox', { name: 'Bus 3' }).check();
	await panel.getByText('Ranking and settings', { exact: false }).click();
	await panel.getByLabel('Rank by').selectOption('max_loading');
	await panel.getByRole('button', { name: 'Run comparison' }).click();
	await expect(panel.getByRole('heading', { name: 'Comparison results' })).toBeFocused();
	await expect(panel.getByText(/3 of 3 evaluated/)).toBeVisible();
	const table = panel.getByRole('table');
	const first = table.getByLabel('First alternative');
	const second = table.getByLabel('Second alternative');
	const loading = table.getByRole('row').filter({ hasText: 'Peak line loading' }).getByRole('cell');
	await expect(loading.first()).toHaveText('83.62');
	await expect(loading.nth(1)).toContainText('pp');
	const before = await loading.allTextContents();
	const a = await first.inputValue();
	const b = await second.inputValue();
	await first.selectOption(b);
	await expect(first).toHaveValue(b);
	await expect(second).toHaveValue(a);
	expect(await loading.allTextContents()).toEqual([before[0], before[2], before[1]]);
	await panel.getByRole('button', { name: 'Edit comparison' }).click();
	await expect(panel.getByRole('checkbox', { checked: true })).toHaveCount(3);
	await expect(panel.getByLabel('Rank by')).toHaveValue('max_loading');
});

test('each named alternative carries its own changes, units and equipment', async ({ page }) => {
	const panel = await compare(page);
	await panel.getByRole('button', { name: 'Build scenarios' }).click();
	const a = panel.getByRole('group', { name: 'Plan A', exact: true });
	const b = panel.getByRole('group', { name: 'Plan B', exact: true });
	await a.getByText('Choose a bus').click();
	await a.getByRole('radio', { name: 'Bus 2' }).check();
	await a.getByRole('button', { name: 'Add change' }).click();
	await a.getByRole('combobox', { name: 'Equipment', exact: true }).last().selectOption('branch');
	await a.getByText('Choose a line').click();
	await a.getByRole('searchbox', { name: 'Search lines' }).fill('2 to 3');
	await a.getByRole('radio', { name: 'Line 3, 2 to 3' }).check();
	await a.getByLabel('Change (MW)').last().fill('15');
	await b.getByText('Choose a bus').click();
	await b.getByRole('radio', { name: 'Bus 1' }).check();
	await panel.getByRole('button', { name: 'Run comparison' }).click();
	await expect(panel.getByText(/2 of 2 evaluated/)).toBeVisible();
	const table = panel.getByRole('table');
	await table.getByLabel('First alternative').selectOption('Plan A');
	const change = table.getByRole('row').filter({ hasText: 'Change' }).getByRole('cell');
	await expect(change.nth(1)).toContainText('+10 MW demand at bus:2');
	await expect(change.nth(1)).toContainText('+15 MW rating at 2-3');
	await expect(change.nth(2)).toHaveText('+10 MW demand at bus:1');
	await expect(panel.locator('article').first()).toContainText('% peak loading');
});

test('an unfinished plan belongs to the exact live case revision', async ({ page }) => {
	const panel = await compare(page);
	const delta = panel.getByLabel('Change (MW)', { exact: true });
	await delta.fill('17');
	await panel.getByRole('checkbox', { name: 'Bus 3' }).check();
	await showNetwork(page);
	await addCase(page, 'south');
	await expect(page.locator('.case-chip.local')).toHaveCount(2);
	await compare(page);
	await expect(delta).toHaveValue('10');
	await expect(panel.getByRole('checkbox', { name: 'Bus 3' })).not.toBeChecked();
	const switchTo = async (index: number) => {
		const menu = await openCaseMenu(page);
		await menu.locator('.case-chip.local .case-activate').nth(index).click();
		await compare(page);
	};
	await switchTo(0);
	await expect(delta).toHaveValue('17');
	await expect(panel.getByRole('checkbox', { name: 'Bus 3' })).toBeChecked();
	await expect(panel.getByRole('table')).toHaveCount(0);
	await panel.getByRole('button', { name: 'Run comparison' }).click();
	await expect(panel.getByText(/1 of 1 evaluated/)).toBeVisible();
	await panel.locator('article').getByRole('checkbox').check();
	await panel.getByLabel('Comparison name').fill('North options');
	await switchTo(1);
	await expect(panel.getByRole('table')).toHaveCount(0);
	await expect(panel.getByLabel('Comparison name')).toHaveCount(0);
	await switchTo(0);
	await expect(panel.getByRole('table')).toBeVisible();
	await expect(panel.getByLabel('Comparison name')).toHaveValue('North options');
	await expect(panel.locator('article').getByRole('checkbox')).toBeChecked();
	await showNetwork(page);
	await runCalculation(page, 'acpf');
	await expect(page.locator('.solvecard')).toHaveAttribute('data-calculation', 'acpf');
	await switchTo(1);
	await switchTo(0);
	await expect(panel.getByRole('table')).toHaveCount(0);
	await expect(delta).toHaveValue('10');
	await expect(panel.getByRole('checkbox', { name: 'Bus 3' })).not.toBeChecked();
	await expect(
		panel.getByRole('combobox', { name: 'Equipment', exact: true }).locator('option[value=branch]')
	).toHaveCount(0);
});

for (const width of [1024, 390]) {
	test('keyboard reaches all three rows at ' + width + ' pixels', async ({ page, browserName }) => {
		const next = nextControlKey(browserName);
		await page.setViewportSize({ width, height: width === 390 ? 844 : 700 });
		const panel = await compare(page);
		await panel.getByRole('searchbox').focus();
		for (const id of [1, 2, 3]) {
			await page.keyboard.press(next);
			const site = panel.getByRole('checkbox', { name: 'Bus ' + id });
			await expect(site).toBeFocused();
			await expect(site).toBeInViewport();
			await page.keyboard.press('Space');
		}
		await panel.getByRole('button', { name: 'Run comparison' }).click();
		await expect(panel.getByText(/3 of 3 evaluated/)).toBeVisible();
		const rows = panel.locator('article');
		await rows.first().getByRole('checkbox').focus();
		for (let i = 0; i < 2; i++) {
			await page.keyboard.press(next);
			await page.keyboard.press(next);
			await page.keyboard.press(next);
		}
		const third = rows.last().getByRole('checkbox');
		await expect(third).toBeFocused();
		await expect(third).toBeInViewport();
		await page.keyboard.press('Space');
		await expect(third).toBeChecked();
		expect(await panel.evaluate((node) => node.scrollWidth <= node.clientWidth + 1)).toBe(true);
	});
}

test('exact IDs precede partial matches even on later equipment pages', async ({ page }) => {
	const ids = [20, 21, 22, 23, 24, 25];
	const extended = CASE3_PLANNING.replace(
		'mpc.bus = [',
		'mpc.bus = [\n' + ids.map((id) => id + ' 1 0 0 0 0 1 1 0 230 1 1.1 0.9;').join('\n')
	).replace(
		'mpc.branch = [',
		'mpc.branch = [\n' +
			ids.map((id) => '2 ' + id + ' 0.01 0.1 0 250 250 250 0 0 1 -360 360;').join('\n')
	);
	await addCase(page, 'extended', extended);
	await expect(page.locator('.case-chip.local')).toHaveCount(2);
	const panel = await compare(page);
	const search = panel.getByRole('searchbox');
	await search.fill('bus:2');
	await expect(panel.getByRole('checkbox').first()).toHaveAccessibleName('Bus 2');
	await search.press('Enter');
	await expect(panel.getByRole('checkbox').first()).toBeChecked();
	await panel.getByRole('button', { name: 'Next sites' }).click();
	await panel.getByRole('checkbox', { name: 'Bus 25', exact: true }).check();
	await panel.getByRole('button', { name: 'Show selected' }).click();
	await expect(panel.getByRole('checkbox', { checked: true })).toHaveCount(2);
	await panel.getByRole('button', { name: 'Run comparison' }).click();
	await expect(panel.getByText(/2 of 2 evaluated/)).toBeVisible();
	await expect(panel.getByRole('checkbox', { name: 'bus:25', exact: true })).toBeVisible();
});
