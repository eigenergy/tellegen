import { readFile } from 'node:fs/promises';
import { expect, type Page } from '@playwright/test';
import type { StudyBundle } from '@tellegen/engine';

/** Read the portable output through the same control as a user, across storage versions. */
export async function exportStudy(page: Page, id?: string): Promise<StudyBundle> {
	const panel = page.locator('[data-panel=studies]');
	if (!(await panel.isVisible()))
		await page.getByRole('button', { name: 'Saved analyses', exact: true }).click();
	const picker = panel.getByRole('combobox', { name: 'Saved analysis', exact: true });
	if (id && (await picker.inputValue()) !== `study:${id}`) await picker.selectOption(`study:${id}`);
	await expect(picker).not.toHaveValue('');
	const pending = page.waitForEvent('download');
	await panel.getByRole('button', { name: 'Export', exact: true }).click();
	return JSON.parse(await readFile((await (await pending).path())!, 'utf8'));
}
