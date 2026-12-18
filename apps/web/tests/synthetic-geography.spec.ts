import { readFile } from 'node:fs/promises';
import { expect, test } from './fixtures/page-errors.js';
import { nextControlKey } from './fixtures/chrome.js';
import { stubStyle } from './fixtures/basemap.js';
import { paintedFraction } from './fixtures/painted-fraction.js';

for (const compact of [false, true]) {
	test(`southern Michigan uses the standard map in ${compact ? 'compact dark' : 'desktop light'} mode`, async ({
		page,
		context
	}) => {
		const remote: string[] = [];
		await context.route(
			(url) => /^https?:$/.test(url.protocol) && url.hostname !== '127.0.0.1',
			(route) => {
				const url = new URL(route.request().url());
				remote.push(url.origin);
				if (url.origin === 'https://basemaps.cartocdn.com' && url.pathname.startsWith('/gl/'))
					return route.fulfill({ json: stubStyle('#2864c8', 'Example tiles') });
				return route.abort();
			}
		);
		await page.emulateMedia({ colorScheme: compact ? 'dark' : 'light', reducedMotion: 'reduce' });
		if (compact) await page.setViewportSize({ width: 390, height: 844 });
		await page.goto('/');
		await page.getByRole('button', { name: 'Generate', exact: true }).click();
		const dialog = page.getByRole('dialog', { name: 'Generate a synthetic grid' });
		const preview = dialog.getByRole('img', { name: /Geographic preview.*Michigan, north up/ });
		await expect(preview).toBeInViewport();
		await expect(dialog.getByRole('status')).toContainText('60 buses');
		await expect(dialog).toContainText('Southern Michigan');
		await expect(dialog.locator('.maplibregl-ctrl-attrib')).toContainText('Example tiles');
		const painted: [number, number, number] = [40, 100, 200];
		await expect.poll(() => paintedFraction(page, painted)).toBeGreaterThan(0.25);
		await expect(dialog.getByRole('link', { name: 'Map credits' })).toHaveAttribute(
			'href',
			'/credits/#geography'
		);
		const save = dialog.getByRole('button', { name: 'Export .pio.json' });
		await expect(save).toHaveAccessibleDescription(/PowerIO.*JSON network interchange format/);
		const help = dialog.getByText('About .pio.json', { exact: true });
		await help.press('Enter');
		const docs = dialog.getByRole('link', { name: 'PowerIO documentation' });
		await expect(docs).toBeVisible();
		await expect(docs).toHaveAttribute('href', 'https://eigenergy.github.io/powerio/guide/');
		await help.press('Enter');
		const download = page.waitForEvent('download');
		await save.click();
		const buffer = await readFile(await (await download).path());
		const buses: { name: string; location: { kind: string; x: number; y: number } }[] = JSON.parse(
			buffer.toString()
		).value.data.buses;
		expect(buses).toHaveLength(60);
		expect(buses.every((b) => b.location.kind === 'synthetic')).toBe(true);
		expect(buses.find((b) => b.name === 'Detroit')?.location).toMatchObject({
			x: -83.046,
			y: 42.331
		});
		expect(buses.find((b) => b.name === 'Grand Rapids')?.location).toMatchObject({
			x: -85.668,
			y: 42.963
		});
		// The same coordinates must stay in frame when the preview changes size.
		const color: [number, number, number] = compact ? [143, 166, 255] : [39, 71, 184];
		await expect.poll(() => paintedFraction(page, color)).toBeGreaterThan(0.002);
		const size = page.viewportSize()!;
		await page.setViewportSize({ width: size.width - 36, height: size.height - 30 });
		await expect.poll(() => paintedFraction(page, color)).toBeGreaterThan(0.002);
		await page.setViewportSize(size);
		await dialog.getByRole('button', { name: 'Open grid' }).click();
		await expect(page.locator('.solvecard')).toHaveAttribute('data-calculation', 'dcopf');
		// Exercise the actual map canvas. A blank backdrop also has a healthy DOM.
		await expect(page.getByText('USA Eastern', { exact: true })).toBeHidden();
		await expect(page.getByRole('heading', { name: 'Planned HVDC links' })).toHaveCount(0);
		await expect(page.locator('.maplibregl-ctrl-attrib')).toContainText('Example tiles');
		const geographic = page
			.getByRole('status')
			.filter({ hasText: 'Geographic map of the synthetic grid' });
		await expect(geographic).toHaveCount(1);
		const fit = page.getByRole('button', { name: 'Fit grid' });
		const compare = page.getByRole('button', {
			name: /Compare two sites.*Grand Rapids or Kalamazoo/
		});
		await expect(fit).toBeVisible();
		await expect(compare).toBeVisible();
		await expect.poll(() => paintedFraction(page, painted)).toBeGreaterThan(0.25);
		if (!compact) {
			await expect(page.locator('.transfer-cues path')).toHaveAttribute('d', /^M/);
			const search = page.getByRole('combobox', { name: 'Bus lookup' });
			await expect(search).toBeInViewport();
			await search.fill('lansing');
			await expect(page.getByRole('option', { name: /Lansing/ })).toBeVisible();
			await search.press('Enter');
			await expect(page.getByTestId('sensitivity-title')).toContainText('Bus 7');
			await page.getByRole('button', { name: 'Clear', exact: true }).click();
			await page.getByRole('button', { name: 'Show diagram' }).click();
			await expect(geographic).toHaveCount(0);
			const layout = page.getByRole('group', { name: 'Layout', exact: true });
			await layout.getByRole('button', { name: 'Schematic' }).click();
			await expect(layout.getByRole('button', { name: 'Schematic' })).toHaveAttribute(
				'aria-pressed',
				'true'
			);
			await page.getByRole('button', { name: 'Show map' }).click();
			await expect.poll(() => paintedFraction(page, painted)).toBeGreaterThan(0.25);
			await page.getByRole('button', { name: /Peak loading/ }).click();
			const reading = page.locator('dl[aria-label="Selection values"]');
			await expect(reading).toContainText(/Flow.*\d+ to \d+/);
			await expect(reading).toContainText(/Margin to rating.*MW/);
			// A short route shows its arrow first. Zoom in to leave room for the flow label.
			await expect(page.locator('.transfer-cues.selected path')).toHaveAttribute('d', /^M/);
			await page.getByRole('button', { name: 'Zoom in', exact: true }).click();
			const label = page.locator('.transfer-cues text');
			await expect(label).toBeVisible();
			await expect(reading).toContainText((await label.textContent())!.trim());
			await fit.click();
			await expect.poll(() => paintedFraction(page, painted)).toBeGreaterThan(0.25);
			await page.getByRole('button', { name: 'Clear', exact: true }).click();
		}
		// A reopened file uses the same tiles without inheriting the preset's commands.
		await page.locator('header input[type=file]').setInputFiles({
			name: 'Synthetic grid, seed 42.pio.json',
			mimeType: 'application/json',
			buffer
		});
		await expect(page.locator('.solvecard')).toHaveAttribute('data-calculation', 'acpf');
		await expect(geographic).toHaveCount(0);
		await expect(fit).toHaveCount(0);
		await expect(compare).toHaveCount(0);
		await expect.poll(() => paintedFraction(page, painted)).toBeGreaterThan(0.25);
		expect(remote.length).toBeGreaterThanOrEqual(2);
		expect(new Set(remote)).toEqual(new Set(['https://basemaps.cartocdn.com']));
		await expect(page.locator('.maplibregl-ctrl-attrib')).toContainText('Example tiles');
	});
}

test('a two-site trial connects the comparison to a live line and a reversible edit', async ({
	page,
	context,
	browserName
}) => {
	test.setTimeout(120000);
	const remote: string[] = [];
	await context.route(
		(url) => /^https?:$/.test(url.protocol) && url.hostname !== '127.0.0.1',
		(route) => {
			remote.push(route.request().url());
			return route.abort();
		}
	);
	await page.addInitScript(() => localStorage.setItem('tellegen.externalMaps.disabled', '1'));
	await page.emulateMedia({ reducedMotion: 'reduce' });
	await page.goto('/');
	const button = (name: string) => page.getByRole('button', { name, exact: true });
	await button('Generate').click();
	await button('Open grid').click();
	await page.getByRole('button', { name: /Compare two sites/ }).click();
	const panel = page.locator('[data-panel=comparisons]');
	const change = panel.getByLabel('Change (MW)', { exact: true });
	const run = button('Run comparison');
	await expect(change).toHaveValue('140');
	for (const name of [/Grand Rapids/, /Kalamazoo/])
		await expect(panel.getByRole('checkbox', { name })).toBeChecked();
	await run.click();
	await expect(panel.getByText(/2 of 2 evaluated/)).toBeVisible();
	const table = panel.getByRole('table');
	await expect(table.getByRole('columnheader', { name: /Grand Rapids/ })).toBeVisible();
	await expect(table.getByRole('columnheader', { name: /Kalamazoo/ })).toBeVisible();
	const cells = (label: string) =>
		table.getByRole('row').filter({ hasText: label }).getByRole('cell');
	const costs = cells('Generation cost');
	const loads = cells('Peak line loading');
	await expect(costs.nth(1)).toHaveText(await costs.nth(2).innerText());
	const peak = Number(await loads.nth(2).getAttribute('title'));
	expect(peak).toBeGreaterThan(Number(await loads.nth(1).getAttribute('title')));
	expect(peak).toBeCloseTo(98.01583, 2);
	await expect(table).toContainText('Near rating');
	const near = panel.locator('article').filter({ hasText: 'Kalamazoo' });
	await near.getByRole('button', { name: /^Apply / }).click();
	// Leave the comparison only once the solver has accepted the applied trial.
	await expect(button('Undo applied scenario')).toBeEnabled();
	await button('Network').click();
	const legend = page.locator('.bus-color-legend:visible');
	await expect(legend).toContainText('at every bus');
	await button('Compare scenarios').click();
	await button('Inspect peak line').press('Enter');
	await expect(page.getByTestId('sensitivity-title')).toBeFocused();
	await page.keyboard.press(nextControlKey(browserName));
	await expect(button('Clear')).toBeFocused();
	const reading = page.locator('dl[aria-label="Selection values"]');
	await expect(reading).toContainText(peak.toFixed(1) + '%');
	await expect(reading).toContainText(/Base .*%.*pp/);
	await button('Clear').click();
	// The comparison remained visible while the inspector followed the line.
	await expect(button('Compare scenarios')).toHaveAttribute('aria-pressed', 'true');
	await button('Undo applied scenario').click();
	await expect(panel.getByText('Restored the previous live case.')).toBeVisible();
	await button('Edit comparison').click();
	await expect(change).toHaveValue('140');
	await expect(panel.getByRole('checkbox', { checked: true })).toHaveCount(2);
	await change.fill('150');
	await run.click();
	await expect(table).toContainText('Infeasible');
	await expect(panel.getByRole('status')).toHaveText('2 of 2 evaluated, 1 solved, 1 qualifies');
	await expect(near.getByRole('button', { name: /^Apply / })).toHaveCount(0);
	expect(remote).toEqual([]);
});
