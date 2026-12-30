import { createRequire } from 'node:module';
import { render } from 'svelte/server';
import { describe, expect, it } from 'vitest';
import LearnNoteView from '../src/lib/components/learn/LearnNoteView.svelte';
import { KATEX_VERSION, typesetMath, typesetNote } from '../src/lib/learn-math.js';
import generated from '../src/lib/learn/generated/dcopf.js';
import dcopf from '../src/lib/learn/sources/dcopf.js';
import type { LearnNoteSource } from '../src/lib/learn/types.js';

const note: LearnNoteSource = {
	id: 'storage',
	title: 'Storage',
	summary: 'Charge when energy is cheap.',
	sections: [
		{
			heading: 'Energy',
			text: 'The stored energy {e} grows with charging.',
			equations: [String.raw`\sym{e}{e_{t+1}} = \sym{e}{e_t} + \eta\, p_t`]
		}
	],
	symbols: [{ id: 'e', tex: 'e_t', meaning: 'Stored energy', unit: 'MWh' }],
	sensitivities: []
};

describe('the published typesetter', () => {
	it('typesets the DC OPF note exactly as its committed module', () => {
		expect(typesetMath(dcopf)).toEqual(generated);
	});

	it('marks each symbol for the popovers and keeps the note', () => {
		const typeset = typesetNote(note);
		expect(typeset.title).toBe('Storage');
		expect(typeset.math.display[note.sections[0].equations[0]]).toContain('data-sym="e"');
		expect(typeset.math.inline.e_t).toContain('class="katex"');
		expect(typeset.math.inline.e_t).toContain('<math');
	});

	it('refuses a note with an undefined symbol or TeX that KaTeX rejects', () => {
		const missing = { ...note, symbols: [] };
		expect(() => typesetNote(missing)).toThrow('storage: "Energy" names e, which is not defined');
		const broken = {
			...note,
			sections: [{ ...note.sections[0], equations: [String.raw`\notacommand{x}`] }]
		};
		expect(() => typesetNote(broken)).toThrow();
	});

	it('names the KaTeX version the package depends on', () => {
		const katex = createRequire(import.meta.url)('katex/package.json') as { version: string };
		expect(KATEX_VERSION).toBe(katex.version);
	});
});

describe('LearnNoteView on its own', () => {
	it('renders a host note outside the Learn more panel', () => {
		const { body } = render(LearnNoteView, { props: { note: typesetNote(note) } });
		expect(body).toContain('Storage');
		expect(body).toContain('class="equation');
		expect(body).toContain('data-sym="e"');
	});
});
