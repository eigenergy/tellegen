import { DEFAULT_OUTPUT_BUDGET } from '@tellegen/webmcp';
import { expect, test } from './fixtures/page-errors.js';
import { runCalculation } from './fixtures/calculation.js';
import {
	CASE3_COORDS,
	CASE3_PLANNING,
	callTool,
	confirmTool,
	grantCaseAccess,
	installWebMcpHarness
} from './fixtures/planning-case.js';

test.beforeEach(async ({ page }) => {
	await installWebMcpHarness(page);
	await page.route('**/api/compute', (route) => route.fulfill({ json: { enabled: false } }));
	await page.route('**/api/cases', (route) => route.fulfill({ json: [] }));
	await page.goto('/');
});

const needsPermission = { ok: false, error: { code: 'APPROVAL_REQUIRED' } };

test('the four-wire guide leads to a reviewed solve and a bounded terminal query', async ({
	page
}) => {
	test.setTimeout(120_000);
	const agent = page.getByRole('button', { name: 'Agent', exact: true });
	await agent.click();
	await expect(page.getByRole('heading', { name: 'Try the four-wire feeder' })).toBeVisible();
	// Returning from the example picker must reveal the new grant subject
	// even if the user was reading the end of the registered tool list.
	await page.getByText(/tools in this tab/).click();
	await page.getByRole('list', { name: 'Registered tools' }).scrollIntoViewIfNeeded();
	await page.getByRole('button', { name: 'Saved analyses', exact: true }).click();
	await page
		.getByRole('combobox', { name: 'Saved analysis', exact: true })
		.selectOption('example:four-wire');
	await expect(
		page
			.getByRole('region', { name: 'Saved analysis workspace' })
			.getByRole('button', { name: 'Run power flow' })
	).toBeEnabled({ timeout: 60_000 });
	await agent.click();
	const permissions = page.getByRole('region', { name: 'Case permissions' });
	await expect(permissions.getByText('pf_3ph_line', { exact: true })).toBeInViewport({
		ratio: 0.99
	});
	await expect(permissions).toContainText('Access off');
	await expect(page.getByRole('button', { name: 'Phase diagram', exact: true })).toBeVisible();
	expect(await callTool(page, 'inspect_case', {})).toMatchObject(needsPermission);
	await permissions.getByRole('button', { name: 'Allow read access' }).click();
	const inspection = await callTool(page, 'inspect_case', {});
	if (!inspection.ok) throw new Error(inspection.error.message);
	expect(inspection.data).toMatchObject({ calculation: 'multiconductor_ac_pf', solution: null });
	const input = { case_id: inspection.data.case_id, expected_revision: inspection.data.revision };
	expect(await callTool(page, 'solve_multiconductor_pf', input)).toMatchObject(needsPermission);
	await permissions.getByRole('button', { name: 'Modify requests off' }).click();
	const run = callTool(page, 'solve_multiconductor_pf', input);
	const dialog = page.getByRole('dialog', { name: 'Review agent request' });
	await expect(dialog).toContainText('Run calculation');
	await expect(dialog).toContainText('Replace the displayed result');
	await dialog.getByRole('button', { name: 'Confirm once' }).click();
	const solved = await run;
	expect(solved).toMatchObject({
		ok: true,
		data: {
			converged: true,
			terminal_count: 8,
			load_model: { status: 'modified', modified_branch_count: 1 }
		}
	});
	if (!solved.ok) throw new Error(solved.error.message);
	expect(Number(solved.data.kcl_residual_a)).toBeLessThan(0.0001);
	expect(await callTool(page, 'inspect_case', {})).toMatchObject(needsPermission);
	await permissions.getByRole('button', { name: 'Allow read access' }).click();
	const query = {
		case_id: input.case_id,
		expected_revision: solved.data.revision,
		element_kind: 'bus',
		sort_by: 'demand_mw',
		fields: ['terminal_values'],
		limit: 1
	};
	expect(
		await callTool(page, 'query_network', { ...query, expected_revision: input.expected_revision })
	).toMatchObject({ ok: false, error: { code: 'STALE_REVISION' } });
	const pageOne = await callTool(page, 'query_network', query);
	expect(JSON.stringify(pageOne).length).toBeLessThanOrEqual(DEFAULT_OUTPUT_BUDGET);
	expect(pageOne).toMatchObject({
		ok: true,
		data: {
			units: { voltage: 'V', current: 'A' },
			matched: 2,
			returned: 1,
			next_offset: 1,
			elements: [
				{
					element_id: 'lb',
					terminal_values: [
						{ terminal: 'a', voltage_v: expect.closeTo(221.75, 2) },
						{ terminal: 'b', voltage_v: expect.closeTo(228.61, 2) },
						{ terminal: 'c', voltage_v: expect.closeTo(213.58, 2) },
						{ terminal: 'n', current_a: expect.closeTo(46.55, 2) }
					]
				}
			]
		}
	});
	expect(await callTool(page, 'query_network', { ...query, offset: 1 })).toMatchObject({
		ok: true,
		data: { next_offset: null, elements: [{ element_id: 'src' }] }
	});
	await page.getByRole('button', { name: 'Activity', exact: true }).click();
	await expect(
		page.locator('[data-webmcp-activity]').getByText('Query network elements').first()
	).toBeVisible();
	await permissions.getByRole('button', { name: 'Revoke access' }).click();
	expect(await callTool(page, 'query_network', query)).toMatchObject(needsPermission);
	await expect(page.getByRole('region', { name: 'Limits', exact: true })).toHaveCount(0);
	await page.getByRole('button', { name: 'Phase results', exact: true }).press('Enter');
	await expect(page.getByRole('application', { name: 'Schematic diagram' })).toBeFocused();
	const schematic = page.getByRole('toolbar', { name: 'Schematic' });
	await expect(schematic).toBeVisible();
	await schematic.getByRole('combobox', { name: 'Color by' }).selectOption('loading-heat');
	await expect(page.locator('.colour-key')).toContainText('Loading');
});

test('the balanced workflow ranks overloaded branches and retrieves one by stable ID', async ({
	page
}) => {
	test.setTimeout(120_000);
	// The scheduled injection at bus 3 overloads the 3–2 circuit in AC power flow.
	const overloaded = CASE3_PLANNING.replace('60 60 60 0 0 1', '30 30 30 0 0 1');
	const chooser = page.waitForEvent('filechooser');
	await page.getByRole('button', { name: 'Choose files' }).click();
	const picker = await chooser;
	await picker.setFiles([
		{ name: 'case3-coords.csv', mimeType: 'text/csv', buffer: Buffer.from(CASE3_COORDS) },
		{ name: 'case3pf.m', mimeType: 'text/plain', buffer: Buffer.from(overloaded) }
	]);
	await expect(page.locator('.solvecard')).toHaveAttribute('data-calculation', 'dcopf', {
		timeout: 60_000
	});
	await runCalculation(page, 'acpf');
	await expect(page.locator('.solvecard')).toHaveAttribute('data-calculation', 'acpf');
	await expect(page.locator('#formulation-select')).toBeEnabled();
	await grantCaseAccess(page, 'Modify');
	const settings = await callTool(page, 'inspect_settings', {});
	if (!settings.ok) throw new Error(settings.error.message);
	const run = await confirmTool(page, 'run_calculation', {
		case_id: settings.data.case_id,
		expected_revision: settings.data.revision,
		settings_revision: settings.data.settings_revision
	});
	expect(run).toMatchObject({ ok: true, data: { calculation: 'acpf' } });
	await grantCaseAccess(page);
	const inspected = await callTool(page, 'inspect_case', {});
	if (!inspected.ok) throw new Error(inspected.error.message);
	const query = {
		case_id: inspected.data.case_id,
		expected_revision: inspected.data.revision,
		element_kind: 'branch',
		sort_by: 'loading',
		direction: 'desc',
		fields: ['loading', 'flow_mw', 'loading_state', 'rating_source'],
		limit: 3
	};
	const ranked = await callTool(page, 'query_network', query);
	expect(JSON.stringify(ranked).length).toBeLessThanOrEqual(DEFAULT_OUTPUT_BUDGET);
	expect(ranked).toMatchObject({
		ok: true,
		data: { returned: 3, units: { flow: 'MW', loading: 'fraction', rating: 'MVA' } }
	});
	if (!ranked.ok) throw new Error(ranked.error.message);
	const rows = ranked.data.elements as {
		element_id: string;
		loading: number;
		loading_state: string;
		flow_mw: number;
	}[];
	expect(rows.filter((row) => row.loading_state === 'violation')).toHaveLength(1);
	expect(rows[0]).toMatchObject({ loading_state: 'violation', rating_source: 'stated' });
	expect(rows[0].loading).toBeGreaterThan(1);
	expect(rows[0].flow_mw).toBeLessThan(-30);
	expect(rows[1].loading).toBeGreaterThanOrEqual(rows[2].loading);
	expect(Object.keys(rows[0]).sort()).toEqual([
		'element_id',
		'flow_mw',
		'loading',
		'loading_state',
		'rating_source'
	]);
	expect(
		await callTool(page, 'query_network', {
			...query,
			element_ids: [rows[0].element_id],
			fields: ['from_bus', 'to_bus']
		})
	).toMatchObject({ ok: true, data: { matched: 1, elements: [{ from_bus: 2, to_bus: 3 }] } });
});
