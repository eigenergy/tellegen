import { describe, expect, it } from 'vitest';
import type { NetworkBranch } from '@tellegen/engine';
import { CHANNEL_TRACK, FILL_MIN, channelWidth } from '../src/lib/channels.js';
import { branchColor } from '../src/lib/colors.js';
import { SELECTED_MIN, bandProps, lineStroke, plainStroke } from '../src/lib/line-stroke.js';
import { markColor } from '../src/lib/network-marks.js';

const line = { status: 1 } as NetworkBranch;
const open = { status: 0 } as NetworkBranch;
const base = { theme: 'light', scale: 1, minPixels: FILL_MIN } as const;
/** Widths on screen: the fill, the fill with the change ink, and the stroke. */
const screen = (s: ReturnType<typeof lineStroke>, scale = 1) => {
	const outer = s.width * scale;
	return { fill: s.bands[0] * outer, edge: s.bands[1] * outer, outer };
};

describe('plainStroke', () => {
	it('is one colour across a width that holds on screen at any scale', () => {
		const s = plainStroke(3, [1, 2, 3, 255], 0.5);
		expect(s.width * 0.5).toBe(3);
		expect(s.bands).toEqual([1, 1]);
		expect(s.color).toEqual([1, 2, 3, 255]);
		expect(s.trackColor[3]).toBe(0);
	});
});

describe('lineStroke', () => {
	it('fills a rated line’s channel by its loading and leaves the rest as track', () => {
		// A 100 MW rating draws a 5.5 px channel.
		const s = lineStroke(line, { ...base, loading: 0.4, rating: 100 });
		const px = screen(s);
		expect(px.outer).toBeCloseTo(5.5);
		expect(px.fill).toBeCloseTo(2.2);
		expect(px.edge).toBeCloseTo(px.fill);
		expect(s.color).toEqual(branchColor(0.4, true));
		expect(s.trackColor).toEqual(CHANNEL_TRACK.light);
		expect(s.edgeColor[3]).toBe(0);
	});

	it('spills past the channel over the rating, with no track left', () => {
		const s = lineStroke(line, { ...base, loading: 1.3, rating: 100 });
		expect(screen(s).outer).toBeCloseTo(1.3 * 5.5);
		expect(s.bands).toEqual([1, 1]);
	});

	it('scales the channel and keeps the thinnest fill on screen', () => {
		const s = lineStroke(line, {
			...base,
			scale: 0.3,
			loading: 0.05,
			rating: 100
		});
		const px = screen(s, 0.3);
		expect(px.outer).toBeCloseTo(5.5 * 0.3);
		expect(px.fill).toBeCloseTo(FILL_MIN);
	});

	it('gives a line without a rating, or out of service, no track', () => {
		for (const s of [
			lineStroke(line, { ...base, scale: 0.3, loading: 0.4, rating: 0 }),
			lineStroke(open, { ...base, scale: 0.3, loading: 0, rating: 100 })
		]) {
			expect(s.bands).toEqual([1, 1]);
			expect(s.trackColor[3]).toBe(0);
		}
		// The same width on screen at every scale.
		const wide = lineStroke(line, { ...base, loading: 0.4, rating: 0 });
		const small = lineStroke(line, {
			...base,
			scale: 0.3,
			loading: 0.4,
			rating: 0
		});
		expect(small.width * 0.3).toBeCloseTo(wide.width);
	});

	it('draws the selected line in the selection colour, wide enough to read', () => {
		const blue = [10, 20, 30, 255] as [number, number, number, number];
		const s = lineStroke(line, {
			...base,
			scale: 0.3,
			loading: 0.05,
			rating: 100,
			selected: blue
		});
		expect(s.color).toEqual(blue);
		expect(screen(s, 0.3).fill).toBeCloseTo(SELECTED_MIN);
	});

	it('shows a gain as an edge beside the fill and tints the track', () => {
		// 0.3 before, 50 MW more on 100 MW: 0.8 after.
		const s = lineStroke(line, {
			...base,
			loading: 0.3,
			rating: 100,
			mark: { change: 50 },
			markScale: 50
		});
		const px = screen(s);
		expect(px.fill).toBeCloseTo(0.3 * 5.5);
		expect(px.edge).toBeCloseTo(0.8 * 5.5);
		expect(px.outer).toBeCloseTo(5.5);
		expect(s.edgeColor).toEqual(markColor('light', 'more'));
		expect(s.trackColor.slice(0, 3)).toEqual(markColor('light', 'more').slice(0, 3));
		expect(s.trackColor[3]).toBe(220);
	});

	it('shows a loss as the part of the fill that would be freed', () => {
		const s = lineStroke(line, {
			...base,
			loading: 0.8,
			rating: 100,
			mark: { change: -50 },
			markScale: 100
		});
		const px = screen(s);
		expect(px.fill).toBeCloseTo(0.3 * 5.5);
		expect(px.edge).toBeCloseTo(0.8 * 5.5);
		expect(s.edgeColor).toEqual(markColor('light', 'less'));
		expect(s.trackColor[3]).toBeLessThan(220);
	});

	it('follows the rating in force', () => {
		// 50 MW is an eighth of 400: 0.3 → 0.425 of an 11 px channel.
		const s = lineStroke(line, {
			...base,
			loading: 0.3,
			rating: 400,
			mark: { change: 50 },
			markScale: 50
		});
		expect(screen(s).outer).toBeCloseTo(11);
		expect(screen(s).edge).toBeCloseTo(0.425 * 11);
	});

	it('spills a line the change pushes past its rating, in the overload ink', () => {
		const s = lineStroke(line, {
			...base,
			loading: 0.9,
			rating: 100,
			mark: { change: 40, state: 'over' },
			markScale: 40
		});
		const px = screen(s);
		expect(px.edge).toBeCloseTo(1.3 * 5.5);
		expect(px.outer).toBeCloseTo(px.edge);
		expect(s.edgeColor).toEqual(markColor('light', 'over'));
	});

	it('draws no edge for a change too small to see, and keeps the tint', () => {
		const s = lineStroke(line, {
			...base,
			scale: 0.3,
			loading: 0.3,
			rating: 100,
			mark: { change: 2 },
			markScale: 50
		});
		expect(s.edgeColor[3]).toBe(0);
		expect(s.bands[1]).toBeCloseTo(s.bands[0]);
		expect(s.trackColor[3]).toBeGreaterThan(0);
		// The tint shows either side of the thinnest fill.
		expect(screen(s, 0.3).outer).toBeGreaterThanOrEqual(FILL_MIN + 2);
	});

	it('tints a line without a rating as wide as its share of the change', () => {
		const at = (scale: number, change: number) =>
			screen(
				lineStroke(line, {
					...base,
					scale,
					loading: 0,
					rating: 0,
					mark: { change },
					markScale: 50
				}),
				scale
			);
		expect(at(1, 50).outer).toBeCloseTo(9);
		expect(at(0.3, 50).outer).toBeCloseTo(9);
		expect(at(1, 5).outer).toBeLessThan(at(1, 50).outer);
		expect(at(1, 50).edge).toBeCloseTo(at(1, 50).fill);
	});

	it('draws nothing on a line the mark takes out of service', () => {
		const s = lineStroke(line, {
			...base,
			loading: 0.4,
			rating: 100,
			mark: { change: -40, state: 'out' },
			markScale: 40
		});
		expect([s.color[3], s.edgeColor[3], s.trackColor[3]]).toEqual([0, 0, 0]);
	});

	it('keeps a line out of service empty when it is selected', () => {
		const s = lineStroke(line, {
			...base,
			loading: 0.4,
			rating: 100,
			mark: { change: 0, state: 'out' },
			selected: [10, 20, 30, 255]
		});
		expect([s.color[3], s.edgeColor[3], s.trackColor[3]]).toEqual([0, 0, 0]);
	});

	// A branch of a contingency: 66.667 MW in the study's base case and 100 MW
	// after the outage, on the 110 MW the study screened against.
	const reading = (pre: number, post: number, rating: number) => ({
		flow: {
			branch: 3,
			mw: post,
			pt: -post,
			loading: post / rating,
			loading_info: {
				basis: 'mw' as const,
				rating_source: 'stated' as const,
				rating
			}
		},
		before: pre / rating,
		beforeSize: pre
	});

	it('draws a reading at its own loading and rating, not the live ones', () => {
		// The live solution has the line at 35% of 250 MW. Neither is drawn.
		const s = lineStroke(line, {
			...base,
			loading: 0.35,
			rating: 250,
			mark: { change: 33.333, reading: reading(66.667, 100, 110) },
			markScale: 33.333
		});
		const channel = channelWidth(110);
		const px = screen(s);
		expect(px.outer).toBeCloseTo(channel);
		expect(px.fill).toBeCloseTo((66.667 / 110) * channel, 4);
		expect(px.edge).toBeCloseTo((100 / 110) * channel, 4);
		expect(s.edgeColor).toEqual(markColor('light', 'more'));
		// 90.9% after the outage is in the warning range.
		expect(s.color).toEqual(branchColor(100 / 110, true));
		expect(s.color).not.toEqual(branchColor(66.667 / 110, true));
	});

	it('draws a reading that barely moves as a solved line, with no change ink', () => {
		const s = lineStroke(line, {
			...base,
			loading: 0.9,
			rating: 250,
			mark: { change: 0.2, reading: reading(40, 40.2, 100) },
			markScale: 50
		});
		expect(s.edgeColor[3]).toBe(0);
		expect(s.trackColor).toEqual(CHANNEL_TRACK.light);
		expect(screen(s).fill).toBeCloseTo(0.402 * channelWidth(100), 4);
	});

	it('clears a base-case overload when the contingency relieves it', () => {
		const s = lineStroke(line, {
			...base,
			loading: 1.12,
			rating: 200,
			mark: { change: -45, reading: reading(120, 75, 100) },
			markScale: 45
		});
		expect(s.color).toEqual(branchColor(0.75, true));
		expect(s.edgeColor).toEqual(markColor('light', 'less'));
	});
});

describe('bandProps', () => {
	it('reads each band from the line’s stroke', () => {
		const extension = {} as never;
		const stroke = lineStroke(line, { ...base, loading: 0.4, rating: 100 });
		const props = bandProps(extension, () => stroke);
		expect(props.extensions).toEqual([extension]);
		expect(props.getBands(line)).toBe(stroke.bands);
		expect(props.getEdgeColor(line)).toBe(stroke.edgeColor);
		expect(props.getTrackColor(line)).toBe(stroke.trackColor);
	});
});
