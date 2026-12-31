import { render } from 'svelte/server';
import { describe, expect, it } from 'vitest';
import LearnNoteView from '../src/lib/components/learn/LearnNoteView.svelte';
import { noteTerms, symbolText, termLabel } from '../src/lib/learn/note.js';
import { LEARN_NOTES } from '../src/lib/learn/notes.js';

const ENTITIES: Record<string, string> = { amp: '&', quot: '"', lt: '<', gt: '>', '#39': "'" };
const decode = (text: string) =>
	text.replace(/&(amp|quot|lt|gt|#39);/g, (_, name) => ENTITIES[name]);

/** Each opening tag of `name` in the body whose attributes match `filter`, as an attribute map. */
function tags(body: string, name: string, filter: (attributes: Map<string, string>) => boolean) {
	return [...body.matchAll(new RegExp(`<${name}\\b([^>]*)>`, 'g'))]
		.map(
			([, text]) =>
				new Map(
					[...text.matchAll(/([\w-]+)(?:="([^"]*)")?/g)].map(([, key, value]) => [
						key,
						decode(value ?? '')
					])
				)
		)
		.filter(filter);
}

describe.each(LEARN_NOTES.map((entry) => entry.id))(
	'the %s note, for assistive technology',
	(id) => {
		const load = async () => {
			const note = await LEARN_NOTES.find((entry) => entry.id === id)!.load();
			return { note, body: render(LearnNoteView, { props: { note } }).body };
		};

		it('names every symbol button by what it shows, then the glossary', async () => {
			const { note, body } = await load();
			const terms = noteTerms(note);
			const buttons = [...body.matchAll(/<button\b([^>]*)>([\s\S]*?)<\/button>/g)]
				.map(([, attributes, content]) => ({
					attributes: tags(`<b${attributes}>`, 'b', () => true)[0],
					content
				}))
				.filter(({ attributes }) => attributes.has('data-sym'));
			expect(buttons.length).toBeGreaterThan(0);
			for (const { attributes, content } of buttons) {
				const term = terms.get(attributes.get('data-sym')!);
				expect(term).toBeDefined();
				const name = attributes.get('aria-label')!;
				expect(name).toBe(termLabel(term!, note.math.inline[term!.tex]));
				// The prerendered name starts with the text the button shows.
				const shown = symbolText(content);
				expect(shown).not.toBe('');
				expect(name.startsWith(`${shown}: ${term!.meaning}`)).toBe(true);
			}
			// A row's text is in its button's name and is read once.
			const meanings = tags(body, 'span', (attributes) =>
				/\bmeaning\b/.test(attributes.get('class') ?? '')
			);
			expect(meanings.length).toBe(note.symbols.length + note.sensitivities.length);
			for (const meaning of meanings) expect(meaning.get('aria-hidden')).toBe('true');
		});

		it('lets the keyboard reach and scroll every equation, numbered through the note', async () => {
			const { note, body } = await load();
			const equations = tags(body, 'div', (attributes) =>
				/\bequation\b/.test(attributes.get('class') ?? '')
			);
			const count = note.sections.reduce((total, section) => total + section.equations.length, 0);
			expect(equations.length).toBe(count);
			equations.forEach((equation, index) => {
				expect(equation.get('tabindex')).toBe('0');
				expect(equation.get('role')).toBe('group');
				expect(equation.get('aria-label')).toBe(`Equation ${index + 1}`);
			});
		});
	}
);
