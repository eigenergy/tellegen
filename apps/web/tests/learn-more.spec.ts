import { expect, test } from './fixtures/page-errors.js';
import { mockDataRoutes } from './fixtures/backend-case.js';

test('the Learn more control follows the calculation on the main page', async ({ page }) => {
	await mockDataRoutes(page);
	await page.goto('/');
	const control = page.locator('[data-tour="learn-more"]');
	await expect(control).toBeVisible();
	await control.click();
	const learn = page.getByRole('complementary', { name: 'Learn more', exact: true });
	await expect(
		learn.getByRole('heading', { name: 'DC optimal power flow and prices' })
	).toBeVisible();
	await expect(learn.getByRole('heading', { name: 'How the solution moves' })).toBeVisible();

	// Pointing at a symbol marks it everywhere and says what it is; Escape lets go.
	const equations = learn.locator('.equation');
	await equations.locator('[data-sym="lambda"]').first().click();
	const tooltip = learn.getByRole('tooltip');
	await expect(tooltip).toContainText('Price at bus i');
	expect(await learn.locator('[data-sym="lambda"][data-active]').count()).toBeGreaterThan(2);
	await page.keyboard.press('Escape');
	await expect(tooltip).toHaveCount(0);
	// The keyboard reaches the same symbols through the list.
	await learn.locator('.terms [data-sym="d"]').focus();
	await expect(equations.locator('[data-sym="d"][data-active]').first()).toBeVisible();

	// The equations arrive as HTML, and their fonts from this site.
	expect(
		await page.evaluate(() =>
			performance
				.getEntriesByType('resource')
				.filter((entry) => /KaTeX_/.test(entry.name))
				.every((entry) => new URL(entry.name).origin === location.origin)
		)
	).toBe(true);

	// The palette offers it too.
	await page.keyboard.press('ControlOrMeta+k');
	await page.getByRole('dialog', { name: 'Command palette' }).getByRole('combobox').fill('math');
	await expect(page.getByRole('option', { name: /Learn more: the mathematics/ })).toBeVisible();
});
