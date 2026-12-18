import { noticeDetails } from './fixtures/notices.js';
import { readFile } from 'node:fs/promises';
import type { StudyBundle } from '@tellegen/engine';
import { expect, test } from './fixtures/page-errors.js';
import { congestCase, installWebMcpHarness } from './fixtures/planning-case.js';

const busPoints = [
	[1200, 2500],
	[2200, 2500],
	[2200, 3600]
];
// The canvas targets the drawing relative to its bus centroid.
const origin = [0, 1].map(
	(axis) => busPoints.reduce((sum, point) => sum + point[axis], 0) / busPoints.length
);

const drawing = {
	type: 'FeatureCollection',
	powerio_geo: { space: 'diagram' },
	features: [
		...busPoints.map((coordinates, i) => ({
			type: 'Feature',
			properties: { bus_i: i + 1 },
			geometry: { type: 'Point', coordinates }
		})),
		{
			type: 'Feature',
			properties: { bus_from: 1, bus_to: 2 },
			geometry: {
				type: 'LineString',
				coordinates: [
					[1200, 2500],
					[1700, 2400],
					[2200, 2500]
				]
			}
		}
	]
};

test('drawing coordinates remain separate from geography and support navigation', async ({
	page,
	browser
}, testInfo) => {
	test.setTimeout(120_000);
	await page.emulateMedia({ reducedMotion: 'reduce' });
	await installWebMcpHarness(page);
	await congestCase(page);
	await page.locator('input[type="file"]').setInputFiles({
		name: 'three-bus-drawing.geo.json',
		mimeType: 'application/geo+json',
		buffer: Buffer.from(JSON.stringify(drawing))
	});
	await expect(page.getByRole('button', { name: 'Diagram', exact: true })).toBeVisible();
	await page.getByRole('button', { name: 'Diagram', exact: true }).click();
	const canvas = page.getByRole('application', { name: 'Single-line diagram' });
	await expect(canvas).toBeVisible();
	await expect(page.locator('.maplibregl-canvas')).toHaveCount(0);
	await expect(page.locator('.maplibregl-ctrl-attrib')).toHaveCount(0);
	await expect(canvas).toHaveAttribute('data-renderer-ready', 'true');
	await expect(page.getByRole('button', { name: 'Show diagram', exact: true })).toHaveCount(0);
	await expect(page.getByRole('group', { name: 'Bus color variable' })).toHaveCount(0);
	await expect(page.locator('.map-key')).toHaveCount(0);
	const drawingGroup = canvas;
	const readCamera = async (diagram = canvas) =>
		JSON.parse((await diagram.getAttribute('data-diagram-camera'))!) as {
			target: number[];
			zoom: number;
		};
	const viewNumbers = async (diagram = canvas) => {
		const camera = await readCamera(diagram);
		return {
			target: camera.target.map((value: number) => Math.round(value * 1e8) / 1e8),
			zoom: Math.round(camera.zoom * 1e8) / 1e8
		};
	};
	const initial = await drawingGroup.getAttribute('data-diagram-camera');
	await canvas.press('ArrowRight');
	await expect(drawingGroup).not.toHaveAttribute('data-diagram-camera', initial!);
	const panned = await drawingGroup.getAttribute('data-diagram-camera');
	await page.getByRole('button', { name: 'Zoom in', exact: true }).click();
	await expect(drawingGroup).not.toHaveAttribute('data-diagram-camera', panned!);
	await page.getByRole('button', { name: 'Fit', exact: true }).click();
	await expect(drawingGroup).toHaveAttribute('data-diagram-camera', initial!);
	await page.screenshot({ path: testInfo.outputPath('diagram-desktop.png') });
	const downloadPending = page.waitForEvent('download');
	await page.getByRole('button', { name: 'File', exact: true }).click();
	await page.getByRole('button', { name: 'Save drawing', exact: true }).click();
	const downloaded = JSON.parse(await readFile((await (await downloadPending).path())!, 'utf8'));
	expect(downloaded.powerio_geo.space).toBe('diagram');
	expect(downloaded.features[0].geometry.coordinates).toEqual([1200, 2500]);
	await page.getByRole('button', { name: 'Map', exact: true }).click();
	await expect(page.locator('.maplibregl-canvas')).toBeVisible();
	await expect(canvas).toHaveCount(0);
	await page.getByRole('button', { name: 'Diagram', exact: true }).click();
	await expect(canvas).toHaveAttribute('data-renderer-ready', 'true');
	await page.getByRole('button', { name: 'Saved studies', exact: true }).click();
	await page.getByLabel('Study name').waitFor();
	// Fit after the panel opens. Zooming out keeps buses visible after the pan.
	await canvas.press('f');
	const fitted = await viewNumbers();
	await canvas.press('-');
	await canvas.press('ArrowLeft');
	const beforeSave = await viewNumbers();
	expect(beforeSave.zoom).toBeCloseTo(fitted.zoom - 0.5, 8);
	expect(beforeSave.target[0]).toBeLessThan(fitted.target[0]);
	await page.getByLabel('Study name').fill('Drawing comparison');
	await page.getByRole('button', { name: 'Save study', exact: true }).click();
	await expect(
		page.getByRole('heading', { name: 'Drawing comparison', exact: true })
	).toBeVisible();
	await expect(canvas).toBeVisible();
	await expect(canvas).toHaveAttribute('data-renderer-ready', 'true');
	await expect.poll(viewNumbers).toEqual(beforeSave);
	await expect(page.getByRole('button', { name: 'Show diagram', exact: true })).toBeVisible();
	const bundleDownload = page.waitForEvent('download');
	await page.getByRole('button', { name: 'Export', exact: true }).click();
	const bundleText = await readFile((await (await bundleDownload).path())!, 'utf8');
	const bundle = JSON.parse(bundleText) as StudyBundle;
	expect(bundle.document.display?.camera ?? null).toBeNull();
	const saved = bundle.document.display!.diagram_camera!;
	const current = await readCamera();
	expect(saved.center).toEqual(
		origin.map((value, axis) => expect.closeTo(value + current.target[axis], 8))
	);
	expect(saved.scale).toBeCloseTo(2 ** current.zoom, 8);

	// Opening a study can fit the drawing. Show diagram explicitly recalls the saved view.
	const moveView = async (diagram = canvas) => {
		await expect(diagram).toHaveAttribute('data-renderer-ready', 'true');
		const opened = await viewNumbers(diagram);
		await diagram.press('ArrowRight');
		await diagram.press('-');
		await expect.poll(() => viewNumbers(diagram)).not.toEqual(opened);
		const moved = await viewNumbers(diagram);
		expect(moved).not.toEqual(beforeSave);
		return moved;
	};
	const recallView = async (tab = page, diagram = canvas) => {
		await tab.getByRole('button', { name: 'Show diagram', exact: true }).click();
		await expect.poll(() => viewNumbers(diagram)).toEqual(beforeSave);
	};
	await page.reload();
	await page.getByRole('button', { name: 'Saved studies', exact: true }).click();
	await page
		.getByRole('combobox', { name: 'Saved study', exact: true })
		.selectOption(`study:${bundle.document.id}`);
	await expect(canvas).toBeVisible();
	const changedView = await moveView();
	await page.locator('.file-button input[type="file"]').setInputFiles({
		name: 'drawing-study.json',
		mimeType: 'application/json',
		buffer: Buffer.from(bundleText)
	});
	await expect(await noticeDetails(page)).toContainText('Already saved');
	await expect.poll(viewNumbers).toEqual(changedView);
	await page
		.getByRole('combobox', { name: 'Saved study', exact: true })
		.selectOption(`study:${bundle.document.id}`);
	await expect(page.getByRole('combobox', { name: 'Saved study', exact: true })).toHaveValue(
		`study:${bundle.document.id}`
	);
	await recallView();
	const context = await browser.newContext({
		viewport: page.viewportSize()!,
		reducedMotion: 'reduce'
	});
	try {
		const imported = await context.newPage();
		const errors: string[] = [];
		imported.on('pageerror', (error) => errors.push(error.message));
		await imported.route('**/api/cases', (route) => route.fulfill({ json: [] }));
		await imported.goto(page.url());
		await imported.getByRole('button', { name: 'Saved studies', exact: true }).click();
		await imported.locator('.file-button input[type="file"]').setInputFiles({
			name: 'drawing-study.json',
			mimeType: 'application/json',
			buffer: Buffer.from(bundleText)
		});
		const importedCanvas = imported.getByRole('application', { name: 'Single-line diagram' });
		await expect(importedCanvas).toBeVisible();
		await moveView(importedCanvas);
		await recallView(imported, importedCanvas);
		expect(errors).toEqual([]);
	} finally {
		await context.close();
	}
	await page.getByRole('button', { name: 'Network', exact: true }).click();
	await page.getByRole('combobox', { name: 'Bus lookup', exact: true }).fill('1');
	await page.getByRole('combobox', { name: 'Bus lookup', exact: true }).press('Enter');
	await expect(page.getByRole('region', { name: 'Saved network details' })).toContainText(
		'Current demand'
	);
	await page.setViewportSize({ width: 390, height: 844 });
	await page.getByRole('button', { name: 'Display', exact: true }).click();
	await page.getByRole('button', { name: 'Fit', exact: true }).click();
	await page.screenshot({ path: testInfo.outputPath('diagram-mobile.png') });
	const zoom = await page.getByRole('button', { name: 'Zoom in', exact: true }).boundingBox();
	const panel = await page.locator('[data-panel]:visible').boundingBox();
	// On a phone the controls sit on the drawing above the open sheet.
	expect(zoom!.y + zoom!.height).toBeLessThanOrEqual(panel!.y);
});
