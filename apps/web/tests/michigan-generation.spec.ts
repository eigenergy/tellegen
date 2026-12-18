import { readFile } from 'node:fs/promises';
import { openCaseMenu } from './fixtures/chrome.js';
import { expect, test } from './fixtures/page-errors.js';

const preset = /\/_app\/immutable\/assets\/michigan-default\.[\w-]+\.json$/;
const engine = /(?:populated_places\.|\/worker-[^/]+\.js$|\.wasm$)/;

test.beforeEach(async ({ context }) => {
	await context.route(/^https?:\/\/(?!127\.0\.0\.1:)/, (route) => route.abort());
});

test('the first preview downloads only the requested preset and rejects stale bytes', async ({
	context,
	page
}) => {
	const paths: string[] = [];
	context.on('request', (request) => {
		const path = new URL(request.url()).pathname;
		if (preset.test(path) || engine.test(path)) paths.push(path);
	});
	await page.goto('/');
	const generate = page.getByRole('button', { name: 'Generate', exact: true });
	const dialog = page.getByRole('dialog', { name: 'Generate a synthetic grid' });
	const preview = async () => {
		await generate.click();
		await expect(dialog.getByRole('status')).toContainText('Seed 42, 60 buses');
		const download = page.waitForEvent('download');
		await dialog.getByRole('button', { name: 'Export .pio.json' }).click();
		return readFile(await (await download).path(), 'utf8');
	};

	await expect(generate).toBeEnabled();
	expect(paths).toEqual([]);
	const first = await preview();
	expect(paths).toEqual([expect.stringMatching(preset)]);

	// A valid-looking payload with the right seed but a different network must
	// fail integrity checking and fall back to the browser's actual generator.
	await context.route(preset, async (route) => {
		const source = await (await route.fetch()).json();
		source.ingest.module_json = '{}';
		await route.fulfill({ json: source });
	});
	await page.reload();
	expect(await preview()).toBe(first);
	expect(paths.filter((path) => preset.test(path))).toHaveLength(2);
	expect(paths.some((path) => engine.test(path))).toBe(true);
});

test('closing a pending preview cancels it without starting the generator', async ({
	context,
	page
}) => {
	const loads: string[] = [];
	context.on('request', (request) => {
		if (engine.test(request.url())) loads.push(request.url());
	});
	let release!: () => void;
	const pending = new Promise<void>((resolve) => (release = resolve));
	await context.route(
		preset,
		async (route) => {
			await pending;
			await route.abort();
		},
		{ times: 1 }
	);

	await page.goto('/');
	const generate = page.getByRole('button', { name: 'Generate', exact: true });
	const dialog = page.getByRole('dialog', { name: 'Generate a synthetic grid' });
	const waiting = page.waitForRequest(preset);
	try {
		await generate.click();
		await waiting;
		await dialog.getByRole('button', { name: 'Close' }).click();
		await expect(dialog).toBeHidden();
	} finally {
		release();
	}
	await generate.click();
	await expect(dialog.getByRole('status')).toContainText('Seed 42, 60 buses');
	expect(loads).toEqual([]);
});

test('browsing file actions and opening the folder picker leave the engine idle', async ({
	page,
	context
}) => {
	const loads: string[] = [];
	context.on('request', (request) => {
		const path = new URL(request.url()).pathname;
		if (engine.test(path)) loads.push(path);
	});
	await page.goto('/');
	await page.getByRole('button', { name: 'Generate', exact: true }).click();
	await page.getByRole('button', { name: 'Open grid' }).click();
	await expect(page.locator('.solvecard')).toContainText('Precomputed');
	await page.getByRole('button', { name: 'File', exact: true }).click();
	await page.keyboard.press('Escape');
	await openCaseMenu(page);
	const chooser = page.waitForEvent('filechooser');
	await page.getByRole('button', { name: /^Open folder/ }).click();
	const folder = await chooser;
	expect(await folder.element().getAttribute('webkitdirectory')).not.toBeNull();
	expect(await folder.element().evaluate((el: HTMLInputElement) => el.files?.length)).toBe(0);
	await folder.element().dispatchEvent('cancel');
	await page.getByRole('button', { name: 'File', exact: true }).click();
	await page.keyboard.press('Escape');
	await expect(page.locator('.solvecard')).toContainText('Precomputed');
	expect(loads).toEqual([]);
});

test('the first Michigan result opens without the solver and saves the matching solved state', async ({
	page,
	context
}) => {
	// Hold the engine so that an eager worker cannot hide on a fast connection.
	const loads: string[] = [];
	context.on('request', (request) => {
		if (engine.test(request.url())) loads.push(new URL(request.url()).pathname);
	});
	let resume!: () => void;
	const waiting = new Promise<void>((done) => (resume = done));
	await context.route(/tellegen_bg[^/]*\.wasm$/, async (route) => {
		await waiting;
		await route.continue();
	});
	try {
		await page.goto('/');
		await page.getByRole('button', { name: 'Generate', exact: true }).click();
		await page.getByRole('button', { name: 'Open grid' }).click();
		const card = page.locator('.solvecard');
		await expect(card).toHaveAttribute('data-calculation', 'dcopf');
		await expect(card).toContainText('Precomputed');
		await expect(page.locator('[data-panel=network]')).toContainText('33,600');
		await expect(page.locator('header input[type=file]')).toHaveAttribute('accept', /\.zip/);
		expect(loads).toEqual([]);
	} finally {
		resume();
	}
	await page.getByRole('button', { name: 'Saved studies', exact: true }).click();
	await page.getByRole('button', { name: 'Save study', exact: true }).click();
	await expect(page.getByText('1 saved state', { exact: true })).toBeVisible({ timeout: 60_000 });
	const download = page.waitForEvent('download');
	await page.getByRole('button', { name: 'Export', exact: true }).click();
	const { document } = JSON.parse(await readFile(await (await download).path(), 'utf8'));
	expect(loads.some((path) => path.endsWith('.wasm'))).toBe(true);
	const [initial] = Object.values(document.states);
	expect(initial).toMatchObject({ solution: expect.any(String), view: expect.any(String) });
});
