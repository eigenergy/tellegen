/** One stop on a tour: a control to point at and a sentence about it. */
export interface TourStep {
	/** CSS selector of the control, such as `[data-tour="map"]`. A list is tried in
	 * order and the first control on screen wins, so a step can name a different
	 * control on a phone. Leave it out for a card in the middle of the screen. */
	target?: string | readonly string[];
	/** A few words. */
	title: string;
	/** One short sentence. */
	body: string;
	/** Side of the control the card prefers; it moves when that side has no room. */
	placement?: TourPlacement;
}

export type TourPlacement = 'top' | 'bottom' | 'left' | 'right';
export type TourOutcome = 'done' | 'skipped';

/** `localStorage` key that records how a visitor left tour `id`. */
export const tourKey = (id: string): string => `tellegen.tour.${id}`;
/** Set this key to `off` and no tour starts by itself; "Show tour" still works.
 * Browser tests seed it so the overlay stays out of their way. */
export const TOURS_OFF_KEY = 'tellegen.tours';

/** The subset of `Storage` a tour uses. */
export interface TourStorage {
	getItem(key: string): string | null;
	setItem(key: string, value: string): void;
}

/** The browser's `localStorage`, or null where it is missing or blocked. */
export function browserTourStorage(): TourStorage | null {
	try {
		return typeof localStorage === 'undefined' ? null : localStorage;
	} catch {
		return null;
	}
}

/** Tours that have started by themselves in this page session. Without storage
 * this is all that stops a tour from starting again on every page. */
const startedThisSession = new Set<string>();

/** Whether tour `id` should start by itself: never seen in this browser, tours not
 * turned off, and not already started in this session. */
export function shouldAutoStart(id: string, storage: TourStorage | null): boolean {
	if (startedThisSession.has(id)) return false;
	if (!storage) return true;
	try {
		return storage.getItem(TOURS_OFF_KEY) !== 'off' && storage.getItem(tourKey(id)) === null;
	} catch {
		return true;
	}
}

/** Note that tour `id` has started by itself, so it does not start again this session. */
export const noteAutoStart = (id: string): void => void startedThisSession.add(id);
/** For tests: forget which tours started this session. */
export const resetTourSession = (): void => startedThisSession.clear();

/** Whether an element is on screen: rendered, with a size, and at least partly in view. */
export function isShown(element: Element | null): element is Element {
	if (!element || !element.isConnected) return false;
	const rect = element.getBoundingClientRect();
	if (rect.width < 1 || rect.height < 1) return false;
	if (typeof window !== 'undefined') {
		if (rect.bottom <= 0 || rect.right <= 0) return false;
		if (rect.top >= window.innerHeight || rect.left >= window.innerWidth) return false;
		const style = getComputedStyle(element);
		if (style.visibility === 'hidden' || Number(style.opacity) === 0) return false;
	}
	return true;
}

/** The first of a step's targets that is on screen. */
export function findTarget(
	step: TourStep,
	query: (selector: string) => Element | null = (s) => document.querySelector(s)
): Element | null {
	const selectors = step.target === undefined ? [] : [step.target].flat();
	for (const selector of selectors) {
		const element = query(selector);
		if (isShown(element)) return element;
	}
	return null;
}

/** A step with no target is always available; one with a target only while that
 * target is on screen. */
export type TourLocate = (step: TourStep) => Element | null;

/** Where a tour is and where it can go. Steps whose target is not on screen are
 * left out when the tour moves, so a control a phone hides is never pointed at. */
export class TourState {
	/** The step on screen, or -1 when the tour is closed. */
	index = $state(-1);
	/** Steps available when the tour last moved, for the counter. */
	available = $state.raw<number[]>([]);
	#id: () => string;
	#steps: () => readonly TourStep[];
	#locate: TourLocate;
	#storage: () => TourStorage | null;

	constructor(
		id: string | (() => string),
		steps: () => readonly TourStep[],
		options: { locate?: TourLocate; storage?: () => TourStorage | null } = {}
	) {
		this.#id = typeof id === 'function' ? id : () => id;
		this.#steps = steps;
		this.#locate = options.locate ?? ((step) => findTarget(step));
		this.#storage = options.storage ?? browserTourStorage;
	}

	get id(): string {
		return this.#id();
	}
	get active(): boolean {
		return this.index >= 0;
	}
	get step(): TourStep | null {
		return this.#steps()[this.index] ?? null;
	}
	/** 1-based position among the available steps, and how many there are. */
	get position(): { at: number; of: number } {
		return {
			at: this.available.indexOf(this.index) + 1,
			of: this.available.length
		};
	}
	get isLast(): boolean {
		return this.available.at(-1) === this.index;
	}

	#refresh(): number[] {
		const steps = this.#steps();
		const available = steps.flatMap((step, i) =>
			step.target === undefined || this.#locate(step) ? [i] : []
		);
		this.available = available;
		return available;
	}

	/** Open at the first available step. Returns false when no step is available. */
	start(): boolean {
		const first = this.#refresh()[0];
		if (first === undefined) return false;
		this.index = first;
		return true;
	}
	/** The next available step, or the end of the tour after the last. */
	next(): void {
		if (!this.active) return;
		const after = this.#refresh().find((i) => i > this.index);
		if (after === undefined) this.finish('done');
		else this.index = after;
	}
	/** The previous available step; nothing on the first. */
	back(): void {
		if (!this.active) return;
		const before = this.#refresh()
			.filter((i) => i < this.index)
			.at(-1);
		if (before !== undefined) this.index = before;
	}
	/** Close the tour and remember how it ended, so it does not start by itself again. */
	finish(outcome: TourOutcome): void {
		if (!this.active) return;
		this.index = -1;
		try {
			this.#storage()?.setItem(tourKey(this.id), outcome);
		} catch {
			// Storage is full or blocked: the session note still stops a repeat.
		}
	}
}

export interface TourRect {
	top: number;
	left: number;
	width: number;
	height: number;
}

/** Where the card goes: beside the target on the preferred side if it fits, else
 * on the first side that fits, else in the top right corner of the target's
 * visible part (a target as big as the map), or centred when there is no target. The
 * card always stays `margin` inside the viewport. */
export function placeCard(
	target: TourRect | null,
	card: { width: number; height: number },
	viewport: { width: number; height: number },
	placement: TourPlacement = 'bottom',
	/** Bands the page's own chrome covers, such as a header or a phone's bottom sheet. */
	insets: { top: number; bottom: number } = { top: 0, bottom: 0 },
	gap = 12,
	margin = 12
): { top: number; left: number; side: TourPlacement | 'over' | 'center' } {
	const clamp = (value: number, low: number, high: number) =>
		Math.max(low, Math.min(value, Math.max(low, high)));
	const fitX = (left: number) => clamp(left, margin, viewport.width - card.width - margin);
	// A card beside a control keeps clear of the header too.
	const fitY = (top: number) =>
		clamp(top, insets.top + margin, viewport.height - card.height - margin);
	if (!target) {
		return {
			top: fitY((viewport.height - card.height) / 2),
			left: fitX((viewport.width - card.width) / 2),
			side: 'center'
		};
	}
	const t = target;
	const midX = t.left + t.width / 2 - card.width / 2;
	const midY = t.top + t.height / 2 - card.height / 2;
	const room = {
		bottom: viewport.height - (t.top + t.height) - gap - margin >= card.height,
		top: t.top - gap - margin >= card.height,
		right: viewport.width - (t.left + t.width) - gap - margin >= card.width,
		left: t.left - gap - margin >= card.width
	};
	// After the preferred side, the roomier of below and above: on a phone that keeps
	// the card off the controls further down the sheet.
	const below = viewport.height - insets.bottom - (t.top + t.height);
	const above = t.top - insets.top;
	const vertical: TourPlacement[] = below >= above ? ['bottom', 'top'] : ['top', 'bottom'];
	const order: TourPlacement[] = [placement, ...vertical, 'right', 'left'];
	const side = order.find((s) => room[s]);
	if (side === 'bottom') return { top: t.top + t.height + gap, left: fitX(midX), side };
	if (side === 'top') return { top: t.top - gap - card.height, left: fitX(midX), side };
	if (side === 'right') return { top: fitY(midY), left: t.left + t.width + gap, side };
	if (side === 'left') return { top: fitY(midY), left: t.left - gap - card.width, side };
	// No side has room: sit in the top right corner of the part of the target in
	// view and clear of the header, so the panels on the left stay uncovered.
	const top = Math.max(t.top, insets.top);
	const bottom = Math.min(t.top + t.height, viewport.height - insets.bottom);
	const left = Math.max(t.left, 0);
	const right = Math.min(t.left + t.width, viewport.width);
	return {
		top: fitY(top + margin * 2),
		// On a narrow screen there is no corner to speak of: centre it.
		left: fitX(
			right - left < card.width * 2
				? (left + right - card.width) / 2
				: right - card.width - margin * 2
		),
		side: top < bottom && left < right ? 'over' : 'center'
	};
}
