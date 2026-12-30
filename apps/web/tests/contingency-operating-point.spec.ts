import { readings } from '../src/lib/contingency/study.js';
import type { Locator, Page } from '@playwright/test';
import { expect, test } from './fixtures/page-errors.js';
import { CASE3_COORDS, CASE3_PLANNING } from './fixtures/planning-case.js';
import { TRIANGLE_COORDS, triangleAc, triangleDc } from './fixtures/triangle-case.js';

// An inspected contingency is an operating point of its own. The readings
// table, the lines, the arrows and the hover must all state the study's
// result, and nothing of the live optimal power flow beside it.

// Sample the arrows at their final positions, after the map fits the case.
// A pointer left halfway through the flight is no longer above the line.
test.use({ reducedMotion: 'reduce' });

function source(name: string, text: string) {
	return { name, mimeType: 'text/plain', buffer: Buffer.from(text) };
}

async function open(page: Page, text: string, coords: string | null = TRIANGLE_COORDS) {
	await page.context().route(/^https?:\/\/(?!127\.0\.0\.1:)/, (r) => r.abort());
	await page.route('**/api/compute', (r) => r.fulfill({ json: { enabled: false } }));
	await page.route('**/api/cases', (r) => r.fulfill({ json: [] }));
	await page.goto('/');
	await expect(page.getByRole('button', { name: 'Choose files' })).toBeEnabled();
	await page
		.locator('header input[type=file]')
		.setInputFiles([
			...(coords ? [source('triangle.csv', coords)] : []),
			source('triangle.m', text)
		]);
	await expect(page.locator('.solvecard')).toHaveAttribute('data-calculation', 'dcopf', {
		timeout: 60_000
	});
}

/** Open the outage of branch 1. Its rank varies with the rating and the method. */
async function inspectBranchOne(
	page: Page,
	{
		ac = false,
		rating,
		threshold,
		minKv
	}: { ac?: boolean; rating?: string; threshold?: number; minKv?: number } = {}
): Promise<Locator> {
	await page.getByRole('button', { name: 'N−1 analysis', exact: true }).click();
	const ui = page.getByRole('region', { name: 'Contingency analysis' });
	if (ac) await ui.getByLabel('Method').selectOption('ac');
	if (minKv !== undefined) {
		await ui.getByText('Outages, monitors and range').click();
		await ui
			.getByRole('group', { name: 'Monitored branches' })
			.getByLabel('Min kV')
			.fill(String(minKv));
	}
	if (rating) await ui.getByRole('combobox', { name: 'Rating', exact: true }).selectOption(rating);
	if (threshold !== undefined)
		await ui.getByLabel('Reporting threshold (%)').fill(String(threshold));
	await ui.getByRole('button', { name: ac ? 'Run AC screen' : 'Run DC screen' }).click();
	const outage = ui.getByRole('button', { name: /^1 1 → 2,/ });
	await expect(outage).toBeVisible({ timeout: 60_000 });
	await outage.click();
	await expect(ui.getByText(/Base case → post-contingency/)).toBeVisible();
	return ui;
}

/** The flow arrows the map draws, each at the middle of its branch: where it
 * is on the page and which way it points. */
async function arrows(page: Page) {
	const cues = page.locator('.transfer-cues');
	if (!(await cues.count())) return [];
	const box = await cues.boundingBox();
	const d = (await cues.locator('path').getAttribute('d')) ?? '';
	return [
		...d.matchAll(/M([-\d.e]+) ([-\d.e]+)L([-\d.e]+) ([-\d.e]+)L([-\d.e]+) ([-\d.e]+)Z/g)
	].map((m) => {
		const [tx, ty, ax, ay, bx, by] = m.slice(1).map(Number);
		const x = (tx + (ax + bx) / 2) / 2;
		const y = (ty + (ay + by) / 2) / 2;
		return {
			x: box!.x + x,
			y: box!.y + y,
			dx: tx - (ax + bx) / 2,
			dy: ty - (ay + by) / 2
		};
	});
}

/** What the map says about the branch drawn at a point. The map looks for a
 * branch only when the pointer moves, and can miss a move it gets while it
 * redraws, so a pointer left still may never raise the tooltip. */
async function hover(page: Page, at: { x: number; y: number }) {
	const tip = page.locator('.deck-tooltip');
	await expect(async () => {
		await page.mouse.move(at.x + 40, at.y + 40);
		await page.mouse.move(at.x, at.y, { steps: 4 });
		await expect(tip).toBeVisible({ timeout: 1_000 });
	}).toPass({ timeout: 15_000 });
	return tip;
}

/** The arrow lowest on the page: the branch between buses 1 and 3. */
const base = (list: Awaited<ReturnType<typeof arrows>>) =>
	list.reduce((low, a) => (a.y > low.y ? a : low));

test('invalid terminals and missing rated measurements cannot appear as zero or unmonitored', () => {
	const terminal = { branch: 2, p_from_mw: 30, q_from_mvar: 40, p_to_mw: -29, q_to_mvar: -38 };
	const read = (post: unknown, pre: unknown, monitored = true) =>
		readings(
			{ status: 'screened', mode: 'ac', flows: [post] } as Parameters<typeof readings>[0],
			{ mode: 'ac', branches: [pre] } as Parameters<typeof readings>[1],
			{ basis: 'ac', lines: monitored ? [{ branch: 2, rate_mva: 100 }] : [] } as Parameters<
				typeof readings
			>[2],
			new Map()
		);
	const valid = { ...terminal, loading: 0.5 };
	for (const key of ['p_from_mw', 'q_from_mvar', 'p_to_mw', 'q_to_mvar']) {
		for (const invalid of [null, Infinity, NaN]) {
			expect(read({ ...valid, [key]: invalid }, terminal)).toHaveLength(0);
			expect(read(valid, { ...terminal, [key]: invalid })[0].beforeSize).toBeNull();
		}
	}
	expect(read({ ...terminal, loading: null }, terminal)).toHaveLength(0);
	const [unmonitored] = read({ ...terminal, loading: null }, terminal, false);
	expect(unmonitored.beforeSize).toBe(50);
	expect(unmonitored.flow.loading_info?.rating).toBeUndefined();
});

test('a DC contingency draws its own flows, directions and loadings', async ({ page }) => {
	await open(page, CASE3_PLANNING, CASE3_COORDS);
	// The live optimal power flow sends 10.3 MW from bus 3 to bus 1.
	await expect.poll(async () => (await arrows(page)).length).toBe(3);
	expect(base(await arrows(page)).dx).toBeLessThan(0);

	const ui = await inspectBranchOne(page);
	// The study's base case has 10 MW from bus 3 to bus 1 on branch 2. With
	// branch 1 out it has 30 MW the other way, 12% of 250 MW, and branch 3 has
	// 90 MW on 60.
	const row = (k: number) =>
		ui.locator('.measurements .read', { hasText: new RegExp(`^\\s*Branch ${k}\\b`) });
	await expect(row(2)).toContainText('-10 → 30');
	await expect(row(2)).toContainText('12%');
	await expect(row(3)).toContainText('150%');

	// The open branch has no arrow, and branch 2 points from bus 1 to bus 3.
	await expect.poll(async () => (await arrows(page)).length).toBe(2);
	const drawn = await arrows(page);
	const two = base(drawn);
	const three = drawn.find((a) => a !== two)!;
	expect(two.dx).toBeGreaterThan(0);

	let tip = await hover(page, two);
	await expect(tip).toContainText('Line 2 (1');
	await expect(tip).toContainText('Contingency 1');
	await expect(tip).toContainText(/30(\.0+)? MW, 1 to 3/);
	await expect(tip).toContainText(/12\.0% of 250(\.0+)? MW/);
	await expect(tip).toContainText('Base case 4.0%');

	tip = await hover(page, three);
	await expect(tip).toContainText('Line 3 (2');
	await expect(tip).toContainText(/90(\.0+)? MW, 3 to 2/);
	await expect(tip).toContainText(/150\.0% of 60(\.0+)? MW/);

	// Branch 1 mirrors branch 3 about the middle of the triangle's base.
	tip = await hover(page, { x: 2 * two.x - three.x, y: three.y });
	await expect(tip).toContainText('Line 1 (1');
	await expect(tip).toContainText('Contingency 1');
	await expect(tip).toContainText('Out of service');
	await expect(tip).not.toContainText('MW');
});

test('the inspector and scales follow the study through selection and back to the live solve', async ({
	page
}) => {
	await open(page, CASE3_PLANNING, CASE3_COORDS);
	const ui = await inspectBranchOne(page);
	const scales = page.getByRole('complementary', { name: 'Map scales' });
	await expect(scales).toContainText('Contingency 1');
	await expect(scales).toContainText('Rating A (MW)');
	await expect(scales).toContainText('1 branch over rating');
	await expect(scales).not.toContainText(/Price|every bus/);

	await ui
		.locator('.measurements')
		.getByRole('button', { name: /^Branch 2/ })
		.click();
	const inspector = page.getByRole('complementary', { name: 'Selection', exact: true });
	const selected = inspector.locator('.line-reading');
	await expect(selected).toContainText('12.0%');
	await expect(selected).toContainText('Flow, 1 to 3');
	await expect(selected).toContainText('30 MW');
	await expect(selected).not.toContainText('10.3 MW');
	await expect(page.locator('.transfer-cues.selected text')).toHaveText('30 MW');
	await page.setViewportSize({ width: 390, height: 811 });
	await expect(inspector).toHaveCount(0);
	await expect(ui.locator('.line-reading')).toContainText('30 MW');
	await expect(ui.getByRole('group', { name: 'Branch loading' })).toBeVisible();
	await expect(ui.getByRole('img', { name: 'Active power direction' })).toBeVisible();
	await expect
		.poll(async () => {
			const line = await page.locator('.selected-branch-line').boundingBox();
			const panel = await page.locator('[data-panel=contingencies]').boundingBox();
			return (
				!!line &&
				!!panel &&
				line.x >= 0 &&
				line.x + line.width <= 390 &&
				line.y > 65 &&
				line.y + line.height < panel.y
			);
		})
		.toBe(true);
	await expect(page.locator('.transfer-cues.selected text')).toBeInViewport();
	await page.setViewportSize({ width: 1440, height: 840 });
	await ui.getByRole('button', { name: /^Branch 1,/ }).click();
	await expect(selected).toContainText('Out of service');
	await expect(selected).not.toContainText('MW');
	await expect(page.locator('.selected-branch-cue, .transfer-cues.selected')).toHaveCount(0);

	const lookup = page.locator('#bus-lookup-input');
	await lookup.fill('2');
	await lookup.press('Enter');
	const bus = inspector.locator('[aria-label="Selection values"]');
	await expect(bus).toContainText('Contingency 1');
	await expect(bus).not.toContainText(/Demand|Price|Generation/);
	await expect(page.getByTestId('response-trace')).toHaveCount(0);
	await page.getByRole('button', { name: 'Network', exact: true }).click();
	await expect(scales).not.toContainText('Contingency');
	await expect(page.getByTestId('response-trace')).toBeVisible();
});

test('side-by-side panels never label the inspected flows with the live cost', async ({ page }) => {
	await open(page, CASE3_PLANNING, CASE3_COORDS);
	const network = page.locator('#control-panel-body');
	await expect(network).toContainText('Operational cost');
	const ui = await inspectBranchOne(page);
	await page.getByRole('button', { name: 'N−1 analysis panel options' }).click();
	await page.getByRole('button', { name: 'Dock right', exact: true }).click();
	await expect(ui).toBeVisible();
	await expect(network).toBeVisible();
	await expect(network).toContainText('Contingency 1');
	await expect(network).toContainText('Rating A (MW)');
	await expect(network).not.toContainText('Operational cost');
	await expect(network.locator('.binding-lines')).toHaveCount(0);
	await expect(network.locator('.solvecard')).toHaveCount(0);
	await expect
		.poll(async () => {
			const arrows = await page.locator('.transfer-cues path').boundingBox();
			const left = await page.locator('[data-panel="network"]').boundingBox();
			const right = await page.locator('[data-panel="contingencies"]').boundingBox();
			return (
				!!arrows &&
				!!left &&
				!!right &&
				arrows.width > 0 &&
				arrows.x > left.x + left.width &&
				arrows.x + arrows.width < right.x
			);
		})
		.toBe(true);
});

test('the contingency leaves the map with its panel and returns with it', async ({ page }) => {
	await open(page, CASE3_PLANNING, CASE3_COORDS);
	const ui = await inspectBranchOne(page);
	await expect.poll(async () => (await arrows(page)).length).toBe(2);

	// Another tab of the same dock hides the panel. The map is the live result.
	await page.getByRole('button', { name: 'Network', exact: true }).click();
	await expect(ui).toBeHidden();
	await expect.poll(async () => (await arrows(page)).length).toBe(3);
	const live = base(await arrows(page));
	expect(live.dx).toBeLessThan(0);
	const tip = await hover(page, live);
	await expect(tip).toContainText('3 to 1');
	await expect(tip).not.toContainText('Contingency');

	// The same inspection is back with its panel.
	await page.getByRole('button', { name: 'N−1 analysis', exact: true }).click();
	await expect(ui.getByText(/Base case → post-contingency/)).toBeVisible();
	await expect.poll(async () => (await arrows(page)).length).toBe(2);
	expect(base(await arrows(page)).dx).toBeGreaterThan(0);

	// Closing the inspection returns the map to the live result and keeps the screen.
	await ui.getByRole('button', { name: 'Close', exact: true }).click();
	await expect(ui.getByText(/Base case → post-contingency/)).toHaveCount(0);
	await expect(ui.locator('button.event').first()).toBeVisible();
	await expect.poll(async () => (await arrows(page)).length).toBe(3);
});

test('a reply that arrives after its panel is hidden draws nothing', async ({ page }) => {
	await open(page, CASE3_PLANNING, CASE3_COORDS);
	await page.getByRole('button', { name: 'N−1 analysis', exact: true }).click();
	const ui = page.getByRole('region', { name: 'Contingency analysis' });
	await ui.getByRole('button', { name: 'Run DC screen' }).click();
	const first = ui.getByRole('button', { name: /^1 1 → 2,/ });
	await expect(first).toBeVisible({ timeout: 60_000 });
	// Hold the real worker's reply until the tab has gone into the background.
	await page.evaluate(() => {
		const send = Worker.prototype.postMessage;
		Worker.prototype.postMessage = function (
			this: Worker,
			message: unknown,
			transfer?: Transferable[]
		) {
			if ((message as { op?: string }).op === 'detail') {
				Worker.prototype.postMessage = send;
				const receive = this.onmessage!;
				this.onmessage = (event) => {
					document.documentElement.dataset.held = 'yes';
					window.addEventListener('release-detail', () => receive.call(this, event), {
						once: true
					});
				};
			}
			Reflect.apply(send, this, [message, transfer]);
		} as Worker['postMessage'];
	});
	await first.click();
	await expect(page.locator('html')).toHaveAttribute('data-held', 'yes');
	await page.getByRole('button', { name: 'Network', exact: true }).click();
	await page.evaluate(() => window.dispatchEvent(new Event('release-detail')));
	await expect(page.locator('.outage .reading')).toBeAttached();
	await expect(ui).toBeHidden();
	await expect.poll(async () => (await arrows(page)).length).toBe(3);
	expect(base(await arrows(page)).dx).toBeLessThan(0);
});

test('a native drawing uses the inspected direction and returns to the prior view', async ({
	page
}) => {
	await open(page, CASE3_PLANNING, null);
	const drawing = page.locator('.tx-stage');
	const tools = drawing.getByRole('toolbar', { name: 'Single-line diagram' });
	const flows = tools.getByRole('radio', { name: 'Flows', exact: true });
	await flows.click();
	const ui = await inspectBranchOne(page);
	await expect(tools).toContainText('Contingency 1, rating A (MW)');
	await expect(tools.getByRole('radiogroup', { name: 'Diagram view' })).toHaveCount(0);
	await expect(tools.getByRole('button', { name: 'Save image' })).toHaveCount(0);
	await expect(ui.getByRole('list', { name: 'Diagram key' })).toContainText('Out of service');
	const line = ui.locator('.measurements .read', { hasText: /^\s*Branch 2\b/ });
	await expect(line).toContainText(/-10\s*→\s*30\s*MW/);
	await line.getByRole('button', { name: /^Branch 2/ }).click();
	const selected = drawing.getByRole('region', { name: 'Selected equipment' });
	await expect(selected).toContainText('Flow, 1 to 3');
	await expect(selected).toContainText('30 MW');
	await expect(selected).toContainText('12.0%');
	await expect(selected).not.toContainText(/10\.3 MW|4\.1%|Price/);
	await expect(selected.getByRole('button', { name: 'Frame' })).toBeInViewport({ ratio: 1 });
	for (const size of [
		{ width: 1024, height: 570 },
		{ width: 390, height: 844 }
	]) {
		await page.setViewportSize(size);
		const reading = ui.locator('.line-reading');
		await expect(reading).toContainText('Flow, 1 to 3');
		await expect(reading).toBeInViewport({ ratio: 0.99 });
		await expect(selected).toHaveCount(0);
	}
	await page.setViewportSize({ width: 1360, height: 840 });
	await expect(selected).toContainText('30 MW');
	await ui.getByRole('button', { name: /^Branch 1,/ }).click();
	await expect(selected).toContainText('Out of service');
	await expect(selected).not.toContainText('Flow,');
	await line.getByRole('button', { name: /^Branch 2/ }).click();
	await ui.getByRole('button', { name: 'Close', exact: true }).click();
	await expect(flows).toHaveAttribute('aria-checked', 'true');
	await expect(selected).toContainText('from bus 3 to bus 1');
	await expect(selected).not.toContainText('Contingency');
});

test.describe('touch inspection in drawing coordinates', () => {
	test.use({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true });

	test('a tap selects the line in the sheet without pinning a hover over the drawing', async ({
		page
	}) => {
		await open(page, CASE3_PLANNING, null);
		const ui = await inspectBranchOne(page);
		await ui
			.locator('.measurements')
			.getByRole('button', { name: /^Branch 2/ })
			.tap();
		const reading = ui.locator('.line-reading');
		await expect(reading).toContainText('12.0%');
		// Branch 3 crosses the center of the unobstructed triangle. Tap
		// the line itself, then the vertical branch beside the right edge.
		await page.touchscreen.tap(195, 265);
		await expect(reading).toContainText('150.0%');
		await expect(page.locator('.deck-tooltip')).toBeHidden();
		await page.touchscreen.tap(309, 227);
		await expect(reading).toContainText('Flow, 1 to 3');
		await expect(page.locator('.deck-tooltip')).toBeHidden();
	});
});

test('a separate AC solve explains a skipped contingency without changing coverage', async ({
	page
}) => {
	await open(page, CASE3_PLANNING, CASE3_COORDS);
	await page.getByRole('button', { name: 'N−1 analysis', exact: true }).click();
	const ui = page.getByRole('region', { name: 'Contingency analysis' });
	await ui.getByLabel('Method').selectOption('ac');
	await ui.getByLabel('Initial voltages').selectOption('solved');
	await ui.getByLabel('Reporting threshold (%)').fill('100');
	await ui.getByLabel('DC prefilter').fill('2000');
	await ui.getByRole('button', { name: 'Run AC screen' }).click();
	const outage = ui.getByRole('button', { name: /^1 1 → 2,/ });
	await expect(outage).toBeVisible();
	const counts = ui.locator('dl.counts');
	const coverage = async () => {
		for (const [label, n] of [
			['Attempted', 0],
			['Solved', 0],
			['Skipped', 3]
		] as const) {
			await expect(
				counts
					.locator('div')
					.filter({ has: page.getByText(label, { exact: true }) })
					.locator('dd')
			).toHaveText(String(n));
		}
	};
	await coverage();
	await outage.click();
	await expect(ui.locator('.measurements .read', { hasText: /^\s*Branch 3\b/ })).toContainText(
		'165.56%'
	);
	await expect(ui).toContainText('The DC prefilter skipped this contingency.');
	await expect(ui).toContainText('The separate AC solve found 1 branch over rating.');
	await expect(ui).not.toContainText('omitted by the 100% reporting threshold');
	await coverage();
});

test('a branch listed by a low threshold is not drawn as over its rating', async ({ page }) => {
	await open(page, triangleDc(110));
	const ui = await inspectBranchOne(page, { threshold: 50 });
	// 100 MW on 110 MW: above the 50% threshold and below the rating.
	const row = ui.locator('.measurements .read', { hasText: /^\s*Branch 3\b/ });
	await expect(row).toContainText('66.7 → 100');
	await expect(row).toContainText('90.91%');
	await expect(row.locator('.danger')).toHaveCount(0);
	await expect(ui.getByText('1 reported at the 50% threshold')).toBeVisible();
	await expect(ui.getByRole('list', { name: 'Map key' })).not.toContainText('Over its rating');
	// Branch 2 ends with no flow.
	await expect(ui.locator('.measurements .read', { hasText: /^\s*Branch 2\b/ })).toContainText(
		'33.3 → 0'
	);
});

test('a branch over its rating shows as such when a high threshold omits it', async ({ page }) => {
	await open(page, triangleDc(90));
	const ui = await inspectBranchOne(page, { threshold: 150 });
	// 100 MW on 90 MW. The report lists nothing at a 150% threshold.
	const row = ui.locator('.measurements .read', { hasText: /^\s*Branch 3\b/ });
	await expect(row).toContainText('111.11%');
	await expect(row.locator('.danger')).toHaveCount(1);
	await expect(ui.getByText(/reported at the/)).toHaveCount(0);
	await expect(
		ui.getByText('1 branch over rating, omitted by the 150% reporting threshold')
	).toBeVisible();
	await expect(ui.getByRole('list', { name: 'Map key' })).toContainText('Over its rating');
});

for (const reversed of [false, true]) {
	test(`an AC contingency reads a branch at its more loaded terminal${reversed ? ', written in reverse' : ''}`, async ({
		page
	}) => {
		await open(page, triangleAc(reversed));
		const ui = await inspectBranchOne(page, { ac: true, rating: 'a' });
		// Branch 3 rises from 65.89 to 71.94 MVA on 120 MVA: 54.91% to 59.95%.
		const row = ui.locator('.measurements .read', { hasText: /^\s*Branch 3\b/ });
		await expect(row).toContainText('65.9 → 71.9');
		await expect(row).toContainText('59.95%');
		await expect(row.locator('.danger')).toHaveCount(0);
		await expect(ui.getByText('Base case → post-contingency (MVA)')).toBeVisible();
	});
}

for (const reversed of [false, true]) {
	test(
		'AC ratings A and B stay attached to the limiting terminal' + (reversed ? ' in reverse' : ''),
		async ({ page }) => {
			await open(page, triangleAc(reversed));
			const ui = await inspectBranchOne(page, { ac: true, rating: 'b' });
			const row = ui.locator('.measurements .read', { hasText: /^\s*Branch 3\b/ });
			await expect(row).toContainText('51.39%');
			await row.getByRole('button').click();
			const values = page
				.getByRole('region', { name: 'Selected equipment' })
				.locator('.line-reading');
			await expect(values).toContainText('51.4%');
			await expect(values).toContainText('Base case, rating A 54.9%');
			await expect(values).toContainText('+6.05 MVA');
			await expect(values).toContainText('Rating B, limiting end 3');
			await expect(values).toContainText('140 MVA');
			await expect(values).toContainText(reversed ? '+1.09 / 0 MW' : '0 / +1.09 MW');
			const line = page.locator('.selected-branch-line');
			await expect(line).toBeVisible();
			const rect = (await line.boundingBox())!;
			// The pinned readout yields to the hover reading after clearing the selection.
			await page.mouse.move(rect.x + rect.width / 2, rect.y + rect.height / 2);
			await expect(page.locator('.deck-tooltip:visible')).toHaveCount(0);
			await page
				.getByRole('region', { name: 'Selected equipment' })
				.getByRole('button', { name: 'Clear', exact: true })
				.click();
			await expect(line).toHaveCount(0);
			const tip = await hover(page, { x: rect.x + rect.width / 2, y: rect.y + rect.height / 2 });
			await expect(tip).toContainText('71.9 MVA at bus 3');
			await expect(tip).toContainText('51.4% of 140 MVA');
			await expect(tip).toContainText('Base case 54.9% on rating A');
		}
	);
}

test('an AC branch outside the monitored voltage range has no implied loading', async ({
	page
}) => {
	await open(page, triangleAc(true));
	const ui = await inspectBranchOne(page, { ac: true, rating: 'b', minKv: 300 });
	const row = ui.locator('.measurements .read', { hasText: /^\s*Branch 3\b/ });
	await expect(row).toContainText('Unmonitored');
	await row.getByRole('button').click();
	const values = page.getByRole('region', { name: 'Selected equipment' }).locator('.line-reading');
	await expect(values).toContainText('Unmonitored');
	await expect(values).toContainText('71.9 MVA');
	await expect(values).not.toContainText('%');
	const line = page.locator('.selected-branch-line');
	await expect(line).toBeVisible();
	const rect = (await line.boundingBox())!;
	// The pinned readout yields to the hover reading after clearing the selection.
	await page.mouse.move(rect.x + rect.width / 2, rect.y + rect.height / 2);
	await expect(page.locator('.deck-tooltip:visible')).toHaveCount(0);
	await page
		.getByRole('region', { name: 'Selected equipment' })
		.getByRole('button', { name: 'Clear', exact: true })
		.click();
	await expect(line).toHaveCount(0);
	const tip = await hover(page, { x: rect.x + rect.width / 2, y: rect.y + rect.height / 2 });
	await expect(tip).toContainText('Unmonitored');
	await expect(tip).not.toContainText('%');
});

test('a contingency draws without a live solution', async ({ page }) => {
	// 600 MW of demand is beyond the 520 MW the two generators can supply, so
	// the optimal power flow has no solution. The study starts from the case's
	// dispatch and still solves.
	const text = CASE3_PLANNING.replace(' 2 1 90 30 ', ' 2 1 600 30 ');
	expect(text).not.toBe(CASE3_PLANNING);
	await open(page, text, CASE3_COORDS);
	await expect.poll(async () => (await arrows(page)).length).toBe(0);
	const ui = await inspectBranchOne(page);
	await expect.poll(async () => (await arrows(page)).length).toBe(2);
	const tip = await hover(page, base(await arrows(page)));
	await expect(tip).toContainText('Contingency 1');
	await expect(tip).toContainText('1 to 3');
	await ui.getByRole('button', { name: 'Close', exact: true }).click();
	await expect.poll(async () => (await arrows(page)).length).toBe(0);
});
