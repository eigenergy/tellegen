import { expect, test } from './fixtures/page-errors.js';
import { CASE_SUMMARY } from './fixtures/backend-case.js';
import type { Page } from '@playwright/test';

async function browse(page: Page, experimental: boolean) {
	const requests: string[] = [];
	page.on('request', (request) => {
		const path = new URL(request.url()).pathname;
		if (/^\/(?:api\/cases|examples\/|experimental-)|\.wasm$|\/(?:rms|water)-worker-/.test(path))
			requests.push(path);
	});
	await page.route('**/api/cases', (r) => r.fulfill({ json: CASE_SUMMARY }));
	if (experimental)
		await page.addInitScript(() =>
			localStorage.setItem(
				'tellegen.preferences.v1',
				JSON.stringify({
					version: 1,
					values: { experimental: true }
				})
			)
		);
	await page.goto('/');
	const trigger = page.getByRole('button', { name: 'Examples', exact: true });
	await expect(trigger).toBeEnabled();
	expect(requests).toEqual([]);
	await trigger.click();
	const dialog = page.getByRole('dialog', { name: 'Examples' });
	await expect(dialog.getByRole('button', { name: /Case One/ })).toContainText('2 buses');
	// The production worker has its own offline installation test. Browsing
	// the catalog itself must not start a solver or request case files.
	expect(requests).toEqual(['/api/cases']);
	return { dialog, trigger, requests };
}

test('the example catalog keeps optional studies behind Experimental features', async ({
	page
}) => {
	const { dialog } = await browse(page, false);
	await expect(dialog.getByRole('heading', { name: 'Transmission' })).toBeVisible();
	await expect(dialog.getByText(/WECC 240|Townsville/)).toHaveCount(0);
	await expect(dialog.getByRole('link', { name: /Power and water examples/ })).toHaveAttribute(
		'href',
		'/water-visible/'
	);
});

test('a canceled water example cannot replace the next selection', async ({ page }) => {
	const { dialog, trigger, requests } = await browse(page, true);
	const source = '/examples/water/townsville.inp.gz';
	let release!: () => void;
	const held = new Promise<void>((resolve) => (release = resolve));
	await page.route('**' + source, async (route) => {
		await held;
		await route.continue();
	});
	const choice = dialog.getByRole('button', { name: /Townsville/ });
	const waiting = page.waitForRequest('**' + source);
	await choice.click();
	await waiting;
	await expect(dialog.getByRole('status')).toContainText('Opening');
	await page.keyboard.press('Escape');
	await expect(trigger).toBeFocused();
	release();
	await trigger.click();
	await expect(choice).toBeEnabled();
	await expect(dialog.getByRole('button', { name: /WECC 240/ })).toBeVisible();
	expect(requests).toEqual(['/api/cases', source]);
	await choice.click();
	await expect(page.getByTestId('water-coordinates')).toContainText('EPSG:7855', {
		timeout: 45000
	});
	expect(requests.filter((path) => path === source)).toHaveLength(2);
	expect(requests.some((path) => /wecc240|rms-worker/.test(path))).toBe(false);
});

test('the dynamics example opens only its own files through the Dynamics command', async ({
	page
}) => {
	test.setTimeout(120000);
	const { dialog, requests } = await browse(page, true);
	await dialog.getByRole('button', { name: /WECC 240/ }).click();
	await expect(dialog).not.toBeVisible();
	await expect(page.getByTestId('dyn-flat')).toHaveText('Yes', { timeout: 90000 });
	expect(requests.filter((path) => path.startsWith('/examples/')).sort()).toEqual([
		'/examples/wecc240/case.dyr',
		'/examples/wecc240/case.geo.csv',
		'/examples/wecc240/case.raw'
	]);
});
