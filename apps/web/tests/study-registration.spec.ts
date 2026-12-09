import { expect, test } from './fixtures/page-errors.js';
import { installWebMcpHarness } from './fixtures/planning-case.js';

test('registers the Study draft without advertising server-supplied solution fields', async ({
	page
}) => {
	await installWebMcpHarness(page, null, { pageToolCalls: true });
	await page.route('**/api/compute', (route) => route.fulfill({ json: { enabled: false } }));
	await page.route('**/api/cases', (route) => route.fulfill({ json: [] }));
	await page.goto('/');
	await expect(page.locator('html')).toHaveAttribute('data-webmcp', 'ready');
	const schema = await page.evaluate(async () => {
		const context = (
			document as unknown as {
				modelContext: {
					getTools(): Promise<{ name: string; inputSchema: Record<string, unknown> }[]>;
				};
			}
		).modelContext;
		return (await context.getTools()).find((tool) => tool.name === 'create_study')!.inputSchema;
	});
	expect(schema).toHaveProperty('$defs.StudyDraft.properties.title');
	expect(schema).toHaveProperty('properties.goal.$ref', '#/$defs/StudyDraft');
	expect(schema).not.toHaveProperty('$defs.SolveResponse');
	expect(schema).not.toHaveProperty('$defs.StudyDraft.properties.solution');
	expect(Buffer.byteLength(JSON.stringify(schema))).toBeLessThan(8500);
});
