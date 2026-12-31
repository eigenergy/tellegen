import { expect, test } from './fixtures/page-errors.js';
import { mockDataRoutes } from './fixtures/backend-case.js';
import { chooseMenu } from './fixtures/chrome.js';

test('Learn more explains the UAE model and links each symbol to its meaning', async ({ page }) => {
	await page.goto('/water-visible/uae/');
	const water = page.getByRole('complementary', { name: 'Water', exact: true });
	// The control shows once the case is open. The panel keeps solving a day of the grid
	// for each cooling choice meanwhile; the note does not wait for it.
	const control = water.locator('[data-tour="learn-more"]');
	await expect(control).toBeVisible();
	await control.click();

	const learn = page.getByRole('complementary', { name: 'Learn more', exact: true });
	await expect(
		learn.getByRole('heading', { name: 'Power and water for a data center' })
	).toBeVisible();
	await expect(learn.getByRole('heading', { name: 'Cooling water' })).toBeVisible();
	await expect(learn.getByRole('heading', { name: 'Desalination and pumping' })).toBeVisible();
	await expect(learn.locator('.equation [data-sym="ei"]')).toHaveCount(3);

	// Pointing at a symbol in an equation marks it everywhere and says what it is.
	const equations = learn.locator('.equation');
	await equations.locator('[data-sym="P"]').first().hover();
	const tooltip = learn.getByRole('tooltip');
	await expect(tooltip).toContainText('Computing load of the data center');
	await expect(tooltip).toContainText('MW');
	// A symbol near the right edge used to make the tooltip grow each frame.
	await expect
		.poll(() =>
			tooltip.evaluate((element) => {
				const note = element.closest('article')!.getBoundingClientRect();
				const tip = element.getBoundingClientRect();
				return Math.min(tip.left - note.left, note.right - tip.right);
			})
		)
		.toBeGreaterThanOrEqual(11);
	expect(await learn.locator('[data-sym="P"][data-active]').count()).toBeGreaterThan(3);

	// A tap holds it; Escape lets it go.
	await equations.locator('[data-sym="EW"]').first().click();
	await page.mouse.move(0, 0);
	await expect(tooltip).toContainText('Electricity to make the cooling water');
	await page.keyboard.press('Escape');
	await expect(tooltip).toHaveCount(0);

	// The keyboard reaches the same symbols through the text and the list.
	const ref = learn.locator('.ref[data-sym="W"]').first();
	await ref.focus();
	await expect(tooltip).toContainText('Cooling water used');
	await expect(equations.locator('[data-sym="W"][data-active]').first()).toBeVisible();

	// No math script: the equations arrive as HTML, and their fonts from this site.
	expect(
		await page.evaluate(() =>
			performance
				.getEntriesByType('resource')
				.filter((entry) => /KaTeX_/.test(entry.name))
				.every((entry) => new URL(entry.name).origin === location.origin)
		)
	).toBe(true);
});

test('the Learn more control follows the calculation on the main page', async ({ page }) => {
	await mockDataRoutes(page);
	await page.goto('/?case=case1');
	// The Calculation menu opens the note for the calculation on screen.
	await chooseMenu(page, 'Calculation', 'Learn more', 'menuitemcheckbox');
	const learn = page.getByRole('complementary', { name: 'Learn more', exact: true });
	await expect(
		learn.getByRole('heading', { name: 'DC optimal power flow and prices' })
	).toBeVisible();
	await expect(learn.getByRole('heading', { name: 'How the solution moves' })).toBeVisible();

	// Pointing at a symbol marks it everywhere and says what it is; Escape lets go.
	const equations = learn.locator('.equation');
	await equations.locator('[data-sym="lambda"]').first().click();
	const tooltip = learn.getByRole('tooltip');
	await expect(tooltip).toContainText('Price at bus i');
	expect(await learn.locator('[data-sym="lambda"][data-active]').count()).toBeGreaterThan(2);
	await page.keyboard.press('Escape');
	await expect(tooltip).toHaveCount(0);
	// The keyboard reaches the same symbols through the list. Each is named by the symbol it
	// shows, then its meaning, since the typeset symbol inside the button does not name it.
	const demand = learn
		.locator('.terms')
		.getByRole('button', { name: 'di: Demand at bus i, MW', exact: true });
	await demand.focus();
	await expect(equations.locator('[data-sym="d"][data-active]').first()).toBeVisible();
	await expect(
		learn.getByRole('button', { name: 'λi: Price at bus i, $/MWh', exact: true }).first()
	).toBeVisible();
	// A wide equation scrolls inside its box, so the keyboard can focus it.
	const first = learn.getByRole('group', { name: 'Equation 1', exact: true });
	await first.focus();
	await expect(first).toBeFocused();

	// The equations arrive as HTML, and their fonts from this site.
	expect(
		await page.evaluate(() =>
			performance
				.getEntriesByType('resource')
				.filter((entry) => /KaTeX_/.test(entry.name))
				.every((entry) => new URL(entry.name).origin === location.origin)
		)
	).toBe(true);

	// The palette offers it too.
	await page.keyboard.press('ControlOrMeta+k');
	await page.getByRole('dialog', { name: 'Command palette' }).getByRole('combobox').fill('math');
	await expect(page.getByRole('option', { name: /Learn more: the mathematics/ })).toBeVisible();
});
