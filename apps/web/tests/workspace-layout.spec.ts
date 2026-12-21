import type { Page } from '@playwright/test';
import { expect, test } from './fixtures/page-errors.js';
import { calculationControl } from './fixtures/calculation.js';
import { chooseMenu, openMenu } from './fixtures/chrome.js';
import { CASE3_COORDS, CASE3_PLANNING } from './fixtures/planning-case.js';

function source(name: string, text: string) {
	return { name, mimeType: 'text/plain', buffer: Buffer.from(text) };
}

async function open(page: Page, width: number, height = 800) {
	await page.setViewportSize({ width, height });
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

const network = (page: Page) => page.getByRole('complementary', { name: 'Network', exact: true });
const inspector = (page: Page) =>
	page.getByRole('complementary', { name: 'Selection', exact: true });

async function selectBus(page: Page, id: string) {
	const lookup = page.getByRole('combobox', { name: 'Bus lookup', exact: true });
	await lookup.fill(id);
	await lookup.press('Enter');
}

test('the desktop menu bar leaves the scales and their controls on the map', async ({ page }) => {
	await open(page, 1440);
	const header = page.locator('header');
	const bar = header.getByRole('menubar');
	const key = page.getByRole('complementary', { name: 'Map scales' });
	await expect(bar.getByRole('menuitem')).toHaveText([
		'File',
		'Edit',
		'View',
		'Calculation',
		'Help'
	]);
	// The menu bar replaces the single Menu, the File drop-down, the calculation
	// select and the Docs link.
	await expect(header.getByRole('button', { name: 'Menu', exact: true })).toHaveCount(0);
	await expect(page.getByRole('combobox', { name: 'Calculation' })).toHaveCount(0);
	await expect(page.getByRole('button', { name: 'File', exact: true })).toHaveCount(0);
	await expect(header.getByRole('link', { name: 'Docs', exact: true })).toHaveCount(0);
	// The header keeps the diagram switch, the bus lookup and Commands.
	await expect(header.getByRole('button', { name: 'Show diagram', exact: true })).toBeVisible();
	await expect(header.getByRole('combobox', { name: 'Bus lookup' })).toBeVisible();
	await expect(header.getByRole('button', { name: /^Commands/ })).toBeVisible();
	await expect(header.locator('.case-button')).toContainText('case3test');
	await calculationControl(page).named('DC OPF');
	// The Network panel has the result, not the controls.
	await expect(network(page).getByRole('button', { name: 'Show diagram' })).toHaveCount(0);
	await expect(network(page).getByRole('combobox', { name: 'Bus lookup' })).toHaveCount(0);
	await expect(key.getByRole('group', { name: 'Branch loading' })).toBeVisible();
	await expect(network(page).getByRole('group', { name: 'Branch loading' })).toHaveCount(0);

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
});

test('the map scales leave space beside the dock and collapse without losing the selected variable', async ({
	page
}) => {
	await open(page, 1600);
	const scales = page.getByRole('complementary', { name: 'Map scales' });
	const tabs = page.locator('.panel-toolbar');
	const demand = scales.getByRole('button', { name: 'Demand', exact: true });
	await demand.click();
	const box = (await scales.boundingBox())!;
	const left = (await tabs.boundingBox())!;
	expect(left.height).toBeGreaterThanOrEqual(44);
	expect(box.x).toBeGreaterThan(left.x + left.width + 12);
	expect(box.width).toBeLessThan(900);
	expect(box.height).toBeLessThan(90);
	await scales.getByRole('button', { name: 'Hide map scales' }).click();
	await expect(demand).toHaveCount(0);
	expect((await scales.boundingBox())!.width).toBeLessThan(140);
	await scales.getByRole('button', { name: 'Show map scales' }).click();
	await expect(demand).toHaveAttribute('aria-pressed', 'true');
});

test('the menu bar works from the keyboard', async ({ page }) => {
	await open(page, 1440);
	const bar = page.locator('header').getByRole('menubar');
	const title = (name: string) => bar.getByRole('menuitem', { name, exact: true });
	const menu = (name: string) => page.getByRole('menu', { name, exact: true });

	// The bar is one tab stop; arrows move along it without opening a menu.
	await title('File').focus();
	await page.keyboard.press('ArrowRight');
	await expect(title('Edit')).toBeFocused();
	await expect(menu('Edit')).toHaveCount(0);
	await page.keyboard.press('ArrowLeft');
	await expect(title('File')).toBeFocused();

	// Enter opens a menu on its first row; Down and End move through the rows.
	await page.keyboard.press('Enter');
	const file = menu('File');
	await expect(file.getByRole('menuitem', { name: 'Open case file…', exact: true })).toBeFocused();
	await page.keyboard.press('End');
	await expect(file.getByRole('menuitem', { name: 'Remove case', exact: true })).toBeFocused();
	// A letter jumps to the next row that starts with it.
	await page.keyboard.press('e');
	const exportAs = file.getByRole('menuitem', { name: 'Export as', exact: true });
	await expect(exportAs).toBeFocused();
	// Right opens a submenu; Left closes it and returns to its row.
	await page.keyboard.press('ArrowRight');
	const formats = menu('Export as');
	await expect(formats.getByRole('menuitem').first()).toBeFocused();
	await expect(formats.getByRole('menuitem', { name: 'MATPOWER (.m)', exact: true })).toBeVisible();
	await page.keyboard.press('ArrowLeft');
	await expect(formats).toHaveCount(0);
	await expect(exportAs).toBeFocused();

	// With a menu open, Right on a plain row opens the next menu.
	await page.keyboard.press('Home');
	await page.keyboard.press('ArrowRight');
	await expect(file).toHaveCount(0);
	const edit = menu('Edit');
	await expect(edit.getByRole('menuitem', { name: 'Clear selection', exact: true })).toBeFocused();
	// A row that cannot run now says so and stays in place.
	await expect(
		edit.getByRole('menuitem', { name: 'Clear selection', exact: true })
	).toHaveAttribute('aria-disabled', 'true');
	await page.keyboard.press('Enter');
	await expect(edit).toBeVisible();
	// Escape closes the menu and focus returns to its title.
	await page.keyboard.press('Escape');
	await expect(edit).toHaveCount(0);
	await expect(title('Edit')).toBeFocused();

	// A click outside closes an open menu.
	await title('View').click();
	await expect(menu('View')).toBeVisible();
	await page.locator('.maplibregl-canvas').click({ position: { x: 700, y: 600 } });
	await expect(menu('View')).toHaveCount(0);

	// A shortcut that moves focus elsewhere closes the open menu behind it.
	await title('File').click();
	await expect(menu('File')).toBeVisible();
	await page.keyboard.press('ControlOrMeta+k');
	await expect(page.getByPlaceholder('Type a command…')).toBeFocused();
	await expect(menu('File')).toHaveCount(0);
});

test.describe('on a touch screen', () => {
	test.use({ hasTouch: true });

	test('a short viewport can reach the last command in Menu', async ({ page }) => {
		await open(page, 512, 260);
		const trigger = page.locator('header').getByRole('button', { name: 'Menu', exact: true });
		// Commands moves out of Menu on wider screens. Focus the first visible item.
		for (const [width, height] of [
			[512, 260],
			[1024, 382]
		]) {
			await page.setViewportSize({ width, height });
			await trigger.tap();
			const menu = page.getByRole('menu', { name: 'Menu', exact: true });
			await expect(menu).toBeVisible();
			const items = menu.getByRole('menuitem');
			await expect(items.first()).toBeFocused();
			await page.keyboard.press('End');
			const last = items.last();
			await expect(last).toBeFocused();
			await expect(last).toBeInViewport({ ratio: 1 });
			const box = (await menu.boundingBox())!;
			expect(box.y + box.height).toBeLessThanOrEqual(height);
			await page.keyboard.press('Escape');
			await expect(trigger).toBeFocused();
		}
	});

	test('a tap on another title switches menus', async ({ page }) => {
		await open(page, 1180, 820);
		const bar = page.locator('header').getByRole('menubar');
		const title = (name: string) => bar.getByRole('menuitem', { name, exact: true });
		await title('File').tap();
		await expect(title('File')).toHaveAttribute('aria-expanded', 'true');
		await title('Edit').tap();
		await expect(title('Edit')).toHaveAttribute('aria-expanded', 'true');
		await expect(title('File')).toHaveAttribute('aria-expanded', 'false');
		await expect(bar.getByRole('menu', { name: 'Edit', exact: true })).toBeVisible();
		// A second tap on the open title closes it.
		await title('Edit').tap();
		await expect(bar.getByRole('menu')).toHaveCount(0);
	});
});

test('the menus run the calculation, switch the canvas and list every panel', async ({ page }) => {
	await open(page, 1440);
	const header = page.locator('header');
	const key = page.getByRole('complementary', { name: 'Map scales' });

	// Calculation marks the one on screen and runs another.
	const calculations = await openMenu(page, 'Calculation');
	await expect(
		calculations.getByRole('menuitemradio', { name: 'DC OPF', exact: true })
	).toHaveAttribute('aria-checked', 'true');
	await calculations.getByRole('menuitemradio', { name: 'AC power flow', exact: true }).click();
	await expect(calculations).toHaveCount(0);
	await expect(page.locator('.solvecard')).toHaveAttribute('data-calculation', 'acpf', {
		timeout: 60_000
	});
	await calculationControl(page).is('acpf');
	await calculationControl(page).idle();

	// View lists the panels and shows which are open.
	const view = await openMenu(page, 'View');
	const networkRow = view.getByRole('menuitemcheckbox', { name: 'Network', exact: true });
	await expect(networkRow).toHaveAttribute('aria-checked', 'true');
	await networkRow.click();
	await expect(network(page)).toBeHidden();
	await chooseMenu(page, 'View', 'Network', 'menuitemcheckbox');
	await expect(network(page)).toBeVisible();

	// The diagram has its own key, so the map's leaves the page. The header's
	// switch and the View menu show the same state.
	await chooseMenu(page, 'View', 'Single-line diagram', 'menuitemradio');
	await expect(header.getByRole('button', { name: 'Show map', exact: true })).toBeVisible();
	await expect(key).toHaveCount(0);
	await header.getByRole('button', { name: 'Show map', exact: true }).click();
	const again = await openMenu(page, 'View');
	await expect(again.getByRole('menuitemradio', { name: 'Map', exact: true })).toHaveAttribute(
		'aria-checked',
		'true'
	);
	await page.keyboard.press('Escape');

	// Help has the docs.
	const help = await openMenu(page, 'Help');
	await expect(help.getByRole('menuitem', { name: 'Docs', exact: true })).toHaveAttribute(
		'target',
		'_blank'
	);
});

test('a selection opens an inspector beside the element and leaves the Network panel alone', async ({
	page
}) => {
	await open(page, 1440);
	const panel = network(page);
	await expect(inspector(page)).toHaveCount(0);
	const before = await panel.boundingBox();

	await selectBus(page, '2');
	await expect(inspector(page).getByTestId('sensitivity-title')).toHaveText('Bus 2');
	await expect(inspector(page).getByLabel('Demand delta at selected bus')).toBeVisible();
	// The panel keeps the result and its size: the selection is not in it.
	await expect(panel.getByTestId('sensitivity-title')).toHaveCount(0);
	await expect(panel.getByLabel('Demand delta at selected bus')).toHaveCount(0);
	expect(await panel.boundingBox()).toEqual(before);

	// The inspector is beside the bus the map marks, clear of the panel and inside the window.
	const beside = async () => {
		const cue = (await page.locator('.selected-bus-cue').boundingBox())!;
		const box = (await inspector(page).boundingBox())!;
		const bus = { x: cue.x + cue.width / 2, y: cue.y + cue.height / 2 };
		return {
			box,
			bus,
			gap: Math.min(Math.abs(box.x - bus.x), Math.abs(bus.x - (box.x + box.width))),
			level: bus.y >= box.y - 1 && bus.y <= box.y + box.height + 1
		};
	};
	// The inspector snaps to a whole CSS pixel, while the marker can sit on a half pixel.
	const expectBeside = () =>
		expect.poll(async () => Math.abs((await beside()).gap - 24)).toBeLessThanOrEqual(0.51);
	// The pointer can reach the right gap during the initial camera move.
	// Wait for the 30 px pan to clear the scales and the pointer's 10 px margin.
	const key = (await page.getByRole('complementary', { name: 'Map scales' }).boundingBox())!;
	await expect.poll(async () => (await beside()).bus.y).toBeGreaterThan(key.y + key.height + 40);
	await expectBeside();
	const first = await beside();
	expect(first.level).toBe(true);
	expect(first.box.x).toBeGreaterThanOrEqual(before!.x + before!.width);
	expect(first.box.x + first.box.width).toBeLessThanOrEqual(1440);
	expect(first.box.y + first.box.height).toBeLessThanOrEqual(800);

	// One drag update moves the map a known distance without a momentum
	// fling that can carry the marker out of the viewport on fast browsers.
	await page.mouse.move(900, 700);
	await page.mouse.down();
	await page.mouse.move(860, 670);
	await page.mouse.up();
	await expect.poll(async () => (await beside()).box.x).not.toBe(first.box.x);
	await expectBeside();
	expect((await beside()).level).toBe(true);

	// Edit > Clear selection closes it, as Escape does.
	await chooseMenu(page, 'Edit', 'Clear selection');
	await expect(inspector(page)).toHaveCount(0);

	// With the Network panel closed, a selection does not open it.
	await chooseMenu(page, 'View', 'Network', 'menuitemcheckbox');
	await expect(panel).toBeHidden();
	await selectBus(page, '3');
	await expect(inspector(page).getByTestId('sensitivity-title')).toHaveText('Bus 3');
	await expect(panel).toBeHidden();

	// A diagram has no inspector: the selection moves into the Network panel, which opens for it.
	await chooseMenu(page, 'View', 'Single-line diagram', 'menuitemradio');
	await expect(inspector(page)).toHaveCount(0);
	await expect(panel.getByTestId('sensitivity-title')).toHaveText('Bus 3');
	// Back on the map the inspector has it again.
	await chooseMenu(page, 'View', 'Map', 'menuitemradio');
	await expect(inspector(page).getByTestId('sensitivity-title')).toHaveText('Bus 3');
	await expect(panel.getByTestId('sensitivity-title')).toHaveCount(0);

	await page.keyboard.press('Escape');
	await expect(inspector(page)).toHaveCount(0);
});

test('a selected line has its rating slider in the inspector', async ({ page }) => {
	await open(page, 1440);
	// The result's peak loading names a line; choosing it selects the line.
	await network(page)
		.getByRole('button', { name: /^Peak loading/ })
		.click();
	await expect(inspector(page).getByTestId('sensitivity-title')).toHaveText(/^Line /);
	await expect(inspector(page).getByLabel('Rating delta at selected line')).toBeVisible();
	await expect(network(page).getByLabel('Rating delta at selected line')).toHaveCount(0);
});

test('the moving arrow and its MW label stay clear of the line inspector', async ({ page }) => {
	await open(page, 1440);
	await page.emulateMedia({ reducedMotion: 'no-preference' });
	await network(page)
		.getByRole('button', { name: /^Peak loading/ })
		.click();
	await expect(inspector(page).getByTestId('sensitivity-title')).toHaveText(/^Line /);
	const cue = page.locator('.transfer-cues.selected');
	await expect(cue.locator('text')).toContainText('MW');
	// Sample a full cycle after the camera and inspector settle.
	await expect
		.poll(() =>
			cue.evaluate(async (svg) => {
				const overlap = (a: DOMRect, b: DOMRect) =>
					a.left < b.right && a.right > b.left && a.top < b.bottom && a.bottom > b.top;
				const start = performance.now();
				const positions = new Set<string>();
				do {
					await new Promise(requestAnimationFrame);
					const path = svg.querySelector('path')!;
					const arrow = path.getBoundingClientRect();
					const label = svg.querySelector('text')!.getBoundingClientRect();
					const box = document
						.querySelector('[data-testid=selection-inspector]')!
						.getBoundingClientRect();
					if (overlap(arrow, label) || overlap(box, arrow) || overlap(box, label)) return false;
					positions.add(path.getAttribute('d')!);
				} while (performance.now() - start < 2400);
				return positions.size > 1;
			})
		)
		.toBe(true);
});

test('a diagram selection stays visible below expanded case and solver details', async ({
	page
}) => {
	await open(page, 1130, 660);
	await page.getByRole('button', { name: 'Show diagram' }).click();
	const panel = network(page);
	await panel.locator('.case-data summary').click();
	await panel.locator('.internals summary').click();
	await selectBus(page, '2');
	const title = panel.getByTestId('sensitivity-title');
	await expect(title).toHaveText('Bus 2');
	await expect(title).toBeInViewport();
	await expect(panel.getByLabel('Demand delta at selected bus')).toBeInViewport();
	await page.setViewportSize({ width: 1130, height: 590 });
	await expect(title).toBeInViewport();
});

test('the scales fit between the desktop docks and follow the selected variable', async ({
	page
}) => {
	await open(page, 1280);
	const panel = page.getByRole('complementary', { name: 'Network', exact: true });
	const header = page.locator('header');
	await expect(header.getByRole('menubar')).toBeVisible();
	const scales = page.getByRole('complementary', { name: 'Map scales' });
	await expect(scales).toBeVisible();
	await expect(panel.getByRole('group', { name: 'Branch loading' })).toHaveCount(0);
	const variable = scales.getByRole('combobox', { name: 'Bus color' });
	await variable.selectOption('angle');
	await expect(scales).toContainText('Voltage angle (rad)');
	// At the narrowest width with docked panels, the bar ends inside the window.
	await page.setViewportSize({ width: 961, height: 800 });
	await expect(header.getByRole('menubar')).toBeVisible();
	const commands = header.getByRole('button', { name: /^Commands/ });
	await expect(commands).toBeVisible();
	const box = await commands.boundingBox();
	expect(box!.x + box!.width).toBeLessThanOrEqual(961);
	expect(await header.first().evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
	// The title gives way before the controls do.
	await expect(header.locator('.case-button')).toBeVisible();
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

test('a phone keeps the single Menu and the controls in the Network panel', async ({ page }) => {
	await open(page, 900);
	const header = page.locator('header');
	const panel = network(page);
	await expect(header.getByRole('menubar')).toHaveCount(0);
	await expect(header.getByRole('button', { name: 'Menu', exact: true })).toBeVisible();
	await expect(page.getByRole('complementary', { name: 'Map scales' })).toHaveCount(0);
	await expect(panel.getByRole('button', { name: 'File', exact: true })).toBeVisible();
	await expect(panel.getByRole('combobox', { name: 'Calculation' })).toBeVisible();
	await expect(panel.getByRole('button', { name: 'Show diagram', exact: true })).toBeVisible();
	await expect(panel.getByRole('combobox', { name: 'Bus lookup' })).toBeVisible();
	await expect(panel.getByRole('group', { name: 'Branch loading' })).toBeVisible();

	// The sheet shows a selection; there is no inspector over the short map.
	await selectBus(page, '2');
	await expect(panel.getByTestId('sensitivity-title')).toHaveText('Bus 2');
	await expect(panel.getByLabel('Demand delta at selected bus')).toBeVisible();
	await expect(inspector(page)).toHaveCount(0);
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
		if (width === 390) {
			await expect(page.locator('.deck-tooltip')).toContainText(/Bus 2.*Windsor/);
		} else {
			// The pinned readout owns this marker while the inspector is open.
			await expect(inspector(page)).toContainText(/Bus 2/);
			await expect(page.locator('.deck-tooltip:visible')).toHaveCount(0);
		}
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
	const reading = inspector(page).getByRole('region', { name: 'Saved equipment results' });
	await expect(reading).toContainText(/Voltage angle.*rad/);
	await expect(reading).toContainText(/\d+\.\d\d \$\/MWh/);
	await expect(details.getByText('Current demand')).toHaveCount(0);
	await expect(page.getByLabel('Demand delta at selected bus')).toHaveCount(0);
	await expect(page.getByTestId('response-trace')).toHaveCount(0);
	await page.setViewportSize({ width: 961, height: 510 });
	await expect(key).toHaveCount(0);
	await expect(details).toContainText('Voltage angle (rad)');
	await details.getByRole('button', { name: 'Return to live case' }).click();
	await expect(details).toHaveCount(0);
});
