import { expect, test } from './fixtures/page-errors.js';

const port = Number(
	process.env.TELLEGEN_MC_PREVIEW_PORT ?? Number(process.env.TELLEGEN_PREVIEW_PORT ?? 4173) + 1
);

test('SVG can include a local geographic basemap without remote requests or stored source files', async ({
	page
}, info) => {
	const external: string[] = [];
	await page.route(/^https?:\/\/(?!127\.0\.0\.1:)/, (route) => {
		external.push(route.request().url());
		return route.abort();
	});
	await page.goto(`http://127.0.0.1:${port}/drawing.html?count=4&geo`);
	const button = (name: string) => page.getByRole('button', { name, exact: true });
	const download = async (name: string) => {
		const pending = page.waitForEvent('download');
		await button(name).click();
		const stream = await (await pending).createReadStream();
		let text = '';
		for await (const chunk of stream!) text += chunk.toString();
		return text;
	};
	await page.getByText('Local basemap', { exact: true }).click();
	const file = page.getByLabel('Basemap GeoJSON', { exact: true });
	const input = (text: string) =>
		file.setInputFiles({
			name: 'private-source.geojson',
			mimeType: 'application/geo+json',
			buffer: Buffer.from(text)
		});
	await input('<svg />');
	await expect(page.getByRole('alert')).toContainText('GeoJSON');
	await input(
		JSON.stringify({
			type: 'Feature',
			properties: { description: 'private-source', style: 'url(https://invalid.example/map.json)' },
			geometry: {
				type: 'LineString',
				coordinates: [
					[-84, 35.05],
					[-82.95, 35.05],
					[-82.9, 35.09]
				]
			}
		})
	);
	const layer = page.locator('[data-drawing-basemap]');
	await expect(layer).toBeVisible();
	await expect(layer.locator('path')).toHaveAttribute('d', 'M0,500L500,500L900,180');
	await page.getByLabel('Map credit').fill('Local survey & records');
	expect(await download('Export drawing SVG')).not.toContain('data-drawing-basemap');
	await page.getByLabel('Include local basemap in SVG').check();
	await page.screenshot({ path: info.outputPath('local-basemap.png'), fullPage: true });
	await button('Zoom in').click();
	const svg = await download('Export drawing SVG');
	expect(svg).toContain('data-drawing-basemap');
	expect(svg).toContain('M0,500L500,500L900,180');
	expect(svg).toContain('Local survey &amp; records');
	expect(svg).not.toContain('private-source');
	expect(svg).not.toContain('invalid.example');
	expect(svg).not.toContain('scale(1.25)');
	const json = await download('Export drawing');
	expect(json).not.toContain('M0,500');
	expect(json).not.toContain('Local survey');
	await button('Save drawing').click();
	expect(await page.evaluate(() => JSON.stringify(localStorage))).not.toContain('Local survey');
	await button('Compact feeder').click();
	await expect(layer).toHaveCount(0);
	await expect(page.getByLabel('Include local basemap in SVG')).toBeDisabled();
	expect(await download('Export drawing SVG')).not.toContain('data-drawing-basemap');
	await button('Undo').click();
	await expect(layer).toBeVisible();
	await button('Remove basemap').click();
	await expect(layer).toHaveCount(0);
	await page.goto(`http://127.0.0.1:${port}/drawing.html?count=4`);
	await expect(page.getByRole('region', { name: 'Engineering drawing' })).toBeVisible();
	await expect(page.getByText('Local basemap', { exact: true })).toHaveCount(0);
	expect(external).toEqual([]);
});

test('a replacement network cannot inherit local linework, credits or SVG consent', async ({
	page
}) => {
	await page.goto(`http://127.0.0.1:${port}/drawing.html?count=4&geo&live`);
	await page.getByText('Local basemap', { exact: true }).click();
	const load = () =>
		page.getByLabel('Basemap GeoJSON').setInputFiles({
			name: 'survey.geojson',
			mimeType: 'application/geo+json',
			buffer: Buffer.from(
				JSON.stringify({
					type: 'LineString',
					coordinates: [
						[-83, 35],
						[-82.9, 35.1]
					]
				})
			)
		});
	const credit = page.getByLabel('Map credit');
	const include = page.getByLabel('Include local basemap in SVG');
	await load();
	await credit.fill('First survey');
	await include.check();
	await page
		.getByRole('button', { name: 'Replace network with same ID', includeHidden: true })
		.evaluate((button: HTMLButtonElement) => button.click());
	await expect(page.locator('[data-drawing-basemap]')).toHaveCount(0);
	await expect(credit).toHaveCount(0);
	await load();
	await expect(credit).toHaveValue('');
	await expect(include).not.toBeChecked();
});
