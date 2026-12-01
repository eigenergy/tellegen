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

	// The cost of a cubic meter uses the plant's own electricity per m³, not the site assumption.
	await water.getByText('Assumptions').click();
	await expect(water.getByRole('spinbutton', { name: 'Own desalination per m³' })).toHaveValue(
		'3.5'
	);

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
	await expect(cells('Air').last()).toHaveText(/^[\d,]+$/);

	// Costs are summed over the 24 hours of the day.
	await expect(cooling.getByRole('columnheader', { name: 'Cost $/day' })).toBeVisible();
	// Evaporative cooling takes public water; dry cooling takes none and more power.
	expect(await number('Evaporative, public', 0)).toBeGreaterThan(0);
	expect(await number('Air', 0)).toBe(0);
	expect(await number('Air', 1)).toBeGreaterThan(await number('Evaporative, public', 1));
	await expect(water.getByText('Air cooling pays above').locator('..')).toContainText(
		/\d+\.\d{2} \$\/m³/
	);

	// The chosen cooling is on the grid the map shows.
	await expect(page.getByRole('button', { name: 'UAE Local Edited' })).toBeVisible();
	await cooling.getByRole('row', { name: /^Air/ }).click();
	await expect(cooling.getByRole('row', { name: /^Air/ })).toHaveAttribute('aria-current', 'true');
});

test('the slides drive the live grid', async ({ page }) => {
	await page.goto('/water-visible/slides/');
	const slides = page.getByRole('navigation', { name: 'Slides' });
	await expect(
		page.getByRole('heading', { name: 'The water and energy footprint of a data center' })
	).toBeVisible();
	// The case loads behind the title; the map slides need it.
	await expect(page.getByRole('button', { name: 'UAE Local' })).toBeVisible();
	await expect(page.getByRole('link', { name: '© OpenStreetMap contributors' })).toBeVisible();

	await page.keyboard.press('ArrowRight');
	await expect(slides.getByRole('status')).toHaveText('2 / 5');
	await page.keyboard.press('ArrowRight');
	await expect(page.getByRole('heading', { level: 2 })).toContainText(
		'desalinated at these plants'
	);

	// Placing the data center edits the case the map shows.
	await page.keyboard.press('ArrowRight');
	await expect(
		page.getByRole('heading', { name: 'A data center cooled by evaporating public water' })
	).toBeVisible();
	await expect(slides.getByRole('status')).toHaveText('4 / 5');
	await expect(page.getByRole('button', { name: 'UAE Local Edited' })).toBeVisible();

	await page.keyboard.press('End');
	await expect(slides.getByRole('status')).toHaveText('5 / 5');
	await expect(page.getByRole('link', { name: 'tellegen.dev/water-visible' })).toBeVisible();
	await expect(slides.getByRole('button', { name: 'Next' })).toBeDisabled();
});
