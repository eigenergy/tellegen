import { expect, test } from './fixtures/page-errors.js';
import { mockDataRoutes } from './fixtures/backend-case.js';

// The config turns tours off for every other spec; these start from empty storage.
const firstVisit = { storageState: { cookies: [], origins: [] } };

test.describe('first visit', () => {
	test.use(firstVisit);

	test('the tour starts once, can be skipped, and replays from the palette and menu', async ({
		page
	}) => {
		await mockDataRoutes(page);
		await page.goto('/');
		const first = page.getByRole('dialog', { name: 'Choose a grid' });
		await expect(first).toBeVisible();
		await expect(first).toContainText('1 of');
		await expect(first).toBeFocused();

		// Arrow keys move between steps; Skip ends the tour and is remembered.
		await page.keyboard.press('ArrowRight');
		const map = page.getByRole('dialog', { name: 'Read the map' });
		await expect(map).toBeVisible();
		await page.keyboard.press('ArrowLeft');
		await expect(first).toBeVisible();
		await first.getByRole('button', { name: 'Skip' }).click();
		await expect(first).toHaveCount(0);
		expect(await page.evaluate(() => localStorage.getItem('tellegen.tour.workspace'))).toBe(
			'skipped'
		);

		// A second visit does not start it again.
		await page.reload();
		await expect(page.getByRole('heading', { name: 'Case One' })).toBeVisible();
		await page.waitForTimeout(2_500);
		await expect(page.getByRole('dialog', { name: 'Choose a grid' })).toHaveCount(0);

		// "Show tour" replays it; Escape ends it.
		await page.keyboard.press('ControlOrMeta+k');
		await page.getByRole('dialog', { name: 'Command palette' }).getByRole('combobox').fill('tour');
		await page.keyboard.press('Enter');
		await expect(first).toBeVisible();
		await page.keyboard.press('Escape');
		await expect(first).toHaveCount(0);

		await page.getByRole('button', { name: 'Menu' }).click();
		await page.getByRole('menuitem', { name: 'Show tour' }).click();
		await expect(first).toBeVisible();
		await first.getByRole('button', { name: 'Next' }).click();
		await expect(map).toBeVisible();
	});

	test('on a phone the card stays on screen and off the control it points at', async ({ page }) => {
		await page.setViewportSize({ width: 390, height: 844 });
		await mockDataRoutes(page);
		await page.goto('/');
		const card = page.getByRole('dialog', { name: 'Choose a grid' });
		await expect(card).toBeVisible();
		const box = (await card.boundingBox())!;
		const target = (await page.locator('[data-tour="case-menu"]').boundingBox())!;
		expect(box.x).toBeGreaterThanOrEqual(0);
		expect(box.x + box.width).toBeLessThanOrEqual(390);
		expect(box.y + box.height).toBeLessThanOrEqual(844);
		expect(box.y).toBeGreaterThanOrEqual(target.y + target.height);
	});
});

test('no tour starts by itself under the default test storage', async ({ page }) => {
	await mockDataRoutes(page);
	await page.goto('/');
	await expect(page.getByRole('heading', { name: 'Case One' })).toBeVisible();
	await page.waitForTimeout(2_500);
	await expect(page.locator('.tour')).toHaveCount(0);
});
