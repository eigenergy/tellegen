import { expect, test } from './fixtures/page-errors.js';

const port = Number(
	process.env.TELLEGEN_MC_PREVIEW_PORT ?? Number(process.env.TELLEGEN_PREVIEW_PORT ?? 4173) + 1
);

test('keyboard routing, undo and SVG export preserve the source ends of parallel circuits', async ({
	page
}) => {
	await page.goto(`http://127.0.0.1:${port}/drawing.html?count=2&parallel`);
	const wire = page.locator('polyline[role="button"]').first();
	const points = () => wire.getAttribute('points');
	const original = await points();
	await wire.press('Enter');
	await page.getByRole('button', { name: 'Add route bend' }).click();
	const manual = await points();
	expect(manual).not.toBe(original);
	await page.getByRole('button', { name: 'Route connections' }).press('Enter');
	const routed = await points();
	expect(routed?.split(' ')).toHaveLength(4);
	await page.getByRole('button', { name: 'Undo', exact: true }).click();
	expect(await points()).toBe(manual);
	await page.getByRole('button', { name: 'Redo', exact: true }).click();
	expect(await points()).toBe(routed);
	await page.getByRole('button', { name: 'Save drawing', exact: true }).click();
	await page.reload();
	await page.getByRole('button', { name: 'List saved drawings' }).click();
	await page.getByLabel('Saved drawing', { exact: true }).selectOption({ label: 'Large' });
	expect(await points()).toBe(routed);
	const pending = page.waitForEvent('download');
	await page.getByRole('button', { name: 'Export drawing SVG' }).click();
	const stream = await (await pending).createReadStream();
	let text = '';
	for await (const chunk of stream!) text += chunk.toString();
	expect(text).toContain(`points="${routed}"`);
});
