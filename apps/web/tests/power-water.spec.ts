import { expect, test, type Page } from '@playwright/test';

async function settled(
	page: Page,
	site: string,
	cooling: string,
	load: number,
	infeasible = false
) {
	await expect(page.getByTestId('active-scenario')).toHaveText(
		`${site} · ${cooling} · ${load} MW IT`,
		{ timeout: 45_000 }
	);
	await expect(page.getByTestId('solve-status')).toHaveText(
		infeasible ? '24 hours evaluated' : '24 hours solved'
	);
}

test('Austin and Round Rock compare both cooling modes and recover from physical limits', async ({
	page
}) => {
	test.setTimeout(150_000);
	const errors: string[] = [];
	page.on('pageerror', (error) => errors.push(error.message));
	await page.goto('/power-water/');
	await settled(page, 'Austin', 'Evaporative', 50);
	await expect(page.getByTestId('facility-mw')).toHaveText('62.5');
	await expect(page.getByTestId('cooling-request')).toHaveText('60.00');
	await expect(page.getByTestId('cooling-delivered')).toHaveText('60.00');
	expect(Number(await page.getByTestId('site-lmp').textContent())).toBeCloseTo(18.508, 2);
	await expect(page.getByTestId('conditional-notice')).toHaveCount(0);
	await page.getByRole('button', { name: 'Next hour' }).click();
	await expect(page.getByRole('slider')).toHaveValue('1');

	await page.getByRole('combobox', { name: /^Cooling system/ }).selectOption('dry');
	await settled(page, 'Austin', 'Dry', 50);
	await expect(page.getByTestId('facility-mw')).toHaveText('70.0');
	await expect(page.getByTestId('cooling-request')).toHaveText('0.00');
	await page.getByRole('combobox', { name: /^Cooling system/ }).selectOption('evaporative');
	await page.getByRole('button', { name: '320 MW' }).click();
	await settled(page, 'Austin', 'Evaporative', 320);
	await expect(page.getByTestId('conditional-notice')).toBeVisible();
	await expect(page.getByTestId('facility-mw')).toHaveText('400.0');
	const austinPrice = Number(await page.getByTestId('site-lmp').textContent());
	expect(austinPrice).toBeGreaterThan(100);

	await page.getByRole('combobox', { name: /^Site/ }).selectOption('round-rock');
	await settled(page, 'Round Rock', 'Evaporative', 320);
	await expect(page.getByTestId('conditional-notice')).toBeVisible();
	expect(Number(await page.getByTestId('site-lmp').textContent())).toBeGreaterThan(
		austinPrice + 50
	);
	await page.getByRole('combobox', { name: /^Cooling system/ }).selectOption('dry');
	await settled(page, 'Round Rock', 'Dry', 320, true);
	await expect(page.getByTestId('grid-infeasible')).toBeVisible();
	await expect(page.getByTestId('site-lmp')).toHaveText('—');
	await expect(page.getByTestId('cooling-delivered')).toHaveText('0.00');

	await page.getByRole('button', { name: '50 MW' }).click();
	await settled(page, 'Round Rock', 'Dry', 50);
	await expect(page.getByTestId('grid-infeasible')).toHaveCount(0);
	await page.getByText('Cooling assumptions', { exact: false }).first().click();
	await page.getByRole('spinbutton', { name: 'PUE', exact: true }).fill('1.5');
	await page.getByRole('spinbutton', { name: /Cooling water/ }).fill('0.2');
	await page.getByRole('button', { name: 'Run simulation' }).click();
	await expect(page.getByTestId('facility-mw')).toHaveText('75.0', { timeout: 45_000 });
	await expect(page.getByTestId('cooling-request')).toHaveText('10.00');
	expect(errors).toEqual([]);
});
