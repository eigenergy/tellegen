import type { Locator } from '@playwright/test';
import { showNetwork } from './fixtures/chrome.js';
import { expect, test } from './fixtures/page-errors.js';
import { CASE3_PLANNING } from './fixtures/planning-case.js';

test.use({ hasTouch: true, viewport: { width: 390, height: 844 }, reducedMotion: 'reduce' });

// A tap can start on the grip and end on Fit after the sheet moves. Check the
// actual target before tapping, including after the diagram has changed size.
async function reachable(control: Locator) {
	await expect(control).toBeVisible();
	await expect
		.poll(() =>
			control.evaluate((el) => {
				const rect = el.getBoundingClientRect();
				return el.contains(
					document.elementFromPoint(rect.x + rect.width / 2, rect.y + rect.height / 2)
				);
			})
		)
		.toBe(true);
}

test('diagram controls and the Limits summary make room for the sheet without losing the bus', async ({
	page
}) => {
	await page.route('**/api/cases', (route) => route.fulfill({ json: [] }));
	await page.route('**/api/compute', (route) => route.fulfill({ json: { enabled: false } }));
	await page.goto('/');
	await expect(page.getByRole('button', { name: 'Choose files' })).toBeEnabled();
	await page.locator('header input[type=file]').setInputFiles({
		name: 'case.m',
		mimeType: 'text/plain',
		buffer: Buffer.from(CASE3_PLANNING)
	});
	const canvas = page.getByRole('application', { name: 'Single-line diagram' });
	await expect(canvas).toHaveAttribute('data-renderer-ready', 'true');
	await showNetwork(page);
	const network = page.locator('[data-panel="network"]');
	await expect(network.locator('.solvecard')).toHaveAttribute('data-calculation', 'dcopf', {
		timeout: 60_000
	});
	const lookup = page.getByRole('combobox', { name: 'Bus lookup', exact: true });
	await lookup.fill('1');
	await lookup.press('Enter');
	const bus = network.getByTestId('sensitivity-title');
	await expect(bus).toHaveText('Bus 1');

	const tools = page.getByRole('toolbar', { name: 'Single-line diagram' });
	const display = tools.getByRole('button', { name: 'Display', exact: true });
	const fit = tools.getByRole('button', { name: 'Fit', exact: true });
	const limits = page.getByRole('region', { name: 'Limits', exact: true });
	const grip = page.locator('.sheet-handle');
	for (const [width, height] of [
		[640, 360],
		[720, 375],
		[320, 568]
	]) {
		await page.setViewportSize({ width, height });
		await expect(limits).toBeHidden();
		await display.tap();
		await expect(network).toBeHidden();
		await reachable(fit);
		const bounds = (await fit.boundingBox())!;
		expect(Math.min(bounds.width, bounds.height)).toBeGreaterThanOrEqual(44);
		expect(bounds.y + bounds.height).toBeLessThanOrEqual((await grip.boundingBox())!.y);
		await fit.tap();
		await display.tap();
		await reachable(limits.getByRole('link', { name: 'Limits docs' }));
		await expect(limits.getByText('All lines below 90%')).toBeInViewport({ ratio: 1 });
		// Bus 1 is on the upper edge of this drawing. Its marker and the
		// label just above it must clear Limits when Display closes.
		await expect
			.poll(() =>
				canvas.evaluate((el) => {
					const { zoom, target } = JSON.parse(el.getAttribute('data-diagram-camera')!);
					const [x, y] = JSON.parse(el.getAttribute('data-diagram-selection')!);
					const rect = el.getBoundingClientRect();
					const cx = rect.left + rect.width / 2 + (x - target[0]) * 2 ** zoom;
					const cy = rect.top + rect.height / 2 + (y - target[1]) * 2 ** zoom;
					return [cy, cy - 20].every((row) => el.contains(document.elementFromPoint(cx, row)));
				})
			)
			.toBe(true);
		await showNetwork(page);
		await expect(bus).toHaveText('Bus 1');
	}

	await tools.getByRole('button', { name: 'Equipment', exact: true }).tap();
	const close = page.getByRole('button', { name: 'Close equipment models' });
	await reachable(close);
	await close.tap();
	await page.setViewportSize({ width: 390, height: 844 });
	await showNetwork(page);
	await display.tap();
	await expect(network).toBeVisible();
	await reachable(fit);

	// Dragging up while Display is open should give the sheet priority.
	const moveGrip = async (dy: number) => {
		const { x, y, width, height } = (await grip.boundingBox())!;
		await page.mouse.move(x + width / 2, y + height / 2);
		await page.mouse.down();
		await page.mouse.move(x + width / 2, y + height / 2 + dy, { steps: 5 });
		await page.mouse.up();
	};
	await moveGrip(-200);
	await expect(display).toHaveAttribute('aria-expanded', 'false');
	await expect(fit).toBeHidden();
	await expect(limits).toBeHidden();
	await moveGrip(200);
	await reachable(fit);
	await display.tap();
	await reachable(limits.getByRole('link', { name: 'Limits docs' }));
	await expect(bus).toHaveText('Bus 1');
});
