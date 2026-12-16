import type { Page } from '@playwright/test';
import { expect, test } from './fixtures/page-errors.js';
import { CASE3_PLANNING, callTool, installWebMcpHarness } from './fixtures/planning-case.js';

const con = `CONTINGENCY 'do_not_echo'
OPEN BRANCH FROM BUS 1 TO BUS 2
END
CONTINGENCY 'missing'
OPEN BRANCH FROM BUS 1 TO BUS 999
END
CONTINGENCY 'do_not_echo'
OPEN BRANCH FROM BUS 1 TO BUS 2
END
END`;

const denied = {
	ok: false,
	error: { code: 'APPROVAL_REQUIRED', message: 'Host approval is required for this call.' }
};

async function inspect(page: Page) {
	const result = await callTool(page, 'inspect_case', {});
	if (!result.ok) throw Error(result.error.message);
	return result.data;
}

test('attached files require a fresh grant and an explicit revision even on an example', async ({
	page
}) => {
	await page.context().route(/^https?:\/\/(?!127\.0\.0\.1:)/, (route) => route.abort());
	await installWebMcpHarness(page);
	const port =
		process.env.TELLEGEN_MC_PREVIEW_PORT ?? Number(process.env.TELLEGEN_PREVIEW_PORT ?? 4173) + 1;
	await page.goto(`http://127.0.0.1:${port}/contingency.html`);
	await page.evaluate((text) => window.openExample(text), CASE3_PLANNING);
	const example = await inspect(page);
	expect(example.active).toBe(true);
	expect(example).not.toHaveProperty('deck_revision');
	const input = { case_id: example.case_id, expected_revision: example.revision, mode: 'dc' };
	const attach = (text: string | null) => page.evaluate((x) => window.attachStudy(x), text);
	const grant = () => page.getByRole('button', { name: 'Grant read' }).click();
	await attach(con);
	expect(await callTool(page, 'inspect_case', {})).toEqual(denied);
	expect(await callTool(page, 'screen_contingencies', input)).toEqual(denied);
	await grant();
	const request = { ...input, deck_revision: (await inspect(page)).deck_revision };
	expect(request.deck_revision).toEqual(expect.any(String));
	expect(await callTool(page, 'screen_contingencies', input)).toMatchObject({
		ok: true,
		data: { scope: 'sweep', deck_revision: null }
	});
	const result = await callTool(page, 'screen_contingencies', {
		...request,
		start: 1,
		length: 2,
		rank_by: 'violations'
	});
	expect(result).toMatchObject({
		ok: true,
		data: {
			scope: 'list',
			rows: [
				{ case: 2, violations: 1 },
				{ case: 1, violations: 0 }
			]
		}
	});
	expect(JSON.stringify(result)).not.toContain('do_not_echo');
	const detail = await callTool(page, 'inspect_contingency', { ...request, case: 2, verify: true });
	expect(detail).toMatchObject({ ok: true, data: { case: 2, verification: { compared: true } } });
	expect(JSON.stringify(detail)).not.toContain('do_not_echo');

	const interrupted = await page.evaluate(
		({ request, con }) => {
			const host = (
				window as unknown as {
					__tellegenWebMcpTest: { execute(name: string, args: object): Promise<unknown> };
				}
			).__tellegenWebMcpTest;
			const pending = host.execute('screen_contingencies', request);
			window.attachStudy(con);
			return pending;
		},
		{ request, con }
	);
	expect(interrupted).toEqual(denied);
	expect(await callTool(page, 'inspect_case', {})).toEqual(denied);
	await grant();
	const replacement = await inspect(page);
	expect(replacement.revision).toEqual(example.revision);
	expect(replacement.deck_revision).not.toEqual(request.deck_revision);
	expect(await callTool(page, 'screen_contingencies', request)).toMatchObject({
		ok: false,
		error: { code: 'STALE_REVISION' }
	});
	await attach("CONTINGENCY 'do_not_echo'\nINVALID PRIVATE_INPUT\nEND\nEND");
	await grant();
	const invalid = await callTool(page, 'screen_contingencies', {
		...input,
		deck_revision: (await inspect(page)).deck_revision
	});
	expect(JSON.stringify(invalid)).not.toMatch(/do_not_echo|PRIVATE_INPUT/);
	await attach(null);
	expect(await inspect(page)).not.toHaveProperty('deck_revision');
	await page.evaluate(() => {
		Object.defineProperty(window, 'Worker', { value: undefined });
	});
	expect(await callTool(page, 'screen_contingencies', input)).toMatchObject({
		ok: false,
		error: { code: 'FORMULATION_UNAVAILABLE' }
	});
});
