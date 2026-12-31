import type {
	LearnNote,
	LearnNoteSource,
	LearnSensitivity,
	LearnSymbol,
	LearnTerm,
	RenderedMath
} from './types.js';

/** A piece of a section's text: plain words, or a symbol or sensitivity shown in place. */
export type ProsePart = { kind: 'text'; text: string } | { kind: 'ref'; id: string };

const REF = /\{([A-Za-z][\w-]*)\}/g;
const SYM = /\\sym\{([^}]+)\}/g;

/** Split a section's text at its `{id}` references. */
export function proseParts(text: string): ProsePart[] {
	const parts: ProsePart[] = [];
	let at = 0;
	for (const match of text.matchAll(REF)) {
		if (match.index > at) parts.push({ kind: 'text', text: text.slice(at, match.index) });
		parts.push({ kind: 'ref', id: match[1] });
		at = match.index + match[0].length;
	}
	if (at < text.length) parts.push({ kind: 'text', text: text.slice(at) });
	return parts;
}

/** The ids an equation marks with `\sym{id}{...}`, in order, each once. */
export function equationSymbols(tex: string): string[] {
	return [...new Set([...tex.matchAll(SYM)].map((match) => match[1]))];
}

/** Every symbol and sensitivity of a note by id. */
export function noteTerms(note: LearnNoteSource): Map<string, LearnSymbol | LearnSensitivity> {
	return new Map<string, LearnSymbol | LearnSensitivity>(
		[...note.symbols, ...note.sensitivities].map((term) => [term.id, term])
	);
}

/** A symbol's or sensitivity's name for assistive technology: its meaning, then its unit.
 * The typeset symbol inside a button is MathML, which does not name the button. */
export const termLabel = (term: LearnSymbol | LearnSensitivity): string =>
	term.unit ? `${term.meaning}, ${term.unit}` : term.meaning;

/** The TeX a note typesets: its equations in display style, and each symbol and
 * sensitivity inline. */
export function noteTex(note: LearnNoteSource): { display: string[]; inline: string[] } {
	return {
		display: [...new Set(note.sections.flatMap((section) => section.equations))],
		inline: [...new Set([...note.symbols, ...note.sensitivities].map((term) => term.tex))]
	};
}

/** What is wrong with a note: references to terms it does not define, terms
 * defined twice, and TeX with no typeset HTML. Empty when it is sound. */
export function noteProblems(note: LearnNoteSource, math?: RenderedMath): string[] {
	const problems: string[] = [];
	const ids = [...note.symbols, ...note.sensitivities].map((term) => term.id);
	for (const id of ids.filter((id, i) => ids.indexOf(id) !== i))
		problems.push(`${note.id}: ${id} is defined twice`);
	const terms = noteTerms(note);
	for (const section of note.sections) {
		for (const part of proseParts(section.text))
			if (part.kind === 'ref' && !terms.has(part.id))
				problems.push(`${note.id}: "${section.heading}" names ${part.id}, which is not defined`);
		for (const tex of section.equations)
			for (const id of equationSymbols(tex))
				if (!terms.has(id))
					problems.push(`${note.id}: "${section.heading}" marks ${id}, which is not defined`);
	}
	if (math) {
		const tex = noteTex(note);
		for (const source of tex.display)
			if (!(source in math.display)) problems.push(`${note.id}: equation not typeset: ${source}`);
		for (const source of tex.inline)
			if (!(source in math.inline)) problems.push(`${note.id}: symbol not typeset: ${source}`);
	}
	return problems;
}

/** A note with its typeset math. */
export const withMath = (source: LearnNoteSource, math: RenderedMath): LearnNote => ({
	...source,
	math
});

/** A symbol or sensitivity of a note with its typeset HTML, meaning and unit, as the
 * note's own popover shows it. Null when the note defines no term with this id. */
export function noteTerm(note: LearnNote, id: string): LearnTerm | null {
	const term = noteTerms(note).get(id);
	if (!term) return null;
	const found: LearnTerm = { id, html: note.math.inline[term.tex] ?? '', meaning: term.meaning };
	if (term.unit) found.unit = term.unit;
	return found;
}

/** The note to show: the one the page names, when there is one, otherwise the one
 * for the calculation on screen. Null when neither has a note. */
export function pickNote(
	notes: readonly { id: string }[],
	pinned: string | null | undefined,
	formulation: string | null | undefined
): string | null {
	for (const id of [pinned, formulation]) if (id && notes.some((note) => note.id === id)) return id;
	return null;
}
