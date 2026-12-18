import { readFile } from 'node:fs/promises';
import type { Page, Route } from '@playwright/test';
import { openCaseMenu, showNetwork } from './fixtures/chrome.js';
import { runCalculation } from './fixtures/calculation.js';
import { expect, test } from './fixtures/page-errors.js';
import { toolExposure } from '../src/lib/webmcp/exposure.js';
import {
	CASE3_COORDS,
	CASE3_PLANNING,
	callTool,
	confirmTool,
	grantCaseAccess,
	installWebMcpHarness,
	listTools
} from './fixtures/planning-case.js';

const denied = {
	ok: false,
	error: { code: 'APPROVAL_REQUIRED', message: 'Host approval is required for this call.' }
};

test.beforeEach(async ({ page }) => {
	await page.context().route(/^https?:\/\/(?!127\.0\.0\.1:)/, (route) => route.abort());
	await installWebMcpHarness(page);
	await page.route('**/api/compute', (route) => route.fulfill({ json: { enabled: false } }));
	await page.route('**/api/cases', (route) => route.fulfill({ json: [] }));
});

async function start(page: Page) {
	await page.goto('/?debug');
	await expect(page.locator('html')).toHaveAttribute('data-webmcp', 'ready');
	await expect(page.getByRole('button', { name: 'Choose files' })).toBeEnabled();
}

async function openFile(page: Page, name: string, count = 1) {
	await page.locator('header input[type=file]').setInputFiles([
		{ name: name + '.csv', mimeType: 'text/csv', buffer: Buffer.from(CASE3_COORDS) },
		{
			name: name + '.m',
			mimeType: 'text/plain',
			buffer: Buffer.from(CASE3_PLANNING.replace('case3test', name))
		}
	]);
	await expect(page.locator('.case-chip.local')).toHaveCount(count);
	await expect(page.locator('.solvecard')).toHaveAttribute('data-calculation', 'dcopf');
}

async function openAgent(page: Page) {
	const tab = page.locator('.panel-toolbar').getByRole('button', { name: 'Agent', exact: true });
	if ((await tab.getAttribute('aria-pressed')) !== 'true') await tab.click();
	const panel = page.getByRole('region', { name: 'Case permissions' });
	await expect(panel).toBeVisible();
	return panel;
}

async function allow(page: Page) {
	const panel = await openAgent(page);
	await panel.getByRole('button', { name: 'Allow read access' }).click();
	await expect(panel.getByText('Read access on')).toBeVisible();
	const reply = await callTool(page, 'inspect_case', {});
	if (!reply.ok) throw new Error(reply.error.message);
	return { case_id: reply.data.case_id, expected_revision: reply.data.revision };
}

test('only a direct parent at an explicitly listed origin can expose an embedded tool', () => {
	const origin = 'https://example.test';
	const host = 'https://host.test';
	const parent = {};
	const frame = (ancestorOrigins: string[], top = parent, ownOrigin = origin) =>
		({
			origin: ownOrigin,
			location: { origin, ancestorOrigins },
			parent,
			top
		}) as unknown as Window;
	expect(toolExposure(frame([host]), '')).toBeNull();
	expect(toolExposure(frame([host]), '*')).toBeNull();
	expect(toolExposure(frame([]), host)).toBeNull();
	expect(toolExposure(frame(['null']), 'null')).toBeNull();
	expect(toolExposure(frame([host], parent, 'null'), host)).toBeNull();
	expect(toolExposure(frame([host], {}), host)).toBeNull();
	expect(toolExposure(frame([host + '.invalid']), host)).toBeNull();
	expect(toolExposure(frame([origin]), '')).toBeNull();
	expect(toolExposure(frame([origin]), origin)).toEqual({});
	expect(toolExposure(frame([host]), origin + ',' + host)).toEqual({ exposedTo: [host] });
});

async function submitComparison(page: Page, change = '10') {
	const tab = page.getByRole('button', { name: 'Compare scenarios', exact: true });
	if ((await tab.getAttribute('aria-pressed')) !== 'true') await tab.click();
	const panel = page.locator('[data-panel=comparisons]');
	const setup = panel.getByRole('button', { name: /^(Edit|New) comparison$/ });
	if (await setup.isVisible()) await setup.click();
	await panel.getByRole('checkbox', { name: /^Bus 1(,|$)/ }).check();
	await panel.getByRole('checkbox', { name: /^Bus 2(,|$)/ }).check();
	await panel.getByLabel('Change (MW)', { exact: true }).fill(change);
	await panel.getByRole('button', { name: 'Run comparison' }).click();
	await expect(panel.getByText(/2 of 2 evaluated/)).toBeVisible();
}

test('manual comparisons end the grant for an imported file', async ({ page }) => {
	await start(page);
	await openFile(page, 'private_trials');
	const before = await allow(page);
	await submitComparison(page);
	expect(await callTool(page, 'inspect_case', {})).toEqual(denied);
	expect(await allow(page)).toEqual(before);
});

async function preparePublicTransmission(page: Page) {
	const port = Number(
		process.env.TELLEGEN_MC_PREVIEW_PORT ?? Number(process.env.TELLEGEN_PREVIEW_PORT ?? 4173) + 1
	);
	await page.goto(`http://127.0.0.1:${port}/acopf.html`);
	await page.waitForFunction(() => typeof window.prepareBackendTransmissionCase === 'function');
	const { network, solution, moduleJson, nGen } = await page.evaluate(
		(text) => window.prepareBackendTransmissionCase(text),
		CASE3_PLANNING
	);
	await page.route('**/api/cases', (route) =>
		route.fulfill({
			json: [
				{
					id: network.id,
					name: network.name,
					n_bus: network.buses.length,
					n_branch: network.branches.length,
					n_gen: nGen
				}
			]
		})
	);
	await page.route('**/api/cases/transmission/network', (route) =>
		route.fulfill({ json: network })
	);
	await page.route('**/api/cases/transmission/solution', (route) =>
		route.fulfill({ json: solution })
	);
	await page.route('**/api/cases/transmission/case', (route) =>
		route.fulfill({ contentType: 'application/json', body: moduleJson })
	);
	return network;
}

async function openPublicTransmission(page: Page) {
	const network = await preparePublicTransmission(page);
	await page.goto('/?case=default');
	await expect(page.locator('#formulation-select')).toBeEnabled();
	return network;
}

test('receiving the first solution respects a revoked example grant', async ({ page }) => {
	await preparePublicTransmission(page);
	let release!: (route: Route) => void;
	const delayed = new Promise<Route>((resolve) => (release = resolve));
	await page.route('**/api/cases/transmission/solution', release, { times: 1 });
	await page.goto('/?case=default', { waitUntil: 'domcontentloaded' });
	const download = await delayed;
	const panel = await openAgent(page);
	try {
		await panel.getByRole('button', { name: 'Revoke access' }).click();
	} finally {
		await download.fallback();
	}
	await expect(page.locator('#formulation-select')).toBeEnabled();
	await expect(panel.getByRole('button', { name: 'Allow read access' })).toBeVisible();
	expect(await callTool(page, 'inspect_case', {})).toEqual(denied);
	await allow(page);
});

test('a delayed example download cannot restore revoked access', async ({ page }) => {
	await openPublicTransmission(page);
	const panel = await openAgent(page);
	let release!: (route: Route) => void;
	const delayed = new Promise<Route>((resolve) => (release = resolve));
	await page.route('**/api/cases/transmission/case', release, { times: 1 });
	const pending = callTool(page, 'inspect_case', {});
	const download = await delayed;
	try {
		await panel.getByRole('button', { name: 'Revoke access' }).click();
	} finally {
		await download.fallback();
	}
	expect(await pending).toEqual(denied);
	// Check again after the bytes have arrived, even if revocation already
	// cancelled the pending tool response.
	const response = await download.request().response();
	expect(response?.ok()).toBe(true);
	await response?.finished();
	expect(await callTool(page, 'inspect_case', {})).toEqual(denied);
	await allow(page);
});

test('manual comparisons add private data to a public example', async ({ page }) => {
	const network = await openPublicTransmission(page);
	const baseline = await callTool(page, 'inspect_case', {});
	if (!baseline.ok) throw new Error(baseline.error.message);
	expect(baseline.data.source_digest).toMatch(/^sha256:[0-9a-f]{64}$/);
	expect(await callTool(page, 'inspect_case', {})).toMatchObject({
		ok: true,
		data: { revision: baseline.data.revision, source_digest: baseline.data.source_digest }
	});
	const started = await callTool(page, 'compare_scenarios', {
		case_id: network.id,
		expected_revision: baseline.data.revision,
		spec: { scenarios: [{ id: 'public', demand: [{ bus_id: '2', delta_mw: 1 }] }] }
	});
	if (!started.ok) throw new Error(started.error.message);
	const { job_id } = started.data;
	await expect
		.poll(async () => {
			const rows = await callTool(page, 'scenario_results', { job_id });
			return rows.ok && rows.data.status;
		})
		.toBe('complete');
	await submitComparison(page);
	expect(await callTool(page, 'inspect_case', {})).toEqual(denied);
	expect(await callTool(page, 'scenario_results', { job_id })).toEqual(denied);
	const grant = await allow(page);
	expect(await callTool(page, 'scenario_results', { job_id })).toMatchObject({ ok: true });

	await failManualEdit(page, grant);
	await submitComparison(page, '39');
	expect(await callTool(page, 'inspect_case', {})).toEqual(denied);
	expect(await callTool(page, 'diagnose_scenario', {})).toEqual(denied);
});

test('private tools disclose nothing until a human grants this revision', async ({ page }) => {
	await start(page);
	await openFile(page, 'private_alpha');
	await expect.poll(() => listTools(page)).not.toContain('propose_capacity_plan');
	for (const [name, args] of [
		['inspect_case', {}],
		['inspect_settings', {}],
		['inspect_study', {}],
		['inspect_study', { study_id: 'other' }],
		['list_cases', {}],
		['select_case', { case_id: 'local-1' }],
		['query_network', { case_id: 'local-1', element_kind: 'bus' }],
		['scenario_results', { job_id: 'last' }],
		['diagnose_scenario', {}],
		['inspect_webmcp_registration', {}]
	] as const)
		expect(await callTool(page, name, args), name).toEqual(denied);

	const panel = await openAgent(page);
	await expect(panel).toContainText('providers');
	await panel
		.getByRole('button', { name: 'Allow read access' })
		.evaluate((node) => (node as HTMLButtonElement).click());
	expect(await callTool(page, 'inspect_case', {})).toEqual(denied);
	const active = await allow(page);
	await expect.poll(() => listTools(page)).toContain('propose_capacity_plan');
	expect(await callTool(page, 'inspect_study', {})).toEqual(denied);
	expect(
		await callTool(page, 'query_network', {
			case_id: active.case_id,
			element_kind: 'bus'
		})
	).toMatchObject({ ok: true, data: { matched: 3 } });
	expect(await callTool(page, 'export_case', { ...active, format: 'matpower' })).toEqual(denied);
	await panel.getByRole('button', { name: 'Revoke access' }).click();
	expect(await callTool(page, 'inspect_case', {})).toEqual(denied);
	await expect.poll(() => listTools(page)).not.toContain('propose_capacity_plan');
	await allow(page);
	const interrupted = await page.evaluate(() => {
		const host = (
			window as unknown as {
				__tellegenWebMcpTest: { execute(name: string, args: object): Promise<unknown> };
			}
		).__tellegenWebMcpTest;
		const reading = host.execute('inspect_case', {});
		window.dispatchEvent(new PageTransitionEvent('pagehide', { persisted: true }));
		window.dispatchEvent(new PageTransitionEvent('pageshow', { persisted: true }));
		return reading;
	});
	expect(interrupted).toEqual(denied);
	expect(await callTool(page, 'list_cases', {})).toEqual(denied);
});

test('switching, reopening and closing isolate lists, cached scenarios and identifiers', async ({
	page
}) => {
	await start(page);
	await openFile(page, 'private_alpha');
	const first = await allow(page);
	const started = await callTool(page, 'compare_scenarios', {
		...first,
		spec: { scenarios: [{ id: 'secret_scenario', demand: [{ bus_id: '2', delta_mw: 1 }] }] }
	});
	if (!started.ok) throw new Error(started.error.message);
	const { job_id } = started.data;
	await expect
		.poll(async () => {
			const reply = await callTool(page, 'scenario_results', { job_id });
			return reply.ok && reply.data.status;
		})
		.toBe('complete');

	await openFile(page, 'private_beta', 2);
	expect(await callTool(page, 'list_cases', {})).toEqual(denied);
	const second = await allow(page);
	expect(second.case_id).not.toEqual(first.case_id);
	expect(await callTool(page, 'scenario_results', { job_id })).toEqual(denied);
	expect(
		await callTool(page, 'diagnose_scenario', { job_id, scenario_id: 'secret_scenario' })
	).toEqual(denied);
	expect(
		await callTool(page, 'query_network', { case_id: first.case_id, element_kind: 'bus' })
	).toEqual(denied);
	for (const case_id of [first.case_id, 'unknown']) {
		expect(await callTool(page, 'select_case', { case_id })).toEqual(denied);
	}
	const list = await callTool(page, 'list_cases', {});
	expect(list).toMatchObject({
		ok: true,
		data: { total: 1, cases: [{ case_id: second.case_id }] }
	});
	expect(JSON.stringify(list)).not.toContain('private_alpha');

	const menu = await openCaseMenu(page);
	await menu.locator('.case-chip.local .case-activate').first().click();
	expect(await callTool(page, 'inspect_case', {})).toEqual(denied);
	await allow(page);
	await openCaseMenu(page);
	await menu.locator('.case-chip.local .case-remove').first().click();
	await expect(page.locator('.case-chip.local')).toHaveCount(1);
	expect(await callTool(page, 'list_cases', {})).toEqual(denied);
});

test('edit review is specific, single use and leaves a working Undo', async ({ page }) => {
	await start(page);
	await openFile(page, 'editable');
	const context = await allow(page);
	const edit = { ...context, demand: [{ bus_id: '2', delta_mw: 5 }] };
	const review = page.getByRole('dialog', { name: 'Review agent request' });
	expect(await callTool(page, 'update_case', edit)).toEqual(denied);
	await grantCaseAccess(page, 'Modify');
	const declined = callTool(page, 'update_case', edit);
	await expect(review).toContainText('Apply case edits');
	await expect(review).toContainText('"delta_mw": 5');
	await expect(review).toContainText(String(context.expected_revision));
	expect(await callTool(page, 'reset_case', context)).toEqual(denied);
	await review
		.getByRole('button', { name: 'Confirm once' })
		.evaluate((button) => (button as HTMLButtonElement).click());
	await expect(review).toBeVisible();
	await review.getByRole('button', { name: 'Decline' }).click();
	expect(await declined).toEqual(denied);
	expect(await callTool(page, 'inspect_case', {})).toMatchObject({
		ok: true,
		data: { revision: context.expected_revision }
	});
	const committed = await confirmTool(page, 'update_case', edit);
	expect(committed).toMatchObject({
		ok: true,
		data: { demand_edit_count: 1, undo_job_id: expect.any(String) }
	});
	expect(await callTool(page, 'inspect_case', {})).toEqual(denied);
	expect(await callTool(page, 'update_case', edit)).toEqual(denied);
	await page.getByRole('button', { name: 'Undo agent edit' }).click();
	await expect(page.getByRole('button', { name: 'Undo agent edit' })).toHaveCount(0);
	await allow(page);
	expect(await callTool(page, 'inspect_case', {})).toMatchObject({
		ok: true,
		data: { edits: { demand_count: 0 } }
	});
});

test('settings approval is bound to the draft and Undo restores the previous options', async ({
	page
}) => {
	await start(page);
	await openFile(page, 'settings_case');
	const context = await allow(page);
	const original = await callTool(page, 'inspect_settings', {});
	if (!original.ok) throw new Error(original.error.message);
	const request = {
		...context,
		settings_revision: original.data.settings_revision,
		patch: { lazy: { near_binding: 0.9 } }
	};
	expect(await callTool(page, 'update_settings', request)).toEqual(denied);
	await grantCaseAccess(page, 'Modify');
	const pending = callTool(page, 'update_settings', request);
	const review = page.getByRole('dialog', { name: 'Review agent request' });
	await expect(review).toContainText('Change calculation settings');
	await expect(review).toContainText('"near_binding": 0.9');
	await review.getByRole('button', { name: 'Confirm once' }).click();
	expect(await pending).toMatchObject({ ok: true, data: { selected: request.patch } });
	expect(await callTool(page, 'inspect_settings', {})).toEqual(denied);
	await grantCaseAccess(page, 'Modify');
	expect(await callTool(page, 'update_settings', request)).toEqual(denied);
	await page.getByRole('button', { name: 'Undo settings change' }).click();
	expect(await callTool(page, 'inspect_settings', {})).toEqual(denied);
	await allow(page);
	expect(await callTool(page, 'inspect_settings', {})).toMatchObject({
		ok: true,
		data: { selected: original.data.selected, pending: false }
	});
});

test('switching cases cancels a pending edit without applying it to the new file', async ({
	page
}) => {
	await start(page);
	await openFile(page, 'first_edit');
	const context = await allow(page);
	await grantCaseAccess(page, 'Modify');
	const pending = callTool(page, 'update_case', {
		...context,
		demand: [{ bus_id: '2', delta_mw: 5 }]
	});
	const dialog = page.getByRole('dialog', { name: 'Review agent request' });
	await expect(dialog).toBeVisible();
	await openFile(page, 'second_edit', 2);
	await expect(dialog).toHaveCount(0);
	expect(await pending).toEqual(denied);
	expect(await callTool(page, 'inspect_case', {})).toEqual(denied);
	const next = await allow(page);
	expect(next.case_id).not.toBe(context.case_id);
	expect(await callTool(page, 'inspect_case', {})).toMatchObject({
		ok: true,
		data: { edits: { demand_count: 0 } }
	});
});

test('import receipts are limited to the reviewed file and cannot attach a sidecar', async ({
	page
}) => {
	await start(page);
	await openFile(page, 'private_existing');
	const context = await allow(page);
	await grantCaseAccess(page, 'Modify');
	const sidecar = await confirmTool(page, 'import_case', {
		file_name: 'unrelated.json',
		text: '{"type":"FeatureCollection","features":[]}'
	});
	expect(sidecar).toMatchObject({ ok: false, error: { code: 'IMPORT_FAILED' } });
	expect(await callTool(page, 'inspect_case', {})).toMatchObject({
		ok: true,
		data: { case_id: context.case_id, revision: context.expected_revision }
	});
	const text = await readFile(
		new URL('./fixtures/mc-pf-browser/public/mc-pf-three-phase.pio.json', import.meta.url),
		'utf8'
	);
	const imported = await confirmTool(page, 'import_case', {
		file_name: 'distribution.pio.json',
		text
	});
	expect(imported).toMatchObject({ ok: true, data: { opened: [{ kind: 'distribution' }] } });
	expect(JSON.stringify(imported)).not.toContain('private_existing');
	expect(await callTool(page, 'inspect_case', {})).toEqual(denied);
	await openAgent(page);
	await page.getByRole('button', { name: 'Close imported case' }).click();
	await expect(page.getByTestId('distribution-case-chip')).toHaveCount(0);
	expect(await callTool(page, 'list_cases', {})).toEqual(denied);
});

test('a pending export cannot survive revocation and the next file needs fresh confirmation', async ({
	page
}) => {
	await start(page);
	await openFile(page, 'exportable');
	const context = await allow(page);
	const request = { ...context, format: 'matpower' };
	await grantCaseAccess(page, 'Export');
	const files: string[] = [];
	page.on('download', (file) => files.push(file.suggestedFilename()));
	const pending = callTool(page, 'export_case', request);
	const dialog = page.getByRole('dialog', { name: 'Review agent request' });
	await expect(dialog).toContainText('matpower');
	await dialog.getByRole('button', { name: 'Revoke access' }).click();
	expect(await pending).toEqual(denied);
	expect(await callTool(page, 'inspect_case', {})).toEqual(denied);
	await allow(page);
	expect(await callTool(page, 'export_case', request)).toEqual(denied);
	await grantCaseAccess(page, 'Export');
	const download = page.waitForEvent('download');
	expect(await confirmTool(page, 'export_case', request)).toMatchObject({
		ok: true,
		data: { downloaded: true }
	});
	expect(files).toEqual([(await download).suggestedFilename()]);
	const again = callTool(page, 'export_case', request);
	await dialog.getByRole('button', { name: 'Decline' }).click();
	expect(await again).toEqual(denied);
	expect(files).toHaveLength(1);
});

test('a new calculation or saved snapshot requires a fresh grant', async ({ page }) => {
	await start(page);
	await openFile(page, 'private_alpha');
	const first = await allow(page);
	await showNetwork(page);
	await runCalculation(page, 'socwr');
	await expect(page.locator('.solvecard')).toHaveAttribute('data-calculation', 'socwr');
	expect(await callTool(page, 'inspect_case', {})).toEqual(denied);
	const next = await allow(page);
	expect(next.case_id).toBe(first.case_id);
	expect(next.expected_revision).not.toBe(first.expected_revision);
	await page.getByRole('button', { name: 'Saved studies', exact: true }).click();
	await page.getByLabel('Study name').fill('Private draft');
	await page.getByRole('button', { name: 'Save study', exact: true }).click();
	await expect(page.getByRole('heading', { name: 'Private draft' })).toBeVisible();
	await page.getByRole('button', { name: 'Show on map', exact: true }).click();
	expect(await callTool(page, 'inspect_case', {})).toEqual(denied);
	expect(await callTool(page, 'inspect_study', {})).toEqual(denied);
	await allow(page);
	const snapshot = await callTool(page, 'inspect_study', {});
	if (!snapshot.ok) throw new Error(snapshot.error.message);
	expect(snapshot.data.title).toBe('Private draft');
	expect(await callTool(page, 'inspect_study', { study_id: 'other' })).toEqual(denied);
	expect(await callTool(page, 'select_case', { case_id: first.case_id })).toEqual(denied);
	await page.reload();
	await expect(page.locator('html')).toHaveAttribute('data-webmcp', 'ready');
	expect(await callTool(page, 'inspect_study', {})).toEqual(denied);
	expect(await callTool(page, 'inspect_study', { study_id: snapshot.data.id })).toEqual(denied);
});

async function openHostedExample(page: Page) {
	const module = await readFile(
		new URL('./fixtures/mc-pf-browser/public/mc-pf-three-phase.pio.json', import.meta.url),
		'utf8'
	);
	const catalog = ['feeder_a', 'feeder_b'].map((id) => ({
		id,
		name: id,
		model: 'multiconductor',
		n_bus: 2,
		n_branch: 1,
		n_gen: 0
	}));
	await page.route('**/api/cases', (route) => route.fulfill({ json: catalog }));
	await page.route('**/api/cases/*/case', (route) =>
		route.fulfill({ contentType: 'application/json', body: module })
	);
	await page.goto('/?case=default');
	await expect(page.locator('html')).toHaveAttribute('data-webmcp', 'ready');
	await expect(page.getByRole('button', { name: 'Run power flow', exact: true })).toBeEnabled();
	expect(await callTool(page, 'inspect_case', {})).toMatchObject({
		ok: true,
		data: { case_id: 'feeder_a' }
	});
}

for (const action of ['revoking access', 'switching cases', 'changing calculation']) {
	test(`${action} cancels a delayed example without changing the user's selection`, async ({
		page
	}) => {
		await openHostedExample(page);
		await openFile(page, 'private_source');
		const source = await allow(page);
		let hold!: (route: Route) => void;
		const request = new Promise<Route>((resolve) => (hold = resolve));
		await page.route('**/api/cases/feeder_b/case', hold, { times: 1 });
		const pending = callTool(page, 'select_case', { case_id: 'feeder_b' });
		const delayed = await request;
		try {
			const menu = await openCaseMenu(page);
			const loading = menu.getByText('Loading…', { exact: true });
			await expect(loading).toBeVisible();
			if (action === 'switching cases') {
				await menu.getByRole('button', { name: /feeder_a/ }).click();
			} else if (action === 'revoking access') {
				await page.keyboard.press('Escape');
				await page.getByRole('button', { name: 'Revoke access' }).click();
			} else {
				await page.keyboard.press('Escape');
				await showNetwork(page);
				await runCalculation(page, 'socwr');
				await expect(page.locator('.solvecard')).toHaveAttribute('data-calculation', 'socwr');
			}
			expect(await pending).toEqual(denied);
			await openCaseMenu(page);
			await expect(loading).toHaveCount(0);
			await page.keyboard.press('Escape');
		} finally {
			await delayed.fallback();
		}
		if (action === 'switching cases') {
			expect(await callTool(page, 'inspect_case', {})).toMatchObject({
				ok: true,
				data: { case_id: 'feeder_a' }
			});
		} else {
			expect(await callTool(page, 'inspect_case', {})).toEqual(denied);
			const active = await allow(page);
			expect(active.case_id).toBe(source.case_id);
			if (action === 'revoking access') expect(active).toEqual(source);
			else expect(active.expected_revision).not.toBe(source.expected_revision);
		}
		await expect(page.getByTestId('distribution-case-chip')).toHaveCount(1);
	});
}

test('a trusted example stays available while a local file with its name stays private', async ({
	page
}) => {
	await openHostedExample(page);
	expect(await callTool(page, 'select_case', { case_id: 'feeder_b' })).toMatchObject({
		ok: true,
		data: { case_id: 'feeder_b' }
	});
	await openFile(page, 'feeder_b');
	expect(await callTool(page, 'inspect_case', {})).toEqual(denied);
	const privateCase = await allow(page);
	expect(await callTool(page, 'select_case', { case_id: 'feeder_a' })).toMatchObject({ ok: true });
	expect(await callTool(page, 'list_cases', {})).toMatchObject({ ok: true, data: { total: 2 } });
	expect(await callTool(page, 'select_case', { case_id: privateCase.case_id })).toEqual(denied);
});

async function failManualEdit(page: Page, context: Awaited<ReturnType<typeof allow>>) {
	await grantCaseAccess(page, 'Modify');
	await expect(page.locator('#formulation-select option[value="acopf"]')).toHaveJSProperty(
		'disabled',
		false
	);
	const applied = await confirmTool(page, 'update_case', {
		...context,
		formulation: 'acopf',
		demand: [{ bus_id: '2', delta_mw: 1 }]
	});
	expect(applied).toMatchObject({ ok: true });
	const token = await allow(page);
	expect(
		await callTool(page, 'focus_network', {
			case_id: token.case_id,
			target: { kind: 'bus', element_id: '2' }
		})
	).toMatchObject({ ok: true });
	await page.locator('.exact-demand input').fill('1600');
	await page.getByRole('button', { name: 'Set demand', exact: true }).click();
	await expect(page.locator('.solvecard')).toContainText('infeasible');
	expect(await callTool(page, 'diagnose_scenario', {})).toEqual(denied);
	expect(await callTool(page, 'inspect_case', {})).toEqual(denied);
	const accepted = await allow(page);
	expect(accepted).toEqual(token);
	expect(await callTool(page, 'diagnose_scenario', {})).toMatchObject({ ok: true });
}

test('a failed manual edit needs a new grant before diagnosis', async ({ page }) => {
	await start(page);
	await openFile(page, 'manual_failure');
	await failManualEdit(page, await allow(page));
});
