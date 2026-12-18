import { describe, expect, it } from 'vitest';
import { placeInspector, visibleMiddle } from '../src/lib/selection-anchor.js';

describe('visibleMiddle', () => {
	const view = { left: 0, top: 0, right: 800, bottom: 600 };
	it('clips a route to the map between the docks and below the scales', () => {
		const area = { left: 360, top: 120, right: 900, bottom: 500 };
		expect(
			visibleMiddle(
				[
					{ x: 0, y: 220 },
					{ x: 1200, y: 220 }
				],
				area
			)
		).toEqual({ x: 630, y: 220 });
		expect(
			visibleMiddle(
				[
					{ x: 500, y: -200 },
					{ x: 500, y: 1000 }
				],
				area
			)
		).toEqual({ x: 500, y: 310 });
	});
	it('is the middle of a path that is all in view', () => {
		expect(
			visibleMiddle(
				[
					{ x: 100, y: 100 },
					{ x: 300, y: 100 }
				],
				view
			)
		).toEqual({ x: 200, y: 100 });
	});

	it('measures the middle along the path, not between its ends', () => {
		// 100 px right, then 300 px down: halfway is 100 px down the second leg.
		expect(
			visibleMiddle(
				[
					{ x: 100, y: 100 },
					{ x: 200, y: 100 },
					{ x: 200, y: 400 }
				],
				view
			)
		).toEqual({ x: 200, y: 200 });
	});

	it('uses only the part of the path inside the view', () => {
		// The line runs 600 px past the right edge: its visible part is x 400 to 800.
		expect(
			visibleMiddle(
				[
					{ x: 400, y: 300 },
					{ x: 1400, y: 300 }
				],
				view
			)
		).toEqual({ x: 600, y: 300 });
	});

	it('joins the visible parts of a path that leaves the view and returns', () => {
		const point = visibleMiddle(
			[
				{ x: 700, y: 100 },
				{ x: 900, y: 100 },
				{ x: 900, y: 500 },
				{ x: 700, y: 500 }
			],
			view
		);
		// 100 px are visible on each leg; halfway is where the first leg leaves.
		expect(point).toEqual({ x: 800, y: 100 });
	});

	it("falls back to the path's own middle when none of it is in view", () => {
		expect(
			visibleMiddle(
				[
					{ x: 1000, y: 100 },
					{ x: 1200, y: 100 }
				],
				view
			)
		).toEqual({ x: 1100, y: 100 });
	});

	it('ignores points that did not project and needs two that did', () => {
		expect(
			visibleMiddle(
				[
					{ x: NaN, y: 0 },
					{ x: 100, y: 100 },
					{ x: 300, y: 100 }
				],
				view
			)
		).toEqual({ x: 200, y: 100 });
		expect(visibleMiddle([{ x: 100, y: 100 }], view)).toBeNull();
	});

	it('returns the point of a path with no length', () => {
		expect(
			visibleMiddle(
				[
					{ x: 50, y: 60 },
					{ x: 50, y: 60 }
				],
				view
			)
		).toEqual({ x: 50, y: 60 });
	});
});

describe('placeInspector', () => {
	const free = { left: 360, top: 60, right: 1400, bottom: 780 };

	it('goes to the right of the element, its top a little above it', () => {
		expect(placeInspector({ x: 600, y: 400 }, 312, 300, free)).toMatchObject({ x: 624, y: 360 });
	});

	it('goes to the left when the right has no room', () => {
		expect(placeInspector({ x: 1300, y: 400 }, 312, 300, free)).toMatchObject({ x: 964, y: 360 });
	});

	it('stays inside the free area from top to bottom', () => {
		expect(placeInspector({ x: 600, y: 70 }, 312, 300, free).y).toBe(60);
		expect(placeInspector({ x: 600, y: 770 }, 312, 300, free).y).toBe(480);
	});

	it('takes the larger space below or above when neither side has room', () => {
		const narrow = { left: 360, top: 60, right: 960, bottom: 780 };
		// Right would end at 1016 and left would start at 344.
		expect(placeInspector({ x: 680, y: 200 }, 312, 300, narrow)).toMatchObject({ x: 524, y: 224 });
		expect(placeInspector({ x: 680, y: 600 }, 312, 300, narrow)).toMatchObject({ x: 524, y: 276 });
	});

	it('limits the scroll area when no side fits the entire inspector', () => {
		const tight = { left: 360, top: 60, right: 960, bottom: 420 };
		const at = placeInspector({ x: 680, y: 240 }, 312, 300, tight);
		expect(at.x).toBeGreaterThanOrEqual(360);
		expect(at.x + 312).toBeLessThanOrEqual(960);
		expect(at.y).toBeGreaterThanOrEqual(60);
		expect(at.limit).toBe(156);
		expect(at.y).toBe(264);
		expect(at.y + at.limit).toBeLessThanOrEqual(420);
	});

	it('keeps the pointer at the selection when it hits the top or bottom margin', () => {
		expect(placeInspector({ x: 600, y: 80 }, 312, 300, free)).toMatchObject({
			y: 60,
			tip: 20,
			side: 'right'
		});
		expect(placeInspector({ x: 1200, y: 760 }, 312, 300, free)).toMatchObject({
			y: 480,
			tip: 280,
			side: 'left'
		});
	});
	it('never obscures a selected mark even in a narrow space between docks', () => {
		for (const width of [284, 420, 601, 840]) {
			const frame = { left: 312, top: 154, right: 312 + width, bottom: 491 };
			const w = Math.min(width, 312);
			for (let x = frame.left; x <= frame.right; x += 29) {
				for (let y = frame.top; y <= frame.bottom; y += 37) {
					const at = placeInspector({ x, y }, w, 470, frame);
					expect(at.x >= frame.left && at.x + w <= frame.right).toBe(true);
					expect(at.y >= frame.top && at.y + at.limit <= frame.bottom).toBe(true);
					expect(
						at.x >= x + 24 || at.x + w <= x - 24 || at.y >= y + 24 || at.y + at.limit <= y - 24
					).toBe(true);
				}
			}
		}
	});
	it('takes the top left corner of the free area with no anchor', () => {
		expect(placeInspector(null, 312, 300, free)).toMatchObject({ x: 360, y: 60 });
	});

	it('follows an element that has left the view to the nearest edge', () => {
		expect(placeInspector({ x: -500, y: 400 }, 312, 300, free).x).toBe(360);
		expect(placeInspector({ x: 5000, y: 400 }, 312, 300, free).x).toBe(1088);
	});
});
