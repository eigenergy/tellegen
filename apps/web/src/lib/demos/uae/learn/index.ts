import { withMath, type LearnNoteEntry } from '@tellegen/svelte';

/** The UAE demo's own note, loaded when the Learn more panel first opens. */
export const UAE_NOTE: LearnNoteEntry = {
	id: 'uae-power-water',
	load: async () => {
		const [{ default: source }, { default: math }] = await Promise.all([
			import('./sources/uae-power-water.js'),
			import('./generated/uae-power-water.js')
		]);
		return withMath(source, math);
	}
};
