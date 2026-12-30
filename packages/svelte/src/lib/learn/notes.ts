import type { LearnNoteEntry } from './types.js';

/** The notes the package ships: one per formulation that has one, and `synth` on
 * synthetic grid generation, which a page shows through `LearnMore`'s `note`. A
 * formulation missing here has no Learn more control. */
export const LEARN_NOTES: readonly LearnNoteEntry[] = [
	{ id: 'dcopf', load: () => import('./dcopf.js').then((module) => module.default) },
	{ id: 'acpf', load: () => import('./acpf.js').then((module) => module.default) },
	{ id: 'socwr', load: () => import('./socwr.js').then((module) => module.default) },
	{ id: 'acopf', load: () => import('./acopf.js').then((module) => module.default) },
	{ id: 'synth', load: () => import('./synth.js').then((module) => module.default) }
];
