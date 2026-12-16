import { mockDataRoutes } from './fixtures/backend-case.js';
import { stubCredit } from './fixtures/basemap.js';
import type { Locator } from '@playwright/test';
import { expect, test } from './fixtures/page-errors.js';

async function box(locator: Locator) {
	const value = await locator.boundingBox();
	if (!value) throw new Error('Expected a visible panel');
	return value;
}

test('panels float, resize, persist, redock and reset without leaving the viewport', async ({
	page
}) => {
	await page.route('**/api/cases', (route) => route.fulfill({ json: [] }));
	await page.goto('/?case=default');
	await expect(page.getByText('No cases', { exact: true })).toBeVisible();
	await page.getByRole('button', { name: 'Agent', exact: true }).click();
	const panel = page.locator('[data-panel="agent"]');
	// Docked panels share the tab strip; a panel floats from its options menu.
	await expect(page.locator('[data-panel-dock="left"] [data-panel="agent"]')).toBeVisible();
	await page.getByRole('button', { name: 'Agent panel options' }).click();
	await page.getByRole('button', { name: 'Float over the map', exact: true }).click();
	await expect(panel).toHaveClass(/floating/);
	const handle = page.getByRole('button', { name: 'Move Agent panel', exact: true });
	const start = await box(handle);
	await page.mouse.move(start.x + 30, start.y + 10);
	await page.mouse.down();
	await page.mouse.move(start.x - 170, start.y + 90, { steps: 8 });
	await page.mouse.up();
	await expect(panel).toHaveClass(/floating/);
	const floated = await box(panel);
	await page.getByRole('button', { name: 'Resize Agent panel' }).press('ArrowRight');
	await expect.poll(async () => (await box(panel)).width).toBeCloseTo(floated.width + 10);
	const resized = await box(panel);
	await page.reload();
	await expect(page.getByText('No cases', { exact: true })).toBeVisible();
	await page.getByRole('button', { name: 'Agent', exact: true }).click();
	await expect.poll(async () => await box(panel)).toEqual(resized);
	await page.setViewportSize({ width: 1024, height: 700 });
	await expect(async () => {
		const clamped = await box(panel);
		expect(clamped.x).toBeGreaterThanOrEqual(16);
		expect(clamped.y).toBeGreaterThanOrEqual(0);
		expect(clamped.x + clamped.width).toBeLessThanOrEqual(1008);
		expect(clamped.y + clamped.height).toBeLessThanOrEqual(612);
	}).toPass();
	await page.getByRole('button', { name: 'Agent panel options' }).click();
	await page.getByRole('button', { name: 'Dock right', exact: true }).click();
	await expect(page.locator('[data-panel-dock="right"] [data-panel="agent"]')).toBeVisible();
	// Reset layout lives in the header menu.
	await page.locator('header').getByRole('button', { name: 'Menu', exact: true }).click();
	await page.getByRole('menuitem', { name: 'Reset layout', exact: true }).click();
	// Back in the left dock, behind the Network tab until its own tab is chosen.
	await expect(page.locator('[data-panel-dock="left"] [data-panel="agent"]')).toBeAttached();
	await page.getByRole('button', { name: 'Agent', exact: true }).click();
	await expect(page.locator('[data-panel-dock="left"] [data-panel="agent"]')).toBeVisible();
	await page.getByRole('button', { name: 'Agent panel options' }).click();
	await page.getByRole('button', { name: 'Float over the map', exact: true }).click();
	await expect(panel).toHaveClass(/floating/);
	await page.getByRole('button', { name: 'Move Agent panel', exact: true }).press('ArrowLeft');
	await expect(page.getByRole('button', { name: 'Move Agent panel', exact: true })).toBeFocused();
});

test('narrow screens show one drawer and keep panel controls reachable', async ({ page }) => {
	await page.setViewportSize({ width: 390, height: 844 });
	await page.route('**/api/cases', (route) => route.fulfill({ json: [] }));
	await page.goto('/?case=default');
	await expect(page.getByText('No cases', { exact: true })).toBeVisible();
	for (const title of ['Saved analyses', 'Agent', 'Network']) {
		await page.getByRole('button', { name: title, exact: true }).click();
		await expect(page.locator('[data-panel]:visible')).toHaveCount(1);
		const active = page.getByRole('complementary', { name: title, exact: true });
		await expect(active).toBeVisible();
		const bounds = await box(active);
		expect(bounds.x).toBeGreaterThanOrEqual(0);
		expect(bounds.x + bounds.width).toBeLessThanOrEqual(390);
		// The sheet runs to the bottom edge.
		expect(bounds.y + bounds.height).toBeLessThanOrEqual(844);
	}
	await page.getByRole('button', { name: 'Close network panel' }).click();
	await expect(page.locator('[data-panel]:visible')).toHaveCount(0);
	await expect(page.getByRole('button', { name: 'Network', exact: true })).toBeFocused();
});

test('a panel opened from outside the toolbar hands focus back to that control', async ({
	page
}) => {
	await page.route('**/api/cases', (route) => route.fulfill({ json: [] }));
	await page.goto('/?case=default');
	await expect(page.getByText('No cases', { exact: true })).toBeVisible();
	// A host shell that hides the toolbar and opens panels from its own rail.
	await page.locator('.panel-toolbar').evaluate((toolbar: HTMLElement) => {
		toolbar.style.display = 'none';
		const rail = document.createElement('button');
		rail.textContent = 'Rail agent';
		rail.addEventListener('click', () =>
			toolbar.querySelector<HTMLButtonElement>('button[aria-label="Agent"]')!.click()
		);
		document.body.append(rail);
	});
	const rail = page.getByRole('button', { name: 'Rail agent' });
	await rail.press('Enter');
	await expect(page.locator('[data-panel="agent"]')).toBeVisible();
	await page.getByRole('button', { name: 'Close agent panel' }).click();
	await expect(rail).toBeFocused();
});

test('a panel closed with no toolbar and no opener hands focus to its dock', async ({ page }) => {
	await page.route('**/api/cases', (route) => route.fulfill({ json: [] }));
	await page.goto('/?case=default');
	await expect(page.getByText('No cases', { exact: true })).toBeVisible();
	// What `PanelHost showToolbar={false}` renders: no toolbar at all. The
	// Network panel opened with the page, so no control opened it.
	await page.locator('.panel-toolbar').evaluate((toolbar) => toolbar.remove());
	await page.getByRole('button', { name: 'Close network panel' }).click();
	await expect(page.getByRole('region', { name: 'Left panels' })).toBeFocused();
});

test('panel content takes keyboard focus only while it overflows', async ({ page }) => {
	await page.route('**/api/cases', (route) => route.fulfill({ json: [] }));
	await page.goto('/?case=default');
	await expect(page.getByText('No cases', { exact: true })).toBeVisible();
	const content = page.locator('[data-panel="network"] .panel-content');
	await expect(content).not.toHaveAttribute('tabindex');
	const body = page.locator('#control-panel-body');
	await body.evaluate((element: HTMLElement) => (element.style.minHeight = '3000px'));
	await expect(content).toHaveAttribute('tabindex', '0');
	await expect(page.getByRole('region', { name: 'Network panel content' })).toBeVisible();
	await content.focus();
	await page.keyboard.press('PageDown');
	await expect.poll(() => content.evaluate((element) => element.scrollTop)).toBeGreaterThan(0);
	await body.evaluate((element: HTMLElement) => (element.style.minHeight = ''));
	await expect(content).not.toHaveAttribute('tabindex');
});

test('short desktop windows use one drawer without covering map controls', async ({ page }) => {
	await stubCredit(page);
	await page.setViewportSize({ width: 1280, height: 450 });
	await page.route('**/api/cases', (route) => route.fulfill({ json: [] }));
	await page.goto('/?case=default');
	await expect(page.getByText('No cases', { exact: true })).toBeVisible();
	await page.getByRole('button', { name: 'Saved analyses', exact: true }).click();
	await expect(page.locator('[data-panel]:visible')).toHaveCount(1);
	const panel = page.locator('[data-panel="studies"]');
	const bounds = await box(panel);
	const toolbar = await box(page.locator('.panel-toolbar'));
	// The tab strip sits on top of the drawer, which continues it.
	expect(Math.abs(bounds.y - (toolbar.y + toolbar.height))).toBeLessThanOrEqual(1);
	expect(bounds.y + bounds.height).toBeLessThanOrEqual(450);
	// MapLibre adds the attribution control once the map loads, which can trail the panel.
	// It sits on the map above the sheet, clear of the tab strip.
	const credit = page.locator('.maplibregl-ctrl-attrib');
	await expect(credit).toBeVisible();
	await expect
		.poll(async () => {
			const attribution = await box(credit);
			return attribution.y + attribution.height <= toolbar.y;
		})
		.toBe(true);
});

test('switching to a narrow window retains the most recently opened panel', async ({ page }) => {
	await page.route('**/api/cases', (route) => route.fulfill({ json: [] }));
	await page.goto('/?case=default');
	await expect(page.getByText('No cases', { exact: true })).toBeVisible();
	await page.getByRole('button', { name: 'Saved analyses', exact: true }).click();
	await page.setViewportSize({ width: 390, height: 844 });
	await expect(page.locator('[data-panel]:visible')).toHaveCount(1);
	await expect(page.locator('[data-panel="studies"]')).toBeVisible();
});

test('network tabs stay clear of the panel controls on desktop and phones', async ({ page }) => {
	await mockDataRoutes(page);
	await page.goto('/?case=default');
	await expect(page.getByRole('heading', { name: 'Case One' })).toBeVisible();
	for (const width of [1280, 1024, 961, 390, 320]) {
		await page.setViewportSize({ width, height: 800 });
		const toolbar = page.locator('.panel-toolbar');
		const compare = toolbar.getByRole('button', { name: 'Compare scenarios' });
		await expect(compare).toHaveText('Compare');
		const close = page.getByRole('button', { name: 'Close network panel' });
		await expect(close).toBeVisible();
		await expect
			.poll(() =>
				toolbar.locator('.tabs button').evaluateAll((nodes) =>
					nodes.every((node) => {
						const rect = node.getBoundingClientRect();
						return [rect.left + 2, rect.right - 2].every((x) =>
							node.contains(document.elementFromPoint(x, rect.top + rect.height / 2))
						);
					})
				)
			)
			.toBe(true);
		await compare.press('Enter');
		await expect(page.locator('[data-panel="comparisons"]')).toBeVisible();
		await toolbar.getByRole('button', { name: 'Network', exact: true }).press('Enter');
		await expect(close).toBeVisible();
	}
});
