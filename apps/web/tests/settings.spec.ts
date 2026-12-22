import { expect, test } from './fixtures/page-errors.js';
import { openSettings } from './fixtures/chrome.js';
import { runCalculation } from './fixtures/calculation.js';
import type { Page } from '@playwright/test';
import { CASE14 } from '../../../examples/browser-minimal/src/case14';
import { CASE14_COORDS } from './fixtures/local-case';

import {
	callTool,
	confirmTool,
	grantCaseAccess,
	installWebMcpHarness,
	CASE3_PLANNING,
	CASE3_COORDS
} from './fixtures/planning-case.js';

async function read(page: Page, name: string, input: Record<string, unknown> = {}) {
	const answer = await callTool(page, name, input);
	if (!answer.ok) throw new Error(answer.error.message);
	return answer;
}
async function edit(page: Page, name: string, input: Record<string, unknown>) {
	const answer = await confirmTool(page, name, input);
	if (!answer.ok) throw new Error(answer.error.message);
	return answer;
}
test.beforeEach(async ({ page }) => {
	await installWebMcpHarness(page);
	await page.route('**/api/cases', (route) => route.fulfill({ json: [] }));
	await page.route('**/api/compute', (route) => route.fulfill({ json: { enabled: false } }));
	await page.goto('/');
	await expect(page.getByRole('button', { name: 'Choose files' })).toBeEnabled();
});

test('staging AC OPF keeps the DC result and loads the worker only on an approved run', async ({
	page
}) => {
	let workers = 0;
	page.on('worker', (worker) => {
		if (worker.url().includes('acopf-worker')) workers++;
	});
	await page.locator('input[type="file"][multiple]').setInputFiles([
		{ name: 'case3-coords.csv', mimeType: 'text/csv', buffer: Buffer.from(CASE3_COORDS) },
		{ name: 'case3opf.m', mimeType: 'text/plain', buffer: Buffer.from(CASE3_PLANNING) }
	]);
	const card = page.locator('.solvecard');
	await expect(card).toHaveAttribute('data-calculation', 'dcopf');
	await grantCaseAccess(page, 'Modify');
	const settings = (await read(page, 'inspect_settings')).data;
	const staged = await edit(page, 'update_settings', {
		case_id: settings.case_id,
		expected_revision: settings.revision,
		settings_revision: settings.settings_revision,
		calculation: 'acopf',
		patch: {}
	});
	expect(staged.data.calculation).toBe('acopf');
	await expect(card).toHaveAttribute('data-calculation', 'dcopf');
	expect(workers).toBe(0);
	await grantCaseAccess(page, 'Modify');
	const current = (await read(page, 'inspect_settings')).data;
	const run = await edit(page, 'run_calculation', {
		case_id: current.case_id,
		expected_revision: current.revision,
		settings_revision: current.settings_revision
	});
	expect(run.data.accepted_calculation).toBe('acopf');
	await expect(card).toHaveAttribute('data-calculation', 'acopf');
	await expect(card).toContainText('NLP iterations');
	expect(workers).toBe(1);
});

test('common settings stage changes, share them with WebMCP, reject stale writes and retain a failed result', async ({
	page
}, testInfo) => {
	await page
		.locator('header input[type=file]')
		.setInputFiles(
			new URL('./fixtures/mc-pf-browser/public/mc-pf-three-phase.pio.json', import.meta.url)
				.pathname
		);
	await expect(page.getByTestId('distribution-case-chip').first()).toBeAttached();
	await openSettings(page);
	const panel = page.getByRole('region', { name: 'Common settings' });
	const iterations = panel.getByLabel('Max iterations', { exact: true });
	// A change applies and reruns at once: there is no Apply or Run button.
	await expect(panel.getByRole('button', { name: /^(Apply|Run)/ })).toHaveCount(0);
	await iterations.fill('150');
	await iterations.press('Tab');
	await expect(iterations).toBeEnabled({ timeout: 60_000 });
	await grantCaseAccess(page, 'Modify');
	await expect
		.poll(async () => (await read(page, 'inspect_settings')).data.accepted, { timeout: 60_000 })
		.toMatchObject({ max_iterations: 150 });
	await expect(iterations).toBeEnabled({ timeout: 60_000 });
	let inspected = await read(page, 'inspect_settings');
	expect(inspected.ok).toBe(true);
	expect(inspected.data.selected).toMatchObject({ max_iterations: 150 });
	const field = await read(page, 'inspect_settings', { field: 'max_iterations' });
	expect(field.ok).toBe(true);
	expect(field.data.field).toMatchObject({ key: 'max_iterations', type: 'integer', default: 100 });
	const binding = {
		case_id: inspected.data.case_id,
		expected_revision: inspected.data.revision,
		settings_revision: inspected.data.settings_revision
	};
	const update = await edit(page, 'update_settings', {
		...binding,
		patch: { max_iterations: 200 }
	});
	expect(update.ok).toBe(true);
	await expect(iterations).toHaveValue('200');
	const stale = await callTool(page, 'update_settings', {
		...binding,
		patch: { max_iterations: 100 }
	});
	expect(stale.ok).toBe(false);
	expect(stale).toMatchObject({ error: { code: 'APPROVAL_REQUIRED' } });
	await grantCaseAccess(page, 'Modify');
	inspected = await read(page, 'inspect_settings');
	const run = await edit(page, 'run_calculation', {
		case_id: inspected.data.case_id,
		expected_revision: inspected.data.revision,
		settings_revision: inspected.data.settings_revision
	});
	expect(run.ok).toBe(true);
	expect(run.data.accepted).toMatchObject({ max_iterations: 200 });
	await page.screenshot({ path: testInfo.outputPath('settings-desktop.png'), fullPage: true });
	await expect(iterations).toBeEnabled({ timeout: 60_000 });
	await iterations.fill('1');
	await iterations.press('Tab');
	await expect(panel.getByRole('alert')).toHaveText('Did not converge', { timeout: 60_000 });
	await grantCaseAccess(page);
	inspected = await read(page, 'inspect_settings');
	expect(inspected.data.accepted).toMatchObject({ max_iterations: 200 });
	expect(inspected.data.pending).toBe(true);
	await panel.getByRole('combobox', { name: 'Theme', exact: true }).selectOption('dark');
	await panel.getByRole('combobox', { name: 'Bus sizing', exact: true }).selectOption('uniform');
	const preferences = await read(page, 'inspect_settings', { scope: 'display' });
	expect(preferences.data.selected).toMatchObject({ theme: 'dark', busSizing: 'uniform' });
	await page.reload();
	await expect(page.locator('.tellegen')).toHaveAttribute('data-theme', 'dark');
});

test('an explicit run applies the calculation draft and agent edits retain its options', async ({
	page
}) => {
	await page.locator('header input[type=file]').setInputFiles([
		{ name: 'case14.m', mimeType: 'text/plain', buffer: Buffer.from(CASE14) },
		{ name: 'case14-coords.csv', mimeType: 'text/csv', buffer: Buffer.from(CASE14_COORDS) }
	]);
	const result = page.locator('.solvecard');
	await expect(result).toHaveAttribute('data-calculation', 'dcopf', { timeout: 60000 });
	// Choosing a calculation in the Network panel runs it.
	await runCalculation(page, 'acpf');
	await expect(result).toHaveAttribute('data-calculation', 'acpf', { timeout: 60000 });
	await openSettings(page);
	const panel = page.getByRole('region', { name: 'Common settings' });
	// The Network panel chooses the calculation; Settings shows that calculation's options only.
	await expect(panel.getByRole('combobox', { name: 'Type', exact: true })).toHaveCount(0);
	await expect(panel.getByText('Line limits', { exact: true })).toHaveCount(0);
	// Choosing an option applies it and reruns.
	await panel
		.getByRole('combobox', { name: 'Starting voltages', exact: true })
		.selectOption('case');
	await expect(panel.getByRole('combobox', { name: 'Starting voltages' })).toBeEnabled();
	await grantCaseAccess(page, 'Modify');
	await expect
		.poll(async () => (await read(page, 'inspect_settings')).data.accepted)
		.toMatchObject({ start: 'case', enforce_q_limits: true, max_iterations: 50, restarts: 4 });
	const restarts = panel.getByRole('spinbutton', { name: 'Perturbed starts' });
	await restarts.fill('0');
	await restarts.blur();
	await expect(restarts).toBeEnabled();
	await expect
		.poll(async () => callTool(page, 'inspect_settings', {}))
		.toMatchObject({ ok: false, error: { code: 'APPROVAL_REQUIRED' } });
	await grantCaseAccess(page, 'Modify');
	const accepted = {
		start: 'case',
		max_iterations: 50,
		restarts: 0,
		fallback_to_flat: true,
		tolerance: 1e-8,
		max_q_rounds: 12,
		enforce_q_limits: true,
		q_limit_tolerance: 1e-6,
		reference_policy: 'designate'
	};
	await expect
		.poll(async () => (await read(page, 'inspect_settings')).data.accepted)
		.toEqual(accepted);
	await panel.getByText('Tolerances', { exact: true }).click();
	await expect(panel.getByLabel('Power mismatch tolerance (pu)')).toHaveValue('1e-8');
	const inspected = await read(page, 'inspect_settings');
	expect(inspected.ok).toBe(true);
	expect(inspected.data.accepted_calculation).toBe('acpf');
	const current = await read(page, 'inspect_case');
	const updated = await edit(page, 'update_case', {
		case_id: current.data.case_id,
		expected_revision: current.data.revision,
		demand: [{ bus_id: 'bus:2', delta_mw: 1 }]
	});
	expect(updated.ok).toBe(true);
	await grantCaseAccess(page, 'Modify');
	expect((await read(page, 'inspect_settings')).data.accepted).toEqual(accepted);
	const edited = await read(page, 'inspect_case');
	const reset = await edit(page, 'reset_case', {
		case_id: edited.data.case_id,
		expected_revision: edited.data.revision
	});
	expect(reset.ok).toBe(true);
	await grantCaseAccess(page);
	expect((await read(page, 'inspect_settings')).data.accepted).toEqual(accepted);
});

test('partial lazy options agree with accepted settings and remain clean when switching drafts', async ({
	page
}) => {
	await page.locator('header input[type=file]').setInputFiles([
		{ name: 'case14.m', mimeType: 'text/plain', buffer: Buffer.from(CASE14) },
		{ name: 'case14-coords.csv', mimeType: 'text/csv', buffer: Buffer.from(CASE14_COORDS) }
	]);
	await expect(page.locator('.solvecard')).toHaveAttribute('data-calculation', 'dcopf', {
		timeout: 60000
	});
	await grantCaseAccess(page, 'Modify');
	const inspected = await read(page, 'inspect_settings');
	const updated = await edit(page, 'update_settings', {
		case_id: inspected.data.case_id,
		expected_revision: inspected.data.revision,
		settings_revision: inspected.data.settings_revision,
		patch: { lazy: { near_binding: 0.9 } }
	});
	expect(updated.ok).toBe(true);
	expect(updated.data.selected).toMatchObject({ lazy: { near_binding: 0.9, max_rounds: 20 } });
	await openSettings(page);
	const panel = page.getByRole('region', { name: 'Common settings' });
	await expect(panel.getByLabel('Max rounds', { exact: true })).toHaveValue('20');
	await expect(panel.getByLabel('Add above (%)', { exact: true })).toHaveValue('90');
	// The agent's change is not applied yet: Settings says so and offers to run it.
	await expect(panel.getByText('Not applied', { exact: true })).toBeVisible();
	await panel.getByRole('button', { name: 'Run', exact: true }).click();
	await expect(panel.getByText('Not applied', { exact: true })).toHaveCount(0);
	await expect(panel.getByLabel('Max rounds', { exact: true })).toBeEnabled();
	await grantCaseAccess(page);
	await expect
		.poll(async () => (await read(page, 'inspect_settings')).data.pending, { timeout: 60_000 })
		.toBe(false);
	const accepted = await read(page, 'inspect_settings');
	expect(accepted.data.selected).toEqual(accepted.data.accepted);
	await expect(panel.getByText('Not applied', { exact: true })).toHaveCount(0);
});

test('the DC line model is chosen in one place, shared with WebMCP, and can return to the input default', async ({
	page
}) => {
	await page.locator('header input[type=file]').setInputFiles([
		{ name: 'case14.m', mimeType: 'text/plain', buffer: Buffer.from(CASE14) },
		{ name: 'case14-coords.csv', mimeType: 'text/csv', buffer: Buffer.from(CASE14_COORDS) }
	]);
	await expect(page.locator('.solvecard')).toHaveAttribute('data-calculation', 'dcopf', {
		timeout: 60000
	});
	// Settings holds the DC line model, under Calculation; the Network panel does not repeat it.
	await openSettings(page);
	const panel = page.getByRole('region', { name: 'Common settings' });
	await expect(panel.getByLabel('Angle limits', { exact: true })).toBeVisible();
	await expect(panel).not.toContainText('series_susceptance');
	await expect(page.getByRole('combobox', { name: 'DC line model', exact: true })).toHaveCount(1);
	const model = panel.getByRole('combobox', { name: 'DC line model', exact: true });
	await expect(model).toHaveValue('null');
	// One default entry, and plain names for the rest.
	await expect(model.locator('option')).toHaveText([
		'Default',
		'Series impedance',
		'Reactance with taps',
		'Reactance only',
		'Series impedance with taps',
		'Series impedance, no phase shift'
	]);
	await model.selectOption('reactance_only');
	await expect(model).toBeEnabled();
	await grantCaseAccess(page, 'Modify');
	await expect
		.poll(async () => (await read(page, 'inspect_case')).data.solution)
		.toMatchObject({ branch_susceptance_formula: 'reactance_only' });
	expect((await read(page, 'inspect_settings')).data.accepted).toMatchObject({
		branch_susceptance_formula: 'reactance_only'
	});
	// An agent can hand the choice back to the input, which resolves to the default.
	let settings = await read(page, 'inspect_settings');
	const reset = await edit(page, 'update_settings', {
		case_id: settings.data.case_id,
		expected_revision: settings.data.revision,
		settings_revision: settings.data.settings_revision,
		patch: { branch_susceptance_formula: null }
	});
	expect(reset.ok).toBe(true);
	await grantCaseAccess(page, 'Modify');
	settings = await read(page, 'inspect_settings');
	const run = await edit(page, 'run_calculation', {
		case_id: settings.data.case_id,
		expected_revision: settings.data.revision,
		settings_revision: settings.data.settings_revision
	});
	expect(run.ok).toBe(true);
	await grantCaseAccess(page);
	await expect
		.poll(async () => (await read(page, 'inspect_case')).data.solution)
		.toMatchObject({ branch_susceptance_formula: 'series_susceptance' });
	expect((await read(page, 'inspect_settings')).data.accepted).toMatchObject({
		branch_susceptance_formula: null
	});
	await expect(model).toHaveValue('null');
});
