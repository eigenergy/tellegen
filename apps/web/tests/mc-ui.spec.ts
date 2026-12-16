import { readFile } from 'node:fs/promises';
import { expect, test } from './fixtures/page-errors.js';
import {
	installWebMcpHarness,
	callTool,
	grantCaseAccess,
	confirmTool
} from './fixtures/planning-case.js';
import { noticeDetails, openLog } from './fixtures/notices.js';

const fixture = new URL(
	'./fixtures/mc-pf-browser/public/mc-pf-three-phase.bmopf.json',
	import.meta.url
);
function coordinates(space: 'diagram' | 'geographic') {
	const points =
		space === 'diagram'
			? [
					[1000, 2000],
					[1050, 2020],
					[1100, 2050]
				]
			: [
					[-83, 35],
					[-82.95, 35.02],
					[-82.9, 35.05]
				];
	return JSON.stringify({
		type: 'FeatureCollection',
		powerio_geo: { space },
		features: [
			{
				type: 'Feature',
				properties: { bus: 'src' },
				geometry: { type: 'Point', coordinates: points[0] }
			},
			{
				type: 'Feature',
				properties: { bus: 'lb' },
				geometry: { type: 'Point', coordinates: points[2] }
			},
			{
				type: 'Feature',
				properties: { bus_from: 'src', bus_to: 'lb' },
				geometry: { type: 'LineString', coordinates: points }
			}
		]
	});
}
test('multiconductor UI solves, exposes terminal values to agents, and retains results after coordinate attachment', async ({
	page
}, testInfo) => {
	await installWebMcpHarness(page);
	await page.route('**/api/cases', (route) => route.fulfill({ json: [] }));
	await page.goto('/');
	await expect(page.getByRole('button', { name: 'Choose files' })).toBeEnabled();
	await page.locator('input[type=file]').setInputFiles([
		{ name: 'private-feeder.json', mimeType: 'application/json', buffer: await readFile(fixture) },
		{
			name: 'private-drawing.geojson',
			mimeType: 'application/json',
			buffer: Buffer.from(coordinates('diagram'))
		}
	]);
	await expect(page.getByRole('button', { name: 'Run power flow', exact: true })).toBeEnabled({
		timeout: 60_000
	});
	await expect(
		page.getByRole('application', { name: 'Single-line diagram', exact: true })
	).toBeVisible();
	await expect(page.locator('.maplibregl-ctrl-attrib')).toHaveCount(0);
	await page.getByRole('button', { name: 'Edit engineering drawing', exact: true }).click();
	const drawingDownload = page.waitForEvent('download');
	await page.getByRole('button', { name: 'Export drawing', exact: true }).click();
	const drawingFile = await (await drawingDownload).path();
	const drawing = JSON.parse(await readFile(drawingFile!, 'utf8'));
	expect(drawing.objects.find((object: { label: string }) => object.label === 'src').x).toBe(100);
	expect(
		drawing.connections.find((connection: { branch?: number }) => connection.branch === 0).bends
	).toHaveLength(1);
	await expect(page.getByLabel('Show active power and arrows')).toBeDisabled();
	await expect(
		page.getByText(/Conductor voltages, currents and powers remain available/)
	).toBeVisible();
	await page.getByRole('button', { name: 'Close drawing editor', exact: true }).click();
	const editorOpener = page.getByRole('button', { name: 'Edit engineering drawing', exact: true });
	await expect(editorOpener).toBeFocused();
	await editorOpener.click();
	const closeEditor = page.getByRole('button', { name: 'Close drawing editor', exact: true });
	await expect(closeEditor).toBeFocused();
	await page.keyboard.press('Shift+Tab');
	expect(
		await page.evaluate(() => document.activeElement?.closest('dialog')?.getAttribute('aria-label'))
	).toBe('Drawing editor');
	await page.keyboard.press('Tab');
	await expect(closeEditor).toBeFocused();
	await page.keyboard.press('Escape');
	await expect(page.getByRole('region', { name: 'Engineering drawing' })).toHaveCount(0);
	await expect(editorOpener).toBeFocused();

	await page.getByRole('button', { name: 'Run power flow', exact: true }).click();
	await expect(
		page
			.getByRole('region', { name: 'Operating point overview' })
			.getByText('Violations', { exact: true })
	).toBeInViewport();
	const table = page.getByRole('table', { name: 'Terminal results', exact: true });
	await expect(table).toBeVisible({ timeout: 60_000 });
	await expect(table.locator('tbody tr')).toHaveCount(4);
	await expect(table.getByRole('columnheader', { name: 'To ground', exact: true })).toBeVisible();
	await expect(table.getByRole('columnheader', { name: 'Net current', exact: true })).toBeVisible();
	const before = await table.innerText();
	await grantCaseAccess(page, 'Modify');
	const inspected = await callTool(page, 'inspect_case', {});
	expect(inspected.ok).toBe(true);
	if (!inspected.ok) throw new Error(inspected.error.message);
	const caseId = String(inspected.data.case_id);
	const solved = await confirmTool(page, 'solve_multiconductor_pf', {
		case_id: caseId,
		expected_revision: inspected.data.revision
	});
	expect(solved).toMatchObject({
		ok: true,
		data: {
			converged: true,
			terminal_count: 8,
			load_model: {
				status: expect.stringMatching(/^(original|modified)$/),
				options: { voltage_envelope: true, v_min_pu: 0.85, v_max_pu: 1.15 }
			}
		}
	});
	expect(inspected.data.solution).toMatchObject({
		load_model: { status: expect.stringMatching(/^(original|modified)$/) }
	});
	await grantCaseAccess(page);
	const query = await callTool(page, 'query_network', {
		case_id: caseId,
		element_kind: 'bus',
		sort_by: 'voltage_v',
		limit: 10
	});
	expect(query.ok).toBe(true);
	if (!query.ok) throw new Error(query.error.message);
	expect(JSON.stringify(query.data)).toContain('terminal_values');
	expect(JSON.stringify(query.data)).toContain('current_a');
	expect(query.data.units).toMatchObject({ lmp: null });
	await page.getByText('Calculation details', { exact: true }).click();
	await expect(
		page.getByRole('region', { name: 'Multiconductor power flow results' })
	).toContainText('Maximum KCL residual');
	await page.screenshot({ path: testInfo.outputPath('mc-results-desktop.png') });
	await page.locator('header input[type=file]').setInputFiles({
		name: 'private-map.geojson',
		mimeType: 'application/json',
		buffer: Buffer.from(coordinates('geographic'))
	});
	await expect(
		page.getByRole('application', { name: 'Single-line diagram', exact: true })
	).toHaveCount(0);
	await expect.poll(() => table.innerText()).toBe(before);
	// A clean match raises no notice; the Log keeps the note.
	const tabs = page.locator('.panel-toolbar');
	const shown = await tabs
		.getByRole('button', { pressed: true })
		.first()
		.getAttribute('aria-label');
	if (!shown) throw new Error('The selected panel needs an accessible name');
	await expect(await openLog(page)).toContainText('2 buses, 1 routes matched; 0 unmatched objects');
	await expect(
		page.getByRole('region', { name: 'Notifications' }).getByText(/^\d+ coordinate notes?$/)
	).toHaveCount(0);
	// The Log shares the dock: return to the panel that was showing.
	await tabs.getByRole('button', { name: shown, exact: true }).click();
	await page.setViewportSize({ width: 390, height: 844 });
	await expect(page.getByRole('button', { name: 'Run power flow', exact: true })).toBeVisible();
	await page.screenshot({ path: testInfo.outputPath('mc-results-mobile.png') });
	await page.getByRole('button', { name: 'Save result', exact: true }).click();
	await expect(page.getByRole('combobox', { name: 'Saved analysis', exact: true })).not.toHaveValue(
		''
	);
	const downloadPromise = page.waitForEvent('download');
	await page.getByRole('button', { name: 'Export', exact: true }).click();
	const stream = await (await downloadPromise).createReadStream();
	if (!stream) throw new Error('Export returned no data');
	const chunks: Buffer[] = [];
	for await (const chunk of stream) chunks.push(Buffer.from(chunk));
	const exported = Buffer.concat(chunks);
	const snapshot = JSON.parse(exported.toString());
	expect(snapshot.schema).toBe('tellegen-mc-pf-study');
	expect(snapshot.result.terminals).toHaveLength(8);
	expect(snapshot.input_module).toContain('-82.9');
	if (snapshot.solution_module) expect(snapshot.solution_module).toContain('-82.9');
	else expect(snapshot.result.load_model.status).toBe('modified');
	const fresh = await page.context().browser()!.newContext();
	try {
		const imported = await fresh.newPage();
		await imported.route('**/api/cases', (route) => route.fulfill({ json: [] }));
		await imported.goto(new URL('/', page.url()).href);
		await imported.getByRole('button', { name: 'Saved analyses', exact: true }).click();
		await imported
			.getByText('Import', { exact: true })
			.locator('input')
			.setInputFiles({ name: 'saved.json', mimeType: 'application/json', buffer: exported });
		const resultTable = imported.getByRole('table', { name: 'Terminal results', exact: true });
		await expect(resultTable).toBeVisible({ timeout: 60_000 });
		await expect.poll(() => resultTable.innerText()).toBe(before);
		await expect(imported.getByRole('button', { name: 'Save result', exact: true })).toBeDisabled();
		await expect(
			imported.getByRole('application', { name: 'Single-line diagram', exact: true })
		).toHaveCount(0);
		await imported
			.getByText('Import', { exact: true })
			.locator('input')
			.setInputFiles({ name: 'same.json', mimeType: 'application/json', buffer: exported });
		await expect(await noticeDetails(imported)).toContainText('Already saved');
		await expect(
			imported
				.getByRole('combobox', { name: 'Saved analysis', exact: true })
				.locator('option[value^="mc:"]')
		).toHaveCount(1);
	} finally {
		await fresh.close();
	}
});
