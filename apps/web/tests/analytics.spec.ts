import type { Page } from '@playwright/test';
import { expect, test } from './fixtures/page-errors.js';
import { CASE14 } from '../../../examples/browser-minimal/src/case14';
import { CASE14_COORDS } from './fixtures/local-case';
import {
	CASE3_COORDS,
	CASE3_PLANNING,
	callTool,
	grantCaseAccess,
	installWebMcpHarness
} from './fixtures/planning-case.js';

test.use({ serviceWorkers: 'block' });
const host = 'https://tellegen.dev';
const collector = 'https://gateway.umami.is/api/send';
const choice = (page: Page) =>
	page.getByRole('checkbox', { name: 'Share optional usage counts in this browser' });

// Serve the production build through the local preview only. Intercept all
// other requests, including map tiles and attempts to load vendor scripts.
async function fixture(page: Page, baseURL: string | undefined) {
	if (!baseURL || new URL(baseURL).hostname !== '127.0.0.1') throw Error('Local preview required');
	const calls: { headers: Record<string, string>; body: { payload: { name: string } } }[] = [];
	const unexpected: string[] = [];
	await page.context().route('**/*', async (route) => {
		const request = route.request();
		const url = new URL(request.url());
		if (url.origin === host) {
			if (url.pathname.startsWith('/api/')) return route.fulfill({ json: [] });
			const response = await route.fetch({
				url: baseURL + url.pathname + url.search,
				maxRedirects: 0
			});
			return route.fulfill({ response });
		}
		if (request.url() === collector && request.method() === 'POST') {
			calls.push({ headers: await request.allHeaders(), body: request.postDataJSON() });
			return route.fulfill({
				headers: { 'Access-Control-Allow-Origin': '*', 'Access-Control-Allow-Headers': '*' },
				json: { cache: 'PRIVATE_TOKEN', sessionId: 'PRIVATE_SESSION' }
			});
		}
		if (url.hostname.endsWith('.umami.is')) unexpected.push(request.url());
		return route.abort();
	});
	await page.addInitScript(() => localStorage.setItem('tellegen.tours', 'off'));
	return {
		names: () => calls.map(({ body }) => body.payload.name),
		verify() {
			expect(unexpected).toEqual([]);
			expect(JSON.stringify(calls)).not.toMatch(/PRIVATE_|inspect_case|case14|case3test/i);
			for (const { headers, body } of calls) {
				expect(headers.referer).toBeUndefined();
				expect(headers.cookie).toBeUndefined();
				expect(headers['x-umami-cache']).toBeUndefined();
				expect(body).toEqual({
					type: 'event',
					payload: { website: '41f22b57-b287-42b2-935c-037f82a80020', name: expect.any(String) }
				});
			}
		}
	};
}

test('opening a grid and using a tool without consent produces no requests or flags', async ({
	page,
	baseURL
}) => {
	const { names, verify } = await fixture(page, baseURL);
	await installWebMcpHarness(page);
	await page.goto(host);
	await expect(page.getByRole('button', { name: 'Choose files' })).toBeEnabled();
	await page.locator('header input[type=file]').setInputFiles({
		name: 'PRIVATE_FILE.m',
		mimeType: 'text/plain',
		buffer: Buffer.from(CASE3_PLANNING)
	});
	await expect(page.locator('.solvecard')).toHaveAttribute('data-calculation', 'dcopf');
	await expect(page.locator('#formulation-select')).toBeEnabled();
	await page.getByRole('button', { name: 'Agent', exact: true }).click();
	expect(await callTool(page, 'inspect_case', {})).toMatchObject({
		ok: false,
		error: { code: 'APPROVAL_REQUIRED' }
	});
	await grantCaseAccess(page);
	expect(await callTool(page, 'inspect_case', {})).toMatchObject({ ok: true });
	await page.goto(host + '/privacy/');
	await expect(choice(page)).toBeEnabled();
	expect(
		await page.evaluate(() =>
			[...Object.keys(localStorage), ...Object.keys(sessionStorage)].some((key) =>
				key.startsWith('tellegen.analytics.')
			)
		)
	).toBe(false);
	expect(names()).toEqual([]);
	verify();
});

test('distinct synthetic grids produce identical import steps and feature counts follow user actions', async ({
	page,
	baseURL
}) => {
	const { names, verify } = await fixture(page, baseURL);
	await installWebMcpHarness(page, null, { delay: true });
	await page.goto(host + '/privacy/?PRIVATE_PATH#PRIVATE_FRAGMENT');
	await expect(choice(page)).toBeEnabled();
	await expect(choice(page)).not.toBeChecked();
	expect(names()).toEqual([]);
	await choice(page).check();
	await expect.poll(names).toEqual(['visit.first']);
	await page.goto(host + '/?PRIVATE_PATH#PRIVATE_FRAGMENT');
	await expect(page.getByRole('button', { name: 'Choose files' })).toBeEnabled();
	expect(names()).toEqual(['visit.first']);
	const steps = ['import.start', 'import.open', 'import.result'];
	for (const [model, locations] of [
		[CASE14, CASE14_COORDS],
		[CASE3_PLANNING, CASE3_COORDS]
	]) {
		const start = names().length;
		await page.locator('header input[type=file]').setInputFiles([
			{
				name: 'PRIVATE_CASE.m',
				mimeType: 'text/plain',
				buffer: Buffer.from(model + '\n% PRIVATE_TEXT')
			},
			{ name: 'PRIVATE_COORDS.csv', mimeType: 'text/csv', buffer: Buffer.from(locations) }
		]);
		await expect
			.poll(() => names().slice(start).sort(), { timeout: 30_000 })
			.toEqual([...steps].sort());
	}
	for (const label of ['Save case', 'Save solution']) {
		const download = page.waitForEvent('download');
		await page.getByRole('button', { name: 'File', exact: true }).click();
		await page.getByRole('button', { name: label, exact: true }).click();
		await download;
	}
	await page.getByRole('button', { name: 'Agent', exact: true }).click();
	await expect(page.getByTestId('webmcp-status')).toContainText('Loading');
	await page.evaluate(() => dispatchEvent(new Event('allow-registration')));
	await expect(page.getByTestId('webmcp-status')).toContainText('Tools ready');
	await page.getByRole('button', { name: 'Connect', exact: true }).click();
	expect(await callTool(page, 'inspect_case', {})).toMatchObject({
		ok: false,
		error: { code: 'APPROVAL_REQUIRED' }
	});
	expect(names()).not.toContain('tools.first_use');
	await grantCaseAccess(page);
	expect(await callTool(page, 'inspect_case', {})).toMatchObject({ ok: true });
	await callTool(page, 'list_cases', {});
	await page.locator('header input[type=file]').setInputFiles({
		name: 'PRIVATE_BAD.m',
		mimeType: 'text/plain',
		buffer: Buffer.from('PRIVATE_FAILURE')
	});
	await expect
		.poll(() => names().sort())
		.toEqual(
			[
				'visit.first',
				...steps,
				...steps,
				'feature.export',
				'feature.tools',
				'tools.ready',
				'tools.first_use',
				'import.start',
				'import.error'
			].sort()
		);
	verify();
});

test('synthetic grids count explicit retries and water changes, never automatic calculations', async ({
	page,
	baseURL
}) => {
	const { names, verify } = await fixture(page, baseURL);
	await page.goto(host + '/privacy/');
	await choice(page).check();
	await expect.poll(names).toEqual(['visit.first']);
	await page.route(
		'**/api/cases',
		(route) => route.fulfill({ status: 502, body: 'PRIVATE_ERROR' }),
		{ times: 1 }
	);
	await page.goto(host + '/?case=default');
	await page.getByRole('button', { name: 'Retry', exact: true }).click();
	await expect.poll(names).toEqual(['visit.first', 'feature.retry']);
	await page.goto(host + '/water-visible/uae/');
	const water = page.getByRole('complementary', { name: 'Water', exact: true });
	const cooling = water.getByRole('radio', { name: /^Air cooled/ });
	// The UAE example prepares 24 hourly solves before enabling changes.
	await expect(water.locator('[data-tour="results"]')).toContainText(/\$[\d,]+/, {
		timeout: 60_000
	});
	await expect(cooling).toBeAttached();
	expect(names()).toEqual(['visit.first', 'feature.retry']);
	await cooling.check();
	await water.getByRole('button', { name: 'Reset', exact: true }).click();
	await expect.poll(names).toEqual(['visit.first', 'feature.retry', 'feature.water']);
	verify();
});

test('reload, a new tab and cross-tab withdrawal use only a local, expiring visit flag', async ({
	page,
	baseURL
}) => {
	const { names, verify } = await fixture(page, baseURL);
	await page.goto(host + '/privacy/');
	await choice(page).check();
	await expect.poll(names).toEqual(['visit.first']);
	await page.reload();
	await expect(choice(page)).toBeChecked();
	expect(names()).toEqual(['visit.first']);
	const other = await page.context().newPage();
	await other.goto(host + '/privacy/');
	await expect.poll(names).toEqual(['visit.first', 'visit.returning']);
	await choice(page).uncheck();
	await expect(choice(other)).not.toBeChecked();
	await other.reload();
	await expect(choice(other)).toBeEnabled();
	await expect(choice(other)).not.toBeChecked();
	for (const tab of [page, other]) {
		expect(
			await tab.evaluate(() =>
				[...Object.keys(localStorage), ...Object.keys(sessionStorage)].filter((key) =>
					key.startsWith('tellegen.analytics.')
				)
			)
		).toEqual([]);
	}
	expect(names()).toEqual(['visit.first', 'visit.returning']);
	verify();
});

test('stored consent cannot override browser privacy signals or denied storage', async ({
	page,
	baseURL
}) => {
	const { names, verify } = await fixture(page, baseURL);
	await page.addInitScript(() => {
		const site = '41f22b57-b287-42b2-935c-037f82a80020';
		localStorage.setItem(`tellegen.analytics.consent.v1.${site}`, 'yes');
		if (location.hash === '#gpc')
			Object.defineProperty(navigator, 'globalPrivacyControl', { value: true });
		if (location.hash === '#dnt') Object.defineProperty(navigator, 'doNotTrack', { value: '1' });
		if (location.hash === '#storage')
			Object.defineProperty(window, 'sessionStorage', {
				get() {
					throw Error('PRIVATE_DENIED');
				}
			});
	});
	for (const signal of ['gpc', 'dnt', 'storage']) {
		await page.goto(host + '/privacy/?fresh=' + signal + '#' + signal);
		await expect(page.getByRole('status')).toContainText(
			signal === 'storage' ? 'cannot save' : 'privacy setting'
		);
		await expect(choice(page)).toBeDisabled();
		await expect(choice(page)).not.toBeChecked();
	}
	expect(names()).toEqual([]);
	verify();
});

test('withdrawing with blocked writes warns here and stops counts in another tab', async ({
	page,
	baseURL
}) => {
	const { verify } = await fixture(page, baseURL);
	await page.goto(host + '/privacy/');
	await choice(page).check();
	const other = await page.context().newPage();
	try {
		await other.goto(host + '/privacy/');
		await expect(choice(other)).toBeChecked();
		await page.evaluate(() => {
			const set = Storage.prototype.setItem;
			const remove = Storage.prototype.removeItem;
			Storage.prototype.setItem = function (key, value) {
				if (this === localStorage) throw Error('blocked');
				return set.call(this, key, value);
			};
			Storage.prototype.removeItem = function (key) {
				if (this === localStorage) throw Error('blocked');
				return remove.call(this, key);
			};
		});
		await choice(page).uncheck();
		await expect(choice(other)).not.toBeChecked();
		await expect(choice(page)).not.toBeChecked();
		await expect
			.poll(() =>
				other.evaluate(() =>
					Object.keys(localStorage).some((k) => k.startsWith('tellegen.analytics.consent.'))
				)
			)
			.toBe(false);
		verify();
	} finally {
		await other.close();
	}
});
