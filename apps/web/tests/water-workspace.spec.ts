import { nextControlKey } from './fixtures/chrome.js';
import { stubCredit } from './fixtures/basemap.js';
import { callTool, installWebMcpHarness, listTools } from './fixtures/planning-case';
import { expect, test, type Page } from '@playwright/test';

const pump = `[TITLE]
Hill supply
[JUNCTIONS]
Hill 22 10
[RESERVOIRS]
Source 20
[PUMPS]
Booster Source Hill HEAD boost
[CURVES]
boost 20 40
[ENERGY]
GLOBAL EFFICIENCY 80
GLOBAL PRICE 0.23
[TIMES]
DURATION 1:23
HYDRAULIC TIMESTEP 1:00
[OPTIONS]
UNITS LPS
[COORDINATES]
Hill -101.52 34.50
Source -101.53 34.51
[BACKDROP]
UNITS DEGREES
[END]
`;
const file = { name: 'hill.inp', mimeType: 'text/plain', buffer: Buffer.from(pump) };

async function enable(page: Page) {
	await page.goto('/');
	const input = page.locator('input[type=file][multiple]');
	await expect(input).not.toHaveAttribute('accept', /\.inp/);
	await page.locator('header').getByRole('button', { name: 'Menu', exact: true }).click();
	await page.getByRole('menuitem', { name: 'Settings' }).click();
	const toggle = page.getByLabel('Experimental features');
	await toggle.check();
	await toggle.press('Escape');
	await expect(input).toHaveAttribute('accept', /\.inp/);
	return input;
}

test('water loads on demand and uses the last 23 minutes in both runs', async ({ page }) => {
	const assets: string[] = [];
	page.on('request', (req) => {
		if (req.url().endsWith('/tellegen_water_wasi.wasm')) assets.push(req.url());
	});
	const input = await enable(page);
	const start = page.getByRole('heading', { name: 'Open a network' });
	await expect(start).toBeVisible();
	await expect(page.locator('#file-types')).toContainText('EPANET');
	expect(assets).toEqual([]);
	await input.setInputFiles(file);
	await expect(start).toHaveCount(0);
	await expect(page.getByRole('heading', { name: 'Hill supply' })).toBeVisible();
	await page.getByTestId('water-simulate').click();
	const time = page.getByRole('slider', { name: 'Simulation time' });
	await expect(time).toHaveValue('4980');
	await expect(time).toHaveAttribute('aria-valuetext', /01:23 of 1 h 23 min/);
	await time.press('ArrowLeft');
	await expect(time).toHaveValue('3600');
	await time.press('ArrowRight');
	await expect(time).toHaveValue('4980');
	expect(assets).toHaveLength(1);
	// The optional lower bound runs concurrently in its own worker.
	await page.getByTestId('water-schedule').click();
	await expect(page.getByText('NC local solve over 1 h 23 min, 2 periods')).toBeVisible();
	await time.press('End');
	await expect(time).toHaveAttribute('aria-valuetext', /01:00 of 1 h 23 min/);
	await expect(
		page.getByRole('status').filter({ hasText: /Schedule\s+period\s+2\s+of\s+2/ })
	).toBeVisible();
});

test('a water deadline stops a run and clearing it restores the full horizon', async ({ page }) => {
	const input = await enable(page);
	await input.setInputFiles(file);
	const limit = page.getByTestId('water-time-limit');
	const simulate = page.getByTestId('water-simulate');
	await expect(limit).toHaveValue('');
	await limit.fill('0');
	await expect(simulate).toBeDisabled();
	await expect(page.getByTestId('water-schedule')).toBeDisabled();
	await limit.fill('0.000000001');
	await simulate.click();
	await expect(page.getByRole('status').filter({ hasText: 'Time limit reached' })).toBeVisible();
	await limit.clear();
	await simulate.click();
	await expect(page.getByTestId('water-sim-solvers')).toContainText('GGA');
});

test('rejects a mismatched coordinate file and retains the previous simulation', async ({
	page
}) => {
	const input = await enable(page);
	await input.setInputFiles(file);
	await page.getByTestId('water-simulate').click();
	const time = page.getByTestId('water-scrubber');
	await expect(time).toHaveValue('4980');
	const csv = {
		name: 'places.csv',
		mimeType: 'text/csv',
		buffer: Buffer.from('id,lon,lat\nElsewhere,-101.52,34.50\n')
	};
	const next = {
		...file,
		name: 'lake.inp',
		buffer: Buffer.from(pump.replace('Hill supply', 'Lake supply'))
	};
	await input.setInputFiles([next, csv]);
	await expect(
		page.getByTestId('notification-toast').getByText(/Could not open lake\.inp \+ places\.csv/)
	).toBeVisible();
	await expect(page.getByRole('heading', { name: 'Hill supply' })).toBeVisible();
	await expect(time).toHaveValue('4980');
});

test('a steady state can be simulated but has no scheduling horizon', async ({ page }) => {
	const input = await enable(page);
	await input.setInputFiles({
		...file,
		buffer: Buffer.from(pump.replace('DURATION 1:23', 'DURATION 0:00'))
	});
	await page.getByTestId('water-simulate').click();
	await expect(page.getByTestId('water-simulate')).toHaveText('Simulate again');
	await expect(page.getByTestId('water-schedule')).toBeDisabled();
	await expect(page.getByTestId('water-schedule')).toHaveAccessibleDescription(
		'Pump scheduling requires a duration greater than zero.'
	);
});

test('water tools require a grant and a review for each visible change', async ({ page }) => {
	await installWebMcpHarness(page);
	const input = await enable(page);
	await expect.poll(() => listTools(page)).toContain('inspect_water_network');
	await input.setInputFiles(file);
	await expect(page.getByRole('heading', { name: 'Hill supply' })).toBeVisible();
	const inspect = () => callTool(page, 'inspect_water_network', {});
	const refused = await inspect();
	expect(refused).toMatchObject({ ok: false, error: { code: 'APPROVAL_REQUIRED' } });
	expect(JSON.stringify(refused)).not.toContain('Hill supply');
	const allow = page.getByRole('button', { name: 'Allow water access' });
	await allow.evaluate((button) => (button as HTMLButtonElement).click());
	expect(await inspect()).toMatchObject({ ok: false, error: { code: 'APPROVAL_REQUIRED' } });
	await allow.click();
	const report = await inspect();
	if (!report.ok) throw new Error(report.error.message);
	const case_id = report.data.case_id;
	expect(await callTool(page, 'inspect_water_network', { case_id: 'other' })).toMatchObject({
		ok: false,
		error: { code: 'APPROVAL_REQUIRED' }
	});
	const query = () =>
		callTool(page, 'query_water_network', { case_id, element_kind: 'node', element_ids: ['Hill'] });
	const act = async (name: string, extra: Record<string, unknown> = {}, confirm = true) => {
		const call = callTool(page, name, { case_id, ...extra });
		const dialog = page.getByRole('dialog');
		await expect(dialog).toContainText('Hill supply');
		await dialog
			.getByRole('button', { name: confirm ? 'Confirm water action' : 'Cancel', exact: true })
			.click();
		return await call;
	};
	await expect(
		callTool(page, 'simulate_water', { case_id, method: 'invalid' })
	).resolves.toMatchObject({ ok: false, error: { code: 'INVALID_INPUT' } });
	await expect(act('simulate_water', {}, false)).resolves.toMatchObject({
		ok: false,
		error: { code: 'CANCELLED' }
	});
	await expect(page.getByTestId('water-scrubber')).toHaveCount(0);
	await expect(act('simulate_water', { method: 'gga' })).resolves.toMatchObject({
		ok: true,
		data: { instants: 3 }
	});
	await expect(page.getByTestId('water-scrubber')).toHaveValue('4980');
	expect(await query()).toMatchObject({
		ok: true,
		data: { rows: [{ id: 'Hill', pressure_m: expect.any(Number) }] }
	});
	await expect(
		act('select_water_element', { element_kind: 'node', element_id: 'Hill' })
	).resolves.toMatchObject({ ok: true });
	await expect(inspect()).resolves.toMatchObject({ ok: true, data: { selected: { id: 'Hill' } } });
	await page.getByRole('button', { name: 'Undo last water action' }).click();
	await expect(inspect()).resolves.toMatchObject({ ok: true, data: { selected: null } });
	await expect(act('optimize_pump_schedule')).resolves.toMatchObject({
		ok: true,
		data: { periods: 2, energy_kwh: expect.any(Number) }
	});
	await expect(page.getByText('NC local solve over 1 h 23 min, 2 periods')).toBeVisible();
	await page.evaluate(() => {
		window.location.hash = 'view';
	});
	await expect(allow).toBeVisible();
	await expect(query()).resolves.toMatchObject({ ok: false, error: { code: 'APPROVAL_REQUIRED' } });
	await allow.click();
	await page.getByRole('button', { name: 'Revoke water access' }).click();
	await expect(query()).resolves.toMatchObject({ ok: false, error: { code: 'APPROVAL_REQUIRED' } });
	await page.locator('header').getByRole('button', { name: 'Menu', exact: true }).click();
	await page.getByRole('menuitem', { name: 'Settings' }).click();
	await page.getByLabel('Experimental features').uncheck();
	await expect.poll(() => listTools(page)).not.toContain('inspect_water_network');
});

test('the water diagram uses the shown run and the geographic basemap', async ({
	page,
	browserName
}) => {
	await stubCredit(page);
	const input = await enable(page);
	await input.setInputFiles(file);
	await page.getByTestId('water-diagram-toggle').click();
	const legend = page.getByTestId('water-legend');
	const canvas = page.getByRole('application', { name: /Water network diagram/ });
	await expect(canvas).toBeFocused();
	await expect(canvas.locator('canvas').last()).toHaveAttribute('tabindex', '-1');
	await canvas.press(nextControlKey(browserName));
	await expect(page.getByRole('button', { name: 'Drawing', exact: true })).toBeFocused();

	const tool = page.getByRole('toolbar', { name: 'Water diagram' });
	const basemap = tool.getByRole('checkbox', { name: /Basemap/ });
	await expect(basemap).toBeChecked();
	await tool.getByRole('radio', { name: 'Pressure' }).click();
	await expect(legend).toContainText('Simulate');
	await page.getByTestId('water-simulate').click();
	await expect(legend).toContainText('Pressure');
	const upper = legend.getByRole('spinbutton', { name: /above/ });
	await upper.fill('-2');
	await upper.press('Tab');
	await expect(upper).toHaveValue('80');
	await expect(legend.getByRole('alert')).toBeVisible();
	await upper.fill('61');
	await upper.press('Tab');
	await expect(upper).toHaveValue('61');
	await expect(legend.getByRole('alert')).toHaveCount(0);

	await tool.getByRole('radio', { name: 'Pressure' }).press('ArrowRight');
	await expect(legend).toContainText('Head');
	await tool.getByRole('button', { name: 'Fit', exact: true }).click();
	await tool.getByRole('radio', { name: 'Flow' }).click();
	await expect(legend).toContainText('Velocity');
	await page.getByTestId('water-diagram-close').click();
	await expect(page.locator('.maplibregl-ctrl-attrib')).toContainText('OpenStreetMap');
});

test('the compact legend leaves room for the diagram', async ({ page }) => {
	await page.setViewportSize({ width: 320, height: 640 });
	const input = await enable(page);
	await input.setInputFiles(file);
	await page.getByRole('button', { name: 'Hill supply' }).waitFor();
	await page.getByRole('button', { name: 'Network', exact: true }).click();
	await page.getByTestId('water-simulate').click();
	await expect(page.getByTestId('water-scrubber')).toBeVisible();
	await page.getByTestId('water-diagram-toggle').click();
	await page.getByRole('combobox', { name: 'View', exact: true }).selectOption('stress');
	const legend = page.getByTestId('water-legend');
	await expect(legend.getByRole('button', { name: 'Legend' })).toHaveAttribute(
		'aria-expanded',
		'false'
	);
	await legend.getByRole('button').click();
	await expect(legend.getByRole('checkbox', { name: 'Worst over the run' })).toBeInViewport();
	await legend.getByRole('button', { name: 'Hide legend' }).click();
	await page.locator('summary[aria-label="More diagram options"]').click();
	await expect(page.getByRole('checkbox', { name: 'Labels', exact: true })).toBeInViewport();
	await page.keyboard.press('Escape');
	await expect(page.getByRole('checkbox', { name: 'Labels', exact: true })).toBeHidden();
	await page.setViewportSize({ width: 844, height: 390 });
	const diagram = page.getByRole('application', { name: /Water network diagram/ });
	await diagram.press('Escape');
	await expect(page.getByTestId('water-diagram-toggle')).toBeFocused();
});

test('Townsville downloads on request and leaves a namesake local file intact', async ({
	page
}) => {
	test.setTimeout(180_000);
	const url = '/examples/water/townsville.inp.gz';
	const downloads: string[] = [];
	page.on('request', (r) => {
		if (new URL(r.url()).pathname === url) downloads.push(r.url());
	});
	const input = await enable(page);
	await input.setInputFiles({ ...file, name: 'townsville.inp' });
	const own = page.getByRole('heading', { name: 'Hill supply' });
	await expect(own).toBeVisible();
	const menu = page.locator('[data-tour="case-menu"]');
	await menu.click();
	expect(downloads).toEqual([]);
	await page.getByTestId('water-example-chip').getByRole('button').click();
	await expect(page.getByTestId('water-coordinates')).toContainText('EPSG:7855', {
		timeout: 45_000
	});
	expect(downloads).toHaveLength(1);
	await menu.click();
	await expect(page.getByTestId('water-example-chip')).toHaveCount(0);
	const cases = page.getByTestId('water-case-chip');
	await expect(cases).toHaveCount(2);
	await cases.getByRole('button', { name: /^Hill supply/ }).click();
	await expect(own).toBeVisible();
	await menu.click();
	await cases.getByRole('button', { name: /^Townsville/ }).click();
	await page.getByTestId('water-simulate').click();
	await expect(page.getByTestId('water-scrubber')).toHaveValue('86400', { timeout: 110_000 });
	expect(downloads).toHaveLength(1);
});

test('a water link waits for permission to use experimental features', async ({ page }) => {
	let downloads = 0;
	page.on('request', (r) => {
		if (r.url().endsWith('/townsville.inp.gz')) downloads++;
	});
	await page.goto('/?example=townsville');
	await expect(
		page.getByText(/To open Townsville, enable Experimental features/).last()
	).toBeVisible();
	expect(downloads).toBe(0);
});

test('a direct link opens the selected water example after settings restore', async ({ page }) => {
	await enable(page);
	await page.goto('/?example=townsville');
	await expect(page.getByRole('heading', { name: 'Townsville' })).toBeVisible({ timeout: 40000 });
	await expect(page.getByTestId('water-coordinates')).toContainText('EPSG:7855');
});
