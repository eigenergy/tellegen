import { readFile, mkdtemp, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import type { Page } from '@playwright/test';
import type { StudyBundle } from '@tellegen/engine';
import { expect, test } from './fixtures/page-errors.js';
import { noticeDetails } from './fixtures/notices.js';
import { mockDataRoutes } from './fixtures/backend-case.js';
import {
	installWebMcpHarness,
	congestCase,
	callTool,
	confirmTool,
	grantCaseAccess
} from './fixtures/planning-case.js';

async function bundle(page: Page): Promise<StudyBundle> {
	const download = page.waitForEvent('download');
	await page.getByRole('button', { name: 'Export', exact: true }).click();
	const file = await download;
	return JSON.parse(await readFile((await file.path())!, 'utf8'));
}

test('saving stops if the original hosted input could not load', async ({ page }) => {
	await mockDataRoutes(page);
	let requests = 0;
	page.on('request', (request) => {
		if (new URL(request.url()).pathname === '/api/cases/case1/case') requests++;
	});
	await page.goto('/?case=case1');
	await expect(page.getByRole('heading', { name: /Case One/i })).toBeVisible();
	await page.getByRole('button', { name: 'Saved analyses', exact: true }).click();
	await page.getByRole('button', { name: 'Save analysis', exact: true }).click();
	await expect(
		page.getByRole('region', { name: 'Saved analysis workspace' }).getByRole('alert')
	).toContainText('case input is unavailable');
	expect(requests).toBe(1);
});

async function create(page: Page) {
	await installWebMcpHarness(page);
	await congestCase(page);
	await page.getByRole('button', { name: 'Saved analyses', exact: true }).click();
	await page.getByRole('button', { name: 'Save analysis', exact: true }).click();
	await expect(page.getByText('1 saved state', { exact: true })).toBeVisible({ timeout: 60_000 });
	const saved = await bundle(page);
	expect(saved.document.revision).toBe(0);
	expect(saved.document.active_goal ?? null).toBeNull();
	await page.getByRole('button', { name: 'Plan', exact: true }).click();
	await page.getByRole('button', { name: 'Set a goal', exact: true }).click();
	await page.getByRole('button', { name: 'Save goal', exact: true }).click();
	await expect(page.getByLabel('Maximum solver runs', { exact: true })).toBeVisible();
	return bundle(page);
}

test('Study proposal, branching, durable reload and explicit application', async ({
	page
}, testInfo) => {
	test.setTimeout(180_000);
	const initial = await create(page);
	const d = initial.document;
	const request = {
		study_id: d.id,
		expected_revision: d.revision,
		operation: {
			kind: 'propose',
			state: d.inspected_state,
			goal: d.active_goal,
			options: { max_solves: 8, max_iterations: 3, beam_width: 2, min_improvement: 1e-7 },
			rationale: 'Relieve the constrained corridor and compare prices across the network'
		}
	};
	await grantCaseAccess(page, 'Modify');
	const result = await confirmTool(page, 'propose_study', request);
	expect(result).toMatchObject({
		ok: true,
		data: { revision: d.revision + 1, applied_state: d.applied_state }
	});
	if (!result.ok) throw new Error(result.error.message);
	const proposed = await bundle(page);
	expect(proposed.document.recommended_state).toBeTruthy();
	expect(proposed.document.recommended_state).not.toBe(d.applied_state);
	const experiment = proposed.document.experiments[String(result.data.experiment)];
	expect(experiment.solve_count).toBeLessThanOrEqual(8);
	expect(experiment.trials.length).toBeGreaterThan(0);
	expect(proposed.document.applied_state).toBe(d.applied_state);

	const stale = await callTool(page, 'propose_study', request);
	expect(stale.ok).toBe(false);
	await grantCaseAccess(page, 'Modify');
	const branch = await confirmTool(page, 'branch_study', {
		study_id: d.id,
		expected_revision: proposed.document.revision,
		operation: {
			kind: 'branch',
			state: proposed.document.recommended_state,
			rationale: 'Inspect the exact candidate before applying it'
		}
	});
	expect(branch).toMatchObject({
		ok: true,
		data: { revision: proposed.document.revision + 1, applied_state: d.applied_state }
	});
	await page.getByRole('button', { name: 'History', exact: true }).click();
	await page.getByRole('button', { name: 'Compare with starting point' }).click();
	await expect(page.getByRole('heading', { name: 'Goal progress' })).toBeVisible();
	await testInfo.attach('Study comparison, desktop', {
		body: await page.screenshot(),
		contentType: 'image/png'
	});
	const viewed = await bundle(page);
	expect(viewed.document.inspected_state).toBe(proposed.document.recommended_state);
	expect(viewed.document.applied_state).toBe(d.applied_state);
	await page.reload();
	await page.getByRole('button', { name: 'Saved analyses', exact: true }).click();
	await page
		.getByRole('combobox', { name: 'Saved analysis', exact: true })
		.selectOption(`study:${d.id}`);
	await expect(page.getByRole('button', { name: 'Show on map' })).toBeVisible();
	const restored = await bundle(page);
	expect(restored).toEqual(viewed);
	await page.getByRole('button', { name: 'Apply recommendation' }).click();
	await expect(page.getByRole('button', { name: 'Apply recommendation' })).toHaveCount(0);
	const applied = await bundle(page);
	expect(applied.document.applied_state).toBe(proposed.document.recommended_state);
	await page.setViewportSize({ width: 390, height: 844 });
	await expect(page.locator('.study-workspace')).toBeVisible();
	await page.locator('.study-workspace section').evaluate((el) => (el.scrollTop = 0));
	await testInfo.attach('Applied Study, mobile', {
		body: await page.screenshot(),
		contentType: 'image/png'
	});

	if (process.env.TELLEGEN_STUDY_CLI) {
		const dir = await mkdtemp(join(tmpdir(), 'tellegen-study-parity-'));
		const path = join(dir, 'study.json');
		await writeFile(path, JSON.stringify(initial));
		const output = execFileSync(process.env.TELLEGEN_STUDY_CLI, ['study', 'run', path], {
			input: JSON.stringify({ expected_revision: d.revision, operation: request.operation }),
			maxBuffer: 16 * 1024 * 1024,
			encoding: 'utf8'
		});
		const native = JSON.parse(await readFile(path, 'utf8')) as StudyBundle;
		const nativeExperiment = native.document.experiments[JSON.parse(output).experiment];
		expect(nativeExperiment.solve_count).toBe(experiment.solve_count);
		expect(nativeExperiment.trials.length).toBe(experiment.trials.length);
		for (let i = 0; i < experiment.trials.length; i++) {
			expect(nativeExperiment.trials[i].accepted).toBe(experiment.trials[i].accepted);
			if (experiment.trials[i].exact_value != null)
				expect(nativeExperiment.trials[i].exact_value).toBeCloseTo(
					experiment.trials[i].exact_value!,
					5
				);
		}
	}
});

test('Study import rejects tampered artifacts and goal revisions invalidate recommendations', async ({
	page
}) => {
	test.setTimeout(120_000);
	const initial = await create(page),
		d = initial.document;
	const [goalId, goal] = Object.entries(d.goals)[0];
	await grantCaseAccess(page, 'Modify');
	const revised = await confirmTool(page, 'revise_study_goal', {
		study_id: d.id,
		expected_revision: d.revision,
		operation: {
			kind: 'revise_goal',
			goal: { ...goal, parent: goalId, request: 'Try a different price target' }
		}
	});
	expect(revised).toMatchObject({
		ok: true,
		data: { revision: d.revision + 1, recommended_state: null }
	});
	const saved = await bundle(page);
	expect(Object.keys(saved.document.goals)).toHaveLength(2);
	expect(saved.document.goals[goalId]).toEqual(goal);
	const corrupt = structuredClone(saved);
	corrupt.document.id = crypto.randomUUID();
	corrupt.artifacts[Object.keys(corrupt.artifacts)[0]].text += 'tampered';
	await page.locator('.study-workspace input[type="file"]').setInputFiles({
		name: 'tampered.json',
		mimeType: 'application/json',
		buffer: Buffer.from(JSON.stringify(corrupt))
	});
	await expect(await noticeDetails(page)).toContainText(/hash|artifact|JSON|invalid/i);
	expect(await bundle(page)).toEqual(saved);
});

test('cancelled Study proposal saves its completed planning record', async ({ page }) => {
	test.setTimeout(120_000);
	const initial = await create(page);
	// Hold this very small proposal at the worker boundary until the real Cancel
	// control sends its cooperative stop. Its solve can finish within one frame.
	await page.evaluate(() => {
		const post = Worker.prototype.postMessage;
		let resume: (() => void) | undefined;
		Worker.prototype.postMessage = function (message: { op?: string }) {
			if (message.op === 'saved_document_run') {
				resume = () => post.call(this, message);
				return;
			}
			post.call(this, message);
			if (message.op === 'cancel_study_operation' && resume) {
				Worker.prototype.postMessage = post;
				resume();
			}
		};
	});
	await page.getByRole('button', { name: 'Find a proposal' }).click();
	await page.getByRole('button', { name: 'Cancel', exact: true }).click();
	await expect(page.getByRole('button', { name: 'Find a proposal' })).toBeEnabled({
		timeout: 60_000
	});
	const saved = await bundle(page);
	expect(saved.document.revision).toBe(initial.document.revision + 1);
	expect(saved.document.applied_state).toBe(initial.document.applied_state);
	const record = saved.document.experiments[saved.document.experiment_order.at(-1)!];
	expect(record.kind).toBe('planning');
	expect(record.termination).toBe('cancelled');
	await page.reload();
	await page.getByRole('button', { name: 'Saved analyses', exact: true }).click();
	await page
		.getByRole('combobox', { name: 'Saved analysis', exact: true })
		.selectOption(`study:${saved.document.id}`);
	expect(await bundle(page)).toEqual(saved);
});

test('a saved comparison keeps its ranking and an imported Study can use its prefixed ID', async ({
	page
}) => {
	await installWebMcpHarness(page);
	const { caseId, revision } = await congestCase(page);
	const invoke = async (name: string, args: Record<string, unknown>) => {
		const result = await callTool(page, name, args);
		if (!result.ok) throw new Error(result.error.message);
		return result.data;
	};
	const { job_id } = await invoke('compare_scenarios', {
		case_id: caseId,
		expected_revision: revision,
		spec: {
			scenarios: [
				{ id: 'missing', demand: [{ bus_id: 'missing', delta_mw: 1 }] },
				{ id: 'qualified', demand: [{ bus_id: '2', delta_mw: 1 }] }
			]
		}
	});
	await expect
		.poll(async () => (await invoke('scenario_results', { job_id })).status)
		.toBe('complete');
	// The unrelated distribution list can fail after the comparison transaction commits.
	await page.evaluate(() => {
		const original = IDBObjectStore.prototype.getAll;
		IDBObjectStore.prototype.getAll = function (...args: Parameters<IDBObjectStore['getAll']>) {
			if (this.name === 'distribution') {
				IDBObjectStore.prototype.getAll = original;
				throw new DOMException('Distribution list unavailable', 'UnknownError');
			}
			return original.apply(this, args);
		};
	});
	await grantCaseAccess(page, 'Modify');
	const committed = await confirmTool(page, 'save_analysis', {
		job_id,
		scenario_ids: ['missing', 'qualified'],
		title: 'Ranked sites'
	});
	if (!committed.ok) throw new Error(committed.error.message);
	const comparisonId = `cmp:${committed.data.analysis_id}`;
	await page.getByRole('button', { name: 'Saved analyses', exact: true }).click();
	const panel = page.locator('[data-panel=studies]');
	const picker = panel.getByRole('combobox', { name: 'Saved analysis', exact: true });
	await picker.selectOption(comparisonId);
	await expect(panel.locator('article h4')).toHaveText(['qualified', 'missing']);

	await picker.selectOption('example:four-wire');
	await expect(panel.getByRole('button', { name: 'Run power flow' })).toBeEnabled();
	await picker.selectOption(comparisonId);
	await expect(panel.getByRole('heading', { name: 'Ranked sites' })).toBeVisible();

	// Feeder navigation supersedes a comparison, including a same-case selection and View results.
	const feederControls = panel.getByRole('button', { name: 'Run power flow', exact: true });
	await page
		.locator('header input[type=file][accept*=".dss"]')
		.setInputFiles(
			fileURLToPath(new URL('../static/examples/four-wire.bmopf.json', import.meta.url))
		);
	await expect(page.getByTestId('distribution-case-chip')).toHaveCount(2);
	await expect(feederControls).toBeEnabled();
	await picker.selectOption(comparisonId);
	await expect(panel.getByRole('heading', { name: 'Ranked sites' })).toBeVisible();
	await page.getByTitle('Choose or open a case').click();
	await page
		.getByTestId('distribution-case-chip')
		.last()
		.locator('button[aria-current=true]')
		.click();
	await expect(feederControls).toBeEnabled();
	await feederControls.click();
	await expect(panel.getByText('Converged', { exact: true })).toBeVisible();
	await picker.selectOption(comparisonId);
	await expect(panel.getByRole('heading', { name: 'Ranked sites' })).toBeVisible();
	await page.getByRole('button', { name: 'Network', exact: true }).click();
	await page.getByRole('button', { name: 'View results', exact: true }).click();
	await expect(panel.getByText('Converged', { exact: true })).toBeVisible();
	await expect(panel.getByRole('heading', { name: 'Ranked sites' })).toHaveCount(0);

	const imported: StudyBundle = {
		document: {
			id: comparisonId,
			title: 'Imported study',
			revision: 0,
			schema: 'tellegen-study',
			version: 2,
			states: {},
			goals: {},
			decisions: {},
			experiments: {},
			experiment_order: []
		},
		artifacts: {}
	};
	await panel.locator('input[type=file]').setInputFiles({
		name: 'portable-study.json',
		mimeType: 'application/json',
		buffer: Buffer.from(JSON.stringify(imported))
	});
	await expect(panel.getByRole('heading', { name: 'Imported study' })).toBeVisible();
	await picker.selectOption(comparisonId);
	await expect(panel.getByRole('heading', { name: 'Ranked sites' })).toBeVisible();
	await picker.selectOption({ label: 'Imported study' });
	await expect(panel.getByRole('heading', { name: 'Imported study' })).toBeVisible();
});

test('a saved transmission study yields to feeder navigation and preserves the feeder on display failure', async ({
	page
}) => {
	const saved = await create(page);
	const panel = page.locator('[data-panel=studies]');
	const picker = panel.getByRole('combobox', { name: 'Saved analysis', exact: true });
	await picker.selectOption('example:four-wire');
	const runFeeder = panel.getByRole('button', { name: 'Run power flow', exact: true });
	await expect(runFeeder).toBeEnabled();
	await grantCaseAccess(page);
	const feeder = await callTool(page, 'inspect_case', {});
	if (!feeder.ok) throw new Error(feeder.error.message);
	const feederView = {
		ok: true,
		data: { case_id: feeder.data.case_id, calculation: 'multiconductor_ac_pf', view: 'live_case' }
	};

	// Hold a real projection until the user has selected the feeder again.
	await page.evaluate(() => {
		const post = Worker.prototype.postMessage;
		Worker.prototype.postMessage = function (message: { op?: string }) {
			if (message.op !== 'apply_geo') return post.call(this, message);
			Worker.prototype.postMessage = post;
			document.addEventListener('resume-study-projection', () => post.call(this, message), {
				once: true
			});
			document.documentElement.dataset.studyProjection = 'waiting';
		};
	});
	await picker.selectOption(`study:${saved.document.id}`);
	await expect(page.locator('html')).toHaveAttribute('data-study-projection', 'waiting');
	await page.getByTitle('Choose or open a case').click();
	await page.getByTestId('distribution-case-chip').last().getByRole('button').first().click();
	await page.evaluate(() => document.dispatchEvent(new Event('resume-study-projection')));
	await expect(picker).toBeEnabled();
	await expect(runFeeder).toBeEnabled();
	await grantCaseAccess(page);
	expect(await callTool(page, 'inspect_case', {})).toMatchObject(feederView);

	await importUnsupportedStudy(page);
	await expect(picker.locator('option[value="study:unsupported-display"]')).toBeAttached();
	await expect(panel.getByRole('alert')).toContainText('Unsupported calculation');
	await expect(runFeeder).toBeEnabled();
	await grantCaseAccess(page);
	expect(await callTool(page, 'inspect_case', {})).toMatchObject(feederView);
});

async function importUnsupportedStudy(page: Page) {
	// A portable unsolved DC power-flow state is valid, although the browser cannot display it.
	const artifact = {
		kind: 'powerio_ir' as const,
		text: await readFile(
			new URL('../../../crates/tellegen/tests/data/transmission-mtdc.pio.json', import.meta.url),
			'utf8'
		)
	};
	const input = 'sha256:' + createHash('sha256').update(JSON.stringify(artifact)).digest('hex');
	const state = {
		formulation: 'dcpf' as const,
		input,
		label: 'Unsolved DC power flow',
		parent: null,
		solution: null,
		view: null
	};
	// Study record IDs hash JSON with lexically ordered object keys.
	const stateId = 'sha256:' + createHash('sha256').update(JSON.stringify(state)).digest('hex');
	const unsupported: StudyBundle = {
		document: {
			schema: 'tellegen-study',
			version: 2,
			id: 'unsupported-display',
			title: 'Unsolved DC power flow',
			revision: 0,
			inspected_state: stateId,
			applied_state: stateId,
			base_input: input,
			states: { [stateId]: state },
			goals: {},
			decisions: {},
			experiments: {},
			experiment_order: []
		},
		artifacts: { [input]: artifact }
	};
	await page.locator('[data-panel=studies] input[type=file]').setInputFiles({
		name: 'unsolved-dcpf.json',
		mimeType: 'application/json',
		buffer: Buffer.from(JSON.stringify(unsupported))
	});
}

test('a failed Study projection clears the previous document’s bus demands', async ({ page }) => {
	const saved = await create(page);
	const panel = page.locator('[data-panel=studies]');
	await panel.getByRole('button', { name: 'Case', exact: true }).click();
	await panel.locator('.demand-editor summary').click();
	const rows = panel.locator('.demand-editor tbody tr');
	await expect(rows).toHaveCount(3);

	await importUnsupportedStudy(page);
	await expect(panel.getByRole('heading', { name: 'Unsolved DC power flow' })).toBeVisible();
	await expect(panel.getByRole('alert')).toContainText('Unsupported calculation');
	await expect(rows).toHaveCount(0);
	await expect(panel.locator('#study-bus-ids option')).toHaveCount(0);

	await panel
		.getByRole('combobox', { name: 'Saved analysis', exact: true })
		.selectOption(`study:${saved.document.id}`);
	await expect(rows).toHaveCount(3);
});

test('storage exhaustion leaves the saved Study intact and permits recovery', async ({ page }) => {
	test.setTimeout(120_000);
	await page.addInitScript(() => {
		const put = IDBObjectStore.prototype.put;
		IDBObjectStore.prototype.put = function (...args: Parameters<IDBObjectStore['put']>) {
			if (sessionStorage.getItem('simulate-study-quota') === 'yes')
				throw new DOMException('Synthetic quota exhaustion', 'QuotaExceededError');
			return put.apply(this, args);
		};
	});
	const initial = await create(page);
	await page.evaluate(() => sessionStorage.setItem('simulate-study-quota', 'yes'));
	await page.getByRole('button', { name: 'Find a proposal' }).click();
	await expect(await noticeDetails(page)).toContainText('Free browser storage', {
		timeout: 60_000
	});
	expect(await bundle(page)).toEqual(initial);
	await page.evaluate(() => sessionStorage.removeItem('simulate-study-quota'));
	await page.getByRole('button', { name: 'Find a proposal' }).click();
	await expect(page.getByRole('button', { name: 'Find a proposal' })).toBeEnabled({
		timeout: 60_000
	});
	expect((await bundle(page)).document.revision).toBe(initial.document.revision + 1);
});

test('WebMCP demand edits accumulate and a base reset preserves history until explicit apply', async ({
	page
}) => {
	test.setTimeout(180_000);
	const initial = await create(page);
	const d = initial.document;
	expect(d.base_input).toBeTruthy();
	await grantCaseAccess(page, 'Modify');
	const revised = await confirmTool(page, 'revise_study_goal', {
		study_id: d.id,
		expected_revision: d.revision,
		operation: {
			kind: 'revise_goal',
			goal: {
				...d.goals[d.active_goal!],
				parent: d.active_goal,
				decisions: {
					variables: [2, 3].map((bus) => ({
						id: `demand:${bus}`,
						element: bus,
						intervention: 'active_demand',
						lower: bus === 2 ? -10 : 0,
						upper: 10,
						increment: 1,
						budget_weight: 1
					})),
					total_budget: 20,
					max_changed_elements: 2,
					demand: { kind: 'redistribution' }
				}
			}
		}
	});
	expect(revised.ok).toBe(true);
	let saved = await bundle(page);
	for (const [bus, delta_mw] of [
		[3, 2],
		[2, -2],
		[3, 1],
		[2, -1]
	]) {
		const document = saved.document;
		await grantCaseAccess(page, 'Modify');
		const edited = await confirmTool(page, 'edit_demand', {
			study_id: d.id,
			expected_revision: document.revision,
			operation: {
				kind: 'edit_demand',
				state: document.inspected_state,
				goal: document.active_goal,
				changes: [{ bus, delta_mw }],
				rationale: `Adjust bus ${bus} by ${delta_mw} MW`
			}
		});
		expect(edited.ok).toBe(true);
		saved = await bundle(page);
		const record = saved.document.experiments[String(edited.ok && edited.data.experiment)];
		expect(record.result_states).toHaveLength(1);
		expect(saved.document.applied_state).toBe(d.applied_state);
	}
	const count = Object.keys(saved.document.states).length;
	await grantCaseAccess(page, 'Modify');
	const reset = await confirmTool(page, 'restore_base_case', {
		study_id: d.id,
		expected_revision: saved.document.revision,
		operation: {
			kind: 'restore_base',
			state: saved.document.inspected_state,
			goal: saved.document.active_goal,
			rationale: 'Restore the original network data'
		}
	});
	expect(reset.ok).toBe(true);
	const resetBundle = await bundle(page);
	const record = resetBundle.document.experiments[String(reset.ok && reset.data.experiment)];
	expect(record).toMatchObject({
		kind: 'counterfactual',
		termination: 'completed',
		solve_count: 1
	});
	expect(JSON.parse(resetBundle.artifacts[record.evidence[0]].text)).toMatchObject({
		operation: 'restore_base',
		cumulative_demand_changes: [],
		solve_error: null
	});
	expect(resetBundle.document.states[record.result_states[0]]).toMatchObject({
		label: 'Base case'
	});
	expect(resetBundle.document.states[record.result_states[0]].solution).toBeTruthy();
	expect(Object.keys(resetBundle.document.states)).toHaveLength(count + 1);
	expect(resetBundle.document.applied_state).toBe(d.applied_state);
	await page.getByRole('button', { name: 'Case', exact: true }).click();
	await page.getByRole('button', { name: 'Apply recommendation' }).click();
	await expect(page.getByRole('button', { name: 'Apply recommendation' })).toHaveCount(0);
	expect((await bundle(page)).document.applied_state).toBe(resetBundle.document.recommended_state);
});

test('a saved transmission view and its management controls survive a library read failure', async ({
	page
}) => {
	test.setTimeout(120_000);
	await installWebMcpHarness(page);
	await congestCase(page);
	await page.getByRole('button', { name: 'Saved analyses', exact: true }).click();
	await page.evaluate(() => {
		const open = IDBIndex.prototype.openKeyCursor;
		IDBIndex.prototype.openKeyCursor = function (...args) {
			if (this.objectStore.name === 'headers' && this.name === 'summary')
				throw new DOMException('Saved analysis list unavailable', 'UnknownError');
			return open.apply(this, args);
		};
	});
	await page.getByRole('button', { name: 'Save analysis', exact: true }).click();
	const panel = page.locator('[data-panel=studies]');
	await expect(panel.getByRole('status')).toContainText('Saved analysis list unavailable');
	await expect(panel.getByRole('alert')).toHaveCount(0);
	const initial = await bundle(page);
	await grantCaseAccess(page);
	expect(await callTool(page, 'inspect_case', {})).toMatchObject({
		ok: true,
		data: { study_id: initial.document.id, editable: false }
	});
	const url = page.url();
	page.once('dialog', (dialog) => dialog.accept('Renamed transmission'));
	await page.getByRole('button', { name: 'Rename', exact: true }).click();
	await expect(
		page.getByRole('combobox', { name: 'Saved analysis', exact: true }).locator('option:checked')
	).toHaveText('Renamed transmission');
	const renamed = await bundle(page);
	expect(renamed.document.title).toBe('Renamed transmission');
	expect(renamed.document.revision).toBe(initial.document.revision + 1);
	expect(renamed.artifacts).toEqual(initial.artifacts);
	expect(page.url()).toBe(url);
	page.once('dialog', (dialog) => dialog.accept());
	await page.getByRole('button', { name: 'Delete', exact: true }).click();
	await expect(
		page
			.getByRole('combobox', { name: 'Saved analysis', exact: true })
			.locator(`option[value="study:${initial.document.id}"]`)
	).toHaveCount(0);
	await page.reload();
	await page.getByRole('button', { name: 'Saved analyses', exact: true }).click();
	await expect(
		page
			.getByRole('combobox', { name: 'Saved analysis', exact: true })
			.locator(`option[value="study:${initial.document.id}"]`)
	).toHaveCount(0);
});

test('unavailable storage is quiet at startup and reports the actual problem', async ({ page }) => {
	await page.addInitScript(() => {
		indexedDB.open = () => {
			throw new DOMException('Storage blocked by browser settings', 'SecurityError');
		};
	});
	await installWebMcpHarness(page);
	await congestCase(page);
	await page.getByRole('button', { name: 'Saved analyses', exact: true }).click();
	await expect(
		page.getByText('Storage blocked by browser settings', { exact: false })
	).toBeVisible();
	await expect(page.getByTestId('notification-toast')).toHaveCount(0);
});
