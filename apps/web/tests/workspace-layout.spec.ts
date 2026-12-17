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
const card = (page: Page) => page.getByRole('complementary', { name: 'Selection', exact: true });

async function selectBus(page: Page, id: string) {
	const lookup = page.getByRole('combobox', { name: 'Bus lookup', exact: true });
	await lookup.fill(id);
	await lookup.press('Enter');
}

test('a wide window has one menu bar in the header and the key on the map', async ({ page }) => {
	await open(page, 1440);
	const header = page.locator('header');
	const bar = header.getByRole('menubar');
	const key = page.getByRole('complementary', { name: 'Map key' });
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
	await expect(network(page).getByRole('combobox')).toHaveCount(0);
	await expect(key.getByText('Below 90%')).toBeVisible();
	await expect(network(page).getByText('Below 90%')).toHaveCount(0);

	// The key folds away and comes back.
	const fold = key.getByRole('button', { name: 'Key', exact: true });
	await fold.click();
	await expect(fold).toHaveAttribute('aria-expanded', 'false');
	await expect(key.getByText('Below 90%')).toHaveCount(0);
	await fold.click();
	await expect(key.getByText('Below 90%')).toBeVisible();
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
	const key = page.getByRole('complementary', { name: 'Map key' });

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

test('a selection opens a card beside the element and leaves the Network panel alone', async ({
	page
}) => {
	await open(page, 1440);
	const panel = network(page);
	await expect(card(page)).toHaveCount(0);
	const before = await panel.boundingBox();

	await selectBus(page, '2');
	await expect(card(page).getByTestId('sensitivity-title')).toHaveText('Bus 2');
	await expect(card(page).getByLabel('Demand delta at selected bus')).toBeVisible();
	// The panel keeps the result and its size: the selection is not in it.
	await expect(panel.getByTestId('sensitivity-title')).toHaveCount(0);
	await expect(panel.getByLabel('Demand delta at selected bus')).toHaveCount(0);
	expect(await panel.boundingBox()).toEqual(before);

	// The card is beside the bus the map marks, clear of the panel and inside the window.
	const beside = async () => {
		const cue = (await page.locator('.selected-bus-cue').boundingBox())!;
		const box = (await card(page).boundingBox())!;
		const bus = { x: cue.x + cue.width / 2, y: cue.y + cue.height / 2 };
		return {
			box,
			gap: Math.round(Math.min(Math.abs(box.x - bus.x), Math.abs(bus.x - (box.x + box.width)))),
			level: bus.y >= box.y - 1 && bus.y <= box.y + box.height + 1
		};
	};
	// The map may still be easing to the bus, so wait for the card to settle.
	await expect.poll(async () => (await beside()).gap).toBe(24);
	const first = await beside();
	expect(first.level).toBe(true);
	expect(first.box.x).toBeGreaterThanOrEqual(before!.x + before!.width);
	expect(first.box.x + first.box.width).toBeLessThanOrEqual(1440);
	expect(first.box.y + first.box.height).toBeLessThanOrEqual(800);

	// The card follows its bus when the map moves.
	await page.mouse.move(900, 700);
	await page.mouse.down();
	await page.mouse.move(860, 670, { steps: 6 });
	await page.mouse.up();
	await expect.poll(async () => (await beside()).box.x).not.toBe(first.box.x);
	await expect.poll(async () => (await beside()).gap).toBe(24);
	expect((await beside()).level).toBe(true);

	// Edit > Clear selection closes it, as Escape does.
	await chooseMenu(page, 'Edit', 'Clear selection');
	await expect(card(page)).toHaveCount(0);

	// With the Network panel closed, a selection does not open it.
	await chooseMenu(page, 'View', 'Network', 'menuitemcheckbox');
	await expect(panel).toBeHidden();
	await selectBus(page, '3');
	await expect(card(page).getByTestId('sensitivity-title')).toHaveText('Bus 3');
	await expect(panel).toBeHidden();

	// A diagram has no card: the selection moves into the Network panel, which opens for it.
	await chooseMenu(page, 'View', 'Single-line diagram', 'menuitemradio');
	await expect(card(page)).toHaveCount(0);
	await expect(panel.getByTestId('sensitivity-title')).toHaveText('Bus 3');
	// Back on the map the card has it again.
	await chooseMenu(page, 'View', 'Map', 'menuitemradio');
	await expect(card(page).getByTestId('sensitivity-title')).toHaveText('Bus 3');
	await expect(panel.getByTestId('sensitivity-title')).toHaveCount(0);

	await page.keyboard.press('Escape');
	await expect(card(page)).toHaveCount(0);
});

test('a selected line has its rating slider in the card', async ({ page }) => {
	await open(page, 1440);
	// The result's peak loading names a line; choosing it selects the line.
	await network(page)
		.getByRole('button', { name: /^Peak loading/ })
		.click();
	await expect(card(page).getByTestId('sensitivity-title')).toHaveText(/^Line /);
	await expect(card(page).getByLabel('Rating delta at selected line')).toBeVisible();
	await expect(network(page).getByLabel('Rating delta at selected line')).toHaveCount(0);
});

test('a mid-width window keeps the menu bar and has the key in the panel', async ({ page }) => {
	await open(page, 1280);
	const header = page.locator('header');
	await expect(header.getByRole('menubar')).toBeVisible();
	await expect(page.getByRole('complementary', { name: 'Map key' })).toHaveCount(0);
	await expect(network(page).getByText('Below 90%')).toBeVisible();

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
});

test('a phone keeps the single Menu and the controls in the Network panel', async ({ page }) => {
	await open(page, 900);
	const header = page.locator('header');
	const panel = network(page);
	await expect(header.getByRole('menubar')).toHaveCount(0);
	await expect(header.getByRole('button', { name: 'Menu', exact: true })).toBeVisible();
	await expect(page.getByRole('complementary', { name: 'Map key' })).toHaveCount(0);
	await expect(panel.getByRole('button', { name: 'File', exact: true })).toBeVisible();
	await expect(panel.getByRole('combobox', { name: 'Calculation' })).toBeVisible();
	await expect(panel.getByRole('button', { name: 'Show diagram', exact: true })).toBeVisible();
	await expect(panel.getByRole('combobox', { name: 'Bus lookup' })).toBeVisible();
	await expect(panel.getByText('Below 90%')).toBeVisible();

	// The sheet shows a selection; there is no card over the short map.
	await selectBus(page, '2');
	await expect(panel.getByTestId('sensitivity-title')).toHaveText('Bus 2');
	await expect(panel.getByLabel('Demand delta at selected bus')).toBeVisible();
	await expect(card(page)).toHaveCount(0);
});
