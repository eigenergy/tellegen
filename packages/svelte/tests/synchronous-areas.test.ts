import { expect, it } from 'vitest';
import { readModuleText } from '../src/lib/module-text.js';

it('keeps planning details out of the network summary without changing the module', () => {
	const source = JSON.stringify({
		extensions: {
			'tellegen.synchronous_areas': { areas: [{ name: 'Eastern' }], links: [] },
			'tellegen.calculation_settings': { formulation: 'dcopf' }
		},
		value: { data: { buses: [{ id: 205, extras: { tellegen_synth: { kind: 'load' } } }] } }
	});
	expect(readModuleText(source)).toEqual({
		recordedSettings: { formulation: 'dcopf' },
		busKinds: new Map([[205, 'load']])
	});
});
