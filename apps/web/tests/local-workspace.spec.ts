import { readFile } from 'node:fs/promises';
import type { Locator, Page } from '@playwright/test';
import { expect, test } from './fixtures/page-errors.js';
import { nextControlKey, openCaseMenu } from './fixtures/chrome.js';
import { CASE3_COORDS, CASE3_PLANNING } from './fixtures/planning-case.js';
import { CASE_SUMMARY, NETWORK, SOLUTION } from './fixtures/backend-case.js';

const picker = (page: Page) => page.getByRole('button', { name: 'Choose files' });
const files = [
	{ name: 'case.m', mimeType: 'text/plain', buffer: Buffer.from(CASE3_PLANNING) },
	{ name: 'coords.csv', mimeType: 'text/csv', buffer: Buffer.from(CASE3_COORDS) }
];

async function expectStartHeader(page: Page) {
	const canvas = page.locator('.canvas:has(#start-title)');
	const header = page.locator('header:has(.case-button)');
	const panel = await canvas.evaluate((el) => getComputedStyle(el).backgroundColor);
	await expect(header).toHaveCSS('background-color', panel);
	const bottom = await header.evaluate((el) => el.getBoundingClientRect().bottom);
	expect(await canvas.evaluate((el) => el.getBoundingClientRect().top)).toBe(bottom);
}

async function unobscured(control: Locator) {
	await expect(control).toBeInViewport({ ratio: 1 });
	await expect
		.poll(() =>
			control.evaluate((el) => {
				const b = el.getBoundingClientRect();
				return el.contains(document.elementFromPoint(b.x + b.width / 2, b.y + b.height / 2));
			})
		)
		.toBe(true);
}

test.beforeEach(async ({ context }) => {
	// Examples explicitly mocks its own page routes. All local paths must avoid the API.
	await context.route('**/api/**', (route) => {
		throw new Error('Unexpected API request to ' + route.request().url());
	});
	await context.route(/^https?:\/\/(?!127\.0\.0\.1:)/, (route) => route.abort());
});

test.describe('before hydration', () => {
	test.use({ javaScriptEnabled: false });

	test('opening controls wait for their handlers', async ({ page }) => {
		await page.goto('/');
		await expect(picker(page)).toBeDisabled();
		await expect(page.locator('header .case-button')).toBeDisabled();
		for (const title of await page.getByRole('menubar').getByRole('menuitem').all())
			await expect(title).toBeDisabled();
		await expect(page.getByRole('menubar').getByRole('menuitem')).toHaveCount(5);
	});
});

for (const theme of ['dark', 'light'] as const) {
	test(`first paint uses the saved ${theme} theme before hydration`, async ({ page }) => {
		await page.emulateMedia({ colorScheme: theme === 'dark' ? 'light' : 'dark' });
		await page.addInitScript((theme) => {
			localStorage.setItem(
				'tellegen.preferences.v1',
				JSON.stringify({ version: 1, values: { theme } })
			);
		}, theme);
		let resume!: () => void;
		const loading = new Promise<void>((resolve) => (resume = resolve));
		await page.route('**/_app/**/*.js', async (route) => {
			await loading;
			await route.continue();
		});
		try {
			await page.goto('/', { waitUntil: 'commit' });
			await expect(picker(page)).toBeVisible();
			await expect(picker(page)).toBeDisabled();
			await expect(page.locator('.tellegen')).toHaveCSS('color-scheme', theme);
			await expectStartHeader(page);
		} finally {
			resume();
		}
		await expect(picker(page)).toBeEnabled();
		await expect(page.locator('.tellegen')).toHaveAttribute('data-theme', theme);
		await expectStartHeader(page);
	});
}

test.describe('first visit', () => {
	test.use({ storageState: { cookies: [], origins: [] }, reducedMotion: 'reduce' });

	test('opens empty without a case request, solver, map or tour', async ({ page }, info) => {
		const requests: string[] = [];
		page.on('request', (request) => requests.push(new URL(request.url()).pathname));
		await page.goto('/');
		await expect(picker(page)).toBeEnabled();
		await expect(page.locator('header input[type=file]')).toHaveAttribute('accept', /\.zip/);
		await expect(page.getByRole('heading', { name: 'Open a network' })).toBeVisible();
		await expect(page.getByRole('link', { name: 'Power and water examples' })).toHaveCount(0);
		await expect(page.locator('.case-chip, .solvecard, .map, .tour')).toHaveCount(0);
		await expect(page.getByText('Saved in this browser')).toHaveCount(0);
		await expectStartHeader(page);
		await page.screenshot({ path: info.outputPath('workspace-desktop.png') });
		expect(requests.filter((path) => /\/api\/|\.wasm$|populated_places/.test(path))).toEqual([]);
		const openSwitch = page.getByRole('button', { name: 'Open switch in the example diagram' });
		await expect(openSwitch).toHaveAccessibleDescription('Two paths connected');
		await openSwitch.press('Space');
		const closeSwitch = page.getByRole('button', { name: 'Close switch in the example diagram' });
		await expect(closeSwitch).toHaveAccessibleDescription('One path connected');
		expect(requests.filter((path) => /\/api\/|\.wasm$|populated_places/.test(path))).toEqual([]);
		await page.getByRole('button', { name: 'Generate' }).press('Enter');
		await expect(page.getByRole('dialog')).toBeVisible();
		await page.keyboard.press('Escape');
		await expect(page.getByRole('button', { name: 'Generate' })).toBeFocused();
		const file = page.getByRole('menubar').getByRole('menuitem', { name: 'File', exact: true });
		await file.click();
		await page
			.getByRole('menu', { name: 'File', exact: true })
			.getByRole('menuitem', { name: /Generate/ })
			.click();
		await expect(page.getByRole('dialog')).toBeVisible();
		await page.keyboard.press('Escape');
		await expect(file).toBeFocused();
	});

	test.describe('touch', () => {
		test.use({ hasTouch: true, isMobile: true, viewport: { width: 390, height: 844 } });
		test('the file picker and secondary actions fit a phone', async ({
			page,
			browserName
		}, info) => {
			await page.goto('/');
			await expect(picker(page)).toBeEnabled();
			for (const name of ['Choose files', 'Choose folder', 'Generate', 'Examples']) {
				const button = page.getByRole('button', { name, exact: true });
				await expect(button).toBeInViewport();
				expect((await button.boundingBox())?.height).toBeGreaterThanOrEqual(44);
			}
			await page.screenshot({ path: info.outputPath('workspace-phone.png') });
			await page.setViewportSize({ width: 568, height: 320 });
			await unobscured(picker(page));
			await picker(page).focus();
			await page.keyboard.press(nextControlKey(browserName));
			const folder = page.getByRole('button', { name: 'Choose folder' });
			await expect(folder).toBeFocused();
			await unobscured(folder);
			await page.screenshot({ path: info.outputPath('workspace-landscape.png') });
			await page.setViewportSize({ width: 320, height: 568 });
			await page.emulateMedia({ colorScheme: 'dark' });
			await expect(page.locator('.tellegen')).toHaveAttribute('data-theme', 'dark');
			await page.screenshot({ path: info.outputPath('workspace-narrow-dark.png') });
			await page.getByRole('button', { name: 'Generate' }).tap();
			await unobscured(page.getByRole('button', { name: 'Open grid' }));
			await unobscured(page.getByRole('button', { name: 'Export .pio.json' }));
			await page.screenshot({ path: info.outputPath('workspace-generator-phone.png') });
			await page.keyboard.press('Escape');
			const chooser = page.waitForEvent('filechooser');
			await picker(page).tap();
			await (await chooser).setFiles(files);
			await expect(page.locator('header .case-button')).toContainText('Local');
		});
	});
});

test('missing study links allow imports without any case request', async ({ page }) => {
	await page.goto('/?case=default&study=missing');
	await expect(page.getByTestId('notification-toast')).toContainText('Study not found');
	await expect(picker(page)).toBeEnabled();
	const folder = page.waitForEvent('filechooser');
	await page.getByRole('button', { name: 'Choose folder' }).click();
	expect(await (await folder).element().getAttribute('webkitdirectory')).not.toBeNull();
});

test('the picker recovers from errors and reopens the same files', async ({ page }) => {
	await page.goto('/');
	await expect(picker(page)).toBeEnabled();
	const input = page.locator('header input[type=file]');
	for (const name of ['notes.xyz', 'broken.m']) {
		const chooser = page.waitForEvent('filechooser');
		await picker(page).press('Enter');
		await (
			await chooser
		).setFiles({ name, mimeType: 'text/plain', buffer: Buffer.from('invalid') });
		await expect(page.getByTestId('notification-toast')).toContainText(name);
		await page.getByRole('button', { name: 'Dismiss notification' }).click();
		await expect(input).toHaveValue('');
		await expect(picker(page)).toBeEnabled();
	}
	for (let i = 0; i < 2; i++) {
		const chooser = page.waitForEvent('filechooser');
		await picker(page).click();
		await (await chooser).setFiles(files);
		await expect(page.locator('.solvecard')).toHaveAttribute('data-calculation', 'dcopf');
		await expect(input).toHaveValue('');
		const menu = await openCaseMenu(page);
		await menu.getByRole('button', { name: /^Remove / }).click();
		await page.keyboard.press('Escape');
		await expect(picker(page)).toBeEnabled();
	}
});

test('the logo and wordmark open Home without dropping an edited local case', async ({ page }) => {
	await page.goto('/');
	const chooser = page.waitForEvent('filechooser');
	await picker(page).click();
	await (await chooser).setFiles(files);
	await expect(page.locator('.solvecard')).toHaveAttribute('data-calculation', 'dcopf');
	const lookup = page.locator('#bus-lookup-input');
	await lookup.fill('2');
	await lookup.press('Enter');
	const exact = page.getByRole('spinbutton', { name: 'Exact change (MW)' });
	await exact.fill('5');
	await page.getByRole('button', { name: 'Set demand', exact: true }).click();
	await expect(page.locator('header .edited').first()).toBeVisible();
	const home = page.getByRole('button', { name: 'Tellegen home' });
	await home.locator('svg').click();
	await expect(picker(page)).toBeEnabled();
	await expect(page.locator('#start-title')).toBeFocused();
	await expect(page.getByText('Saved in this browser')).toHaveCount(0);
	await expect(page.locator('.map')).toHaveCount(0);
	await expectStartHeader(page);
	const menu = await openCaseMenu(page);
	await menu.getByRole('button', { name: /Local.*Edited/ }).click();
	await expect(page.locator('header .edited').first()).toBeVisible();
	await expect(page.locator('.solvecard')).toBeVisible();
	await lookup.fill('2');
	await lookup.press('Enter');
	await expect(exact).toHaveValue('5');
	await home.click({ position: { x: 45, y: 16 } });
	await expect(picker(page)).toBeEnabled();
});

test('Home can remove a migrated result without opening it or copying it back on reload', async ({
	page
}) => {
	// An older snapshot may no longer replay. The list needs only the title and id.
	await page.goto('/credits/');
	await page.evaluate(
		() =>
			new Promise<void>((resolve, reject) => {
				const request = indexedDB.open('tellegen-multiconductor-studies-v1', 1);
				request.onupgradeneeded = () =>
					request.result.createObjectStore('snapshots', { keyPath: 'id' });
				request.onerror = () => reject(request.error);
				request.onsuccess = () => {
					const db = request.result;
					const tx = db.transaction('snapshots', 'readwrite');
					tx.onabort = () => reject(tx.error);
					tx.oncomplete = () => {
						db.close();
						resolve();
					};
					tx.objectStore('snapshots').add({ id: 'old-feeder', title: 'Stored feeder' });
				};
			})
	);
	await page.goto('/');
	const remove = page.getByRole('button', { name: 'Delete distribution “Stored feeder”' });
	page.once('dialog', (dialog) => dialog.dismiss());
	await remove.click();
	await expect(remove).toBeVisible();
	page.once('dialog', (dialog) => dialog.accept());
	await remove.click();
	await expect(remove).toHaveCount(0);
	await page.reload();
	await expect(picker(page)).toBeEnabled();
	await page.getByRole('button', { name: 'Saved studies', exact: true }).click();
	await expect(page.getByRole('combobox', { name: 'Saved study', exact: true })).toBeVisible();
	await expect(page.getByText('Stored feeder', { exact: true })).toHaveCount(0);
	const stores = await page.evaluate(async () => {
		const keys = (name: string, store: string) =>
			new Promise<IDBValidKey[]>((resolve, reject) => {
				const request = indexedDB.open(name);
				request.onerror = () => reject(request.error);
				request.onsuccess = () => {
					const db = request.result;
					const rows = db.transaction(store).objectStore(store).getAllKeys();
					rows.onerror = () => reject(rows.error);
					rows.onsuccess = () => {
						db.close();
						resolve(rows.result);
					};
				};
			});
		return Promise.all([
			keys('tellegen-studies', 'distribution'),
			keys('tellegen-multiconductor-studies-v1', 'snapshots')
		]);
	});
	expect(stores).toEqual([[], ['old-feeder']]);
});

test('a saved network reopens from the list or a study link', async ({ page }, info) => {
	await page.emulateMedia({ colorScheme: 'dark' });
	await page.goto('/');
	await expect(picker(page)).toBeEnabled();
	const transfer = await page.evaluateHandle(
		([network, coords]) => {
			const data = new DataTransfer();
			data.items.add(new File([network], 'study.m'));
			data.items.add(new File([coords], 'study.csv'));
			return data;
		},
		[CASE3_PLANNING, CASE3_COORDS]
	);
	await picker(page).dispatchEvent('dragenter', { dataTransfer: transfer });
	await expect(page.getByText('Drop files', { exact: true })).toBeVisible();
	await picker(page).dispatchEvent('drop', { dataTransfer: transfer });
	await expect(page.locator('.solvecard')).toHaveAttribute('data-calculation', 'dcopf');
	await page.getByRole('button', { name: 'Saved studies', exact: true }).click();
	await page.getByLabel('Study name').fill('West line');
	await page.getByRole('button', { name: 'Save study', exact: true }).click();
	const title = page.getByRole('heading', { name: 'West line', exact: true });
	await expect(title).toBeVisible();
	const value = await page.getByRole('combobox', { name: 'Saved study', exact: true }).inputValue();
	expect(value).toMatch(/^study:/);
	await page.reload();
	const saved = page.getByRole('button', { name: /West line.*Transmission/ });
	await expect(saved).toBeVisible();
	await expect(page.locator('.tellegen')).toHaveAttribute('data-theme', 'dark');
	await expectStartHeader(page);
	await page.screenshot({ path: info.outputPath('workspace-saved.png') });
	await saved.click();
	await expect(title).toBeVisible();
	const header = page.locator('header .case-button');
	await expect(header).toContainText('Saved study');
	await page.setViewportSize({ width: 320, height: 568 });
	await page.goto('/?case=default&study=' + encodeURIComponent(value.slice(6)));
	await expect(title).toBeVisible();
	await expect(header).toContainText('Saved study');
	await unobscured(page.getByRole('combobox', { name: 'Saved study', exact: true }));
	await page.screenshot({ path: info.outputPath('workspace-saved-phone.png') });
	await page.getByRole('button', { name: 'Tellegen home' }).press('Enter');
	await expect(picker(page)).toBeEnabled();
	await expect(page).toHaveURL('/');
	await page.reload();
	await expect(saved).toBeVisible();
	await expect(picker(page)).toBeEnabled();
	page.once('dialog', (dialog) => dialog.accept());
	await page.getByRole('button', { name: /Delete transmission.*West line/ }).click();
	await expect(saved).toHaveCount(0);
	await page.reload();
	await expect(picker(page)).toBeEnabled();
	await expect(saved).toHaveCount(0);
});

test('a seed reproduces a grid and its exported PowerIO module', async ({ page }, info) => {
	await page.goto('/');
	await page.getByRole('button', { name: 'Generate' }).click();
	const dialog = page.getByRole('dialog', { name: 'Generate a synthetic grid' });
	const status = dialog.getByRole('status');
	await expect(status).toContainText('Seed 42, 60 buses');
	await page.screenshot({ path: info.outputPath('workspace-generator.png') });
	async function exported() {
		const download = page.waitForEvent('download');
		await dialog.getByRole('button', { name: 'Export .pio.json' }).click();
		return readFile(await (await download).path(), 'utf8');
	}
	const first = await exported();
	const regenerate = dialog.getByRole('button', { name: 'Regenerate' });
	await regenerate.click();
	await expect(status).toContainText('Seed 43');
	await expect(regenerate).toBeFocused();
	expect(await exported()).not.toBe(first);
	const seed = dialog.getByLabel('Seed');
	await seed.fill('42');
	await seed.press('Enter');
	await expect(status).toContainText('Seed 42');
	await expect(seed).toBeFocused();
	await page.keyboard.press('Control+k');
	await expect(page.locator('.palette')).toHaveCount(0);
	expect(await exported()).toBe(first);
	await dialog.getByRole('button', { name: 'Open grid' }).click();
	await expect(page.getByRole('heading', { name: /Synthetic grid, seed 42/ })).toBeVisible();
	await expect(page.locator('.solvecard')).toHaveAttribute('data-calculation', 'dcopf');
	await page.reload();
	await expect(picker(page)).toBeEnabled();
	await page.locator('header input[type=file]').setInputFiles({
		name: 'generated.pio.json',
		mimeType: 'application/json',
		buffer: Buffer.from(first)
	});
	// Reopening a PowerIO file uses the default AC power flow.
	await expect(page.locator('.solvecard')).toHaveAttribute('data-calculation', 'acpf');
});

test('Examples cancels a feeder and opens only the selected grid', async ({ page }, info) => {
	const paths: string[] = [];
	let release!: () => void;
	const waiting = new Promise<void>((resolve) => (release = resolve));
	await page.route('**/api/**', async (route) => {
		const path = new URL(route.request().url()).pathname;
		paths.push(path);
		if (path === '/api/compute') return route.fulfill({ json: { enabled: false } });
		if (path === '/api/cases')
			return route.fulfill({
				json: ['case500', 'cats', 'feeder'].map((id, i) => ({
					...CASE_SUMMARY[0],
					id,
					model: i === 2 ? 'multiconductor' : 'balanced',
					name: ['ACTIVSg500 (South Carolina)', 'CATS (California)', 'Slow feeder'][i]
				}))
			});
		if (path === '/api/cases/feeder/case') await waiting;
		if (path === '/api/cases/cats/network')
			return route.fulfill({ json: { ...NETWORK, id: 'cats', name: 'CATS' } });
		if (path === '/api/cases/cats/solution') return route.fulfill({ json: SOLUTION });
		return route.abort();
	});
	await page.goto('/');
	await page.getByRole('button', { name: 'Examples' }).click();
	const dialog = page.getByRole('dialog', { name: 'Examples' });
	await expect(dialog).toContainText('synthetic test grids');
	await expect(dialog.getByRole('button', { name: /ACTIVSg500/ })).toBeVisible();
	expect(paths.some((p) => p.startsWith('/api/cases/'))).toBe(false);
	await page.screenshot({ path: info.outputPath('workspace-examples.png') });
	const pending = page.waitForRequest('**/api/cases/feeder/case');
	await dialog.getByRole('button', { name: /Slow feeder/ }).click();
	await pending;
	await expect(dialog.getByRole('status')).toContainText('Opening');
	await page.keyboard.press('Escape');
	release();
	await expect(page.getByRole('button', { name: 'Examples' })).toBeFocused();
	await expect((await openCaseMenu(page)).locator('.case-chip')).toHaveCount(0);
	await page.keyboard.press('Escape');
	await page.getByRole('button', { name: 'Examples' }).click();
	await dialog.getByRole('button', { name: /CATS/ }).click();
	await expect(page.locator('header .case-button')).toContainText('CATS');
	await expect(page.getByRole('heading', { name: /CATS/ })).toBeVisible();
	expect(paths.some((p) => p.includes('case500'))).toBe(false);
});

test('example links retry the catalog, network and solution in place', async ({ page }) => {
	let fail = 'cases';
	await page.route('**/api/**', (route) => {
		const path = new URL(route.request().url()).pathname.split('/').pop();
		if (path === fail) return route.abort();
		if (path === 'cases')
			return route.fulfill({
				json: [{ ...CASE_SUMMARY[0], id: 'other', name: 'Other' }, ...CASE_SUMMARY]
			});
		if (path === 'compute') return route.fulfill({ json: { enabled: false } });
		if (!route.request().url().includes('/case1/')) throw new Error('Wrong example');
		return route.fulfill({ json: path === 'network' ? NETWORK : SOLUTION });
	});
	await page.goto('/?case=case1');
	const dialog = page.getByRole('dialog', { name: 'Examples' });
	for (const next of ['network', 'solution', '']) {
		await expect(dialog.getByRole('alert')).toBeVisible();
		await expect(page.locator('.map')).toHaveCount(0);
		await expect(dialog.getByRole('button', { name: 'Close' })).toBeFocused();
		fail = next;
		await dialog.getByRole('button', { name: 'Retry' }).press('Enter');
	}
	await expect(page.getByRole('heading', { name: /Case One/ })).toBeVisible();
});

test('the water landing starts a separate provider without default cases', async ({ page }) => {
	await page.goto('/');
	await expect(picker(page)).toBeEnabled();
	await page.route('**/api/cases', (route) => route.fulfill({ json: [] }));
	await page.getByRole('button', { name: 'Examples', exact: true }).click();
	await page.getByRole('dialog').getByRole('link', { name: 'Power and water examples' }).click();
	await page.getByRole('link', { name: /United Arab Emirates/ }).click();
	await expect(page.getByRole('button', { name: /UAE/ })).toBeVisible({ timeout: 30000 });
	await page.goBack();
	await page.goBack();
	await expect(picker(page)).toBeEnabled();
});
