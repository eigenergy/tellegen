import { describe, expect, it } from 'vitest';
import {
	equationSymbols,
	noteProblems,
	noteTex,
	pickNote,
	proseParts
} from '../src/lib/learn/note.js';
import dcopf from '../src/lib/learn/dcopf.js';
import { LEARN_NOTES } from '../src/lib/learn/notes.js';
import type { LearnNoteSource } from '../src/lib/learn/types.js';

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
	it('ships a note for DC OPF only, so other calculations hide the control', () => {
		expect(LEARN_NOTES.map((note) => note.id)).toEqual(['dcopf']);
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

describe('the DC OPF note', () => {
	it('defines every symbol it uses and has every equation typeset', () => {
		expect(noteProblems(dcopf, dcopf.math)).toEqual([]);
	});
	it('keeps each section to a heading, at most two sentences and an equation', () => {
		for (const section of dcopf.sections) {
			expect(section.heading.length).toBeGreaterThan(0);
			expect(section.text.split(/[.!?](\s|$)/).filter((s) => s.trim()).length).toBeLessThanOrEqual(
				2
			);
			expect(section.equations.length).toBeGreaterThan(0);
		}
	});
	it('marks every linked symbol in the typeset HTML, with no math script', () => {
		for (const tex of noteTex(dcopf).display) {
			const html = dcopf.math.display[tex];
			for (const id of equationSymbols(tex)) expect(html).toContain(`data-sym="${id}"`);
			expect(html).not.toMatch(/<script/i);
		}
	});
	it('names the sensitivities the readout shows', () => {
		expect(dcopf.sensitivities.map((term) => term.id)).toEqual(['dlambda-dd', 'dlambda-dfmax']);
		expect(dcopf.sensitivities.every((term) => term.unit === '$/MWh per MW')).toBe(true);
	});
});
