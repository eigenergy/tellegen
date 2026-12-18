import type { Page } from '@playwright/test';
import { expect, test } from './fixtures/page-errors.js';
import { CASE14 } from '../../../examples/browser-minimal/src/case14';
import { CASE14_COORDS } from './fixtures/local-case';
import {
	callTool,
	confirmTool,
	grantCaseAccess,
	describeTool,
	installWebMcpHarness,
	type ToolResponse,
	congestCase
} from './fixtures/planning-case';
import { calculationControl } from './fixtures/calculation.js';
import { openMenu } from './fixtures/chrome.js';

test('headless tools inspect, query, focus, preview, mutate, and reject a stale replay', async ({
	page
}) => {
	await installWebMcpHarness(page);
	await page.route('**/api/cases', (route) => {
		void route.fulfill({ json: [] });
	});

	await page.goto('/');
	await expect(page.getByRole('button', { name: 'Choose files' })).toBeEnabled();
	await expect
		.poll(() =>
			page.evaluate(() =>
				(
					window as unknown as { __tellegenWebMcpTest: { list(): string[] } }
				).__tellegenWebMcpTest.list()
			)
		)
		.toEqual(
			[
				'analyze_sensitivity',
				'compare_scenarios',
				'scenario_results',
				'control_comparison',
				'diagnose_scenario',
				'save_analysis',
				'solve_multiconductor_pf',
				'export_case',
				'focus_network',
				'import_case',
				'inspect_case',
				'inspect_settings',
				'update_settings',
				'reset_settings',
				'run_calculation',
				'list_cases',
				'select_case',
				'preview_case_update',
				'query_network',
				'screen_contingencies',
				'inspect_contingency',
				'reset_case',
				'update_case',
				'branch_study',
				'compare_study_states',
				'create_study',
				'edit_demand',
				'restore_base_case',
				'inspect_study',
				'propose_study',
				'record_study_evidence',
				'revise_study_goal'
			].sort()
		);
	await expect(page.locator('html')).toHaveAttribute('data-webmcp', 'ready');

	await page.locator('input[type="file"][accept*=".m,"]').setInputFiles([
		{
			name: 'case14-coords.csv',
			mimeType: 'text/csv',
			buffer: Buffer.from(CASE14_COORDS)
		},
		{
			name: 'case14synthetic.m',
			mimeType: 'text/plain',
			buffer: Buffer.from(CASE14)
		}
	]);
	await expect(page.locator('.solvecard')).toHaveAttribute('data-calculation', 'dcopf', {
		timeout: 60_000
	});

	await calculationControl(page).idle();
	await grantCaseAccess(page, 'Modify');
	const inspected = await callTool(page, 'inspect_case', {});
	expect(inspected.ok).toBe(true);
	if (!inspected.ok) return;
	const caseId = String(inspected.data.case_id);
	const sessionId = String(inspected.data.session_id);
	const sourceDigest = String(inspected.data.source_digest);
	const revision = String(inspected.data.revision);
	expect(sessionId).toMatch(/^session-/);
	expect(sourceDigest).toMatch(/^sha256:[0-9a-f]{64}$/);
	expect(revision.startsWith(`${sessionId}:r`)).toBe(true);
	expect(Number.parseInt(revision.slice(`${sessionId}:r`.length), 10)).toBeGreaterThan(0);
	expect(JSON.stringify(inspected).length).toBeLessThanOrEqual(1_450);
	await expect(page.locator('[data-webmcp-activity="open"]')).not.toBeVisible();
	await page.getByRole('button', { name: 'Agent', exact: true }).click();
	await expect(page.locator('[data-webmcp-activity="open"]')).toBeVisible();
	await expect(
		page.locator('[data-webmcp-activity="open"]').getByText('Inspect network')
	).toBeVisible();

	const queried = await callTool(page, 'query_network', {
		case_id: caseId,
		element_kind: 'bus',
		sort_by: 'demand_mw',
		limit: 1
	});
	expect(queried.ok).toBe(true);
	if (!queried.ok) return;
	const elements = queried.data.elements as Array<{ element_id: string }>;
	const busId = elements[0].element_id;

	const focused = await callTool(page, 'focus_network', {
		case_id: caseId,
		target: { kind: 'bus', element_id: busId }
	});
	expect(focused).toMatchObject({ ok: true, data: { sensitivity_loaded: true } });
	if (!focused.ok) return;
	const focusedRevision = String(focused.data.revision);
	expect(focusedRevision).toBe(revision);
	// An agent's focus opens the card beside the bus, which holds the readout.
	const selection = page.getByRole('complementary', { name: 'Selection', exact: true });
	await expect(selection.getByTestId('sensitivity-title')).toHaveText(
		`Bus ${busId.replace(/^bus:/, '')}`
	);
	await expect(selection.getByTestId('sensitivity-readout')).toBeVisible();

	const previewed = await callTool(page, 'preview_case_update', {
		case_id: caseId,
		expected_revision: focusedRevision,
		mode: 'increment',
		demand: [{ bus_id: busId, delta_mw: 5 }]
	});
	expect(previewed).toMatchObject({
		ok: true,
		data: { committed: false, revision: focusedRevision }
	});
	if (!previewed.ok) return;
	expect(JSON.stringify(previewed).length).toBeLessThanOrEqual(1_450);
	// The Agent tab stays in front with the record of each call, beside the readout on the map.
	await expect(
		page.locator('.panel-toolbar').getByRole('button', { name: 'Agent', exact: true })
	).toHaveAttribute('aria-pressed', 'true');
	await expect(page.locator('[data-webmcp-activity="open"]')).toBeVisible();
	await expect(
		page.locator('[data-webmcp-activity="open"]').getByText('Predicted', { exact: true }).first()
	).toBeVisible();

	const cancelled = await page.evaluate(
		async ({ caseId, focusedRevision, busId }) =>
			(
				window as unknown as {
					__tellegenWebMcpTest: {
						executeAborted(
							name: string,
							input: Record<string, unknown>,
							delayMs: number
						): Promise<ToolResponse>;
					};
				}
			).__tellegenWebMcpTest.executeAborted(
				'update_case',
				{
					case_id: caseId,
					expected_revision: focusedRevision,
					mode: 'increment',
					demand: [{ bus_id: busId, delta_mw: 5 }]
				},
				10
			),
		{ caseId, focusedRevision, busId }
	);
	expect(cancelled).toMatchObject({ ok: false, error: { code: 'CANCELLED' } });
	const afterCancel = await callTool(page, 'inspect_case', {});
	expect(afterCancel).toMatchObject({
		ok: true,
		data: {
			session_id: sessionId,
			revision: focusedRevision,
			edits: { demand_count: 0, rating_count: 0 }
		}
	});

	const infeasible = await confirmTool(page, 'update_case', {
		case_id: caseId,
		expected_revision: focusedRevision,
		mode: 'set',
		demand: Array.from({ length: 14 }, (_, index) => ({
			bus_id: String(index + 1),
			delta_mw: 50
		}))
	});
	expect(infeasible).toMatchObject({ ok: false });
	const afterFailure = await callTool(page, 'inspect_case', {});
	expect(afterFailure).toMatchObject({
		ok: true,
		data: {
			session_id: sessionId,
			revision: focusedRevision,
			edits: { demand_count: 0, rating_count: 0 }
		}
	});

	const racing = page.evaluate(
		async ({ caseId, revision, busId }) => {
			const harness = (
				window as unknown as {
					__tellegenWebMcpTest: {
						execute(name: string, input: Record<string, unknown>): Promise<ToolResponse>;
					};
				}
			).__tellegenWebMcpTest;
			const update = (deltaMw: number) =>
				harness.execute('update_case', {
					case_id: caseId,
					expected_revision: revision,
					mode: 'increment',
					demand: [{ bus_id: busId, delta_mw: deltaMw }]
				});
			return Promise.all([update(5), update(7)]);
		},
		{ caseId, revision: focusedRevision, busId }
	);
	const review = page.getByRole('dialog', { name: 'Review agent request' });
	await expect(review).toContainText('"delta_mw": 5');
	await review.getByRole('button', { name: 'Confirm once' }).click();
	const raced = await racing;
	const updated = raced.find((response) => response.ok);
	const refused = raced.find((response) => !response.ok);
	expect(refused).toMatchObject({ ok: false, error: { code: 'APPROVAL_REQUIRED' } });
	expect(updated).toBeDefined();
	if (!updated) return;
	expect(updated).toMatchObject({ ok: true, data: { demand_edit_count: 1 } });
	if (!updated.ok) return;
	expect(String(updated.data.revision)).not.toBe(focusedRevision);
	expect(JSON.stringify(updated).length).toBeLessThanOrEqual(1_450);
	const activity = page.locator('[data-webmcp-activity="open"]');
	await expect(activity.getByText('Operational cost ($/h)', { exact: true })).toBeVisible();
	await expect(activity.getByText('Lines at limit', { exact: true })).toBeVisible();

	// Solving revokes the previous case grant.
	await grantCaseAccess(page);
	const refocused = await callTool(page, 'focus_network', {
		case_id: caseId,
		target: { kind: 'bus', element_id: busId }
	});
	expect(refocused).toMatchObject({
		ok: true,
		data: { sensitivity_loaded: true, revision: updated.data.revision }
	});
	await expect(page.getByTestId('response-trace')).toBeVisible();
	await page.locator('.panel-toolbar').getByRole('button', { name: 'Agent', exact: true }).click();

	// Tool deltas are exact values, not slider gestures. A valid update below
	// the UI slider's deadband must survive the transactional solve.
	await grantCaseAccess(page, 'Modify');
	const branchQuery = await callTool(page, 'query_network', {
		case_id: caseId,
		element_kind: 'branch',
		sort_by: 'loading',
		limit: 1
	});
	expect(branchQuery.ok).toBe(true);
	if (!branchQuery.ok) return;
	const branchId = String(
		(branchQuery.data.elements as Array<{ element_id: string }>)[0].element_id
	);
	const ratingRequest = {
		case_id: caseId,
		expected_revision: String(updated.data.revision),
		mode: 'set',
		ratings: [{ branch_id: branchId, delta_mw: 0.1 }]
	};
	const ratingPreview = await callTool(page, 'preview_case_update', ratingRequest);
	expect(ratingPreview.ok).toBe(true);
	const smallRating = await confirmTool(page, 'update_case', ratingRequest);
	expect(smallRating).toMatchObject({ ok: true, data: { rating_edit_count: 1 } });
	await expect(page.getByTestId('experiment-prediction-check').first()).toBeVisible();
	const downloadPromise = page.waitForEvent('download');
	await page.getByTestId('export-experiment-journal').click();
	const download = await downloadPromise;
	expect(download.suggestedFilename()).toBe('tellegen-experiments.json');
	const stream = await download.createReadStream();
	if (!stream) throw new Error('journal download is unavailable');
	const chunks = [];
	for await (const chunk of stream) chunks.push(Buffer.from(chunk));
	const journal = JSON.parse(Buffer.concat(chunks).toString('utf8'));
	expect(journal).toMatchObject({ schema: 'tellegen.experiment-journal', version: 1, sessionId });
	const verified = journal.records.findLast(
		(record: { toolName: string; predictionCheck?: unknown }) =>
			record.toolName === 'update_case' && record.predictionCheck
	);
	expect(verified.input).toEqual(ratingRequest);
	expect(Number.isFinite(verified.predictionCheck.absoluteError)).toBe(true);

	const replay = await callTool(page, 'update_case', {
		case_id: caseId,
		expected_revision: revision,
		mode: 'increment',
		demand: [{ bus_id: busId, delta_mw: 5 }]
	});
	expect(replay).toMatchObject({ ok: false, error: { code: 'APPROVAL_REQUIRED' } });
});

test('a full page reload creates a new WebMCP session id', async ({ page }) => {
	await installWebMcpHarness(page);
	await page.route('**/api/cases', (route) => {
		void route.fulfill({ json: [] });
	});
	await page.goto('/');
	await expect(page.getByRole('button', { name: 'Choose files' })).toBeEnabled();
	const first = await callTool(page, 'inspect_case', {});
	expect(first.ok).toBe(true);
	if (!first.ok) return;
	expect(String(first.data.session_id)).toMatch(/^session-/);

	await page.reload();
	await expect(page.getByRole('button', { name: 'Choose files' })).toBeEnabled();
	const second = await callTool(page, 'inspect_case', {});
	expect(second.ok).toBe(true);
	if (!second.ok) return;
	expect(String(second.data.session_id)).toMatch(/^session-/);
	expect(String(second.data.session_id)).not.toBe(String(first.data.session_id));
});

test('a formulation change revokes the prior grant before an explicit run', async ({ page }) => {
	await installWebMcpHarness(page);
	await page.route('**/api/cases', (route) => {
		void route.fulfill({ json: [] });
	});
	await page.goto('/');
	await expect(page.getByRole('button', { name: 'Choose files' })).toBeEnabled();
	await page.locator('input[type="file"][accept*=".m,"]').setInputFiles([
		{
			name: 'case14-coords.csv',
			mimeType: 'text/csv',
			buffer: Buffer.from(CASE14_COORDS)
		},
		{
			name: 'case14synthetic.m',
			mimeType: 'text/plain',
			buffer: Buffer.from(CASE14)
		}
	]);
	await expect(page.locator('.solvecard')).toHaveAttribute('data-calculation', 'dcopf', {
		timeout: 60_000
	});
	// The card names the calculation while its import solve is still running.
	// Race a permitted settings change with inspection, not a synthetic event on a disabled control.
	await calculationControl(page).idle();

	await grantCaseAccess(page);
	// With the Calculation menu open, choosing a calculation is one synchronous click.
	await openMenu(page, 'Calculation');
	const raced = await page.evaluate(async () => {
		const harness = (
			window as unknown as {
				__tellegenWebMcpTest: {
					execute(name: string, input: Record<string, unknown>): Promise<ToolResponse>;
				};
			}
		).__tellegenWebMcpTest;
		const pending = harness.execute('inspect_case', {});
		const row = document.querySelector<HTMLElement>('[role="menuitemradio"][data-id="socwr"]');
		if (!row) throw new Error('calculation menu is unavailable');
		row.click();
		return pending;
	});
	// The settings draft is resolved asynchronously. Inspection can only
	// finish with the previous result or the generic revocation error.
	if (raced.ok) expect(raced.data.formulation).toBe('dcopf');
	else expect(raced.error.code).toBe('APPROVAL_REQUIRED');
	// Choosing a calculation in the menu runs it.
	await expect(page.locator('.solvecard')).toHaveAttribute('data-calculation', 'socwr', {
		timeout: 60_000
	});
	await calculationControl(page).idle();
	expect(await callTool(page, 'inspect_case', {})).toMatchObject({
		ok: false,
		error: { code: 'APPROVAL_REQUIRED' }
	});
	await grantCaseAccess(page, 'Modify');
	await expect
		.poll(
			async () => {
				const current = await callTool(page, 'inspect_case', {});
				return current.ok ? current.data.formulation : null;
			},
			{ timeout: 60_000 }
		)
		.toBe('socwr');
	await calculationControl(page).idle();
	await calculationControl(page).is('socwr');
	// An agent's explicit run of the same calculation still works.
	const selected = await callTool(page, 'inspect_settings', {});
	if (!selected.ok) throw new Error(selected.error.message);
	expect(selected.data.calculation).toBe('socwr');
	const run = await confirmTool(page, 'run_calculation', {
		case_id: selected.data.case_id,
		expected_revision: selected.data.revision,
		settings_revision: selected.data.settings_revision
	});
	expect(run).toMatchObject({ ok: true, data: { calculation: 'socwr' } });
	await grantCaseAccess(page);
	const retried = await callTool(page, 'inspect_case', {});
	expect(retried).toMatchObject({ ok: true, data: { formulation: 'socwr' } });
});

test('a dynamic planning registration failure is visible in the interface', async ({ page }) => {
	await installWebMcpHarness(page, 'propose_capacity_plan');
	await page.route('**/api/cases', (route) => {
		void route.fulfill({ json: [] });
	});
	await page.goto('/');
	await expect(page.getByRole('button', { name: 'Choose files' })).toBeEnabled();

	await page.locator('input[type="file"][accept*=".m,"]').setInputFiles([
		{
			name: 'case14-coords.csv',
			mimeType: 'text/csv',
			buffer: Buffer.from(CASE14_COORDS)
		},
		{
			name: 'case14synthetic.m',
			mimeType: 'text/plain',
			buffer: Buffer.from(CASE14)
		}
	]);
	await expect(page.locator('.solvecard')).toHaveAttribute('data-calculation', 'dcopf', {
		timeout: 60_000
	});

	await grantCaseAccess(page);
	await expect(page.locator('html')).toHaveAttribute('data-webmcp', 'error');
	await page.getByRole('button', { name: 'Agent', exact: true }).click();
	await page.getByRole('button', { name: 'Activity', exact: true }).click();
	const registrationError = page.getByTestId('webmcp-registration-error');
	await expect(registrationError).toHaveText('Tools failed to load');
	await expect(registrationError).toHaveAttribute(
		'title',
		/registration refused for propose_capacity_plan/
	);
	await expect
		.poll(() =>
			page.evaluate(() =>
				(
					window as unknown as { __tellegenWebMcpTest: { list(): string[] } }
				).__tellegenWebMcpTest.list()
			)
		)
		.toEqual(
			[
				'analyze_sensitivity',
				'compare_scenarios',
				'scenario_results',
				'control_comparison',
				'diagnose_scenario',
				'save_analysis',
				'solve_multiconductor_pf',
				'export_case',
				'focus_network',
				'import_case',
				'inspect_case',
				'inspect_settings',
				'update_settings',
				'reset_settings',
				'run_calculation',
				'list_cases',
				'select_case',
				'preview_case_update',
				'query_network',
				'screen_contingencies',
				'inspect_contingency',
				'reset_case',
				'update_case',
				'branch_study',
				'compare_study_states',
				'create_study',
				'edit_demand',
				'restore_base_case',
				'inspect_study',
				'propose_study',
				'record_study_evidence',
				'revise_study_goal'
			].sort()
		);
});

test('an agent call shows the activity ribbon with the Agent panel closed, and the ribbon opens the panel', async ({
	page
}) => {
	await installWebMcpHarness(page);
	const { caseId } = await congestCase(page);
	await expect(page.locator('[data-webmcp-activity="open"]')).not.toBeVisible();

	const queried = await callTool(page, 'query_network', {
		case_id: caseId,
		element_kind: 'branch',
		sort_by: 'loading',
		limit: 2
	});
	expect(queried.ok).toBe(true);
	const ribbon = page.getByTestId('agent-ribbon');
	await expect(ribbon).toBeVisible();
	await expect(ribbon).toHaveAttribute('data-status', 'done');
	await expect(ribbon).toContainText('Query network elements');
	await expect(page.getByTestId('agent-ribbon-summary')).toHaveText('2 of 3 lines');

	// A failure stays on screen in a word or two; the tool's message is in the Agent panel.
	const failed = await callTool(page, 'focus_network', {
		case_id: 'no-such-case',
		target: { kind: 'bus', element_id: '1' }
	});
	expect(failed.ok).toBe(false);
	await expect(ribbon).toHaveAttribute('data-status', 'failed');
	await expect(ribbon).toContainText('Focus network element');
	await expect(page.getByTestId('agent-ribbon-summary')).toHaveText('Needs approval');

	await ribbon.click();
	await expect(page.locator('[data-webmcp-activity="open"]')).toBeVisible();
	await expect(
		page.locator('[data-webmcp-activity="open"]').getByText('Focus network element')
	).toBeVisible();

	// The ribbon leaves on its own once the result has been on screen a while.
	await expect(ribbon).toHaveCount(0, { timeout: 12_000 });
});

test('Hide panels keeps the ribbon, and the ribbon shows the panels to open the Agent panel', async ({
	page
}) => {
	await installWebMcpHarness(page);
	await congestCase(page);
	await page.keyboard.press('ControlOrMeta+k');
	const dialog = page.getByRole('dialog', { name: 'Command palette' });
	await dialog.getByRole('combobox').fill('hide panels');
	await page.keyboard.press('Enter');
	await expect(page.getByRole('button', { name: 'Show panels', exact: true })).toBeVisible();
	await callTool(page, 'inspect_case', {});
	const ribbon = page.getByTestId('agent-ribbon');
	await expect(ribbon).toBeVisible();
	await ribbon.click();
	await expect(page.locator('[data-webmcp-activity="open"]')).toBeVisible();
});
