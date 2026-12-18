import type { Page } from '@playwright/test';
import { expect } from '@playwright/test';

/** The page is laid out for a phone: the header has its single Menu, not the
 * menu bar, and the Network panel has the network's controls. */
export function compactLayout(page: Page): boolean {
	const size = page.viewportSize();
	return !!size && (size.width <= 960 || size.height < 500);
}

/** Open a menu of the header's menu bar and return its list. */
export async function openMenu(page: Page, name: string) {
	const title = page.getByRole('menubar').getByRole('menuitem', { name, exact: true });
	const menu = page.getByRole('menu', { name, exact: true });
	if ((await title.getAttribute('aria-expanded')) !== 'true') await title.click();
	await expect(menu).toBeVisible();
	return menu;
}

/** Choose a row of one of the menu bar's menus. */
export async function chooseMenu(
	page: Page,
	menu: string,
	row: string | RegExp,
	role: 'menuitem' | 'menuitemradio' | 'menuitemcheckbox' = 'menuitem'
) {
	const list = await openMenu(page, menu);
	await list.getByRole(role, { name: row, exact: true }).click();
}

/** A menu of the menu bar offers `row`. The menu is closed again. */
export async function expectMenuRow(
	page: Page,
	menu: string,
	row: string,
	role: 'menuitem' | 'menuitemradio' | 'menuitemcheckbox' = 'menuitem'
) {
	const list = await openMenu(page, menu);
	await expect(list.getByRole(role, { name: row, exact: true })).toBeVisible();
	await page.keyboard.press('Escape');
	await expect(list).toHaveCount(0);
}

/** Open Settings: Edit > Settings on the menu bar, Menu > Settings on a phone. */
export async function openSettings(page: Page) {
	if (!compactLayout(page)) return chooseMenu(page, 'Edit', 'Settings');
	await page.locator('header').getByRole('button', { name: 'Menu', exact: true }).click();
	await page.getByRole('menuitem', { name: 'Settings', exact: true }).click();
}

/** Open the header's case menu, which lists every case and the file actions. */
export async function openCaseMenu(page: Page) {
	const button = page.locator('header .case-button');
	if ((await button.getAttribute('aria-expanded')) !== 'true') await button.click();
	await expect(page.locator('#tellegen-case-list')).toBeVisible();
	return page.locator('#tellegen-case-list');
}

/** Bring the Network panel to the front, opening it if it is closed. Its tab
 * toggles, so a second click would close it. */
export async function showNetwork(page: Page) {
	const tab = page.locator('.panel-toolbar').getByRole('button', { name: 'Network', exact: true });
	if ((await tab.getAttribute('aria-pressed')) !== 'true') await tab.click();
	await expect(tab).toHaveAttribute('aria-pressed', 'true');
}

// On macOS, WebKit uses Option-Tab to include buttons and checkboxes.
export function nextControlKey(browserName: string) {
	return browserName === 'webkit' && process.platform === 'darwin' ? 'Alt+Tab' : 'Tab';
}
