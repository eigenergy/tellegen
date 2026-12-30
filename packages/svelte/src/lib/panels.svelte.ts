import { getContext, setContext, untrack, type Snippet } from 'svelte';

export type PanelSide = 'left' | 'right';
export type PanelPosition = PanelSide | 'floating';
export interface PanelBounds {
	x: number;
	y: number;
	width: number;
	height: number;
}
export interface PanelRegistration {
	id: string;
	title: string;
	tabLabel?: string;
	side: PanelSide;
	order: number;
	width: number;
	activeWidth?: number;
	picking?: 'bus' | 'branch' | 'both';
	open: boolean;
	setOpen: (open: boolean) => void;
	children: Snippet;
	headerActions?: Snippet;
	onopen?: () => void;
	/** Listed in the tab strip. Defaults to the panels that dock on the left. */
	tab?: boolean;
	/** A count shown beside the tab's name, such as new messages in the Log. */
	badge?: number;
	/** Floating, end where the content does. The stored height is the most it takes. */
	fitContent?: boolean;
}
interface SavedPanel extends PanelBounds {
	position: PanelPosition;
}
interface StoredLayout {
	version: 1;
	panels: Record<string, SavedPanel>;
}
const KEY = Symbol('tellegen.panel-layout');
/** The `localStorage` key under which `PanelLayout` saves each panel's dock or floating
 * position. A host that clears its own saved preferences can remove this one too. */
export const PANEL_LAYOUT_KEY = 'tellegen.panel-layout.v1';
export const PANEL_BREAKPOINT = 960;
export const PANEL_MIN_DOCK_HEIGHT = 500;
/** Minimum space for the scales between the two docks, including padding. */
export const MAP_KEY_MIN_WIDTH = 636;
export const PANEL_COMPACT_QUERY = `(max-width: ${PANEL_BREAKPOINT}px), (max-height: ${PANEL_MIN_DOCK_HEIGHT - 1}px)`;

export interface SheetInsetInput {
	/** The phone layout is in use and zen mode is off. */
	active: boolean;
	/** The tab strip is shown. */
	stripShown: boolean;
	/** Px from the bottom edge to the strip, or to the top of the open sheet. */
	stripBottom: number;
	stripHeight: number;
	handleHeight: number;
	/** A panel is open in the sheet. */
	open: boolean;
	/** The open panel's header sits above the sheet, on the strip's row. */
	headerAbove: boolean;
}

/** Height in px the phone sheet covers at the bottom of the map: the open
 * panel, its header when that sits above the sheet, and the tab strip with
 * its handle when they are shown. 0 when nothing is there. */
export function sheetInset(input: SheetInsetInput): number {
	if (!input.active) return 0;
	const strip = input.stripHeight + input.handleHeight;
	if (input.open)
		return (
			input.stripBottom + (input.stripShown ? strip : input.headerAbove ? input.stripHeight : 0)
		);
	return input.stripShown ? input.stripBottom + strip : 0;
}

/** Layout belongs to one provider and stores presentation preferences only. */
export class PanelLayout {
	panels = $state.raw<PanelRegistration[]>([]);
	placements = $state<Record<string, SavedPanel>>({});
	compact = $state(false);
	/** A header with the menu bar, the diagram switch and the bus lookup is
	 * mounted. A host without one keeps the network's controls in the panel. */
	headerTools = $state(false);
	/** The map's key is drawn over the map by a mounted `MapKey`. */
	mapKey = $state(false);
	/** Height of the scales below the header, in pixels. */
	keyInset = $state(0);
	/** Height of the action bar immediately above a drawer or playback dock. */
	mapActionHeight = $state(0);
	/** A mounted `SelectionInspector` shows the selection's readout and sliders on
	 * the map, beside the selected element, so the Network panel leaves them out. */
	selectionOnMap = $state(false);
	/** The inspector is visible, so the map leaves out the selected element's tooltip. */
	selectionInspectorShown = $state(false);
	/** The header shows its menu bar, so the Network panel leaves the network's
	 * controls out. False on a compact layout, where the panel has them. */
	get toolbar(): boolean {
		return this.headerTools && !this.compact;
	}
	/** Even a closed left dock can have a row of tabs. */
	get keyLeft(): number {
		const left = this.dockWidth('left') || this.stripMin;
		return left ? left + 28 : 16;
	}
	get keyRight(): number {
		const right = this.dockWidth('right');
		return right ? right + 28 : 16;
	}
	/** Leave room for the drawing between the inspector and the study.
	 * Where the two cannot sit side by side the study shows the readings. */
	get diagramInspector(): boolean {
		return !this.compact && this.viewportWidth - this.keyLeft - this.keyRight >= 700;
	}
	get keyOnMap(): boolean {
		return (
			this.mapKey &&
			!this.compact &&
			this.viewportWidth - this.keyLeft - this.keyRight >= MAP_KEY_MIN_WIDTH
		);
	}
	drawer = $state<string | null>('network');
	lastActive = $state('network');
	dockActive = $state<Record<PanelSide, string>>({
		left: 'network',
		right: 'settings'
	});
	viewportWidth = $state(1280);
	viewportHeight = $state(800);
	top = $state(100);
	bottom = $state(88);
	storageError = $state<string | null>(null);
	/** The narrowest the left dock may be: the width its tab strip needs. */
	stripMin = $state(0);
	#storage: Storage | undefined;
	#openers = new Map<string, HTMLElement | SVGElement>();
	#gesture: {
		panel: PanelRegistration;
		kind: 'move' | 'resize';
		x: number;
		y: number;
		bounds: PanelBounds;
		moved: boolean;
	} | null = null;
	beginGesture(
		panel: PanelRegistration,
		kind: 'move' | 'resize',
		x: number,
		y: number,
		bounds: PanelBounds
	) {
		this.#gesture = { panel, kind, x, y, bounds, moved: false };
	}
	moveGesture(x: number, y: number) {
		const gesture = this.#gesture;
		if (!gesture) return;
		const dx = x - gesture.x,
			dy = y - gesture.y;
		if (!gesture.moved && Math.hypot(dx, dy) < 4) return;
		gesture.moved = true;
		this.float(
			gesture.panel,
			gesture.kind === 'move'
				? {
						...gesture.bounds,
						x: gesture.bounds.x + dx,
						y: gesture.bounds.y + dy
					}
				: {
						...gesture.bounds,
						width: gesture.bounds.width + dx,
						height: gesture.bounds.height + dy
					}
		);
	}
	finishGesture() {
		if (this.#gesture?.moved) this.save();
		this.#gesture = null;
	}

	register(panel: PanelRegistration) {
		this.panels = [...this.panels.filter((p) => p.id !== panel.id), panel];
		return () => {
			this.panels = this.panels.filter((p) => p.id !== panel.id);
		};
	}
	update(
		id: string,
		open: boolean,
		title: string,
		width: number,
		badge?: number,
		activeWidth?: number,
		picking?: PanelRegistration['picking'],
		tabLabel?: string
	) {
		const previous = this.panels.find((p) => p.id === id);
		if (
			!previous ||
			(previous.open === open &&
				previous.title === title &&
				previous.tabLabel === tabLabel &&
				previous.width === width &&
				previous.activeWidth === activeWidth &&
				previous.picking === picking &&
				previous.badge === badge)
		)
			return;
		this.panels = this.panels.map((p) =>
			p.id === id ? { ...p, open, title, width, badge, activeWidth, picking, tabLabel } : p
		);
		if (open && !previous.open) {
			this.#rememberOpener(id);
			this.activate(previous);
			if (this.compact) this.drawer = id;
		}
	}
	/** Bring a panel to the front, opening it first if it is closed: what a
	 * menu item or command that names the panel should do. Setting a panel's
	 * open flag alone does nothing when it is already open behind another one. */
	show(id: string): boolean {
		const panel = this.panels.find((candidate) => candidate.id === id);
		if (!panel) return false;
		this.#rememberOpener(id);
		this.activate(panel);
		if (this.compact) this.drawer = id;
		if (!panel.open) {
			panel.setOpen(true);
			panel.onopen?.();
		}
		return true;
	}
	activate(panel: PanelRegistration) {
		this.lastActive = panel.id;
		const side = this.position(panel);
		if (side !== 'floating') this.dockActive[side] = panel.id;
	}
	preferred(panel: PanelRegistration) {
		const side = this.position(panel);
		if (side === 'floating') return false;
		const open = this.ordered(side).filter((candidate) => candidate.open);
		const selected = open.find((candidate) => candidate.id === this.dockActive[side]) ?? open[0];
		return selected?.id === panel.id;
	}
	position(panel: PanelRegistration): PanelPosition {
		return this.placements[panel.id]?.position ?? panel.side;
	}
	ordered(side?: PanelSide) {
		return this.panels
			.filter((p) => side === undefined || this.position(p) === side)
			.sort((a, b) => a.order - b.order || a.id.localeCompare(b.id));
	}
	toggle(panel: PanelRegistration) {
		if (this.compact) {
			this.drawer = this.drawer === panel.id ? null : panel.id;
			if (this.drawer === panel.id) {
				this.#rememberOpener(panel.id);
				this.activate(panel);
				panel.setOpen(true);
				panel.onopen?.();
			}
		} else {
			// A dock shows one panel at a time, like tabs: an open panel behind
			// another one comes to the front instead of closing.
			if (panel.open && this.position(panel) !== 'floating' && !this.preferred(panel)) {
				this.activate(panel);
				return;
			}
			if (!panel.open) {
				this.#rememberOpener(panel.id);
				this.activate(panel);
			}
			panel.setOpen(!panel.open);
			if (!panel.open) panel.onopen?.();
		}
	}
	/** Whether the panel is on screen: the drawer's panel when compact, else an
	 * open panel that is floating or at the front of its dock. */
	shown(panel: PanelRegistration): boolean {
		if (this.compact) return this.drawer === panel.id;
		return panel.open && (this.position(panel) === 'floating' || this.preferred(panel));
	}
	/** Whether the panel registered as `id` is on screen. A panel behind another
	 * tab of its dock stays mounted, so a result it draws on the map checks this
	 * and draws only while its panel is in view. */
	visible(id: string): boolean {
		const panel = this.panels.find((candidate) => candidate.id === id);
		return !!panel && this.shown(panel);
	}
	/** A selection should not replace an active equipment picker in its own dock. */
	picking(kind: 'bus' | 'branch', target: PanelRegistration) {
		return this.panels.some(
			(p) =>
				(p.picking === kind || p.picking === 'both') &&
				this.shown(p) &&
				(this.compact ||
					(this.position(p) === this.position(target) && this.position(p) !== 'floating'))
		);
	}
	/** The control that had focus when the panel last opened, while it is still
	 * in the document: where focus returns when the panel closes. */
	opener(panel: PanelRegistration): HTMLElement | SVGElement | null {
		const element = this.#openers.get(panel.id);
		return element?.isConnected ? element : null;
	}
	#rememberOpener(id: string) {
		const active = typeof document === 'undefined' ? null : document.activeElement;
		if ((active instanceof HTMLElement || active instanceof SVGElement) && active !== document.body)
			this.#openers.set(id, active);
		else this.#openers.delete(id);
	}
	/** Close only this panel. The panels behind it in its dock stay open, and
	 * the next one comes to the front. */
	hide(panel: PanelRegistration) {
		panel.setOpen(false);
		if (this.drawer === panel.id) this.drawer = null;
	}
	/** Close a panel. Closing the front panel of a dock closes the panels
	 * behind it too, so the dock collapses and the map is clear. Use hide()
	 * to close one panel alone. */
	close(panel: PanelRegistration) {
		const side = this.position(panel);
		if (!this.compact && side !== 'floating' && this.preferred(panel)) {
			for (const other of this.ordered(side))
				if (other.open && other !== panel) other.setOpen(false);
		}
		this.hide(panel);
	}
	dock(panel: PanelRegistration, side: PanelSide = panel.side) {
		this.placements[panel.id] = { ...this.bounds(panel), position: side };
		this.activate(panel);
		this.save();
	}
	float(panel: PanelRegistration, bounds?: PanelBounds) {
		this.placements[panel.id] = {
			...this.clamp(bounds ?? this.bounds(panel)),
			position: 'floating'
		};
	}
	bounds(panel: PanelRegistration): PanelBounds {
		return this.clamp(
			this.placements[panel.id] ?? {
				x: panel.side === 'left' ? 24 : this.viewportWidth - panel.width - 24,
				y: this.top + 16,
				width: panel.width,
				height: Math.min(520, this.viewportHeight - this.top - this.bottom - 22)
			}
		);
	}
	clamp(bounds: PanelBounds): PanelBounds {
		const availableWidth = Math.max(1, this.viewportWidth - 32);
		const availableHeight = Math.max(1, this.viewportHeight - this.top - this.bottom - 12);
		const width = Math.min(availableWidth, Math.max(240, bounds.width));
		const height = Math.min(availableHeight, Math.max(120, bounds.height));
		return {
			width,
			height,
			x: Math.max(16, Math.min(bounds.x, this.viewportWidth - width - 16)),
			y: Math.max(this.top, Math.min(bounds.y, this.viewportHeight - height - this.bottom))
		};
	}
	/** Record the viewport and clamp floating panels into it. Safe to call
	 * from an effect: it reads the layout untracked, and it writes a value
	 * only when it changes, so the same size leaves the layout untouched. */
	resizeViewport(width: number, height: number, top: number) {
		untrack(() => {
			this.viewportWidth = width;
			this.viewportHeight = height;
			this.top = top;
			const wasCompact = this.compact;
			const compact = width <= PANEL_BREAKPOINT || height < PANEL_MIN_DOCK_HEIGHT;
			if (compact !== wasCompact) this.compact = compact;
			if (compact && !wasCompact && this.panels.length > 0) {
				const latest = this.panels.find((panel) => panel.id === this.lastActive && panel.open);
				const drawer = latest?.id ?? this.panels.find((panel) => panel.open)?.id ?? null;
				if (drawer !== this.drawer) this.drawer = drawer;
			}
			for (const [id, panel] of Object.entries(this.placements)) {
				if (panel.position !== 'floating') continue;
				const next = this.clamp(panel);
				if (
					next.x !== panel.x ||
					next.y !== panel.y ||
					next.width !== panel.width ||
					next.height !== panel.height
				)
					this.placements[id] = { ...next, position: 'floating' };
			}
		});
	}
	/** Keep a stable width across ordinary tabs. A wider left workspace may
	 * temporarily expand into the map while it is at the front. */
	dockWidth(side: PanelSide): number {
		const panels = this.ordered(side);
		if (!panels.some((p) => p.open)) return 0;
		const width = Math.max(...panels.map((p) => p.width), side === 'left' ? this.stripMin : 0);
		const base = Math.min(width, this.viewportWidth * (side === 'left' ? 0.36 : 0.29));
		if (this.compact || side !== 'left') return base;
		const front =
			panels.find((p) => p.open && p.id === this.dockActive.left) ?? panels.find((p) => p.open);
		if (!front?.activeWidth || !Number.isFinite(front.activeWidth)) return base;
		const room = this.viewportWidth - this.dockWidth('right') - 360;
		return Math.max(base, Math.min(front.activeWidth, this.viewportWidth * 0.58, room));
	}
	reset() {
		this.placements = {};
		this.save();
	}
	initialize(storage?: Storage) {
		this.#storage = storage;
		if (!storage) return;
		try {
			const text = storage.getItem(PANEL_LAYOUT_KEY);
			if (!text) return;
			const value = JSON.parse(text) as StoredLayout;
			if (value.version !== 1 || !value.panels || typeof value.panels !== 'object') return;
			for (const [id, panel] of Object.entries(value.panels)) {
				if (
					!panel ||
					!['left', 'right', 'floating'].includes(panel.position) ||
					!['x', 'y', 'width', 'height'].every((key) =>
						Number.isFinite(panel[key as keyof PanelBounds])
					)
				)
					continue;
				this.placements[id] = {
					...this.clamp(panel),
					position: panel.position
				};
			}
		} catch {
			this.storageError = 'Layout reset';
		}
	}
	save() {
		if (!this.#storage) return;
		try {
			this.#storage.setItem(
				PANEL_LAYOUT_KEY,
				JSON.stringify({
					version: 1,
					panels: this.placements
				} satisfies StoredLayout)
			);
			this.storageError = null;
		} catch {
			this.storageError = 'Layout not saved';
		}
	}
}

/** Focus the first candidate that takes focus. A detached or hidden element
 * does not, so the next one gets its turn. */
export function focusFirst(
	candidates: Array<HTMLElement | SVGElement | null | undefined>
): HTMLElement | SVGElement | null {
	for (const candidate of candidates) {
		if (!candidate?.isConnected) continue;
		candidate.focus();
		if (candidate.ownerDocument.activeElement === candidate) return candidate;
	}
	return null;
}

export const setPanelLayout = (layout: PanelLayout): PanelLayout => setContext(KEY, layout);
export const getPanelLayout = (): PanelLayout => {
	const layout = getContext<PanelLayout | undefined>(KEY);
	if (!layout) throw new Error('PanelFrame requires a TellegenProvider');
	return layout;
};
