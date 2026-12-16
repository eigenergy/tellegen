import { createHash } from 'node:crypto';
import { existsSync, readFileSync, readdirSync } from 'node:fs';
import { createServer } from 'node:http';
import { once } from 'node:events';
import { join, resolve } from 'node:path';
import type { Page } from '@playwright/test';
import { mockDataRoutes } from './fixtures/backend-case.js';
import { runCalculation } from './fixtures/calculation.js';
import { expect, test } from './fixtures/page-errors.js';
import { CASE3_COORDS, CASE3_PLANNING } from './fixtures/planning-case.js';

test.use({ serviceWorkers: 'allow', reducedMotion: 'reduce' });
test.beforeEach(async ({ context }) => {
	await context.addInitScript(() => {
		localStorage.setItem('tellegen.tours', 'off');
	});
	await context.route(/^https?:\/\/(?!127\.0\.0\.1:)/, (route) => route.abort());
});

const prefix = 'tellegen-workspace-';
const example = '/examples/four-wire.bmopf.json';
const reactor = '/experimental-acopf/tellegen_acopf_wasi.wasm';
const isAcAsset = (path: string) =>
	path === reactor || path.startsWith('/_app/immutable/workers/acopf-worker-');
const ready = async (page: Page) => {
	await page.waitForFunction(
		() => navigator.serviceWorker.controller?.state === 'activated',
		null,
		{ timeout: 25_000 }
	);
};

async function stored(page: Page) {
	return page.evaluate(async (prefix) => {
		const names = (await caches.keys()).filter((key) => key.startsWith(prefix));
		const keys = await Promise.all(names.map(async (name) => (await caches.open(name)).keys()));
		return keys
			.flat()
			.map((key) => key.url.slice(location.origin.length))
			.sort();
	}, prefix);
}

async function solveFile(page: Page) {
	await expect(page.getByRole('button', { name: 'Choose files' })).toBeEnabled();
	await page.locator('header input[type=file]').setInputFiles([
		{ name: 'PRIVATE_FILE.m', mimeType: 'text/plain', buffer: Buffer.from(CASE3_PLANNING) },
		{ name: 'PRIVATE_FILE.csv', mimeType: 'text/csv', buffer: Buffer.from(CASE3_COORDS) }
	]);
	await expect(page.locator('.solvecard')).toHaveAttribute('data-calculation', 'dcopf');
	await expect(page.locator('dl.stats')).toContainText(/\$[\d,.]+\/h/);
}

async function solveExample(page: Page) {
	await expect(page.getByRole('button', { name: 'Choose files' })).toBeEnabled();
	await page.getByRole('button', { name: 'Saved analyses', exact: true }).click();
	await page
		.getByRole('combobox', { name: 'Saved analysis', exact: true })
		.selectOption('example:four-wire');
	const workspace = page.getByRole('region', { name: 'Saved analysis workspace' });
	await workspace.getByRole('button', { name: 'Run power flow' }).click();
	await expect(workspace.getByText('Converged', { exact: true })).toBeVisible();
}

async function holdCaseOpen(page: Page) {
	// Make the install start after the case, independently of network speed.
	await page.addInitScript(() => {
		const service = navigator.serviceWorker;
		const register = service.register.bind(service);
		const start = new Promise<void>((resolve) =>
			window.addEventListener('start-install', () => resolve(), { once: true })
		);
		service.register = async (...args) => {
			await start;
			return register(...args);
		};
	});
	await mockDataRoutes(page);
	let finish!: () => void;
	const network = new Promise<void>((resolve) => (finish = resolve));
	await page.route('**/api/cases/case1/network', async (route) => {
		await network;
		await route.fallback();
	});
	await page.goto('/?case=case1');
	const caseLock = (state: 'held' | 'pending') =>
		page.evaluate(async (state) => {
			const locks = await navigator.locks.query();
			return locks[state]?.some((lock) => lock.name === 'tellegen-open-case');
		}, state);
	await expect.poll(() => caseLock('held')).toBe(true);
	await page.evaluate(() => window.dispatchEvent(new Event('start-install')));
	await expect.poll(() => caseLock('pending')).toBe(true);
	return finish;
}

test('the offline engine waits for a hosted case already opening', async ({ page }) => {
	const finish = await holdCaseOpen(page);
	const shell = await stored(page);
	expect(shell).toContain('/');
	expect(shell.some((path) => path.endsWith('.wasm'))).toBe(false);
	finish();
	await expect(page.locator('header .case-button')).toContainText('Case One');
	await ready(page);
	expect((await stored(page)).filter((path) => path.endsWith('.wasm'))).toHaveLength(1);
});

test('closing an example releases the offline engine while the response is pending', async ({
	page
}) => {
	const finish = await holdCaseOpen(page);
	try {
		await page
			.getByRole('dialog', { name: 'Examples' })
			.getByRole('button', { name: 'Close' })
			.click();
		await ready(page);
		await expect(page.getByRole('button', { name: 'Choose files' })).toBeVisible();
	} finally {
		finish();
	}
});

test('an empty online visit is enough to open a file and solve without a connection', async ({
	page,
	context
}) => {
	await page.goto('/');
	await ready(page);
	await context.setOffline(true);
	expect((await page.reload())?.fromServiceWorker()).toBe(true);
	await solveFile(page);
	expect(await stored(page)).not.toContain(reactor);
});

test('one online visit prepares the local solver, then a file and a used example solve offline', async ({
	page,
	context
}) => {
	await context.addInitScript(() => localStorage.setItem('tellegen.externalMaps.disabled', '1'));
	const requests: URL[] = [];
	context.on('request', (request) => requests.push(new URL(request.url())));
	await page.goto('/?PRIVATE_INPUT#PRIVATE_CASE');
	await ready(page);
	await expect(page.getByText('Local solver ready offline', { exact: true })).toBeVisible();
	const shell = await stored(page);
	expect(shell).toContain('/');
	expect(shell.join(' ')).not.toMatch(
		/PRIVATE_|[?#]|acopf|populated_places|rms-worker|water-worker|\/examples\//
	);
	expect(shell.filter((path) => path.endsWith('.wasm'))).toHaveLength(1);
	expect(shell.some((path) => path.includes('/workers/worker-'))).toBe(true);
	const optional = () =>
		requests.filter(
			(url) =>
				url.hostname !== '127.0.0.1' ||
				/\/api\/|acopf|populated_places|rms-worker|water-worker|\/examples\//.test(url.pathname)
		);
	expect(optional()).toEqual([]);
	await solveExample(page);
	await expect.poll(() => stored(page)).toContain(example);
	expect((await stored(page)).filter((path) => path.startsWith('/examples/'))).toEqual([example]);
	// The existing shell probes the optional AC solver once a case opens.
	expect(
		optional()
			.map(({ pathname }) => pathname)
			.filter((path) => path !== example && !isAcAsset(path))
	).toEqual([]);

	await context.setOffline(true);
	expect((await page.reload())?.fromServiceWorker()).toBe(true);
	await solveExample(page);
	expect((await page.goto('/'))?.fromServiceWorker()).toBe(true);
	await solveFile(page);
	expect((await stored(page)).filter((path) => !isAcAsset(path))).toEqual(
		[...shell, example].sort()
	);
	expect(requests.filter((url) => url.hostname !== '127.0.0.1')).toEqual([]);
});

test('a requested bundled AC OPF solver is available on a later offline visit', async ({
	page,
	context
}) => {
	test.setTimeout(120_000);
	const downloads: string[] = [];
	context.on('request', (request) => {
		if (request.serviceWorker() && new URL(request.url()).pathname === reactor)
			downloads.push(request.url());
	});
	await page.goto('/');
	await ready(page);
	expect(await stored(page)).not.toContain(reactor);
	await solveFile(page);
	await runCalculation(page, 'acopf');
	await expect(page.locator('.solvecard')).toContainText('NLP iterations', { timeout: 45_000 });
	await expect.poll(() => stored(page)).toContain(reactor);
	expect(downloads).toHaveLength(1);
	await context.setOffline(true);
	await page.reload();
	await solveFile(page);
	await runCalculation(page, 'acopf');
	await expect(page.locator('.solvecard')).toContainText('NLP iterations', { timeout: 45_000 });
});

test('a direct water link retains the requested example and optional reactor', async ({
	page,
	context
}) => {
	const water = '/experimental-water/tellegen_water_wasi.wasm';
	test.skip(
		!existsSync(join('build', water)) && process.env.TELLEGEN_WATER_ASSET !== '1',
		'No local water reactor'
	);
	test.setTimeout(120_000);
	await page.addInitScript(() => {
		localStorage.setItem(
			'tellegen.preferences.v1',
			JSON.stringify({ version: 1, values: { experimental: true } })
		);
	});
	await page.goto('/?example=townsville');
	await ready(page);
	const city = page.getByRole('heading', { name: 'Townsville' });
	await expect(city).toBeVisible({ timeout: 45_000 });
	await expect
		.poll(() => stored(page))
		.toEqual(
			expect.arrayContaining([
				'/examples/water/townsville.inp.gz',
				water,
				expect.stringContaining('/workers/water-worker-')
			])
		);
	await context.setOffline(true);
	expect((await page.reload())?.fromServiceWorker()).toBe(true);
	await expect(city).toBeVisible({ timeout: 45_000 });
	await expect(page.getByTestId('water-coordinates')).toContainText('EPSG:7855');
});

test('the first page can be a bundled example before the worker takes control', async ({
	context,
	page
}) => {
	await page.goto('/water-visible/uae/');
	const display = page.getByRole('complementary', { name: 'Water', exact: true });
	await expect(display).toContainText('Abu Dhabi, substation 96');
	await ready(page);
	await expect.poll(() => stored(page)).toContain('/examples/uae/module.json.gz');
	await context.setOffline(true);
	expect((await page.reload())?.fromServiceWorker()).toBe(true);
	await expect(display).toContainText('Abu Dhabi, substation 96');
	await expect(display.locator('[data-tour="results"]')).toContainText(/\$113,72\d/, {
		timeout: 45_000
	});
});

test('API, input URLs, private headers, non-GET requests and arbitrary paths bypass storage', async ({
	page,
	context
}) => {
	await page.goto('/');
	await ready(page);
	const before = await stored(page);
	const requests: string[] = [];
	await context.route(/\/api\/|\/examples\//, (route) => {
		requests.push(route.request().url());
		return route.fulfill({ json: { result: 'PRIVATE_RESULT' } });
	});
	await page.evaluate(async (example) => {
		const privateHeaders = { Authorization: 'Bearer PRIVATE_HEADER' };
		await Promise.all([
			fetch('/api/cases'),
			fetch('/api/cases/PRIVATE_CASE/solution'),
			fetch('/api/calculate', { method: 'POST', body: 'PRIVATE_INPUT' }),
			fetch('/api/agent', { method: 'POST', body: 'PRIVATE_PROMPT' }),
			fetch('/examples/PRIVATE_FILE.json'),
			fetch(example + '?input=PRIVATE_INPUT'),
			fetch(example, { headers: privateHeaders }),
			fetch(example, { headers: { 'X-API-Key': 'PRIVATE_HEADER' } }),
			fetch(example, { credentials: 'include' }),
			fetch(example, { headers: { Range: 'bytes=1-20' } }),
			fetch(example, { headers: { 'Cache-Control': 'no-store' } }),
			fetch(example, { method: 'POST', body: 'PRIVATE_INPUT' })
		]);
	}, example);
	expect(requests).toHaveLength(12);
	expect(await stored(page)).toEqual(before);

	// Playwright request interception overrides Chromium's HTTP cache mode.
	// Exercise the native no-store flag with an unmocked public fixture.
	await context.unrouteAll();
	expect(
		await page.evaluate(async (path) => (await fetch(path, { cache: 'no-store' })).ok, example)
	).toBe(true);
	expect(await stored(page)).toEqual(before);
});

test('a private response cannot enter the cache even when its bytes match a public dataset', async ({
	page,
	context
}) => {
	await page.goto('/');
	await ready(page);
	await context.route('**' + example, (route) =>
		route.fulfill({
			contentType: 'application/json',
			headers: { 'Cache-Control': 'private' },
			body: readFileSync(join('static', example))
		})
	);
	expect(await page.evaluate(async (path) => (await fetch(path)).ok, example)).toBe(true);
	expect(await stored(page)).not.toContain(example);
});

test('cookie-dependent responses cannot add visitor metadata to a public cache', async ({
	page,
	context
}) => {
	await page.goto('/');
	await ready(page);
	await context.route('**' + example, (route) =>
		route.fulfill({
			contentType: 'application/json',
			headers: { Vary: 'Accept-Encoding, Cookie', 'X-Visitor': 'VISITOR_ID' },
			body: readFileSync(join('static', example))
		})
	);
	expect(await page.evaluate(async (path) => (await fetch(path)).ok, example)).toBe(true);
	expect(await stored(page)).not.toContain(example);
});

test('public downloads keep browser policies and omit visitor headers offline', async ({
	page,
	context
}) => {
	await page.goto('/');
	await ready(page);
	await context.route('**' + example, (route) =>
		route.fulfill({
			contentType: 'application/json',
			headers: {
				'X-Visitor': 'VISITOR_ID',
				'Server-Timing': 'visit;desc="VISITOR_ID"',
				'X-Content-Type-Options': 'nosniff',
				'Cross-Origin-Resource-Policy': 'same-origin'
			},
			body: readFileSync(join('static', example))
		})
	);
	const headers = () =>
		page.evaluate(async (path) => {
			const response = await fetch(path);
			await response.json();
			return Object.fromEntries(response.headers);
		}, example);
	expect((await headers())['x-visitor']).toBe('VISITOR_ID');
	await context.unroute('**' + example);
	await context.setOffline(true);
	const cached = await headers();
	expect(cached['content-type']).toContain('application/json');
	expect(cached['cross-origin-resource-policy']).toBe('same-origin');
	expect(cached['x-content-type-options']).toBe('nosniff');
	expect(cached).not.toHaveProperty('x-visitor');
	expect(cached).not.toHaveProperty('server-timing');
});

test('denied site storage still permits an online file solve', async ({ page }) => {
	await page.addInitScript(() => {
		const blocked = () => {
			throw new DOMException('Storage unavailable', 'SecurityError');
		};
		Object.defineProperty(navigator, 'serviceWorker', { get: blocked });
		Object.defineProperty(window, 'caches', { get: blocked });
	});
	await page.goto('/');
	await expect(page.getByRole('button', { name: 'Choose files' })).toBeEnabled();
	await expect(page.getByText('Local solver ready offline')).toHaveCount(0);
	await solveFile(page);
});

test('denied cache writes do not interfere with a public example solve', async ({
	page,
	context
}) => {
	await page.goto('/');
	await ready(page);
	await context.serviceWorkers()[0].evaluate(() => {
		Cache.prototype.put = async () => {
			throw new DOMException('Storage full', 'QuotaExceededError');
		};
	});
	await solveExample(page);
	expect(await stored(page)).not.toContain(example);
});

// A browser update check bypasses Playwright's route interception. Serve only
// the public build on a short-lived loopback origin, swapping the release in memory.
function releases() {
	const root = resolve('build');
	const allowed = new Set(
		readdirSync(root, { encoding: 'utf8', recursive: true }).filter((file) =>
			/\.(html|js|css|wasm|woff2|svg|png)$/.test(file)
		)
	);
	const read = (file: string) => readFileSync(join(root, file));
	const { version } = JSON.parse(read('_app/version.json').toString());
	const html = read('index.html').toString();
	const marked = html.replace('<body ', '<body data-next="true" ');
	const digest = (bytes: string) => createHash('sha256').update(bytes).digest('base64');
	const worker = read('service-worker.js').toString();
	const types: Record<string, string> = {
		js: 'text/javascript',
		css: 'text/css',
		html: 'text/html',
		wasm: 'application/wasm',
		woff2: 'font/woff2',
		svg: 'image/svg+xml',
		png: 'image/png'
	};
	let release = version;
	let pageRequests = 0;
	const server = createServer((request, response) => {
		const path = new URL(request.url!, 'http://127.0.0.1').pathname;
		if (path === '/') pageRequests++;
		const file = path.slice(1) + (path.endsWith('/') ? 'index.html' : '');
		if (!allowed.has(file)) {
			response.writeHead(404).end();
			return;
		}
		response.setHeader('Content-Type', types[file.split('.').pop()!]);
		response.setHeader('Cache-Control', 'no-cache');
		if (file === 'service-worker.js' && release !== version) {
			response.end(
				worker
					.replaceAll(version, release === 'interrupted' ? version : release)
					.replaceAll(digest(html), digest(marked))
			);
		} else if (file === 'index.html' && release !== version) {
			response.end(marked);
		} else if (release === 'interrupted' && file.endsWith('.wasm')) {
			// Same behavior as the static server's HTTP 200 fallback on a missing URL.
			response.setHeader('Content-Type', 'text/html');
			response.end(html);
		} else response.end(read(file));
	});
	return {
		server,
		version,
		pageRequests: () => pageRequests,
		publish(name: string) {
			release = name;
		}
	};
}

function update(page: Page) {
	return page.evaluate(async () => {
		const registration = await navigator.serviceWorker.ready;
		const completed = new Promise<string>((resolve) => {
			registration.addEventListener(
				'updatefound',
				() => {
					const next = registration.installing!;
					next.addEventListener('statechange', () => {
						if (next.state === 'installed' || next.state === 'redundant') resolve(next.state);
					});
				},
				{ once: true }
			);
		});
		await registration.update();
		return completed;
	});
}

test('an incomplete deployment fails closed, a complete one waits for the open study', async ({
	page,
	context
}) => {
	const { server, version, publish, pageRequests } = releases();
	server.listen(0, '127.0.0.1');
	await once(server, 'listening');
	try {
		const address = server.address();
		if (!address || typeof address === 'string') throw Error('Missing loopback address');
		const origin = 'http://127.0.0.1:' + address.port;
		await page.goto(origin);
		await ready(page);
		await page.evaluate(async () => {
			await caches.open('another-app');
		});
		await solveFile(page);
		await page.getByRole('button', { name: 'Saved analyses', exact: true }).click();
		await page.getByRole('button', { name: 'Save analysis', exact: true }).click();
		const saved = page.getByText('1 saved state', { exact: true });
		await expect(saved).toBeVisible();
		const opened = await page.evaluate(() => performance.timeOrigin);
		const study = await page
			.getByRole('combobox', { name: 'Saved analysis', exact: true })
			.inputValue();
		expect(study).toMatch(/^study:/);

		const current = await page.evaluate(() => caches.keys());
		expect(current).toEqual([
			expect.stringMatching(new RegExp('^' + prefix + version + ':')),
			'another-app'
		]);
		publish('interrupted');
		expect(await update(page)).toBe('redundant');
		expect(await page.evaluate(() => caches.keys())).toEqual(current);
		await context.setOffline(true);
		const offline = await context.newPage();
		expect((await offline.goto(origin))?.fromServiceWorker()).toBe(true);
		await expect(offline.getByRole('button', { name: 'Choose files' })).toBeEnabled();
		await offline.close();
		await context.setOffline(false);
		await expect(saved).toBeVisible();

		publish('next');
		const [candidate, state] = await Promise.all([
			context.waitForEvent('serviceworker'),
			update(page)
		]);
		expect(state).toBe('installed');
		const before = pageRequests();
		const second = await context.newPage();
		await second.goto(origin);
		await expect(second.getByRole('button', { name: 'Choose files' })).toBeEnabled();
		await expect(second.locator('body')).not.toHaveAttribute('data-next', 'true');
		expect(pageRequests()).toBeGreaterThan(before);
		await second.close();
		await expect(saved).toBeVisible();
		expect(await page.evaluate(() => performance.timeOrigin)).toEqual(opened);
		await page.close();
		await expect
			.poll(() => candidate.evaluate(() => caches.keys()))
			.toEqual(['another-app', expect.stringMatching('^' + prefix + 'next:')]);
		const next = await context.newPage();
		await context.setOffline(true);
		await next.goto(origin);
		await expect(next.locator('body')).toHaveAttribute('data-next', 'true');
		await solveFile(next);
		await next.getByRole('button', { name: 'Saved analyses', exact: true }).click();
		await next.getByRole('combobox', { name: 'Saved analysis', exact: true }).selectOption(study);
		await expect(next.getByText('1 saved state', { exact: true })).toBeVisible();
	} finally {
		server.closeAllConnections();
		server.close();
	}
});
