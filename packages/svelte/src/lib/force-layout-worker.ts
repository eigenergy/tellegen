/** Runs {@link ForceLayout} off the page, reporting progress about every
 * 100 ms. One layout per worker; the page terminates it after the reply. */

import { ForceLayout, type ForceLayoutReply, type ForceLayoutRequest } from './force-layout.js';

const scope = self as unknown as {
	onmessage: ((e: MessageEvent<ForceLayoutRequest>) => void) | null;
	postMessage(message: ForceLayoutReply, transfer?: Transferable[]): void;
};

scope.onmessage = (e) => {
	const { seed, edges, iterations } = e.data;
	const pairs: [number, number][] = [];
	for (let i = 0; i < seed.length; i += 2) pairs.push([seed[i]!, seed[i + 1]!]);
	const links: [number, number][] = [];
	for (let i = 0; i < edges.length; i += 2) links.push([edges[i]!, edges[i + 1]!]);
	const layout = new ForceLayout(pairs, links, iterations);
	let last = performance.now();
	while (layout.step()) {
		const now = performance.now();
		if (now - last > 100) {
			scope.postMessage({ type: 'progress', done: layout.done });
			last = now;
		}
	}
	const positions = new Float64Array(seed.length);
	layout.positions().forEach(([x, y], i) => {
		positions[2 * i] = x;
		positions[2 * i + 1] = y;
	});
	scope.postMessage({ type: 'result', positions }, [positions.buffer]);
};
