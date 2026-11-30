import { expect, test } from '@playwright/test';

test('the UAE workshop couples both networks without a case API or external assets', async ({
	page,
	context,
	baseURL
}) => {
	const outside: string[] = [];
	const errors: string[] = [];
	page.on('pageerror', (e) => errors.push(e.message));
	await context.route('**/*', (route) => {
		const u = new URL(route.request().url());
		if (u.protocol === 'http:' || u.protocol === 'https:') {
			if (u.origin !== new URL(baseURL!).origin || u.pathname.includes('case7000')) {
				outside.push(u.href);
				return route.abort();
			}
		}
		return route.continue();
	});
	await page.goto('/water-visible/');
	await expect(page.getByTestId('active-scenario')).toContainText('Abu Dhabi City');
	await expect(page.getByTestId('solve-status')).toContainText('24 hours solved');
	await expect(page.getByTestId('model-provenance')).toContainText('OpenStreetMap');
	await expect(page.getByTestId('comparison-headline')).toContainText('1,440');
	await expect(page.locator('main')).not.toContainText(/Texas|Austin|Round Rock/);
	await page.getByTestId('electricity-summary').click();
	await expect(page.getByTestId('network-map')).toContainText('452 buses');
	await expect(page.getByTestId('network-map')).toContainText('1,127 branches');
	await expect(
		page.getByTestId('network-map').getByRole('link', { name: /OpenStreetMap/ })
	).toBeVisible();
	await page.getByTestId('option-supply').click();
	await expect(page.getByTestId('hourly-water-split')).toContainText('25.00 m³');
	await page.getByTestId('hour-slider').press('ArrowRight');
	await expect(page.getByTestId('hourly-water-split')).toContainText('01:00');
	await page.getByTestId('load-320').click();
	await expect(page.getByTestId('grid-infeasible')).toContainText('24 hours');
	await page.getByTestId('site-select').selectOption('musaffah');
	await page.getByTestId('option-wet').click();
	await expect(page.getByTestId('conditional-notice')).toContainText('256 m³');
	await expect(page.getByTestId('grid-infeasible')).toHaveCount(0);
	await page.getByTestId('option-dry').click();
	await expect(page.getByTestId('conditional-notice')).toHaveCount(0);
	await page.setViewportSize({ width: 390, height: 844 });
	await expect
		.poll(() => page.evaluate(() => document.documentElement.scrollWidth <= innerWidth))
		.toBe(true);
	expect(outside).toEqual([]);
	expect(errors).toEqual([]);
});

test('an edited IT load solves in the browser and keeps the daily water comparison', async ({
	page
}) => {
	await page.goto('/water-visible/');
	await expect(page.getByTestId('comparison-headline')).toContainText('1,440');
	await page.locator('summary').filter({ hasText: 'Model assumptions' }).click();
	await page.getByRole('spinbutton', { name: /IT load/ }).fill('40');
	await page.getByRole('button', { name: 'Apply assumptions' }).click();
	await expect(page.getByTestId('active-scenario')).toContainText('40 MW IT', { timeout: 60_000 });
	await expect(page.getByTestId('option-wet')).toContainText('1,152');
	await expect(page.getByTestId('option-dry')).toContainText('0 m³');
	await expect(page.getByTestId('study-error')).toHaveCount(0);
});

test('the five-slide deck animates its exhibits, supports keyboard and returns to the live workshop', async ({
	page
}) => {
	await page.goto('/water-visible/');
	await page.getByTestId('workshop-slides').click();
	await expect(page.getByRole('heading', { name: 'Water Made Visible' })).toBeVisible();
	await page.keyboard.press('ArrowRight');
	await expect(page.getByRole('heading', { name: /three cooling choices/ })).toBeVisible();
	await expect(page.locator('.bar .potable').first()).toHaveCSS('animation-name', 'grow');
	await page.keyboard.press('n');
	await expect(page.getByLabel('Presenter notes')).toBeVisible();
	await page.keyboard.press('n');
	await page.keyboard.press('ArrowRight');
	await expect(page.getByRole('heading', { name: 'Cooling connects two networks' })).toBeVisible();
	await page.keyboard.press('ArrowRight');
	await expect(page.locator('#price-plot path')).toBeVisible();
	await page.keyboard.press('End');
	await expect(page.locator('output')).toHaveText('5 / 5');
	await page.getByRole('link', { name: 'Open the live comparison' }).click();
	await expect(page.getByTestId('active-scenario')).toContainText('Abu Dhabi City');
	await page.emulateMedia({ reducedMotion: 'reduce' });
	await page.goto('/water-visible/slides/#cooling');
	await expect(page.locator('.bar .potable').first()).toHaveCSS('animation-name', 'none');
});
