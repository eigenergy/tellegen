/** A point on the page or in the map's view, in px. */
export interface Point {
	x: number;
	y: number;
}

/** The part of segment `a`–`b` inside a `width` × `height` view, or null when
 * none of it is (Liang–Barsky clipping). */
function clip(a: Point, b: Point, width: number, height: number): [Point, Point] | null {
	const dx = b.x - a.x;
	const dy = b.y - a.y;
	let t0 = 0;
	let t1 = 1;
	for (const [p, q] of [
		[-dx, a.x],
		[dx, width - a.x],
		[-dy, a.y],
		[dy, height - a.y]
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

/** The middle, by length, of the part of a screen path that is inside a
 * `width` × `height` view: where a card about the path can sit beside it. The
 * path's own middle when none of it is in view, and null for a path without
 * two finite points. */
export function visibleMiddle(points: Point[], width: number, height: number): Point | null {
	const path = points.filter((p) => Number.isFinite(p.x) && Number.isFinite(p.y));
	if (path.length < 2) return null;
	const segments = path.slice(1).map((b, i): [Point, Point] => [path[i], b]);
	const visible = segments
		.map(([a, b]) => clip(a, b, width, height))
		.filter((piece): piece is [Point, Point] => piece !== null);
	return middle(visible.length > 0 ? visible : segments);
}

/** The page area a card may cover, in px from the page's top left corner. */
export interface FreeArea {
	left: number;
	top: number;
	right: number;
	bottom: number;
}

const clamp = (value: number, low: number, high: number) =>
	Math.min(Math.max(value, low), Math.max(low, high));

/** The top left corner of a `width` × `height` card about the element at
 * `anchor`. The card goes beside the element, right first, then left; when
 * neither side has room it goes below, then above; and when nothing fits it is
 * kept inside `free` as near the element as it can be. With no anchor the
 * card takes the top left corner of `free`. */
export function placeCard(
	anchor: Point | null,
	width: number,
	height: number,
	free: FreeArea,
	gap = 24
): Point {
	if (!anchor) return { x: free.left, y: free.top };
	const maxX = free.right - width;
	const maxY = free.bottom - height;
	/** The card's top sits a little above the element, so its title is level with it. */
	const beside = clamp(anchor.y - 40, free.top, maxY);
	const right = anchor.x + gap;
	if (right >= free.left && right <= maxX) return { x: right, y: beside };
	const left = anchor.x - gap - width;
	if (left >= free.left && left <= maxX) return { x: left, y: beside };
	const centred = clamp(anchor.x - width / 2, free.left, maxX);
	const below = anchor.y + gap;
	if (below >= free.top && below <= maxY) return { x: centred, y: below };
	const above = anchor.y - gap - height;
	if (above >= free.top && above <= maxY) return { x: centred, y: above };
	return { x: clamp(right, free.left, maxX), y: beside };
}
