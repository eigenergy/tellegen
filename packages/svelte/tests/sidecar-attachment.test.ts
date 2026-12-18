import { beforeEach, describe, expect, it, vi } from 'vitest';
import { AppState, CaseState, LocalCase } from '../src/lib/state.svelte.js';
import { downloadText } from '../src/lib/format.js';
import { Controller, NOTICES } from '../src/lib/controller.svelte.js';
import { showImportResult } from '../src/lib/controller/case-imports.js';
import { resolveTellegenUiConfig } from '../src/lib/context.svelte.js';
import type { TellegenApiClient } from '../src/lib/api.js';
import type { WaterCase } from '../src/lib/water.svelte.js';
import {
	applyDisplayGeo,
	applyGeo,
	createStudy,
	exportNetworkCase,
	extractGeo,
	ingestCase,
	ingestJsonDrop,
	parseGeo
} from '@tellegen/engine';

vi.mock('../src/lib/format.js', async (original) => ({
	...(await original<typeof import('../src/lib/format.js')>()),
	downloadText: vi.fn()
}));
vi.mock('@tellegen/engine', async (importOriginal) => ({
	...(await importOriginal<typeof import('@tellegen/engine')>()),
	ingestCase: vi.fn(async () => payload('base')),
	ingestJsonDrop: vi.fn(async () => ({ kind: 'balanced', payload: payload('base') })),
	parseGeo: vi.fn(async () => ({ layer: '{"id":"coordinates"}', diagnostics: [] })),
	parseDisplay: vi.fn(async () => ({ layer: 'drawing', diagnostics: [] })),
	applyGeo: vi.fn(async (input: string, layer: string) => ({
		...payload(`${input}:${layer}`),
		view: geographic,
		report: { matched_buses: 2, matched_branches: 1, unmatched_features: 0, notes: [] }
	})),
	applyDisplayGeo: vi.fn(async () => ({
		...payload('drawing'),
		view: drawing,
		report: { matched_buses: 2, matched_branches: 1, unmatched_features: 0, notes: [] }
	})),
	extractGeo: vi.fn(async () => 'final-geography'),
	exportNetworkCase: vi.fn(async () => ({
		text: 'current-network',
		extension: 'pio.json',
		diagnostics: []
	})),
	createStudy: vi.fn(() => {
		throw new Error('Unexpected solve');
	})
}));

const geographic = {
	buses: [1, 2].map((id) => ({ id, lon: -80 + id, lat: 35, demand_mw: id * 10, gen_mw: 100 })),
	branches: [
		{
			id: 1,
			from: 1,
			to: 2,
			rate_mw: 100,
			status: 1,
			path: [
				[-79, 35],
				[-78, 35]
			]
		}
	]
};
const drawing = { ...geographic, coordinate_space: 'diagram' as const };
function payload(module_json: string) {
	return {
		name: 'Example',
		n_bus: 2,
		n_branch: 1,
		n_gen: 1,
		base_mva: 100,
		coords_kind: 'file',
		module_json,
		topology: { buses: geographic.buses, branches: geographic.branches },
		view: geographic,
		warnings: []
	};
}
function host() {
	const app = new AppState();
	const ctrl = new Controller(app, { api: {} as TellegenApiClient });
	vi.spyOn(app, 'requestFrame').mockResolvedValue(undefined);
	vi.spyOn(ctrl, 'maybeStartLocalSolve').mockImplementation(() => {});
	return { app, ctrl };
}
const files = () => [
	new File(['m'], 'example.m'),
	new File(['csv'], 'positions.csv'),
	new File(['pwd'], 'drawing.pwd')
];

beforeEach(() => vi.clearAllMocks());

it('activates only the one approved case and checks cancellation after reading it', async () => {
	const { app, ctrl } = host();
	const permit = new AbortController();
	const guard = { signal: permit.signal, opened: vi.fn() };
	await ctrl.ingestFiles(files(), undefined, guard);
	await ctrl.ingestFiles([files()[1]], undefined, guard);
	expect(guard.opened).not.toHaveBeenCalled();
	const file = files()[0];
	const read = file.arrayBuffer.bind(file);
	vi.spyOn(file, 'arrayBuffer').mockImplementation(async () => {
		const bytes = await read();
		permit.abort();
		return bytes;
	});
	await ctrl.ingestFiles([file], undefined, guard);
	expect(guard.opened).not.toHaveBeenCalled();
	expect(app.activeLocal).toBeNull();
	guard.signal = new AbortController().signal;
	await ctrl.ingestFiles([files()[0]], undefined, guard);
	expect(guard.opened).toHaveBeenCalledExactlyOnceWith(app.activeLocal);
	expect(app.localCases).toHaveLength(1);
});

it('passes case bytes and a suffix to the reader without the local filename', async () => {
	const { ctrl } = host();
	const bytes = new Uint8Array([77, 0, 255]);
	await ctrl.ingestFiles([new File([bytes], 'line.study.M')]);
	expect(ingestCase).toHaveBeenCalledExactlyOnceWith(bytes, '.m');
});

it('keeps actions and later imports working when optional host observers throw', async () => {
	const { app, ctrl } = host();
	const fail = () => {
		throw Error('host observer');
	};
	resolveTellegenUiConfig({ onAction: fail }).onAction?.('export');
	vi.spyOn(ctrl, 'probeCollections').mockResolvedValue(true);
	const open = vi.spyOn(ctrl.collectionImport, 'start').mockResolvedValue(undefined);
	const items = [{ kind: 'file', webkitGetAsEntry: () => ({ isDirectory: true }) }];
	ctrl.ingestDrop({ items, files: [] } as unknown as DataTransfer, fail);
	await vi.waitFor(() => expect(open).toHaveBeenCalledOnce());
	await ctrl.ingestFiles(files(), () => fail);
	expect(app.error).toBeNull();
	expect(app.activeLocal).toBeTruthy();
	showImportResult(app.activeLocal!);
});

describe('coordinate attachments', () => {
	it.each(['acpf', 'acopf'] as const)(
		'starts a dropped declared %s instance with its declared calculation',
		async (formulation) => {
			const { app, ctrl } = host();
			vi.mocked(ingestJsonDrop).mockResolvedValueOnce({
				kind: 'module',
				format: null,
				payload: { ...payload('declared-ac-instance'), formulation }
			} as never);
			await ctrl.ingestFiles([new File(['{}'], 'declared-ac-pf.pio.json')]);
			expect(app.error).toBeNull();
			expect(app.activeLocal?.formulation).toBe(formulation);
			expect(app.activeLocal?.declaredFormulation).toBe(formulation);
			expect(app.activeLocal?.studyInputJson).toBe('declared-ac-instance');
			expect(app.displayMode).toBe('voltage');
			expect(ctrl.maybeStartLocalSolve).toHaveBeenCalledWith(app.activeLocal!.id);
			ctrl.changeFormulation(app.activeLocal!, 'dcopf');
			expect(app.activeLocal?.formulation).toBe(formulation);
			expect(app.error).toContain('declared calculation');
		}
	);
	it('selects AC power flow equipment without requesting LMP derivatives or previews', async () => {
		const { app, ctrl } = host();
		const source = new CaseState({
			id: 'case-pf',
			name: 'Power flow',
			n_bus: 2,
			n_branch: 1,
			n_gen: 1
		});
		source.formulation = 'acpf';
		source.network = {
			id: source.id,
			name: source.name,
			base_mva: 100,
			synthetic_coords: false,
			...geographic
		};
		app.cases = [source];
		app.activeCaseId = source.id;
		const sensitivity = vi.spyOn(ctrl, 'browserSensitivity');
		await ctrl.selectBus(source.id, 1);
		expect(app.selectedBus).toBe(1);
		expect(app.sensitivityLoading).toBe(false);
		await ctrl.selectBranch(source.id, 1);
		expect(app.selectedBranch).toBe(1);
		expect(sensitivity).not.toHaveBeenCalled();
		ctrl.runPreview(source, 1, 5);
		ctrl.runRatingPreview(source, 1, 5);
		expect(app.previewPrices).toBeNull();
		expect(createStudy).not.toHaveBeenCalled();
	});

	it('adopts the preplaced view once and keeps the source import notes', async () => {
		const { ctrl, app } = host();
		vi.mocked(ingestCase).mockResolvedValueOnce({
			...payload('placed'),
			warnings: ['source warning'],
			view: null,
			applied: {
				...payload('placed'),
				warnings: ['placement warning'],
				report: { matched_buses: 2, matched_branches: 0, unmatched_features: 0, notes: ['joined'] }
			}
		} as never);
		await ctrl.ingestFiles(files().slice(0, 2));
		expect(ingestCase).toHaveBeenCalledWith(expect.any(Uint8Array), '.m', '{"id":"coordinates"}');
		expect(applyGeo).not.toHaveBeenCalled();
		expect(app.activeLocal?.view).toEqual(geographic);
		expect(app.activeLocal?.studyInputJson).toBe('placed');
		expect(app.activeLocal?.summary?.warnings).toEqual(['source warning']);
		expect(app.activeLocal?.geoWarnings).toEqual(
			expect.arrayContaining(['positions.csv: joined', 'placement warning'])
		);
		expect(app.activeLocal?.geoSource).toBe('positions.csv');
	});

	it('retains co-dropped geographic coordinates and a drawing without preparing an extra solve', async () => {
		const { app, ctrl } = host();
		await ctrl.ingestFiles(files());
		expect(app.error).toBeNull();
		expect(app.localCases).toHaveLength(1);
		expect(app.activeLocal?.view).toEqual(geographic);
		expect(app.activeLocal?.diagram?.view).toEqual(drawing);
		expect(app.activeLocal?.displayMode).toBe('geographic');
		expect(app.activeLocal?.studyInputJson).toBe('base:{"id":"coordinates"}');
		expect(applyDisplayGeo).toHaveBeenCalledWith(
			'base:{"id":"coordinates"}',
			expect.any(Uint8Array)
		);
		expect(createStudy).not.toHaveBeenCalled();
	});

	it('solves a diagram-only case without requiring geographic coordinates', () => {
		const { app, ctrl } = host();
		vi.mocked(ctrl.maybeStartLocalSolve).mockRestore();
		const run = vi.spyOn(ctrl, 'runSolve').mockImplementation(() => {});
		const c = new LocalCase({
			id: 'local-diagram',
			label: 'Drawing',
			fileName: 'case.m',
			studyInputJson: 'base',
			summary: payload('base') as never
		});
		c.diagram = { view: drawing, layer: 'drawing', name: 'Diagram', warnings: [] };
		c.displayMode = 'diagram';
		c.coordsKind = 'synthetic_pending';
		ctrl.addAndActivateLocal(c);
		expect(app.placingLocalId).toBeNull();
		ctrl.activateLocal(c);
		expect(app.placingLocalId).toBeNull();
		expect(c.network?.coordinate_space).toBe('diagram');
		expect(run).toHaveBeenCalledWith(c, null);

		// Add a genuinely unplaced case, then fall back to the existing drawing.
		const other = new LocalCase({ id: 'unplaced', label: 'Unplaced', fileName: 'pending.m' });
		other.coordsKind = 'synthetic_pending';
		app.addLocal(other);
		expect(app.placingLocalId).toBe(other.id);
		expect(app.removeLocal(other.id)).toEqual({ kind: 'local', id: c.id });
		expect(app.placingLocalId).toBeNull();
		expect(app.activeLocal?.diagram).toBe(c.diagram);
	});

	it('retains a matching drawing when the accompanying geographic file does not match', async () => {
		const { app, ctrl } = host();
		vi.mocked(applyGeo).mockRejectedValueOnce(new Error('No bus IDs matched'));
		await ctrl.ingestFiles(files());
		expect(app.activeLocal?.diagram?.view).toEqual(drawing);
		expect(app.error).toContain('No bus IDs matched');
	});

	it('copies the selected backend case with current edits and result, then saves without solving', async () => {
		const { app, ctrl } = host();
		const source = new CaseState({
			id: 'case-a',
			name: 'Example',
			n_bus: 2,
			n_branch: 1,
			n_gen: 1
		});
		source.studyInputJson = 'base';
		source.network = {
			id: source.id,
			name: source.name,
			base_mva: 100,
			synthetic_coords: false,
			...geographic
		};
		source.deltas = { 2: 5 };
		source.ratings = { 1: 10 };
		source.solution = {
			objective: 99,
			prices: [],
			flows: [],
			dispatch: [],
			va: [],
			w: []
		} as never;
		app.cases = [source];
		app.activeCaseId = source.id;
		const save = vi.spyOn(ctrl, 'captureSavedCase');
		save.mockResolvedValueOnce({ input: 'current-instance', solution: 'current-result' });
		const layer = JSON.stringify({ buses: geographic.buses, routes: geographic.branches[0].path });
		vi.mocked(extractGeo).mockResolvedValueOnce(layer);
		await ctrl.ingestFiles(files().slice(1));
		expect(app.error).toBeNull();
		const copy = app.activeLocal!;
		expect(copy).toBeInstanceOf(LocalCase);
		expect(copy.id).not.toBe(source.id);
		expect(copy.deltas).toEqual({ 2: 5 });
		expect(copy.ratings).toEqual({ 1: 10 });
		expect(copy.solution).toBe(source.solution);
		expect(copy.diagram?.view).toEqual(drawing);
		expect(copy.deltas).not.toBe(source.deltas);
		expect(source.studyInputJson).toBe('base');
		expect(source.network.buses).toEqual(geographic.buses);
		expect(app.cases[0]).toBe(source);
		expect(extractGeo).toHaveBeenCalledWith(copy.studyInputJson);
		const saved = await ctrl.captureSavedCase(copy);
		expect(saved.input).toBe('current-instance:' + layer);
		expect(saved.solution).toBe('current-result:' + layer);
		await ctrl.saveSolutionModule(copy);
		expect(downloadText).toHaveBeenCalledWith(
			saved.solution,
			expect.any(String),
			'application/json'
		);
		await ctrl.writeCaseFile(copy, 'pio-module');
		expect(exportNetworkCase).toHaveBeenCalledExactlyOnceWith(
			saved.solution,
			{ deltas: {}, rates: {} },
			'pio-module'
		);
		expect(downloadText).toHaveBeenLastCalledWith(
			'current-network',
			expect.any(String),
			'application/json'
		);
		expect(createStudy).not.toHaveBeenCalled();
	});

	it('does not attach to an unrelated local case when no case is selected', async () => {
		const { app, ctrl } = host();
		const unrelated = new LocalCase({
			id: 'local-other',
			label: 'Other',
			fileName: 'other.m',
			studyInputJson: 'other'
		});
		app.localCases = [unrelated];
		await ctrl.ingestFiles(files().slice(1));
		expect(app.error).toBe(NOTICES.selectMatchingCase);
		expect(unrelated.studyInputJson).toBe('other');
		expect(applyGeo).not.toHaveBeenCalled();
		expect(applyDisplayGeo).not.toHaveBeenCalled();
	});

	it('leaves a local case unchanged if selection changes during matching', async () => {
		const { app, ctrl } = host();
		await ctrl.ingestFiles(files().slice(0, 1));
		const source = app.activeLocal!;
		const input = source.studyInputJson;
		const view = source.view;
		vi.mocked(applyGeo).mockImplementationOnce(async () => {
			app.activeLocalId = null;
			return {
				...payload('changed'),
				report: { matched_buses: 2, matched_branches: 0, unmatched_features: 0, notes: [] }
			} as never;
		});
		await ctrl.ingestFiles(files().slice(1, 2));
		expect(app.error).toContain('Case changed');
		expect(source.studyInputJson).toBe(input);
		expect(source.view).toBe(view);
		expect(app.localCases).toHaveLength(1);
	});

	it('invalidates a copied cached result after its demand changes', async () => {
		const { app, ctrl } = host();
		const source = new CaseState({
			id: 'case-a',
			name: 'Example',
			n_bus: 2,
			n_branch: 1,
			n_gen: 1
		});
		source.studyInputJson = 'base';
		source.solution = {
			objective: 99,
			prices: [],
			flows: [],
			dispatch: [],
			va: [],
			w: []
		} as never;
		app.cases = [source];
		app.activeCaseId = source.id;
		vi.spyOn(ctrl, 'captureSavedCase').mockResolvedValueOnce({
			input: 'current-instance',
			solution: 'current-result'
		});
		await ctrl.ingestFiles(files().slice(1, 2));
		const copy = app.activeLocal!;
		copy.deltas = { 2: 9 };
		await expect(ctrl.captureSavedCase(copy)).rejects.toThrow('Wait for the solve');
		expect(source.deltas).toEqual({});
	});

	it('does not retarget an attachment if selection changes while the file is parsed', async () => {
		const { app, ctrl } = host();
		const original = new LocalCase({
			id: 'local-a',
			label: 'A',
			fileName: 'a.m',
			studyInputJson: 'a'
		});
		const other = new LocalCase({
			id: 'local-b',
			label: 'B',
			fileName: 'b.m',
			studyInputJson: 'b'
		});
		app.localCases = [original, other];
		app.activeLocalId = original.id;
		vi.mocked(parseGeo).mockImplementationOnce(async () => {
			app.activeLocalId = other.id;
			return { layer: '{}', diagnostics: [], n_points: 1, n_routes: 0 };
		});
		await ctrl.ingestFiles(files().slice(1, 2));
		expect(app.error).toContain('Case changed');
		expect(applyGeo).not.toHaveBeenCalled();
		expect(original.studyInputJson).toBe('a');
		expect(other.studyInputJson).toBe('b');
	});

	it('keeps water coordinates tied to the object selected at the start of the read', async () => {
		const { app, ctrl } = host();
		const water = { id: 'water-1' } as WaterCase;
		const selected = vi.spyOn(app, 'activeWater', 'get').mockReturnValue(water);
		const apply = vi.spyOn(ctrl.water, 'applyGeo').mockResolvedValue(null);
		vi.mocked(parseGeo).mockImplementationOnce(async () => {
			// Even an object with the same ID is a different target.
			selected.mockReturnValue({ id: water.id } as WaterCase);
			return { layer: '{}', diagnostics: [], n_points: 1, n_routes: 0 };
		});
		await ctrl.ingestFiles(files().slice(1, 2));
		expect(app.error).toBe(NOTICES.caseChanged);
		expect(apply).not.toHaveBeenCalled();

		selected.mockReturnValue(water);
		await ctrl.ingestFiles(files().slice(1, 2));
		expect(apply).toHaveBeenCalledExactlyOnceWith(water, [
			{ name: 'positions.csv', layer: '{"id":"coordinates"}', diagnostics: [] }
		]);
	});

	it('refuses attachment to an inspected saved state', async () => {
		const { app, ctrl } = host();
		app.studyView = { id: 'saved' } as never;
		await ctrl.ingestFiles(files().slice(1));
		expect(app.error).toBe(NOTICES.returnToLiveCase);
		expect(applyGeo).not.toHaveBeenCalled();
	});

	it('discards a backend copy if the user changes cases while loading it', async () => {
		const { app, ctrl } = host();
		const source = new CaseState({
			id: 'case-a',
			name: 'Example',
			n_bus: 2,
			n_branch: 1,
			n_gen: 1
		});
		source.studyInputJson = 'base';
		app.cases = [source];
		app.activeCaseId = source.id;
		vi.mocked(ingestJsonDrop).mockImplementationOnce(async () => {
			app.activeCaseId = null;
			return { kind: 'balanced', payload: payload('base') } as never;
		});
		await ctrl.ingestFiles(files().slice(1));
		expect(app.error).toContain('Case changed');
		expect(app.localCases).toHaveLength(0);
		expect(applyDisplayGeo).not.toHaveBeenCalled();
	});
});
