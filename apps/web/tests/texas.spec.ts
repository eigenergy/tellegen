import { expect, test } from './fixtures/page-errors.js';
import { stubCredit } from './fixtures/basemap.js';
import type { Page } from '@playwright/test';

const TEXAS =
	"Texas7k synthetic grid (Texas A&M). Synthetic water network built from public data. Not the operators' model.";
const CHECK =
	'Water network results from EPANET 2.2, computed ahead of time and checked against WaterModels.jl';
/** Words from the other demo that the Texas one never shows. */
const ELSEWHERE = /desal|uae|gulf|ewec|dewa/i;

/** Everything the page shows, with every collapsed section opened. */
async function shownText(page: Page) {
	return page.evaluate(() => {
		for (const d of document.querySelectorAll('details')) d.open = true;
		return document.body.innerText;
	});
}

test('the Texas page opens at Round Rock with its three cooling choices priced from the day', async ({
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

	// The water network over the day, and the delivery point the cooling water is drawn at.
	await expect(water.getByRole('heading', { name: 'Water network, over the day' })).toBeVisible();
	await expect(water.getByText(CHECK, { exact: true })).toHaveCount(1);
	await expect(water.getByText('Howard Lane Reservoirs and Pump Station')).toBeVisible();

	// Three choices, each with its cost a day at once.
	const choices = water.getByRole('group', { name: 'Cooling' });
	await expect(choices.getByRole('radio')).toHaveCount(3);
	for (const name of ['Air cooled', 'Reclaimed water', 'City water']) {
		await choices.getByRole('radio', { name: new RegExp(`^${name}`) }).check();
		await expect(cost.locator('.big')).toHaveText(/^\$[\d,]+$/);
	}
	await expect(
		water.getByRole('table', { name: 'Cooling choices compared' }).getByRole('row')
	).toHaveCount(4);
	// Air cooling uses more power, so it costs more than city water on this day.
	const money = async (name: string) =>
		Number(
			(
				await choices
					.getByRole('radio', { name: new RegExp(`^${name}`) })
					.locator('xpath=..')
					.innerText()
			).match(/\$([\d.]+)k/)?.[1] ?? 'NaN'
		);
	expect(await money('Air cooled')).toBeGreaterThan(await money('City water'));

	// The city's treatment plants, and nothing from the other demo.
	await water.getByText('Treatment plants', { exact: true }).click();
	await expect(water.getByRole('table', { name: 'Treatment plants' }).getByRole('row')).toHaveCount(
		4
	);
	expect(await shownText(page)).not.toMatch(ELSEWHERE);
});

test('the Texas slides run from the grid to the closing code, all about Texas', async ({
	page
}) => {
	test.setTimeout(120_000);
	// The slides animate water along the supply lines on every frame. On the test runner's
	// software-rendered map that makes each step take seconds, so the animation is stopped.
	await page.emulateMedia({ reducedMotion: 'reduce' });
	await page.goto('/water-visible/texas/slides/');
	await expect(page.getByRole('button', { name: /^Texas7k/ })).toBeVisible({ timeout: 30_000 });
	const heading = page.getByRole('heading', { level: 2 });
	const status = page.getByRole('navigation', { name: 'Slides' }).getByRole('status');
	const total = Number((await status.innerText()).split(' / ')[1]);
	const seen: string[] = [];
	const texts: string[] = [];
	for (let i = 0; i < 20; i++) {
		const h = await heading.innerText();
		if (h === 'Air saves water, and costs more')
			// The costs come from the precomputed day before the slide moves on.
			await expect(
				page.getByRole('row', { name: /^City water \$[\d,]+ [\d,]+ m³$/ })
			).toBeVisible();
		if (seen.at(-1) !== h) seen.push(h);
		texts.push(await page.locator('.story').innerText());
		if ((await status.innerText()) === `${total} / ${total}`) break;
		await page.keyboard.press('ArrowRight');
	}
	expect(seen).toEqual([
		'The water and energy footprint of a data center',
		'A synthetic grid of Texas',
		'Pumps move the water, on the same grid',
		'Three plants treat water from the Highland Lakes',
		'Three ways to cool a data center',
		'Its water is treated and pumped with electricity across the city',
		'Air saves water, and costs more',
		'Try it yourself'
	]);
	for (const text of texts) expect(text).not.toMatch(ELSEWHERE);
	expect(texts.filter((t) => t.includes(TEXAS))).toHaveLength(texts.length);
	await expect(page.getByLabel(/^QR code that opens/)).toBeVisible();
});

test('the Texas slides keep the figures, the line key and the source line', async ({ page }) => {
	// The slides animate water along the supply lines on every frame. On the test runner's
	// software-rendered map that makes each step take seconds, so the animation is stopped.
	await page.emulateMedia({ reducedMotion: 'reduce' });
	await page.goto('/water-visible/texas/slides/#2');
	await expect(page.getByRole('heading', { level: 2 })).toHaveText('A synthetic grid of Texas', {
		timeout: 30_000
	});
	await expect(page.getByText('6,717', { exact: true })).toBeVisible();
	await expect(page.getByLabel('Line colours')).toBeVisible();

	await page.keyboard.press('ArrowRight');
	await expect(page.getByText(CHECK, { exact: true })).toHaveCount(1);
	await expect(page.locator('.plate .figures dd').first()).toHaveText(/^[\d,]+$/);

	await page.keyboard.press('ArrowRight');
	await expect(page.locator('.plate .figures dd').first()).toHaveText('3');

	// The three cooling figures appear one at a time, each drawn with its flows.
	await page.keyboard.press('ArrowRight');
	await expect(page.getByText('Each one for 100 MW of computing, in Round Rock.')).toBeVisible();
	const figures = page.locator('.flows li');
	await expect(figures).toHaveCount(3);
	await expect(figures.locator('svg')).toHaveCount(3);
	await page.keyboard.press('ArrowRight');
	await page.keyboard.press('ArrowRight');
	await expect(page.locator('.flows li.shown')).toHaveCount(3);
	await expect(page.locator('.flows li.shown .name')).toHaveText([
		'Air cooled',
		'City water',
		'Reclaimed water'
	]);
});

test.describe('on a phone', () => {
	test.use({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true });

	test('a tap on the map attribution button in the slides opens it', async ({ page }) => {
		await stubCredit(page);
		// The slides animate water along the supply lines on every frame. On the test runner's
		// software-rendered map that makes each step take seconds, so the animation is stopped.
		await page.emulateMedia({ reducedMotion: 'reduce' });
		await page.goto('/water-visible/texas/slides/#2');
		await expect(page.getByRole('heading', { level: 2 })).toHaveText('A synthetic grid of Texas', {
			timeout: 30_000
		});
		const attribution = page.locator('.maplibregl-ctrl-attrib');
		await expect(attribution).not.toHaveClass(/maplibregl-compact-show/);
		const button = page.locator('.maplibregl-ctrl-attrib-button');
		await expect(button).toBeVisible();
		const box = (await button.boundingBox())!;
		const footer = (await page
			.getByRole('navigation', { name: 'Slides' })
			.locator('..')
			.boundingBox())!;
		expect(footer.y + footer.height).toBeLessThanOrEqual(box.y);
		await page.touchscreen.tap(box.x + box.width / 2, box.y + box.height / 2);
		await expect(attribution).toHaveClass(/maplibregl-compact-show/);
		await expect(page).toHaveURL(/#2$/);
	});
});
