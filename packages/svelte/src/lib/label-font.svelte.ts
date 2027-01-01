import { createSubscriber } from 'svelte/reactivity';
import { FONT_NARROW } from './fonts.js';

/** deck.gl draws text from a glyph atlas that it builds the first time a font
 * family is used and then caches by that family's name, with no regard to
 * whether the face had loaded. A layer that named 'Tellegen Narrow' before the
 * face arrived would keep the system fallback's glyphs for the whole session.
 * So until both weights the labels use have loaded, label layers name the
 * fallback stack itself, and the switch to the narrow face is a new family
 * name, which deck builds a fresh atlas for. */
const FALLBACK = 'system-ui, sans-serif';

let family = FALLBACK;
let loading = false;
let changed: (() => void) | undefined;
// The subscriber's signal is made here, at import, outside any reaction, so
// every reader tracks it, the first one included. A signal made lazily inside
// the first derived that reads it would go untracked by that derived. Plain
// JavaScript, no rune: code that imports the package uncompiled (Playwright
// specs, plain Node) still loads it.
const subscribe = createSubscriber((update) => {
	changed = update;
	return () => {
		if (changed === update) changed = undefined;
	};
});

function load() {
	loading = true;
	const ready = () => {
		family = FONT_NARROW;
		changed?.();
	};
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

/** The font family for deck.gl text layers. Read it where the layers are built,
 * inside a reactive scope, so they are rebuilt once the narrow face loads. */
export function labelFont(): string {
	subscribe();
	if (!loading) load();
	return family;
}
