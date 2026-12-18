import type { Page, Route } from '@playwright/test';
import { expect, test } from './fixtures/page-errors.js';
import { mockDataRoutes } from './fixtures/backend-case.js';
import { openCaseMenu, openSettings } from './fixtures/chrome.js';
import {
	callTool,
	CASE3_COORDS,
	CASE3_PLANNING,
	installWebMcpHarness,
	grantCaseAccess,
	confirmTool
} from './fixtures/planning-case.js';

const tileHost = 'https://basemaps.cartocdn.com';
const transparentPixel = Buffer.from(
	'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=',
	'base64'
);

// Route at the context level so worker requests count too. The test provider
// serves real tile URLs in addition to the style and sprites. No requests
// for these synthetic coordinates can leave the browser.
async function recordRequests(page: Page) {
	const remote: string[] = [];
	await page.emulateMedia({ reducedMotion: 'reduce' });
	await page.context().route(
		(url) => /^https?:$/.test(url.protocol) && url.hostname !== '127.0.0.1',
		(route) => {
			const url = route.request().url();
			remote.push(url);
			if (url.startsWith(tileHost + '/gl/'))
				return route.fulfill({
					json: {
						version: 8,
						sprite: tileHost + '/sprite',
						glyphs: tileHost + '/glyphs/{fontstack}/{range}.pbf',
						sources: {
							test: {
								type: 'raster',
								tiles: [tileHost + '/tile/{z}/{x}/{y}.png'],
								maxzoom: 10,
								attribution: 'Synthetic provider'
							}
						},
						layers: [{ id: 'raster', type: 'raster', source: 'test' }]
					}
				});
			if (url.endsWith('.json') && url.startsWith(tileHost + '/sprite'))
				return route.fulfill({ json: {} });
			if (url.endsWith('.png'))
				return route.fulfill({ contentType: 'image/png', body: transparentPixel });
			return route.abort();
		}
	);
	return remote;
}

// Camera transitions use reduced motion. Wait through the next map repaint.
// Chromium can keep networkidle pending for cancelled intercepted tiles.
async function mapPainted(page: Page) {
	await page.evaluate(
		() =>
			new Promise<void>((resolve) =>
				requestAnimationFrame(() => requestAnimationFrame(() => resolve()))
			)
	);
}

// A tile in the eastern hemisphere proves the file's coordinates were fitted.
function easternTile(url: string) {
	const tile = new URL(url).pathname.split('/');
	return (
		tile[1] === 'tile' && Number(tile[2]) >= 4 && Number(tile[3]) >= 2 ** (Number(tile[2]) - 1)
	);
}
async function openFile(page: Page, name = 'private') {
	const csv = 'bus_i,lat,lon\n1,-24,135\n2,-24.1,135.1\n3,-24,135.2\n';
	await page.locator('header input[type=file]').setInputFiles([
		{ name: name + '-coords.csv', mimeType: 'text/csv', buffer: Buffer.from(csv) },
		{ name: name + '.m', mimeType: 'text/plain', buffer: Buffer.from(CASE3_PLANNING) }
	]);
	await expect(page.locator('.solvecard')).toHaveAttribute('data-calculation', 'dcopf');
}
const tiles = (page: Page) => page.getByRole('button', { name: 'Map tiles', exact: true });
const optOut = () => localStorage.setItem('tellegen.externalMaps.disabled', '1');

async function noExamples(page: Page) {
	await page.route('**/api/cases', (route) => route.fulfill({ json: [] }));
	await page.route('**/api/compute', (route) => route.fulfill({ json: { enabled: false } }));
	await page.goto('/?case=default');
	await expect(page.getByText('No cases', { exact: true })).toBeVisible();
	await expect(
		page.locator(
			'link:is([rel="preconnect"],[rel="prefetch"],[rel="dns-prefetch"])[href^="https:"]'
		)
	).toHaveCount(0);
}

test('blocked local storage still allows a file to open privately', async ({ page }) => {
	const remote = await recordRequests(page);
	await page.addInitScript(() => {
		Object.defineProperty(window, 'localStorage', {
			get() {
				throw new DOMException('Storage blocked', 'SecurityError');
			}
		});
	});
	await noExamples(page);
	await openFile(page);
	await mapPainted(page);
	expect(remote).toEqual([]);
});

test('turning off tiles cancels a pending style before fitting a file', async ({ page }) => {
	const remote = await recordRequests(page);
	await mockDataRoutes(page);
	let hold!: (route: Route) => void;
	const pending = new Promise<Route>((resolve) => (hold = resolve));
	await page.route(tileHost + '/gl/**/style.json*', hold, { times: 1 });
	await page.goto('/?case=default');
	const style = await pending;
	try {
		await tiles(page).click();
		await expect(tiles(page)).toHaveAttribute('aria-pressed', 'false');
		await openFile(page);
	} finally {
		await style.abort('failed');
	}
	await page.getByRole('button', { name: 'Zoom in', exact: true }).click();
	await openSettings(page);
	await page.getByRole('combobox', { name: 'Theme' }).selectOption('dark');
	await expect(page.locator('.tellegen')).toHaveAttribute('data-theme', 'dark');
	await expect(page.locator('.maplibregl-ctrl-attrib')).toHaveCount(0);
	await mapPainted(page);
	expect(remote).toEqual([]);
});

test('a file uses CARTO by default and the map button persists both choices', async ({ page }) => {
	const remote = await recordRequests(page);
	await noExamples(page);
	await openFile(page);
	await expect.poll(() => remote.some(easternTile)).toBe(true);
	await expect(page.locator('.maplibregl-ctrl-attrib')).toContainText('Synthetic provider');
	expect(remote.every((url) => new URL(url).origin === tileHost)).toBe(true);
	expect(remote.join(' ')).not.toMatch(/private|coords|case3/i);
	await expect(tiles(page)).toHaveAttribute('aria-pressed', 'true');
	await tiles(page).click();
	await expect(page.locator('.maplibregl-ctrl-attrib')).toHaveCount(0);
	await expect(tiles(page)).toHaveAttribute('aria-pressed', 'false');
	expect(await page.evaluate(() => localStorage.getItem('tellegen.externalMaps.disabled'))).toBe(
		'1'
	);
	await mapPainted(page);
	remote.length = 0;
	await page.reload();
	await expect(page.getByText('No cases', { exact: true })).toBeVisible();
	await openFile(page);
	await expect(tiles(page)).toHaveAttribute('aria-pressed', 'false');
	await page.getByRole('button', { name: 'Zoom in', exact: true }).click();
	await mapPainted(page);
	expect(remote).toEqual([]);
	await tiles(page).click();
	await expect.poll(() => remote.some(easternTile)).toBe(true);
	expect(
		await page.evaluate(() => localStorage.getItem('tellegen.externalMaps.disabled'))
	).toBeNull();
});

test('agent settings, a saved diagram preference and a second file cannot enable maps', async ({
	page
}) => {
	const remote = await recordRequests(page);
	await installWebMcpHarness(page);
	await page.addInitScript(optOut);
	await page.addInitScript(() => localStorage.setItem('tellegen.schematic.basemap', 'on'));
	await noExamples(page);
	await openFile(page);
	await page.getByRole('button', { name: 'Show diagram', exact: true }).click();
	const diagram = page.getByRole('application', { name: 'Single-line diagram' });
	await expect(diagram).toHaveAttribute('data-renderer-ready', 'true');
	await expect(page.getByRole('checkbox', { name: /Basemap/ })).toHaveCount(0);
	await grantCaseAccess(page, 'Modify');
	const settings = await callTool(page, 'inspect_settings', { scope: 'display' });
	if (!settings.ok) throw new Error(settings.error.message);
	const edit = { scope: 'display', settings_revision: settings.data.settings_revision };
	expect(
		await callTool(page, 'update_settings', { ...edit, patch: { externalMaps: true } })
	).toMatchObject({ ok: false });
	expect(
		await confirmTool(page, 'update_settings', { ...edit, patch: { theme: 'dark' } })
	).toMatchObject({ ok: true });
	await expect(page.locator('.tellegen')).toHaveAttribute('data-theme', 'dark');
	await expect(diagram.locator('.maplibregl-canvas')).toHaveCount(0);
	await openSettings(page);
	expect(remote).toEqual([]);
	await expect(page.getByText(/external maps/i)).toHaveCount(0);
	await openFile(page, 'second');
	await expect(page.getByText(/external maps/i)).toHaveCount(0);
	expect(remote).toEqual([]);
	await page.getByRole('button', { name: 'Zoom in', exact: true }).click();
	await page.getByRole('combobox', { name: 'Theme' }).selectOption('light');
	await mapPainted(page);
	expect(remote).toEqual([]);
});

test('saved geographic studies use tiles and follow the same opt-out after a reload', async ({
	page
}) => {
	const remote = await recordRequests(page);
	await noExamples(page);
	await openFile(page);
	await page.getByRole('button', { name: 'Saved studies', exact: true }).click();
	await page.getByRole('button', { name: 'Save study', exact: true }).click();
	await expect(page.getByText('1 saved state', { exact: true })).toBeVisible();
	const picker = page.getByRole('combobox', { name: 'Saved study', exact: true });
	const id = await picker.inputValue();
	expect(id).toMatch(/^study:/);
	await page.reload();
	remote.length = 0;
	await page.getByRole('button', { name: 'Saved studies', exact: true }).click();
	await picker.selectOption(id);
	await expect(page.getByText('1 saved state', { exact: true })).toBeVisible();
	await expect.poll(() => remote.some(easternTile)).toBe(true);
	await tiles(page).click();
	await expect(page.locator('.maplibregl-ctrl-attrib')).toHaveCount(0);
	await mapPainted(page);
	remote.length = 0;
	await page.getByRole('button', { name: 'Zoom out', exact: true }).click();
	await mapPainted(page);
	expect(remote).toEqual([]);
});

test('an existing opt-out covers examples, mixed files and display resets', async ({ page }) => {
	const remote = await recordRequests(page);
	await page.addInitScript(() => {
		localStorage.setItem('tellegen.externalMaps.disabled', '1');
		localStorage.setItem('tellegen.schematic.basemap', 'on');
	});
	await mockDataRoutes(page);
	await page.goto('/?case=default');
	await expect(tiles(page)).toHaveAttribute('aria-pressed', 'false');
	await openFile(page);
	await openSettings(page);
	await expect(page.getByText(/external maps/i)).toHaveCount(0);
	await page.getByRole('button', { name: 'Restore defaults', exact: true }).click();
	await mapPainted(page);
	expect(remote).toEqual([]);
});

test('a water file and a public example share the same tile preference', async ({ page }) => {
	const remote = await recordRequests(page);
	await mockDataRoutes(page);
	await page.goto('/?case=default');
	await expect.poll(() => remote.some((url) => url.includes('/tile/'))).toBe(true);
	await openSettings(page);
	const toggle = page.getByLabel('Experimental features');
	await toggle.check();
	await toggle.press('Escape');
	const inp = `[JUNCTIONS]
J 20 1
[RESERVOIRS]
R 60
[PIPES]
L R J 2000 180 110
[OPTIONS]
UNITS LPS
[COORDINATES]
R 135 -24
J 135.1 -24.1
[BACKDROP]
UNITS DEGREES
[END]
`;
	const picker = page.locator('header input[type=file]');
	await expect(picker).toHaveAttribute('accept', /\.inp/);
	await mapPainted(page);
	remote.length = 0;
	await picker.setInputFiles({
		name: 'hill.inp',
		mimeType: 'text/plain',
		buffer: Buffer.from(inp)
	});
	await expect(page.getByTestId('water-simulate')).toBeVisible();
	await expect.poll(() => remote.some(easternTile)).toBe(true);
	await tiles(page).click();
	await expect(page.locator('.maplibregl-ctrl-attrib')).toHaveCount(0);
	await mapPainted(page);
	remote.length = 0;
	await openSettings(page);
	const menu = await openCaseMenu(page);
	await menu.getByRole('button', { name: /Case One/ }).click();
	await expect(page.getByText(/external maps/i)).toHaveCount(0);
	await page.getByRole('button', { name: 'Zoom in', exact: true }).click();
	await mapPainted(page);
	expect(remote.some(easternTile)).toBe(false);
	await expect(page.locator('.maplibregl-ctrl-attrib')).toHaveCount(0);
});

test.describe('touch selection above the drawer', () => {
	test.use({ hasTouch: true });

	for (const [width, height, coordinates, action] of [
		[320, 568, CASE3_COORDS, 'reopen'],
		[720, 375, CASE3_COORDS.replace('34.1,', '34.015,'), 'reopen'],
		[320, 568, CASE3_COORDS, 'resize']
	] as const) {
		test(
			action + ' at ' + width + ' px keeps a tap on the fitted bus clear of Map tiles',
			async ({ page }) => {
				const remote = await recordRequests(page);
				await page.emulateMedia({ colorScheme: 'dark', reducedMotion: 'reduce' });
				await page.addInitScript(optOut);
				await page.route('**/api/cases', (route) => route.fulfill({ json: [] }));
				await page.route('**/api/compute', (route) => route.fulfill({ json: { enabled: false } }));
				await page.goto('/');
				const button = (name: string) => page.getByRole('button', { name, exact: true });
				await expect(button('Choose files')).toBeEnabled();
				await page.locator('header input[type=file]').setInputFiles([
					{ name: 'study.m', mimeType: 'text/plain', buffer: Buffer.from(CASE3_PLANNING) },
					{ name: 'study.csv', mimeType: 'text/csv', buffer: Buffer.from(coordinates) }
				]);
				await expect(page.locator('.solvecard')).toHaveAttribute('data-calculation', 'dcopf');
				const drawer = page.locator('[data-panel="network"].mobile');
				const setHeight = async (target: number) => {
					const { height } = (await drawer.boundingBox())!;
					const grip = (await page.locator('.sheet-handle').boundingBox())!;
					const x = grip.x + grip.width / 2;
					const y = grip.y + grip.height / 2;
					await page.mouse.move(x, y);
					await page.mouse.down();
					await page.mouse.move(x, y + height - target, { steps: 5 });
					await page.mouse.up();
					// A trusted pointer moves in CSS pixels while layout can start on a fraction.
					await expect
						.poll(async () => Math.round((await drawer.boundingBox())!.height))
						.toBe(target);
				};
				if (action === 'resize') {
					await page.setViewportSize({ width, height });
					await expect(drawer).toBeVisible();
					await setHeight(220);
					await (await openCaseMenu(page)).locator('[aria-current="true"]').click();
				} else {
					await button('Saved studies').click();
					await page.getByLabel('Study name').fill('West line');
					await button('Save study').click();
					const title = page.getByRole('heading', { name: 'West line', exact: true });
					await expect(title).toBeVisible();
					const saved = await page
						.getByRole('combobox', { name: 'Saved study', exact: true })
						.inputValue();
					expect(saved).toMatch(/^study:/);

					await page.setViewportSize({ width, height });
					await page.goto('/?case=default&study=' + encodeURIComponent(saved.slice(6)));
					await expect(title).toBeVisible();
				}
				await expect(tiles(page)).toHaveAttribute('aria-pressed', 'false');

				// The two lower buses lie on the same parallel, equally far from
				// the centre. Mirror the unobscured bus even if a button hides its twin.
				const locateBus = async () => {
					const png = await page.screenshot({ scale: 'css', animations: 'disabled' });
					return page.evaluate(async (encoded) => {
						const bytes = Uint8Array.from(atob(encoded), (c) => c.charCodeAt(0));
						const image = await createImageBitmap(new Blob([bytes], { type: 'image/png' }));
						const area = new OffscreenCanvas(
							Math.floor(image.width / 3),
							Math.floor(image.height * 0.46)
						);
						const ctx = area.getContext('2d')!;
						ctx.drawImage(image, 0, 0);
						image.close();
						const { data, width, height } = ctx.getImageData(0, 0, area.width, area.height);
						const xs: number[] = [],
							ys: number[] = [];
						for (let y = 58; y < height; y++)
							for (let x = 1; x < width; x++) {
								const i = (y * width + x) * 4;
								if (data[i] > 130 && data[i + 2] >= data[i] + 15) {
									xs.push(x);
									ys.push(y);
								}
							}
						if (xs.length < 30 || Math.max(...xs) - Math.min(...xs) > 20) return null;
						const center = (a: number[]) => Math.round((Math.min(...a) + Math.max(...a) + 1) / 2);
						return { x: center(xs), y: center(ys) };
					}, png.toString('base64'));
				};
				await expect.poll(locateBus).toBeTruthy();
				await mapPainted(page);
				if (action === 'resize') {
					// A small drag can move Map tiles over the right bus, even when
					// the old and new fitted viewports differ by less than 40 px.
					const before = (await locateBus())!;
					const initialHeight = (await drawer.boundingBox())!.height;
					await setHeight(238);
					expect((await drawer.boundingBox())!.height - initialHeight).toBeCloseTo(18, 1);
					await expect.poll(async () => (await locateBus())?.y).toBeLessThan(before.y - 10);
					await mapPainted(page);
				}
				const left = (await locateBus())!;
				await page.touchscreen.tap(width - left.x, left.y);
				await mapPainted(page);
				await expect(tiles(page)).toHaveAttribute('aria-pressed', 'false');
				expect(
					await page.evaluate(() => localStorage.getItem('tellegen.externalMaps.disabled'))
				).toBe('1');
				expect(remote).toEqual([]);
				await expect(page.locator('.selected-bus-cue')).toBeVisible();
			}
		);
	}
});
