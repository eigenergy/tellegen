import type { Page } from '@playwright/test';
import { expect, test } from './fixtures/page-errors.js';
import { openMenu, showNetwork } from './fixtures/chrome.js';
import { CASE3_COORDS, CASE3_PLANNING } from './fixtures/planning-case.js';

async function openTriangle(page: Page) {
	await page.addInitScript(() => localStorage.setItem('tellegen.externalMaps.disabled', '1'));
	await page.context().route(/^https?:\/\/(?!127\.0\.0\.1:)/, (r) => r.abort());
	await page.route('**/api/compute', (r) => r.fulfill({ json: { enabled: false } }));
	await page.route('**/api/cases', (r) => r.fulfill({ json: [] }));
	await page.goto('/');
	await expect(page.getByRole('button', { name: 'Choose files' })).toBeEnabled();
	const source = (name: string, text: string) => ({
		name,
		mimeType: 'text/plain',
		buffer: Buffer.from(text)
	});
	await page
		.locator('header input[type=file]')
		.setInputFiles([source('triangle.csv', CASE3_COORDS), source('triangle.m', CASE3_PLANNING)]);
	await expect(page.locator('.solvecard')).toHaveAttribute('data-calculation', 'dcopf', {
		timeout: 60_000
	});
}

async function palette(page: Page, query: string) {
	await page.keyboard.press('ControlOrMeta+k');
	const dialog = page.getByRole('dialog', { name: 'Command palette' });
	await dialog.getByRole('combobox').fill(query);
	return dialog;
}

test('a saved study covers the editable network in menus and the palette', async ({ page }) => {
	await openTriangle(page);
	const file = await openMenu(page, 'File');
	await expect(file.getByRole('menuitem', { name: 'Save solution' })).toBeEnabled();
	await page.keyboard.press('Escape');
	const live = await palette(page, 'run dc opf');
	await expect(live.getByRole('option', { name: 'Run DC OPF' })).toHaveCount(1);
	await page.keyboard.press('Escape');
	await page.getByRole('button', { name: 'Saved studies', exact: true }).click();
	await page.getByRole('button', { name: 'Save study', exact: true }).click();
	await expect(page.getByText('1 saved state', { exact: true })).toBeVisible({ timeout: 60_000 });
	await page.getByRole('button', { name: 'Show on map', exact: true }).click();
	await showNetwork(page);
	await expect(page.locator('header .case-detail')).toHaveText('Saved study');
	const saved = await openMenu(page, 'File');
	await expect(saved.getByRole('menuitem', { name: 'Save case' })).toBeDisabled();
	await expect(saved.getByRole('menuitem', { name: 'Export as' })).toBeDisabled();
	await expect(saved.getByRole('menuitem', { name: 'Save solution' })).toHaveCount(0);
	await expect(saved.getByRole('menuitem', { name: 'Remove case' })).toHaveCount(0);
	await page.keyboard.press('Escape');
	const calc = await openMenu(page, 'Calculation');
	await expect(calc.getByRole('menuitemradio')).toHaveCount(0);
	await page.keyboard.press('Escape');
	const edit = await openMenu(page, 'Edit');
	await expect(edit.getByRole('menuitem', { name: 'Reset all edits' })).toBeDisabled();
	await page.keyboard.press('Escape');
	for (const width of [1280, 390]) {
		await page.setViewportSize({ width, height: 800 });
		const dialog = await palette(page, 'run');
		await expect(
			dialog.getByRole('option', { name: /^Run (AC|DC|relaxed AC|power flow)/i })
		).toHaveCount(0);
		await dialog.getByRole('combobox').fill('fit');
		await expect(dialog.getByRole('option', { name: 'Fit network to view' })).toHaveCount(1);
		await dialog.getByRole('combobox').fill('switch to');
		await expect(dialog.getByRole('option', { name: /Switch to case3test/ })).toBeVisible();
		await page.keyboard.press('Escape');
	}
});

test('menu and palette Fit use the visible drawing after repeated camera moves', async ({
	page
}) => {
	await page.emulateMedia({ reducedMotion: 'reduce' });
	await openTriangle(page);
	await page.getByRole('button', { name: 'Show diagram', exact: true }).click();
	const drawing = page.getByRole('application', { name: 'Single-line diagram' });
	await expect(drawing).toHaveAttribute('data-renderer-ready', 'true', { timeout: 30_000 });
	await drawing.press('f');
	const initial = await drawing.getAttribute('data-diagram-camera');
	expect(initial).toBeTruthy();
	for (const action of ['menu', 'palette']) {
		await drawing.press('+');
		await drawing.press('ArrowRight');
		await expect(drawing).not.toHaveAttribute('data-diagram-camera', initial!);
		if (action === 'menu') {
			const menu = await openMenu(page, 'View');
			await menu.getByRole('menuitem', { name: 'Fit network to view' }).click();
		} else {
			const dialog = await palette(page, 'fit network');
			await dialog.getByRole('option', { name: 'Fit network to view' }).click();
		}
		await expect(drawing).toHaveAttribute('data-diagram-camera', initial!);
	}
});
