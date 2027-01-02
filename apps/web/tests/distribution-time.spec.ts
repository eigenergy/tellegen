import { mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import type { Page } from '@playwright/test';
import { expect, test } from './fixtures/page-errors.js';
import { openSettings } from './fixtures/chrome.js';
import { storedZip } from './fixtures/collection-zip.js';
import { timeFeeder } from './fixtures/time-feeder.js';
import {
	callTool,
	confirmTool,
	grantCaseAccess,
	installWebMcpHarness,
	listTools
} from './fixtures/planning-case.js';

const calculation = (page: Page) =>
	page.getByRole('combobox', { name: 'Calculation', exact: true }).filter({ visible: true });
const panel = (page: Page) =>
	page.locator('section[aria-label="Time simulation"]:not(.timeline)').filter({ visible: true });

/** Import the files as a case, from a folder or a ZIP. */
async function importFeeder(page: Page, files: Record<string, string>, zip = false) {
	const input = page.locator('input[type=file][multiple]');
	const top = Object.keys(files)[0].split('/')[0];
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
			await input.setInputFiles(join(folder, top));
		}
		const dialog = page.getByRole('dialog', { name: 'Choose cases from collection' });
		await dialog.getByRole('checkbox', { name: `${top}/Master.dss` }).check();
		await dialog.getByRole('button', { name: 'Import selected cases' }).click();
		await expect(dialog.getByRole('status')).toHaveText('Done', { timeout: 30_000 });
		await expect(dialog.locator('[data-outcome="view-only"]')).toContainText('time study');
		await dialog.getByRole('button', { name: /close/i }).first().click();
	} finally {
		await rm(folder, { recursive: true });
	}
}

/** Open the feeder's main script and turn the experimental features on. */
async function open(page: Page, files = timeFeeder(), zip = false) {
	await page.context().route(/^https?:\/\/(?!127\.0\.0\.1:)/, (route) => route.abort());
	await page.route('**/api/compute', (route) => route.fulfill({ json: { enabled: false } }));
	await page.route('**/api/cases', (route) => route.fulfill({ json: [] }));
	await page.goto('/');
	await expect(page.getByRole('button', { name: 'Choose files' })).toBeEnabled();
	await importFeeder(page, files, zip);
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

test('a run exports as CSV and compares with another case and another time', async ({ page }) => {
	await open(page);
	const ran = async () => {
		await panel(page).getByRole('button', { name: 'Run simulation' }).click();
		await expect(panel(page).getByRole('button', { name: 'Run again' })).toBeVisible({
			timeout: 30_000
		});
	};
	await ran();
	const download = page.waitForEvent('download');
	await panel(page).getByRole('button', { name: 'Export CSV' }).click();
	const file = await download;
	expect(file.suggestedFilename()).toMatch(/Master-steps\.csv$/);
	const lines = (await readFile(await file.path(), 'utf8')).trimEnd().split('\n');
	expect(lines).toHaveLength(289);
	expect(lines[0]).toMatch(/^step,time_s,status,damping,.*,voltage_v\[sourcebus\.1\],/);
	expect(lines[1]).toMatch(/^0,300,converged,1,/);
	expect(lines.every((line) => line.split(',').length === lines[0].split(',').length)).toBe(true);

	const compare = panel(page).getByLabel('Compare with');
	const scale = page.getByTestId('mc-time-scale');
	await page.getByRole('button', { name: 'Go to highest' }).click();
	await compare.selectOption('time');
	await expect(scale).toContainText('pu from Day 1 13:00');
	await compare.selectOption('');

	// The same feeder without its solar.
	const without = Object.fromEntries(
		Object.entries(timeFeeder()).map(([path, text]) => [
			path.replace('feeder/', 'no-solar/'),
			text
				.split('\n')
				.filter((line) => !line.includes('load.roof'))
				.join('\n')
		])
	);
	await importFeeder(page, without);
	await calculation(page).selectOption('mc_time');
	await ran();
	await compare.selectOption({ label: 'Folder/files / feeder/Master.dss' });
	await expect(scale).toContainText('pu from Folder/files / feeder/Master.dss');
	const comparison = panel(page).getByLabel('Comparison');
	await expect(comparison.getByRole('row', { name: /^Energy supplied/ })).toContainText(
		'147.9 kWh'
	);
	await comparison.getByRole('button', { name: /^−0\.\d+ pu at s\dn8, Day 1 1/ }).click();
	const chart = page.getByTestId('mc-time-chart').filter({ visible: true });
	await expect(chart).toContainText(/pu \(−0\.0\d\d\)/);
	await expect(chart).toContainText('Dashed lines');

	await chart.getByLabel('Chart').selectOption('duration');
	await expect(chart.getByRole('img', { name: /as duration curves$/ })).toBeVisible();
	await chart.getByRole('button', { name: 'Show all buses' }).click();
	await expect(page.getByTestId('mc-time-overview')).toContainText('Share of the run');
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

test('an agent runs the day in parts and reads its voltages', async ({ page }) => {
	await installWebMcpHarness(page);
	await open(page);
	await expect(page.locator('html')).toHaveAttribute('data-webmcp', 'ready');
	await expect(panel(page)).toContainText('288 steps of 5 min');
	await grantCaseAccess(page, 'Modify');
	const inspected = await callTool(page, 'inspect_case', {});
	if (!inspected.ok) throw new Error(inspected.error.message);
	expect(inspected.data).toMatchObject({ time_simulation: { status: 'not_run' } });
	const { case_id, revision } = inspected.data as { case_id: string; revision: string };
	const input = { case_id, expected_revision: revision };
	expect(await callTool(page, 'query_distribution_time', { case_id })).toMatchObject({
		ok: false,
		error: { code: 'CASE_DATA_UNAVAILABLE' }
	});
	const part = await confirmTool(page, 'simulate_distribution_time', { ...input, max_steps: 100 });
	expect(part).toMatchObject({
		ok: true,
		data: { status: 'stopped', completed_steps: 100, step_count: 288 }
	});
	const all = await confirmTool(page, 'simulate_distribution_time', {
		...input,
		lower_limit_pu: 0.99
	});
	expect(all).toMatchObject({
		ok: true,
		data: { status: 'finished', completed_steps: 288, outside_limits: { low_pu: 0.99 } }
	});
	// The person sees the same run.
	await expect(panel(page).getByRole('button', { name: 'Run again' })).toBeVisible();
	const answer = await callTool(page, 'query_distribution_time', { case_id, limit: 2 });
	expect(answer).toMatchObject({ ok: true, data: { time_s: null, returned: 2 } });
	const noon = await callTool(page, 'query_distribution_time', { case_id, time_s: 43_250 });
	expect(noon).toMatchObject({ ok: true, data: { time_s: 43_200 } });
	expect(await listTools(page)).toContain('simulate_distribution_time');
});

test('the chart and the panel move the time during playback', async ({ page }) => {
	await open(page);
	await panel(page).getByRole('button', { name: 'Run simulation' }).click();
	const again = panel(page).getByRole('button', { name: 'Run again' });
	await expect(again).toBeVisible({ timeout: 30_000 });
	await expect(again).toBeFocused();
	const slider = page.getByRole('slider', { name: 'Simulation time' });
	await slider.focus();
	await page.keyboard.press('Home');
	const shown = () => slider.getAttribute('aria-valuetext');

	// Halfway along the chart, close to the median line or not.
	const chart = page.getByTestId('mc-time-overview').locator('canvas');
	const box = (await chart.boundingBox())!;
	for (const y of [0.3, 0.5, 0.7]) {
		await slider.focus();
		await page.keyboard.press('Home');
		await chart.click({ position: { x: 44 + (box.width - 52) / 2, y: box.height * y } });
		expect(await shown()).toMatch(/step 14\d of 288/);
	}

	await slider.focus();
	await page.keyboard.press('Home');
	await page.keyboard.press(' ');
	await expect.poll(shown).not.toContain('step 1 of');
	await panel(page).getByLabel('Simulation results').getByRole('button', { name: /kW/ }).click();
	const peak = await shown();
	await page.waitForTimeout(400);
	expect(await shown()).toBe(peak);
});

test('a power flow setting applies to the simulation without a power flow', async ({ page }) => {
	await open(page);
	const run = panel(page).getByRole('button', { name: 'Run simulation' });
	await run.click();
	await expect(panel(page).getByRole('button', { name: 'Run again' })).toBeVisible({
		timeout: 30_000
	});
	await panel(page).getByText('Simulation settings').click();
	await panel(page).getByRole('button', { name: 'Power flow settings' }).click();
	const iterations = page.getByLabel('Max iterations').filter({ visible: true });
	await iterations.fill('77');
	await iterations.press('Enter');
	await expect(panel(page)).toContainText('The settings changed');
	await expect(page.getByText(/failed|Unavailable for this case/)).toHaveCount(0);
});
