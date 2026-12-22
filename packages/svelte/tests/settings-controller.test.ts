import { beforeEach, expect, it, vi } from 'vitest';
vi.mock('@tellegen/engine', async (importOriginal) => ({
	...(await importOriginal<typeof import('@tellegen/engine')>()),
	resolveSettings: vi.fn(),
	probeAcOpfWorker: vi.fn(),
	solveAcOpfModule: vi.fn(),
	createStudy: vi.fn(),
	exportNetworkCase: vi.fn(),
	diagnoseLoadService: vi.fn()
}));
vi.mock('../src/lib/format.js', async (original) => ({
	...(await original<typeof import('../src/lib/format.js')>()),
	downloadText: vi.fn()
}));
import { downloadText } from '../src/lib/format.js';
import {
	resolveSettings,
	probeAcOpfWorker,
	solveAcOpfModule,
	createStudy,
	exportNetworkCase,
	diagnoseLoadService,
	type ResolvedSettings,
	type Solution
} from '@tellegen/engine';
import { Controller } from '../src/lib/controller.svelte.js';
import { AppState, CaseState, LocalCase } from '../src/lib/state.svelte.js';
import { diagnoseLiveCase } from '../src/lib/controller/diagnose.js';
import {
	calculationSettings,
	defaultCalculationSettings
} from '../src/lib/controller/case-settings.js';
import { caseRevision, createTellegenWebMcpAdapter } from '../src/lib/webmcp.js';
const resolved: ResolvedSettings = {
	version: 1,
	calculation: 'acpf',
	engine_defaults: { start: 'flat' },
	baseline: { start: 'flat' },
	overrides: { start: 'case' },
	effective: { start: 'case' }
};
function setup() {
	const app = new AppState();
	const ctrl = new Controller(app, {
		apiBase: null,
		loadDefaultCases: false,
		acOpfWasmUrl: '/acopf.wasm'
	});
	const c = new LocalCase({
		id: 'case',
		label: 'Case',
		fileName: 'case.pio.json',
		studyInputJson: 'input',
		coordsKind: 'file'
	});
	return { ctrl, c };
}
beforeEach(() => vi.resetAllMocks());
it('does not commit settings if permission ends during validation', async () => {
	const { ctrl, c } = setup();
	const permit = new AbortController();
	vi.mocked(resolveSettings).mockImplementationOnce(async () => {
		permit.abort();
		return resolved;
	});
	await expect(
		ctrl.updateSettings(c, 'acpf', { start: 'case' }, 0, false, permit.signal)
	).rejects.toMatchObject({ name: 'AbortError' });
	expect(c.settings.revision).toBe(0);
	expect(c.settings.options.acpf).toBeUndefined();
	ctrl.dispose();
});


function pending<T>() {
	let resolve!: (value: T) => void;
	const promise = new Promise<T>((done) => (resolve = done));
	return { promise, resolve };
}

function mockDcStudy() {
	const settings = { ...resolved, calculation: 'dcopf' as const };
	vi.mocked(resolveSettings).mockResolvedValue(settings);
	const solution = { objective: 31, prices: [], flows: [] } as unknown as Solution;
	const commit = vi.fn().mockResolvedValue({ solution, iterations: [], sensitivity: null });
	const study = { currentSolution: async () => solution, commit, free: vi.fn() };
	vi.mocked(createStudy).mockResolvedValue(study as unknown as Awaited<ReturnType<typeof createStudy>>);
	return { commit, solution, study };
}

function savedPoint() {
	const { ctrl, c, study, commit, solution } = toolCase();
	let instance = '';
	const setPoint = (_id: string, demand: object, ratings: object) => {
		instance = JSON.stringify({ demand, ratings });
		return { solution, iterations: [], sensitivity: null };
	};
	commit.mockImplementation(setPoint);
	Object.assign(study, {
		saveInstanceModule: async () => instance,
		saveModule: async () => instance,
		saveSolutionModule: async () => JSON.stringify({ ...JSON.parse(instance), objective: 31 }),
		currentView: async () => solution
	});
	return { ctrl, c, study, setPoint };
}

it('saves the accepted study after staging settings or canceling a different calculation', async () => {
	const { ctrl, c, study } = savedPoint();
	ctrl.runSolve(c, null);
	await vi.waitFor(() => expect(c.solving).toBe(false));
	const saved = await ctrl.captureSavedCase(c);
	expect(saved.solution).toBeDefined();
	const accepted = c.settings.accepted;
	const before = caseRevision(c);
	vi.mocked(resolveSettings).mockResolvedValueOnce(defaultCalculationSettings('dcopf'));
	await ctrl.updateSettings(c, 'dcopf', {}, c.settings.revision);
	expect(caseRevision(c)).not.toBe(before);
	expect(ctrl.canSaveSolution(c)).toBe(true);
	expect(await ctrl.captureSavedCase(c)).toEqual(saved);
	vi.mocked(resolveSettings).mockResolvedValue(resolved);
	await ctrl.updateSettings(c, 'acpf', { start: 'case' }, c.settings.revision);
	const abort = new AbortController();
	vi.mocked(createStudy).mockImplementationOnce(async () => {
		abort.abort();
		throw abort.signal.reason;
	});
	await expect(ctrl.runSettings(c, abort.signal)).rejects.toMatchObject({ name: 'AbortError' });
	expect(c.settings.accepted).toBe(accepted);
	expect(await ctrl.captureSavedCase(c)).toEqual(saved);
	await ctrl.saveSolutionModule(c);
	await ctrl.saveCaseModule(c);
	expect(vi.mocked(downloadText).mock.calls.map(([text]) => text)).toEqual([
		saved.solution,
		saved.input
	]);
	expect(study.commit).toHaveBeenCalledOnce();
	ctrl.dispose();
});

it.each(['none', 'ratings', 'demand', 'settings', 'module'])(
	'exports only current inputs after a delayed commit (host change: %s)',
	async (change) => {
		const { ctrl, c, study, setPoint } = savedPoint();
		const gate = pending<void>();
		study.commit.mockImplementationOnce(async (...args: Parameters<typeof setPoint>) => {
			const point = setPoint(...args);
			await gate.promise;
			return point;
		});
		c.ratings = { 1: -1 };
		ctrl.runSolve(c, null);
		await vi.waitFor(() => expect(study.commit).toHaveBeenCalledOnce());
		if (change === 'ratings') c.ratings = { 1: -2 };
		if (change === 'demand') c.deltas = { 2: 3 };
		if (change === 'settings') c.settings.revision++;
		if (change === 'module') c.studyInputJson = 'updated';
		gate.resolve();
		await vi.waitFor(() => expect(c.solving).toBe(false));
		await ctrl.saveSolutionModule(c);
		await ctrl.saveCaseModule(c);
		const files = vi.mocked(downloadText).mock.calls.map(([text]) => JSON.parse(text));
		const current = { demand: c.deltas, ratings: c.ratings };
		if (change === 'none') {
			expect(files).toEqual([{ ...current, objective: 31 }, current]);
		} else {
			expect(c.solution).toBeNull();
			expect(ctrl.canSaveSolution(c)).toBe(false);
			expect(files).toEqual([current]);
		}
		ctrl.dispose();
	}
);

it('does not export an intermediate edit after the host returns to the solved inputs', async () => {
	const { ctrl, c } = savedPoint();
	ctrl.runSolve(c, null);
	await vi.waitFor(() => expect(c.solving).toBe(false));
	c.deltas = { 1: 2 };
	await ctrl.saveCaseModule(c);
	c.deltas = {};
	await ctrl.saveCaseModule(c);
	const files = vi.mocked(downloadText).mock.calls.map(([text]) => JSON.parse(text));
	expect(files).toEqual([
		{ demand: { 1: 2 }, ratings: {} },
		{ demand: {}, ratings: {} }
	]);
	ctrl.dispose();
});

it('does not reuse a pending or completed study built for different accepted settings', async () => {
	const { ctrl, c, study } = savedPoint();
	const deferred = pending<Awaited<ReturnType<typeof createStudy>>>();
	const old = { ...study, free: vi.fn() };
	vi.mocked(createStudy).mockReturnValueOnce(deferred.promise);
	const earlier = ctrl.getStudy(c, 'input');
	const dc = defaultCalculationSettings('dcopf');
	c.settings.accepted = { ...dc, effective: { ...dc.effective, angle_difference: false } };
	const later = ctrl.getStudy(c, 'input');
	deferred.resolve(old as unknown as Awaited<ReturnType<typeof createStudy>>);
	expect(await earlier).toBeNull();
	expect(await later).toBe(study);
	expect(old.free).toHaveBeenCalledOnce();
	expect(createStudy).toHaveBeenLastCalledWith('input', 'dcopf', {
		settings: { calculation: 'dcopf', overrides: c.settings.accepted.effective }
	});
	c.settings.accepted = dc;
	await ctrl.getStudy(c, 'input');
	expect(createStudy).toHaveBeenCalledTimes(3);
	ctrl.dispose();
});

it('rejects a settings candidate if a host edit arrives before the result', async () => {
	const { ctrl, c, study, setPoint } = savedPoint();
	study.commit.mockImplementationOnce((...args: Parameters<typeof setPoint>) => {
		c.deltas = { 1: 4 };
		return setPoint(...args);
	});
	await expect(ctrl.runSettings(c)).rejects.toThrow('Case changed');
	expect(c.solution).toBeNull();
	expect(study.free).toHaveBeenCalledOnce();
	ctrl.dispose();
});

function toolCase() {
	const { ctrl, c } = setup();
	const { commit, solution, study } = mockDcStudy();
	c.network = { buses: [], branches: [] } as unknown as NonNullable<typeof c.network>;
	ctrl.app.addLocal(c);
	const adapter = createTellegenWebMcpAdapter(ctrl);
	const signal = new AbortController().signal;
	const edit = (formulation: string) =>
		adapter.updateCase(
			{
				caseId: c.id,
				expectedRevision: caseRevision(c),
				mode: 'set',
				formulation,
				demand: [],
				ratings: []
			},
			signal
		);
	return { ctrl, c, commit, solution, study, adapter, edit, signal };
}

it.each(['case', 'revision'])(
	'cancels the download if the %s changes before writing',
	async (change) => {
		const { ctrl, c, adapter } = toolCase();
		c.formulation = 'acopf';
		const revision = caseRevision(c);
		const abort = new AbortController();
		const other = new LocalCase({ id: 'other', fileName: 'b.json', label: 'B' });
		other.network = c.network;
		vi.mocked(exportNetworkCase).mockImplementationOnce(async () => {
			if (change === 'case') ctrl.app.addLocal(other);
			ctrl.app.error = 'B failed';
			if (change === 'revision') c.settings.revision++;
			return { text: '{}', extension: 'pio.json', diagnostics: [] };
		});

		await expect(
			adapter.files!.exportCase(
				{ caseId: c.id, expectedRevision: revision, format: 'pio-module' },
				abort.signal
			)
		).rejects.toMatchObject({ code: change === 'case' ? 'STALE_CASE' : 'STALE_REVISION' });
		expect(downloadText).not.toHaveBeenCalled();
		expect(ctrl.app.error).toBe('B failed');
		ctrl.dispose();
	}
);

it('keeps the download receipt and error banner on their respective cases', async () => {
	const { ctrl, c, adapter } = toolCase();
	c.formulation = 'acopf';
	const revision = caseRevision(c);
	const abort = new AbortController();
	const other = new LocalCase({ id: 'other', fileName: 'b.json', label: 'B' });
	other.network = c.network;
	vi.mocked(exportNetworkCase).mockImplementationOnce(async () => {
		return { text: '{}', extension: 'pio.json', diagnostics: [] };
	});
	vi.mocked(downloadText).mockImplementationOnce(() => {
		ctrl.app.addLocal(other);
		ctrl.app.error = 'B failed';
		c.settings.revision++;
		abort.abort();
	});
	const result = await adapter.files!.exportCase(
		{ caseId: c.id, expectedRevision: revision, format: 'pio-module' },
		abort.signal
	);
	expect(downloadText).toHaveBeenCalledWith('{}', 'Case.pio.json', 'application/json');
	expect(result).toMatchObject({
		case_id: c.id,
		revision,
		formulation: 'acopf',
		units: { rating: 'MVA' },
		file_name: 'Case.pio.json',
		downloaded: true
	});
	expect(ctrl.activeSolvable).toBe(other);
	expect(ctrl.app.error).toBe('B failed');
	ctrl.dispose();
});

it('discards a prepared edit when a replacement reuses the source case ID', async () => {
	const { ctrl, c, commit, solution, edit } = toolCase();
	const other = new LocalCase({ id: c.id, fileName: 'b.json', label: 'B' });
	other.network = c.network;
	vi.mocked(resolveSettings).mockResolvedValueOnce(resolved);
	commit.mockImplementationOnce(async () => {
		ctrl.app.localCases = [other];
		return { solution, iterations: [], sensitivity: null };
	});
	await expect(edit('acpf')).rejects.toMatchObject({ code: 'STALE_CASE' });
	expect(ctrl.activeSolvable).toBe(other);
	expect(c.solution).toBeNull();
	expect(other.solution).toBeNull();
	expect(ctrl.app.displayMode).toBe('price');
	expect(ctrl.caseStudies.has(c)).toBe(false);
	ctrl.dispose();
});

it.each(['update', 'reset', 'run'] as const)(
	'returns the source settings and revision after switching cases during WebMCP %s',
	async (action) => {
		const { ctrl, c, adapter, signal, commit } = toolCase();
		const other = new LocalCase({ id: 'other', fileName: 'b.json', label: 'B' });
		other.network = c.network;
		c.settings.calculation = 'acpf';
		c.settings.options = { acpf: resolved.overrides };
		const validation = pending<ResolvedSettings>();
		vi.mocked(resolveSettings).mockReturnValueOnce(validation.promise);
		const before = caseRevision(c);
		const running = adapter.settings!(
			{
				action,
				scope: 'calculation',
				caseId: c.id,
				expectedRevision: before,
				settingsRevision: 0
			},
			signal
		);
		await Promise.resolve();
		expect(resolveSettings).toHaveBeenCalledOnce();
		ctrl.app.addLocal(other);
		ctrl.app.selectedBranch = 1;
		ctrl.app.displayMode = 'price';
		const target = action === 'reset' ? defaultCalculationSettings('acpf') : resolved;
		validation.resolve(target);
		const result = await running;
		expect(caseRevision(c)).not.toBe(before);
		expect(result).toMatchObject({
			case_id: c.id,
			revision: caseRevision(c),
			settings_revision: c.settings.revision,
			calculation: 'acpf',
			formulation: action === 'run' ? 'acpf' : 'dcopf',
			selected: target.effective,
			accepted: action === 'run' ? target.effective : null,
			units: { rating: action === 'run' ? 'MVA' : 'MW' }
		});
		if (action === 'run')
			expect(commit).toHaveBeenCalledWith(c.id, {}, {}, null, expect.any(AbortSignal));
		expect(ctrl.activeSolvable).toBe(other);
		expect(ctrl.app.displayMode).toBe('price');
		expect(other.settings.revision).toBe(0);
		expect(other.solution).toBeNull();
		ctrl.dispose();
	}
);

it('cancels WebMCP settings validation before committing a patch', async () => {
	const { ctrl, c, adapter } = toolCase();
	const validation = pending<ResolvedSettings>();
	vi.mocked(resolveSettings).mockReturnValueOnce(validation.promise);
	const abort = new AbortController();
	const running = adapter.settings!(
		{
			action: 'update',
			scope: 'calculation',
			caseId: c.id,
			expectedRevision: caseRevision(c),
			settingsRevision: 0,
			calculation: 'acpf',
			patch: resolved.overrides
		},
		abort.signal
	);
	await Promise.resolve();
	expect(resolveSettings).toHaveBeenCalledOnce();
	abort.abort();
	validation.resolve(resolved);
	await expect(running).rejects.toMatchObject({ name: 'AbortError' });
	expect(c.settings.revision).toBe(0);
	expect(c.settings.options).toEqual({});
	ctrl.dispose();
});

it.each(['implicit', 'applied', 'pending', 'unrun'] as const)(
	'synchronizes the %s calculation selection across WebMCP formulation changes',
	async (selection) => {
		const { ctrl, c, edit } = toolCase();
		const dc = defaultCalculationSettings('dcopf');
		const draft = {
			...dc,
			overrides: { angle_difference: false },
			effective: { ...dc.effective, angle_difference: false }
		};
		const pending = selection === 'pending' || selection === 'unrun';
		vi.mocked(resolveSettings).mockResolvedValue(dc);
		if (selection === 'applied' || selection === 'pending')
			await ctrl.applySettings(c, 'dcopf', {}, 0);
		if (pending) {
			vi.mocked(resolveSettings).mockResolvedValueOnce(draft);
			await ctrl.updateSettings(c, 'dcopf', draft.overrides, c.settings.revision);
		}
		const before = c.settings.revision;
		vi.mocked(resolveSettings).mockResolvedValueOnce(resolved);
		await edit('acpf');
		expect(ctrl.inspectSettings(c)).toMatchObject({
			settings_revision: before + 1,
			calculation: pending ? 'dcopf' : 'acpf',
			selected: pending ? draft.effective : resolved.effective,
			accepted_calculation: 'acpf',
			accepted: resolved.effective,
			pending
		});
		// Another edit to the active point leaves the draft alone.
		await edit('acpf');
		expect(c.settings.revision).toBe(before + 1);
		expect(ctrl.inspectSettings(c).pending).toBe(pending);
		vi.mocked(resolveSettings).mockResolvedValueOnce(pending ? draft : dc);
		await edit('dcopf');
		expect(ctrl.inspectSettings(c)).toMatchObject({
			settings_revision: before + 2,
			calculation: 'dcopf',
			selected: pending ? draft.effective : dc.effective,
			accepted_calculation: 'dcopf',
			pending: false
		});
		ctrl.dispose();
	}
);

async function pendingChoice(stage: string) {
	const { ctrl, c } = setup();
	ctrl.app.addLocal(c);
	const { solution } = mockDcStudy();
	const asset = pending<boolean>();
	const validation = pending<ResolvedSettings>();
	if (stage === 'asset') vi.mocked(probeAcOpfWorker).mockReturnValueOnce(asset.promise);
	else {
		if (stage === 'run') vi.mocked(resolveSettings).mockResolvedValueOnce(resolved);
		vi.mocked(resolveSettings).mockReturnValueOnce(validation.promise);
	}
	const next = stage === 'asset' ? 'acopf' : 'acpf';
	const first = ctrl.chooseCalculation(c, next);
	if (stage === 'run') await vi.waitFor(() => expect(resolveSettings).toHaveBeenCalledTimes(2));
	expect(c.settings.request?.calculation).toBe(next);
	const finish = () => {
		asset.resolve(true);
		validation.resolve(resolved);
		return first;
	};
	return { ctrl, c, solution, finish };
}

it.each(['asset', 'update', 'run'])(
	'keeps a later choice of the original formulation during a slow %s',
	async (stage) => {
		const { ctrl, c, solution, finish } = await pendingChoice(stage);
		await ctrl.chooseCalculation(c, 'dcopf');
		await finish();
		expect(c.settings.request).toBeNull();
		expect(c.settings.calculation).toBe('dcopf');
		expect(c.formulation).toBe('dcopf');
		expect(c.solution).toBe(solution);
		expect(c.failedCalculation).toBeNull();
		expect(ctrl.app.error).toBeNull();
		expect(createStudy).toHaveBeenCalledOnce();
		expect(solveAcOpfModule).not.toHaveBeenCalled();
		ctrl.dispose();
	}
);

it.each(['asset', 'update', 'run'])(
	'does not start a removed background case after a pending %s',
	async (stage) => {
		const { ctrl, c, finish } = await pendingChoice(stage);
		ctrl.app.activeLocalId = null;
		await ctrl.removeLocalCase(c);
		await finish();
		expect(c.settings.request).toBeNull();
		expect(c.failedCalculation).toBeNull();
		expect(ctrl.app.error).toBeNull();
		expect(createStudy).not.toHaveBeenCalled();
		expect(solveAcOpfModule).not.toHaveBeenCalled();
		ctrl.dispose();
	}
);

it('skips Study construction if the case closes during baseline validation', async () => {
	const { ctrl, c } = setup();
	ctrl.app.addLocal(c);
	c.settings.baselines = { dcopf: { thermal: 'all' } };
	const validation = pending<ResolvedSettings>();
	vi.mocked(resolveSettings).mockReturnValueOnce(validation.promise);
	const study = ctrl.getStudy(c, 'input');
	await ctrl.removeLocalCase(c);
	validation.resolve({ ...resolved, calculation: 'dcopf' });
	await expect(study).resolves.toBeNull();
	expect(createStudy).not.toHaveBeenCalled();
	ctrl.dispose();
});

it('keeps pending settings local to the case as the panel switches from A to B', async () => {
	const { ctrl, c: a } = setup();
	const b = new LocalCase({ id: 'b', label: 'B', fileName: 'b.json', studyInputJson: 'b' });
	ctrl.app.addLocal(a);
	const { solution } = mockDcStudy();
	const validation = pending<ResolvedSettings>();
	vi.mocked(resolveSettings).mockReturnValueOnce(validation.promise);
	const first = ctrl.applySettings(a, 'acpf', {}, 0, false, () => ctrl.app.activeLocal === a);
	expect(a.settings.request).not.toBeNull();
	ctrl.app.addLocal(b);
	expect(b.settings.request).toBeNull();
	await ctrl.applySettings(b, 'dcopf', {}, 0, false, () => ctrl.app.activeLocal === b);
	expect(b.solution).toBe(solution);
	expect(b.settings.request).toBeNull();
	validation.resolve(resolved);
	await expect(first).rejects.toMatchObject({ name: 'AbortError' });
	expect(a.settings.revision).toBe(0);
	expect(a.settings.request).toBeNull();
	expect(createStudy).toHaveBeenCalledOnce();
	ctrl.dispose();
});

it('uses the column returned by the candidate Study for an explicit calculation', async () => {
	const { ctrl, c } = setup();
	ctrl.app.addLocal(c);
	ctrl.app.selectedBranch = 2;
	const { commit, solution } = mockDcStudy();
	const column = { branch: 2, values: [{ bus: 1, value: 0.12 }] };
	commit.mockResolvedValue({ solution, iterations: [], sensitivity: column });
	await ctrl.runSettings(c);
	expect(commit).toHaveBeenCalledWith(c.id, {}, {}, { branch: 2 }, expect.any(AbortSignal));
	expect(c.sensitivity).toBe(column);
	ctrl.dispose();
});

it('forks a hosted DC result with its displayed convention while new controls are pending', async () => {
	const c = new CaseState({ id: 'hosted', name: 'Hosted' } as ConstructorParameters<
		typeof CaseState
	>[0]);
	c.solution = { objective: 42, branch_susceptance_formula: 'tap_adjusted_reactance' } as Solution;
	c.settings.options = { dcopf: { angle_difference: false, branch_susceptance_formula: null } };
	expect(c.settings.accepted).toBeNull();
	await calculationSettings(c);
	expect(resolveSettings).toHaveBeenCalledWith({
		calculation: 'dcopf',
		baseline: { branch_susceptance_formula: 'tap_adjusted_reactance' },
		overrides: {}
	});
	c.settings.options.acpf = { start: 'case' };
	await calculationSettings(c, 'acpf');
	expect(resolveSettings).toHaveBeenLastCalledWith({
		calculation: 'acpf',
		baseline: {},
		overrides: { start: 'case' }
	});
});
it('an input change during asynchronous settings validation prevents a stale patch from committing', async () => {
	const { ctrl, c } = setup();
	let finish!: (value: ResolvedSettings) => void;
	vi.mocked(resolveSettings).mockReturnValue(new Promise((resolve) => (finish = resolve)));
	const pending = ctrl.updateSettings(c, 'acpf', { start: 'case' }, 0);
	c.revisionGeneration++;
	finish(resolved);
	await expect(pending).rejects.toThrow('Settings changed; run again');
	expect(c.settings.revision).toBe(0);
	expect(c.settings.calculation).toBeNull();
	expect(c.formulation).toBe('dcopf');
	ctrl.dispose();
});
it('a failed candidate calculation retains the accepted result and its provenance', async () => {
	const { ctrl, c } = setup();
	const previous = { objective: 123 } as unknown as Solution;
	const accepted: ResolvedSettings = {
		version: 1,
		calculation: 'dcopf',
		engine_defaults: {},
		baseline: {},
		overrides: {},
		effective: {}
	};
	c.solution = previous;
	c.settings.accepted = accepted;
	c.settings.calculation = 'acpf';
	c.settings.options = { acpf: { start: 'case' } };
	vi.mocked(resolveSettings).mockResolvedValue(resolved);
	vi.mocked(createStudy).mockRejectedValue(new Error('candidate did not converge'));
	await expect(ctrl.runSettings(c)).rejects.toThrow('candidate did not converge');
	expect(c.solution).toBe(previous);
	expect(c.settings.accepted).toBe(accepted);
	expect(c.formulation).toBe('dcopf');
	expect(c.solving).toBe(false);
	ctrl.dispose();
});

it('diagnoses a failed DC settings run using its attempted controls even after a draft changes', async () => {
	const { ctrl, c } = setup();
	c.network = { buses: [], branches: [] } as unknown as NonNullable<typeof c.network>;
	ctrl.app.addLocal(c);
	const relaxed: ResolvedSettings = {
		...resolved,
		calculation: 'dcopf',
		effective: { angle_difference: false }
	};
	const constrained: ResolvedSettings = { ...relaxed, effective: { angle_difference: true } };
	c.settings.accepted = relaxed;
	c.settings.calculation = 'dcopf';
	vi.mocked(resolveSettings).mockResolvedValue(constrained);
	vi.mocked(createStudy).mockRejectedValue(new Error('candidate is infeasible'));
	await expect(ctrl.runSettings(c)).rejects.toThrow('infeasible');
	c.settings.options.dcopf = { angle_difference: false };
	c.settings.revision++;
	vi.mocked(diagnoseLoadService).mockResolvedValue({ unserved_mw: 4 } as Awaited<
		ReturnType<typeof diagnoseLoadService>
	>);
	await expect(diagnoseLiveCase(ctrl)).resolves.toMatchObject({ unserved_mw: 4 });
	expect(vi.mocked(diagnoseLoadService).mock.calls[0][3]).toEqual(constrained);
	expect(c.settings.accepted).toBe(relaxed);
	ctrl.dispose();
});

it('a legacy server fallback never silently replaces custom calculation settings with defaults', () => {
	const { ctrl } = setup();
	const c = new CaseState({
		id: 'server',
		name: 'Server'
	} as ConstructorParameters<typeof CaseState>[0]);
	const previous = { objective: 123 } as unknown as Solution;
	c.solution = previous;
	c.solving = true;
	c.settings.accepted = {
		version: 1,
		calculation: 'dcopf',
		engine_defaults: { angle_difference: true },
		baseline: { angle_difference: true },
		overrides: { angle_difference: false },
		effective: { angle_difference: false }
	};
	ctrl.serverSolve(c, null);
	expect(c.solution).toBe(previous);
	expect(c.solving).toBe(false);
	expect(ctrl.app.error).toBe("Server can't apply settings");
	ctrl.dispose();
});

it('a saved balanced network restores its recorded calculation as the initial selection', () => {
	const c = new LocalCase({
		id: 'saved',
		label: 'Saved',
		fileName: 'saved.pio.json',
		coordsKind: 'file',
		studyInputJson: JSON.stringify({
			extensions: {
				'tellegen.calculation_settings': {
					version: 1,
					calculation: 'acpf',
					overrides: { start: 'case' }
				}
			}
		})
	});
	expect(c.formulation).toBe('acpf');
	expect(c.settings.calculation).toBe('acpf');
	expect(c.settings.baselines.acpf).toEqual({
		start: 'case',
		max_iterations: 50,
		restarts: 4,
		fallback_to_flat: true,
		tolerance: 1e-8,
		max_q_rounds: 12,
		enforce_q_limits: true,
		q_limit_tolerance: 1e-6,
		reference_policy: 'designate'
	});
});

it('cancelling a candidate Study discards its result and frees the candidate', async () => {
	const { ctrl, c } = setup();
	const previous = { objective: 123 } as unknown as Solution;
	c.solution = previous;
	c.settings.calculation = 'acpf';
	c.settings.options = { acpf: { start: 'case' } };
	vi.mocked(resolveSettings).mockResolvedValue(resolved);
	let finish!: (value: unknown) => void;
	const commit = vi.fn(() => new Promise((resolve) => (finish = resolve)));
	const free = vi.fn();
	vi.mocked(createStudy).mockResolvedValue({
		currentSolution: async () => previous,
		commit,
		free
	} as unknown as Awaited<ReturnType<typeof createStudy>>);
	const pending = ctrl.runSettings(c);
	const rejected = expect(pending).rejects.toThrow();
	await vi.waitFor(() => expect(commit).toHaveBeenCalled());
	expect(ctrl.canCancelSettings(c)).toBe(true);
	ctrl.cancelSettings(c);
	finish({ solution: { objective: 999 }, iterations: [] });
	await rejected;
	expect(c.solution).toBe(previous);
	expect(c.formulation).toBe('dcopf');
	expect(c.solving).toBe(false);
	expect(free).toHaveBeenCalledOnce();
	ctrl.dispose();
});

it('a cleared field removes its override instead of sending an undefined setting', async () => {
	const { ctrl, c } = setup();
	c.settings.options = { acpf: { start: 'case' } };
	vi.mocked(resolveSettings).mockResolvedValue({
		...resolved,
		overrides: {},
		effective: {}
	});
	await ctrl.updateSettings(c, 'acpf', { start: undefined }, 0);
	expect(vi.mocked(resolveSettings)).toHaveBeenCalledWith({
		calculation: 'acpf',
		baseline: {},
		overrides: {}
	});
	ctrl.dispose();
});

it('a successful partial lazy-settings run is no longer pending', async () => {
	const { ctrl, c } = setup();
	const normalized: ResolvedSettings = {
		version: 1,
		calculation: 'dcopf',
		engine_defaults: { angle_difference: true, thermal: 'all', lazy: null },
		baseline: { angle_difference: true, thermal: 'all', lazy: null },
		overrides: { lazy: { near_binding: 0.9 } },
		effective: {
			angle_difference: true,
			thermal: 'all',
			lazy: { near_binding: 0.9, max_rounds: 20 }
		}
	};
	vi.mocked(resolveSettings).mockResolvedValue(normalized);
	await ctrl.updateSettings(c, 'dcopf', { lazy: { near_binding: 0.9 } }, 0);
	c.solveDetail = '42 NLP iterations';
	const solution = { objective: 123 } as unknown as Solution;
	vi.mocked(createStudy).mockResolvedValue({
		currentSolution: async () => solution,
		commit: async () => ({ solution, iterations: [] }),
		free: vi.fn()
	} as unknown as Awaited<ReturnType<typeof createStudy>>);
	await ctrl.runSettings(c);
	expect(ctrl.inspectSettings(c).selected).toEqual(normalized.effective);
	expect(ctrl.inspectSettings(c).pending).toBe(false);
	expect(c.solveDetail).toBeNull();
	ctrl.dispose();
});

it('patching a reopened distribution Study preserves restored model settings', async () => {
	const { MulticonductorCase } = await import('../src/lib/state.svelte.js');
	const { DEFAULT_MC_PF_OPTIONS } = await import('@tellegen/engine');
	const { ctrl } = setup();
	const c = new MulticonductorCase({
		id: 'restored',
		label: 'Restored',
		fileName: 'saved.pio.json',
		summary: {
			module_json: 'input',
			mc_pf_enabled: true,
			mc_pf_supported: true
		},
		graph: { buses: [], edges: [] },
		coordsKind: 'planar'
	} as ConstructorParameters<typeof MulticonductorCase>[0]);
	// StudyWorkspace.#showMulti restores settings this way after ingestion.
	c.mcOptions = {
		...DEFAULT_MC_PF_OPTIONS,
		v_min_pu: 1.01,
		max_iterations: 200
	};
	c.settings.baselines = { mc_ac_pf: { ...c.mcOptions } };
	vi.mocked(resolveSettings).mockImplementation(
		async (request) =>
			({
				version: 1,
				calculation: request.calculation,
				engine_defaults: { ...DEFAULT_MC_PF_OPTIONS },
				baseline: { ...DEFAULT_MC_PF_OPTIONS, ...request.baseline },
				overrides: request.overrides ?? {},
				effective: {
					...DEFAULT_MC_PF_OPTIONS,
					...request.baseline,
					...request.overrides
				}
			}) as ResolvedSettings
	);
	await ctrl.updateSettings(c, 'mc_ac_pf', { damping: 0.8 }, 0);
	expect(c.mcOptions.v_min_pu).toBe(1.01);
	expect(c.mcOptions.max_iterations).toBe(200);
	await ctrl.updateSettings(c, 'mc_ac_pf', {}, c.settings.revision, true);
	expect(c.mcOptions).toEqual({
		...DEFAULT_MC_PF_OPTIONS,
		v_min_pu: 1.01,
		max_iterations: 200
	});
	ctrl.dispose();
});

it('an explicit null DC convention overrides a nondefault baseline', () => {
	const { ctrl, c } = setup();
	c.settings.baselines = { dcopf: { branch_susceptance_formula: 'reactance_only' } };
	expect(c.branchSusceptanceFormula).toBe('reactance_only');
	c.settings.options = { dcopf: { branch_susceptance_formula: null } };
	expect(c.branchSusceptanceFormula).toBeUndefined();
	c.settings.resolved = {
		dcopf: { ...resolved, calculation: 'dcopf', effective: { branch_susceptance_formula: null } }
	};
	expect(c.branchSusceptanceFormula).toBeUndefined();
	ctrl.dispose();
});

it('server paths and saves follow the displayed DC convention, not a pending one', async () => {
	const { ctrl, c } = setup();
	const dcResolved = (formula: string | null): ResolvedSettings => ({
		version: 1,
		calculation: 'dcopf',
		engine_defaults: { branch_susceptance_formula: null },
		baseline: { branch_susceptance_formula: null },
		overrides: formula ? { branch_susceptance_formula: formula } : {},
		effective: { branch_susceptance_formula: formula }
	});
	// Before any result, the Study's accepted convention counts.
	c.settings.accepted = dcResolved('reactance_only');
	expect(c.resultDcFormula).toBe('reactance_only');

	// A legacy result is displayed; a variant is selected but not yet run.
	c.solution = { objective: 1, branch_susceptance_formula: 'series_susceptance' } as Solution;
	c.settings.accepted = dcResolved(null);
	vi.mocked(resolveSettings).mockResolvedValue(dcResolved('tap_adjusted_reactance'));
	await ctrl.updateSettings(
		c,
		'dcopf',
		{ branch_susceptance_formula: 'tap_adjusted_reactance' },
		0
	);
	expect(c.branchSusceptanceFormula).toBe('tap_adjusted_reactance');
	expect(c.resultDcFormula).toBe('series_susceptance');
	await expect(ctrl.captureSavedCase(c)).resolves.toEqual({ input: 'input' });

	// A variant result is displayed; a return to legacy is pending.
	c.solution = { objective: 2, branch_susceptance_formula: 'tap_adjusted_reactance' } as Solution;
	c.settings.accepted = dcResolved('tap_adjusted_reactance');
	vi.mocked(resolveSettings).mockResolvedValue(dcResolved(null));
	await ctrl.updateSettings(c, 'dcopf', { branch_susceptance_formula: null }, c.settings.revision);
	expect(c.branchSusceptanceFormula).toBeUndefined();
	expect(c.resultDcFormula).toBe('tap_adjusted_reactance');
	await expect(ctrl.captureSavedCase(c)).rejects.toThrow('Wait for the solve');
	ctrl.dispose();
});
