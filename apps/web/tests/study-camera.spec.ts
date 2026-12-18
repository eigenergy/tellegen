import { exportStudy } from './fixtures/export-study.js';
import { expect, test } from './fixtures/page-errors.js';
import { CASE3_COORDS, CASE3_PLANNING } from './fixtures/planning-case.js';

test('an immediate save captures the imported network’s map view', async ({ page }) => {
	// Saving can precede the end of the initial camera animation.
	await page.emulateMedia({ reducedMotion: 'no-preference' });
	await page.addInitScript(() => localStorage.setItem('tellegen.externalMaps.disabled', '1'));
	await page.route('**/api/cases', (route) => route.fulfill({ json: [] }));
	await page.route('**/api/compute', (route) => route.fulfill({ json: { enabled: false } }));
	const button = (name: string) => page.getByRole('button', { name, exact: true });
	await page.goto('/');
	await expect(button('Choose files')).toBeEnabled();
	await page.locator('header input[type=file]').setInputFiles([
		{ name: 'triangle.csv', mimeType: 'text/csv', buffer: Buffer.from(CASE3_COORDS) },
		{ name: 'triangle.m', mimeType: 'text/plain', buffer: Buffer.from(CASE3_PLANNING) }
	]);
	await expect(page.locator('.solvecard')).toHaveAttribute('data-calculation', 'dcopf');

	async function save(title: string) {
		await page.getByLabel('Study name', { exact: true }).fill(title);
		await button('Save study').click();
		await expect(page.getByRole('heading', { name: title, exact: true })).toBeVisible();
		return (await exportStudy(page)).document;
	}

	await button('Saved studies').click();
	const first = await save('First view');
	// The three buses span 0.2 degrees of longitude around 81° W, 34° N.
	expect(first.display?.camera?.center).toEqual([expect.closeTo(-81, 0), expect.closeTo(34, 0)]);
	expect(first.display?.camera?.zoom).toBeGreaterThan(10);

	await button('New study').click();
	const second = await save('Same view');
	expect(second.id).not.toBe(first.id);
	expect(second.display?.camera).toEqual(first.display?.camera);
});
