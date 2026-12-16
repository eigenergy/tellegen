import { readFile } from 'node:fs/promises';
import type { Page } from '@playwright/test';
import { expect, test } from './fixtures/page-errors.js';
import { openSettings } from './fixtures/chrome.js';

const harbor = new URL(
	'../../../crates/tellegen-acopf-wasi/tests/fixtures/harbor.pio.json',
	import.meta.url
);
const calculation = (page: Page) =>
	page.getByRole('combobox', { name: 'Calculation', exact: true }).filter({ visible: true });
const settings = (page: Page) =>
	page.getByRole('button', { name: 'Close settings panel', exact: true });

async function feeder(page: Page) {
	await page.context().route(/^https?:\/\/(?!127\.0\.0\.1:)/, (route) => route.abort());
	await page.route('**/api/compute', (route) => route.fulfill({ json: { enabled: false } }));
	await page.route('**/api/cases', (route) => route.fulfill({ json: [] }));
	await page.goto('/');
	await expect(page.getByRole('button', { name: 'Choose files' })).toBeEnabled();
	await page.locator('input[type=file][multiple]').setInputFiles({
		name: 'harbor.pio.json',
		mimeType: 'application/json',
		buffer: await readFile(harbor)
	});
	await expect(page.getByRole('button', { name: 'Power flow settings', exact: true })).toBeVisible({
		timeout: 30000
	});
	await expect(calculation(page).locator('option[value="mc_linear_opf"]')).toHaveCount(0);
	await openSettings(page);
	await page.getByLabel('Experimental features').check();
	await settings(page).click();
	await expect(calculation(page)).toHaveValue('mc_ac_pf');
	await calculation(page).selectOption('mc_linear_opf');
}

test('experimental dispatch keeps the baseline, estimate and fixed-setpoint check distinct', async ({
	page
}) => {
	await feeder(page);
	const dispatch = page
		.getByRole('region', { name: 'Distribution dispatch' })
		.filter({ visible: true });
	await dispatch.getByRole('checkbox', { name: /Generator roof/ }).check();
	await dispatch.getByLabel(/minimum W$/).fill('1200');
	await dispatch.getByLabel(/maximum W$/).fill('1100');
	await expect(dispatch.getByRole('button', { name: 'Run linear OPF' })).toBeDisabled();
	await dispatch.getByLabel(/minimum W$/).fill('75');
	await dispatch.getByLabel(/minimum var$/).fill('0');
	await dispatch.getByLabel(/maximum var$/).fill('0');
	await dispatch.getByRole('button', { name: 'Model and solver settings' }).click();
	await expect(page.getByLabel('Linearize around')).toHaveValue('baseline');
	await settings(page).click();
	await dispatch.getByRole('button', { name: 'Run linear OPF' }).click();
	const result = page
		.getByRole('region', { name: 'Experimental dispatch result' })
		.filter({ visible: true });
	await expect(result).toContainText('Linear estimate');
	await expect(result).toContainText(/1\.10*\s*kW/);
	await result.getByRole('button', { name: 'Baseline', exact: true }).click();
	await expect(result).toContainText('Baseline AC power flow');
	await result.getByRole('button', { name: 'AC check', exact: true }).click();
	await expect(result).toContainText(/1\.1131\d*\s*kW/);
	await result.getByRole('button', { name: 'Refine with nonlinear OPF' }).click();
	await expect(result).toContainText('Nonlinear solution');
	await expect(result).toContainText(/1\.1131\d*\s*kW/);
	await expect(calculation(page)).toHaveValue('mc_ac_opf');
	await expect(dispatch).toContainText('Solver progress');
	await dispatch.getByRole('button', { name: 'Model and solver settings' }).click();
	await page.getByLabel('Maximum iterations', { exact: true }).fill('1');
	await settings(page).click();
	await expect(result).toHaveCount(0);
	await dispatch.getByRole('button', { name: 'Run nonlinear OPF' }).click();
	await expect(result).toContainText('Stopped IVR iterate');
	await expect(result.getByRole('button', { name: 'AC check' })).toHaveCount(0);
	await calculation(page).selectOption('mc_ac_pf');
	await expect(result).toHaveCount(0);
	await expect(dispatch).toHaveCount(0);
});

test('missing distribution support gives a recovery path without running another calculation', async ({
	page
}) => {
	await page
		.context()
		.route('**/experimental-acopf/tellegen_acopf_wasi.wasm', (route) =>
			route.fulfill({ status: 404, body: '' })
		);
	await feeder(page);
	await expect(
		page.getByRole('alert').filter({ hasText: 'Distribution OPF is unavailable' })
	).toBeVisible();
	await expect(page.getByRole('button', { name: 'Run linear OPF' })).toHaveCount(0);
	await calculation(page).selectOption('mc_ac_pf');
	await expect(page.getByRole('button', { name: 'Power flow settings' })).toBeVisible();
});

test('stop during dispatch startup releases the controls', async ({ page }) => {
	let resume!: () => void;
	const hold = new Promise<void>((resolve) => {
		resume = resolve;
	});
	await page.context().route('**/experimental-acopf/tellegen_acopf_wasi.wasm', async (route) => {
		await hold;
		await route.continue();
	});
	try {
		await feeder(page);
		const dispatch = page.getByRole('region', { name: 'Distribution dispatch' });
		await dispatch.getByRole('button', { name: 'Stop', exact: true }).click();
		await expect(dispatch).toContainText('Dispatch cancelled');
		await expect(calculation(page)).toBeEnabled();
	} finally {
		resume();
	}
	await page.getByRole('button', { name: 'Read current feeder' }).click();
	await expect(page.getByRole('button', { name: 'Run linear OPF' })).toBeEnabled();
});
