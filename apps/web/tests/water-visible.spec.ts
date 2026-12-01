import { expect, test } from './fixtures/page-errors.js';

test('the UAE grid opens in the app with its water plants priced', async ({ page }) => {
	await page.goto('/water-visible/');

	// The case is the app's own: the header names it and the Network panel solves it.
	const network = page.getByRole('complementary', { name: 'Network', exact: true });
	await expect(network).toContainText('UAE');
	await expect(network.getByRole('combobox', { name: 'Calculation', exact: true })).toHaveValue(
		'dcopf'
	);

	const water = page.getByRole('complementary', { name: 'Water', exact: true });
	const row = water.getByRole('row', { name: /Taweelah A1/ });
	const cost = row.getByRole('cell').last();
	await expect(cost).toHaveText(/^\d+\.\d{3}$/);
	const before = Number(await cost.textContent());

	// Doubling the electricity per cubic meter doubles the cost of one.
	const kwh = water.getByRole('spinbutton', { name: 'Electricity per m³' });
	await kwh.fill(String(2 * Number(await kwh.inputValue())));
	await expect.poll(async () => Number(await cost.textContent())).toBeCloseTo(2 * before, 2);

	// A plant selects its bus, so the Network panel prices it.
	await row.click();
	await expect(row).toHaveAttribute('aria-current', 'true');
	await expect(network).toContainText(/Bus \d+/);
	await expect(network).toContainText('Demand change');
});
