import { expect, test } from './fixtures/page-errors.js';
import { mockDataRoutes } from './fixtures/backend-case.js';

// The config turns tours off for every other spec; these start from empty storage.
const firstVisit = { storageState: { cookies: [], origins: [] } };

test.describe('first visit', () => {
	test.use(firstVisit);

	test('the tour starts once, can be skipped, and replays from the palette and menu', async ({
		page
	}) => {
		await mockDataRoutes(page);
		await page.goto('/?case=default');
		const first = page.getByRole('dialog', { name: 'Choose a grid' });
		await expect(first).toBeVisible();
		await expect(first).toContainText('1 of');
		await expect(first).toBeFocused();

		// Arrow keys move between steps; Skip ends the tour and is remembered.
		await page.keyboard.press('ArrowRight');
		const map = page.getByRole('dialog', { name: 'Read the map' });
		await expect(map).toBeVisible();
		await page.keyboard.press('ArrowLeft');
		await expect(first).toBeVisible();
		await first.getByRole('button', { name: 'Skip' }).click();
		await expect(first).toHaveCount(0);
		expect(await page.evaluate(() => localStorage.getItem('tellegen.tour.workspace'))).toBe(
			'skipped'
		);

		// A second visit does not start it again.
		await page.reload();
		await expect(page.getByRole('heading', { name: 'Case One' })).toBeVisible();
		await page.waitForTimeout(2_500);
		await expect(page.getByRole('dialog', { name: 'Choose a grid' })).toHaveCount(0);

		// "Show tour" replays it; Escape ends it.
		await page.keyboard.press('ControlOrMeta+k');
		await page.getByRole('dialog', { name: 'Command palette' }).getByRole('combobox').fill('tour');
		await page.keyboard.press('Enter');
		await expect(first).toBeVisible();
		await page.keyboard.press('Escape');
		await expect(first).toHaveCount(0);

		await page.getByRole('button', { name: 'Menu' }).click();
		await page.getByRole('menuitem', { name: 'Show tour' }).click();
		await expect(first).toBeVisible();
		await first.getByRole('button', { name: 'Next' }).click();
		await expect(map).toBeVisible();
	});

	test('on a phone the card appears on screen, off its control, and stays there on turning', async ({
		page
	}) => {
		// Record every frame in which the card can be seen, so a card that shows up
		// off screen and then slides into place fails even though it ends up right.
		await page.addInitScript(() => {
			const offscreen: string[] = [];
			(window as unknown as { offscreen: string[] }).offscreen = offscreen;
			requestAnimationFrame(function sample() {
				const card = document.querySelector('.tour [role="dialog"]');
				if (card && getComputedStyle(card).visibility === 'visible') {
					const r = card.getBoundingClientRect();
					if (r.left < 0 || r.top < 0 || r.right > innerWidth || r.bottom > innerHeight)
						offscreen.push(`${Math.round(r.left)}..${Math.round(r.right)} in ${innerWidth}`);
				}
				requestAnimationFrame(sample);
			});
		});
		const offscreen = () =>
			page.evaluate(() => (window as unknown as { offscreen: string[] }).offscreen);
		const inside = async (width: number, height: number) => {
			const box = await card.boundingBox();
			return (
				!!box &&
				box.x >= 0 &&
				box.y >= 0 &&
				box.x + box.width <= width &&
				box.y + box.height <= height
			);
		};

		await page.setViewportSize({ width: 390, height: 844 });
		await mockDataRoutes(page);
		await page.goto('/?case=default');
		const card = page.getByRole('dialog', { name: 'Choose a grid' });
		await expect(card).toBeVisible();
		await expect.poll(() => inside(390, 844)).toBe(true);
		const target = page.locator('[data-tour="case-menu"]');
		await expect
			.poll(async () => {
				const [box, under] = [await card.boundingBox(), await target.boundingBox()];
				return !!box && !!under && box.y >= under.y + under.height;
			})
			.toBe(true);

		// Turn the phone sideways and back.
		await page.setViewportSize({ width: 844, height: 390 });
		await expect.poll(() => inside(844, 390)).toBe(true);
		await page.setViewportSize({ width: 390, height: 844 });
		await expect.poll(() => inside(390, 844)).toBe(true);
		expect(await offscreen()).toEqual([]);
	});
});

test('no tour starts by itself under the default test storage', async ({ page }) => {
	await mockDataRoutes(page);
	await page.goto('/?case=default');
	await expect(page.getByRole('heading', { name: 'Case One' })).toBeVisible();
	await page.waitForTimeout(2_500);
	await expect(page.locator('.tour')).toHaveCount(0);
});
