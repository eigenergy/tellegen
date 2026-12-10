import { expect, test } from './fixtures/page-errors.js';
import {
	CASE3_PLANNING,
	congestCase,
	installWebMcpHarness,
	callTool
} from './fixtures/planning-case.js';

test('one invalid trial leaves the other trials and their atomic Apply and Undo usable', async ({
	page
}) => {
	await installWebMcpHarness(page);
	const { caseId } = await congestCase(page);
	const invoke = async (name: string, args: Record<string, unknown> = {}) => {
		const reply = await callTool(page, name, args);
		if (!reply.ok) throw new Error(name + ' ' + reply.error.message);
		return reply.data;
	};
	const context = async () => ({
		case_id: caseId,
		expected_revision: String((await invoke('inspect_case')).revision)
	});
	const initial = await context();
	const run = await invoke('compare_scenarios', {
		...initial,
		spec: {
			scenarios: [
				{
					id: 'two edits',
					demand: [
						{ bus_id: '1', delta_mw: 1 },
						{ bus_id: '2', delta_mw: 2 }
					]
				},
				{ id: 'invalid', demand: [{ bus_id: 'missing', delta_mw: 20 }] },
				{ id: 'alternative', demand: [{ bus_id: '2', delta_mw: 1 }] }
			]
		}
	});
	const job_id = run.job_id;
	await expect
		.poll(async () => (await invoke('scenario_results', { job_id })).status)
		.toBe('complete');
	const results = await invoke('scenario_results', { job_id });
	expect(results).toMatchObject({
		total: 3,
		successful: 2,
		failed: 1,
		infeasible: 0,
		unfinished: 0
	});
	expect(await invoke('scenario_results', { job_id, offset: 2, limit: 1 })).toMatchObject({
		rows: [
			{
				id: 'invalid',
				status: 'failed',
				failure: {
					operation: 'compare_scenarios',
					stage: 'validate_edits',
					equipment: { bus_ids: ['missing'], branch_ids: [], total: 1 }
				}
			}
		]
	});
	expect(await context()).toEqual(initial);
	const changes = async () =>
		(
			await invoke('query_network', {
				case_id: caseId,
				element_kind: 'bus',
				sort_by: 'id',
				direction: 'asc',
				fields: ['demand_mw']
			})
		).elements as { demand_mw: number }[];
	const base = await changes();
	const apply = () =>
		invoke('control_comparison', { ...initial, job_id, action: 'apply', scenario_id: 'two edits' });
	await apply();
	expect((await changes()).map((r, i) => r.demand_mw - base[i].demand_mw)).toEqual([1, 2, 0]);
	await invoke('control_comparison', { ...(await context()), job_id, action: 'undo' });
	expect(await changes()).toEqual(base);
	await invoke('control_comparison', {
		...(await context()),
		job_id,
		action: 'apply',
		scenario_id: 'two edits'
	});
	await invoke('update_case', {
		...(await context()),
		mode: 'increment',
		demand: [{ bus_id: '2', delta_mw: 1 }]
	});
	const stale = await callTool(page, 'control_comparison', {
		...(await context()),
		job_id,
		action: 'undo'
	});
	expect(stale).toMatchObject({ ok: false, error: { code: 'STALE_REVISION' } });
	expect((await changes()).map((r, i) => r.demand_mw - base[i].demand_mw)).toEqual([1, 3, 0]);
});

test('applied runs on other cases expire from the four-comparison history', async ({ page }) => {
	await installWebMcpHarness(page);
	await page.route('**/api/cases', (route) => route.fulfill({ json: [] }));
	await page.goto('/');
	await expect(page.getByText('No cases', { exact: true })).toBeVisible();
	const invoke = async (name: string, args: Record<string, unknown> = {}) => {
		const response = await callTool(page, name, args);
		if (!response.ok) throw new Error(response.error.message);
		return response.data;
	};
	const ids: string[] = [];
	for (let i = 0; i < 5; i++) {
		await invoke('import_case', {
			file_name: 'grid' + i + '.m',
			text: CASE3_PLANNING.replace('case3test', 'grid' + i).replace(
				'2 1 90 30',
				'2 1 ' + (90 + i) + ' 30'
			)
		});
		await expect(page.locator('.solvecard')).toHaveAttribute('data-calculation', 'dcopf');
		const source = await invoke('inspect_case');
		const context = { case_id: source.case_id, expected_revision: source.revision };
		const result = await invoke('compare_scenarios', {
			...context,
			spec: { scenarios: [{ id: 'Add load', demand: [{ bus_id: '2', delta_mw: 1 }] }] }
		});
		const job_id = String(result.job_id);
		ids.push(job_id);
		await expect
			.poll(async () => (await invoke('scenario_results', { job_id })).status)
			.toBe('complete');
		await invoke('control_comparison', {
			...context,
			job_id,
			action: 'apply',
			scenario_id: 'Add load'
		});
	}
	expect(await callTool(page, 'scenario_results', { job_id: ids[0] })).toMatchObject({
		ok: false,
		error: { code: 'INVALID_INPUT' }
	});
	expect(await invoke('scenario_results', { job_id: ids[1] })).toMatchObject({
		status: 'complete'
	});
	expect(await invoke('scenario_results', { job_id: ids[4] })).toMatchObject({ can_undo: true });
});
