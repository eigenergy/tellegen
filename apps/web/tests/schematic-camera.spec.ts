import { readFile } from 'node:fs/promises';
import type { Page } from '@playwright/test';
import { openSettings } from './fixtures/chrome.js';
import { paintedFraction } from './fixtures/painted-fraction.js';
import { expect, test } from './fixtures/page-errors.js';

async function openFeeder(page: Page) {
	const requests: string[] = [];
	page.context().on('request', (request) => {
		if (request.url().startsWith('https://')) requests.push(request.url());
	});
	await page.emulateMedia({ reducedMotion: 'reduce' });
	await page.route('**/api/cases', (route) => route.fulfill({ json: [] }));
	await page.route('**/api/compute', (route) => route.fulfill({ json: { enabled: false } }));
	await page.route(/^https:\/\/(basemaps\.cartocdn\.com|tiles\.openfreemap\.org)\//, (route) =>
		route.fulfill({
			json: {
				version: 8,
				sources: {},
				layers: [
					{
						id: 'land',
						type: 'background',
						paint: {
							'background-color': route.request().url().includes('dark') ? '#263346' : '#ced6e2'
						}
					}
				]
			}
		})
	);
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

test('a geographic feeder opens at a useful size after zooming the map out', async ({
	page
}, info) => {
	const requests = await openFeeder(page);
	const open = page.getByRole('button', { name: 'Show diagram' });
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

test('a geographic diagram requests tiles only with permission and follows themes in place', async ({
	page
}) => {
	const requests = await openFeeder(page);
	await page.getByRole('button', { name: 'Show diagram' }).click();
	const diagram = page.getByRole('application', { name: 'Schematic diagram' });
	await expect(diagram).toBeVisible();
	await expect(page.getByRole('checkbox', { name: /Basemap/ })).toBeDisabled();
	await expect(page.locator('.maplibregl-canvas')).toHaveCount(0);
	await openSettings(page);
	expect(requests).toEqual([]);
	await page.getByRole('button', { name: 'Allow external maps for this case' }).click();
	await expect.poll(() => paintedFraction(page, [206, 214, 226])).toBeGreaterThan(0.15);
	const theme = page.getByRole('combobox', { name: 'Theme', exact: true });
	const swatch = page
		.getByRole('list', { name: 'Voltage levels', includeHidden: true })
		.locator('path')
		.first();
	const lightStroke = await swatch.evaluate((path) => getComputedStyle(path).stroke);
	await theme.selectOption('dark');
	await expect.poll(() => paintedFraction(page, [38, 51, 70])).toBeGreaterThan(0.15);
	await expect(swatch).not.toHaveCSS('stroke', lightStroke);
	await theme.selectOption('light');
	await expect.poll(() => paintedFraction(page, [206, 214, 226])).toBeGreaterThan(0.15);
	await expect(swatch).toHaveCSS('stroke', lightStroke);
	await expect(diagram).toBeVisible();
	await page.getByRole('button', { name: 'Turn off external maps for this case' }).click();
	await expect(page.locator('.maplibregl-canvas')).toHaveCount(0);
	requests.length = 0;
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
	await page.getByRole('button', { name: 'Saved analyses', exact: true }).click();
	await page
		.getByRole('combobox', { name: 'Saved analysis', exact: true })
		.selectOption('example:four-wire');
	const study = page.getByRole('region', { name: 'Saved analysis workspace' });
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
