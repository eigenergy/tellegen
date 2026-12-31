/** The mathematics behind one calculation or model, as the Learn more panel shows it.
 *
 * Equations are TeX. Inside an equation, `\sym{id}{tex}` marks a symbol from the
 * note's symbol table, so pointing at it shows what it means. In a section's text,
 * `{id}` names a symbol or a sensitivity and shows it in place.
 *
 * The TeX is typeset ahead of time with `@tellegen/svelte/learn-math`; in this
 * repository `scripts/learn-math.mjs` writes the HTML to a `generated/` module beside
 * the note. Nothing typesets in the browser. */
export interface LearnNoteSource {
	/** A formulation id such as `dcopf`, or a model id a page names. */
	id: string;
	title: string;
	/** One plain sentence: what is being solved. */
	summary: string;
	sections: LearnSection[];
	symbols: LearnSymbol[];
	sensitivities: LearnSensitivity[];
}

export interface LearnSection {
	heading: string;
	/** At most two short sentences. `{id}` shows a symbol or sensitivity. */
	text: string;
	/** Display equations, TeX. */
	equations: string[];
}

export interface LearnSymbol {
	id: string;
	/** The symbol as it reads in the equations, TeX. */
	tex: string;
	/** What it is, in plain words. */
	meaning: string;
	/** Its unit; omitted for a count, an index or a set. */
	unit?: string;
}

export interface LearnSensitivity {
	id: string;
	/** The derivative, TeX. */
	tex: string;
	meaning: string;
	unit: string;
}

/** A symbol or sensitivity with its typeset HTML, to show outside the note: in a
 * popover, a tooltip or a field's help. */
export interface LearnTerm {
	id: string;
	/** The symbol, KaTeX HTML from the note's typeset math. */
	html: string;
	meaning: string;
	/** Its unit; omitted for a count, an index or a set. */
	unit?: string;
}

/** Typeset HTML keyed by TeX source: display equations and inline symbols. */
export interface RenderedMath {
	display: Record<string, string>;
	inline: Record<string, string>;
}

export interface LearnNote extends LearnNoteSource {
	math: RenderedMath;
}

/** A note the panel can show. `load` fetches the note and its typeset math when the
 * panel first needs it, so a page that never opens the panel never downloads them. */
export interface LearnNoteEntry {
	id: string;
	load: () => Promise<LearnNote>;
}
