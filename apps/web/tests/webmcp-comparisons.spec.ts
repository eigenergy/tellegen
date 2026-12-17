import { readFile } from 'node:fs/promises';
import type { Page } from '@playwright/test';
import { expect, test } from './fixtures/page-errors.js';
import {
	CASE3_PLANNING,
	congestCase,
	confirmTool,
	grantCaseAccess,
	installWebMcpHarness,
	callTool
} from './fixtures/planning-case.js';
import { calculationControl } from './fixtures/calculation.js';

/** Authorize one exact edit and reopen the new revision for inspection. */
async function change(
	page: Page,
	name: 'update_case' | 'control_comparison',
	args: Record<string, unknown>
) {
	await grantCaseAccess(page, 'Modify');
	const result = await confirmTool(page, name, args);
	if (!result.ok) throw new Error(result.error.message);
	await grantCaseAccess(page);
}

test('sweep IDs round-trip to the correct source equipment through queries, Apply and Undo', async ({
	page
}) => {
	test.setTimeout(180_000);
	await installWebMcpHarness(page);
	await page.route('**/api/compute', (route) => route.fulfill({ json: { enabled: false } }));
	await page.route('**/api/cases', (route) => route.fulfill({ json: [] }));
	await page.goto('/');
	await expect(page.getByRole('button', { name: 'Choose files' })).toBeEnabled();
	const source = JSON.parse(
		await readFile(
			new URL('../../../validation/evidence/studies/native-webmcp/input.pio.json', import.meta.url),
			'utf8'
		)
	);
	const sourceIds = {
		bus: ['bus:2', 'unit-two', 'long-bus-'.repeat(18)],
		branch: ['branch:2', 'long-branch-'.repeat(13), 'line-three']
	};
	const ids = { bus: ['bus:2', 'unit-two', 'bus:3'], branch: ['branch:2', '2', 'line-three'] };
	for (const [i, uid] of sourceIds.bus.entries()) source.value.data.buses[i].uid = uid;
	for (const [i, uid] of sourceIds.branch.entries()) source.value.data.branches[i].uid = uid;
	await page
		.locator('input[type=file]')
		.first()
		.setInputFiles({
			name: 'colliding-uids.pio.json',
			mimeType: 'application/json',
			buffer: Buffer.from(JSON.stringify(source))
		});
	await expect(page.locator('.solvecard')).toHaveAttribute('data-calculation', 'dcopf');
	await grantCaseAccess(page);
	const invoke = async (name: string, args: Record<string, unknown> = {}) => {
		const reply = await callTool(page, name, args);
		if (!reply.ok) throw new Error(name + ' ' + reply.error.message);
		return reply.data;
	};
	const context = async () => {
		const state = await invoke('inspect_case');
		return { case_id: state.case_id, expected_revision: state.revision };
	};
	for (const kind of ['bus', 'branch'] as const) {
		const value = kind === 'bus' ? 'demand_mw' : 'rating_mw';
		const query = async (id: string) => {
			const { elements, matched } = await invoke('query_network', {
				case_id: (await context()).case_id,
				element_kind: kind,
				element_ids: [id],
				fields: ['legacy_id', 'source_uid', value],
				sort_by: 'id'
			});
			expect(matched).toBe(1);
			return (elements as Record<string, string | number>[])[0];
		};
		const base = [];
		for (const [i, id] of ids[kind].entries()) {
			const row = await query(id);
			expect(row).toMatchObject({
				element_id: id,
				source_uid: sourceIds[kind][i],
				legacy_id: i + 1
			});
			base.push(Number(row[value]));
		}
		const sweep = async (selected?: string[]) => {
			const { job_id } = await invoke('compare_scenarios', {
				...(await context()),
				spec: { sweep: { kind, delta_mw: 1, ids: selected } }
			});
			await expect
				.poll(async () => (await invoke('scenario_results', { job_id, limit: 0 })).status)
				.toBe('complete');
			return job_id;
		};
		const job_id = await sweep();
		expect(await invoke('scenario_results', { job_id, limit: 0 })).toMatchObject({
			total: 3,
			successful: 3
		});
		const resultIds = [];
		for (let offset = 0; offset < 3; offset++) {
			const { rows } = await invoke('scenario_results', { job_id, offset, limit: 1 });
			resultIds.push((rows as { id: string }[])[0].id);
		}
		expect(resultIds.sort()).toEqual([...ids[kind]].sort());
		for (const [index, scenario_id] of ids[kind].entries()) {
			await change(page, 'control_comparison', {
				...(await context()),
				job_id,
				action: 'apply',
				scenario_id
			});
			for (const [i, id] of ids[kind].entries())
				expect((await query(id))[value]).toBe(base[i] + Number(i === index));
			await change(page, 'control_comparison', { ...(await context()), job_id, action: 'undo' });
		}
		const filtered = await sweep([ids[kind][0], '1']);
		expect(await invoke('scenario_results', { job_id: filtered, limit: 1 })).toMatchObject({
			total: 1,
			successful: 1,
			rows: [{ id: ids[kind][0] }]
		});
		const edit = kind === 'bus' ? 'demand' : 'ratings';
		const key = kind === 'bus' ? 'bus_id' : 'branch_id';
		await change(page, 'update_case', {
			...(await context()),
			mode: 'set',
			[edit]: [{ [key]: ids[kind][0], delta_mw: 2 }]
		});
		expect((await query(ids[kind][0]))[value]).toBe(base[0] + 2);
		expect((await query(ids[kind][1]))[value]).toBe(base[1]);
	}
});

test('a selected line permits Apply and Undo on a feasibility objective', async ({ page }) => {
	await installWebMcpHarness(page);
	await page.route('**/api/cases', (route) => route.fulfill({ json: [] }));
	await page.goto('/');
	await expect(page.getByRole('button', { name: 'Choose files' })).toBeEnabled();
	const fixture = new URL(
		'../../../validation/evidence/studies/native-webmcp/input.pio.json',
		import.meta.url
	);
	const source = JSON.parse(await readFile(fixture, 'utf8'));
	source.value = {
		type: 'powerio.DcOpfInstance',
		data: {
			network: source.value.data,
			approximation: 'series_susceptance',
			objective: { terms: [] },
			constraints: {
				generator_capability: { select: 'all' },
				voltage_bounds: { select: 'all' },
				thermal_limits: { select: 'all' },
				angle_bounds: { select: 'all' }
			}
		}
	};
	await page
		.locator('input[type=file]')
		.first()
		.setInputFiles({
			name: 'feasibility.pio.json',
			mimeType: 'application/json',
			buffer: Buffer.from(JSON.stringify(source))
		});
	await expect(page.locator('.solvecard')).toHaveAttribute('data-calculation', 'dcopf');
	const invoke = async (name: string, args: Record<string, unknown> = {}) => {
		const reply = await callTool(page, name, args);
		if (!reply.ok) throw new Error(name + ' ' + reply.error.message);
		return reply.data;
	};
	await grantCaseAccess(page);
	const initial = await invoke('inspect_case');
	const case_id = initial.case_id;
	const focus = await invoke('focus_network', {
		case_id,
		target: { kind: 'branch', element_id: '1' }
	});
	expect(focus.sensitivity_loaded).toBe(false);
	const { job_id } = await invoke('compare_scenarios', {
		case_id,
		expected_revision: initial.revision,
		spec: {
			scenarios: [{ id: 'site', demand: [{ bus_id: '2', delta_mw: 1 }] }],
			rank_by: 'max_loading'
		}
	});
	await expect
		.poll(async () => (await invoke('scenario_results', { job_id })).status)
		.toBe('complete');
	const results = await invoke('scenario_results', { job_id, limit: 0 });
	expect(results).toMatchObject({ qualified: 1, baseline: { price_count: 0 } });
	await change(page, 'control_comparison', {
		case_id,
		expected_revision: initial.revision,
		job_id,
		action: 'apply',
		scenario_id: 'site'
	});
	const applied = await invoke('inspect_case');
	expect(applied.edits).toMatchObject({ demand_count: 1 });
	await change(page, 'control_comparison', {
		case_id,
		expected_revision: applied.revision,
		job_id,
		action: 'undo'
	});
	expect((await invoke('inspect_case')).edits).toEqual(initial.edits);
});

test('a failed trial leaves the other scenarios available to apply and undo', async ({ page }) => {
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
		change(page, 'control_comparison', {
			...initial,
			job_id,
			action: 'apply',
			scenario_id: 'two edits'
		});
	await apply();
	expect((await changes()).map((r, i) => r.demand_mw - base[i].demand_mw)).toEqual([1, 2, 0]);
	await change(page, 'control_comparison', { ...(await context()), job_id, action: 'undo' });
	expect(await changes()).toEqual(base);
	await change(page, 'control_comparison', {
		...(await context()),
		job_id,
		action: 'apply',
		scenario_id: 'two edits'
	});
	await change(page, 'update_case', {
		...(await context()),
		mode: 'increment',
		demand: [{ bus_id: '2', delta_mw: 1 }]
	});
	const stale = await callTool(page, 'control_comparison', {
		...(await context()),
		job_id,
		action: 'undo'
	});
	expect(stale).toMatchObject({ ok: false, error: { code: 'APPROVAL_REQUIRED' } });
	expect((await changes()).map((r, i) => r.demand_mw - base[i].demand_mw)).toEqual([1, 3, 0]);
});

test('applied runs on other cases are inaccessible across comparison history', async ({ page }) => {
	test.setTimeout(180_000);
	await installWebMcpHarness(page);
	await page.route('**/api/cases', (route) => route.fulfill({ json: [] }));
	await page.goto('/');
	await expect(page.getByRole('button', { name: 'Choose files' })).toBeEnabled();
	const invoke = async (name: string, args: Record<string, unknown> = {}) => {
		const response = await callTool(page, name, args);
		if (!response.ok) throw new Error(response.error.message);
		return response.data;
	};
	const ids: string[] = [];
	for (let i = 0; i < 5; i++) {
		await page.locator('header input[type=file]').setInputFiles({
			name: 'grid' + i + '.m',
			mimeType: 'text/plain',
			buffer: Buffer.from(
				CASE3_PLANNING.replace('case3test', 'grid' + i).replace(
					'2 1 90 30',
					'2 1 ' + (90 + i) + ' 30'
				)
			)
		});
		await expect(page.locator('.case-chip.local')).toHaveCount(i + 1);
		await expect(page.locator('.solvecard')).toHaveAttribute('data-calculation', 'dcopf');
		await calculationControl(page).idle();
		await grantCaseAccess(page);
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
		await change(page, 'control_comparison', {
			...context,
			job_id,
			action: 'apply',
			scenario_id: 'Add load'
		});
	}
	expect(await callTool(page, 'scenario_results', { job_id: ids[0] })).toMatchObject({
		ok: false,
		error: { code: 'APPROVAL_REQUIRED' }
	});
	expect(await callTool(page, 'scenario_results', { job_id: ids[1] })).toMatchObject({
		ok: false,
		error: { code: 'APPROVAL_REQUIRED' }
	});
	expect(await invoke('scenario_results', { job_id: ids[4] })).toMatchObject({ can_undo: true });
});
