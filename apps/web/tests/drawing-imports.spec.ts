import { expect, test } from './fixtures/page-errors.js';

const port = Number(
	process.env.TELLEGEN_MC_PREVIEW_PORT ?? Number(process.env.TELLEGEN_PREVIEW_PORT ?? 4173) + 1
);

test('pending image and drawing imports cannot follow a replacement network into exports', async ({
	page
}) => {
	await page.goto(`http://127.0.0.1:${port}/drawing.html?live=1`);
	const exportDrawing = async () => {
		const pending = page.waitForEvent('download');
		await page.getByRole('button', { name: 'Export drawing', exact: true }).click();
		const stream = await (await pending).createReadStream();
		let text = '';
		for await (const chunk of stream!) text += chunk.toString();
		return text;
	};
	const source = JSON.parse(await exportDrawing());
	source.name = 'Previous drawing';
	// Finish both real file reads but delay delivery until the host changes its input.
	await page.evaluate(() => {
		const read = FileReader.prototype.readAsDataURL;
		FileReader.prototype.readAsDataURL = function (file) {
			const deliver = this.onload;
			this.onload = (event) => {
				document.addEventListener('release-image', () => deliver?.call(this, event), {
					once: true
				});
				document.documentElement.dataset.imageReady = 'true';
			};
			read.call(this, file);
		};
		const text = File.prototype.text;
		File.prototype.text = async function () {
			const data = await text.call(this);
			document.documentElement.dataset.jsonReady = 'true';
			await new Promise<void>((resolve) =>
				document.addEventListener('release-json', () => resolve(), { once: true })
			);
			return data;
		};
	});
	await page.getByLabel('Add reference image').setInputFiles({
		name: 'previous-image.png',
		mimeType: 'image/png',
		buffer: Buffer.from(
			'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=',
			'base64'
		)
	});
	await page.getByLabel('Import drawing').setInputFiles({
		name: 'previous.json',
		mimeType: 'application/json',
		buffer: Buffer.from(JSON.stringify(source))
	});
	await expect(page.locator('html')).toHaveAttribute('data-image-ready', 'true');
	await expect(page.locator('html')).toHaveAttribute('data-json-ready', 'true');
	await page
		.getByRole('button', { name: 'Change switch states', includeHidden: true })
		.evaluate((button: HTMLButtonElement) => button.click());
	await expect(page.getByRole('button', { name: 'disconnector DSC1 closed' })).toBeVisible();
	await page.evaluate(() => document.dispatchEvent(new Event('release-image')));
	const imageExport = await exportDrawing();
	await page.evaluate(() => document.dispatchEvent(new Event('release-json')));
	const drawingExport = await exportDrawing();
	expect(imageExport).not.toContain('data:image/png');
	expect(drawingExport).not.toContain('Previous drawing');
});
