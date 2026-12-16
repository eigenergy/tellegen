import type { Page, Route } from '@playwright/test';
import { expect, test } from './fixtures/page-errors.js';
import { mockDataRoutes } from './fixtures/backend-case.js';
import { openCaseMenu, openSettings } from './fixtures/chrome.js';
import {
	callTool,
	CASE3_PLANNING,
	installWebMcpHarness,
	grantCaseAccess,
	confirmTool
} from './fixtures/planning-case.js';

const tileHost = 'https://tiles.openfreemap.org';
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
			if (url.startsWith(tileHost + '/styles/'))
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

// Public example and camera start in the western hemisphere. The local
// test file is far to the east. A single old-source tile at the new camera
// would reveal its location, even if the next frame already looked local.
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
	await expect(page.locator('.maplibregl-ctrl-attrib')).toContainText('External maps off');
}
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

test('a late example style failure cannot start the fallback for a file', async ({ page }) => {
	const remote = await recordRequests(page);
	await mockDataRoutes(page);
	let hold!: (route: Route) => void;
	const pending = new Promise<Route>((resolve) => (hold = resolve));
	await page.route(tileHost + '/styles/*', hold, { times: 1 });
	await page.goto('/?case=default');
	const style = await pending;
	try {
		await openFile(page);
	} finally {
		await style.abort('failed');
	}
	await page.getByRole('button', { name: 'Zoom in', exact: true }).click();
	await openSettings(page);
	await page.getByRole('combobox', { name: 'Theme' }).selectOption('dark');
	await expect(page.locator('.tellegen')).toHaveAttribute('data-theme', 'dark');
	await expect(page.locator('.maplibregl-ctrl-attrib')).toContainText('External maps off');
	await mapPainted(page);
	expect(remote).toEqual([]);
});

test('switching from an example detaches tiles before fitting, including on the way back', async ({
	page
}) => {
	const remote = await recordRequests(page);
	await mockDataRoutes(page);
	await page.goto('/?case=default');
	await expect(page.getByRole('heading', { name: /Case One/ })).toBeVisible();
	await expect.poll(() => remote.some((url) => url.includes('/tile/'))).toBe(true);
	await mapPainted(page);
	remote.length = 0;
	await openFile(page);
	await page.getByRole('button', { name: 'Zoom in', exact: true }).click();
	await openSettings(page);
	const allow = page.getByRole('button', { name: 'Allow external maps for this case' });
	await expect(allow).toHaveAccessibleDescription(/providers can see the area you view/);
	expect(remote).toEqual([]);
	await allow.press('Enter');
	await expect.poll(() => remote.some(easternTile)).toBe(true);
	expect(remote.some((url) => url.includes('/sprite'))).toBe(true);
	await page.getByRole('button', { name: 'Turn off external maps for this case' }).press('Enter');
	await expect(page.locator('.maplibregl-ctrl-attrib')).toContainText('External maps off');
	remote.length = 0;
	await page.getByRole('combobox', { name: 'Theme' }).selectOption('dark');
	await page.getByRole('button', { name: 'Zoom out', exact: true }).click();
	const menu = await openCaseMenu(page);
	await menu.getByRole('button', { name: /Case One/ }).click();
	await expect(page.getByText(/External maps stay off while files share the map/)).toBeVisible();
	await expect(allow).toHaveCount(0);
	await openCaseMenu(page);
	await menu.locator('.local .case-activate').click();
	await expect(allow).toBeVisible();
	expect(remote).toEqual([]);
	await openCaseMenu(page);
	await menu.locator('.local .case-remove').click();
	await expect.poll(() => remote.some((url) => url.includes('/tile/'))).toBe(true);
	await mapPainted(page);
	expect(remote.filter(easternTile)).toEqual([]);
});

test('agent settings, a saved diagram preference and a second file cannot enable maps', async ({
	page
}) => {
	const remote = await recordRequests(page);
	await installWebMcpHarness(page);
	await page.addInitScript(() => localStorage.setItem('tellegen.schematic.basemap', 'on'));
	await noExamples(page);
	await openFile(page);
	await page.getByRole('button', { name: 'Show diagram', exact: true }).click();
	const diagram = page.getByRole('application', { name: 'Single-line diagram' });
	await expect(diagram).toHaveAttribute('data-renderer-ready', 'true');
	await expect(page.getByRole('checkbox', { name: /Basemap/ })).toBeDisabled();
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
	await page.getByRole('button', { name: 'Allow external maps for this case' }).click();
	await expect.poll(() => remote.some(easternTile)).toBe(true);
	await openFile(page, 'second');
	await expect(page.getByText(/External maps stay off while files share the map/)).toBeVisible();
	await expect(page.getByRole('button', { name: /Allow external maps/ })).toHaveCount(0);
	remote.length = 0;
	await page.getByRole('button', { name: 'Zoom in', exact: true }).click();
	await page.getByRole('combobox', { name: 'Theme' }).selectOption('light');
	await mapPainted(page);
	expect(remote).toEqual([]);
});

test('saving and reopening a study with a camera requires fresh permission', async ({ page }) => {
	const remote = await recordRequests(page);
	await noExamples(page);
	await openFile(page);
	await openSettings(page);
	await page.getByRole('button', { name: 'Allow external maps for this case' }).click();
	await expect.poll(() => remote.some(easternTile)).toBe(true);
	await page.getByRole('button', { name: 'Saved analyses', exact: true }).click();
	await page.getByRole('button', { name: 'Save analysis', exact: true }).click();
	await expect(page.getByText('1 saved state', { exact: true })).toBeVisible();
	await expect(page.locator('.maplibregl-ctrl-attrib')).toContainText('External maps off');
	const picker = page.getByRole('combobox', { name: 'Saved analysis', exact: true });
	const id = await picker.inputValue();
	expect(id).toMatch(/^study:/);
	const allow = page.getByRole('button', { name: 'Allow external maps for this study' });
	await allow.click();
	await expect(page.locator('.maplibregl-ctrl-attrib')).toContainText('Synthetic provider');
	await mapPainted(page);
	remote.length = 0;
	await page.reload();
	await page.getByRole('button', { name: 'Saved analyses', exact: true }).click();
	await picker.selectOption(id);
	await expect(page.getByText('1 saved state', { exact: true })).toBeVisible();
	await openSettings(page);
	await expect(allow).toBeVisible();
	await page.getByRole('button', { name: 'Zoom out', exact: true }).click();
	await mapPainted(page);
	expect(remote).toEqual([]);
});

test('disabling external maps persists across reloads and includes public examples', async ({
	page
}) => {
	const remote = await recordRequests(page);
	await noExamples(page);
	await openSettings(page);
	const off = page.getByRole('checkbox', { name: 'Disable external maps for all cases' });
	await off.check();
	await page.getByRole('button', { name: 'Restore defaults', exact: true }).click();
	await expect(off).toBeChecked();
	await mockDataRoutes(page);
	await page.reload();
	await expect(page.getByRole('heading', { name: /Case One/ })).toBeVisible();
	await openSettings(page);
	await expect(off).toBeChecked();
	await page.getByRole('button', { name: 'Zoom in', exact: true }).click();
	await mapPainted(page);
	expect(remote).toEqual([]);
	await off.uncheck();
	await expect.poll(() => remote.some((url) => url.includes('/tile/'))).toBe(true);
	await openFile(page);
	await off.check();
	await off.uncheck();
	await expect(
		page.getByRole('button', { name: 'Allow external maps for this case' })
	).toBeVisible();
	await expect(page.locator('.maplibregl-ctrl-attrib')).toContainText('External maps off');
	expect(remote.filter(easternTile)).toEqual([]);
});

test('a water file keeps tiles off when the public example becomes active again', async ({
	page
}) => {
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
	await expect(page.locator('.maplibregl-ctrl-attrib')).toContainText('External maps off');
	await openSettings(page);
	const menu = await openCaseMenu(page);
	await menu.getByRole('button', { name: /Case One/ }).click();
	await expect(page.getByText(/External maps stay off while files share the map/)).toBeVisible();
	await page.getByRole('button', { name: 'Zoom in', exact: true }).click();
	await mapPainted(page);
	expect(remote.some(easternTile)).toBe(false);
	await expect(page.locator('.maplibregl-ctrl-attrib')).toContainText('External maps off');
});
