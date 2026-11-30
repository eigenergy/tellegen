import { expect, test, type Page } from '@playwright/test';

async function settled(page: Page, scenario: string) {
	await expect(page.getByTestId('active-scenario')).toHaveText(scenario, { timeout: 100_000 });
	await expect(page.getByTestId('solve-status')).toHaveText(/24 hours (solved|evaluated)/);
}

test('opens all three Austin investments on a cold browser with only loopback access', async ({
	page,
	context,
	baseURL
}) => {
	const external: string[] = [];
	const errors: string[] = [];
	page.on('pageerror', (err) => errors.push(err.message));
	await context.route('**/*', (route) => {
		const url = new URL(route.request().url());
		if (url.origin === new URL(baseURL!).origin || !/^https?:$/.test(url.protocol))
			return route.continue();
		external.push(url.origin);
		return route.abort();
	});
	await page.setViewportSize({ width: 1440, height: 900 });
	await page.goto('/power-water/');
	await settled(page, 'Austin · Conventional cooling · 50 MW IT');
	await expect(page.getByTestId('comparison-headline')).toContainText(
		'1,440 m³ of municipal water per day and draws 7.5 MW more power'
	);
	await expect(page.getByTestId('water-flow')).toBeInViewport();
	await expect(page.getByTestId('electricity-summary')).toContainText('62.5 MW');
	await expect(page.getByTestId('price-sparkline')).toBeInViewport();
	await expect(page.getByTestId('price-sparkline').locator('path')).toHaveCount(1);
	await expect(page.getByTestId('option-wet')).toContainText('1,440 m³');
	await expect(page.getByTestId('option-dry')).toContainText('0 m³');
	await expect(page.getByTestId('option-supply')).toContainText('840 m³');
	await expect(page.getByTestId('break-even-dry')).toContainText('$2.204');
	await expect(page.getByTestId('break-even-supply')).toContainText('$0.012');
	await page.getByTestId('option-supply').click();
	await settled(page, 'Austin · Dedicated supply · 50 MW IT');
	await expect(page.getByTestId('water-flow')).toContainText('600 m³');
	await page.getByTestId('option-dry').focus();
	await page.keyboard.press('Enter');
	await settled(page, 'Austin · Dry cooling · 50 MW IT');
	await expect(page.getByTestId('electricity-summary')).toContainText('70.0 MW');
	await page.getByTestId('fullscreen').click();
	await expect.poll(() => page.evaluate(() => !!document.fullscreenElement)).toBe(true);
	await page.getByTestId('fullscreen').click();
	await expect.poll(() => page.evaluate(() => !!document.fullscreenElement)).toBe(false);
	await page.getByTestId('region-abu-dhabi').click();
	await settled(page, 'Abu Dhabi City · Dry cooling · 50 MW IT');
	await expect(page.getByTestId('break-even-dry')).toContainText('$4.750');
	await page.getByTestId('electricity-summary').click();
	await expect(page.getByTestId('network-map')).toContainText('176 buses · 272 branches');
	await expect(page.getByTestId('water-schematic')).toBeVisible();
	await page.setViewportSize({ width: 390, height: 844 });
	await expect
		.poll(() => page.evaluate(() => document.documentElement.scrollWidth <= innerWidth))
		.toBe(true);
	expect(external).toEqual([]);
	expect(errors).toEqual([]);
});

test('shows the staged Texas7k map, plots the changing price, and places the facility at either connection', async ({
	page,
	request
}) => {
	test.setTimeout(150_000);
	const meta = await request.get('/api/cases/case7000/network');
	const available = meta.ok() && meta.headers()['content-type']?.includes('application/json');
	test.skip(
		!available && !process.env.TELLEGEN_TEST_TEXAS7K,
		'Requires the local Texas7k case API.'
	);
	expect(available).toBeTruthy();
	await page.goto('/power-water/');
	await settled(page, 'Austin · Conventional cooling · 50 MW IT');
	await page.getByTestId('electricity-summary').click();
	await expect(page.getByTestId('network-map')).toContainText('6,717 buses · 9,140 branches');
	await expect(page.getByTestId('site-lmp')).toHaveText('6.431');
	await expect(page.getByRole('img', { name: /Hourly site LMP/ })).toBeVisible();
	await expect(page.getByRole('img', { name: /Hourly municipal water requested/ })).toBeVisible();
	await page.getByRole('button', { name: 'Absolute LMP' }).click();
	for (let i = 0; i < 15; i++) await page.getByTestId('hour-slider').press('ArrowRight');
	await expect(page.getByTestId('site-lmp')).toHaveText('27.178');
	await expect(page.getByTestId('hourly-water-split')).toContainText('Cooling water at 15:00');
	await expect(page.getByTestId('electricity-summary')).toContainText('15:00');
	await expect(
		page.getByRole('img', { name: /Municipal network pressure at hour 15/ })
	).toBeVisible();
	await page.getByRole('button', { name: /Inspect pump 1 bus/ }).click();
	await expect(page.getByTestId('map-bus')).toContainText('140088');
	await page.getByRole('searchbox', { name: 'Inspect bus' }).fill('140283');
	await page.getByRole('button', { name: 'Find bus' }).click();
	await expect(page.getByTestId('map-bus')).toContainText('140283');
	await page.getByRole('button', { name: 'Place data center at Round Rock' }).click();
	await settled(page, 'Round Rock · Conventional cooling · 50 MW IT');
	await page.getByTestId('hour-slider').press('Home');
	await expect(page.getByTestId('site-lmp')).toHaveText('5.962');
	await page.getByTestId('load-320').click();
	await settled(page, 'Round Rock · Conventional cooling · 320 MW IT');
	await expect(page.getByTestId('grid-infeasible')).toContainText('infeasible in 24 hours');
	await expect(page.getByTestId('conditional-notice')).toContainText('256 m³');
	await expect(page.getByTestId('break-even-dry')).toContainText('Unavailable');
	await expect(page.getByTestId('water-schematic')).toBeVisible();
	await expect(page.getByTestId('price-sparkline')).toContainText('No feasible hourly prices');
	await page.locator('summary').filter({ hasText: 'Model assumptions' }).first().click();
	await page.getByRole('spinbutton', { name: /IT load/ }).fill('0');
	await page.getByRole('button', { name: 'Apply assumptions' }).click();
	await settled(page, 'Round Rock · Conventional cooling · 0 MW IT');
	await expect(page.getByTestId('grid-infeasible')).toHaveCount(0);
	await expect(page.getByTestId('price-sparkline')).toContainText('0.000 to 0.000');
});

test('keeps water-only stress visible when Musaffah still has a feasible price', async ({
	page
}) => {
	await page.goto('/power-water/');
	await settled(page, 'Austin · Conventional cooling · 50 MW IT');
	await page.getByTestId('region-abu-dhabi').click();
	await page.getByTestId('site-select').selectOption('musaffah');
	await page.getByTestId('load-320').click();
	await settled(page, 'Musaffah · Conventional cooling · 320 MW IT');
	await expect(page.getByTestId('comparison-headline')).toContainText('water supply falls short');
	await expect(page.getByTestId('grid-infeasible')).toHaveCount(0);
	await expect(page.getByTestId('conditional-notice')).toContainText('256 m³');
	await expect(page.getByTestId('pressure-hours')).toContainText('9');
	await expect(page.getByTestId('customer-shortfall')).toContainText('391');
	await page.getByTestId('conditional-notice').getByRole('button').click();
	await expect(page.getByTestId('hour-slider')).toHaveValue('0');
	await expect(page.getByTestId('site-lmp')).toHaveText('38.498');
	await expect(page.getByTestId('electricity-summary')).toContainText('conditional');
	await page.getByTestId('option-dry').click();
	await settled(page, 'Musaffah · Dry cooling · 320 MW IT');
	await expect(page.getByTestId('conditional-notice')).toHaveCount(0);
	await expect(page.getByTestId('customer-shortfall')).toContainText('0');
});

test('edits the dedicated water capacity and recovers baseline at zero IT load', async ({
	page
}) => {
	test.setTimeout(150_000);
	await page.goto('/power-water/');
	await settled(page, 'Austin · Conventional cooling · 50 MW IT');
	await page.getByTestId('region-abu-dhabi').click();
	await page.getByTestId('option-supply').click();
	await settled(page, 'Abu Dhabi City · Dedicated supply · 50 MW IT');
	await page.locator('summary').filter({ hasText: 'Model assumptions' }).first().click();
	await page.getByRole('spinbutton', { name: /Dedicated capacity/ }).fill('2000');
	await page.getByRole('button', { name: 'Apply assumptions' }).click();
	await expect(page.getByTestId('option-supply').locator('.option-total')).toHaveText(
		/^0 m³ municipal cooling/,
		{ timeout: 100_000 }
	);
	await page.getByTestId('network-toggle').click();
	await page.getByText('Hourly power, water and storage values').click();
	await expect(page.getByTestId('dedicated-delivered')).toHaveText('60.00');
	await expect(page.getByTestId('cooling-delivered')).toHaveText('0.00');
	await expect(page.getByTestId('supply-energy')).toHaveText('240.00');
	await page.locator('summary').filter({ hasText: 'Model assumptions' }).first().click();
	await page.getByRole('spinbutton', { name: /IT load/ }).fill('0');
	await page.getByRole('button', { name: 'Apply assumptions' }).click();
	await settled(page, 'Abu Dhabi City · Dedicated supply · 0 MW IT');
	await expect(page.getByTestId('facility-mw')).toHaveText('0.00');
	await expect(page.getByTestId('break-even-supply')).toContainText('Unavailable');
	await expect(page.getByTestId('customer-shortfall')).toContainText('0');
});

test('a missing local Texas grid leaves the preset comparison and water schematic usable', async ({
	page
}) => {
	await page.route('**/api/cases/case7000/network', (route) => route.fulfill({ status: 404 }));
	await page.goto('/power-water/');
	await settled(page, 'Austin · Conventional cooling · 50 MW IT');
	await page.getByTestId('network-toggle').click();
	await expect(page.getByRole('alert')).toContainText(/Texas7k|case7000/);
	await expect(page.getByTestId('water-schematic')).toBeVisible();
	await expect(page.getByTestId('site-lmp')).toHaveText('6.431');
	await expect(page.getByTestId('break-even-dry')).toContainText('$2.204');
});
