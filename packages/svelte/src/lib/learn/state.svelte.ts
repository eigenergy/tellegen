import { getContext, setContext } from 'svelte';
import { pickNote } from './note.js';
import type { LearnNoteEntry } from './types.js';

const KEY = Symbol('tellegen.learn-more');

/** What the Learn more panel can show, shared by the panel and every control that
 * opens it. Empty until a page mounts `LearnMore`, so the controls stay hidden. */
export class LearnMoreState {
	notes = $state.raw<LearnNoteEntry[]>([]);
	/** The note the page names, which wins over the calculation on screen. */
	pinned = $state<string | null>(null);
	open = $state(false);

	/** The note for a calculation, or null when there is none to show. */
	noteFor(formulation: string | null | undefined): string | null {
		return pickNote(this.notes, this.pinned, formulation);
	}
}

export const setLearnMore = (state: LearnMoreState): LearnMoreState => setContext(KEY, state);
export const getLearnMore = (): LearnMoreState => {
	const state = getContext<LearnMoreState | undefined>(KEY);
	if (!state) throw new Error('Learn more requires a TellegenProvider');
	return state;
};
