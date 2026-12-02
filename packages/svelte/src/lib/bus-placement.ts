/** How far from a bus, in screen pixels, a click or tap still places at it:
 * a mouse is precise, a fingertip covers about 44 px. */
export const BUS_PLACEMENT_RADIUS = { fine: 24, coarse: 36 } as const;

/** The item whose screen point lies nearest (`x`, `y`) and within `radius`
 * pixels, or null. `at` returns an item's screen point, or null when it is
 * off screen or has no position. */
export function nearestWithin<T>(
	items: Iterable<T>,
	at: (item: T) => readonly [number, number] | null,
	x: number,
	y: number,
	radius: number
): T | null {
	let best: T | null = null;
	let bestSq = radius * radius;
	for (const item of items) {
		const point = at(item);
		if (!point) continue;
		const sq = (point[0] - x) ** 2 + (point[1] - y) ** 2;
		if (sq <= bestSq) {
			best = item;
			bestSq = sq;
		}
	}
	return best;
}
