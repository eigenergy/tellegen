import { describe, expect, it, vi } from 'vitest';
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

function memory() {
	const values = new Map<string, string>();
	return {
		getItem: (key: string) => values.get(key) ?? null,
		setItem: (key: string, value: string) => values.set(key, value),
		removeItem: (key: string) => values.delete(key)
	} as unknown as Storage;
}

describe('saving the current camera', () => {
	it('waits through a rescheduled dock resize and its final camera move', async () => {
		vi.useFakeTimers();
		try {
			const app = new AppState();
			app.camera = { ...camera, zoom: 7 };
			const cancel = app.scheduleLayoutFit(() => {
				throw new Error('superseded layout');
			});
			const snapshot = app.captureCamera(new AbortController().signal);
			cancel();
			app.scheduleLayoutFit(() => void app.requestFrame('case'));
			await vi.advanceTimersByTimeAsync(250);
			expect(app.framePending).toBe(true);
			app.camera = camera;
			app.settleFrame();
			expect(await snapshot).toEqual(camera);
		} finally {
			vi.useRealTimers();
		}
	});
	it('keeps the current camera when a pending layout fit is cancelled', async () => {
		const app = new AppState();
		app.camera = camera;
		const cancel = app.scheduleLayoutFit(() => void app.requestFrame('case'));
		const snapshot = app.captureCamera(new AbortController().signal);
		cancel();
		expect(await snapshot).toEqual(camera);
	});
	it('waits for the latest fit even if the previous move ends late', async () => {
		const app = new AppState();
		app.camera = { ...camera, zoom: 7 };
		const initial = app.requestFrame('first');
		const first = app.frameSeq;
		const snapshot = app.captureCamera(new AbortController().signal);
		const current = app.requestFrame('second');
		app.settleFrame(first);
		await initial;
		await Promise.resolve();
		app.camera = camera;
		app.settleFrame(app.frameSeq);
		await current;
		expect(await snapshot).toEqual(camera);
	});
	it('cancels a save without cancelling the map fit', async () => {
		const app = new AppState();
		const abort = new AbortController();
		const flight = app.requestFrame('case');
		const snapshot = app.captureCamera(abort.signal);
		abort.abort();
		await expect(snapshot).rejects.toMatchObject({ name: 'AbortError' });
		app.camera = camera;
		app.settleFrame();
		await flight;
		expect(await app.captureCamera(new AbortController().signal)).toEqual(camera);
	});
	it('omits a previous camera when no map handles the new request', async () => {
		vi.useFakeTimers();
		try {
			const app = new AppState();
			app.camera = camera;
			void app.requestFrame('other');
			const snapshot = app.captureCamera(new AbortController().signal);
			await vi.runAllTimersAsync();
			expect(await snapshot).toBeNull();
		} finally {
			vi.useRealTimers();
		}
	});
});

const key = 'tellegen.externalMaps.disabled';

function start(storage = memory(), emptyTiles?: boolean) {
	const app = new AppState();
	let enabled = $state(true);
	let empty = $state(emptyTiles ?? false);
	const maps = app.mapPrivacy;
	if (emptyTiles === undefined) maps.initialize(storage, () => enabled);
	else
		maps.initialize(
			storage,
			() => enabled,
			() => empty
		);
	return {
		app,
		maps,
		host: (allow: boolean) => (enabled = allow),
		emptyMap: (allow: boolean) => (empty = allow)
	};
}

describe('external maps', () => {
	it('shows tiles for files and mixed views independently of public example access', () => {
		const { app, maps } = start();
		expect(maps.allowed).toBe(false);
		const example = file();
		maps.markExampleGeometry(example);
		app.addLocal(example);
		expect(maps.isExampleGeometry(example)).toBe(true);
		expect(maps.allowed).toBe(true);
		example.view = { ...example.view! };
		expect(maps.isExampleGeometry(example)).toBe(false);
		expect(maps.allowed).toBe(true);
		const other = file('local-2');
		app.addLocal(other);
		expect(maps.view.kind).toBe('mixed');
		expect(maps.isExampleGeometry(other)).toBe(false);
		expect(maps.allowed).toBe(true);
	});

	it('shows tiles for saved studies while isolating their cameras', () => {
		const { app, maps } = start();
		app.cases = [
			new CaseState({ id: 'example', name: 'Example', n_bus: 0, n_branch: 0, n_gen: 0 })
		];
		app.activeCaseId = 'example';
		expect(maps.allowed).toBe(true);
		app.studyView = study;
		expect(maps.allowed).toBe(true);
		app.studyView = { ...study, revision: 1 };
		app.camera = camera;
		app.requestCamera(camera);
		expect(app.cameraRequest).toEqual(camera);
		app.studyView = null;
		expect(maps.allowed).toBe(true);
		expect(app.cameraRequest).toBeNull();
		expect(app.camera).toBeNull();
	});

	it('keeps WebMCP example identity separate from tile visibility for feeders', async () => {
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
		expect(maps.isExampleGeometry(hosted)).toBe(false);
		hosted.view = original;
		expect(maps.isExampleGeometry(hosted)).toBe(true);
		const ctrl = new Controller(app, { apiBase: null });
		const snapshot = { id: 'saved' } as NonNullable<MulticonductorCase['mcSnapshot']>;
		hosted.mcSnapshot = snapshot;
		expect(await ctrl.restoreMultiSnapshot(snapshot)).toBe(hosted);
		expect(maps.isExampleGeometry(hosted)).toBe(false);
		expect(maps.allowed).toBe(true);
	});

	it('honors an earlier opt-out, synchronizes mounted providers and remembers both choices', () => {
		const storage = memory();
		storage.setItem(key, '1');
		const { maps, app } = start(storage);
		const target = new EventTarget();
		const sibling = start(storage).maps;
		const stop = maps.listen(target);
		const stopSibling = sibling.listen(target);
		try {
			app.addLocal(file());
			expect(maps.allowed).toBe(false);
			maps.setDisabled(false);
			expect(storage.getItem(key)).toBeNull();
			expect(maps.allowed).toBe(true);
			expect(sibling.disabled).toBe(false);
			sibling.setDisabled(true);
			expect(storage.getItem(key)).toBe('1');
			expect(maps.allowed).toBe(false);
			expect(start(storage).maps.disabled).toBe(true);
		} finally {
			stop();
			stopSibling();
		}
	});

	it('blocks late requests on opt-out and follows changes from another tab', async () => {
		const { app, maps } = start();
		app.addLocal(file());
		const request = guardMapRequests(() => maps.allowed);
		maps.onStorage({ key, newValue: '1' } as StorageEvent);
		await expect(request('late sprite')).rejects.toMatchObject({ name: 'AbortError' });
		maps.onStorage({ key, newValue: null } as StorageEvent);
		expect(request('tile')).toEqual({ url: 'tile' });
	});

	it('keeps an unreadable opt-out safe and the control usable without storage', () => {
		const storage = memory();
		storage.getItem =
			storage.setItem =
			storage.removeItem =
				() => {
					throw new Error('denied');
				};
		const { app, maps } = start(storage);
		app.addLocal(file());
		expect(maps.disabled).toBe(true);
		maps.setDisabled(false);
		expect(maps.allowed).toBe(true);
		maps.setDisabled(true);
		expect(maps.allowed).toBe(false);
	});

	it('shows tiles on an empty map only for a host that asks, within its lock and the opt-out', async () => {
		const storage = memory();
		const plain = start(storage).maps;
		expect(plain.view.kind).toBe('empty');
		expect(plain.offered).toBe(false);
		expect(plain.allowed).toBe(false);
		expect(start(storage, false).maps.allowed).toBe(false);

		const { app, maps, host, emptyMap } = start(storage, true);
		expect(maps.view.kind).toBe('empty');
		expect(maps.offered).toBe(true);
		expect(maps.allowed).toBe(true);
		const request = guardMapRequests(() => maps.allowed);
		expect(request('tile')).toEqual({ url: 'tile' });
		emptyMap(false);
		expect(maps.allowed).toBe(false);
		emptyMap(true);

		host(false);
		expect(maps.allowed).toBe(false);
		await expect(request('late tile')).rejects.toMatchObject({ name: 'AbortError' });
		host(true);

		maps.setDisabled(true);
		expect(maps.allowed).toBe(false);
		await expect(request('late glyph')).rejects.toMatchObject({ name: 'AbortError' });
		expect(start(storage, true).maps.allowed).toBe(false);
		maps.setDisabled(false);
		expect(maps.allowed).toBe(true);

		app.addLocal(file());
		emptyMap(false);
		expect(maps.allowed).toBe(true);
	});

	it('respects a live host opt-out and leaves the stored choice alone', async () => {
		const storage = memory();
		const { app, maps, host } = start(storage);
		app.addLocal(file());
		const request = guardMapRequests(() => maps.allowed);
		expect(request('tile')).toEqual({ url: 'tile' });
		host(false);
		app.preferences.reset();
		maps.setDisabled(false);
		await expect(request('late glyph')).rejects.toMatchObject({ name: 'AbortError' });
		host(true);
		expect(maps.allowed).toBe(true);
		maps.setDisabled(true);
		host(false);
		maps.setDisabled(false);
		host(true);
		expect(maps.allowed).toBe(false);
		expect(storage.getItem(key)).toBe('1');
	});
});
