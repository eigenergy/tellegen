import type { Page } from '@playwright/test';
import { expect } from '@playwright/test';
import { compactLayout, openMenu } from './chrome.js';

type Wait = { timeout?: number };

/** The open case's calculation, as a reader finds it: the header's Calculation
 * menu and the calculation named beside the case on a desktop layout, and the
 * Network panel's select on a phone. */
export class CalculationControl {
	constructor(private page: Page) {}

	private get select() {
		return this.page.locator('#formulation-select');
	}
	private get state() {
		return this.page.locator('#calculation-state');
	}

	/** The case is loaded and no calculation is running. */
	async idle(options?: Wait) {
		if (compactLayout(this.page)) await expect(this.select).toBeEnabled(options);
		else await expect(this.state).toHaveAttribute('aria-busy', 'false', options);
	}

	/** The calculation on screen, or the one that is running, is `id`. */
	async is(id: string, options?: Wait) {
		if (compactLayout(this.page)) await expect(this.select).toHaveValue(id, options);
		else await expect(this.state).toHaveAttribute('data-calculation', id, options);
	}

	/** The calculation is named `label`. */
	async named(label: string, options?: Wait) {
		if (compactLayout(this.page))
			await expect(this.select.locator('option:checked')).toHaveText(label, options);
		else await expect(this.state.locator('.calculation-name')).toHaveText(label, options);
	}

	/** With no calculation running, the case offers `id`, or does not. */
	async offers(id: string, offered: boolean, options?: Wait) {
		if (compactLayout(this.page)) {
			await expect(this.select.locator(`option[value="${id}"]`)).toHaveJSProperty(
				'disabled',
				!offered,
				options
			);
			return;
		}
		await this.idle(options);
		const menu = await openMenu(this.page, 'Calculation');
		const row = menu.locator(`[role="menuitemradio"][data-id="${id}"]`);
		if (offered) await expect(row).not.toHaveAttribute('aria-disabled', 'true', options);
		else await expect(row).toHaveAttribute('aria-disabled', 'true', options);
		await this.page.keyboard.press('Escape');
		await expect(menu).toHaveCount(0);
	}

	/** Choose a calculation, which runs it. */
	async run(id: string) {
		await this.idle();
		if (compactLayout(this.page)) {
			await this.select.selectOption(id);
			return;
		}
		const menu = await openMenu(this.page, 'Calculation');
		const row = menu.locator(`[role="menuitemradio"][data-id="${id}"]`);
		await expect(row).not.toHaveAttribute('aria-disabled', 'true');
		await row.click();
	}
}

export const calculationControl = (page: Page) => new CalculationControl(page);

/** Choose a calculation. Choosing one runs it; none can be chosen while it solves. */
export async function runCalculation(page: Page, formulation: string) {
	await calculationControl(page).run(formulation);
}
