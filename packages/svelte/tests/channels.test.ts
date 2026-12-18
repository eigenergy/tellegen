import { describe, expect, it } from 'vitest';
import {
	CHANNEL_MAX,
	CHANNEL_MIN,
	FILL_MIN,
	channelScale,
	channelWidth,
	fillWidth,
	medianSpan
} from '../src/lib/channels.js';
import { branchWidth } from '../src/lib/colors.js';

describe('channelWidth', () => {
	it('gives a line without a rating no channel', () => {
		for (const rating of [0, -5, NaN, Infinity, null, undefined])
			expect(channelWidth(rating)).toBe(0);
	});
	it('widens with the rating between its two bounds', () => {
		expect(channelWidth(10)).toBe(CHANNEL_MIN);
		expect(channelWidth(100)).toBeCloseTo(5.5);
		expect(channelWidth(400)).toBeCloseTo(11);
		expect(channelWidth(5000)).toBe(CHANNEL_MAX);
		expect(channelWidth(250)).toBeGreaterThan(channelWidth(100));
	});
});

describe('fillWidth', () => {
	it('fills the channel in proportion to the loading', () => {
		expect(fillWidth(10, 0.5)).toBe(5);
		expect(fillWidth(10, 1)).toBe(10);
	});
	it('keeps a lightly loaded line visible', () => {
		expect(fillWidth(10, 0)).toBe(FILL_MIN);
		expect(fillWidth(10, NaN)).toBe(FILL_MIN);
	});
	it('spills past the channel over the rating, up to a bound', () => {
		expect(fillWidth(10, 1.3)).toBe(13);
		expect(fillWidth(10, 9)).toBe(16);
	});
	it('falls back to the plain stroke without a channel', () => {
		expect(fillWidth(0, 0.4)).toBe(branchWidth(0.4));
	});
});

describe('medianSpan', () => {
	const line = (x0: number, x1: number) => ({
		path: [[x0, 0] as [number, number], [x1, 0] as [number, number]]
	});
	it('is the middle end-to-end length, ignoring lines without one', () => {
		expect(medianSpan([line(0, 1), line(0, 3), line(0, 2), { path: [] }, line(4, 4)])).toBe(2);
		expect(medianSpan([])).toBe(0);
	});
	it('measures a line as the projection draws it', () => {
		const along = { path: [[0, 60] as [number, number], [1, 60] as [number, number]] };
		const up = { path: [[0, 59.5] as [number, number], [0, 60.5] as [number, number]] };
		expect(medianSpan([along])).toBeCloseTo(1);
		expect(medianSpan([up])).toBeCloseTo(2);
	});
});

describe('channelScale', () => {
	it('opens channels as the view closes in, within bounds', () => {
		const span = 0.1;
		expect(channelScale(3, span)).toBe(0.3);
		expect(channelScale(9, span)).toBeGreaterThan(channelScale(8, span));
		expect(channelScale(14, span)).toBe(1.5);
	});
	it('draws at full scale for a network without a measurable line', () => {
		expect(channelScale(5, 0)).toBe(1);
	});
});
