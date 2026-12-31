import { FONT_NARROW } from './fonts.js';

/** deck.gl draws text from a glyph atlas that it builds the first time a font
 * family is used and then caches by that family's name, with no regard to
 * whether the face had loaded. A layer that named 'Tellegen Narrow' before the
 * face arrived would keep the system fallback's glyphs for the whole session.
 * So until both weights the labels use have loaded, label layers name the
 * fallback stack itself, and the switch to the narrow face is a new family
 * name, which deck builds a fresh atlas for. */
const FALLBACK = 'system-ui, sans-serif';

class LabelFont {
	family = $state(FALLBACK);
}

// Created on first use, not at import: code that only imports the package
// without compiling it (Playwright specs, plain Node) never runs a rune.
let current: LabelFont | undefined;

/** The font family for deck.gl text layers. Read it where the layers are built,
 * inside a reactive scope, so they are rebuilt once the narrow face loads. */
export function labelFont(): string {
	if (!current) {
		const font = (current = new LabelFont());
		const ready = () => (font.family = FONT_NARROW);
		const fonts = typeof document === 'undefined' ? undefined : document.fonts;
		// Resolves with no faces when the host registers none; the stack then
		// falls through to the same system face.
		if (fonts?.load)
			Promise.all([
				fonts.load("12px 'Tellegen Narrow'"),
				fonts.load("600 12px 'Tellegen Narrow'")
			]).then(ready, ready);
		else ready();
	}
	return current.family;
}
