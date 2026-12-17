import type { Page } from '@playwright/test';
import { expect, test } from './fixtures/page-errors.js';
import { CASE3_COORDS, CASE3_PLANNING } from './fixtures/planning-case.js';

function source(name: string, text: string) {
	return { name, mimeType: 'text/plain', buffer: Buffer.from(text) };
}

async function open(page: Page, width: number) {
	await page.setViewportSize({ width, height: 800 });
	await page.context().route(/^https?:\/\/(?!127\.0\.0\.1:)/, (r) => r.abort());
	await page.route('**/api/compute', (r) => r.fulfill({ json: { enabled: false } }));
	await page.route('**/api/cases', (r) => r.fulfill({ json: [] }));
	await page.goto('/');
	await expect(page.getByRole('button', { name: 'Choose files' })).toBeEnabled();
	await page
		.locator('header input[type=file]')
		.setInputFiles([source('triangle.csv', CASE3_COORDS), source('triangle.m', CASE3_PLANNING)]);
	await expect(page.locator('.solvecard')).toHaveAttribute('data-calculation', 'dcopf', {
		timeout: 60_000
	});
}

// Each control and the key are on the page once, wherever the layout puts them.
async function once(page: Page) {
	await expect(page.getByRole('button', { name: 'File', exact: true })).toHaveCount(1);
	await expect(page.getByRole('combobox', { name: 'Calculation' })).toHaveCount(1);
	await expect(page.getByRole('button', { name: 'Show diagram', exact: true })).toHaveCount(1);
	await expect(page.getByRole('combobox', { name: 'Bus lookup' })).toHaveCount(1);
	await expect(page.getByRole('group', { name: 'Branch loading' })).toHaveCount(1);
}

test('a wide window has the network controls in the header and the key on the map', async ({
	page
}) => {
	await open(page, 1440);
	await once(page);
	const tools = page.locator('header').getByRole('group', { name: 'Network' });
	const panel = page.getByRole('complementary', { name: 'Network', exact: true });
	const key = page.getByRole('complementary', { name: 'Map scales' });
	await expect(tools.getByRole('button', { name: 'File', exact: true })).toBeVisible();
	await expect(tools.getByRole('button', { name: 'Show diagram', exact: true })).toBeVisible();
	await expect(page.locator('header').getByRole('combobox', { name: 'Bus lookup' })).toBeVisible();
	await expect(key.getByRole('group', { name: 'Branch loading' })).toBeVisible();
	await expect(panel.getByRole('group', { name: 'Branch loading' })).toHaveCount(0);

	// The registered positions on the channel stay at the colour boundaries.
	const channel = key.getByRole('group', { name: 'Branch loading' });
	await expect(channel).toContainText('90%');
	await expect(channel).toContainText('100%');
	await expect(channel.getByRole('img', { name: 'Active power direction' })).toBeVisible();
	await expect(key).toContainText('max(demand, generation)');
	const bounds = await channel.locator('.channel').boundingBox();
	const amber = await channel.getByText('90%', { exact: true }).boundingBox();
	const red = await channel.getByText('100%', { exact: true }).boundingBox();
	expect((amber!.x + amber!.width - bounds!.x) / bounds!.width).toBeCloseTo(0.72, 2);
	expect((red!.x - bounds!.x) / bounds!.width).toBeCloseTo(0.8, 2);
	const price = key.getByRole('button', { name: 'Price', exact: true });
	await expect(price).toHaveAttribute('aria-pressed', 'true');
	await key.getByRole('button', { name: 'Demand', exact: true }).click();
	await expect(key).toContainText('Demand (MW)');
	await expect(key.locator('.steps')).toContainText('≤0');
	await key.getByRole('button', { name: 'Angle', exact: true }).click();
	await expect(key).toContainText('Voltage angle (rad)');
	const lookup = page.getByRole('combobox', { name: 'Bus lookup' });
	await lookup.fill('2');
	await lookup.press('Enter');
	await expect(page.getByTestId('response-trace')).toBeVisible();
	await expect(key).toContainText('Voltage angle (rad)');
	await expect(key).not.toContainText('Price change');
	await price.click();
	await expect(key).toContainText('Price change ($/MWh per MW)');
	await page.getByRole('button', { name: 'Clear', exact: true }).click();
	await expect(key).toContainText('at every bus');

	// The File menu opens from the keyboard and Escape returns focus to it.
	const file = tools.getByRole('button', { name: 'File', exact: true });
	await file.focus();
	await page.keyboard.press('Enter');
	await expect(page.getByRole('button', { name: 'Save case', exact: true })).toBeVisible();
	await page.keyboard.press('Escape');
	await expect(page.getByRole('button', { name: 'Save case', exact: true })).toBeHidden();
	await expect(file).toBeFocused();

	// The header's calculation solves the case.
	await tools.getByRole('combobox', { name: 'Calculation' }).selectOption('acpf');
	await expect(page.locator('.solvecard')).toHaveAttribute('data-calculation', 'acpf', {
		timeout: 60_000
	});

	// The diagram has its own key, so the map's leaves the page.
	await tools.getByRole('button', { name: 'Show diagram', exact: true }).click();
	await expect(tools.getByRole('button', { name: 'Show map', exact: true })).toBeVisible();
	await expect(key).toHaveCount(0);
});

test('the scales fit between the desktop docks and follow the selected variable', async ({
	page
}) => {
	await open(page, 1280);
	await once(page);
	const tools = page.locator('header').getByRole('group', { name: 'Network' });
	const panel = page.getByRole('complementary', { name: 'Network', exact: true });
	await expect(tools.getByRole('combobox', { name: 'Calculation' })).toBeVisible();
	const scales = page.getByRole('complementary', { name: 'Map scales' });
	await expect(scales).toBeVisible();
	await expect(panel.getByRole('group', { name: 'Branch loading' })).toHaveCount(0);
	const variable = scales.getByRole('combobox', { name: 'Bus color' });
	await variable.selectOption('angle');
	await expect(scales).toContainText('Voltage angle (rad)');

	// Beside the controls the bar has no room for Docs: the Menu has it.
	const header = page.locator('header');
	const menu = header.getByRole('button', { name: 'Menu', exact: true });
	await expect(header.getByRole('button', { name: /^Commands/ })).toBeVisible();
	await expect(header.getByRole('link', { name: 'Docs', exact: true })).toBeHidden();
	await menu.click();
	await expect(page.getByRole('menuitem', { name: 'Docs', exact: true })).toBeVisible();
	await page.keyboard.press('Escape');

	// At the narrowest width that has the controls, the bar ends inside the window.
	await page.setViewportSize({ width: 1180, height: 800 });
	await expect(tools.getByRole('combobox', { name: 'Calculation' })).toBeVisible();
	const box = await menu.boundingBox();
	expect(box!.x + box!.width).toBeLessThanOrEqual(1180);
	await page.setViewportSize({ width: 961, height: 510 });
	await expect(scales).toHaveCount(0);
	await expect(panel.getByRole('group', { name: 'Branch loading' })).toBeVisible();
	await expect(panel).toContainText('Voltage angle (rad)');
	await page.setViewportSize({ width: 390, height: 811 });
	await expect(panel.getByRole('button', { name: 'Angle', exact: true })).toHaveAttribute(
		'aria-pressed',
		'true'
	);
	expect(await panel.evaluate((el) => el.scrollWidth <= el.clientWidth + 1)).toBe(true);
	await expect(page.getByRole('button', { name: 'Map tiles' })).toBeInViewport();
});

test('a narrow desktop keeps the controls and the scale together in the Network panel', async ({
	page
}) => {
	await open(page, 1000);
	await once(page);
	const panel = page.getByRole('complementary', { name: 'Network', exact: true });
	await expect(page.locator('header').getByRole('group', { name: 'Network' })).toHaveCount(0);
	await expect(page.getByRole('complementary', { name: 'Map scales' })).toHaveCount(0);
	await expect(panel.getByRole('button', { name: 'File', exact: true })).toBeVisible();
	await expect(panel.getByRole('combobox', { name: 'Calculation' })).toBeVisible();
	await expect(panel.getByRole('button', { name: 'Show diagram', exact: true })).toBeVisible();
	await expect(panel.getByRole('combobox', { name: 'Bus lookup' })).toBeVisible();
	await expect(panel.getByRole('group', { name: 'Branch loading' })).toBeVisible();
});

/** Read a few pixels at the center of the cue before moving the mouse.
 * Pointer movement can redraw a stale canvas and mask a projection error.
 * Michigan has a positive, uniform price response here, so the marker
 * at the center of the blue outline must be purple. */
async function windsorPainted(page: Page) {
	const cue = await page.locator('.selected-bus-cue').boundingBox();
	if (!cue) return false;
	const x = Math.round(cue.x + cue.width / 2);
	const y = Math.round(cue.y + cue.height / 2);
	const { width, height } = page.viewportSize()!;
	if (x < 20 || y < 65 || x > width - 20 || y > height - 20) return false;
	const free = await page.evaluate(
		({ x, y }) => Boolean(document.elementFromPoint(x, y)?.closest('.maplibregl-canvas')),
		{ x, y }
	);
	if (!free) return false;
	const png = await page.screenshot({ clip: { x: x - 2, y: y - 2, width: 4, height: 4 } });
	return page.evaluate(async (base64) => {
		const bytes = Uint8Array.from(atob(base64), (char) => char.charCodeAt(0));
		const img = await createImageBitmap(new Blob([bytes], { type: 'image/png' }));
		const canvas = new OffscreenCanvas(img.width, img.height);
		const context = canvas.getContext('2d')!;
		context.drawImage(img, 0, 0);
		const { data } = context.getImageData(0, 0, img.width, img.height);
		img.close();
		let count = 0;
		for (let i = 0; i < data.length; i += 4) {
			if (data[i] > data[i + 1] + 3 && data[i + 2] > data[i + 1] + 12 && data[i + 1] < 190) count++;
		}
		return count > data.length / 8;
	}, png.toString('base64'));
}

test('the selected bus stays on its marker through desktop and phone resizes with the basemap offline', async ({
	page
}) => {
	await page.context().route(/^https?:\/\/(?!127\.0\.0\.1:)/, (r) => r.abort());
	await page.emulateMedia({ colorScheme: 'light', reducedMotion: 'reduce' });
	await page.setViewportSize({ width: 1280, height: 752 });
	await page.goto('/');
	await expect(page.getByRole('button', { name: 'Choose files' })).toBeEnabled();
	await page.getByRole('button', { name: 'Generate', exact: true }).click();
	await page.getByRole('button', { name: 'Open grid', exact: true }).click();
	await expect(page.locator('.solvecard')).toHaveAttribute('data-calculation', 'dcopf', {
		timeout: 60000
	});
	const lookup = page.locator('#bus-lookup-input');
	await lookup.fill('2');
	await lookup.press('Enter');
	await expect(page.getByTestId('response-trace')).toBeVisible();
	await expect(page.getByText('Windsor', { exact: true }).first()).toBeVisible();
	for (const [width, height] of [
		[961, 510],
		[390, 811],
		[1440, 840]
	]) {
		await page.setViewportSize({ width, height });
		await expect
			.poll(() => windsorPainted(page), { message: 'Windsor at ' + width + ' px' })
			.toBe(true);
		const cue = (await page.locator('.selected-bus-cue').boundingBox())!;
		await page.mouse.move(cue.x + cue.width / 2, cue.y + cue.height / 2);
		await expect(page.locator('.deck-tooltip')).toContainText(/Bus 2.*Windsor/);
		await page.mouse.move(4, 4);
	}
});

test('saved and live results share one price, angle and demand scale', async ({ page }) => {
	await open(page, 1440);
	const caseName = await page.locator('header .case-name').innerText();
	expect(caseName).toBe('case3test');
	const key = page.getByRole('complementary', { name: 'Map scales' });
	await key.getByRole('button', { name: 'Demand', exact: true }).click();
	const demand = await key.locator('.steps').innerText();
	await page.getByRole('button', { name: 'Saved studies', exact: true }).click();
	await page.getByRole('button', { name: 'Save study', exact: true }).click();
	await expect(page.getByText('1 saved state', { exact: true })).toBeVisible();
	const show = page.getByRole('button', { name: 'Show on map', exact: true });
	if (await show.isVisible()) await show.click();
	await page.getByRole('button', { name: 'Network', exact: true }).click();
	const details = page.getByRole('region', { name: 'Saved network details' });
	await expect(details).toBeVisible();
	await expect(page.locator('header .case-detail')).toHaveText('Saved study');
	await expect(page.locator('header .case-name')).toHaveText(caseName);
	await expect(details.locator('[data-tour="learn-more"]')).toBeVisible();
	await expect(key.getByRole('button', { name: 'Demand', exact: true })).toHaveAttribute(
		'aria-pressed',
		'true'
	);
	await expect(key.locator('.steps')).toHaveText(demand);
	await key.getByRole('button', { name: 'Price', exact: true }).click();
	await expect(key).toContainText('at every bus');
	await key.getByRole('button', { name: 'Angle', exact: true }).click();
	await expect(key).toContainText('Voltage angle (rad)');
	const pick = details.getByRole('combobox', { name: 'Bus lookup' });
	await pick.fill('2');
	await pick.press('Enter');
	await expect(details).toContainText(/Voltage angle.*rad/);
	await expect(details).toContainText(/\d+\.\d\d \$\/MWh/);
	await expect(page.getByLabel('Demand delta at selected bus')).toHaveCount(0);
	await expect(page.getByTestId('response-trace')).toHaveCount(0);
	await page.setViewportSize({ width: 961, height: 510 });
	await expect(key).toHaveCount(0);
	await expect(details).toContainText('Voltage angle (rad)');
	await details.getByRole('button', { name: 'Return to live case' }).click();
	await expect(details).toHaveCount(0);
});
