import { expect, test } from './fixtures/page-errors.js';
import { chooseMenu } from './fixtures/chrome.js';

// The changelog is reached from the Help menu, and its back link returns to the map.
test("Help > What's new opens the changelog, and Back to the map returns", async ({ page }) => {
	await page.route('**/api/cases', (route) => route.fulfill({ json: [] }));
	await page.goto('/');
	await expect(page.getByRole('button', { name: 'Choose files' })).toBeEnabled();
	await chooseMenu(page, 'Help', "What's new");
	await expect(page).toHaveURL(/\/changelog\/?$/);
	await expect(
		page.getByRole('heading', { level: 1, name: "What's new in Tellegen" })
	).toBeVisible();
	await page.getByRole('link', { name: 'Back to the map', exact: true }).click();
	await expect(page).toHaveURL(/\/$/);
	await expect(page.getByRole('button', { name: 'Choose files' })).toBeEnabled();
});
