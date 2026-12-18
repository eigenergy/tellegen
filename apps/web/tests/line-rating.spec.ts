import type { Page } from '@playwright/test';
import { triangleDc, TRIANGLE_COORDS } from './fixtures/triangle-case.js';
import { expect, test } from './fixtures/page-errors.js';

// End-to-end branch rating flow on a congested local case: select the binding
// line from the panel list, see a non-flat LMP/rating column, relax the
// rating, and confirm the exact re-solve lowers the cost.

// The engine crate's 3-bus fixture with the bus2-bus3 line tightened to 40 MW
// (the congested_case3 operating point): that line binds without shedding.
const CASE3_CONGESTED = `function mpc = case3test
mpc.version = '2';
mpc.baseMVA = 100;
mpc.bus = [
 1 3 0  0  0 0 1 1 0 230 1 1.1 0.9;
 2 1 90 30 0 0 1 1 0 230 1 1.1 0.9;
 3 2 0  0  0 0 1 1 0 230 1 1.1 0.9;
];
mpc.gen = [
 1 0  0 300 -300 1 100 1 250 10 0 0 0 0 0 0 0 0 0 0 0;
 3 60 0 300 -300 1 100 1 270 10 0 0 0 0 0 0 0 0 0 0 0;
];
mpc.branch = [
 1 2 0.01 0.1 0 250 250 250 0 0 1 -360 360;
 1 3 0.01 0.1 0 250 250 250 0 0 1 -360 360;
 2 3 0.01 0.1 0 40 40 40 0 0 1 -360 360;
];
mpc.gencost = [
 2 0 0 3 0.11  5   0;
 2 0 0 3 0.085 1.2 0;
];
`;

const CASE3_COORDS = `bus_i,lat,lon
1,34.0,-81.1
2,34.1,-81.0
3,34.0,-80.9
`;

test('binding line: select from the list, non-flat column, rating commit lowers cost', async ({
	page
}) => {
	await page.route('**/api/cases', (route) => {
		void route.fulfill({ json: [] });
	});

	await page.goto('/');
	// The prerendered input exists before hydration attaches its listener; a
	// drop fired earlier is lost. Choose files is enabled after hydration.
	await expect(page.getByRole('button', { name: 'Choose files' })).toBeEnabled();
	await page.locator('input[type="file"]').setInputFiles([
		{ name: 'case3-coords.csv', mimeType: 'text/csv', buffer: Buffer.from(CASE3_COORDS) },
		{ name: 'case3congested.m', mimeType: 'text/plain', buffer: Buffer.from(CASE3_CONGESTED) }
	]);
	await expect(page.locator('.solvecard')).toHaveAttribute('data-calculation', 'dcopf', {
		timeout: 60_000
	});

	// The tightened line binds, so the panel lists it as the selection target.
	const bindingLine = page.locator('.binding-lines li button');
	await expect(bindingLine).toHaveCount(1);
	// Named as everywhere else: the line's id and the buses it joins.
	await expect(bindingLine).toContainText('Line 3 (2–3)');
	await expect(bindingLine).toContainText('100.0%');

	const mapCanvas = page.locator('.map canvas').first();
	await expect(mapCanvas).toBeVisible();
	const mapBox = await mapCanvas.boundingBox();
	if (!mapBox) throw new Error('map canvas was not laid out');
	await page.mouse.move(mapBox.x + mapBox.width * 0.75, mapBox.y + mapBox.height * 0.5);
	await page.mouse.down();
	await page.mouse.move(mapBox.x + mapBox.width * 0.25, mapBox.y + mapBox.height * 0.5, {
		steps: 8
	});
	await page.mouse.up();
	// WebKit under automation ends the map's drag on the next pointer move, not
	// on the release. Without this move the click below would be that move, and
	// the drag's glide would start after the click's camera move and replace it.
	await page.mouse.move(mapBox.x + mapBox.width * 0.25 + 1, mapBox.y + mapBox.height * 0.5);
	await page.evaluate(
		() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)))
	);

	await bindingLine.click();
	// The selected line stays in the list, marked; the inspector names it.
	await expect(page.getByTestId('sensitivity-title')).toHaveText('Line 3 (2–3)');
	await expect(bindingLine).toHaveAttribute('aria-current', 'true');
	const selectedBranchCue = page.locator('.selected-branch-cue');
	const selectedBranchPath = selectedBranchCue.locator('.selected-branch-line');
	await expect(selectedBranchCue).toBeVisible();
	await expect(selectedBranchPath).toHaveAttribute('d', /^M/);
	await expect
		.poll(async () => {
			const box = await selectedBranchPath.evaluate((el) => {
				const rect = (el as SVGGraphicsElement).getBoundingClientRect();
				return {
					cx: (rect.left + rect.right) / 2,
					cy: (rect.top + rect.bottom) / 2,
					width: rect.width,
					height: rect.height,
					vw: window.innerWidth,
					vh: window.innerHeight
				};
			});
			return (
				box.width > 0 &&
				box.height > 0 &&
				box.cx > 380 &&
				box.cx < box.vw - 60 &&
				box.cy > 100 &&
				box.cy < box.vh - 80
			);
		})
		.toBe(true);
	await expect(page.getByTestId('sensitivity-title').filter({ hasText: /^Line / })).toBeVisible({
		timeout: 30_000
	});
	await expect(page.getByTestId('sensitivity-readout')).toContainText(/\$\/MWh per MW\b/);
	// A binding line's column is structured, not the flat/uniform tint.
	await expect(page.getByTestId('uniform-shift')).toHaveCount(0);
	const labels = page.locator('.sensitivity-readout .legend-labels');
	// A signed scale in plain decimals, never e-notation.
	await expect(labels).toContainText(/[+−][\d.]+/);
	await expect(labels).not.toContainText(/\de[+-]\d/);

	// Relax the rating to the slider max and commit (change fires the exact solve).
	const slider = page.getByLabel('Rating delta at selected line');
	await slider.evaluate((el) => {
		const input = el as HTMLInputElement;
		input.value = input.max;
		input.dispatchEvent(new Event('input', { bubbles: true }));
		input.dispatchEvent(new Event('change', { bubbles: true }));
	});

	// Relaxing a binding limit lowers the objective: the committed slider shows
	// the +8 MW rating with a negative gradient/exact score pair, and the exact
	// value comes from the re-solve (a local case has no server fallback).
	// The slider and its scores are in the inspector beside the line.
	const card = page.getByRole('complementary', { name: 'Selection', exact: true });
	await expect(card).toContainText('+8 MW', { timeout: 30_000 });
	await expect(card).toContainText(/Predicted −[\d.,]+ \$\/h\s*Solved −[\d.,]+ \$\/h/, {
		timeout: 30_000
	});
});

async function selectShortCaseLine(page: Page, coords: string) {
	await page.route('**/api/cases', (route) => route.fulfill({ json: [] }));
	await page.route('**/api/compute', (route) => route.fulfill({ json: { enabled: false } }));
	await page.goto('/');
	await expect(page.getByRole('button', { name: 'Choose files' })).toBeEnabled();
	await page.locator('header input[type=file]').setInputFiles([
		{ name: 'triangle.csv', mimeType: 'text/csv', buffer: Buffer.from(coords) },
		{ name: 'triangle.m', mimeType: 'text/plain', buffer: Buffer.from(triangleDc(52)) }
	]);
	const selected = page.locator('.binding-lines li button').filter({ hasText: 'Line 2 (1–3)' });
	await expect(selected).toBeVisible({ timeout: 60_000 });
	await selected.click();
}

test('a line shorter than its selection halo retains its label and reading', async ({ page }) => {
	await page.emulateMedia({ reducedMotion: 'reduce' });
	await page.addInitScript(() => localStorage.setItem('tellegen.externalMaps.disabled', '1'));
	await selectShortCaseLine(page, TRIANGLE_COORDS.replace('-80.9', '-81.1000001'));
	const label = page.locator('.selected-branch-cue .short-line');
	await expect(label).toHaveText('Line 2');
	await expect(label.locator('text')).toBeInViewport();
	const pin = (await label.locator('circle').boundingBox())!;
	await page.mouse.move(pin.x + pin.width / 2, pin.y + pin.height / 2);
	// The pinned inspector owns the reading. The coincident buses must not
	// replace it or show a second reading when the pointer reaches the pin.
	const inspector = page.getByRole('complementary', { name: 'Selection', exact: true });
	await expect(inspector.getByTestId('sensitivity-title')).toHaveText('Line 2 (1–3)');
	const flow = inspector.getByText('Flow, 1 to 3', { exact: true }).locator('+ dd');
	await expect(flow).toBeVisible();
	await expect(flow).toHaveText('52 MW');
	await expect(page.locator('.deck-tooltip')).toBeHidden();
	await page.mouse.click(pin.x + pin.width / 2, pin.y + pin.height / 2);
	await expect(label).toHaveText('Line 2');
	await expect(page.getByTestId('sensitivity-title')).toContainText('Line 2');
	await page.keyboard.press('Escape');
	await expect(label).toHaveCount(0);
});

test('a rating below transfer capability can be reset after an infeasible solve', async ({
	page
}) => {
	await page.context().route(/^https?:\/\/(?!127\.0\.0\.1:)/, (route) => route.abort());
	await selectShortCaseLine(page, TRIANGLE_COORDS);
	const selected = page.locator('.binding-lines li button').filter({ hasText: 'Line 2 (1–3)' });
	// Both lines into bus 3 have a 52 MW rating. Lowering one to 42 MW
	// leaves only 94 MW in total for the 100 MW load.
	const slider = page.getByLabel('Rating delta at selected line');
	await slider.evaluate((input: HTMLInputElement) => {
		input.value = '-10';
		input.dispatchEvent(new Event('input', { bubbles: true }));
		input.dispatchEvent(new Event('change', { bubbles: true }));
	});
	const status = page.getByRole('region', { name: 'Solver' });
	await expect(status).toContainText('DC OPF failed');
	await expect(status).toContainText('DC OPF has no solution with this rating');
	await expect(page.locator('#control-panel-body')).not.toContainText('Operational cost');
	await expect(page.getByTestId('sensitivity-readout')).toContainText('Adjust or reset the rating');
	await expect(slider).toHaveValue('-10');
	await page.getByRole('button', { name: 'Reset rating', exact: true }).click();
	await expect(page.locator('.solvecard')).toHaveAttribute('data-calculation', 'dcopf');
	await expect(selected).toBeVisible();
	await expect(slider).toHaveValue('0');
	await expect(page.getByTestId('sensitivity-readout')).toContainText('$/MWh per MW');
	await expect(page.getByRole('button', { name: 'Reset rating', exact: true })).toHaveCount(0);
});
