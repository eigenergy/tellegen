import { expect, test } from './fixtures/page-errors.js';
import { percent } from '../src/lib/contingency/study.js';

test('finite loading multiples remain readable as percentages', async ({ page }) => {
	expect(await page.evaluate(percent, null)).toBe('—');
	expect(await page.evaluate(percent, 1)).toBe('100%');
	for (const value of [1e305, 1e307, Number.MAX_VALUE]) {
		const text = await page.evaluate(percent, value);
		expect(text).not.toMatch(/∞|Infinity|—/);
		expect(text.length).toBeLessThan(24);
	}
});
