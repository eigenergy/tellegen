import { expect, test } from './fixtures/page-errors.js';
import {
	callTool,
	congestCase,
	grantCaseAccess,
	installWebMcpHarness
} from './fixtures/planning-case.js';

test('the interactive water example registers the same Agent panel and status', async ({
	page
}) => {
	await installWebMcpHarness(page);
	await page.goto('/water-visible/uae/');
	await expect(page.locator('html')).toHaveAttribute('data-webmcp', 'ready');
	await expect(page.getByRole('toolbar', { name: 'Map actions' })).toBeVisible();
	expect((await callTool(page, 'list_cases', {})).ok).toBe(true);
	await page.locator('header').getByTestId('agent-ribbon').click();
	await expect(page.locator('[data-webmcp-activity="open"]')).toBeVisible();
});

test('agent activity leaves the saved study, scales and case controls usable', async ({ page }) => {
	await page.setViewportSize({ width: 1280, height: 720 });
	await installWebMcpHarness(page);
	const { caseId } = await congestCase(page);
	const button = (name: string) => page.getByRole('button', { name, exact: true });
	await button('Saved studies').click();
	await page.getByLabel('Study name', { exact: true }).fill('Evening peak');
	await button('Save study').click();
	await expect(page.getByRole('heading', { name: 'Evening peak', exact: true })).toBeVisible();
	await grantCaseAccess(page);
	const scales = page.getByRole('complementary', { name: 'Map scales' });
	const color = scales.getByRole('combobox', { name: 'Bus color' });
	await expect(color).toBeVisible();
	const header = page.locator('header').filter({ has: button('Tellegen home') });
	const activity = header.getByTestId('agent-ribbon');
	const query = async () => {
		const result = await callTool(page, 'query_network', {
			case_id: caseId,
			element_kind: 'branch',
			sort_by: 'loading',
			limit: 2
		});
		expect(result.ok, JSON.stringify(result)).toBe(true);
		await expect(activity).toHaveAccessibleName(/Query network elements.*2 of 3 lines/);
		const bounds = (await activity.boundingBox())!;
		const bar = (await header.boundingBox())!;
		expect(bounds.y).toBeGreaterThanOrEqual(bar.y);
		expect(bounds.y + bounds.height).toBeLessThanOrEqual(bar.y + bar.height);
		expect(bounds.x).toBeGreaterThanOrEqual(0);
		expect(bounds.x + bounds.width).toBeLessThanOrEqual(page.viewportSize()!.width);
		const other = await header.locator('.case-button, .workbar, .tools').evaluateAll((nodes) =>
			nodes
				.map((node) => node.getBoundingClientRect())
				.filter((r) => r.width)
				.map((r) => [r.left, r.right])
		);
		for (const [left, right] of other) {
			expect(right <= bounds.x || left >= bounds.x + bounds.width).toBe(true);
			expect(right).toBeLessThanOrEqual(page.viewportSize()!.width);
		}
	};
	await query();
	await color.selectOption('angle');
	await expect(scales).toContainText('Voltage angle (rad)');
	await expect(activity).toBeVisible();
	for (const width of [961, 390, 320]) {
		await page.setViewportSize({ width, height: width === 320 ? 568 : 780 });
		await query();
	}
	// Even in the narrowest header, restoring the panels must not push
	// the case switcher, the status, or the menu off the screen.
	await page.keyboard.press('ControlOrMeta+k');
	const dialog = page.getByRole('dialog', { name: 'Command palette' });
	await dialog.getByRole('combobox').fill('hide panels');
	await page.keyboard.press('Enter');
	await expect(button('Show panels')).toBeVisible();
	await query();
	await expect(header.locator('.case-name')).toBeVisible();
	await activity.focus();
	await page.keyboard.press('Enter');
	await expect(page.locator('[data-webmcp-activity="open"]')).toBeVisible();
	await expect(button('Activity')).toBeFocused();
});
