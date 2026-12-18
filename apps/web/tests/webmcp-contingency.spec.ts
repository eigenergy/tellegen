import type { Page } from '@playwright/test';
import { expect, test } from './fixtures/page-errors.js';
import {
	CASE3_COORDS,
	CASE3_PLANNING,
	callTool,
	confirmTool,
	grantCaseAccess,
	installWebMcpHarness,
	describeTool
} from './fixtures/planning-case.js';
import { calculationControl } from './fixtures/calculation.js';

const denied = {
	ok: false,
	error: { code: 'APPROVAL_REQUIRED', message: 'Host approval is required for this call.' }
};

async function open(page: Page, name: string, count: number, text = CASE3_PLANNING) {
	await page.locator('header input[type=file]').setInputFiles([
		{ name: name + '.csv', mimeType: 'text/csv', buffer: Buffer.from(CASE3_COORDS) },
		{
			name: name + '.m',
			mimeType: 'text/plain',
			buffer: Buffer.from(text.replace('case3test', name))
		}
	]);
	await expect(page.locator('.case-chip.local')).toHaveCount(count);
	await expect(page.locator('.solvecard')).toHaveAttribute('data-calculation', 'dcopf');
	await calculationControl(page).idle();
}

async function read(page: Page) {
	await grantCaseAccess(page);
	const result = await callTool(page, 'inspect_case', {});
	if (!result.ok) throw Error(result.error.message);
	return { case_id: result.data.case_id, expected_revision: result.data.revision };
}

async function invoke(page: Page, name: string, input: Record<string, unknown>) {
	const result = await callTool(page, name, input);
	if (!result.ok) throw Error(result.error.message);
	expect(JSON.stringify(result).length).toBeLessThanOrEqual(1450);
	expect(JSON.stringify(result)).not.toContain('private_grid');
	return result.data;
}

test.beforeEach(async ({ page }) => {
	await page.context().route(/^https?:\/\/(?!127\.0\.0\.1:)/, (route) => route.abort());
	await installWebMcpHarness(page);
	await page.route('**/api/compute', (route) => route.fulfill({ json: { enabled: false } }));
	await page.route('**/api/cases', (route) => route.fulfill({ json: [] }));
	await page.goto('/?debug');
	await expect(page.locator('html')).toHaveAttribute('data-webmcp', 'ready');
	await expect(page.getByRole('button', { name: 'Choose files' })).toBeEnabled();
	await open(page, 'private_grid', 1);
});

test('reads require a current grant and never follow a different case', async ({ page }) => {
	const guessed = { case_id: 'local-1', expected_revision: 'guess', mode: 'dc' };
	for (const tool of ['screen_contingencies', 'inspect_contingency']) {
		expect((await describeTool(page, tool)).annotations).toMatchObject({
			readOnlyHint: true,
			untrustedContentHint: true
		});
		const input = tool === 'screen_contingencies' ? guessed : { ...guessed, branch: 1 };
		expect(await callTool(page, tool, input)).toEqual(denied);
	}
	const first = await read(page);
	const request = { ...first, mode: 'dc' };
	await invoke(page, 'screen_contingencies', request);
	expect(
		await callTool(page, 'screen_contingencies', { ...request, expected_revision: 'stale' })
	).toMatchObject({ ok: false, error: { code: 'STALE_REVISION' } });
	expect(
		await callTool(page, 'screen_contingencies', { ...request, deck_revision: 'stale' })
	).toMatchObject({ ok: false, error: { code: 'STALE_REVISION' } });
	expect(
		await callTool(page, 'screen_contingencies', { ...request, deck: { con: 'private' } })
	).toMatchObject({ ok: false, error: { code: 'INVALID_INPUT' } });
	await open(page, 'replacement', 2);
	expect(await callTool(page, 'screen_contingencies', request)).toEqual(denied);
	const second = await read(page);
	expect(second.case_id).not.toBe(first.case_id);
	expect(await callTool(page, 'inspect_contingency', { ...request, branch: 1 })).toEqual(denied);
});

test('detail respects the selected outage voltage range even for rebuilds', async ({ page }) => {
	const mixed = CASE3_PLANNING.replace('3 2 0  0  0 0 1 1 0 230', '3 2 0  0  0 0 1 1 0 138');
	await open(page, 'mixed', 2, mixed);
	const current = await read(page);
	for (const mode of ['dc', 'ac']) {
		const args = { ...current, mode, outage_kv: { low: 210, high: 250 } };
		const result = await invoke(page, 'screen_contingencies', args);
		expect(result.coverage).toMatchObject({ total: 1, excluded: 2, complete: false });
		expect(
			await callTool(page, 'inspect_contingency', { ...args, branch: 2, verify: true })
		).toMatchObject({ ok: false, error: { code: 'INVALID_INPUT' } });
		const detail = await invoke(page, 'inspect_contingency', { ...args, branch: 1 });
		expect(detail.status).toBe('screened');
	}
});

test('screens are reproducible and partial AC checks remain explicit', async ({ page }) => {
	const request = { ...(await read(page)), mode: 'dc', rating: 'a', rank_by: 'loading', limit: 1 };
	const first = await invoke(page, 'screen_contingencies', request);
	expect(first.coverage).toMatchObject({ solved: 3, total: 3, complete: true });
	expect(first.rows).toMatchObject([
		{ branch: 1, position: 0, status: 'screened', violations: 1, worst_line: 3 }
	]);
	expect(first.next_offset).toBe(1);
	expect(await invoke(page, 'screen_contingencies', request)).toEqual(first);
	const next = await invoke(page, 'screen_contingencies', {
		...request,
		offset: first.next_offset
	});
	expect(next.rows).not.toEqual(first.rows);
	const partial = await invoke(page, 'screen_contingencies', { ...request, start: 1, length: 1 });
	expect(partial.coverage).toMatchObject({
		start: 1,
		total: 3,
		length: 1,
		incomplete: 2,
		complete: false
	});
	expect(partial.next_start).toBe(2);
	const ac = await invoke(page, 'screen_contingencies', {
		...request,
		mode: 'ac',
		prefilter: 20,
		rank_by: 'position',
		filter: 'incomplete'
	});
	expect(ac.coverage).toMatchObject({ solved: 0, skipped: 3, complete: false });
	const inspected = await invoke(page, 'inspect_contingency', {
		...(await read(page)),
		mode: 'ac',
		branch: 1,
		verify: true,
		section: 'voltages'
	});
	expect(inspected).toMatchObject({
		status: 'screened',
		controls_settled: true,
		method: 'rebuild',
		matched: 3,
		verification: { compared: true }
	});
});

test('the study uses committed demand edits after a fresh grant', async ({ page }) => {
	const initial = await read(page);
	const detail = async (context: typeof initial) => {
		const result = await invoke(page, 'inspect_contingency', {
			...context,
			mode: 'dc',
			branch: 1,
			verify: true
		});
		expect(result.verification).toMatchObject({ compared: true });
		const rows = result.rows as { branch: number; post_mw: number }[];
		return rows.find((row) => row.branch === 3)!.post_mw;
	};
	expect(await detail(initial)).toBeCloseTo(-90, 5);
	await grantCaseAccess(page, 'Modify');
	const changed = await confirmTool(page, 'update_case', {
		...initial,
		mode: 'increment',
		demand: [{ bus_id: '2', delta_mw: 5 }]
	});
	expect(changed.ok).toBe(true);
	expect(await callTool(page, 'screen_contingencies', { ...initial, mode: 'dc' })).toEqual(denied);
	const current = await read(page);
	expect(current.expected_revision).not.toBe(initial.expected_revision);
	expect(await detail(current)).toBeCloseTo(-95, 5);
});

test('a cancelled call can retry and revocation interrupts a pending read', async ({ page }) => {
	const request = { ...(await read(page)), mode: 'ac' };
	const cancel = await page.evaluate((input) => {
		const host = (
			window as unknown as {
				__tellegenWebMcpTest: {
					executeAborted(name: string, args: object, delay: number): Promise<unknown>;
				};
			}
		).__tellegenWebMcpTest;
		return host.executeAborted('screen_contingencies', input, 0);
	}, request);
	expect(cancel).toMatchObject({ ok: false, error: { code: 'CANCELLED' } });
	await expect
		.poll(async () => (await callTool(page, 'screen_contingencies', request)).ok)
		.toBe(true);
	const interrupted = await page.evaluate((input) => {
		const host = (
			window as unknown as {
				__tellegenWebMcpTest: { execute(name: string, args: object): Promise<unknown> };
			}
		).__tellegenWebMcpTest;
		const pending = host.execute('screen_contingencies', input);
		window.dispatchEvent(new PageTransitionEvent('pagehide', { persisted: true }));
		window.dispatchEvent(new PageTransitionEvent('pageshow', { persisted: true }));
		return pending;
	}, request);
	expect(interrupted).toEqual(denied);
	expect(await callTool(page, 'screen_contingencies', request)).toEqual(denied);
});
