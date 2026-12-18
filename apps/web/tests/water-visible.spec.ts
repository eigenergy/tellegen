import { expect, test } from './fixtures/page-errors.js';
import type { Locator, Page } from '@playwright/test';

const SYNTHETIC = "Synthetic network built from public data. Not the operators' model.";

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

const money = (text: string | null) => Number((text ?? '').replace(/[$,]/g, ''));
/** A result's figure, once every hour of the day is solved. */
async function figure(results: Locator, label: string) {
	const value = results.getByText(label, { exact: true }).locator('xpath=following-sibling::dd[1]');
	await expect(value).not.toContainText('of 24 hours');
	return value.locator('.big');
}

test('the page opens with a data center placed and its cooling choices compared', async ({
	page
}) => {
	// Each cooling change runs the hourly model again. Keep the assertion deadlines.
	test.setTimeout(120_000);
	await page.goto('/water-visible/uae/');
	const water = page.getByRole('complementary', { name: 'Water', exact: true });
	// The Network panel is engineering detail: closed here, and it stays closed below.
	const network = page.getByRole('complementary', { name: 'Network', exact: true });
	await expect(network).toBeHidden();

	await expect(water.getByText('Data center 1')).toBeVisible();
	await expect(water).toContainText('Abu Dhabi, substation 96');
	const choices = water.getByRole('group', { name: 'Cooling' });
	await expect(choices.getByRole('radio')).toHaveCount(4);
	await expect(choices.getByRole('radio', { name: /^Public water/ })).toBeChecked();

	// The brief's hand check: 100 MW of computing at 1.25 is 125 MW at the site, and
	// 125,000 kW for 24 hours at 1.8 L/kWh is 5,400 m³ of water a day.
	const results = water.locator('[data-tour="results"]');
	await expect(results).toContainText('125 at the site');
	await expect(await figure(results, 'Water a day')).toHaveText(/^5,400\s*m³$/);
	const cost = await figure(results, 'Cost a day');
	// A day of 24 hourly solves: give it time on a busy CI runner.
	await expect(cost).toHaveText(/^\$[\d,]+$/, { timeout: 60_000 });
	const evaporative = money(await cost.textContent());
	expect(Math.abs(evaporative - 113722)).toBeLessThan(2);

	// Air takes no water and more electricity, and costs more.
	const compare = water.getByRole('table', { name: 'Cooling choices compared' });
	const cells = (name: string) =>
		compare.getByRole('row', { name: new RegExp(`^${name}`) }).getByRole('cell');
	await expect(cells('Air cooled').nth(2)).toHaveText(/^\$[\d.]+k\s*$/);
	await expect(cells('Air cooled').nth(1)).toHaveText(/^0\s*$/);
	await expect(
		water.getByText('Air cooling is cheaper when water costs more than').locator('..')
	).toContainText(/\$\d+\.\d{2}\/m³/);
	await expect(water.getByText('Electricity cost').locator('..')).toContainText(/\$\d+\.\d{2}/);

	// Choosing air changes the results and the map's case at once.
	await choices.getByRole('radio', { name: /^Air cooled/ }).check();
	await expect(compare.getByRole('row', { name: /^Air cooled/ })).toHaveAttribute(
		'aria-current',
		'true'
	);
	await expect(await figure(results, 'Water a day')).toHaveText(/^0\s*m³$/);
	await expect
		.poll(async () => money(await (await figure(results, 'Cost a day')).textContent()))
		.toBeGreaterThan(evaporative);
	await expect(page.getByRole('button', { name: 'UAE Local Edited' })).toBeVisible();

	// The computing load takes an exact value.
	const load = water.getByRole('spinbutton', { name: 'Computing load, MW' });
	await load.fill('200');
	await load.press('Enter');
	await expect(results).toContainText('280 at the site');
	await expect(water.getByRole('slider', { name: 'Computing load' })).toHaveValue('200');

	// Plants and assumptions are one click away, each assumption with its source.
	await water.getByText('Water plants', { exact: true }).click();
	const plant = water.getByRole('row', { name: /Umm Al Nar/ });
	await expect(plant.getByRole('cell').last()).toHaveText(/^\d+\.\d{3}$/);
	await plant.click();
	await expect(plant).toHaveAttribute('aria-current', 'true');
	await expect(network).toBeHidden();
	await water.getByText('Assumptions', { exact: true }).click();
	// The two power ratios have no source; the water figure is named for what it is.
	for (const ratio of ['evaporative', 'air'])
		await expect(
			water.locator('.assumption', { hasText: `Site power per MW of computing, ${ratio}` })
		).toContainText('Assumption');
	await expect(water.getByRole('link', { name: '2016 US average (LBNL)' })).toBeVisible();
	await expect(water.getByText('Desalination and pumping by delivery point')).toBeVisible();
	await expect(water.getByText(SYNTHETIC)).toHaveCount(1);
	await expect(water.getByRole('spinbutton', { name: 'Own desalination electricity' })).toHaveValue(
		'3.5'
	);
	await expect(
		water.getByText('Links and transformers added to bridge gaps in the map')
	).toBeVisible();

	// Reset brings back the opening state.
	await water.getByRole('button', { name: 'Reset' }).click();
	await expect(choices.getByRole('radio', { name: /^Public water/ })).toBeChecked();
	await expect(load).toHaveValue('100');
	// The day solves again after the reset.
	await expect
		.poll(
			async () =>
				Math.abs(money(await (await figure(results, 'Cost a day')).textContent()) - 113722),
			{ timeout: 60_000 }
		)
		.toBeLessThan(2);
});

test('data centers are placed from the action bar, several at once, and removed', async ({
	page
}) => {
	// This workflow runs the coupled demo at startup, after placement, after
	// each removal and on reset. Keep the individual action deadlines.
	test.setTimeout(120_000);
	await page.goto('/water-visible/uae/');
	const water = page.getByRole('complementary', { name: 'Water', exact: true });
	const bar = page.getByRole('toolbar', { name: 'Map actions' });
	const place = bar.getByRole('button', { name: /^(Place data center|Cancel)/ });
	await expect(place).toBeEnabled();
	await expect(bar).toContainText('Demand');
	await expect(water.getByText('Data center 1')).toBeVisible();

	// A wide map already shows electrical scales. Keep the water symbols beside the action.
	await page.setViewportSize({ width: 1600, height: 900 });
	await expect(page.getByRole('complementary', { name: 'Map scales' })).toBeVisible();
	await expect(bar).toContainText('Water main');
	await expect(bar).not.toContainText('Demand');
	await expect(bar).not.toContainText('Near limit');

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

	await water.getByText('Water plants', { exact: true }).click();
	await water.getByRole('row', { name: /^Jebel Ali / }).click();
	await placeNearSelectedBus(page);
	await expect(water.getByRole('button', { name: 'Data center 1', exact: true })).toBeVisible();
	await expect(water.getByRole('button', { name: 'Data center 2', exact: true })).toHaveAttribute(
		'aria-pressed',
		'true'
	);
	await expect(water.getByRole('button', { name: 'Data center 2', exact: true })).toContainText(
		'Jebel Ali'
	);
	await expect(water.getByText('All 2 data centers')).toBeVisible();

	// The selected one is removed from the bar, the other from the panel.
	await bar.getByRole('button', { name: 'Remove data center 2' }).click();
	await expect(water.getByRole('button', { name: 'Data center 2', exact: true })).toHaveCount(0);
	await bar.getByRole('button', { name: 'Remove data center 1' }).click();
	await expect(water.getByText('No data center placed')).toBeVisible();
	await expect(page.getByRole('button', { name: 'UAE Local Edited' })).toHaveCount(0);
	await water.getByRole('button', { name: 'Reset' }).click();
	await expect(water.getByText('Data center 1')).toBeVisible();
});

test('on a phone the sheet opens on the cooling choices, with the results below them', async ({
	page
}) => {
	await page.setViewportSize({ width: 390, height: 844 });
	await page.goto('/water-visible/uae/');
	const water = page.getByRole('complementary', { name: 'Water', exact: true });
	const choices = water.getByRole('group', { name: 'Cooling' });
	await expect(choices.getByRole('radio', { name: /^Public water/ })).toBeChecked();
	const fits = async (locator: Locator) => {
		const box = (await locator.boundingBox())!;
		return box.y >= 0 && box.y + box.height <= 844 && box.x >= 0 && box.x + box.width <= 390;
	};
	expect(await fits(choices)).toBe(true);
	// The four tiles fill most of it; the results start on the same screen.
	const results = (await water.locator('[data-tour="results"]').boundingBox())!;
	expect(results.y + 24).toBeLessThanOrEqual(844);
	expect(await fits(page.getByRole('button', { name: 'Place data center' }))).toBe(true);
	for (const radio of await choices.locator('label').all())
		expect((await radio.boundingBox())!.height).toBeGreaterThanOrEqual(44);
	expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);

	// The solver can fill in the scale after first paint. Even the narrowest
	// layout must keep both controls inside their toolbar and clear of zoom.
	await page.setViewportSize({ width: 320, height: 670 });
	const bar = page.getByRole('toolbar', { name: 'Map actions' });
	await expect(bar).toContainText('Demand');
	const remove = bar.getByRole('button', { name: 'Remove data center 1' });
	await expect(remove).toBeVisible();
	await expect
		.poll(() =>
			bar.evaluate((element) => {
				const bounds = element.getBoundingClientRect();
				return [...element.querySelectorAll('button')].every((button) => {
					const box = button.getBoundingClientRect();
					return box.height >= 44 && box.left >= bounds.left && box.right <= bounds.right;
				});
			})
		)
		.toBe(true);
});

test.describe('compact map placement', () => {
	// The coupled model and software-rendered map share a runner across
	// three rotations. Keep the same per-step limits as on desktop.
	test.describe.configure({ timeout: 120_000 });
	test.use({ hasTouch: true, viewport: { width: 640, height: 360 } });

	test('Network cancels placement when it hides the placement controls', async ({ page }) => {
		await page.setViewportSize({ width: 320, height: 568 });
		await page.goto('/water-visible/uae/');
		const button = (name: string) => page.getByRole('button', { name, exact: true });
		const water = page.getByRole('complementary', { name: 'Water', exact: true });
		await water.getByText('Water plants', { exact: true }).tap();
		await water.getByRole('row', { name: /^Jebel Ali / }).tap();
		await button('Place data center').tap();
		const cue = page.getByRole('status').filter({ hasText: 'a substation to place a data center' });
		await expect(cue).toBeVisible();
		const network = page.getByRole('complementary', { name: 'Network', exact: true });
		await button('Network').tap();
		await expect(network).toBeVisible();
		await expect(cue).toHaveCount(0);
		await button('Network').tap();
		await expect(network).toBeHidden();
		await expect(button('Place data center')).toHaveAttribute('aria-pressed', 'false');
		const bus = page.locator('.selected-bus-cue');
		await expect(bus).toBeInViewport();
		const point = (await bus.boundingBox())!;
		await page.touchscreen.tap(point.x + point.width / 2, point.y + point.height / 2);
		if (!(await water.isVisible())) await button('Water').tap();
		await expect(water).toBeVisible();
		await expect(button('Data center 2')).toHaveCount(0);
	});

	test('the placement instruction and Cancel stay above the sheet and below the header', async ({
		page
	}) => {
		await page.goto('/water-visible/uae/');
		const bar = page.getByRole('toolbar', { name: 'Map actions' });
		const water = page.getByRole('complementary', { name: 'Water', exact: true });
		const place = bar.getByRole('button', { name: 'Place data center', exact: true });
		const cancel = bar.getByRole('button', { name: 'Cancel', exact: true });
		const cue = page.getByRole('status').filter({ hasText: 'a substation to place a data center' });
		const handle = page.locator('.sheet-handle');
		await expect(bar).toContainText('Demand');
		for (const [width, height] of [
			[640, 360],
			[320, 568],
			[390, 844]
		]) {
			await page.setViewportSize({ width, height });
			await expect(place).toBeEnabled();
			await place.tap();
			await expect(cue).toBeVisible();
			await expect(cancel).toBeVisible();
			await expect
				.poll(async () => {
					const action = (await cancel.boundingBox())!;
					const message = (await cue.boundingBox())!;
					const grip = (await handle.boundingBox())!;
					const header = (await page.locator('header.over-map').boundingBox())!;
					return (
						message.y >= header.y + header.height &&
						message.y + message.height <= action.y &&
						action.y + action.height <= grip.y &&
						action.x >= 0 &&
						action.x + action.width <= width
					);
				})
				.toBe(true);
			// A touch browser can leave hover active until the next tap.
			await cancel.hover();
			await expect
				.poll(() =>
					cancel.evaluate((button) => {
						const pixel = new OffscreenCanvas(1, 1).getContext('2d')!;
						const paint = (color: string) => {
							pixel.fillStyle = color;
							pixel.fillRect(0, 0, 1, 1);
							const [r, g, b] = Array.from(pixel.getImageData(0, 0, 1, 1).data, (channel) => {
								const v = channel / 255;
								return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
							});
							return 0.2126 * r + 0.7152 * g + 0.0722 * b;
						};
						// Include the toolbar under the translucent pressed fill.
						paint(getComputedStyle(button.closest('[role=toolbar]')!).backgroundColor);
						const style = getComputedStyle(button);
						const background = paint(style.backgroundColor);
						const text = paint(style.color);
						return (Math.max(text, background) + 0.05) / (Math.min(text, background) + 0.05);
					})
				)
				.toBeGreaterThanOrEqual(4.5);
			await cancel.tap();
			await expect(cue).toHaveCount(0);
			await expect(water).toBeVisible();
		}
	});
});

test('the slides drive the live grid', async ({ page }) => {
	test.setTimeout(240_000);
	// The software-rendered map shares the test runner's CPU with the hourly solves.
	await page.emulateMedia({ reducedMotion: 'reduce' });
	// Tours on, as for a first visit: the slides still open without one.
	await page.addInitScript(() => localStorage.removeItem('tellegen.tours'));
	await page.goto('/water-visible/uae/slides/');
	const slides = page.getByRole('navigation', { name: 'Slides' });
	const status = slides.getByRole('status');
	await expect(
		page.getByRole('heading', { name: 'The water and energy footprint of a data center' })
	).toBeVisible();
	await expect(page.getByText('Water network solver: Frederik Geth')).toBeVisible();
	await expect(page.getByRole('link', { name: 'maptogrid.com' })).toHaveAttribute(
		'href',
		'https://maptogrid.com'
	);
	// The case loads behind the title; the map slides need it.
	await expect(page.getByRole('button', { name: 'UAE Local' })).toBeVisible();
	await expect(page.getByRole('link', { name: '© OpenStreetMap contributors' })).toBeVisible();
	await expect(page.getByText(SYNTHETIC)).toBeVisible();
	await expect(page.getByText(SYNTHETIC)).toHaveCount(1);
	// The first-visit tour belongs to the page, never to the slides.
	await expect(page.getByRole('dialog')).toHaveCount(0);

	await page.keyboard.press('ArrowRight');
	await expect(status).toHaveText('2 / 7');
	await expect(page.getByRole('heading', { level: 2 })).toContainText('drinking water');

	// The four cooling figures appear one at a time on one slide.
	await page.keyboard.press('PageDown');
	await expect(status).toHaveText('3 / 7');
	await expect(page.getByText('No water, 140 MW at the site')).toBeVisible();
	await expect(page.getByText('5,400 m³ a day from the public plants')).toBeHidden();
	await page.keyboard.press(' ');
	await page.keyboard.press(' ');
	await page.keyboard.press(' ');
	await expect(status).toHaveText('3 / 7');
	await expect(page.getByText('5,400 m³ a day of treated wastewater')).toBeVisible();

	// Placing the data center edits the case the map shows.
	await page.keyboard.press('ArrowRight');
	await expect(status).toHaveText('4 / 7');
	await expect(page.getByRole('button', { name: 'UAE Local Edited' })).toBeVisible();
	await expect(page.getByText('MW for desalination and pumping')).toBeVisible();

	// The costs come from the day's solves.
	await page.keyboard.press('ArrowRight');
	await expect(status).toHaveText('5 / 7');
	const costs = page.getByRole('table', { name: /Added to the cost of running the grid/ });
	for (const cooling of ['Public water', 'Air cooled']) {
		const row = costs.getByRole('row', { name: new RegExp(`^${cooling} `) });
		await expect(row.getByRole('cell').first()).toHaveText(/^\s*\$[\d,]+\s*$/, { timeout: 60_000 });
	}
	await expect(
		page.getByText(/cheaper only when water costs more than \$2\.38 a cubic meter/)
	).toBeVisible();
	await expect(page.getByRole('row', { name: /^Air cooled \$[\d,]+ No water$/ })).toBeVisible();

	await page.keyboard.press('ArrowRight');
	await expect(status).toHaveText('6 / 7');
	await expect(page.getByText('A day in Dubai')).toBeVisible();

	// The last slide opens the live demo from a phone.
	await page.keyboard.press('End');
	await expect(status).toHaveText('7 / 7');
	await expect(page).toHaveURL(/#10$/);
	await expect(page.getByRole('link', { name: 'tellegen.dev/water-visible' })).toBeVisible();
	await expect(
		page.getByRole('img', { name: 'QR code that opens https://tellegen.dev/water-visible' })
	).toBeVisible();
	await expect(slides.getByRole('button', { name: 'Next' })).toBeDisabled();

	// A reload comes back to the same slide.
	await page.reload();
	await expect(status).toHaveText('7 / 7');
});
