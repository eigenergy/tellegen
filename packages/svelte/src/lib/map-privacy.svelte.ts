import type { AppState, LocalCase, MulticonductorCase } from './state.svelte.js';

const OFF_KEY = 'tellegen.externalMaps.disabled';
const REVOKE = 'tellegen:disable-external-maps';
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
	// their case id is a public example's. Every inspection starts privately.
	if (app.studyView) return { kind: 'study', label: app.studyView.label };
	const active = app.activeLocal ?? app.activeMulti ?? app.activeWater ?? app.active;
	// The map overlays all open cases. One file's consent cannot cover another
	// file in the same view, even when the active case is a public example.
	const electrical = [...app.localCases, ...app.multiCases].filter((c) => {
		const view = c.view;
		const sidecar = 'diagram' in c && (c.substations || c.diagram);
		return !!sidecar || !view || examples.get(c) !== view;
	});
	// Water layers share the same map and camera. Replacing geometry
	// invalidates the permission even when the case id stays the same.
	const water = app.waterEnabled ? app.waterCases : [];
	for (const c of water) void c.view;
	const files = [...electrical, ...water];
	if (files.length === 0) return active ? EXAMPLE : EMPTY;
	if (files.length === 1 && active === files[0]) {
		return { kind: 'case', label: files[0].label };
	}
	return { kind: 'mixed', label: '' };
}

/** Scoped to one provider. Only a global opt-out goes to storage. Case grants
 * are separate from display preferences, saved studies and agent settings. */
export class MapPrivacy {
	#app: AppState;
	#examples = new WeakMap<FileCase, FileCase['view']>();
	#inspection = $state(0);
	#storage?: Storage;
	#window?: EventTarget;
	#hostAllows = () => false;
	#ready = $state(false);
	#blocked = $state(false);
	#grant = $state<symbol | null>(null);
	saveFailed = $state(false);

	constructor(app: AppState) {
		this.#app = app;
	}

	/** Only before adding a host's own public demo case. Attaching coordinates
	 * replaces the view and loses this designation. Never infer provenance from
	 * a case id, file name, study metadata or a field of the input. */
	markExampleGeometry(c: FileCase) {
		if (c.view) this.#examples.set(c, c.view);
	}

	/** Provenance only. A map permission never grants another feature access. */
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
	readonly locked = $derived(!this.#ready || !this.#hostAllows());
	readonly disabled = $derived(this.locked || this.#blocked);
	// A fresh token when the active case, geometry, open files or host policy
	// changes. Switching away and back never restores an earlier permission.
	readonly offer = $derived(
		!this.disabled && (this.view.kind === 'case' || this.view.kind === 'study') ? Symbol() : null
	);
	readonly allowed = $derived(
		this.view.kind === 'example'
			? !this.disabled
			: this.offer !== null && this.offer === this.#grant
	);

	initialize(storage: Storage | undefined, hostAllows: () => boolean) {
		this.#hostAllows = hostAllows;
		this.#storage = storage;
		try {
			this.#blocked = this.#blocked || !storage || storage.getItem(OFF_KEY) !== null;
		} catch {
			this.#blocked = true;
		}
		this.#ready = true;
	}

	#revoke = () => {
		this.#grant = null;
		this.#blocked = true;
	};

	/** Native storage events skip the writing window. Revoke synchronously
	 * for other providers mounted in this document, even if saving fails. */
	listen(target: EventTarget) {
		this.#window = target;
		target.addEventListener(REVOKE, this.#revoke);
		return () => {
			target.removeEventListener(REVOKE, this.#revoke);
			this.#window = undefined;
		};
	}

	onStorage = (event: StorageEvent) => {
		if (event.key === OFF_KEY && event.newValue !== null) this.#revoke();
	};

	setDisabled(disabled: boolean) {
		this.#grant = null;
		this.#blocked = disabled;
		if (disabled) this.#window?.dispatchEvent(new Event(REVOKE));
		this.saveFailed = !this.#storage;
		try {
			if (disabled) this.#storage?.setItem(OFF_KEY, '1');
			else this.#storage?.removeItem(OFF_KEY);
		} catch {
			this.saveFailed = true;
		}
	}

	setAllowed(offer: symbol | null, allowed: boolean) {
		this.#grant = allowed && offer === this.offer ? offer : null;
	}
}
