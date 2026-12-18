import { render } from 'svelte/server';
import { describe, expect, it, vi } from 'vitest';
import {
	calculationActions,
	calculationCase,
	calculationName,
	powerFlowCase
} from '../src/lib/calculation-actions.js';
import { CaseFileActions } from '../src/lib/case-file.svelte.js';
import { fitTarget, togglePanel } from '../src/lib/commands.svelte.js';
import type { Controller } from '../src/lib/controller.svelte.js';
import type { PanelLayout, PanelRegistration } from '../src/lib/panels.svelte.js';
import {
	AppState,
	LocalCase,
	type MulticonductorCase,
	type StudyDisplaySnapshot
} from '../src/lib/state.svelte.js';
import TellegenViewer from '../src/lib/TellegenViewer.svelte';

function setup() {
	const app = new AppState();
	const c = new LocalCase({
		id: 'network',
		label: 'Network',
		fileName: 'network.m',
		studyInputJson: '{}',
		summary: {} as LocalCase['summary']
	});
	c.network = { buses: [{}] } as LocalCase['network'];
	const saved = { caseId: 'other', network: c.network } as StudyDisplaySnapshot;
	app.localCases = [c];
	app.activeLocalId = c.id;
	const ctrl = {
		app,
		activeSolvable: c,
		caseExportUnavailableReason: () => null,
		canSaveSolution: vi.fn(() => false),
		saveSolutionModule: vi.fn(),
		saveCaseModule: vi.fn(),
		exportCaseAs: vi.fn(),
		removeLocalCase: vi.fn(),
		cancelSettings: vi.fn(),
		canCancelSettings: vi.fn(() => true),
		calculationOffered: vi.fn(() => true),
		chooseCalculation: vi.fn()
	} as unknown as Controller;
	const config = { caseFiles: true, onAction: vi.fn() };
	const file = new CaseFileActions(ctrl, config);
	return { app, c, saved, ctrl, file, config };
}

describe('file actions', () => {
	it('lets hosts remove the built-in file picker with a single viewer option', () => {
		expect(render(TellegenViewer).body).toContain('type="file"');
		const disabled = render(TellegenViewer, { props: { caseFiles: false } }).body;
		expect(disabled).not.toContain('type="file"');
		expect(disabled).not.toContain('Open case file');
	});

	it('checks the live case, the accepted solution and host permission again at invocation', async () => {
		const { app, c, saved, ctrl, file, config } = setup();
		expect(file.offersSolution(c)).toBe(true);
		expect(file.solutionUnavailable(c)).toMatch(/Solve/);
		await file.saveSolution(c);
		vi.mocked(ctrl.canSaveSolution).mockReturnValue(true);
		expect(file.solutionUnavailable(c)).toBeNull();
		app.studyView = saved;
		expect(file.active).toBeNull();
		await file.saveSolution(c);
		await file.saveCase(c);
		file.remove(c);
		app.studyView = null;
		config.caseFiles = false;
		await file.saveSolution(c);
		await file.exportCase(c, 'matpower');
		expect(ctrl.saveSolutionModule).not.toHaveBeenCalled();
		expect(ctrl.saveCaseModule).not.toHaveBeenCalled();
		expect(ctrl.removeLocalCase).not.toHaveBeenCalled();
		expect(ctrl.exportCaseAs).not.toHaveBeenCalled();
		expect(config.onAction).not.toHaveBeenCalled();
	});

	it('serializes format and save actions, records diagnostics for the owner and recovers from failure', async () => {
		const { app, c, ctrl, file, config } = setup();
		const finish = Promise.withResolvers<Awaited<ReturnType<Controller['exportCaseAs']>>>();
		vi.mocked(ctrl.exportCaseAs).mockReturnValueOnce(finish.promise);
		const exporting = file.exportCase(c, 'matpower');
		expect(file.busy).toBe(true);
		await file.exportCase(c, 'psse');
		await file.saveCase(c);
		expect(config.onAction).toHaveBeenCalledTimes(1);
		const next = new LocalCase({ id: 'second', label: 'Second', fileName: 'second.m' });
		app.localCases = [c, next];
		app.activeLocalId = next.id;
		const notes = [{ message: 'Field omitted' }] as Awaited<ReturnType<Controller['exportCaseAs']>>;
		finish.resolve(notes);
		await exporting;
		expect(file.diagnostics(next)).toEqual([]);
		expect(file.diagnostics(c)).toEqual(notes);
		await file.saveCase(c);
		expect(ctrl.saveCaseModule).not.toHaveBeenCalled();
		app.activeLocalId = c.id;
		const failed = vi.spyOn(app, 'reportError');
		vi.mocked(ctrl.saveCaseModule).mockRejectedValueOnce(new Error('Save failed'));
		await file.saveCase(c);
		expect(file.busy).toBe(false);
		expect(failed).toHaveBeenCalledOnce();
		await file.saveCase(c);
		expect(ctrl.saveCaseModule).toHaveBeenCalledTimes(2);
	});
});

describe('calculation commands', () => {
	it('only repeats on explicit Run, allows a new choice during validation and ignores covered cases', () => {
		const { app, c, saved, ctrl, config } = setup();
		const actions = calculationActions(ctrl, () => calculationCase(ctrl), config.onAction);
		c.solution = { objective_kind: 'feasibility' } as LocalCase['solution'];
		expect(calculationName(c, 'dcopf')).toBe('DC feasibility');
		expect(calculationName(c, 'acopf')).toBe('AC OPF');
		actions.choose(c, 'dcopf');
		expect(ctrl.chooseCalculation).not.toHaveBeenCalled();
		actions.choose(c, 'dcopf', true);
		c.settings.request = { calculation: 'acopf', current: () => true };
		actions.choose(c, 'acopf', true);
		actions.choose(c, 'acpf');
		c.solving = true;
		actions.choose(c, 'dcopf');
		actions.stop(c);
		app.studyView = saved;
		actions.stop(c);
		c.solving = false;
		actions.choose(c, 'dcopf', true);
		expect(vi.mocked(ctrl.chooseCalculation).mock.calls.map((args) => args[1])).toEqual([
			'dcopf',
			'acpf'
		]);
		expect(ctrl.cancelSettings).toHaveBeenCalledOnce();
		expect(config.onAction.mock.calls).toEqual([['analysis'], ['analysis'], ['stop']]);
	});

	it('does not offer distribution power flow for unsupported data, invalid settings or dispatch', () => {
		const c = {
			dispatch: { active: false },
			mcPfSupported: true,
			mcOptions: {}
		} as unknown as MulticonductorCase;
		const app = { activeMulti: c } as AppState;
		expect(powerFlowCase(app)).toBe(c);
		c.mcOptions = { max_iterations: 1.5 };
		expect(powerFlowCase(app)).toBeNull();
		c.mcOptions = {};
		Object.assign(c.dispatch, { active: true });
		expect(powerFlowCase(app)).toBeNull();
		Object.assign(c.dispatch, { active: false });
		Object.assign(c, { mcPfSupported: false });
		expect(powerFlowCase(app)).toBeNull();
	});
});

it('fits the foreground network, including saved drawings, without falling through to a covered case', () => {
	const { app, c, saved } = setup();
	expect(fitTarget(new AppState())).toBeNull();
	expect(fitTarget(app)).toBeNull();
	c.schematic = true;
	expect(fitTarget(app)).toBe(c.id);
	app.studyView = saved;
	expect(fitTarget(app)).toBe('other');
	const active = { activeLocal: c, activeWater: { id: 'water', diagram: false, placed: false } };
	expect(fitTarget(active as unknown as AppState)).toBeNull();
	active.activeWater.diagram = true;
	expect(fitTarget(active as unknown as AppState)).toBe('water');
	expect(fitTarget({ activeMulti: { id: 'feeder', schematic: true, graph: {} } } as AppState)).toBe(
		'feeder'
	);
});

it('opens a panel hidden by presentation mode even when its tab was already active', () => {
	const app = new AppState();
	app.zen = true;
	const layout = { show: vi.fn(), toggle: vi.fn() } as unknown as PanelLayout;
	const panel = { id: 'network' } as PanelRegistration;
	togglePanel(app, layout, panel);
	expect(layout.show).toHaveBeenCalledWith('network');
	expect(layout.toggle).not.toHaveBeenCalled();
	expect(app.zen).toBe(false);
	togglePanel(app, layout, panel);
	expect(layout.toggle).toHaveBeenCalledWith(panel);
});
