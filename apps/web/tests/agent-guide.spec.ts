import { stubCredit } from './fixtures/basemap.js';
import { expect, test } from './fixtures/page-errors.js';
import { congestCase, installWebMcpHarness, callTool } from './fixtures/planning-case.js';

test('first-visit introduction dismisses persistently and agent help stays available', async ({
	page
}) => {
	await installWebMcpHarness(page);
	await page.route('**/api/cases', (route) => route.fulfill({ json: [] }));
	await page.goto('/');
	await expect(page.getByRole('complementary', { name: 'About AI agents' })).toBeVisible();
	await page.getByRole('button', { name: 'Dismiss introduction' }).click();
	await page.reload();
	await expect(page.getByRole('complementary', { name: 'About AI agents' })).toHaveCount(0);
	await page.getByRole('button', { name: 'Agent', exact: true }).click();
	await expect(page.getByRole('region', { name: 'Use Tellegen with an agent' })).toBeVisible();
	await expect(page.getByText('Try the four-wire feeder', { exact: true })).toBeVisible();
	const status = page.getByTestId('webmcp-status');
	await expect(status).toContainText('Tools ready');
	await expect(page.getByText(/[1-9]\d* tools in this tab/)).toBeVisible();
	await page.reload();
	await expect(page.getByRole('complementary', { name: 'About AI agents' })).toHaveCount(0);
});

test('default docks keep Studies, Agent, solver and map controls separate', async ({
	page
}, testInfo) => {
	await installWebMcpHarness(page);
	await stubCredit(page);
	await congestCase(page);
	for (let i = 0; i < 12; i++) await callTool(page, 'inspect_case', {});
	await page.getByRole('button', { name: 'Agent', exact: true }).click();
	await page.getByRole('button', { name: 'Saved studies', exact: true }).click();
	for (const viewport of [
		{ width: 1380, height: 1042 },
		{ width: 390, height: 844 }
	]) {
		await page.setViewportSize(viewport);
		if (viewport.width < 960)
			await page.getByRole('button', { name: 'Agent', exact: true }).click();
		const panels = await page
			.locator('[data-panel]:visible')
			.evaluateAll((elements) =>
				elements.map((element) => element.getBoundingClientRect().toJSON())
			);
		for (let i = 0; i < panels.length; i++)
			for (let j = i + 1; j < panels.length; j++) {
				const a = panels[i],
					b = panels[j];
				expect(
					a.right <= b.left || b.right <= a.left || a.bottom <= b.top || b.bottom <= a.top
				).toBe(true);
			}
		await expect(page.locator('.maplibregl-ctrl-attrib')).toContainText('OpenStreetMap');
		const tiles = page.getByRole('button', { name: 'Map tiles', exact: true });
		const zoom = page.getByRole('button', { name: 'Zoom in', exact: true });
		await expect(tiles).toBeInViewport({ ratio: 1 });
		await tiles.click({ trial: true });
		const t = (await tiles.boundingBox())!;
		for (const panel of panels)
			expect(
				t.x >= panel.right ||
					t.x + t.width <= panel.left ||
					t.y + t.height <= panel.top ||
					t.y >= panel.bottom
			).toBe(true);
		if (viewport.width < 960) {
			await expect(zoom).toBeHidden();
		} else {
			await expect(zoom).toBeVisible();
			const z = (await zoom.boundingBox())!;
			expect(viewport.height - z.y).toBeLessThan(90);
			for (const panel of panels)
				expect(z.x >= panel.right || z.x + z.width <= panel.left || z.y >= panel.bottom).toBe(true);
			await zoom.click();
		}
		await page.screenshot({
			path: testInfo.outputPath(`panels-${viewport.width}x${viewport.height}.png`)
		});
	}
});
