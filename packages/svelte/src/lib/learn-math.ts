// Typesets Learn more notes with KaTeX ahead of time, in Node or a build step, so no
// math script ships to the browser. It imports no component and nothing that needs a
// browser. scripts/learn-math.mjs runs this file from source, so its one relative value
// import names the `.ts` file; svelte-package writes it as `.js`.
import katex from 'katex';
import type { KatexOptions } from 'katex';
import { noteProblems, noteTex, withMath } from './learn/note.ts';
import type { LearnNote, LearnNoteSource, RenderedMath } from './learn/types.js';

/** The KaTeX version the typesetter uses. Its stylesheet must come from the same version. */
export const KATEX_VERSION: string = katex.version;

/** The KaTeX options every note is typeset with. `\sym{id}{tex}` marks a symbol for the
 * symbol popovers. Anything LaTeX would not accept fails, except the `\htmlData` that
 * `\sym` writes. */
export const LEARN_KATEX_OPTIONS: Readonly<KatexOptions> = {
	macros: { '\\sym': '\\htmlData{sym=#1}{#2}' },
	trust: (context) => context.command === '\\htmlData',
	strict: (code) => (code === 'htmlExtension' ? 'ignore' : 'error'),
	throwOnError: true,
	output: 'htmlAndMathml'
};

const render = (tex: string, displayMode: boolean) =>
	katex.renderToString(tex, {
		...LEARN_KATEX_OPTIONS,
		// KaTeX writes a global definition into its macros: each call gets its own copy.
		macros: { ...LEARN_KATEX_OPTIONS.macros },
		displayMode
	});

/** A note's equations and symbols as KaTeX HTML. Throws when the note names a symbol it
 * does not define, defines one twice or has TeX that KaTeX rejects. */
export function typesetMath(note: LearnNoteSource): RenderedMath {
	const problems = noteProblems(note);
	if (problems.length) throw new Error(problems.join('\n'));
	const tex = noteTex(note);
	return {
		display: Object.fromEntries(tex.display.map((source) => [source, render(source, true)])),
		inline: Object.fromEntries(tex.inline.map((source) => [source, render(source, false)]))
	};
}

/** A note with its typeset math, ready for `LearnNoteView` or a `LearnMore` entry. */
export const typesetNote = (note: LearnNoteSource): LearnNote => withMath(note, typesetMath(note));
