import type { Page } from '@playwright/test';
import { expect, test } from './fixtures/page-errors.js';
import { CASE3_COORDS, CASE3_PLANNING } from './fixtures/planning-case.js';

function source(name: string, text: string) {
	return { name, mimeType: 'text/plain', buffer: Buffer.from(text) };
}

async function open(page: Page, width: number) {
	await page.setViewportSize({ width, height: 800 });
	await page.context().route(/^https?:\/\/(?!127\.0\.0\.1:)/, (r) => r.abort());
	await page.route('**/api/compute', (r) => r.fulfill({ json: { enabled: false } }));
	await page.route('**/api/cases', (r) => r.fulfill({ json: [] }));
	await page.goto('/');
	await expect(page.getByRole('button', { name: 'Choose files' })).toBeEnabled();
	await page
		.locator('header input[type=file]')
		.setInputFiles([source('triangle.csv', CASE3_COORDS), source('triangle.m', CASE3_PLANNING)]);
	await expect(page.locator('.solvecard')).toHaveAttribute('data-calculation', 'dcopf', {
		timeout: 60_000
	});
}

// Each control and the key are on the page once, wherever the layout puts them.
async function once(page: Page) {
	await expect(page.getByRole('button', { name: 'File', exact: true })).toHaveCount(1);
	await expect(page.getByRole('combobox', { name: 'Calculation' })).toHaveCount(1);
	await expect(page.getByRole('button', { name: 'Show diagram', exact: true })).toHaveCount(1);
	await expect(page.getByRole('combobox', { name: 'Bus lookup' })).toHaveCount(1);
	await expect(page.getByText('Below 90%')).toHaveCount(1);
}

test('a wide window has the network controls in the header and the key on the map', async ({
	page
}) => {
	await open(page, 1440);
	await once(page);
	const tools = page.locator('header').getByRole('group', { name: 'Network' });
	const panel = page.getByRole('complementary', { name: 'Network', exact: true });
	const key = page.getByRole('complementary', { name: 'Map key' });
	await expect(tools.getByRole('button', { name: 'File', exact: true })).toBeVisible();
	await expect(tools.getByRole('button', { name: 'Show diagram', exact: true })).toBeVisible();
	await expect(page.locator('header').getByRole('combobox', { name: 'Bus lookup' })).toBeVisible();
	await expect(key.getByText('Below 90%')).toBeVisible();
	await expect(panel.getByText('Below 90%')).toHaveCount(0);

	// The key folds away and comes back.
	const fold = key.getByRole('button', { name: 'Key', exact: true });
	await fold.click();
	await expect(fold).toHaveAttribute('aria-expanded', 'false');
	await expect(key.getByText('Below 90%')).toHaveCount(0);
	await fold.click();
	await expect(key.getByText('Below 90%')).toBeVisible();

	// The File menu opens from the keyboard and Escape returns focus to it.
	const file = tools.getByRole('button', { name: 'File', exact: true });
	await file.focus();
	await page.keyboard.press('Enter');
	await expect(page.getByRole('button', { name: 'Save case', exact: true })).toBeVisible();
	await page.keyboard.press('Escape');
	await expect(page.getByRole('button', { name: 'Save case', exact: true })).toBeHidden();
	await expect(file).toBeFocused();

	// The header's calculation solves the case.
	await tools.getByRole('combobox', { name: 'Calculation' }).selectOption('acpf');
	await expect(page.locator('.solvecard')).toHaveAttribute('data-calculation', 'acpf', {
		timeout: 60_000
	});

	// The diagram has its own key, so the map's leaves the page.
	await tools.getByRole('button', { name: 'Show diagram', exact: true }).click();
	await expect(tools.getByRole('button', { name: 'Show map', exact: true })).toBeVisible();
	await expect(key).toHaveCount(0);
});

test('a mid-width window has the controls in the header and the key in the panel', async ({
	page
}) => {
	await open(page, 1280);
	await once(page);
	const tools = page.locator('header').getByRole('group', { name: 'Network' });
	const panel = page.getByRole('complementary', { name: 'Network', exact: true });
	await expect(tools.getByRole('combobox', { name: 'Calculation' })).toBeVisible();
	await expect(page.getByRole('complementary', { name: 'Map key' })).toHaveCount(0);
	await expect(panel.getByText('Below 90%')).toBeVisible();

	// Beside the controls the bar has no room for Docs: the Menu has it.
	const header = page.locator('header');
	const menu = header.getByRole('button', { name: 'Menu', exact: true });
	await expect(header.getByRole('button', { name: /^Commands/ })).toBeVisible();
	await expect(header.getByRole('link', { name: 'Docs', exact: true })).toBeHidden();
	await menu.click();
	await expect(page.getByRole('menuitem', { name: 'Docs', exact: true })).toBeVisible();
	await page.keyboard.press('Escape');

	// At the narrowest width that has the controls, the bar ends inside the window.
	await page.setViewportSize({ width: 1180, height: 800 });
	await expect(tools.getByRole('combobox', { name: 'Calculation' })).toBeVisible();
	const box = await menu.boundingBox();
	expect(box!.x + box!.width).toBeLessThanOrEqual(1180);
});

test('a narrow window keeps the controls and the key in the Network panel', async ({ page }) => {
	await open(page, 1100);
	await once(page);
	const panel = page.getByRole('complementary', { name: 'Network', exact: true });
	await expect(page.locator('header').getByRole('group', { name: 'Network' })).toHaveCount(0);
	await expect(page.getByRole('complementary', { name: 'Map key' })).toHaveCount(0);
	await expect(panel.getByRole('button', { name: 'File', exact: true })).toBeVisible();
	await expect(panel.getByRole('combobox', { name: 'Calculation' })).toBeVisible();
	await expect(panel.getByRole('button', { name: 'Show diagram', exact: true })).toBeVisible();
	await expect(panel.getByRole('combobox', { name: 'Bus lookup' })).toBeVisible();
	await expect(panel.getByText('Below 90%')).toBeVisible();
});
