import { readFile } from 'node:fs/promises';
import type { Page } from '@playwright/test';
import { expect, test } from './fixtures/page-errors.js';
import {
	CASE3_COORDS,
	CASE3_PLANNING,
	callTool,
	confirmTool,
	grantCaseAccess,
	installWebMcpHarness
} from './fixtures/planning-case.js';
import { calculationControl } from './fixtures/calculation.js';

function source(name: string, text: string) {
	return { name, mimeType: 'text/plain', buffer: Buffer.from(text) };
}
function panel(page: Page) {
	return page.getByRole('region', { name: 'Contingency analysis', exact: true });
}
async function show(page: Page) {
	const body = panel(page);
	// A case edit replaces the form while the panel can stay open.
	const toggle = page.getByRole('button', { name: /^(N−1|Contingency) analysis$/ });
	if ((await toggle.getAttribute('aria-pressed')) === 'false') await toggle.click();
	await expect(body).toBeVisible();
	return body;
}

async function download(page: Page, button: string) {
	const pending = page.waitForEvent('download');
	await panel(page).getByRole('button', { name: button }).click();
	const item = await pending;
	const json = await readFile(await item.path(), 'utf8');
	return JSON.parse(json);
}

test.beforeEach(async ({ page }) => {
	await page.context().route(/^https?:\/\/(?!127\.0\.0\.1:)/, (r) => r.abort());

	await installWebMcpHarness(page);
	await page.route('**/api/compute', (r) => r.fulfill({ json: { enabled: false } }));
	await page.route('**/api/cases', (r) => r.fulfill({ json: [] }));
	await page.goto('/?debug');
	await expect(page.locator('html')).toHaveAttribute('data-webmcp', 'ready');
	await expect(page.getByRole('button', { name: 'Choose files' })).toBeEnabled();
	await page
		.locator('header input[type=file]')
		.setInputFiles([source('triangle.csv', CASE3_COORDS), source('triangle.m', CASE3_PLANNING)]);
	await expect(page.locator('.solvecard')).toHaveAttribute('data-calculation', 'dcopf', {
		timeout: 60000
	});
	await calculationControl(page).idle();
});

test('ranked DC contingencies, branch readings and a fresh solve agree with granted tools', async ({
	page
}) => {
	const ui = await show(page);
	await ui.getByRole('button', { name: 'Run DC screen' }).click();
	await expect(ui.getByText('All contingencies were solved.')).toBeVisible();
	await expect(ui.locator('button.event')).toHaveCount(3);
	await ui.getByRole('combobox', { name: 'Show', exact: true }).selectOption('violations');
	await expect(ui.locator('button.event')).toHaveCount(1);
	await ui.locator('button.event').first().click();
	await expect(ui.getByText(/Base case → post-contingency/)).toBeVisible();
	await ui.getByRole('button', { name: 'Verify contingency' }).click();
	await expect(ui.getByText('Largest absolute differences')).toBeVisible();
	const report = await download(page, 'Export JSON');
	expect(report.coverage).toMatchObject({ solved: 3, incomplete: 0, complete: true });
	expect(report.comparison.max_delta_mw).toBeLessThan(1e-7);
	expect(report.detail.flows).toEqual(
		expect.arrayContaining([expect.objectContaining({ branch: 3 })])
	);
	const calls = await download(page, 'Save tool calls');
	expect(calls.map((c: { name: string }) => c.name)).toEqual([
		'screen_contingencies',
		'inspect_contingency'
	]);
	expect(await callTool(page, calls[0].name, calls[0].arguments)).toMatchObject({
		ok: false,
		error: { code: 'APPROVAL_REQUIRED' }
	});
	await grantCaseAccess(page);
	const response = await callTool(page, calls[0].name, calls[0].arguments);
	expect(response).toMatchObject({ ok: true, data: { coverage: report.coverage } });
	expect(await callTool(page, calls[1].name, calls[1].arguments)).toMatchObject({ ok: true });
	await show(page);
	await ui
		.getByRole('button', { name: /^Branch 3/ })
		.first()
		.click();
	await expect(page.getByTestId('sensitivity-title')).toHaveText('Line 3 (2–3)');
});

test('AC detail exposes reactive and voltage comparisons and the prefilter keeps a range incomplete', async ({
	page
}) => {
	const ui = await show(page);
	await expect(ui.getByLabel('Initial voltages')).toHaveCount(0);
	await ui.getByLabel('Method').selectOption('ac');
	await expect(ui.getByLabel('Initial voltages')).toHaveValue('auto');
	await ui.getByLabel('Initial voltages').selectOption('solved');
	await ui.getByRole('button', { name: 'Run AC screen' }).click();
	await expect(ui.locator('button.event')).toHaveCount(3);
	await ui.locator('button.event').first().click();
	await ui.getByRole('button', { name: 'Verify contingency' }).click();
	await expect(ui.getByText('Largest absolute differences')).toBeVisible();
	const report = await download(page, 'Export JSON');
	expect(report.comparison.max_delta_pu).toBeLessThan(1e-7);
	expect(report.comparison.max_delta_mvar).toBeLessThan(1e-5);
	await ui.getByRole('combobox', { name: 'Readings', exact: true }).selectOption('voltages');
	await expect(ui.getByRole('button', { name: 'Bus 1' })).toBeVisible();
	const [screen, check] = await download(page, 'Save tool calls');
	expect(screen.arguments.base_start).toBe('solved');
	expect(check.arguments).toMatchObject({
		section: 'voltages',
		verify: true,
		base_start: 'solved'
	});
	await grantCaseAccess(page);
	expect(await callTool(page, check.name, check.arguments)).toMatchObject({
		ok: true,
		data: { section: 'voltages', verification: { compared: true } }
	});
	await show(page);
	await ui.getByRole('button', { name: 'Change settings' }).click();
	await ui.getByLabel('DC prefilter').fill('2000');
	await ui.getByText('Outages, monitors and range').click();
	await ui.getByLabel('Contingency count').fill('1');
	await ui.getByRole('button', { name: 'Run AC screen' }).click();
	await expect(ui.getByText(/^Incomplete contingencies .*outside this range/)).toBeVisible();
	await expect(ui.getByText('Contingencies 1–1 of 3')).toBeVisible();
	await ui.getByRole('button', { name: 'Next range' }).click();
	await expect(ui.getByText('Contingencies 2–2 of 3')).toBeVisible();
	await expect(ui.locator('button.event')).not.toContainText('controls unsettled');
	expect((await download(page, 'Export JSON')).coverage).toMatchObject({
		start: 1,
		skipped: 1,
		attempted: 0,
		solved: 0,
		incomplete: 3,
		complete: false
	});
});

const deck = [
	"CONTINGENCY 'feeder one'",
	'OPEN BRANCH FROM BUS 1 TO BUS 2',
	'END',
	"CONTINGENCY 'absent'",
	'OPEN BRANCH FROM BUS 1 TO BUS 99',
	'END',
	"CONTINGENCY 'feeder three'",
	'OPEN BRANCH FROM BUS 2 TO BUS 3',
	'END',
	'END',
	''
].join('\n');

test('attaching files keeps electrical choices and resets positions for a new list', async ({
	page
}) => {
	const ui = await show(page);
	await ui.getByLabel('Method').selectOption('ac');
	await ui.getByLabel('Rating').selectOption('c');
	await ui.getByLabel('Reporting threshold').fill('83');
	const range = ui.getByText('Outages, monitors and range');
	await range.click();
	const outages = ui.getByRole('group', { name: 'Outage branches' });
	const monitors = ui.getByRole('group', { name: 'Monitored branches' });
	await outages.getByLabel('Max kV').fill('250');
	await monitors.getByLabel('Min kV').fill('200');
	await ui.getByLabel('First contingency').fill('2');
	await ui.getByLabel('Contingency count').fill('1');
	await ui.getByText('Study files (optional)').click();
	await ui.getByLabel('File format').selectOption('tara');
	await ui.getByLabel('Main files').setInputFiles(source('events.con', deck));
	await ui.getByRole('button', { name: 'Attach study files' }).click();
	await expect(ui.getByText('Named contingencies, TARA files')).toBeVisible();
	await expect(ui.getByLabel('Method')).toHaveValue('ac');
	await expect(ui.getByLabel('Rating')).toHaveValue('c');
	await expect(ui.getByLabel('Reporting threshold')).toHaveValue('83');
	await expect(ui.getByLabel('File format')).toHaveValue('tara');
	await range.click();
	await expect(monitors.getByLabel('Min kV')).toHaveValue('200');
	await expect(ui.getByLabel('First contingency')).toHaveValue('1');
	await expect(ui.getByLabel('Contingency count')).toHaveValue('');
	await ui.getByRole('button', { name: 'Remove files' }).click();
	await expect(page.getByRole('button', { name: 'N−1 analysis', exact: true })).toHaveAttribute(
		'aria-pressed',
		'true'
	);
	await expect(ui.getByText('Single branch outages')).toBeVisible();
	await range.click();
	await expect(outages.getByLabel('Max kV')).toHaveValue('');
	await expect(monitors.getByLabel('Min kV')).toHaveValue('200');

	await page
		.locator('header input[type=file]')
		.setInputFiles([
			source('next.csv', CASE3_COORDS),
			source('next.m', CASE3_PLANNING.replace('case3test', 'next'))
		]);
	await expect(page.locator('.case-chip.local')).toHaveCount(2);
	await show(page);
	await expect(ui.getByLabel('Method')).toHaveValue('dc');
	await expect(ui.getByLabel('Rating')).toHaveValue('');
	await expect(ui.getByLabel('Reporting threshold')).toHaveValue('100');
});

test('file replacement and removal revoke agent access and unresolved cases retain absolute positions', async ({
	page
}) => {
	await grantCaseAccess(page);
	const ui = await show(page);
	const control = async () => callTool(page, 'inspect_case', {});
	await ui.getByText('Study files (optional)').click();
	await ui.getByLabel('Main files').setInputFiles(source('events.con', deck));
	await ui.getByRole('button', { name: 'Attach study files' }).click();
	await expect(
		page.getByRole('button', { name: 'Contingency analysis', exact: true })
	).toHaveAttribute('aria-pressed', 'true');
	await expect(ui.getByText(/Named contingencies/)).toBeVisible();
	expect(await control()).toMatchObject({ ok: false });
	await ui.getByRole('button', { name: 'Run DC screen' }).click();
	await expect(ui.getByText(/^Incomplete contingencies /)).toBeVisible();
	await ui.getByRole('combobox', { name: 'Show', exact: true }).selectOption('incomplete');
	await expect(ui.locator('button.event')).toHaveCount(1);
	await expect(ui.locator('button.event')).toBeDisabled();
	await ui.getByRole('combobox', { name: 'Show', exact: true }).selectOption('all');
	await ui.getByLabel('Find a contingency').fill('three');
	await ui.locator('button.event').click();
	await expect(ui.getByText(/Base case → post-contingency/)).toBeVisible();
	const calls = await download(page, 'Save tool calls');
	expect(calls[1].arguments.case).toBe(2);
	expect(JSON.stringify(calls)).not.toContain('feeder three');
	await grantCaseAccess(page);
	expect(await callTool(page, calls[1].name, calls[1].arguments)).toMatchObject({ ok: true });
	await show(page);
	await ui.getByRole('button', { name: 'Change settings' }).click();
	await ui.getByLabel('Main files').setInputFiles(source('events.con', deck));
	await ui.getByRole('button', { name: 'Replace study files' }).click();
	await expect(ui.getByLabel('Main files')).toHaveValue('');
	expect(await control()).toMatchObject({ ok: false });
	await grantCaseAccess(page);
	expect(await callTool(page, calls[1].name, calls[1].arguments)).toMatchObject({
		ok: false,
		error: { code: 'STALE_REVISION' }
	});
	await show(page);
	await ui.getByRole('button', { name: 'Remove files' }).click();
	await expect(page.getByRole('button', { name: 'N−1 analysis', exact: true })).toHaveAttribute(
		'aria-pressed',
		'true'
	);
	await expect(ui.getByText('Single branch outages')).toBeVisible();
	expect(await control()).toMatchObject({ ok: false });
});

test('stopping an opening worker keeps the case usable and retry starts a new worker', async ({
	page
}) => {
	const ui = await show(page);
	let release!: () => void;
	const wait = new Promise<void>((resolve) => {
		release = resolve;
	});
	let hits = 0;
	await page.route('**/contingency-worker-*.js', async (route) => {
		if (++hits === 1) await wait;
		await route.continue().catch(() => {});
	});
	try {
		await ui.getByRole('button', { name: 'Run DC screen' }).click();
		await expect.poll(() => hits).toBe(1);
		await ui.getByRole('button', { name: 'Stop', exact: true }).click();
		await expect(ui.getByText('Stopped', { exact: true })).toBeVisible();
		await expect(ui.locator('button.event')).toHaveCount(0);
	} finally {
		release();
	}
	await ui.getByRole('button', { name: 'Retry', exact: true }).click();
	await expect(ui.getByText('All contingencies were solved.')).toBeVisible();
	expect(hits).toBe(2);
	await expect(ui.locator('button.event')).toHaveCount(3);
});

test('selected TARA includes stay local and an invalid replacement keeps the prior files', async ({
	page
}) => {
	const ui = await show(page);
	await ui.getByText('Study files (optional)').click();
	await ui.getByRole('combobox', { name: 'File format' }).selectOption('tara');
	await ui
		.getByLabel('Main files')
		.setInputFiles([
			source('area.mon', 'MONITOR BRANCH FROM BUS 1 TO BUS 2\nEND\n'),
			source('area.exc', '%include local.exc')
		]);
	await ui
		.getByLabel('Exclusion includes')
		.setInputFiles(source('local.exc', "EXCLUDE BUS 3 COMMENT 'other area'"));
	await ui.getByRole('button', { name: 'Attach study files' }).click();
	await expect(ui.getByText('Single branch outages, TARA files')).toBeVisible();
	await ui
		.getByLabel('Main files')
		.setInputFiles([source('events.con', deck), source('copy.con', deck)]);
	await ui.getByRole('button', { name: 'Replace study files' }).click();
	await expect(ui.getByRole('alert')).toContainText('one main file');
	await expect(ui.getByRole('button', { name: 'Run DC screen' })).toBeDisabled();
	await ui.getByLabel('Main files').setInputFiles([]);
	await ui.getByRole('button', { name: 'Run DC screen' }).click();
	await expect(ui.locator('button.event')).toHaveCount(3);
	const report = await download(page, 'Export JSON');
	expect(report.report.lines).toHaveLength(1);
	expect(report.coverage.thermal_limits).toBe(1);
	expect(JSON.stringify(await download(page, 'Save tool calls'))).not.toMatch(
		/other area|local\.exc|MONITOR BRANCH/
	);
});

test('outage filters validate before solving and mobile results fit the panel', async ({
	page
}) => {
	await page.setViewportSize({ width: 390, height: 844 });
	const ui = await show(page);
	await ui.getByText('Outages, monitors and range').click();
	const group = ui.getByRole('group', { name: 'Outage branches' });
	await group.getByLabel('Min kV').fill('500');
	await group.getByLabel('Max kV').fill('230');
	await ui.getByRole('button', { name: 'Run DC screen' }).click();
	await expect(ui.getByRole('alert')).toContainText('increasing kV');
	await group.getByLabel('Max kV').fill('600');
	await ui.getByRole('button', { name: 'Run DC screen' }).click();
	await expect(ui.getByRole('alert')).toContainText('No contingencies');
	await group.getByLabel('Min kV').fill('200');
	await ui.getByRole('button', { name: 'Run DC screen' }).click();
	await expect(ui.locator('button.event')).toHaveCount(3);
	await ui.locator('button.event').first().click();
	await expect(ui.getByText(/Base case → post-contingency/)).toBeVisible();
	expect(await ui.evaluate((e) => e.scrollWidth - e.clientWidth)).toBeLessThanOrEqual(1);
});

test('the diagram follows an inspected branch and a committed edit retires the result', async ({
	page
}) => {
	await page.getByRole('button', { name: 'Show diagram', exact: true }).click();
	await expect(page.locator('.tx-stage')).toBeVisible();
	const ui = await show(page);
	await ui.getByRole('button', { name: 'Run DC screen' }).click();
	await ui.locator('button.event').first().click();
	await ui
		.getByRole('button', { name: /^Branch 3/ })
		.first()
		.click();
	const region = page.locator('.tx-stage').getByRole('region', { name: 'Selected equipment' });
	await expect(region).toBeVisible();
	await expect(region).toContainText('Line 3');
	await show(page);
	const { input } = await download(page, 'Export JSON');
	await grantCaseAccess(page, 'Modify');
	const changed = await confirmTool(page, 'update_case', {
		case_id: input.case_id,
		expected_revision: input.expected_revision,
		mode: 'increment',
		demand: [{ bus_id: '2', delta_mw: 5 }]
	});
	expect(changed.ok).toBe(true);
	await show(page);
	await expect(ui.getByRole('button', { name: 'Export JSON' })).toHaveCount(0);
	await ui.getByRole('button', { name: 'Run DC screen' }).click();
	await ui.locator('button.event').first().click();
	await expect(ui.getByText(/Base case → post-contingency/)).toBeVisible();
	const revised = await download(page, 'Export JSON');
	expect(revised.input.expected_revision).not.toBe(input.expected_revision);
	expect(
		revised.detail.flows.find((row: { branch: number }) => row.branch === 3).post_mw
	).toBeCloseTo(-95, 5);
});
