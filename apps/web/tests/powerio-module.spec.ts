import { noticeDetails } from './fixtures/notices.js';
import { readFileSync } from 'node:fs';
import { expect, test } from './fixtures/page-errors.js';
import { CASE14 } from '../../../examples/browser-minimal/src/case14';
import { CASE14_COORDS } from './fixtures/local-case';

// PowerIO 0.12 writes the release whose schema an IR document follows.
const expectedIrVersion = process.env.TELLEGEN_POWERIO_IR_VERSION ?? '0.12.6';

test('a materialized PowerIO module downloads and loads as a fresh case', async ({ page }) => {
	await page.route('**/api/cases', (route) => {
		void route.fulfill({ json: [] });
	});
	await page.goto('/');
	await expect(page.getByText('No cases', { exact: true })).toBeVisible();

	await page.locator('input[type="file"]').setInputFiles([
		{ name: 'case14-coords.csv', mimeType: 'text/csv', buffer: Buffer.from(CASE14_COORDS) },
		{ name: 'case14synthetic.m', mimeType: 'text/plain', buffer: Buffer.from(CASE14) }
	]);
	await expect(page.locator('.solvecard')).toHaveAttribute('data-calculation', 'dcopf', {
		timeout: 60_000
	});

	const downloadPromise = page.waitForEvent('download');
	// Save and export sit in the case's File menu.
	await page.getByRole('button', { name: 'File', exact: true }).click();
	await page.getByRole('button', { name: 'Save case', exact: true }).click();
	const download = await downloadPromise;
	expect(download.suggestedFilename()).toMatch(/\.pio\.json$/);
	const text = readFileSync(await download.path(), 'utf8');
	const saved = JSON.parse(text) as { schema?: unknown; version?: unknown; value?: unknown };
	expect(saved.schema).toBe('pio-ir');
	expect(saved.version).toBe(expectedIrVersion);
	expect(saved.value).toBeTruthy();
	expect(text).not.toContain('tellegen.study');

	const solutionDownloadPromise = page.waitForEvent('download');
	await page.getByRole('button', { name: 'File', exact: true }).click();
	await page.getByRole('button', { name: 'Save solution', exact: true }).click();
	const solutionDownload = await solutionDownloadPromise;
	expect(solutionDownload.suggestedFilename()).toMatch(/\.solution\.pio\.json$/);
	const solutionText = readFileSync(await solutionDownload.path(), 'utf8');
	const exact = JSON.parse(solutionText) as {
		schema?: unknown;
		version?: unknown;
		value?: { type?: unknown; data?: { instance?: { network?: unknown } } };
	};
	expect(exact.schema).toBe('pio-ir');
	expect(exact.version).toBe(expectedIrVersion);
	expect(exact.value?.type).toBe('powerio.DcOpfSolution');
	expect(exact.value?.data?.instance?.network).toBeTruthy();

	await page
		.locator('input[type="file"]')
		.setInputFiles([
			{ name: 'saved.pio.json', mimeType: 'application/json', buffer: Buffer.from(text) }
		]);
	await expect(page.locator('.solvecard')).toHaveAttribute('data-calculation', 'dcopf', {
		timeout: 60_000
	});
	await expect(page.locator('p.error')).toHaveCount(0);
});

test('a RAWX export opens in a new workspace through the file picker', async ({ page }) => {
	await page.route('**/api/cases', (route) => route.fulfill({ json: [] }));
	await page.goto('/');
	await expect(page.getByText('No cases', { exact: true })).toBeVisible();
	const picker = page.locator('input[type="file"]');
	await picker.setInputFiles({
		name: 'base.m',
		mimeType: 'text/plain',
		buffer: Buffer.from(CASE14)
	});
	const result = page.locator('.solvecard');
	await expect(result).toHaveAttribute('data-calculation', 'dcopf', { timeout: 60_000 });
	await page.getByRole('button', { name: 'File', exact: true }).click();
	await page.getByRole('button', { name: 'Export as', exact: true }).click();
	const downloaded = page.waitForEvent('download');
	await page.getByRole('button', { name: 'PSS/E RAWX (.rawx)' }).click();
	const file = await downloaded;
	expect(file.suggestedFilename()).toMatch(/\.rawx$/);
	const buffer = readFileSync(await file.path());

	await page.reload();
	await expect(page.getByText('No cases', { exact: true })).toBeVisible();
	await picker.setInputFiles({ name: 'roundtrip.RAWX', mimeType: 'application/json', buffer });
	await expect(result).toHaveAttribute('data-calculation', 'dcopf', { timeout: 60_000 });
	await expect(page.locator('p.error')).toHaveCount(0);
});

test('the retired tellegen.study envelope is rejected', async ({ page }) => {
	await page.route('**/api/cases', (route) => {
		void route.fulfill({ json: [] });
	});
	await page.goto('/');
	await expect(page.getByText('No cases', { exact: true })).toBeVisible();

	await page.locator('input[type="file"]').setInputFiles([
		{
			name: 'retired.study.json',
			mimeType: 'application/json',
			buffer: Buffer.from(JSON.stringify({ schema: 'tellegen.study', version: 1, module: {} }))
		}
	]);
	await expect(await noticeDetails(page)).toBeVisible();
	await expect(page.locator('.solvecard')).toHaveCount(0);
});
