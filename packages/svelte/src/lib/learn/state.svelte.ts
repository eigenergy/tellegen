import { getContext, setContext } from 'svelte';
import type { PanelLayout } from '../panels.svelte.js';
import { pickNote } from './note.js';
import type { LearnNoteEntry } from './types.js';

const KEY = Symbol('tellegen.learn-more');
const PANEL = 'learn-more';

/** What the Learn more panel can show, shared by the panel and every control that
 * opens it. Empty until a page mounts `LearnMore`, so the controls stay hidden. */
export class LearnMoreState {
	notes = $state.raw<LearnNoteEntry[]>([]);
	/** The note the page names, which wins over the calculation on screen. */
	pinned = $state<string | null>(null);
	/** The note `show` opened, which wins over `pinned` and the calculation until the
	 * panel closes. */
	showing = $state<string | null>(null);
	/** Set by `show` until the panel answers it. */
	asked = $state(false);
	#open = $state(false);

	/** Whether the panel is open. Closing it lets go of the note `show` opened. */
	get open(): boolean {
		return this.#open;
	}
	set open(value: boolean) {
		if (this.#open && !value) this.showing = null;
		this.#open = value;
	}

	/** The note for a calculation, or null when there is none to show. */
	noteFor(formulation: string | null | undefined): string | null {
		return (
			pickNote(this.notes, this.showing, null) ?? pickNote(this.notes, this.pinned, formulation)
		);
	}

	/** Open the panel on a note and move focus to the panel's title. The page's
	 * `LearnMore` answers once it has registered the panel, which with no grid open is
	 * once it has this note to show. Nothing opens when the page has no such note. */
	show(note: string): void {
		this.showing = note;
		this.asked = true;
	}
}

/** For `LearnMore`: answer a `show` call once the panel has registered. `id` is the note
 * the panel shows, the one asked for unless the page has no such note. Returns whether
 * the panel opened. */
export function answerShow(learn: LearnMoreState, layout: PanelLayout, id: string | null): boolean {
	if (!learn.asked || !layout.panels.some((panel) => panel.id === PANEL)) return false;
	learn.asked = false;
	if (id === null || id !== learn.showing) {
		learn.showing = null;
		return false;
	}
	return layout.show(PANEL);
}

export const setLearnMore = (state: LearnMoreState): LearnMoreState => setContext(KEY, state);
export const getLearnMore = (): LearnMoreState => {
	const state = getContext<LearnMoreState | undefined>(KEY);
	if (!state) throw new Error('Learn more requires a TellegenProvider');
	return state;
};
