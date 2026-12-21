import type { Page, Route } from '@playwright/test';
import { mockDataRoutes } from './fixtures/backend-case.js';
import { paintedFraction } from './fixtures/painted-fraction.js';
import { expect, test } from './fixtures/page-errors.js';
import { stubStyle } from './fixtures/basemap.js';

// The keyed dev server from playwright.config.ts.
const keyedUrl = `http://127.0.0.1:${
	process.env.TELLEGEN_KEYED_PORT ?? Number(process.env.TELLEGEN_PREVIEW_PORT ?? 4173) + 2
}/?case=default`;
const CARTO_STYLE = /^https:\/\/basemaps\.cartocdn\.com\/gl\/[^/]+\/style\.json/;

// The loopback preview can use HTTP or HTTPS. Observe every external web request.
const externalRequest = (url: URL) =>
	/^https?:$/.test(url.protocol) && url.hostname !== '127.0.0.1';

async function stubApi(page: Page) {
	await mockDataRoutes(page);
	await page.emulateMedia({ reducedMotion: 'reduce' });
}

test('the production map worker renders geographic background features', async ({ page }) => {
	await stubApi(page);
	await page.route(CARTO_STYLE, (route: Route) => route.fulfill({ json: stubStyle('#14a0c8') }));

	await page.goto('/?case=default');
	const canvas = page.locator('.maplibregl-canvas');
	await expect(canvas).toBeVisible();
	await expect.poll(() => paintedFraction(page, [20, 160, 200])).toBeGreaterThan(0.25);
});

test('the first view recovers a transient CARTO failure without a zoom or reload', async ({
	page
}) => {
	await mockDataRoutes(page);
	const requests: string[] = [];
	await page.route(CARTO_STYLE, (route) => {
		requests.push(route.request().url());
		if (requests.length === 1) return route.fulfill({ status: 503, body: '' });
		return route.fulfill({ json: stubStyle('#14a0c8', 'CARTO') });
	});
	await page.goto('/?case=default');
	await expect.poll(() => paintedFraction(page, [20, 160, 200])).toBeGreaterThan(0.25);
	await expect(page.locator('.transfer-cues path')).toHaveAttribute('d', /^M/);
	expect(requests).toEqual([requests[0], requests[0]]);
});

test('the first view keeps the grid visible and retries a stalled geographic source', async ({
	page
}) => {
	await mockDataRoutes(page);
	const url = 'https://basemaps.cartocdn.com/pending.geojson';
	let attempts = 0;
	let pending: Route | undefined;
	await page.context().route(url, (route) => {
		pending = route;
	});
	await page.route(CARTO_STYLE, (route) => {
		const style = stubStyle('#14a0c8', 'CARTO');
		if (++attempts === 1) Object.assign(style.sources.land, { data: url });
		return route.fulfill({ json: style });
	});
	try {
		await page.goto('/?case=default');
		await expect.poll(() => !!pending).toBe(true);
		await expect(page.locator('.transfer-cues path')).toHaveAttribute('d', /^M/);
		expect(attempts).toBe(1);
		await expect.poll(() => paintedFraction(page, [20, 160, 200])).toBeGreaterThan(0.25);
		expect(attempts).toBe(2);
	} finally {
		await pending?.abort();
	}
});

test('flow arrows move with a stationary camera and respect pause and reduced motion', async ({
	page
}) => {
	await mockDataRoutes(page);
	await page.emulateMedia({ reducedMotion: 'no-preference' });
	await page.route(CARTO_STYLE, (route) => route.fulfill({ json: stubStyle('#14a0c8') }));
	await page.goto('/?case=default');
	const path = page.locator('.transfer-cues path');
	await expect(path).toHaveAttribute('d', /^M/);
	const samples = () =>
		path.evaluate(async (el) => {
			const frames = new Set<string | null>();
			for (let i = 0; i < 6; i++) {
				await new Promise(requestAnimationFrame);
				frames.add(el.getAttribute('d'));
			}
			return frames.size;
		});
	await expect.poll(samples).toBeGreaterThan(1);
	await page.getByRole('button', { name: 'Pause flow arrows' }).click();
	await expect.poll(samples).toBe(1);
	const still = await path.getAttribute('d');
	await page.getByRole('button', { name: 'Animate flow arrows' }).click();
	await expect.poll(samples).toBeGreaterThan(1);
	await page.emulateMedia({ reducedMotion: 'reduce' });
	await expect(path).toHaveAttribute('d', still!);
	expect(await samples()).toBe(1);
	await page.emulateMedia({ reducedMotion: 'no-preference' });
	await expect.poll(samples).toBeGreaterThan(1);
});

test('flow arrows disappear with a lost graphics context and return with the rebuilt map', async ({
	page
}) => {
	await mockDataRoutes(page);
	await page.route(CARTO_STYLE, (route) => route.fulfill({ json: stubStyle('#14a0c8') }));
	await page.goto('/?case=default');
	const path = page.locator('.transfer-cues path');
	await expect(path).toHaveAttribute('d', /^M/);
	const canvas = page.locator('.maplibregl-canvas');
	const available = await canvas.evaluate((el: HTMLCanvasElement) => {
		const loss = el.getContext('webgl2')?.getExtension('WEBGL_lose_context');
		loss?.loseContext();
		return !!loss;
	});
	test.skip(!available, 'The browser does not support simulated WebGL context loss.');
	await expect(path).toHaveCount(0);
	await expect(path).toHaveAttribute('d', /^M/);
	await expect.poll(() => paintedFraction(page, [20, 160, 200])).toBeGreaterThan(0.25);
});

test('the public map credits CARTO without a key', async ({ page }) => {
	await stubApi(page);
	const requested: URL[] = [];
	await page.context().route(externalRequest, (route) => {
		const url = new URL(route.request().url());
		requested.push(url);
		if (!CARTO_STYLE.test(url.href)) return route.abort();
		return route.fulfill({
			json: stubStyle('#c81432', '© CARTO © OpenStreetMap contributors')
		});
	});
	await page.goto('/?case=default');
	await expect.poll(() => paintedFraction(page, [200, 20, 50])).toBeGreaterThan(0.25);
	await expect(page.locator('.maplibregl-ctrl-attrib')).toContainText('CARTO');
	expect(requested.length).toBeGreaterThan(0);
	for (const url of requested) {
		expect(url.hostname).toBe('basemaps.cartocdn.com');
		expect(url.searchParams.has('key')).toBe(false);
	}
});

test('the Michigan preview and workspace both ask CARTO for labelled maps', async ({ page }) => {
	const requested: URL[] = [];
	await page.context().route(CARTO_STYLE, (route) => {
		requested.push(new URL(route.request().url()));
		return route.fulfill({ json: stubStyle('#2864c8', 'CARTO') });
	});
	await page.goto(new URL('/', keyedUrl).href);
	await page.getByRole('button', { name: 'Generate', exact: true }).click();
	const dialog = page.getByRole('dialog', { name: 'Generate a synthetic grid' });
	await expect(dialog.locator('.maplibregl-ctrl-attrib')).toContainText('CARTO', {
		timeout: 60_000
	});
	await dialog.getByRole('button', { name: 'Open grid' }).click();
	await expect(dialog).toBeHidden();
	await expect(page.locator('.maplibregl-ctrl-attrib')).toContainText('CARTO');
	await expect.poll(() => paintedFraction(page, [40, 100, 200])).toBeGreaterThan(0.25);
	expect(requested.length).toBeGreaterThanOrEqual(2);
	for (const url of requested) {
		expect(url.searchParams.get('key')).toBe('e2e-key');
		expect(url.pathname).toMatch(/^\/gl\/(positron|dark-matter)-gl-style\/style\.json$/);
	}
});

test('a configured CARTO key reaches the style request', async ({ page }) => {
	await stubApi(page);
	const requested: string[] = [];
	await page.route(CARTO_STYLE, (route: Route) => {
		requested.push(route.request().url());
		return route.fulfill({
			json: stubStyle('#2864c8', '© <a href="https://carto.com/attributions">CARTO</a>')
		});
	});

	await page.goto(keyedUrl);
	await expect(page.locator('.maplibregl-canvas')).toBeVisible({ timeout: 60_000 });
	await expect
		.poll(() => paintedFraction(page, [40, 100, 200]), { timeout: 60_000 })
		.toBeGreaterThan(0.25);
	expect(requested.length).toBeGreaterThan(0);
	expect(new URL(requested[0]).searchParams.get('key')).toBe('e2e-key');
	await expect(page.locator('.maplibregl-ctrl-attrib')).toContainText('CARTO');
});

for (const keyed of [false, true]) {
	test(
		'a failed CARTO style uses no alternate service or key mode (' +
			(keyed ? 'keyed' : 'keyless') +
			')',
		async ({ page }) => {
			await stubApi(page);
			const requested: URL[] = [];
			await page.context().route(externalRequest, (route) => {
				requested.push(new URL(route.request().url()));
				return route.abort('failed');
			});
			await page.goto(keyed ? keyedUrl : '/?case=default');
			await expect(page.locator('.maplibregl-canvas')).toBeVisible({ timeout: 60_000 });
			await expect.poll(() => requested.length).toBeGreaterThan(0);
			await page.getByRole('button', { name: 'Zoom in', exact: true }).click();
			await expect(page.getByRole('heading', { name: /Case One/ })).toBeVisible();
			for (const url of requested) {
				expect(url.href).toMatch(CARTO_STYLE);
				expect(url.searchParams.get('key')).toBe(keyed ? 'e2e-key' : null);
			}
		}
	);
}

// Headless Chromium culls a WebGL canvas under an opaque plain-colour layer in flipped rows, so
// the header once left a blank band across the bottom of the map. With no case loaded nothing
// repaints over it, so the band stayed; the whole viewport, as a person sees it, shows the map.
test('with no case loaded, a local background paints to the bottom edge', async ({ page }) => {
	await page.route('**/api/cases', (route) => route.fulfill({ json: [] }));
	await page.route('**/api/compute', (route) => route.fulfill({ json: { enabled: false } }));
	const external: string[] = [];
	await page.route(externalRequest, (route) => {
		external.push(route.request().url());
		return route.abort();
	});
	await page.goto('/?case=default');
	await expect(page.getByText('No cases', { exact: true })).toBeVisible();
	await expect.poll(() => paintedFraction(page, [212, 218, 221])).toBeGreaterThan(0.25);
	const viewport = page.viewportSize()!;
	const png = await page.screenshot();
	const painted = await page.evaluate(
		async ({ base64, y }) => {
			const bytes = Uint8Array.from(atob(base64), (character) => character.charCodeAt(0));
			const image = await createImageBitmap(new Blob([bytes], { type: 'image/png' }));
			const pixels = new OffscreenCanvas(image.width, image.height);
			const context = pixels.getContext('2d')!;
			context.drawImage(image, 0, 0);
			// The middle of the row, clear of the corner hint and the map controls.
			const x0 = Math.round(image.width * 0.3);
			const { data } = context.getImageData(x0, y, Math.round(image.width * 0.4), 1);
			let hits = 0;
			for (let i = 0; i < data.length; i += 4)
				if (
					Math.abs(data[i] - 212) < 3 &&
					Math.abs(data[i + 1] - 218) < 3 &&
					Math.abs(data[i + 2] - 221) < 3
				)
					hits++;
			image.close();
			return hits / (data.length / 4);
		},
		{ base64: png.toString('base64'), y: viewport.height - 12 }
	);
	expect(painted).toBeGreaterThan(0.9);
	expect(external).toEqual([]);
});
