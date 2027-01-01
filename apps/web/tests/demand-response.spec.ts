import { openMenu } from './fixtures/chrome.js';
import { readFileSync } from 'node:fs';
import type { Page } from '@playwright/test';
import { callTool, grantCaseAccess, installWebMcpHarness } from './fixtures/planning-case.js';
import { expect, test } from './fixtures/page-errors.js';
import { triangleDc, TRIANGLE_COORDS } from './fixtures/triangle-case.js';

const smooth = triangleDc(200)
	.replace('1 0   0 100', '1 60 0 100')
	.replace('2 100 0 100', '2 40 0 100')
	.replaceAll('200 140 180', '200 200 200');
const linear = smooth
	.replaceAll('300 0;', '100 0;')
	.replace('0.02 10', '0 10')
	.replace('0.04 12', '0 12');
const tied = linear
	.replace('0 12 0;', '0 10 0;')
	.replace('2 40 0 100 -100 1 100 1 100', '2 40 0 100 -100 1 100 1 80');
const piecewise = linear
	.replace('3 1 100', '3 1 50')
	.replace('2 0 0 3 0 10 0;', '1 0 0 3 0 0 50 500 100 1200;');

async function open(page: Page, text: string) {
	await page.context().route(/^https?:\/\/(?!127\.0\.0\.1:)/, (r) => r.abort());
	await page.route('**/api/compute', (r) => r.fulfill({ json: { enabled: false } }));
	await page.route('**/api/cases', (r) => r.fulfill({ json: [] }));
	await page.goto('/');
	await expect(page.getByRole('button', { name: 'Choose files' })).toBeEnabled();
	const source = (name: string, value: string) => ({
		name,
		mimeType: 'text/plain',
		buffer: Buffer.from(value)
	});
	await page
		.locator('header input[type=file]')
		.setInputFiles([source('case.csv', TRIANGLE_COORDS), source('case.m', text)]);
	await expect(page.locator('.solvecard')).toHaveAttribute('data-calculation', 'dcopf', {
		timeout: 60000
	});
	const lookup = page.locator('#bus-lookup-input');
	await lookup.fill('3');
	await lookup.press('Enter');
	await expect(page.getByTestId('sensitivity-title')).toHaveText('Bus 3');
}

const save = (page: Page) => page.getByRole('menuitem', { name: 'Save solution', exact: true });
async function solution(page: Page) {
	await openMenu(page, 'File');
	await expect(save(page)).toBeEnabled();
	const download = page.waitForEvent('download');
	await save(page).click();
	const path = await (await download).path();
	return readFileSync(path, 'utf8');
}
const dispatch = (data: string): number[] => JSON.parse(data).value.data.generator_active_power;

async function change(page: Page, step: number) {
	await page.getByRole('spinbutton', { name: 'Exact change (MW)' }).fill(String(step));
	await page.getByRole('button', { name: 'Set demand', exact: true }).click();
	await expect(page.getByRole('button', { name: 'Reset demand', exact: true })).toBeVisible();
}
async function preview(page: Page, step: number) {
	await page.getByLabel('Demand delta at selected bus').evaluate((el, step) => {
		(el as HTMLInputElement).value = String(step);
		el.dispatchEvent(new Event('input', { bubbles: true }));
	}, step);
}

test('the two generation changes match a fresh solve and a preview leaves the exported solution intact', async ({
	page
}) => {
	await open(page, smooth);
	const trace = page.getByTestId('response-trace');
	await expect(trace).toBeVisible();
	await expect(trace.getByRole('row', { name: /Bus 1/ })).toContainText('+0.67 MW');
	await expect(trace.getByRole('row', { name: /Bus 2/ })).toContainText('+0.33 MW');
	const before = await solution(page);
	await preview(page, 1);
	await expect(trace.getByRole('heading')).toHaveText('+1 MW here');
	expect(await solution(page)).toBe(before);
	await change(page, 1);
	await expect(trace).toBeVisible();
	const after = dispatch(await solution(page));
	expect(after[0] - dispatch(before)[0]).toBeCloseTo(2 / 3, 4);
	expect(after[1] - dispatch(before)[1]).toBeCloseTo(1 / 3, 4);
});

// The angle bound and unequal reactances make generator 1 supply
// 1.8 − 0.04 ΔD MW. At +44 MW it still has 0.04 MW to dispatch.
const steep = smooth
	.replace('1 2 0 0.1', '1 2 0 0.02')
	.replace(
		'1 3 0 0.1 0 200 200 200 0 0 1 -360 360',
		'1 3 0 0.06 0 200 200 200 0 0 1 -360 0.049353790273645136'
	)
	.replace('2 3 0 0.1', '2 3 0 0.0008')
	.replace('0.02 10', '5 10')
	.replace('0.04 12', '10 10');

test('a saved study keeps its accuracy warning even beside a live case', async ({ page }) => {
	await open(page, steep);
	await change(page, 44);
	const reduced = (await solution(page)).includes('PARTNER.TELLEGEN.REDUCED_ACCURACY');
	const button = (name: string) => page.getByRole('button', { name, exact: true });
	await button('Saved studies').click();
	await button('Save study').click();
	const facts = page.locator('.case-state');
	await expect(facts).toContainText(reduced ? 'Reduced accuracy' : 'Optimal');
	await button('Live case').click();
	await expect(facts).toContainText(reduced ? 'Reduced accuracy' : 'Optimal');
	await button('Show on map').click();
	await expect(facts).toContainText(reduced ? 'Reduced accuracy' : 'Optimal');
});

test('a solve at reduced accuracy warns on screen and in the saved solution', async ({ page }) => {
	await open(page, steep);
	const verdict = page.locator('.solvecard .verdict');
	const trace = page.getByTestId('response-trace');
	await expect(trace).toBeVisible();
	await change(page, 44);
	const saved = await solution(page);
	// The solver may reach full precision in another build. A result
	// outside tolerance must never pass as an unqualified optimum.
	if (saved.includes('PARTNER.TELLEGEN.REDUCED_ACCURACY')) {
		await expect(verdict).toHaveText('Reduced accuracy');
		await expect(trace).toHaveCount(0);
		await expect(page.getByText('No linear estimate. Set demand to solve.')).toBeVisible();
	} else {
		expect(dispatch(saved)[0]).toBeCloseTo(0.04, 3);
		expect(dispatch(saved)[1]).toBeCloseTo(143.96, 3);
	}
	await page.getByRole('button', { name: 'Reset demand', exact: true }).click();
	await expect(trace).toBeVisible();
	await expect(verdict).toHaveCount(0);
	expect(await solution(page)).not.toContain('REDUCED_ACCURACY');
});

for (const [name, source] of [
	['generator limit', linear],
	['piecewise cost', piecewise],
	['tied costs', tied]
] as const) {
	test('the exact calculation remains available at ' + name, async ({ page }) => {
		await open(page, source);
		await expect(page.getByText('No linear estimate. Set demand to solve.')).toBeVisible();
		await preview(page, 1);
		await expect(page.getByTestId('response-trace')).toHaveCount(0);
		await expect(page.getByTestId('uniform-shift')).toHaveCount(0);
		await expect(page.getByText(/^Predicted/)).toHaveCount(0);
		const before = dispatch(await solution(page));
		await change(page, 1);
		const after = dispatch(await solution(page));
		expect(after[0] + after[1] - before[0] - before[1]).toBeCloseTo(1, 4);
		if (source !== tied) expect(after[1] - before[1]).toBeCloseTo(1, 3);
	});
}

test('an infeasible increase retires the old estimate and solution until the case solves again', async ({
	page
}) => {
	await open(page, smooth);
	const trace = page.getByTestId('response-trace');
	await expect(trace).toBeVisible();
	await change(page, 550);
	await expect(
		page.getByText('No solution for this change. Adjust or reset demand.')
	).toBeVisible();
	await expect(trace).toHaveCount(0);
	await expect(page.getByTestId('uniform-shift')).toHaveCount(0);
	await openMenu(page, 'File');
	await expect(save(page)).toBeDisabled();
	await page.keyboard.press('Escape');
	await page.getByRole('button', { name: 'Reset demand', exact: true }).click();
	await expect(trace).toBeVisible();
	const after = dispatch(await solution(page));
	expect(after[0] + after[1]).toBeCloseTo(100, 4);
});

for (const [name, source, slope] of [
	['smooth costs', smooth, 0.08 / 3],
	['generator at its limit', linear, null],
	['piecewise-linear cost breakpoint', piecewise, null],
	['tied costs with a unique price', tied, 0]
] as const) {
	test(
		'price sensitivity at ' + name + ' leaves the committed solution intact',
		async ({ page }) => {
			await installWebMcpHarness(page);
			await open(page, source);
			await grantCaseAccess(page);
			const original = await callTool(page, 'inspect_case', {});
			if (!original.ok) throw new Error('Missing case');
			const result = await callTool(page, 'analyze_sensitivity', {
				case_id: original.data.case_id,
				target: { kind: 'bus', element_id: '3' },
				limit: 3
			});
			if (slope === null) {
				expect(result).toMatchObject({ ok: false, error: { code: 'SENSITIVITY_UNAVAILABLE' } });
			} else {
				if (!result.ok) throw new Error(result.error.message);
				const responses = result.data.responses as { value: number }[];
				expect(responses).toHaveLength(3);
				for (const price of responses) expect(price.value).toBeCloseTo(slope, 5);
			}
			expect(await callTool(page, 'inspect_case', {})).toMatchObject({
				ok: true,
				data: { revision: original.data.revision, edits: { demand_count: 0 } }
			});
		}
	);
}

test('agent previews reject an ambiguous point and keep the current solution', async ({ page }) => {
	await installWebMcpHarness(page);
	await open(page, linear);
	await grantCaseAccess(page, 'Modify');
	const inspected = await callTool(page, 'inspect_case', {});
	if (!inspected.ok) throw new Error('Missing case');
	const preview = await callTool(page, 'preview_case_update', {
		case_id: inspected.data.case_id,
		expected_revision: inspected.data.revision,
		mode: 'increment',
		demand: [{ bus_id: '3', delta_mw: 1 }]
	});
	expect(preview).toMatchObject({ ok: false, error: { code: 'PREVIEW_UNAVAILABLE' } });
	expect(await callTool(page, 'inspect_case', {})).toMatchObject({
		ok: true,
		data: { revision: inspected.data.revision, edits: { demand_count: 0 } }
	});
});

test('a drag leaves the thumb at the same height and a new selection clears the previous cost comparison', async ({
	page
}) => {
	await page.setViewportSize({ width: 1440, height: 900 });
	await open(page, smooth);
	const trace = page.getByTestId('response-trace');
	await expect(trace).toBeVisible();
	const range = page.getByLabel('Demand delta at selected bus');
	const top = async () => (await range.boundingBox())!.y;
	const before = await top();
	await preview(page, -2.173491);
	await expect(page.getByRole('spinbutton', { name: 'Exact change (MW)' })).toHaveValue('-2.2');
	await expect(page.locator('.slider-head .val')).toHaveText('−2.2 MW');
	await expect(page.getByText('Estimate', { exact: true })).toBeVisible();
	expect(Math.abs((await top()) - before)).toBeLessThan(2);
	const color = async (selector: string) =>
		page.locator(selector).evaluate((el) => getComputedStyle(el).backgroundColor);
	const onMap = await color('.map-key .single i');
	const inPanel = await color('[data-testid=uniform-shift] .swatch');
	const rgb = (s: string) => s.match(/\d+/g)!.slice(0, 3).map(Number);
	expect(rgb(onMap)).toEqual(rgb(inPanel));
	expect(rgb(onMap)[1]).toBeGreaterThan(rgb(onMap)[0]);
	await range.dispatchEvent('change');
	await expect(page.locator('.demand-feedback .score')).toContainText('Solved');
	await expect(page.getByRole('spinbutton', { name: 'Exact change (MW)' })).toHaveValue('-2.2');
	const lookup = page.locator('#bus-lookup-input');
	await lookup.fill('2');
	await lookup.press('Enter');
	await expect(page.getByTestId('sensitivity-title')).toHaveText('Bus 2');
	await expect(page.locator('.demand-feedback .score')).toHaveCount(0);
});

test('the last of quick edits made during a slow solve shows its solved change', async ({
	page
}) => {
	await open(page, smooth);
	await expect(page.getByTestId('response-trace')).toBeVisible();
	// Hold each edit at the worker boundary, as on a large case, so later edits arrive while
	// the first one solves.
	await page.evaluate(() => {
		const post = Worker.prototype.postMessage;
		Worker.prototype.postMessage = function (message: { op?: string }) {
			if (message.op === 'study_replace_edits') setTimeout(() => post.call(this, message), 2000);
			else post.call(this, message);
		};
	});
	const score = page.locator('.demand-feedback .score');
	const slider = page.getByLabel('Demand delta at selected bus');
	await slider.focus();
	for (let i = 0; i < 3; i += 1) await slider.press('ArrowRight');
	// Only the first edit had a prediction.
	await expect(score).toHaveText(/Solved [+−][\d.,]+ \$\/h$/);
	await expect(score).not.toContainText('Predicted');
	// A typed value set while the slider's edit solves.
	await slider.press('ArrowRight');
	await page.getByRole('spinbutton', { name: 'Exact change (MW)' }).fill('1');
	await page.getByRole('button', { name: 'Set demand', exact: true }).click();
	await expect(page.locator('.slider-head .val')).toHaveText('+1 MW');
	await expect(score).toHaveText(/Solved [+−][\d.,]+ \$\/h$/);
	await expect(score).not.toContainText('Predicted');
});

test('the exact entry and change readout preserve small edits', async ({ page }) => {
	await open(page, smooth);
	await change(page, 0.04);
	const field = page.getByRole('spinbutton', { name: 'Exact change (MW)' });
	const slider = page.getByLabel('Demand delta at selected bus');
	const selection = page.getByLabel('Selection values');
	await expect(page.locator('.slider-head .val')).toHaveText('+0.04 MW');
	await expect(selection).toContainText('100.04 MW');
	await slider.press('ArrowRight');
	await expect(field).toHaveValue('0.54');
	await expect(selection).toContainText('100.54 MW');
	await expect(slider).toBeEnabled();
	await slider.press('ArrowLeft');
	await expect(field).toHaveValue('0.04');
	await expect(selection).toContainText('100.04 MW');
	const solved = dispatch(await solution(page));
	expect(solved.reduce((sum, value) => sum + value, 0)).toBeCloseTo(100.04, 5);
});
