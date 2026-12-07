import { expect, test } from './fixtures/page-errors.js';

const TEXAS =
	"Texas7k synthetic grid (Texas A&M). Synthetic water network built from public data. Not the operators' model.";
const UAE = "Synthetic network built from public data. Not the operators' model.";
const CHECK =
	'Water network results from EPANET 2.2, computed ahead of time and checked against WaterModels.jl';

test('the landing lists Texas first, then the UAE, each with its label', async ({ page }) => {
	await page.goto('/water-visible/');
	const demos = page.getByRole('listitem').getByRole('link');
	await expect(demos).toHaveCount(2);
	await expect(demos.nth(0)).toHaveAttribute('href', '/water-visible/texas/');
	await expect(demos.nth(0)).toContainText('Texas');
	await expect(demos.nth(1)).toHaveAttribute('href', '/water-visible/uae/');
	await expect(demos.nth(1)).toContainText('United Arab Emirates');
	await expect(page.getByText(TEXAS, { exact: true })).toHaveCount(1);
	await expect(page.getByText(UAE, { exact: true })).toHaveCount(1);
	await expect(page.getByRole('link', { name: 'Slides' })).toHaveAttribute(
		'href',
		'/water-visible/slides/'
	);
});

test('the Texas page opens at Round Rock with each cooling choice priced from the day', async ({
	page
}) => {
	await page.goto('/water-visible/texas/');
	const water = page.getByRole('complementary', { name: 'Water', exact: true });
	await expect(water.getByText('Round Rock, substation 140185')).toBeVisible({ timeout: 30_000 });
	const results = water.locator('[data-tour="results"]');
	const cost = results
		.getByText('Cost a day', { exact: true })
		.locator('xpath=following-sibling::dd[1]');
	await expect(cost.locator('.big')).toHaveText(/^\$[\d,]+$/);
	// The hours come from the precomputed prices unless asked to solve them.
	await expect(water.getByRole('radio', { name: 'Precomputed' })).toBeChecked();
	await expect(page.getByText(TEXAS, { exact: true })).toHaveCount(1);
	await expect(page.getByRole('button', { name: /^Texas7k Local/ })).toBeVisible();

	// The water network over the day, and the site the cooling water is drawn at.
	await expect(water.getByRole('heading', { name: 'Water network, over the day' })).toBeVisible();
	await expect(water.getByText(CHECK, { exact: true })).toHaveCount(1);
	await expect(water.getByText('Cooling water drawn at')).toBeVisible();

	// Every choice has its cost a day at once.
	const choices = water.getByRole('group', { name: 'Cooling' });
	for (const name of ['Air cooled', 'Own desalination', 'Recycled water', 'Public water']) {
		await choices.getByRole('radio', { name: new RegExp(`^${name}`) }).check();
		await expect(cost.locator('.big')).toHaveText(/^\$[\d,]+$/);
	}
	// Air cooling uses more power, so it costs more than public water on this day.
	const money = async (name: string) =>
		Number(
			(
				await choices
					.getByRole('radio', { name: new RegExp(`^${name}`) })
					.locator('xpath=..')
					.innerText()
			).match(/\$([\d.]+)k/)?.[1] ?? 'NaN'
		);
	expect(await money('Air cooled')).toBeGreaterThan(await money('Public water'));
});

test('the slides show Texas first, then the UAE', async ({ page }) => {
	test.setTimeout(120_000);
	await page.goto('/water-visible/slides/');
	const status = page.getByRole('navigation', { name: 'Slides' }).getByRole('status');
	await expect(page.getByRole('button', { name: /^Texas7k/ })).toBeVisible({ timeout: 30_000 });
	await expect(page.getByText(TEXAS, { exact: true })).toHaveCount(1);

	await page.keyboard.press('ArrowRight');
	await expect(page.getByRole('heading', { level: 2 })).toHaveText('A synthetic grid of Texas');
	await expect(page.getByText('6,717', { exact: true })).toBeVisible();

	// The water network on the same grid, with where its results come from, once.
	await page.keyboard.press('ArrowRight');
	await expect(page.getByRole('heading', { level: 2 })).toHaveText(
		'Pumps move the water, on the same grid'
	);
	await expect(page.getByText(CHECK, { exact: true })).toHaveCount(1);
	await expect(page.locator('.plate .figures dd').first()).toHaveText(/^[\d,]+$/);

	// The Texas cooling figures, then its costs, from the precomputed day.
	await page.keyboard.press('ArrowRight');
	await expect(page.getByText('Each one for 100 MW of computing, in Round Rock.')).toBeVisible();
	for (let i = 0; i < 4; i++) await page.keyboard.press('ArrowRight');
	await expect(page.getByRole('heading', { level: 2 })).toHaveText(
		'Air saves water, and costs more'
	);
	await expect(page.getByRole('row', { name: /^Air cooled \$[\d,]+ No water$/ })).toBeVisible();
	const texasSlides = Number((await status.innerText()).split(' / ')[0]);

	// The UAE follows, on its own grid and with its own label.
	await page.keyboard.press('ArrowRight');
	await expect(page.getByRole('heading', { level: 2 })).toContainText('drinking water');
	await expect(status).toHaveText(new RegExp(`^${texasSlides + 1} / `));
	await expect(page.getByRole('button', { name: /^UAE/ })).toBeVisible({ timeout: 30_000 });
	await expect(page.getByText(UAE, { exact: true })).toHaveCount(1);
	await expect(page.getByText(TEXAS, { exact: true })).toHaveCount(0);
});

test.describe('on a phone', () => {
	test.use({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true });

	test('a tap on the map attribution button in the slides opens it', async ({ page }) => {
		await page.goto('/water-visible/slides/#2');
		await expect(page.getByRole('heading', { level: 2 })).toHaveText('A synthetic grid of Texas', {
			timeout: 30_000
		});
		const attribution = page.locator('.maplibregl-ctrl-attrib');
		await expect(attribution).not.toHaveClass(/maplibregl-compact-show/);
		const button = page.locator('.maplibregl-ctrl-attrib-button');
		await expect(button).toBeVisible();
		const box = (await button.boundingBox())!;
		await page.touchscreen.tap(box.x + box.width / 2, box.y + box.height / 2);
		await expect(attribution).toHaveClass(/maplibregl-compact-show/);
		await expect(page).toHaveURL(/#2$/);
	});
});
