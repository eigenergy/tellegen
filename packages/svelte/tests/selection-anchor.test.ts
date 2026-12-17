import { describe, expect, it } from 'vitest';
import { placeCard, visibleMiddle } from '../src/lib/selection-anchor.js';

describe('visibleMiddle', () => {
	it('is the middle of a path that is all in view', () => {
		expect(
			visibleMiddle(
				[
					{ x: 100, y: 100 },
					{ x: 300, y: 100 }
				],
				800,
				600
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
				800,
				600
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
				800,
				600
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
			800,
			600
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
				800,
				600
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
				800,
				600
			)
		).toEqual({ x: 200, y: 100 });
		expect(visibleMiddle([{ x: 100, y: 100 }], 800, 600)).toBeNull();
	});

	it('returns the point of a path with no length', () => {
		expect(
			visibleMiddle(
				[
					{ x: 50, y: 60 },
					{ x: 50, y: 60 }
				],
				800,
				600
			)
		).toEqual({ x: 50, y: 60 });
	});
});

describe('placeCard', () => {
	const free = { left: 360, top: 60, right: 1400, bottom: 780 };

	it('goes to the right of the element, its top a little above it', () => {
		expect(placeCard({ x: 600, y: 400 }, 312, 300, free)).toEqual({ x: 624, y: 360 });
	});

	it('goes to the left when the right has no room', () => {
		expect(placeCard({ x: 1300, y: 400 }, 312, 300, free)).toEqual({ x: 964, y: 360 });
	});

	it('stays inside the free area from top to bottom', () => {
		expect(placeCard({ x: 600, y: 70 }, 312, 300, free).y).toBe(60);
		expect(placeCard({ x: 600, y: 770 }, 312, 300, free).y).toBe(480);
	});

	it('goes below, then above, when neither side has room', () => {
		const narrow = { left: 360, top: 60, right: 960, bottom: 780 };
		// Right would end at 1016 and left would start at 344.
		expect(placeCard({ x: 680, y: 200 }, 312, 300, narrow)).toEqual({ x: 524, y: 224 });
		expect(placeCard({ x: 680, y: 600 }, 312, 300, narrow)).toEqual({ x: 524, y: 276 });
	});

	it('keeps inside the free area when nothing fits', () => {
		const tight = { left: 360, top: 60, right: 960, bottom: 420 };
		const at = placeCard({ x: 680, y: 240 }, 312, 300, tight);
		expect(at.x).toBeGreaterThanOrEqual(360);
		expect(at.x + 312).toBeLessThanOrEqual(960);
		expect(at.y).toBeGreaterThanOrEqual(60);
		expect(at.y + 300).toBeLessThanOrEqual(420);
	});

	it('takes the top left corner of the free area with no anchor', () => {
		expect(placeCard(null, 312, 300, free)).toEqual({ x: 360, y: 60 });
	});

	it('follows an element that has left the view to the nearest edge', () => {
		expect(placeCard({ x: -500, y: 400 }, 312, 300, free).x).toBe(360);
		expect(placeCard({ x: 5000, y: 400 }, 312, 300, free).x).toBe(1088);
	});
});
