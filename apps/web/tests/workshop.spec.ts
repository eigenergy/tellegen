import { expect, test } from './fixtures/page-errors.js';
import type { Page } from '@playwright/test';

/** The cost waits on a day of 24 hourly solves, which runs slowly when this spec shares
 * a CI runner with the other UAE specs. */
const daySolved = { timeout: 60_000 };

/** The walk a workshop guest takes after scanning the code on the last slide. */
async function workshop(page: Page, phone: boolean) {
	await page.goto('/water-visible/uae/');
	const water = page.getByRole('complementary', { name: 'Water', exact: true });
	const results = water.locator('[data-tour="results"]');
	await expect(results).toContainText(/\$[\d,]+/, daySolved);

	// Change the cooling.
	const choices = water.getByRole('group', { name: 'Cooling' });
	await choices.getByRole('radio', { name: /^Air cooled/ }).check();
	await expect(results).toContainText(/Water a day\s*0\s*m³/);

	// A second data center in Dubai, at the Jebel Ali substation: the plant's row frames it.
	await water.getByText('Water plants', { exact: true }).click();
	await water.getByRole('row', { name: /^Jebel Ali / }).click();
	const cue = page.locator('.selected-bus-cue');
	/** The selected bus's cue, once the camera and the sheet stop moving. */
	const settledCue = async () => {
		let last = '';
		await expect
			.poll(async () => {
				const box = await cue.boundingBox();
				const now = box ? `${Math.round(box.x)},${Math.round(box.y)}` : '';
				const settled = now !== '' && now === last;
				last = now;
				return settled;
			})
			.toBe(true);
		return (await cue.boundingBox())!;
	};
	await settledCue();
	await page.getByRole('button', { name: 'Place data center' }).click();
	const box = await settledCue();
	const second = water.getByRole('button', { name: 'Data center 2', exact: true });
	if (!phone) await page.mouse.click(box.x + box.width / 2 + 6, box.y + box.height / 2 + 4);
	else {
		// On a phone the action bar covers the framed plant, so tap the Dubai substations
		// in view above it, nearest the plant first.
		const top = 56;
		const bar = (await page.getByRole('toolbar', { name: 'Map actions' }).boundingBox())!;
		const points: { x: number; y: number }[] = [];
		for (let y = bar.y - 40; y > top + 20; y -= 30)
			for (let x = 30; x < 380; x += 40) points.push({ x, y });
		const near = (p: { x: number; y: number }) => Math.hypot(p.x - box.x, p.y - box.y);
		for (const point of points.sort((a, b) => near(a) - near(b))) {
			await page.touchscreen.tap(point.x, point.y);
			if (await second.count()) break;
		}
	}
	await expect(second).toContainText(phone ? /Dubai|Jebel Ali/ : 'Jebel Ali');
	await expect(results).toContainText(/\$[\d,]+/, daySolved);

	// Reset brings back the opening state.
	await water.getByRole('button', { name: 'Reset' }).click();
	await expect(water.getByRole('button', { name: 'Data center 2', exact: true })).toHaveCount(0);
	await expect(choices.getByRole('radio', { name: /^Public water/ })).toBeChecked();

	// Learn more opens the model's mathematics.
	await water.locator('[data-tour="learn-more"]').click();
	await expect(
		page
			.getByRole('complementary', { name: 'Learn more', exact: true })
			.getByRole('heading', { name: 'Power and water for a data center' })
	).toBeVisible();

	// The slides, through to the code that brought the guest here.
	await page.goto('/water-visible/uae/slides/');
	await expect(page.getByRole('button', { name: /^UAE/ })).toBeVisible();
	const status = page.getByRole('navigation', { name: 'Slides' }).getByRole('status');
	if (phone) {
		// A swipe to the left turns the page.
		await page.evaluate(() => {
			const touch = (x: number) => {
				// WebKit exposes Touch and TouchList through document factories.
				if (
					'createTouch' in document &&
					typeof document.createTouch === 'function' &&
					'createTouchList' in document &&
					typeof document.createTouchList === 'function'
				) {
					return document.createTouchList(
						document.createTouch(window, document.body, 1, x, 400, x, 400)
					);
				}
				return [new Touch({ identifier: 1, target: document.body, clientX: x, clientY: 400 })];
			};
			const at = (type: string, x: number, list: 'touches' | 'changedTouches') =>
				document.body.dispatchEvent(
					new TouchEvent(type, { bubbles: true, [list]: touch(x), changedTouches: touch(x) })
				);
			at('touchstart', 300, 'touches');
			at('touchend', 120, 'changedTouches');
		});
		await expect(status).toHaveText('2 / 7');
	}
	await page.keyboard.press('End');
	await expect(status).toHaveText('7 / 7');
	await expect(page.getByRole('link', { name: 'tellegen.dev/water-visible' })).toBeVisible();
	const code = page.getByRole('img', { name: /^QR code that opens / });
	// A phone shows the address alone: whoever holds it is already here.
	if (phone) await expect(code).toBeHidden();
	else await expect(code).toBeVisible();
}

test('the workshop path, on a laptop', async ({ page }) => {
	test.setTimeout(120_000);
	await workshop(page, false);
});

test.describe('on a phone', () => {
	test.use({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true });

	test('the workshop path', async ({ page }) => {
		test.setTimeout(120_000);
		await workshop(page, true);
	});
});

test('with the basemap hosts unreachable, the page draws land from this site and solves', async ({
	page
}) => {
	test.setTimeout(120_000);
	const elsewhere: string[] = [];
	const failed: string[] = [];
	page.on('requestfailed', (request) => failed.push(request.url()));
	// A venue network that lets nothing through but this site.
	await page.route(
		(url) => url.hostname !== '127.0.0.1',
		(route) => {
			elsewhere.push(route.request().url());
			return route.abort('internetdisconnected');
		}
	);
	const land = page.waitForRequest((request) =>
		request.url().endsWith('/examples/uae/land.geojson')
	);
	await page.goto('/water-visible/uae/');
	await land;
	const water = page.getByRole('complementary', { name: 'Water', exact: true });
	await expect(water.locator('[data-tour="results"]')).toContainText(/\$[\d,]+/, daySolved);
	await expect(page.getByText('Jebel Ali', { exact: true }).first()).toBeAttached();

	// Everything but the basemap (and usage counts) comes from this site.
	const basemap = /^https:\/\/([a-z0-9-]+\.cartocdn\.com|gateway\.umami\.is)\//;
	expect(elsewhere.filter((url) => !basemap.test(url))).toEqual([]);
	expect(failed.filter((url) => new URL(url).hostname === '127.0.0.1')).toEqual([]);
});
