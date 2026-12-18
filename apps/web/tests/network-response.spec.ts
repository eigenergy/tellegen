import { expect, test } from './fixtures/page-errors.js';
import { CASE3_COORDS, CASE3_PLANNING } from './fixtures/planning-case.js';

function source(name: string, text: string) {
	return { name, mimeType: 'text/plain', buffer: Buffer.from(text) };
}

test.beforeEach(async ({ page }) => {
	await page.context().route(/^https?:\/\/(?!127\.0\.0\.1:)/, (r) => r.abort());
	await page.route('**/api/compute', (r) => r.fulfill({ json: { enabled: false } }));
	await page.route('**/api/cases', (r) => r.fulfill({ json: [] }));
	await page.goto('/');
	await expect(page.getByRole('button', { name: 'Choose files' })).toBeEnabled();
	await page
		.locator('header input[type=file]')
		.setInputFiles([source('triangle.csv', CASE3_COORDS), source('triangle.m', CASE3_PLANNING)]);
	await expect(page.locator('.solvecard')).toHaveAttribute('data-calculation', 'dcopf', {
		timeout: 60_000
	});
});

test('a selected bus names the buses that supply each megawatt added there', async ({ page }) => {
	const lookup = page.locator('#bus-lookup-input');
	await lookup.fill('2');
	await lookup.press('Enter');
	const trace = page.getByTestId('response-trace');
	await expect(trace).toBeVisible({ timeout: 30_000 });
	await expect(trace.getByRole('heading')).toHaveText('Each MW added here');
	await expect(trace.getByText('Linear estimate')).toBeVisible();
	// The triangle's two generators share the megawatt between them.
	await expect(trace.getByRole('row', { name: /^Bus [13]\b/ })).toHaveCount(2);

	// A drag restates the reading in megawatts without solving.
	const slider = page.getByLabel('Demand delta at selected bus');
	await slider.evaluate((el) => {
		const input = el as HTMLInputElement;
		input.value = input.max;
		input.dispatchEvent(new Event('input', { bubbles: true }));
	});
	await expect(trace.getByRole('heading')).toHaveText(/^\+[\d.]+ MW here$/);
	await expect(page.getByRole('button', { name: 'Reset demand' })).toHaveCount(0);
	await slider.evaluate((el) => {
		const input = el as HTMLInputElement;
		input.value = '0';
		input.dispatchEvent(new Event('input', { bubbles: true }));
	});
	await expect(trace.getByRole('heading')).toHaveText('Each MW added here');
});

test('a contingency is drawn on the map while its readings are open', async ({ page }) => {
	await page.getByRole('button', { name: 'N−1 analysis', exact: true }).click();
	const ui = page.getByRole('region', { name: 'Contingency analysis' });
	await ui.getByRole('button', { name: 'Run DC screen' }).click();
	await expect(ui.getByText('All contingencies were solved.')).toBeVisible();
	await ui.getByRole('combobox', { name: 'Show', exact: true }).selectOption('violations');
	await ui.locator('button.event').first().click();
	await expect(ui.getByText(/Base case → post-contingency/)).toBeVisible();
	const key = ui.getByRole('list', { name: 'Map key' });
	await expect(key).toContainText('Out of service');
	await expect(key).toContainText('Over its rating');
});
