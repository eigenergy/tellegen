import { expect, test } from './fixtures/page-errors.js';

test('a data center placed on the UAE grid is compared across cooling choices', async ({
	page
}) => {
	await page.goto('/water-visible/');

	// The case is the app's own: the Network panel names it and solves it.
	const network = page.getByRole('complementary', { name: 'Network', exact: true });
	await expect(network).toContainText('UAE');
	await expect(network.getByRole('combobox', { name: 'Calculation', exact: true })).toHaveValue(
		'dcopf'
	);

	const water = page.getByRole('complementary', { name: 'Water', exact: true });
	const plant = water.getByRole('row', { name: /Umm Al Nar/ });
	const cost = plant.getByRole('cell').last();
	await expect(cost).toHaveText(/^\d+\.\d{3}$/);
	const before = Number(await cost.textContent());

	// Doubling the electricity per cubic meter doubles the cost of one.
	await water.getByText('Assumptions').click();
	const kwh = water.getByRole('spinbutton', { name: 'Electricity per m³' });
	const base = Number(await kwh.inputValue());
	await kwh.fill(String(2 * base));
	await expect.poll(async () => Number(await cost.textContent())).toBeCloseTo(2 * before, 2);
	await kwh.fill(String(base));

	// A plant selects its bus, so the Network panel prices it and a data center can go there.
	await plant.click();
	await expect(plant).toHaveAttribute('aria-current', 'true');
	await expect(network).toContainText('Demand change');
	await water.getByRole('button', { name: /^Place at bus \d+$/ }).click();

	const cooling = water.getByRole('table', { name: 'Cooling' });
	const cells = (name: string) =>
		cooling.getByRole('row', { name: new RegExp(name) }).getByRole('cell');
	const number = async (name: string, column: number) =>
		Number(((await cells(name).nth(column).textContent()) ?? '').replace(/,/g, ''));
	await expect(cells('Dry').last()).toHaveText(/^[\d,]+$/);

	// Evaporative cooling takes public water; dry cooling takes none and more power.
	expect(await number('Evaporative', 0)).toBeGreaterThan(0);
	expect(await number('Dry', 0)).toBe(0);
	expect(await number('Dry', 1)).toBeGreaterThan(await number('Evaporative', 1));
	await expect(water.getByText('Dry cooling pays above').locator('..')).toContainText(
		/\d+\.\d{2} \$\/m³/
	);

	// The chosen cooling is on the grid the map shows.
	await expect(page.getByRole('button', { name: 'UAE Local Edited' })).toBeVisible();
	await cooling.getByRole('row', { name: /Dry/ }).click();
	await expect(cooling.getByRole('row', { name: /Dry/ })).toHaveAttribute('aria-current', 'true');
});
