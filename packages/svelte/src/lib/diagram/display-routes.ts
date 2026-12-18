import type { SchematicGeometry } from './schematic-layout.js';

/** The branch strokes and their picking indices at one diagram scale. Only
 * geographic source routes have intermediate survey points. Keep the original
 * routes for distances, symbols, arrows, highlights and data exports. */
export function displayRoutes(g: SchematicGeometry, upperZoom: number): SchematicGeometry {
	const { sources, targets, segmentEdge } = g;
	const n = segmentEdge.length;
	// Skip unrouted networks and street-level views. At zoom −4 a fifth of
	// a pixel represents 3.2 metres on the projected plane.
	if (!g.mercatorOrigin || n <= 2 * g.role.length || upperZoom > -4) return g;

	const tolerance2 = (0.2 / 2 ** upperZoom) ** 2;
	const keep = new Uint8Array(n);
	let count = 0;

	// Douglas–Peucker on one continuous run of segments. Measure to the
	// segment, including its ends, so a fold back over an end is preserved.
	function simplify(first: number, last: number) {
		const ax = sources[first * 3];
		const ay = sources[first * 3 + 1];
		const dx = targets[last * 3] - ax;
		const dy = targets[last * 3 + 1] - ay;
		const length2 = dx * dx + dy * dy;
		// A nontrivial loop must not collapse to a zero-length stroke.
		let farthest = length2 ? tolerance2 : 0;
		let split = -1;
		for (let i = first; i < last; i++) {
			const x = targets[i * 3] - ax;
			const y = targets[i * 3 + 1] - ay;
			const t = length2 ? Math.max(0, Math.min(1, (x * dx + y * dy) / length2)) : 0;
			const d2 = (x - t * dx) ** 2 + (y - t * dy) ** 2;
			if (d2 > farthest) {
				farthest = d2;
				split = i;
			}
		}
		if (split >= 0) {
			simplify(first, split);
			simplify(split + 1, last);
		} else {
			keep[last] = 1;
			count++;
		}
	}

	// Bound the recursion and worst-case work even on long zigzags. Never
	// join separate branches or bridge a gap in a multipart route.
	for (let start = 0; start < n;) {
		let end = start;
		while (
			end + 1 < n &&
			end + 1 - start < 64 &&
			segmentEdge[end + 1] === segmentEdge[start] &&
			sources[3 * end + 3] === targets[3 * end] &&
			sources[3 * end + 4] === targets[3 * end + 1]
		)
			end++;
		simplify(start, end);
		start = end + 1;
	}
	if (count === n) return g;

	const from = new Float32Array(count * 3);
	const to = new Float32Array(count * 3);
	const owner = new Int32Array(count);
	for (let first = 0, i = 0, j = 0; i < n; i++) {
		if (!keep[i]) continue;
		from[j * 3] = sources[first * 3];
		from[j * 3 + 1] = sources[first * 3 + 1];
		to[j * 3] = targets[i * 3];
		to[j * 3 + 1] = targets[i * 3 + 1];
		owner[j++] = segmentEdge[i];
		first = i + 1;
	}
	return { ...g, sources: from, targets: to, segmentEdge: owner };
}
