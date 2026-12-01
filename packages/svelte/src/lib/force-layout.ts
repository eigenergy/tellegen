/** A force-directed layout for the water schematic (experimental), kept
 * free of imports so it runs in a worker as well as on the page. */

/** The most cells the force layout's grid takes. */
const GRID_CELLS = 1 << 20;

/** Spacing of the schematic layout, drawing units. */
const SPACING = 100;

/** A force-directed layout (Fruchterman and Reingold) from `seed`, with
 * repulsion cut off at a few spacings and found through a grid, so a step
 * costs about linear time. Deterministic: the same seed lays out the same.
 * Loops in a water network make a tree layout tangle; forces untangle them
 * and keep nodes apart enough to label. */
export function forceLayout(
	seed: readonly [number, number][],
	edges: readonly [number, number][],
	iterations = 300
): [number, number][] {
	const layout = new ForceLayout(seed, edges, iterations);
	while (layout.step());
	return layout.positions();
}

/** Options for {@link forceLayoutAsync}. */
export interface ForceLayoutOptions {
	signal?: AbortSignal;
	/** Iterations finished, out of 1, now and then. */
	onProgress?: (done: number) => void;
	sliceMs?: number;
}

/** {@link forceLayout} off the page: in a worker where the browser has
 * them, else in slices that yield to the page. Same result either way. */
export async function forceLayoutAsync(
	seed: readonly [number, number][],
	edges: readonly [number, number][],
	opts: ForceLayoutOptions = {},
	iterations = 300
): Promise<[number, number][]> {
	if (typeof Worker === 'undefined') return forceLayoutSliced(seed, edges, opts, iterations);
	let worker: Worker;
	try {
		worker = new Worker(new URL('./force-layout-worker.js', import.meta.url), { type: 'module' });
	} catch {
		return forceLayoutSliced(seed, edges, opts, iterations);
	}
	opts.signal?.throwIfAborted();
	const flatSeed = new Float64Array(seed.length * 2);
	seed.forEach(([x, y], i) => {
		flatSeed[2 * i] = x;
		flatSeed[2 * i + 1] = y;
	});
	const flatEdges = new Int32Array(edges.length * 2);
	edges.forEach(([a, b], i) => {
		flatEdges[2 * i] = a;
		flatEdges[2 * i + 1] = b;
	});
	return new Promise((resolve, reject) => {
		const abort = () => {
			worker.terminate();
			reject(opts.signal?.reason ?? new DOMException('Aborted', 'AbortError'));
		};
		opts.signal?.addEventListener('abort', abort, { once: true });
		worker.onmessage = (e: MessageEvent<ForceLayoutReply>) => {
			const m = e.data;
			if (m.type === 'progress') {
				opts.onProgress?.(m.done);
				return;
			}
			opts.signal?.removeEventListener('abort', abort);
			worker.terminate();
			const out: [number, number][] = new Array(seed.length);
			for (let i = 0; i < seed.length; i++) out[i] = [m.positions[2 * i]!, m.positions[2 * i + 1]!];
			resolve(out);
		};
		worker.onerror = () => {
			opts.signal?.removeEventListener('abort', abort);
			worker.terminate();
			// A worker that cannot start (a bundler without worker support)
			// leaves the page to do the work in slices.
			forceLayoutSliced(seed, edges, opts, iterations).then(resolve, reject);
		};
		const request: ForceLayoutRequest = { seed: flatSeed, edges: flatEdges, iterations };
		worker.postMessage(request, [flatSeed.buffer, flatEdges.buffer]);
	});
}

/** The worker's request: seed and edges flattened, `[x0, y0, x1, y1, …]`. */
export interface ForceLayoutRequest {
	seed: Float64Array;
	edges: Int32Array;
	iterations: number;
}

export type ForceLayoutReply =
	{ type: 'progress'; done: number } | { type: 'result'; positions: Float64Array };

/** {@link forceLayout} in slices of about `sliceMs`, yielding to the page
 * between them so a large layout does not freeze it. Same result. */
export async function forceLayoutSliced(
	seed: readonly [number, number][],
	edges: readonly [number, number][],
	opts: ForceLayoutOptions = {},
	iterations = 300
): Promise<[number, number][]> {
	const layout = new ForceLayout(seed, edges, iterations);
	const slice = opts.sliceMs ?? 12;
	for (;;) {
		const until = performance.now() + slice;
		let more = true;
		while (more && performance.now() < until) more = layout.step();
		opts.onProgress?.(layout.done);
		if (!more) return layout.positions();
		await new Promise((r) => setTimeout(r, 0));
		opts.signal?.throwIfAborted();
	}
}

/** The force layout's state, advanced one iteration per {@link step}. */
export class ForceLayout {
	readonly #n: number;
	readonly #edges: readonly [number, number][];
	readonly #iterations: number;
	readonly #side: number;
	readonly #px: Float64Array;
	readonly #py: Float64Array;
	readonly #dx: Float64Array;
	readonly #dy: Float64Array;
	readonly #cx: Int32Array;
	readonly #cy: Int32Array;
	readonly #next: Int32Array;
	#head = new Int32Array(0);
	#it = 0;

	constructor(
		seed: readonly [number, number][],
		edges: readonly [number, number][],
		iterations: number
	) {
		const n = seed.length;
		this.#n = n;
		this.#edges = edges;
		this.#iterations = n === 0 ? 0 : iterations;
		// Rescale the seed to the target spacing.
		let x0 = Infinity;
		let y0 = Infinity;
		let x1 = -Infinity;
		let y1 = -Infinity;
		for (const [x, y] of seed) {
			x0 = Math.min(x0, x);
			y0 = Math.min(y0, y);
			x1 = Math.max(x1, x);
			y1 = Math.max(y1, y);
		}
		this.#side = SPACING * Math.sqrt(n);
		const span = Math.max(x1 - x0, y1 - y0) || 1;
		this.#px = new Float64Array(n);
		this.#py = new Float64Array(n);
		seed.forEach(([x, y], i) => {
			// A tiny deterministic jitter separates coincident seeds.
			this.#px[i] = ((x - x0) / span) * this.#side + ((i * 7919) % 13) * 1e-3;
			this.#py[i] = ((y - y0) / span) * this.#side + ((i * 104729) % 17) * 1e-3;
		});
		this.#dx = new Float64Array(n);
		this.#dy = new Float64Array(n);
		this.#cx = new Int32Array(n);
		this.#cy = new Int32Array(n);
		this.#next = new Int32Array(n);
	}

	/** Iterations finished, out of 1. */
	get done(): number {
		return this.#iterations ? this.#it / this.#iterations : 1;
	}

	positions(): [number, number][] {
		return Array.from(
			{ length: this.#n },
			(_, i) => [this.#px[i]!, this.#py[i]!] as [number, number]
		);
	}

	/** One iteration; false once all are done. */
	step(): boolean {
		if (this.#it >= this.#iterations) return false;
		const n = this.#n;
		const [px, py, dx, dy, cx, cy, next] = [
			this.#px,
			this.#py,
			this.#dx,
			this.#dy,
			this.#cx,
			this.#cy,
			this.#next
		];
		const k = SPACING;
		const cutoff = 3 * k;
		const temp = (this.#side / 10) * (1 - this.#it / this.#iterations) + 1;
		// A flat grid over the current extent, each cell a linked list through
		// `next`: neighbours come from array reads, with no map or string per
		// lookup. Cells are at least the cutoff wide, so the 3×3 block around a
		// node holds every node within the cutoff; on a very spread layout
		// they widen to keep the grid at most GRID_CELLS cells.
		let x0 = Infinity;
		let y0 = Infinity;
		let x1 = -Infinity;
		let y1 = -Infinity;
		for (let i = 0; i < n; i++) {
			x0 = Math.min(x0, px[i]!);
			y0 = Math.min(y0, py[i]!);
			x1 = Math.max(x1, px[i]!);
			y1 = Math.max(y1, py[i]!);
		}
		const cell = Math.max(cutoff, Math.sqrt(((x1 - x0) * (y1 - y0)) / GRID_CELLS));
		const gw = Math.floor((x1 - x0) / cell) + 1;
		const gh = Math.floor((y1 - y0) / cell) + 1;
		if (this.#head.length < gw * gh) this.#head = new Int32Array(gw * gh);
		const head = this.#head;
		head.fill(-1, 0, gw * gh);
		for (let i = 0; i < n; i++) {
			cx[i] = Math.floor((px[i]! - x0) / cell);
			cy[i] = Math.floor((py[i]! - y0) / cell);
			const c = cy[i]! * gw + cx[i]!;
			next[i] = head[c]!;
			head[c] = i;
		}
		dx.fill(0);
		dy.fill(0);
		// Each pair once (j > i), its repulsion applied to both ends.
		const cut2 = cutoff * cutoff;
		const k2 = k * k;
		for (let i = 0; i < n; i++) {
			const gx = cx[i]!;
			const gy = cy[i]!;
			const xi = px[i]!;
			const yi = py[i]!;
			for (let oy = Math.max(0, gy - 1); oy <= Math.min(gh - 1, gy + 1); oy++)
				for (let ox = Math.max(0, gx - 1); ox <= Math.min(gw - 1, gx + 1); ox++)
					for (let j = head[oy * gw + ox]!; j >= 0; j = next[j]!) {
						if (j <= i) continue;
						const ex = xi - px[j]!;
						const ey = yi - py[j]!;
						const d2 = ex * ex + ey * ey;
						if (d2 > cut2) continue;
						const d = Math.sqrt(d2) || 1e-3;
						const f = k2 / d / d;
						dx[i]! += ex * f;
						dy[i]! += ey * f;
						dx[j]! -= ex * f;
						dy[j]! -= ey * f;
					}
		}
		for (const [a, b] of this.#edges) {
			const ex = px[a]! - px[b]!;
			const ey = py[a]! - py[b]!;
			const d = Math.hypot(ex, ey) || 1e-3;
			const f = (d * d) / k;
			dx[a]! -= (ex / d) * f;
			dy[a]! -= (ey / d) * f;
			dx[b]! += (ex / d) * f;
			dy[b]! += (ey / d) * f;
		}
		for (let i = 0; i < n; i++) {
			const d = Math.hypot(dx[i]!, dy[i]!);
			if (d > 0) {
				const step = Math.min(d, temp);
				px[i]! += (dx[i]! / d) * step;
				py[i]! += (dy[i]! / d) * step;
			}
		}
		this.#it++;
		return this.#it < this.#iterations;
	}
}
