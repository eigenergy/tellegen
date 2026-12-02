import { beforeEach, describe, expect, it } from 'vitest';
import {
	TOURS_OFF_KEY,
	TourState,
	noteAutoStart,
	placeCard,
	resetTourSession,
	shouldAutoStart,
	tourKey,
	type TourStep,
	type TourStorage
} from '../src/lib/tour.svelte.js';

class MemoryStorage implements TourStorage {
	items = new Map<string, string>();
	getItem(key: string) {
		return this.items.get(key) ?? null;
	}
	setItem(key: string, value: string) {
		this.items.set(key, value);
	}
}

const STEPS: TourStep[] = [
	{ target: '#case', title: 'Case', body: 'Pick a case.' },
	{ target: '#lookup', title: 'Lookup', body: 'Find a bus.' },
	{ target: ['#commands', '#menu'], title: 'Commands', body: 'Search.' }
];

/** A page where only the listed selectors are on screen. */
const page =
	(...shown: string[]) =>
	(step: TourStep) =>
		[step.target ?? []].flat().some((s) => shown.includes(s)) ? ({} as Element) : null;

describe('first visit', () => {
	beforeEach(() => resetTourSession());

	it('starts a tour nobody has seen, once per session', () => {
		const storage = new MemoryStorage();
		expect(shouldAutoStart('workspace', storage)).toBe(true);
		noteAutoStart('workspace');
		expect(shouldAutoStart('workspace', storage)).toBe(false);
		expect(shouldAutoStart('uae', storage)).toBe(true);
	});

	it('does not start again after it was finished or skipped', () => {
		const storage = new MemoryStorage();
		for (const outcome of ['done', 'skipped'] as const) {
			const tour = new TourState('t', () => STEPS, {
				locate: page('#case'),
				storage: () => storage
			});
			tour.start();
			tour.finish(outcome);
			expect(storage.getItem(tourKey('t'))).toBe(outcome);
			resetTourSession();
			expect(shouldAutoStart('t', storage)).toBe(false);
		}
	});

	it('does not start when tours are turned off, as browser tests do', () => {
		const storage = new MemoryStorage();
		storage.setItem(TOURS_OFF_KEY, 'off');
		expect(shouldAutoStart('workspace', storage)).toBe(false);
	});

	it('starts once without storage, and survives storage that throws', () => {
		expect(shouldAutoStart('x', null)).toBe(true);
		noteAutoStart('x');
		expect(shouldAutoStart('x', null)).toBe(false);
		const broken: TourStorage = {
			getItem: () => {
				throw new Error('blocked');
			},
			setItem: () => {
				throw new Error('blocked');
			}
		};
		expect(shouldAutoStart('y', broken)).toBe(true);
		const tour = new TourState('y', () => STEPS, { locate: page('#case'), storage: () => broken });
		tour.start();
		expect(() => tour.finish('done')).not.toThrow();
		expect(tour.active).toBe(false);
	});
});

describe('moving through a tour', () => {
	it('replays from the first step after it was finished', () => {
		const storage = new MemoryStorage();
		const tour = new TourState('t', () => STEPS, {
			locate: page('#case', '#lookup', '#commands'),
			storage: () => storage
		});
		tour.start();
		tour.next();
		tour.next();
		expect(tour.isLast).toBe(true);
		tour.next();
		expect(tour.active).toBe(false);
		expect(storage.getItem(tourKey('t'))).toBe('done');
		expect(tour.start()).toBe(true);
		expect(tour.index).toBe(0);
		expect(tour.position).toEqual({ at: 1, of: 3 });
	});

	it('leaves out a step whose control is missing and counts only the rest', () => {
		const tour = new TourState('t', () => STEPS, {
			locate: page('#case', '#menu'),
			storage: () => null
		});
		tour.start();
		tour.next();
		expect(tour.step?.title).toBe('Commands');
		expect(tour.position).toEqual({ at: 2, of: 2 });
		tour.back();
		expect(tour.step?.title).toBe('Case');
		tour.back();
		expect(tour.index).toBe(0);
	});

	it('does not open when no step can be shown, but always shows a step with no target', () => {
		const none = new TourState('t', () => STEPS, { locate: page(), storage: () => null });
		expect(none.start()).toBe(false);
		expect(none.active).toBe(false);
		const intro = new TourState('t', () => [{ title: 'Hello', body: 'Welcome.' }, ...STEPS], {
			locate: page(),
			storage: () => null
		});
		expect(intro.start()).toBe(true);
		expect(intro.isLast).toBe(true);
	});
});

describe('card placement', () => {
	const viewport = { width: 1440, height: 900 };
	const card = { width: 320, height: 150 };

	it('goes on the preferred side when it fits', () => {
		const target = { top: 100, left: 40, width: 500, height: 40 };
		expect(placeCard(target, card, viewport, 'right').side).toBe('right');
		expect(placeCard(target, card, viewport).side).toBe('bottom');
	});

	it('moves to a side with room and stays inside the window', () => {
		const corner = { top: 10, left: 1300, width: 120, height: 40 };
		const place = placeCard(corner, card, viewport, 'right');
		expect(place.side).toBe('bottom');
		expect(place.left + card.width).toBeLessThanOrEqual(viewport.width - 12);
	});

	it('sits over a control as big as the window, below the header', () => {
		const map = { top: 0, left: 0, width: 1440, height: 900 };
		const place = placeCard(map, card, viewport, 'bottom', { top: 64, bottom: 0 });
		expect(place.side).toBe('over');
		expect(place.top).toBeGreaterThanOrEqual(64);
	});

	it('centres the card when the control is missing', () => {
		const place = placeCard(null, card, viewport);
		expect(place).toEqual({ top: 375, left: 560, side: 'center' });
	});
});
