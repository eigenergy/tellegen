import { describe, expect, it } from 'vitest';
import { BUS_PLACEMENT_RADIUS, nearestWithin } from '../src/lib/bus-placement.js';

describe('bus placement', () => {
	const points: [string, [number, number] | null][] = [
		['a', [100, 100]],
		['b', [130, 100]],
		['hidden', null]
	];
	const at = (p: (typeof points)[number]) => p[1];

	it('takes the nearest point within reach', () => {
		expect(nearestWithin(points, at, 110, 100, 24)?.[0]).toBe('a');
		expect(nearestWithin(points, at, 120, 100, 24)?.[0]).toBe('b');
	});

	it('takes nothing beyond reach or off screen', () => {
		expect(nearestWithin(points, at, 100, 140, 24)).toBeNull();
		expect(nearestWithin([], at, 0, 0, 24)).toBeNull();
	});

	it('reaches further for a fingertip than for a mouse', () => {
		expect(BUS_PLACEMENT_RADIUS.coarse).toBeGreaterThan(BUS_PLACEMENT_RADIUS.fine);
		expect(nearestWithin(points, at, 100, 130, BUS_PLACEMENT_RADIUS.fine)).toBeNull();
		expect(nearestWithin(points, at, 100, 130, BUS_PLACEMENT_RADIUS.coarse)?.[0]).toBe('a');
	});
});
