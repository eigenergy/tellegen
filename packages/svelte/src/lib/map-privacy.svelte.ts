import type { AppState, LocalCase, MulticonductorCase } from './state.svelte.js';

const OFF_KEY = 'tellegen.externalMaps.disabled';
const CHANGE = 'tellegen:map-tiles';
type FileCase = LocalCase | MulticonductorCase;

/** A final check for late work in MapLibre, including tile, sprite and glyph
 * requests. Returning undefined would let MapLibre use the original URL. */
export function guardMapRequests(allowed: () => boolean) {
	return (url: string) =>
		allowed() ? { url } : Promise.reject(new DOMException('External maps disabled', 'AbortError'));
}

const EMPTY = { kind: 'empty' } as const;
const EXAMPLE = { kind: 'example' } as const;
type View = typeof EMPTY | typeof EXAMPLE | { kind: 'case' | 'study' | 'mixed'; label: string };

function currentView(app: AppState, examples: WeakMap<FileCase, FileCase['view']>): View {
	// Saved states replace all layers and may carry their own camera, even if
	// their case id is a public example's.
	if (app.studyView) return { kind: 'study', label: app.studyView.label };
	const active = app.activeLocal ?? app.activeMulti ?? app.activeWater ?? app.active;
	// The map overlays every open case, even if the active case is a public example.
	const electrical = [...app.localCases, ...app.multiCases].filter((c) => {
		const view = c.view;
		const sidecar = 'diagram' in c && (c.substations || c.diagram);
		return !!sidecar || !view || examples.get(c) !== view;
	});
	// Replacing water geometry also retires its camera.
	const water = app.waterEnabled ? app.waterCases : [];
	for (const c of water) void c.view;
	const files = [...electrical, ...water];
	if (files.length === 0) return active ? EXAMPLE : EMPTY;
	if (files.length === 1 && active === files[0]) {
		return { kind: 'case', label: files[0].label };
	}
	return { kind: 'mixed', label: '' };
}

/** Tile visibility is independent of access to the underlying case. */
export class MapPrivacy {
	#app: AppState;
	#examples = new WeakMap<FileCase, FileCase['view']>();
	#inspection = $state(0);
	#storage?: Storage;
	#window?: EventTarget;
	#blocked = $state(true);
	#hostAllows = $state.raw<() => boolean>(() => false);
	#emptyAllows = $state.raw<() => boolean>(() => false);

	constructor(app: AppState) {
		this.#app = app;
	}

	/** Only before adding a host's own public demo case. Attaching coordinates
	 * replaces the view and loses this designation. Never infer provenance from
	 * a case id, file name, study metadata or a field of the input. */
	markExampleGeometry(c: FileCase) {
		if (c.view) this.#examples.set(c, c.view);
	}

	/** Identify the original geometry independently of the host’s map policy. */
	isExampleGeometry(c: FileCase): boolean {
		void this.#inspection;
		return !!c.view && this.#examples.get(c) === c.view;
	}

	/** Reopening a saved feeder can reuse the case and its entire geometry. */
	reopenSnapshot(c: MulticonductorCase) {
		this.#examples.delete(c);
		this.#inspection++;
	}

	readonly view = $derived.by(() => {
		void this.#inspection;
		return currentView(this.#app, this.#examples);
	});
	readonly locked = $derived(!this.#hostAllows());
	readonly disabled = $derived(this.locked || this.#blocked);
	/** The view can show tiles: one with a case or study, or the empty map when the host
	 * shows tiles there. */
	readonly offered = $derived(this.view.kind !== 'empty' || this.#emptyAllows());
	readonly allowed = $derived(!this.disabled && this.offered);

	/** `emptyAllows` lets the empty map show tiles too, for a host whose map is in use
	 * before any case opens. The host lock and the visitor's choice still apply. */
	initialize(
		storage: Storage | undefined,
		hostAllows: () => boolean,
		emptyAllows: () => boolean = () => false
	) {
		this.#storage = storage;
		this.#hostAllows = hostAllows;
		this.#emptyAllows = emptyAllows;
		try {
			this.#blocked = !storage || storage.getItem(OFF_KEY) !== null;
		} catch {
			// An earlier opt-out may be inaccessible.
			this.#blocked = true;
		}
	}

	// Storage events skip the writing window. Keep providers on that page
	// together even if storage is read-only.
	listen(target: EventTarget) {
		this.#window = target;
		const update = (event: Event) => {
			this.#blocked = (event as CustomEvent<boolean>).detail;
		};
		target.addEventListener(CHANGE, update);
		return () => {
			target.removeEventListener(CHANGE, update);
			this.#window = undefined;
		};
	}

	onStorage = (event: StorageEvent) => {
		if (event.key === OFF_KEY && (!event.storageArea || event.storageArea === this.#storage))
			this.#blocked = event.newValue !== null;
	};

	setDisabled(disabled: boolean) {
		if (this.locked) return;
		this.#blocked = disabled;
		this.#window?.dispatchEvent(new CustomEvent(CHANGE, { detail: disabled }));
		try {
			if (disabled) this.#storage?.setItem(OFF_KEY, '1');
			else this.#storage?.removeItem(OFF_KEY);
		} catch {
			// The control still works for this tab.
		}
	}
}
