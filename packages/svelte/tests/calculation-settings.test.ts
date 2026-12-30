import { render } from 'svelte/server';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import CalculationSettings from '../src/lib/components/CalculationSettings.svelte';
import type { SolvableCase } from '../src/lib/state.svelte.js';

const state = vi.hoisted(() => ({ pending: false }));
vi.mock('../src/lib/context.svelte.js', () => ({
	getActionHandler: () => undefined,
	getAppState: () => ({ studyView: null, activeMulti: null }),
	getController: () => ({
		activeSolvable: null,
		acOpfLoading: false,
		canCancelSettings: () => true,
		calculationOffered: () => true,
		inspectSettings: () => ({
			calculation: 'dcopf',
			settings_revision: 0,
			selected: {},
			pending: state.pending
		})
	})
}));

/** A case whose calculation has no options of its own until the catalog loads, which a
 * server render never waits for: what shows is the status line alone. */
const fakeCase = (solving: boolean) =>
	({
		solving,
		solveSeq: 0,
		formulation: 'dcopf',
		settings: { request: null, explicitRun: null }
	}) as unknown as SolvableCase;

const html = (props: { currentCase: SolvableCase; runStatus?: boolean }) =>
	render(CalculationSettings, { props }).body;

beforeEach(() => {
	state.pending = false;
});

describe('CalculationSettings run status', () => {
	it('reports a run in progress with its Cancel by default', () => {
		const body = html({ currentCase: fakeCase(true) });
		expect(body).toContain('Solving…');
		expect(body).toContain('Cancel');
	});

	it('leaves the run to the host when runStatus is off', () => {
		const body = html({ currentCase: fakeCase(true), runStatus: false });
		expect(body).not.toContain('Solving…');
		expect(body).not.toContain('Cancel');
	});

	it('still shows settings that are not applied yet', () => {
		state.pending = true;
		for (const runStatus of [true, false]) {
			const body = html({ currentCase: fakeCase(false), runStatus });
			expect(body).toContain('Not applied');
			expect(body).toContain('>Run<');
		}
	});

	it('renders nothing when there are no options and no status', () => {
		expect(html({ currentCase: fakeCase(false) })).not.toContain('calculation-settings');
		expect(html({ currentCase: fakeCase(true), runStatus: false })).not.toContain(
			'calculation-settings'
		);
		expect(html({ currentCase: fakeCase(true) })).toContain('calculation-settings');
	});
});
