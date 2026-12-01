import { expect, test } from './fixtures/page-errors.js';
import type { Page } from '@playwright/test';

/** Wait for the camera to settle on the selected bus, then place a data center with
 * the shortcut and a click a little off the bus, which snaps to it. */
async function placeNearSelectedBus(page: Page) {
	const cue = page.locator('.selected-bus-cue');
	let last = '';
	await expect
		.poll(async () => {
			const box = await cue.boundingBox();
			const now = box ? `${Math.round(box.x)},${Math.round(box.y)}` : '';
			const settled = now !== '' && now === last;
			last = now;
			return settled;
		})
		.toBe(true);
	const box = (await cue.boundingBox())!;
	await page.keyboard.press('d');
	await expect(
		page.getByRole('status').filter({ hasText: 'a substation to place a data center' })
	).toBeVisible();
	await page.mouse.click(box.x + box.width / 2 + 12, box.y + box.height / 2 + 6);
	await expect(
		page.getByRole('status').filter({ hasText: 'a substation to place a data center' })
	).toBeHidden();
}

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
	await placeNearSelectedBus(page);
	await expect(water.getByRole('button', { name: 'Data center 1', exact: true })).toBeVisible();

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

test('data centers are placed from the action bar, several at once, and removed', async ({
	page
}) => {
	await page.goto('/water-visible/');
	const water = page.getByRole('complementary', { name: 'Water', exact: true });
	const bar = page.getByRole('toolbar', { name: 'Map actions' });
	const place = bar.getByRole('button', { name: /^(Place data center|Cancel)/ });
	await expect(place).toBeEnabled();
	await expect(bar).toContainText('Demand');
	await expect(
		water
			.getByRole('row', { name: /Umm Al Nar/ })
			.getByRole('cell')
			.last()
	).toHaveText(/^\d+\.\d{3}$/);

	// The button and Escape turn placement on and off.
	await place.click();
	await expect(place).toHaveAttribute('aria-pressed', 'true');
	await page.keyboard.press('Escape');
	await expect(place).toHaveAttribute('aria-pressed', 'false');

	// The command palette lists it with its key.
	await page.keyboard.press('ControlOrMeta+k');
	await page.getByRole('combobox', { name: 'Type a command…' }).fill('data center');
	await expect(page.getByRole('option', { name: /Place data center/ })).toContainText('D');
	await page.keyboard.press('Escape');

	for (const name of ['Umm Al Nar', 'Taweelah B']) {
		await water.getByRole('row', { name: new RegExp(`^${name} `) }).click();
		await placeNearSelectedBus(page);
	}
	await expect(water.getByRole('button', { name: 'Data center 1', exact: true })).toBeVisible();
	await expect(water.getByRole('button', { name: 'Data center 2', exact: true })).toHaveAttribute(
		'aria-pressed',
		'true'
	);

	// The selected one is removed from the bar, the other from the panel.
	await bar.getByRole('button', { name: 'Remove data center 2' }).click();
	await expect(water.getByRole('button', { name: 'Data center 2', exact: true })).toHaveCount(0);
	await water.getByRole('button', { name: 'Remove data center 1' }).click();
	await expect(water.getByText('None')).toBeVisible();
	await expect(page.getByRole('button', { name: 'UAE Local Edited' })).toHaveCount(0);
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
