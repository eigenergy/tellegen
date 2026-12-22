import { readFile } from 'node:fs/promises';
import type { Page } from '@playwright/test';
import { openSettings } from './fixtures/chrome.js';
import { expect, test } from './fixtures/page-errors.js';

// The loopback preview can use HTTP or HTTPS. Observe every external web request.
const externalRequest = (url: URL) =>
	/^https?:$/.test(url.protocol) && url.hostname !== '127.0.0.1';

async function openFeeder(page: Page) {
	const requests: string[] = [];
	await page.addInitScript(() => localStorage.setItem('tellegen.externalMaps.disabled', '1'));
	page.context().on('request', (request) => {
		if (externalRequest(new URL(request.url()))) requests.push(request.url());
	});
	await page.emulateMedia({ reducedMotion: 'reduce' });
	await page.route('**/api/cases', (route) => route.fulfill({ json: [] }));
	await page.route('**/api/compute', (route) => route.fulfill({ json: { enabled: false } }));
	await page.context().route(externalRequest, (route) => route.abort());
	await page.goto('/');
	await expect(page.getByRole('button', { name: 'Choose files' })).toBeEnabled();
	await page.locator('input[type=file]').setInputFiles([
		{
			name: 'four-wire-limits.bmopf.json',
			mimeType: 'application/json',
			buffer: await readFile(new URL('./fixtures/four-wire-limits.bmopf.json', import.meta.url))
		},
		{
			name: 'four-wire-limits.geo.json',
			mimeType: 'application/geo+json',
			buffer: Buffer.from(
				JSON.stringify({
					type: 'FeatureCollection',
					powerio_geo: { space: 'geographic' },
					features: ['src', 'lb'].map((bus, i) => ({
						type: 'Feature',
						properties: { bus },
						geometry: { type: 'Point', coordinates: [-83 + i * 0.01, 35] }
					}))
				})
			)
		}
	]);
	return requests;
}

test('a short schematic leaves the toolbar usable with the Network sheet open', async ({
	page
}) => {
	await page.setViewportSize({ width: 1130, height: 660 });
	await openFeeder(page);
	await page.getByRole('button', { name: 'Show schematic' }).click();
	const toolbar = page.getByRole('toolbar', { name: 'Schematic' });
	const key = page.locator('.schematic-stage details.key');
	await expect(key).toBeVisible();
	if (!(await key.evaluate((el) => el.hasAttribute('open')))) await key.locator('summary').click();
	for (const size of [
		{ width: 740, height: 390 },
		{ width: 320, height: 480 }
	]) {
		await page.setViewportSize(size);
		await expect(page.getByRole('complementary', { name: 'Network', exact: true })).toBeVisible();
		await expect(key).toBeHidden();
		await toolbar.getByRole('button', { name: 'Close', exact: true }).click({ trial: true });
	}
	await page.setViewportSize({ width: 1130, height: 660 });
	await expect(key).toBeVisible();
	await expect(key).toHaveAttribute('open', '');
});

test('a geographic feeder opens at a useful size after zooming the map out', async ({
	page
}, info) => {
	const requests = await openFeeder(page);
	const open = page.getByRole('button', { name: 'Show schematic' });
	await expect(open).toBeEnabled({ timeout: 60_000 });
	// Reduced motion makes each camera step immediate, so the carried map view is deliberately
	// far below the feeder's fit even though it still includes both buses.
	for (let i = 0; i < 10; i++)
		await page.getByRole('button', { name: 'Zoom out', exact: true }).click();
	await open.click();
	const diagram = page.getByRole('application', { name: 'Schematic diagram' });
	await expect(diagram).toBeVisible();
	expect(requests).toEqual([]);
	const toolbar = page.getByRole('toolbar', { name: 'Schematic' });
	await expect(toolbar.getByRole('button', { name: 'Geographic', exact: true })).toHaveAttribute(
		'aria-pressed',
		'true'
	);
	const downloaded = page.waitForEvent('download');
	await toolbar.getByRole('button', { name: 'SVG', exact: true }).click();
	const svg = await readFile(await (await downloaded).path(), 'utf8');
	const buses = [...svg.matchAll(/<circle cx="([\d.-]+)" cy="([\d.-]+)" r="2\.6"/g)];
	expect(buses).toHaveLength(2);
	const xs = buses.map((bus) => Number(bus[1]));
	expect(Math.max(...xs) - Math.min(...xs)).toBeGreaterThan(200);
	const panel = await page.locator('#control-panel-body').boundingBox();
	if (panel) expect(Math.min(...xs)).toBeGreaterThan(panel.x + panel.width);
	await page.screenshot({ path: info.outputPath('schematic-opening.png') });
});

test('a geographic diagram respects the tile opt-out across theme changes', async ({ page }) => {
	const requests = await openFeeder(page);
	await page.getByRole('button', { name: 'Show schematic' }).click();
	const diagram = page.getByRole('application', { name: 'Schematic diagram' });
	await expect(diagram).toBeVisible();
	await expect(page.getByRole('checkbox', { name: /Basemap/ })).toHaveCount(0);
	await expect(page.locator('.maplibregl-canvas')).toHaveCount(0);
	await openSettings(page);
	expect(requests).toEqual([]);
	const theme = page.getByRole('combobox', { name: 'Theme', exact: true });
	const swatch = page
		.getByRole('list', { name: 'Voltage levels', includeHidden: true })
		.locator('path')
		.first();
	const lightStroke = await swatch.evaluate((path) => getComputedStyle(path).stroke);
	await theme.selectOption('dark');
	await expect(swatch).not.toHaveCSS('stroke', lightStroke);
	await theme.selectOption('light');
	await expect(swatch).toHaveCSS('stroke', lightStroke);
	await expect(diagram).toBeVisible();
	await expect(page.locator('.maplibregl-canvas')).toHaveCount(0);
	expect(requests).toEqual([]);
	await theme.selectOption('dark');
	await expect(swatch).not.toHaveCSS('stroke', lightStroke);
	await expect(page.locator('.maplibregl-canvas')).toHaveCount(0);
	expect(requests).toEqual([]);
});

test('Fit keeps the four-wire feeder and its load rail on screen', async ({ page }, info) => {
	test.setTimeout(120_000);
	await page.setViewportSize({ width: 390, height: 844 });
	await page.emulateMedia({ reducedMotion: 'reduce' });
	await page.route('**/api/cases', (route) => route.fulfill({ json: [] }));
	await page.route('**/api/compute', (route) => route.fulfill({ json: { enabled: false } }));
	await page.goto('/');
	await page.getByRole('button', { name: 'Saved studies', exact: true }).click();
	await page
		.getByRole('combobox', { name: 'Saved study', exact: true })
		.selectOption('example:four-wire');
	const study = page.getByRole('region', { name: 'Saved study workspace' });
	await study.getByRole('button', { name: 'Run power flow' }).click({ timeout: 60_000 });
	await expect(study.getByText('Converged', { exact: true })).toBeVisible({ timeout: 60_000 });
	await page.getByRole('button', { name: 'Phase results', exact: true }).click();
	const toolbar = page.getByRole('toolbar', { name: 'Schematic' });
	await expect(toolbar).toBeVisible();
	const dismiss = page.getByRole('button', { name: 'Dismiss notification' });
	// The notice can expire between a visibility check and a separate click.
	await dismiss.evaluateAll(([button]) => {
		if (button instanceof HTMLButtonElement) button.click();
	});
	await expect(dismiss).toBeHidden();
	await expect(page.locator('details.key')).not.toHaveAttribute('open', '');
	for (const viewport of [
		{ width: 390, height: 844 },
		{ width: 1280, height: 800 }
	]) {
		await page.setViewportSize(viewport);
		await toolbar.getByRole('button', { name: 'Fit', exact: true }).click();
		const downloaded = page.waitForEvent('download');
		await toolbar.getByRole('button', { name: 'SVG', exact: true }).click();
		const svg = await readFile(await (await downloaded).path(), 'utf8');
		const xs = Array.from(svg.matchAll(/[ML]([\d.-]+) [\d.-]+/g), (point) => Number(point[1]));
		const buses = Array.from(svg.matchAll(/<circle cx="([\d.-]+)" cy="[\d.-]+" r="2\.6"/g), (bus) =>
			Number(bus[1])
		);
		expect(buses).toHaveLength(2);
		// The drops extend beyond the last bus and need room for the widest half-label.
		expect(Math.max(...xs)).toBeGreaterThan(Math.max(...buses) + 100);
		expect(Math.max(...xs)).toBeLessThan(viewport.width - 30);
		await page.screenshot({ path: info.outputPath('phase-fit-' + viewport.width + '.png') });
	}
});
