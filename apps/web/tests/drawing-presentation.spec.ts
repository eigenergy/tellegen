import { expect, test } from './fixtures/page-errors.js';

const port = Number(
	process.env.TELLEGEN_MC_PREVIEW_PORT ?? Number(process.env.TELLEGEN_PREVIEW_PORT ?? 4173) + 1
);

test('drawing labels, units, colours and filters survive undo, JSON import, save and SVG export', async ({
	page
}, info) => {
	await page.goto(`http://127.0.0.1:${port}/drawing.html?count=4&results`);
	const label = (name: string) => page.getByLabel(name, { exact: true });
	const combo = (name: string) => page.getByRole('combobox', { name, exact: true });
	const button = (name: string) => page.getByRole('button', { name, exact: true });
	await page.getByText('Labels, colours and filters', { exact: true }).click();
	await label('Show active power and arrows').check();
	await label('Show reactive power').check();
	await label('Show loading').check();
	const defaults = page.getByRole('group', { name: 'Default bus labels' });
	for (const field of ['Voltage', 'Angle', 'Price'])
		await defaults.getByLabel(field, { exact: true }).check();
	await combo('Voltage unit').selectOption('kV');
	await combo('Angle unit').selectOption('°');
	await combo('Price unit').selectOption('¢/kWh');
	await combo('Active power unit').selectOption('kW');
	await combo('Reactive power unit').selectOption('kVAr');
	await combo('Colour by').selectOption('limits');
	const bus = button('busbar Bus 0');
	await expect(bus).toHaveAttribute('stroke', /190, 32, 36/);
	await expect(bus).toContainText('118.800 kV');
	await expect(bus).toContainText('30.000 °');
	await expect(bus).toContainText('4.50 ¢/kWh');
	await bus.press('Enter');
	await page.getByRole('group', { name: 'Bus label', exact: true }).getByLabel('Price').uncheck();
	await expect(bus).not.toContainText('¢/kWh');
	const wires = page.locator('polyline[role="button"]');
	await expect(wires.first()).toHaveAttribute(
		'aria-label',
		/10000.00 kW · −2000.00 kVAr · 110.00 %/
	);
	await wires.first().press('Enter');
	await page
		.getByRole('group', { name: 'Connection label' })
		.getByLabel('Reactive power')
		.uncheck();
	await expect(wires.first()).toHaveAttribute('aria-label', /10000.00 kW · 110.00 %/);
	await combo('Show connections').selectOption('connected');
	await expect(wires).toHaveCount(2);
	await combo('Show connections').selectOption('overloaded');
	await expect(wires).toHaveCount(1);
	await button('Undo').click();
	await expect(wires).toHaveCount(2);
	await button('Redo').click();
	await combo('Show group').selectOption('1');
	await expect(button('busbar Bus 2')).toHaveCount(0);
	await expect(wires).toHaveCount(1);
	await page.screenshot({ path: info.outputPath('presentation.png'), fullPage: true });
	const pending = page.waitForEvent('download');
	await button('Export drawing').click();
	const file = await pending;
	await button('Reset label and colour settings').click();
	await expect(wires).toHaveCount(3);
	await label('Import drawing').setInputFiles((await file.path())!);
	await expect(wires).toHaveCount(1);
	await expect(bus).toContainText('118.800 kV');
	await button('Save drawing').click();
	await page.reload();
	await button('List saved drawings').click();
	await combo('Saved drawing').selectOption({ label: 'Large' });
	await expect(wires).toHaveCount(1);
	await expect(wires.first()).toHaveAttribute('stroke', /215, 38, 30/);
	await expect(bus).not.toContainText('¢/kWh');
	await wires.first().press('Enter');
	const exportPending = page.waitForEvent('download');
	await button('Export drawing SVG').click();
	const stream = await (await exportPending).createReadStream();
	let text = '';
	for await (const chunk of stream!) text += chunk.toString();
	expect(text).toContain('118.800 kV');
	expect(text).toContain('10000.00 kW · 110.00 %');
	expect(text).toContain('215, 38, 30');
	expect(text).not.toContain('Bus 2');
	expect(text).not.toContain('selected-wire');
});

test('mobile result preferences fit the viewport and disable unavailable fields', async ({
	page
}) => {
	await page.setViewportSize({ width: 390, height: 844 });
	await page.goto(`http://127.0.0.1:${port}/drawing.html?count=4`);
	await page.getByText('Drawing controls', { exact: true }).click();
	await page.getByText('Labels, colours and filters', { exact: true }).click();
	await expect(page.getByLabel('Show reactive power', { exact: true })).toBeDisabled();
	await expect(page.getByLabel('Show loading', { exact: true })).toBeDisabled();
	await expect(page.getByRole('combobox', { name: 'Price unit' })).toBeDisabled();
	const viewport = page.getByRole('region', { name: 'Engineering drawing' });
	expect(await viewport.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
});
