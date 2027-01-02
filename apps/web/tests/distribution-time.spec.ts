import { mkdir, mkdtemp, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import type { Page } from '@playwright/test';
import { expect, test } from './fixtures/page-errors.js';
import { openSettings } from './fixtures/chrome.js';
import { storedZip } from './fixtures/collection-zip.js';
import { timeFeeder } from './fixtures/time-feeder.js';

const calculation = (page: Page) =>
	page.getByRole('combobox', { name: 'Calculation', exact: true }).filter({ visible: true });
const panel = (page: Page) =>
	page.locator('section[aria-label="Time simulation"]:not(.timeline)').filter({ visible: true });

/** Open the feeder's main script and turn the experimental features on. */
async function open(page: Page, files = timeFeeder(), zip = false) {
	await page.context().route(/^https?:\/\/(?!127\.0\.0\.1:)/, (route) => route.abort());
	await page.route('**/api/compute', (route) => route.fulfill({ json: { enabled: false } }));
	await page.route('**/api/cases', (route) => route.fulfill({ json: [] }));
	await page.goto('/');
	await expect(page.getByRole('button', { name: 'Choose files' })).toBeEnabled();
	const input = page.locator('input[type=file][multiple]');
	const folder = await mkdtemp(join(tmpdir(), 'feeder-'));
	try {
		if (zip)
			await input.setInputFiles({
				name: 'feeder.zip',
				mimeType: 'application/zip',
				buffer: storedZip(files)
			});
		else {
			for (const [path, text] of Object.entries(files)) {
				await mkdir(dirname(join(folder, path)), { recursive: true });
				await writeFile(join(folder, path), text);
			}
			await input.evaluate((node: HTMLInputElement) => (node.webkitdirectory = true));
			await input.setInputFiles(join(folder, 'feeder'));
		}
		const dialog = page.getByRole('dialog', { name: 'Choose cases from collection' });
		await dialog.getByRole('checkbox', { name: /feeder\/Master\.dss$/ }).check();
		await dialog.getByRole('button', { name: 'Import selected cases' }).click();
		await expect(dialog.getByRole('status')).toHaveText('Done', { timeout: 30_000 });
		await expect(dialog.locator('[data-outcome="view-only"]')).toContainText('time study');
		await dialog.getByRole('button', { name: /close/i }).first().click();
	} finally {
		await rm(folder, { recursive: true });
	}
	await expect(
		page.getByRole('button', { name: 'Power flow settings', exact: true })
	).toBeVisible();
	await expect(calculation(page)).toHaveCount(0);
	await openSettings(page);
	await page.getByLabel('Experimental features').check();
	await page.getByRole('button', { name: 'Close settings panel', exact: true }).click();
	await calculation(page).selectOption('mc_time');
}

test('a day runs, plays and is read by keyboard', async ({ page }) => {
	await open(page);
	await expect(panel(page)).toContainText('288 steps of 5 min, 24 h in all');
	const run = panel(page).getByRole('button', { name: 'Run simulation' });
	await run.focus();
	await page.keyboard.press('Enter');
	await expect(panel(page).getByRole('button', { name: 'Run again' })).toBeVisible({
		timeout: 30_000
	});
	const results = panel(page).getByLabel('Simulation results');
	await expect(results).toContainText('Feeder losses');
	await expect(page.getByTestId('mc-time-scale')).toContainText('pu of rated');

	const slider = page.getByTestId('mc-time-scrubber');
	await slider.focus();
	await page.keyboard.press('Home');
	await expect(slider).toHaveAttribute('aria-valuetext', 'Day 1 00:05, step 1 of 288');
	await page.keyboard.press('ArrowRight');
	await page.keyboard.press('PageUp');
	await expect(slider).toHaveAttribute('aria-valuetext', 'Day 1 02:35, step 31 of 288');
	await page.keyboard.press('End');
	await expect(slider).toHaveAttribute('aria-valuetext', /step 288 of 288$/);
	await page.keyboard.press(' ');
	await expect(page.getByTestId('mc-time-play')).toHaveAccessibleName('Pause');
	await page.keyboard.press(' ');
	await expect(page.getByTestId('mc-time-play')).toHaveAccessibleName('Play');

	// The lowest voltage is in the evening, at the end of a street.
	await results
		.getByRole('button', { name: / pu at / })
		.first()
		.focus();
	await page.keyboard.press('Enter');
	await expect(slider).toHaveAttribute('aria-valuetext', /^Day 1 19:00/);
	const chart = page.getByTestId('mc-time-chart').filter({ visible: true });
	await expect(chart).toContainText(/Bus s3n\d/);
	await expect(chart).toContainText(/A\s*2\d\d/);

	await calculation(page).selectOption('mc_ac_pf');
	await expect(slider).toHaveCount(0);
});

test('a stopped or shortened run keeps its steps, and turning the switch off hides it', async ({
	page
}) => {
	await open(page, timeFeeder(), true);
	await panel(page).getByLabel('Steps to run').fill('12');
	await panel(page).getByRole('button', { name: 'Run simulation' }).click();
	const slider = page.getByTestId('mc-time-scrubber');
	await expect(slider).toHaveAttribute('aria-valuetext', 'Day 1 01:00, step 12 of 288');
	await panel(page).getByText('Simulation settings').click();
	await panel(page).getByLabel('Steps to run').fill('');
	await panel(page).getByRole('button', { name: 'Continue' }).click();
	await expect(slider).toHaveAttribute('aria-valuetext', /step 288 of 288$/, { timeout: 30_000 });
	await openSettings(page);
	await page.getByLabel('Experimental features').uncheck();
	await expect(slider).toHaveCount(0);
});

test('the whole run shows as bands, extremes and time outside limits', async ({ page }) => {
	await open(page);
	await panel(page).getByRole('button', { name: 'Run simulation' }).click();
	await expect(panel(page).getByRole('button', { name: 'Run again' })).toBeVisible({
		timeout: 30_000
	});
	const overview = page.getByTestId('mc-time-overview');
	await expect(overview).toContainText('middle 90%');
	const colours = page.getByLabel('Bus colours');
	await expect(colours.getByRole('option', { name: 'Time outside limits' })).toBeDisabled();

	await panel(page).getByLabel('Lower').fill('0.97');
	await panel(page).getByLabel('Upper').fill('1.03');
	const results = panel(page).getByLabel('Simulation results');
	await expect(results).toContainText('6 h, at 11 buses');
	await colours.selectOption('outside');
	await expect(page.getByTestId('mc-time-scale')).toContainText('5 h 25 min');

	const slider = page.getByTestId('mc-time-scrubber');
	await slider.focus();
	await page.keyboard.press('Home');
	await page.getByRole('button', { name: 'Next outside limits' }).click();
	await expect(slider).toHaveAttribute('aria-valuetext', /^Day 1 10:35/);
	await results.getByRole('button', { name: /5 h 25 min at s3n8/ }).click();
	const chart = page.getByTestId('mc-time-chart').filter({ visible: true });
	await expect(chart).toContainText('5 h 25 min outside 0.97 to 1.03 pu');
	await chart.getByRole('button', { name: 'Show all buses' }).click();
	await expect(overview).toBeVisible();

	await panel(page).getByLabel('Lower').fill('1.2');
	await expect(panel(page).getByRole('alert')).toContainText('below the upper limit');
});

test('a script that cannot run names the reason', async ({ page }) => {
	const files = timeFeeder();
	files['feeder/Master.dss'] = files['feeder/Master.dss'].replace(
		'controlmode=off',
		'controlmode=static'
	);
	files['feeder/Network.dss'] +=
		'\nnew regcontrol.tap transformer=t1 winding=2 vreg=230 band=4 ptratio=1';
	await open(page, files);
	await expect(panel(page).getByRole('alert')).toContainText(/control/i, { timeout: 30_000 });
});
