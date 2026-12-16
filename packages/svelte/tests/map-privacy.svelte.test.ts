import { describe, expect, it } from 'vitest';
import { guardMapRequests } from '../src/lib/map-privacy.svelte.js';
import { Controller } from '../src/lib/controller.svelte.js';
import {
	AppState,
	CaseState,
	LocalCase,
	MulticonductorCase,
	type CameraSnapshot,
	type StudyDisplaySnapshot
} from '../src/lib/state.svelte.js';

const camera: CameraSnapshot = { center: [123, -40], zoom: 11, pitch: 0, bearing: 0 };
const file = (id = 'local-1') =>
	new LocalCase({ id, label: 'Example', fileName: 'example.m', view: { buses: [], branches: [] } });
const study: StudyDisplaySnapshot = {
	id: 'saved',
	studyId: 'study',
	caseId: 'example',
	revision: 0,
	label: 'Example',
	formulation: 'dcopf',
	network: {
		id: 'example',
		name: 'Example',
		base_mva: 100,
		synthetic_coords: false,
		buses: [],
		branches: []
	},
	solution: null
};

function start() {
	const app = new AppState();
	let enabled = $state(true);
	const values = new Map<string, string>();
	const storage = {
		getItem: (key: string) => values.get(key) ?? null,
		setItem: (key: string, value: string) => values.set(key, value),
		removeItem: (key: string) => values.delete(key)
	} as unknown as Storage;
	const maps = app.mapPrivacy;
	maps.initialize(storage, () => enabled);
	return { app, maps, values, storage, host: (allow: boolean) => (enabled = allow) };
}

describe('external maps', () => {
	it('distinguishes a trusted example from identical case ids and attached geometry', () => {
		const { app, maps } = start();
		expect(maps.allowed).toBe(false);
		const example = file();
		maps.markExampleGeometry(example);
		app.addLocal(example);
		expect(maps.allowed).toBe(true);
		example.view = { ...example.view! };
		expect(maps.allowed).toBe(false);
		maps.setAllowed(maps.offer, true);
		expect(maps.allowed).toBe(true);
		example.diagram = { view: example.view, layer: '{}', name: 'Drawing', warnings: [] };
		expect(maps.allowed).toBe(false);
		maps.setAllowed(maps.offer, true);
		expect(maps.allowed).toBe(true);
		app.localCases = [file()];
		expect(maps.allowed).toBe(false);
	});

	it('limits a grant to one file, including when another case becomes active', () => {
		const { app, maps, values } = start();
		const first = file();
		app.addLocal(first);
		const offer = maps.offer;
		maps.setAllowed(offer, true);
		app.preferences.update({ theme: 'dark' });
		expect(maps.allowed).toBe(true);
		expect(values.size).toBe(0);
		app.cases = [
			new CaseState({ id: 'example', name: 'Example', n_bus: 0, n_branch: 0, n_gen: 0 })
		];
		app.activeLocalId = null;
		app.activeCaseId = 'example';
		expect(maps.allowed).toBe(false);
		expect(maps.offer).toBeNull();
		app.activeCaseId = null;
		app.activeLocalId = first.id;
		maps.setAllowed(offer, true);
		expect(maps.allowed).toBe(false);
		maps.setAllowed(maps.offer, true);
		app.addLocal(file('local-2'));
		expect(maps.offer).toBeNull();
		expect(maps.allowed).toBe(false);
		app.removeLocal(first.id);
		expect(maps.allowed).toBe(false);
	});

	it('isolates saved and derived studies, including a pending camera on return to an example', () => {
		const { app, maps } = start();
		app.cases = [
			new CaseState({ id: 'example', name: 'Example', n_bus: 0, n_branch: 0, n_gen: 0 })
		];
		app.activeCaseId = 'example';
		expect(maps.allowed).toBe(true);
		app.studyView = study;
		expect(maps.allowed).toBe(false);
		maps.setAllowed(maps.offer, true);
		expect(maps.allowed).toBe(true);
		app.studyView = { ...study, revision: 1 };
		expect(maps.allowed).toBe(false);
		app.camera = camera;
		app.requestCamera(camera);
		expect(app.cameraRequest).toEqual(camera);
		app.studyView = null;
		expect(maps.allowed).toBe(true);
		expect(app.cameraRequest).toBeNull();
		expect(app.camera).toBeNull();
		app.studyView = study;
		expect(maps.allowed).toBe(false);
	});

	it('treats a hosted feeder with new coordinates and a restored feeder as private', async () => {
		const { app, maps } = start();
		const feeder = (hosted: boolean) =>
			new MulticonductorCase({
				id: 'feeder',
				label: 'Example',
				fileName: 'example.json',
				hosted,
				coordsKind: 'geographic',
				graph: { buses: [], edges: [] },
				summary: {} as NonNullable<MulticonductorCase['summary']>,
				view: { buses: [], edges: [] }
			});
		const hosted = feeder(true);
		maps.markExampleGeometry(hosted);
		app.addMulti(hosted);
		expect(maps.allowed).toBe(true);
		const original = hosted.view;
		hosted.view = { ...hosted.view! };
		expect(maps.allowed).toBe(false);
		hosted.view = original;
		expect(maps.allowed).toBe(true);
		const ctrl = new Controller(app, { apiBase: null });
		const snapshot = { id: 'saved' } as NonNullable<MulticonductorCase['mcSnapshot']>;
		hosted.mcSnapshot = snapshot;
		expect(await ctrl.restoreMultiSnapshot(snapshot)).toBe(hosted);
		expect(maps.allowed).toBe(false);
		maps.setAllowed(maps.offer, true);
		expect(maps.allowed).toBe(true);
		await ctrl.restoreMultiSnapshot(snapshot);
		expect(maps.allowed).toBe(false);
		maps.setAllowed(maps.offer, true);
		expect(maps.allowed).toBe(true);
		app.multiCases = [feeder(false)];
		expect(maps.allowed).toBe(false);
	});

	it('keeps the host switch and persistent opt-out separate from general settings', () => {
		const { app, maps, host, values, storage } = start();
		app.addLocal(file());
		maps.setAllowed(maps.offer, true);
		host(false);
		expect(maps.allowed).toBe(false);
		host(true);
		expect(maps.allowed).toBe(false);
		maps.setAllowed(maps.offer, true);
		maps.setDisabled(true);
		app.preferences.reset();
		expect(maps.allowed).toBe(false);
		expect([...values.values()]).toEqual(['1']);
		const reloaded = new AppState();
		reloaded.mapPrivacy.initialize(storage, () => true);
		expect(reloaded.mapPrivacy.disabled).toBe(true);
		maps.setDisabled(false);
		expect(maps.allowed).toBe(false);
		expect(values.size).toBe(0);
	});

	it('revokes other providers in the same document without transferring grants', () => {
		const target = new EventTarget();
		const { app, maps } = start();
		const peer = start().maps;
		const detach = maps.listen(target);
		const stop = peer.listen(target);
		app.addLocal(file());
		maps.setAllowed(maps.offer, true);
		expect(maps.allowed).toBe(true);
		peer.setDisabled(true);
		expect(maps.allowed).toBe(false);
		peer.setDisabled(false);
		expect(maps.disabled).toBe(true);
		maps.setDisabled(false);
		expect(maps.allowed).toBe(false);
		detach();
		peer.setDisabled(true);
		expect(maps.disabled).toBe(false);
		stop();
	});

	it('accepts an opt-out from another tab without allowing a remote opt-in', () => {
		const { app, maps, values, storage } = start();
		app.addLocal(file());
		maps.setAllowed(maps.offer, true);
		expect(maps.allowed).toBe(true);
		const otherTab = new AppState().mapPrivacy;
		otherTab.initialize(storage, () => true);
		otherTab.setDisabled(true);
		const key = [...values.keys()][0];
		maps.onStorage({ key, newValue: '1' } as StorageEvent);
		expect(maps.disabled).toBe(true);
		expect(maps.allowed).toBe(false);
		maps.onStorage({ key, newValue: null } as StorageEvent);
		expect(maps.disabled).toBe(true);
	});

	it('fails closed when storage is inaccessible and blocks late resource work', async () => {
		const app = new AppState();
		app.addLocal(file());
		const maps = app.mapPrivacy;
		maps.initialize(undefined, () => true);
		expect(maps.disabled).toBe(true);
		maps.setDisabled(false);
		expect(maps.saveFailed).toBe(true);
		maps.setAllowed(maps.offer, true);
		const request = guardMapRequests(() => maps.allowed);
		expect(request('tile')).toEqual({ url: 'tile' });
		maps.setAllowed(maps.offer, false);
		await expect(request('late glyph')).rejects.toMatchObject({ name: 'AbortError' });
	});
});
