import { expect, test, type Page } from '@playwright/test';

async function settled(page: Page, scenario: string) {
	await expect(page.getByTestId('active-scenario')).toHaveText(scenario);
	await expect(page.getByTestId('solve-status')).toHaveText(/24 hours (solved|evaluated)/, {
		timeout: 100_000
	});
}

test('explains how to load a missing Texas7k case', async ({ page }) => {
	await page.route('**/api/cases/case7000/**', (route) =>
		route.fulfill({ status: 404, json: { error: 'Case data is not staged' } })
	);
	await page.goto('/power-water/');
	await expect(page.getByRole('alert')).toContainText('Texas7k case is unavailable');
	await expect(page.getByTestId('solve-status')).toHaveText('Simulation incomplete');
	await expect(page.getByTestId('site-lmp')).toHaveCount(0);
});

test('maps exact Texas7k price changes and compares water at both connections', async ({
	page,
	request
}) => {
	test.setTimeout(300_000);
	// The licensed transmission file is staged by the operator alongside tellegen-server.
	const meta = await request.get('/api/cases/case7000/network');
	const available = meta.ok() && meta.headers()['content-type']?.includes('application/json');
	test.skip(
		!available && !process.env.TELLEGEN_TEST_TEXAS7K,
		'Requires a local tellegen-server with the Texas7k dataset staged.'
	);
	expect(available).toBeTruthy();
	const network = await meta.json();
	expect([network.buses.length, network.branches.length]).toEqual([6717, 9140]);
	const errors: string[] = [];
	page.on('pageerror', (err) => errors.push(err.message));
	await page.goto('/power-water/');
	await settled(page, 'Austin · Evaporative · 50 MW IT');
	await expect(page.getByRole('slider')).toHaveValue('0');
	await expect(page.getByTestId('facility-mw')).toHaveText('62.5');
	await expect(page.getByTestId('cooling-delivered')).toHaveText('60.00');
	expect(Number(await page.getByTestId('site-lmp').textContent())).toBeCloseTo(6.432, 2);
	await expect(page.getByTestId('grid-changes')).toContainText('Range');
	await expect(page.getByRole('img', { name: /Hourly signed change/ })).toBeVisible();
	await page.getByRole('button', { name: 'Absolute LMP' }).click();
	await expect(page.getByRole('img', { name: /Hourly site prices/ })).toBeVisible();
	for (let i = 0; i < 15; i++) await page.getByRole('slider').press('ArrowRight');
	await expect(page.getByTestId('site-lmp')).toHaveText('27.178');
	await expect(page.locator('canvas')).toBeVisible();
	await expect(page.getByRole('img', { name: /Municipal network pressure/ })).toBeVisible();
	await page.getByRole('button', { name: 'Austin region' }).click();
	await page.getByRole('searchbox', { name: 'Inspect bus' }).fill('140283');
	await page.getByRole('button', { name: 'Find bus' }).click();
	await expect(page.getByTestId('map-bus')).toContainText('140283');
	await expect(page.getByTestId('map-bus')).toContainText('Δ');
	await page.getByRole('button', { name: /Inspect pump 1 bus/ }).click();
	await expect(page.getByTestId('map-bus')).toContainText('140088');
	await page.getByRole('slider').focus();
	await page.keyboard.press('Home');
	expect(Number(await page.getByTestId('site-lmp').textContent())).toBeCloseTo(6.432, 2);
	await page.getByRole('combobox', { name: /^Cooling system/ }).selectOption('dry');
	await settled(page, 'Austin · Dry · 50 MW IT');
	await expect(page.getByTestId('facility-mw')).toHaveText('70.0');
	await expect(page.getByTestId('cooling-request')).toHaveText('0.00');
	await page.getByRole('button', { name: 'Austin region' }).click();
	await page.getByRole('button', { name: 'Place data center at Round Rock' }).click();
	await settled(page, 'Round Rock · Dry · 50 MW IT');
	await page.getByRole('combobox', { name: /^Cooling system/ }).selectOption('evaporative');
	await settled(page, 'Round Rock · Evaporative · 50 MW IT');
	expect(Number(await page.getByTestId('site-lmp').textContent())).toBeCloseTo(5.962, 2);
	await page.getByRole('button', { name: /320 MW stress/ }).click();
	await settled(page, 'Round Rock · Evaporative · 320 MW IT');
	await expect(page.getByTestId('grid-infeasible')).toContainText('Those hours have no site LMP');
	await expect(page.getByTestId('conditional-notice')).toContainText('255.84 m³');
	await page.getByRole('spinbutton', { name: /IT load/ }).fill('0');
	await page.getByRole('button', { name: /Run simulation/ }).click();
	await settled(page, 'Round Rock · Evaporative · 0 MW IT');
	await expect(page.getByTestId('grid-infeasible')).toHaveCount(0);
	await expect(page.getByTestId('cooling-delivered')).toHaveText('0.00');
	await expect(page.getByRole('link', { name: 'Open Texas7k grid' })).toHaveAttribute(
		'href',
		'/?case=case7000'
	);
	expect(errors).toEqual([]);
});
