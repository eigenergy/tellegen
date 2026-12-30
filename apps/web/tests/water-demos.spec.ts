import { expect, test } from './fixtures/page-errors.js';

const TEXAS =
	"Texas7k synthetic grid (Texas A&M). Synthetic water network built from public data. Not the operators' model.";
const UAE = "Synthetic network built from public data. Not the operators' model.";

test('the landing lists Texas first, then the UAE, each with its label', async ({ page }) => {
	await page.goto('/water-visible/');
	const demos = page.getByRole('listitem').getByRole('link');
	await expect(demos).toHaveCount(2);
	await expect(demos.nth(0)).toHaveAttribute('href', '/water-visible/texas/');
	await expect(demos.nth(0)).toContainText('Texas');
	await expect(demos.nth(1)).toHaveAttribute('href', '/water-visible/uae/');
	await expect(demos.nth(1)).toContainText('United Arab Emirates');
	await expect(page.getByText(TEXAS, { exact: true })).toHaveCount(1);
	await expect(page.getByText(UAE, { exact: true })).toHaveCount(1);
});

test('the slides show Texas first, then the UAE', async ({ page }) => {
	test.setTimeout(120_000);
	// The slides animate water along the supply lines on every frame. On the test runner's
	// software-rendered map that makes each step take seconds, so the animation is stopped.
	await page.emulateMedia({ reducedMotion: 'reduce' });
	await page.goto('/water-visible/slides/');
	const heading = page.getByRole('heading', { level: 2 });
	const status = page.getByRole('navigation', { name: 'Slides' }).getByRole('status');
	await expect(page.getByRole('button', { name: /^Texas7k/ })).toBeVisible({ timeout: 30_000 });
	await expect(page.getByText(TEXAS, { exact: true })).toHaveCount(1);
	await expect(
		page.getByText('4th Abu Dhabi Water and Energy Majlis, 8 December 2026')
	).toBeVisible();

	// The three Texas cooling choices appear one keypress at a time on slide 5.
	// Check the resulting slide directly instead of reading the heading between keys.
	for (let step = 0; step < 8; step++) await page.keyboard.press('ArrowRight');
	await expect(heading).toHaveText('Air saves water, and costs more');
	await expect(page.getByRole('row', { name: /^Air cooled \$[\d,]+ No water$/ })).toBeVisible();
	await expect(page.getByRole('row')).toHaveCount(4);
	await expect(status).toHaveText(/^7 \/ /);

	// The UAE follows, on its own grid and with its own label.
	await page.keyboard.press('ArrowRight');
	await expect(heading).toContainText('drinking water');
	await expect(status).toHaveText(/^8 \/ /);
	await expect(page.getByRole('button', { name: /^UAE/ })).toBeVisible({ timeout: 30_000 });
	await expect(page.getByText(UAE, { exact: true })).toHaveCount(1);
	await expect(page.getByText(TEXAS, { exact: true })).toHaveCount(0);
	// The UAE keeps its four choices.
	await page.keyboard.press('ArrowRight');
	await expect(heading).toHaveText('Four ways to cool a data center');
	await expect(page.locator('.flows li')).toHaveCount(4);
});
