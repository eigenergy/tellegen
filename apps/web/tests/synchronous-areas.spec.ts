import { expect, test } from '@playwright/test';
const port = Number(process.env.TELLEGEN_MC_PREVIEW_PORT ?? 4174);
test('generated modules retain planning data outside the network panel', async ({ page }) => {
	test.setTimeout(120_000);
	await page.goto(`http://127.0.0.1:${port}/synchronous-areas.html`);
	await page.getByRole('button', { name: 'Generate USA fixture' }).click();
	await expect(page.getByTestId('generation-status')).toHaveText('Generated', { timeout: 90_000 });
	await page.getByText('Case details', { exact: true }).click();
	await expect(page.getByTestId('planning-summary')).toHaveText('3 areas, 2 links');
	await expect(page.getByRole('region', { name: 'Synchronous areas' })).toHaveCount(0);
	await expect(page.getByText(/Planned HVDC links|Area basis|planned transfer/)).toHaveCount(0);
});
