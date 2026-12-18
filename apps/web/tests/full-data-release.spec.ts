import { exportStudy } from './fixtures/export-study.js';
import { readFile, writeFile } from 'node:fs/promises';
import type { Page } from '@playwright/test';
import type { Network, Solution } from '@tellegen/engine';
import { expect, test } from './fixtures/page-errors.js';
import {
	callTool,
	confirmTool,
	grantCaseAccess,
	installWebMcpHarness,
	listTools
} from './fixtures/planning-case.js';
import { openCaseMenu } from './fixtures/chrome.js';

test.skip(process.env.TELLEGEN_FULL_DATA !== '1', 'Requires the local public-demo dataset server');
test.use({ trace: 'off' });

test.beforeEach(async ({ page, request }) => {
	const version = JSON.parse(
		await readFile(new URL('../build/_app/version.json', import.meta.url), 'utf8')
	);
	expect(await (await request.get('/_app/version.json')).json()).toEqual(version);
	const currentHtml = await readFile(new URL('../build/index.html', import.meta.url), 'utf8');
	const servedHtml = await (await request.get('/')).text();
	const entries = (html: string) =>
		[...html.matchAll(/_app\/immutable\/entry\/(?:start|app)\.[A-Za-z0-9_-]+\.js/g)]
			.map((match) => match[0])
			.sort();
	expect(entries(servedHtml)).toEqual(entries(currentHtml));
	await installWebMcpHarness(page);
	await page.addInitScript(() => {
		const operations: string[] = [];
		Object.defineProperty(window, '__releaseWorkerOps', { value: operations });
		const post = Worker.prototype.postMessage;
		Worker.prototype.postMessage = function (message: unknown, ...args: unknown[]) {
			const op = (message as { op?: string }).op;
			if (op) operations.push(op);
			return Reflect.apply(post, this, [message, ...args]);
		};
	});
});

async function openDemos(page: Page) {
	await page.goto('/?case=default');
	await expect(page.locator('html')).toHaveAttribute('data-webmcp', 'ready');
	// Tool registration can finish before the hosted case catalogue arrives.
	await expect
		.poll(async () => {
			const listed = await callTool(page, 'list_cases', {});
			if (!listed.ok) return [];
			return (listed.data.cases as Array<{ case_id: string }>).map((entry) => entry.case_id);
		})
		.toEqual(expect.arrayContaining(['case200', 'case500', 'case7000', 'cats']));
}

async function storedSummary(page: Page, selectedId?: string, selectedBus?: string) {
	const menu = page.getByRole('combobox', { name: 'Saved study', exact: true });
	if (!selectedId) {
		await expect(menu).toBeEnabled({ timeout: 90_000 });
		await expect(menu).not.toHaveValue('', { timeout: 90_000 });
	}
	const bundle = await exportStudy(page, selectedId);
	const document = bundle.document;
	const layer = JSON.parse(bundle.artifacts[document.display!.geography].text);
	return {
		id: document.id,
		display: document.display,
		state: document.inspected_state,
		has_solution: !!document.states[document.inspected_state!].solution,
		goal_count: Object.keys(document.goals).length,
		solve_count: Object.values(document.experiments).reduce(
			(count, activity) => count + activity.solve_count,
			0
		),
		sample: layer.features.find(
			(feature: { properties: { id?: string } }) => feature.properties.id === selectedBus
		)?.geometry.coordinates,
		points: layer.features.filter(
			(feature: { geometry: { type: string } }) => feature.geometry.type === 'Point'
		).length
	};
}

async function workerOps(page: Page) {
	return page.evaluate(() => [
		...(window as unknown as { __releaseWorkerOps: string[] }).__releaseWorkerOps
	]);
}

test('all demo cases load and Texas7k saves, queries, differentiates and plans in the browser', async ({
	page,
	request
}, testInfo) => {
	test.setTimeout(300_000);
	const health = await request.get('/api/health');
	expect(health.ok()).toBe(true);
	expect(await health.json()).toMatchObject({ status: 'ok', unavailable: [] });
	await openDemos(page);
	const catalogue = await callTool(page, 'list_cases', {});
	expect(catalogue.ok, JSON.stringify(catalogue)).toBe(true);
	if (!catalogue.ok) throw new Error(catalogue.error.message);
	const cases = catalogue.data.cases as Array<{ case_id: string; availability: string }>;
	expect(cases.map((c) => c.case_id)).toEqual(
		expect.arrayContaining(['case200', 'case500', 'case7000', 'cats'])
	);
	expect(cases.some((c) => c.availability === 'unavailable')).toBe(false);
	for (const caseId of ['case200', 'case500', 'cats', 'case7000']) {
		const selected = await callTool(page, 'select_case', { case_id: caseId });
		expect(selected).toMatchObject({ ok: true, data: { case_id: caseId, state_id: null } });
		const inspected = await callTool(page, 'inspect_case', {});
		expect(inspected.ok, JSON.stringify(inspected)).toBe(true);
		if (!inspected.ok) throw new Error(inspected.error.message);
		expect(inspected.data.solution).toBeTruthy();
	}
	console.info('Full-data check: all four cases loaded');
	const native = await (await request.get('/api/cases/case7000/solution')).json();
	const highest = [...native.prices].sort((a, b) => b.value - a.value)[0];
	const query = {
		case_id: 'case7000',
		element_kind: 'bus',
		sort_by: 'price',
		direction: 'desc',
		limit: 1
	};
	const before = await callTool(page, 'query_network', query);
	expect(before.ok, JSON.stringify(before)).toBe(true);
	if (!before.ok) throw new Error(before.error.message);
	const peak = (
		before.data.elements as Array<{ element_id: string; legacy_id: number; price: number }>
	)[0];
	expect(peak.price).toBeCloseTo(highest.value, 6);
	const ops = await workerOps(page);
	await page.getByRole('button', { name: 'Saved studies', exact: true }).click();
	await page.getByLabel('Study name', { exact: true }).fill('Texas7k saved result');
	await page.getByRole('button', { name: 'Save study', exact: true }).click();
	await expect(
		page.getByRole('heading', { name: 'Texas7k saved result', exact: true })
	).toBeVisible({ timeout: 90_000 });
	const saved = await storedSummary(page);
	console.info('Full-data check: cached Texas7k result saved');
	expect(saved.solve_count).toBe(0);
	expect(saved.goal_count).toBe(0);
	expect(saved.has_solution).toBe(true);
	const afterSaveOps = (await workerOps(page)).slice(ops.length);
	expect(afterSaveOps).not.toContain('study_new');
	expect(afterSaveOps).not.toContain('study_replace_edits');
	expect(saved.points).toBe(6717);
	expect(saved.display?.camera).toBeTruthy();
	await grantCaseAccess(page);
	const after = await callTool(page, 'query_network', query);
	expect(after).toMatchObject({
		ok: true,
		data: { state_id: saved.state, elements: [{ price: peak.price }] }
	});
	await page.getByRole('button', { name: 'New study', exact: true }).click();
	await page.getByLabel('Study name', { exact: true }).fill('Texas7k same view');
	await page.getByRole('button', { name: 'Save study', exact: true }).click();
	await expect(page.getByRole('heading', { name: 'Texas7k same view', exact: true })).toBeVisible({
		timeout: 90_000
	});
	const second = await storedSummary(page);
	console.info('Full-data check: repeated save retained camera and geography');
	expect(second.display?.camera).toEqual(saved.display?.camera);
	expect(second.display?.geography).toBe(saved.display?.geography);
	console.info('Full-data check: requesting Texas7k sensitivity');
	await grantCaseAccess(page);
	const derivative = await callTool(page, 'analyze_sensitivity', {
		case_id: 'case7000',
		target: { kind: 'bus', element_id: peak.element_id },
		limit: 3
	});
	expect(derivative.ok, JSON.stringify(derivative)).toBe(true);
	if (!derivative.ok) throw new Error(derivative.error.message);
	expect((derivative.data.responses as unknown[]).length).toBeGreaterThan(0);
	const live = await callTool(page, 'select_case', { case_id: 'case7000' });
	expect(live).toMatchObject({ ok: true, data: { case_id: 'case7000', state_id: null } });
	await expect.poll(() => listTools(page)).toContain('propose_capacity_plan');
	const branches = await callTool(page, 'query_network', {
		case_id: 'case7000',
		element_kind: 'branch',
		sort_by: 'loading',
		direction: 'desc',
		limit: 3
	});
	if (!branches.ok) throw new Error(branches.error.message);
	const inspected = await callTool(page, 'inspect_case', {});
	if (!inspected.ok) throw new Error(inspected.error.message);
	console.info('Full-data check: requesting bounded Texas7k planning');
	const plan = await callTool(page, 'propose_capacity_plan', {
		case_id: 'case7000',
		expected_revision: inspected.data.revision,
		objective: { kind: 'weighted_lmp', weights: [{ bus_id: peak.element_id, weight: 1 }] },
		candidates: (branches.data.elements as Array<{ element_id: string }>).map(
			(branch) => branch.element_id
		),
		max_increase_per_branch_mw: 10,
		budget_mw: 10,
		increment_mw: 5,
		max_changed_lines: 1,
		exact_solve_budget: 3
	});
	expect(plan.ok, JSON.stringify(plan)).toBe(true);
	if (!plan.ok) throw new Error(plan.error.message);
	expect(Number(plan.data.exact_solves)).toBeLessThanOrEqual(3);
	const final = await callTool(page, 'query_network', query);
	expect(final).toMatchObject({
		ok: true,
		data: { state_id: null, elements: [{ price: peak.price }] }
	});
	const evidence = JSON.stringify(
		{
			version: JSON.parse(
				await readFile(new URL('../build/_app/version.json', import.meta.url), 'utf8')
			),
			case_count: cases.length,
			highest_lmp: peak,
			sensitivity: derivative.data,
			planning: plan.data,
			save_worker_operations: afterSaveOps
		},
		null,
		2
	);
	const evidencePath = testInfo.outputPath('texas7k-evidence.json');
	await writeFile(evidencePath, evidence);
	await testInfo.attach('Texas7k browser evidence', {
		path: evidencePath,
		contentType: 'application/json'
	});
	await page.screenshot({ path: testInfo.outputPath('texas7k-saved-and-planned.png') });
});

test('a geographic attachment copies the selected demo and preserves its result', async ({
	page,
	request
}) => {
	test.setTimeout(180_000);
	await openDemos(page);
	expect(await callTool(page, 'select_case', { case_id: 'case200' })).toMatchObject({ ok: true });
	const network = await (await request.get('/api/cases/case200/network')).json();
	const bus = network.buses.find((entry: { demand_mw: number }) => entry.demand_mw > 0);
	const state = await callTool(page, 'inspect_case', {});
	if (!state.ok) throw new Error(state.error.message);
	await grantCaseAccess(page, 'Modify');
	const changed = await confirmTool(page, 'update_case', {
		case_id: 'case200',
		expected_revision: state.data.revision,
		mode: 'increment',
		demand: [{ bus_id: String(bus.id), delta_mw: 1 }]
	});
	expect(changed.ok, JSON.stringify(changed)).toBe(true);
	await grantCaseAccess(page);
	const original = await callTool(page, 'inspect_case', {});
	if (!original.ok) throw new Error(original.error.message);
	const ops = await workerOps(page);
	await page.locator('input[type="file"][accept*=".m,"]').setInputFiles({
		name: 'selected-case-position.csv',
		mimeType: 'text/csv',
		buffer: Buffer.from(`bus_i,lat,lon\n${bus.id},${bus.lat + 0.01},${bus.lon + 0.01}\n`)
	});
	await expect(page.locator('.case-chip.local.active')).toHaveCount(1);
	await grantCaseAccess(page, 'Modify');
	const listed = await callTool(page, 'list_cases', {});
	if (!listed.ok) throw new Error(listed.error.message);
	expect(listed.data.cases).not.toContainEqual(expect.objectContaining({ case_id: 'case200' }));
	const copy = await callTool(page, 'inspect_case', {});
	expect(copy.ok, JSON.stringify(copy)).toBe(true);
	if (!copy.ok) throw new Error(copy.error.message);
	expect(copy.data.case_id).not.toBe('case200');
	expect(copy.data.solution).toEqual(original.data.solution);
	expect(copy.data.edits).toEqual(original.data.edits);
	expect((await workerOps(page)).slice(ops.length)).not.toContain('study_new');
	const created = await confirmTool(page, 'create_study', {
		case_id: copy.data.case_id,
		expected_case_revision: copy.data.revision,
		study: { title: 'Attached coordinates', formulation: 'dcopf' }
	});
	expect(created.ok, JSON.stringify(created)).toBe(true);
	if (!created.ok) throw new Error(created.error.message);
	const saved = await storedSummary(page, String(created.data.id), String(bus.id));
	expect(saved.sample).toEqual([bus.lon + 0.01, bus.lat + 0.01]);
	expect(saved.solve_count).toBe(0);
	expect(saved.has_solution).toBe(true);
	const menu = await openCaseMenu(page);
	await menu
		.locator('.case-chip:not(.local) .case-activate')
		.filter({ has: page.locator('.edited') })
		.click();
	await grantCaseAccess(page);
	const restored = await callTool(page, 'inspect_case', {});
	expect(restored).toMatchObject({
		ok: true,
		data: { case_id: 'case200', solution: original.data.solution, edits: original.data.edits }
	});
});

test('CATS links the routed transfer and binding limit lists to the equipment inspector', async ({
	page,
	request
}) => {
	test.setTimeout(180_000);
	const [networkResponse, solutionResponse] = await Promise.all([
		request.get('/api/cases/cats/network'),
		request.get('/api/cases/cats/solution')
	]);
	expect(networkResponse.ok()).toBe(true);
	expect(solutionResponse.ok()).toBe(true);
	const network: Network = await networkResponse.json();
	const solution: Solution = await solutionResponse.json();
	const branches = new Map(network.branches.map((branch) => [branch.id, branch]));
	const top = solution.flows
		.filter(
			(flow) => branches.get(flow.branch)?.status && Number.isFinite(flow.mw) && flow.mw !== 0
		)
		.sort((a, b) => Math.abs(b.mw) - Math.abs(a.mw) || a.branch - b.branch)
		.slice(0, 12);
	const routeSize = (branchId: number) => branches.get(branchId)?.path.length ?? 0;
	const routed = [...top].sort((a, b) => routeSize(b.branch) - routeSize(a.branch))[0];
	expect(routeSize(routed.branch)).toBeGreaterThan(2);
	const branch = branches.get(routed.branch)!;
	const source = routed.mw > 0 ? branch.from : branch.to;
	const sink = routed.mw > 0 ? branch.to : branch.from;

	await openDemos(page);
	expect(await callTool(page, 'select_case', { case_id: 'cats' })).toMatchObject({ ok: true });
	await page.getByRole('button', { name: 'Show diagram', exact: true }).click();
	await page.getByRole('button', { name: 'Close network panel', exact: true }).click();
	const diagram = page.getByRole('application', { name: 'Single-line diagram', exact: true });
	await expect(diagram).toBeVisible();
	await expect(page.locator('.tx-stage .status')).toHaveCount(0);
	const toolbar = page.getByRole('toolbar', { name: 'Single-line diagram', exact: true });
	await toolbar.getByLabel('Basemap').uncheck();
	const view = (value: string) => toolbar.getByRole('radio', { name: value, exact: true });
	await view('Flows').press('Enter');
	const transfers = page.getByRole('region', { name: 'Flows', exact: true });
	await transfers.getByText('Largest flows', { exact: true }).press('Enter');
	const row = transfers.getByRole('button', { name: new RegExp(`^Line ${branch.id} `) });
	await row.press('Enter');
	const inspector = page.getByRole('region', { name: 'Selected equipment', exact: true });
	await expect(
		inspector.getByRole('heading', { name: `Line ${branch.id}`, exact: true })
	).toBeFocused();
	await expect(inspector).toContainText(`from bus ${source} to bus ${sink}`);
	const readEndpoint = async (end: string) => {
		// Values are rounded for reading; the exact value stays on the element.
		const value = inspector
			.getByRole('row', { name: new RegExp(`^${end} bus `) })
			.getByRole('cell')
			.locator('[data-exact]');
		return Number((await value.getAttribute('data-exact'))!.replace(' MW', ''));
	};
	// Changing the display must leave both terminals of the same selected line intact.
	for (const display of ['Flows', 'Limits', 'Prices']) {
		if (display !== 'Flows') await view(display).press('Enter');
		await expect(
			inspector.getByRole('columnheader', { name: 'Reactive', exact: true })
		).toHaveCount(0);
		expect(await readEndpoint('From')).toBeCloseTo(routed.mw, 5);
		expect(await readEndpoint('To')).toBeCloseTo(routed.pt ?? -routed.mw, 5);
	}
	const economics = page.getByRole('region', { name: 'Prices', exact: true });
	const binding = solution.branch_constraints
		?.filter((entry) => entry.enforced && entry.binding)
		.sort((a, b) => (b.relief_per_mw ?? 0) - (a.relief_per_mw ?? 0) || a.branch - b.branch);
	if (binding) {
		expect(binding.length).toBeGreaterThan(0);
		await economics.getByText(`Lines at limit (${binding.length})`, { exact: true }).press('Enter');
		await economics
			.getByRole('button', { name: new RegExp(`^Line ${binding[0].branch} `) })
			.press('Enter');
		await expect(
			inspector.getByRole('heading', { name: `Line ${binding[0].branch}`, exact: true })
		).toBeVisible();
		const rating = binding[0].relief_per_mw;
		expect(rating).toBeGreaterThan(0);
		await expect(
			economics.locator('.pick div').filter({ hasText: `Line ${binding[0].branch}` })
		).toContainText('At limit');
		await expect(
			economics.locator('.pick div').filter({ hasText: 'Value of rating' })
		).toContainText(
			`${rating!.toLocaleString('en-US', { maximumFractionDigits: 2 })} $/MWh per MW`
		);
	} else {
		await expect(economics.getByText(/^Lines at limit \(/)).toHaveCount(0);
	}
});
