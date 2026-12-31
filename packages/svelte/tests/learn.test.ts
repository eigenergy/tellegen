import { describe, expect, it } from 'vitest';
import {
	equationSymbols,
	noteProblems,
	noteTerm,
	noteTex,
	pickNote,
	proseParts,
	symbolText,
	termLabel
} from '../src/lib/learn/note.js';
import { typesetMath } from '../src/lib/learn-math.js';
import dcopf from '../src/lib/learn/dcopf.js';
import { LEARN_NOTES } from '../src/lib/learn/notes.js';
import type { LearnNoteEntry, LearnNoteSource } from '../src/lib/learn/types.js';

const acpf = shipped('acpf');
const socwr = shipped('socwr');
const acopf = shipped('acopf');
const entries = [{ id: 'dcopf' }, { id: 'uae-power-water' }];

describe('choosing a note', () => {
	it('shows the note the page names over the calculation on screen', () => {
		expect(pickNote(entries, 'uae-power-water', 'dcopf')).toBe('uae-power-water');
	});
	it('falls back to the calculation, and to nothing when it has no note', () => {
		expect(pickNote(entries, null, 'dcopf')).toBe('dcopf');
		expect(pickNote(entries, 'missing', 'dcopf')).toBe('dcopf');
		expect(pickNote(entries, null, 'acpf')).toBeNull();
		expect(pickNote(entries, undefined, undefined)).toBeNull();
		expect(pickNote([], 'dcopf', 'dcopf')).toBeNull();
	});
	it('ships a note for each balanced calculation the menu offers, and one on generation', () => {
		expect(LEARN_NOTES.map((note) => note.id)).toEqual([
			'dcopf',
			'acpf',
			'socwr',
			'acopf',
			'synth'
		]);
	});
	it('shows the generation note where a page names it, over the calculation', () => {
		expect(pickNote(LEARN_NOTES, 'synth', 'acpf')).toBe('synth');
		expect(pickNote(LEARN_NOTES, null, 'acpf')).toBe('acpf');
	});
});

describe('linking symbols', () => {
	it('splits text at its references', () => {
		expect(proseParts('The price {lambda} at {d}.')).toEqual([
			{ kind: 'text', text: 'The price ' },
			{ kind: 'ref', id: 'lambda' },
			{ kind: 'text', text: ' at ' },
			{ kind: 'ref', id: 'd' },
			{ kind: 'text', text: '.' }
		]);
		expect(proseParts('{g}')).toEqual([{ kind: 'ref', id: 'g' }]);
		expect(proseParts('No symbols, {not one}.')).toEqual([
			{ kind: 'text', text: 'No symbols, {not one}.' }
		]);
	});
	it('reads the symbols an equation marks, each once', () => {
		expect(
			equationSymbols(
				String.raw`\sym{g}{g_j} + \sym{c}{c_{1,j}}\,\sym{g}{g_j} = \sym{dlambda-dd}{x}`
			)
		).toEqual(['g', 'c', 'dlambda-dd']);
	});
	it('reports references to symbols a note does not define', () => {
		const note: LearnNoteSource = {
			id: 'test',
			title: 'Test',
			summary: '',
			sections: [
				{ heading: 'One', text: 'Uses {x} and {y}.', equations: [String.raw`\sym{z}{z}`] }
			],
			symbols: [
				{ id: 'x', tex: 'x', meaning: 'x' },
				{ id: 'x', tex: 'x', meaning: 'again' }
			],
			sensitivities: []
		};
		expect(noteProblems(note)).toEqual([
			'test: x is defined twice',
			'test: "One" names y, which is not defined',
			'test: "One" marks z, which is not defined'
		]);
	});
});

describe.each(LEARN_NOTES.map((entry) => [entry.id, entry] as const))(
	'the %s note',
	(id, entry) => {
		it('loads under its own id', async () => {
			expect((await entry.load()).id).toBe(id);
		});
		it('defines every symbol it uses and has every equation typeset', async () => {
			const note = await entry.load();
			expect(noteProblems(note, note.math)).toEqual([]);
		});
		it('keeps each section to a heading, at most two sentences and an equation', async () => {
			for (const section of (await entry.load()).sections) {
				expect(section.heading.length).toBeGreaterThan(0);
				expect(
					section.text.split(/[.!?](\s|$)/).filter((s) => s.trim()).length
				).toBeLessThanOrEqual(2);
				expect(section.equations.length).toBeGreaterThan(0);
			}
		});
		it('marks every linked symbol in the typeset HTML, with no math script', async () => {
			const note = await entry.load();
			for (const tex of noteTex(note).display) {
				const html = note.math.display[tex];
				for (const id of equationSymbols(tex)) expect(html).toContain(`data-sym="${id}"`);
				expect(html).not.toMatch(/<script/i);
			}
		});
	}
);

describe('naming a symbol', () => {
	const typeset = (...sources: string[]) =>
		typesetMath({
			id: 'test',
			title: 'Test',
			summary: '',
			sections: [],
			symbols: sources.map((tex, i) => ({ id: `s${i}`, tex, meaning: 'm' })),
			sensitivities: []
		}).inline;

	it('reads the text a typeset symbol shows, with its subscripts, primes and accents', () => {
		const html = typeset(
			String.raw`E_c`,
			String.raw`x'`,
			String.raw`\bar f_\ell`,
			String.raw`\mathcal{G}_i`,
			String.raw`a<b \& c`
		);
		expect(symbolText(html[String.raw`E_c`])).toBe('Ec');
		expect(symbolText(html[String.raw`x'`])).toBe('x′');
		// KaTeX puts a zero-width space after the accent, which divides the visible words.
		expect(symbolText(html[String.raw`\bar f_\ell`])).toBe('fˉ ℓ');
		expect(symbolText(html[String.raw`\mathcal{G}_i`])).toBe('Gi');
		expect(symbolText(html[String.raw`a<b \& c`])).toBe('a<b&c');
	});
	it('names it by that text, then its meaning and unit', () => {
		const html = typeset(String.raw`E_c`, String.raw`\mathcal{G}_i`);
		expect(
			termLabel(
				{ id: 'E', tex: 'E_c', meaning: 'Yearly electricity demand of country c', unit: 'TWh' },
				html[String.raw`E_c`]
			)
		).toBe('Ec: Yearly electricity demand of country c, TWh');
		expect(
			termLabel(
				{ id: 'Gi', tex: String.raw`\mathcal{G}_i`, meaning: 'Generators at bus i' },
				html[String.raw`\mathcal{G}_i`]
			)
		).toBe('Gi: Generators at bus i');
		expect(termLabel({ id: 'x', tex: 'x', meaning: 'Untypeset' }, '')).toBe('Untypeset');
	});
});

describe('looking up a term', () => {
	it("gives a symbol's typeset HTML, meaning and unit, as the popover shows them", () => {
		const lambda = dcopf.symbols.find((term) => term.id === 'lambda')!;
		expect(noteTerm(dcopf, 'lambda')).toEqual({
			id: 'lambda',
			html: dcopf.math.inline[lambda.tex],
			meaning: 'Price at bus i',
			unit: '$/MWh'
		});
		expect(noteTerm(dcopf, 'lambda')?.html).toContain('katex');
	});
	it('finds sensitivities too, and leaves out the unit a term has none of', () => {
		expect(noteTerm(dcopf, 'dlambda-dd')).toMatchObject({ unit: '$/MWh per MW' });
		expect(noteTerm(dcopf, 'A')).not.toHaveProperty('unit');
	});
	it('gives nothing for an id the note does not define', () => {
		expect(noteTerm(dcopf, 'missing')).toBeNull();
	});
});

describe('the DC OPF note', () => {
	it('names the sensitivities the readout shows', () => {
		expect(dcopf.sensitivities.map((term) => term.id)).toEqual(['dlambda-dd', 'dlambda-dfmax']);
		expect(dcopf.sensitivities.every((term) => term.unit === '$/MWh per MW')).toBe(true);
	});
});

describe('the AC notes', () => {
	it('show no sensitivity for the power flow, which reports no prices', async () => {
		expect((await acpf.load()).sensitivities).toEqual([]);
	});
	it('name the price sensitivities the readout shows for the OPFs', async () => {
		for (const entry of [socwr, acopf]) {
			const note = await entry.load();
			expect(note.sensitivities.map((term) => term.id)).toEqual(['dlambda-dd', 'dlambda-dfmax']);
			expect(note.sensitivities.map((term) => term.unit)).toEqual([
				'$/MWh per MW',
				'$/MWh per MVA'
			]);
		}
	});
});

function shipped(id: string): LearnNoteEntry {
	const entry = LEARN_NOTES.find((note) => note.id === id);
	if (!entry) throw new Error(`no ${id} note`);
	return entry;
}
