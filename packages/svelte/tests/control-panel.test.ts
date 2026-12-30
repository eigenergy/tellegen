import { render } from 'svelte/server';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import ControlPanel from '../src/lib/components/ControlPanel.svelte';
import { offProps, parts } from './fixtures/parts.js';

// Each part of the panel is a stub, so a render lists which parts the panel shows.
const { stub } = vi.hoisted(() => ({
	stub: (name: string) => async () => (await import('./fixtures/parts.js')).part(name)
}));
vi.mock('../src/lib/components/PanelFrame.svelte', stub('PanelFrame'));
vi.mock('../src/lib/components/SavedNetworkDetails.svelte', stub('SavedNetworkDetails'));
vi.mock('../src/lib/components/NetworkStats.svelte', stub('NetworkStats'));
vi.mock('../src/lib/components/LocalCaseDetails.svelte', stub('LocalCaseDetails'));
vi.mock('../src/lib/components/SolveCard.svelte', stub('SolveCard'));
vi.mock('../src/lib/components/SelectionDetails.svelte', stub('SelectionDetails'));
vi.mock('../src/lib/components/FormulationSelector.svelte', stub('FormulationSelector'));
vi.mock('../src/lib/components/learn/LearnMoreButton.svelte', stub('LearnMoreButton'));
vi.mock('../src/lib/components/ModelDetails.svelte', stub('ModelDetails'));
vi.mock('../src/lib/components/BusPicker.svelte', stub('BusPicker'));
vi.mock('../src/lib/components/DisplayControls.svelte', stub('DisplayControls'));
vi.mock('../src/lib/components/dynamics/DynamicsElementActions.svelte', stub('DynamicsActions'));
vi.mock('../src/lib/components/dynamics/DynamicsLegend.svelte', stub('DynamicsLegend'));

const state = vi.hoisted(() => ({
	app: {} as Record<string, unknown>,
	ctrl: {} as Record<string, unknown>
}));
vi.mock('../src/lib/context.svelte.js', () => ({
	getAppState: () => state.app,
	getController: () => state.ctrl,
	getUiConfig: () => ({ theme: 'light', loadDefaultCases: false })
}));
vi.mock('../src/lib/panels.svelte.js', () => ({
	getPanelLayout: () => ({
		selectionOnMap: false,
		keyOnMap: false,
		toolbar: false,
		compact: false,
		panels: []
	})
}));

beforeEach(() => {
	state.app = {
		studyView: null,
		mode: 'steady',
		activeLocal: null,
		activeMulti: null,
		activeWater: null,
		activeCaseId: null,
		selectedBus: null,
		selectedBranch: null,
		sensitivityLoading: false,
		parsingFile: false,
		compactLayout: false,
		hostedDistributionCases: []
	};
	state.ctrl = {
		dynamics: { mapLayers: [] },
		drawnOnMap: true,
		inspectedPoint: null,
		networkStats: { buses: 3, branches: 2 },
		activeFormulation: 'dcopf',
		activeSolvable: { solving: false, network: null },
		selectedBusData: null,
		selectedSensitivity: null,
		singleLineCase: null
	};
});

const ALL_OFF = { calculation: false, solveCard: false, displayControls: false };

describe('ControlPanel parts a host can leave out', () => {
	it('shows the result, the calculation and the display controls by default', () => {
		const { body } = render(ControlPanel);
		expect(parts(body)).toEqual([
			'PanelFrame',
			'NetworkStats',
			'SolveCard',
			'FormulationSelector',
			'LearnMoreButton',
			'ModelDetails',
			'BusPicker',
			'DisplayControls'
		]);
		expect(body).toContain('class="solve-controls');
		expect(body).toContain('class="section');
	});

	it('leaves out each part that is off, with its row and section', () => {
		const { body } = render(ControlPanel, { props: ALL_OFF });
		expect(parts(body)).toEqual(['PanelFrame', 'NetworkStats', 'ModelDetails', 'BusPicker']);
		expect(body).not.toContain('solve-controls');
		expect(body).not.toContain('class="section');
	});

	it('leaves out one part at a time', () => {
		const shown = (props: Record<string, boolean>) => parts(render(ControlPanel, { props }).body);
		expect(shown({ solveCard: false })).not.toContain('SolveCard');
		expect(shown({ solveCard: false })).toContain('FormulationSelector');
		expect(shown({ calculation: false })).not.toContain('FormulationSelector');
		expect(shown({ calculation: false })).not.toContain('LearnMoreButton');
		expect(shown({ calculation: false })).toContain('DisplayControls');
		expect(shown({ displayControls: false })).not.toContain('DisplayControls');
		expect(shown({ displayControls: false })).toContain('SolveCard');
	});

	it('keeps a selected bus readout without the display controls', () => {
		state.app.selectedBus = 4;
		state.ctrl.selectedBusData = { id: 4 };
		const { body } = render(ControlPanel, { props: ALL_OFF });
		expect(parts(body)).toEqual([
			'PanelFrame',
			'NetworkStats',
			'SelectionDetails',
			'ModelDetails',
			'BusPicker'
		]);
		expect(body).toContain('class="selection-lead');
	});

	it('passes the same choices to a saved study', () => {
		state.app.studyView = { label: 'Saved' };
		const shown = render(ControlPanel).body;
		expect(parts(shown)).toEqual(['PanelFrame', 'SavedNetworkDetails']);
		expect(offProps(shown, 'SavedNetworkDetails')).toEqual(['flowDirections']);
		expect(offProps(render(ControlPanel, { props: ALL_OFF }).body, 'SavedNetworkDetails')).toEqual([
			'flowDirections',
			'calculation',
			'solveCard',
			'displayControls'
		]);
	});
});
