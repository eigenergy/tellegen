import type { PanelLayout } from './panels.svelte.js';
import type { AppState } from './state.svelte.js';

/** The same rectangle clips the projected route and bounds the inspector. */
export function inspectorBounds(layout: PanelLayout, app: AppState): FreeArea {
	return {
		// Below the scale, a collapsed dock leaves the full column free.
		left: layout.keyInset && !layout.dockWidth('left') ? 16 : layout.keyLeft,
		top: Math.max(layout.top, app.headerInset + layout.keyInset) + 10,
		right: layout.viewportWidth - layout.keyRight,
		bottom: layout.viewportHeight - Math.max(88, app.dockInset + 16)
	};
}

/** A point on the page or in the map's view, in px. */
export interface Point {
	x: number;
	y: number;
}

/** A selected transfer reserves room for its motion and label. */
export type SelectionAnchor = Point & { gap?: number };

/** The part of segment `a`–`b` inside the usable map, or null when
 * none of it is (Liang–Barsky clipping). */
function clip(a: Point, b: Point, area: FreeArea): [Point, Point] | null {
	const dx = b.x - a.x;
	const dy = b.y - a.y;
	let t0 = 0;
	let t1 = 1;
	for (const [p, q] of [
		[-dx, a.x - area.left],
		[dx, area.right - a.x],
		[-dy, a.y - area.top],
		[dy, area.bottom - a.y]
	]) {
		if (p === 0) {
			if (q < 0) return null;
			continue;
		}
		const t = q / p;
		if (p < 0) {
			if (t > t1) return null;
			if (t > t0) t0 = t;
		} else {
			if (t < t0) return null;
			if (t < t1) t1 = t;
		}
	}
	return [
		{ x: a.x + t0 * dx, y: a.y + t0 * dy },
		{ x: a.x + t1 * dx, y: a.y + t1 * dy }
	];
}

/** The point halfway along `pieces` by length. */
function middle(pieces: [Point, Point][]): Point {
	const lengths = pieces.map(([a, b]) => Math.hypot(b.x - a.x, b.y - a.y));
	let left = lengths.reduce((sum, length) => sum + length, 0) / 2;
	for (const [i, [a, b]] of pieces.entries()) {
		if (left <= lengths[i]) {
			const t = lengths[i] === 0 ? 0 : left / lengths[i];
			return { x: a.x + t * (b.x - a.x), y: a.y + t * (b.y - a.y) };
		}
		left -= lengths[i];
	}
	return pieces[pieces.length - 1][1];
}

/** The middle, by length, of the part of a screen path that is inside the usable map. The
 * path's own middle when none of it is in view, and null for a path without
 * two finite points. */
export function visibleMiddle(points: Point[], area: FreeArea): Point | null {
	const path = points.filter((p) => Number.isFinite(p.x) && Number.isFinite(p.y));
	if (path.length < 2) return null;
	const segments = path.slice(1).map((b, i): [Point, Point] => [path[i], b]);
	const visible = segments
		.map(([a, b]) => clip(a, b, area))
		.filter((piece): piece is [Point, Point] => piece !== null);
	return middle(visible.length > 0 ? visible : segments);
}

/** The page area the inspector may cover, in px from the page's top left corner. */
export interface FreeArea {
	left: number;
	top: number;
	right: number;
	bottom: number;
}

const clamp = (value: number, low: number, high: number) =>
	Math.min(Math.max(value, low), Math.max(low, high));

/** Keep the selected mark in view. Prefer a full-height column beside it.
 * In a narrow column use the larger space above or below, with a stable
 * height limit independent of the contents (which can grow after a solve). */
export function placeInspector(
	anchor: SelectionAnchor | null,
	width: number,
	height: number,
	free: FreeArea,
	gap = anchor?.gap ?? 24
) {
	const { left, top, right, bottom } = free;
	const full = Math.max(0, bottom - top);
	const maxX = right - width;
	const x = anchor?.x ?? left;
	const y = anchor?.y ?? top;
	const beside = clamp(y - 40, top, bottom - height);
	if (!anchor || x < left || x > right || y < top || y > bottom) {
		return {
			x: clamp(x - width / 2, left, maxX),
			y: beside,
			side: '',
			tip: 0,
			limit: full
		};
	}
	const tip = clamp(y - beside, 14, height - 14);
	if (x + gap <= maxX) return { x: x + gap, y: beside, side: 'right', tip, limit: full };
	if (x - gap - width >= left)
		return { x: x - gap - width, y: beside, side: 'left', tip, limit: full };

	const centred = clamp(x - width / 2, left, maxX);
	const above = y - top > bottom - y;
	const available = above ? y - top : bottom - y;
	// If the viewport is very short, retain a usable scroll area.
	gap = Math.min(gap, Math.max(24, available - 96));
	const limit = Math.max(0, available - gap);
	return {
		x: centred,
		y: above ? y - gap - Math.min(height, limit) : y + gap,
		side: above ? 'above' : 'below',
		tip: clamp(x - centred, 14, width - 14),
		limit
	};
}
