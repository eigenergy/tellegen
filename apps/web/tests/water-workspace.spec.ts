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
	const start = page.getByRole('heading', { name: 'Drop your case here' });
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
