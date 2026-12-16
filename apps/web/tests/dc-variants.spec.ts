import { readFile } from 'node:fs/promises';
import { expect, test } from './fixtures/page-errors.js';
import {
	CASE3_COORDS,
	callTool,
	confirmTool,
	grantCaseAccess,
	installWebMcpHarness
} from './fixtures/planning-case.js';
import { openSettings } from './fixtures/chrome.js';

test('DC line model selection in Settings changes the solved problem', async ({ page }) => {
	test.setTimeout(120_000);
	await installWebMcpHarness(page);
	await page.route('**/api/compute', (route) => route.fulfill({ json: { enabled: false } }));
	await page.route('**/api/cases', (route) => route.fulfill({ json: [] }));
	await page.goto('/');
	await expect(page.getByRole('button', { name: 'Choose files' })).toBeEnabled();
	const data = await readFile(
		new URL('../../../crates/tellegen/tests/data/dc_variants/case3_variants.m', import.meta.url)
	);
	await page.locator('input[type="file"][multiple]').setInputFiles([
		{ name: 'case3-coords.csv', mimeType: 'text/csv', buffer: Buffer.from(CASE3_COORDS) },
		{ name: 'variants.m', mimeType: 'text/plain', buffer: data }
	]);
	await expect(page.locator('dl.stats')).toContainText(/\$[\d,.]+\/h/, { timeout: 60_000 });
	await openSettings(page);
	const selector = page
		.getByRole('region', { name: 'Common settings' })
		.getByRole('combobox', { name: 'DC line model', exact: true });
	await expect(selector).toBeEnabled({ timeout: 60_000 });
	await expect(selector).toHaveValue('null');
	await grantCaseAccess(page);
	const baseline = await callTool(page, 'inspect_case', {});
	if (!baseline.ok) throw new Error('No base solve');
	for (const formula of [
		'series_susceptance_no_phase_shift',
		'tap_adjusted_reactance',
		'tap_adjusted_series_susceptance',
		'reactance_only'
	]) {
		await selector.selectOption(formula);
		await expect(selector).toBeEnabled();
		await grantCaseAccess(page, 'Modify');
		await expect
			.poll(async () => {
				const inspected = await callTool(page, 'inspect_case', {});
				return inspected.ok
					? (inspected.data.solution as { branch_susceptance_formula?: string })
							.branch_susceptance_formula
					: null;
			})
			.toBe(formula);
		await expect(selector).toBeEnabled();
		const result = await callTool(page, 'inspect_case', {});
		expect(result).toMatchObject({
			ok: true,
			data: { solution: { branch_susceptance_formula: formula } }
		});
		if (!result.ok) throw new Error('No variant solve');
		const edit = {
			case_id: result.data.case_id,
			expected_revision: result.data.revision,
			demand: [{ bus_id: '2', delta_mw: 0.001 }]
		};
		const preview = await callTool(page, 'preview_case_update', edit);
		expect(preview).toMatchObject({ ok: true });
		const updated = await confirmTool(page, 'update_case', edit);
		expect(updated).toMatchObject({
			ok: true,
			data: { solution: { branch_susceptance_formula: formula } }
		});
		if (!preview.ok || !updated.ok) throw new Error('No variant preview/update');
		expect((preview.data.prediction as { objective: number }).objective).toBeCloseTo(
			(updated.data.solution as { objective: number }).objective,
			5
		);
		await grantCaseAccess(page, 'Modify');
		const reset = await confirmTool(page, 'reset_case', {
			case_id: result.data.case_id,
			expected_revision: updated.data.revision
		});
		expect(reset).toMatchObject({ ok: true });
		await grantCaseAccess(page);
		const afterReset = await callTool(page, 'inspect_case', {});
		expect(afterReset).toMatchObject({
			ok: true,
			data: { solution: { branch_susceptance_formula: formula } }
		});
		expect((result.data.solution as { objective: number }).objective).not.toBe(
			(baseline.data.solution as { objective: number }).objective
		);
	}
});
