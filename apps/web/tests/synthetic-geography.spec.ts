import { readFile } from 'node:fs/promises';
import { expect, test } from './fixtures/page-errors.js';
import { paintedFraction } from './fixtures/painted-fraction.js';

for (const compact of [false, true]) {
	test(`southern Michigan opens with local geography in ${compact ? 'compact dark' : 'desktop light'} mode`, async ({
		page,
		context
	}) => {
		const remote: string[] = [];
		await context.route(
			(url) => /^https?:$/.test(url.protocol) && url.hostname !== '127.0.0.1',
			(route) => {
				remote.push(route.request().url());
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
		await expect(preview.locator('circle')).toHaveCount(60);
		for (const text of ['Detroit', 'Grand Rapids', 'Lake Michigan', 'Lake Erie']) {
			await expect(preview.getByText(text, { exact: true })).toBeVisible();
		}
		await expect(dialog).toContainText('1 planned HVDC link');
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
		const buses: { name: string; location: { kind: string } }[] = JSON.parse(buffer.toString())
			.value.data.buses;
		const markers = await preview
			.locator('circle')
			.evaluateAll((nodes) =>
				nodes.map((node) => [Number(node.getAttribute('cx')), Number(node.getAttribute('cy'))])
			);
		// The cities are real. All exported buses must retain synthetic provenance.
		const city = (name: string) => markers[buses.findIndex((b) => b.name === name)];
		const [west, north] = city('Grand Rapids');
		const [east, south] = city('Detroit');
		expect(west).toBeLessThan(east);
		// North-up, with longitude scaled by cos(latitude) at the midpoint.
		expect((south - north) / (east - west)).toBeCloseTo(
			(42.963 - 42.331) / ((85.668 - 83.046) * Math.cos((42.647 * Math.PI) / 180)),
			3
		);
		expect(buses.every((b) => b.location.kind === 'synthetic')).toBe(true);
		await dialog.getByRole('button', { name: 'Open grid' }).click();
		await expect(page.locator('.solvecard')).toHaveAttribute('data-calculation', 'dcopf');
		// Exercise the actual map canvas. A blank backdrop also has a healthy DOM.
		const lake: [number, number, number] = compact ? [42, 88, 122] : [141, 197, 227];
		const geographic = page
			.getByRole('status')
			.filter({ hasText: 'Geographic map of the synthetic grid' });
		await expect(geographic).toHaveCount(1);
		await expect.poll(() => paintedFraction(page, lake)).toBeGreaterThan(0.02);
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
			await expect.poll(() => paintedFraction(page, lake)).toBeGreaterThan(0.01);
			await page.getByRole('button', { name: /Peak loading/ }).click();
			const reading = page.locator('dl[aria-label="Selection values"]');
			await expect(reading).toContainText(/Flow.*\d+ to \d+/);
			await expect(reading).toContainText(/Margin to rating.*MW/);
			const label = page.locator('.transfer-cues text');
			await expect(label).toBeVisible();
			await expect(reading).toContainText((await label.textContent())!.trim());
			await page.getByRole('button', { name: 'Clear', exact: true }).click();
		}
		// Even the same bytes and filename reopened as a file must not inherit
		// the preset's map. Keep the generated case open to exercise mixed views.
		await page.locator('header input[type=file]').setInputFiles({
			name: 'Synthetic grid · seed 42.pio.json',
			mimeType: 'application/json',
			buffer
		});
		await expect(page.locator('.solvecard')).toHaveAttribute('data-calculation', 'acpf');
		await expect(geographic).toHaveCount(0);
		await expect.poll(() => paintedFraction(page, lake)).toBeLessThan(0.005);
		expect(remote).toEqual([]);
	});
}
