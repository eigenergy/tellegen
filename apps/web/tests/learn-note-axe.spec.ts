import AxeBuilder from '@axe-core/playwright';
import type { Page } from '@playwright/test';
import { expect, test } from './fixtures/page-errors.js';

const fixtureUrl = `http://127.0.0.1:${
	process.env.TELLEGEN_MC_PREVIEW_PORT ?? Number(process.env.TELLEGEN_PREVIEW_PORT ?? 4173) + 1
}`;

/** Every axe rule over the note, with label-content-name-mismatch on: it is off by default,
 * and it fails a symbol button whose name leaves out the text the button shows. */
async function violations(page: Page, note: string, theme = 'light') {
	await page.goto(`${fixtureUrl}/learn-note.html?note=${note}&theme=${theme}`);
	await expect(page.locator('.learn h2')).toBeVisible();
	const results = await new AxeBuilder({ page })
		.include('.learn')
		.options({ rules: { 'label-content-name-mismatch': { enabled: true } } })
		.analyze();
	return results.violations.map((violation) => ({
		rule: violation.id,
		nodes: violation.nodes.map((node) => node.html)
	}));
}

// The synthesis note has the most symbols with subscripts.
for (const theme of ['light', 'dark']) {
	test(`the synthesis note passes axe in the ${theme} theme`, async ({ page }) => {
		expect(await violations(page, 'synth', theme)).toEqual([]);
		// Its symbol buttons are named by what they show, then the glossary.
		await expect(
			page
				.locator('.terms')
				.getByRole('button', { name: 'Ec: Yearly electricity demand of country c, TWh' })
		).toBeVisible();
	});
}

for (const note of ['dcopf', 'acpf', 'socwr', 'acopf']) {
	test(`the ${note} note passes axe`, async ({ page }) => {
		expect(await violations(page, note)).toEqual([]);
	});
}
