import { flushSync, untrack } from 'svelte';
import { afterAll, afterEach, beforeAll, describe, expect, it, vi } from 'vitest';
import { answerShow, LearnMoreState } from '../src/lib/learn/state.svelte';
import { PanelLayout, type PanelRegistration } from '../src/lib/panels.svelte';
import type { LearnNoteEntry } from '../src/lib/learn/types';

const entry = (id: string): LearnNoteEntry => ({
	id,
	load: () => Promise.reject(new Error('not loaded in this test'))
});
const NOTES = ['dcopf', 'acpf', 'synth'].map(entry);

function registration(id: string, open: () => boolean, setOpen: (value: boolean) => void) {
	return {
		id,
		title: id,
		side: 'right',
		order: 30,
		width: 440,
		get open() {
			return open();
		},
		setOpen,
		children: (() => {}) as unknown as PanelRegistration['children']
	} satisfies PanelRegistration;
}

// The layout remembers the control that opened a panel; with no document there is none.
beforeAll(() => {
	vi.stubGlobal('HTMLElement', class {});
	vi.stubGlobal('SVGElement', class {});
});
afterAll(() => {
	vi.unstubAllGlobals();
});

let stops: (() => void)[] = [];
afterEach(() => {
	for (const stop of stops) stop();
	stops = [];
});

/** What `LearnMore` does around `show`: it answers the call, and it registers the panel,
 * open as the state is, while it has a note to show. The answer runs first here, so it
 * must wait for the registration. */
function mount(learn: LearnMoreState, layout: PanelLayout) {
	const calculation = $state({ formulation: null as string | null });
	const opened: string[] = [];
	stops.push(
		$effect.root(() => {
			const id = $derived(learn.noteFor(calculation.formulation));
			const shown = $derived(id !== null);
			$effect(() => {
				if (answerShow(learn, layout, id)) opened.push(id!);
			});
			$effect(() => {
				if (!shown) return;
				return untrack(() =>
					layout.register(
						registration(
							'learn-more',
							() => learn.open,
							(value) => (learn.open = value)
						)
					)
				);
			});
		})
	);
	flushSync();
	return { opened, calculation };
}

function setup() {
	const learn = new LearnMoreState();
	learn.notes = NOTES;
	const layout = new PanelLayout();
	return { learn, layout };
}

const panel = (layout: PanelLayout) => layout.panels.find((p) => p.id === 'learn-more');

describe('LearnMoreState.show', () => {
	it('opens a note with no grid open, once the panel registers for it', () => {
		const { learn, layout } = setup();
		const { opened } = mount(learn, layout);
		expect(panel(layout)).toBeUndefined();

		learn.show('synth');
		flushSync();
		expect(opened).toEqual(['synth']);
		expect(layout.visible('learn-more')).toBe(true);
		expect(learn.open).toBe(true);
		expect(learn.asked).toBe(false);
		expect(learn.noteFor(null)).toBe('synth');
	});

	it("shows the note over the page's and the calculation's until the panel closes", () => {
		const { learn, layout } = setup();
		learn.pinned = 'acpf';
		const { opened, calculation } = mount(learn, layout);
		calculation.formulation = 'dcopf';
		flushSync();
		expect(learn.noteFor('dcopf')).toBe('acpf');

		learn.show('synth');
		flushSync();
		expect(opened).toEqual(['synth']);
		expect(learn.noteFor('dcopf')).toBe('synth');

		layout.close(panel(layout)!);
		flushSync();
		expect(learn.showing).toBeNull();
		expect(learn.noteFor('dcopf')).toBe('acpf');
		expect(panel(layout)).toBeDefined();
	});

	it('lets the panel go with the note when no grid is open', () => {
		const { learn, layout } = setup();
		mount(learn, layout);
		learn.show('synth');
		flushSync();
		layout.close(panel(layout)!);
		flushSync();
		expect(learn.noteFor(null)).toBeNull();
		expect(panel(layout)).toBeUndefined();
	});

	it('brings an open panel to the front on each call', () => {
		const { learn, layout } = setup();
		const { opened, calculation } = mount(learn, layout);
		calculation.formulation = 'dcopf';
		flushSync();
		layout.show('learn-more');
		let other = false;
		layout.register(
			registration(
				'details',
				() => other,
				(value) => (other = value)
			)
		);
		layout.show('details');
		expect(layout.visible('learn-more')).toBe(false);

		learn.show('dcopf');
		flushSync();
		expect(layout.visible('learn-more')).toBe(true);
		layout.show('details');
		learn.show('dcopf');
		flushSync();
		expect(opened).toEqual(['dcopf', 'dcopf']);
		expect(layout.visible('learn-more')).toBe(true);
	});

	it('opens nothing for a note the page does not have', () => {
		const { learn, layout } = setup();
		const { opened, calculation } = mount(learn, layout);
		calculation.formulation = 'dcopf';
		flushSync();

		learn.show('missing');
		flushSync();
		expect(opened).toEqual([]);
		expect(learn.open).toBe(false);
		expect(learn.asked).toBe(false);
		expect(learn.showing).toBeNull();
		expect(learn.noteFor('dcopf')).toBe('dcopf');
	});

	it('waits for the page to mount its panel', () => {
		const learn = new LearnMoreState();
		const layout = new PanelLayout();
		learn.show('synth');
		expect(learn.noteFor(null)).toBeNull();

		learn.notes = NOTES;
		const { opened } = mount(learn, layout);
		expect(opened).toEqual(['synth']);
		expect(layout.visible('learn-more')).toBe(true);
	});
});
