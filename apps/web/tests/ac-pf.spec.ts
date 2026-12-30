import { calculationControl, runCalculation } from './fixtures/calculation.js';
import { expectMenuRow, openMenu, showNetwork } from './fixtures/chrome.js';
import { readFile } from 'node:fs/promises';
import type { StudyBundle } from '@tellegen/engine';
import { expect, test } from './fixtures/page-errors.js';
import {
	CASE3_COORDS,
	CASE3_PLANNING,
	callTool,
	grantCaseAccess,
	installWebMcpHarness
} from './fixtures/planning-case.js';

test('AC power flow shows voltages, supports equipment inspection, and saves its result', async ({
	page
}, testInfo) => {
	test.setTimeout(120_000);
	await installWebMcpHarness(page);
	await page.route('**/api/compute', (route) => route.fulfill({ json: { enabled: false } }));
	await page.route('**/api/cases', (route) => route.fulfill({ json: [] }));
	await page.goto('/');
	await expect(page.getByRole('button', { name: 'Choose files' })).toBeEnabled();
	await page.locator('input[type="file"][multiple]').setInputFiles([
		{ name: 'case3-coords.csv', mimeType: 'text/csv', buffer: Buffer.from(CASE3_COORDS) },
		{ name: 'case3pf.m', mimeType: 'text/plain', buffer: Buffer.from(CASE3_PLANNING) }
	]);
	await expect(page.locator('.solvecard')).toHaveAttribute('data-calculation', 'dcopf', {
		timeout: 60_000
	});
	const calculation = calculationControl(page);
	await calculation.idle();
	await calculation.offers('acopf', true);
	await runCalculation(page, 'acpf');
	await expect(page.locator('.solvecard')).toHaveAttribute('data-calculation', 'acpf');
	await calculation.idle();
	await expect(page.getByRole('combobox', { name: 'Bus color' })).toHaveValue('voltage');
	await expect(
		page.getByRole('combobox', { name: 'Bus color' }).locator('option[value="price"]')
	).toHaveCount(0);
	await expect(page.locator('dl.stats')).not.toContainText('Operational cost');
	await grantCaseAccess(page);
	const inspected = await callTool(page, 'inspect_case', {});
	expect(inspected).toMatchObject({
		ok: true,
		data: { formulation: 'acpf', solution: { objective: null } }
	});
	if (!inspected.ok) throw new Error('Case inspection failed');
	const caseId = String(inspected.data.case_id);
	const queried = await callTool(page, 'query_network', {
		case_id: caseId,
		element_kind: 'bus',
		sort_by: 'voltage_pu',
		direction: 'asc',
		limit: 3
	});
	expect(queried.ok).toBe(true);
	if (!queried.ok) throw new Error('Voltage query failed');
	const buses = queried.data.elements as Array<{
		legacy_id: number;
		voltage_pu: number;
		price: number | null;
	}>;
	expect(buses).toHaveLength(3);
	expect(buses.every((bus) => bus.price === null)).toBe(true);
	const loadBus = buses.find((bus) => bus.legacy_id === 2)!;
	expect(loadBus.voltage_pu).toBeGreaterThan(0.9);
	expect(loadBus.voltage_pu).toBeLessThan(1);
	for (const bus of buses.filter((bus) => bus.legacy_id !== 2))
		expect(bus.voltage_pu).toBeCloseTo(1, 8);
	await page.getByRole('combobox', { name: 'Bus lookup', exact: true }).fill('2');
	await page.getByRole('combobox', { name: 'Bus lookup', exact: true }).press('Enter');
	const equipment = page.getByRole('region', { name: 'Power-flow equipment results' });
	await expect(equipment).toContainText(`Voltage ${loadBus.voltage_pu.toFixed(4)} pu`);
	await expect(equipment).toContainText('Demand 90 MW');
	await expect(equipment).toContainText(/Voltage angle -?[0-9]+\.[0-9]{2}°/);
	await expect(page.locator('.error')).toHaveCount(0);
	await equipment.scrollIntoViewIfNeeded();
	await page.screenshot({ path: testInfo.outputPath('ac-power-flow.png') });
	await page.setViewportSize({ width: 390, height: 844 });
	await expect(equipment).toBeVisible();
	await page.screenshot({ path: testInfo.outputPath('ac-power-flow-mobile.png') });
	await page.setViewportSize({ width: 1280, height: 800 });
	await page.getByRole('button', { name: 'Saved studies', exact: true }).click();
	await page.getByLabel('Study name').fill('Three-bus power flow');
	await page.getByRole('button', { name: 'Save study', exact: true }).click();
	await expect(
		page.getByRole('heading', { name: 'Three-bus power flow', exact: true })
	).toBeVisible();
	await page.getByRole('button', { name: 'Show on map', exact: true }).click();
	// The saved result's details are in the Network panel, behind the Studies tab.
	await showNetwork(page);
	await expect(page.getByRole('region', { name: 'Saved network details' })).toBeVisible();
	await grantCaseAccess(page);
	const saved = await callTool(page, 'query_network', {
		case_id: caseId,
		element_kind: 'bus',
		sort_by: 'voltage_pu',
		direction: 'asc',
		limit: 3
	});
	if (!saved.ok)
		throw new Error(`Saved voltage query failed: ${saved.error.code}: ${saved.error.message}`);
	expect(saved).toMatchObject({ ok: true, data: { formulation: 'acpf' } });
	expect(saved.data.state_id).toBeTruthy();
	expect(
		(saved.data.elements as typeof buses).map((bus) => [bus.legacy_id, bus.voltage_pu, bus.price])
	).toEqual(buses.map((bus) => [bus.legacy_id, bus.voltage_pu, bus.price]));
	await page.getByRole('button', { name: 'Return to live case', exact: true }).click();
	await runCalculation(page, 'dcopf');
	await calculation.idle();
	await expect(
		page.getByRole('combobox', { name: 'Bus color' }).locator('option[value="price"]')
	).toHaveText('Price');
	await expect(page.locator('.solvecard')).toHaveAttribute('data-calculation', 'dcopf');
	await expect(page.locator('.error')).toHaveCount(0);
	// Reopen the AC state over DC OPF. The saved view offers its own calculation's
	// mathematical note, never the live one's, and no command that would solve the
	// live case.
	await expectMenuRow(page, 'Calculation', 'Learn more', 'menuitemcheckbox');
	await page.getByRole('button', { name: 'Saved studies', exact: true }).click();
	await page.getByRole('button', { name: 'Show on map', exact: true }).click();
	await expect(page.locator('header .case-detail')).toHaveText('Saved study');
	await showNetwork(page);
	await expect(page.getByRole('region', { name: 'Saved network details' })).toContainText(
		'AC power flow'
	);
	const learnMore = page.locator('[data-tour="learn-more"]');
	await expect(learnMore).toHaveCount(1);
	const menu = await openMenu(page, 'Calculation');
	await expect(menu.getByRole('menuitemcheckbox', { name: 'Learn more' })).toHaveCount(1);
	await expect(menu.getByRole('menuitemradio')).toHaveCount(0);
	await page.keyboard.press('Escape');
	await expect(menu).toHaveCount(0);
	await page.keyboard.press('ControlOrMeta+k');
	const palette = page.getByRole('dialog', { name: 'Command palette' });
	await palette.getByRole('combobox').fill('math');
	await expect(palette.getByRole('option', { name: /Learn more/ })).toHaveCount(1);
	await palette.getByRole('combobox').fill('Run DC');
	await expect(palette.getByRole('option', { name: /Run DC/ })).toHaveCount(0);
	await page.keyboard.press('Escape');
	await learnMore.click();
	const note = page.getByRole('complementary', { name: 'Learn more', exact: true });
	await expect(note.getByRole('heading', { name: 'AC power flow', exact: true })).toBeVisible();
	await expect(note.getByRole('heading', { name: /DC optimal power flow/ })).toHaveCount(0);
	await learnMore.click();
	await expect(learnMore).toHaveAttribute('aria-expanded', 'false');
	await page.getByRole('button', { name: 'Return to live case', exact: true }).click();
	await expectMenuRow(page, 'Calculation', 'Learn more', 'menuitemcheckbox');
	await page.getByRole('button', { name: 'Saved studies', exact: true }).click();
	const download = page.waitForEvent('download');
	await page.getByRole('button', { name: 'Export', exact: true }).click();
	const bundle: StudyBundle = JSON.parse(await readFile((await (await download).path())!, 'utf8'));
	const state = bundle.document.states[bundle.document.inspected_state!];
	await page.locator('input[type="file"][multiple]').setInputFiles({
		name: 'declared-ac-pf.pio.json',
		mimeType: 'application/json',
		buffer: Buffer.from(bundle.artifacts[state.input].text)
	});
	await showNetwork(page);
	await calculation.is('acpf');
	await calculation.idle();
	await expect(page.locator('.solvecard')).toHaveAttribute('data-calculation', 'acpf');
	await expect(page.getByRole('combobox', { name: 'Bus color' })).toHaveValue('voltage');
	await grantCaseAccess(page);
	const dropped = await callTool(page, 'inspect_case', {});
	expect(dropped).toMatchObject({
		ok: true,
		data: { formulation: 'acpf', available_formulations: ['acpf'], solution: { objective: null } }
	});
	await calculation.offers('dcopf', false);
	await expect(page.locator('.error')).toHaveCount(0);
});

test('a rejected AC power flow stops the solving indicator and can recover with DC OPF', async ({
	page
}) => {
	await page.route('**/api/compute', (route) => route.fulfill({ json: { enabled: false } }));
	await page.route('**/api/cases', (route) => route.fulfill({ json: [] }));
	await page.goto('/');
	await expect(page.getByRole('button', { name: 'Choose files' })).toBeEnabled();
	// A reactive demand no AC operating point can carry, so the AC power flow
	// does not converge, while DC OPF ignores reactive power and still solves.
	const reactiveOverload = CASE3_PLANNING.replace(
		'2 1 90 30 0 0 1 1 0 230',
		'2 1 90 3000 0 0 1 1 0 230'
	);
	await page.locator('input[type="file"][multiple]').setInputFiles([
		{ name: 'case3-coords.csv', mimeType: 'text/csv', buffer: Buffer.from(CASE3_COORDS) },
		{ name: 'reactive-overload.m', mimeType: 'text/plain', buffer: Buffer.from(reactiveOverload) }
	]);
	await expect(page.locator('.solvecard')).toHaveAttribute('data-calculation', 'dcopf', {
		timeout: 60_000
	});
	const calculation = calculationControl(page);
	await calculation.idle();
	const network = page.getByRole('complementary', { name: 'Network', exact: true });
	for (let attempt = 0; attempt < 2; attempt++) {
		await runCalculation(page, 'acpf');
		// The failure says so, and the DC OPF result stays on screen and in the select.
		await expect(page.getByTestId('notification-toast')).toContainText('Did not converge');
		await calculation.idle();
		await calculation.is('dcopf');
		await expect(page.locator('.solvecard')).toHaveAttribute('data-calculation', 'dcopf');
		// The status line blames the calculation that failed, not the one on screen.
		await expect(network.locator('.solvecard .verdict')).toHaveText(
			'AC power flow did not converge'
		);
		await expect(network).not.toContainText('Solving…');
		await expect(network).not.toContainText('No result');
		await page.getByRole('button', { name: 'Dismiss notification' }).click();
	}
});
