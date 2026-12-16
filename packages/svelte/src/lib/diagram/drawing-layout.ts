import type { DrawingDocument, DrawingObject } from './drawing.js';
import { reserveDrawingPositions, routeDrawing } from './drawing-routing.js';

interface Vertex {
	object: DrawingObject;
	neighbors: Set<Vertex>;
	children: Vertex[];
	level: number;
	x: number;
	y: number;
	width: number;
	height: number;
}

const stepX = 180;
const stepY = 110;

/** Choose between stacking siblings, placing them side by side and wrapping a wide
 * fan into shelves. Coordinates are local until the top-down pass. */
function pack(parent: Vertex) {
	const children = parent.children;
	if (!children.length) return;
	const area = children.reduce((sum, c) => sum + c.width * c.height, 0);
	let best = Infinity;
	for (const vertical of [true, false]) {
		const limit = Math.ceil(Math.sqrt(area * (vertical ? stepX / stepY : stepY / stepX)));
		for (const wrap of children.length > 4 ? [Infinity, limit] : [Infinity]) {
			const offsets: [number, number][] = [];
			let row = 0,
				column = 0,
				depth = 0,
				span = 0;
			for (const child of children) {
				const size = vertical ? child.height : child.width;
				if (column && column + size > wrap) {
					row += depth;
					depth = column = 0;
				}
				offsets.push(vertical ? [row + 1, column] : [column, row + 1]);
				column += size;
				depth = Math.max(depth, vertical ? child.width : child.height);
				span = Math.max(span, column);
			}
			const width = vertical ? row + depth + 1 : span;
			const height = vertical ? span : row + depth + 1;
			const cost = width * height + 0.5 * Math.max((width * stepX) / stepY, height) ** 2;
			if (cost >= best) continue;
			best = cost;
			parent.width = width;
			parent.height = height;
			parent.x = vertical ? 0 : (width - 1) / 2;
			parent.y = vertical ? (height - 1) / 2 : 0;
			for (const [i, child] of children.entries()) [child.x, child.y] = offsets[i];
		}
	}
}

function packTree(vertices: Vertex[]) {
	// Keep each subtree's root offset separate from its rectangle's position.
	const centers = new Map<Vertex, [number, number]>();
	for (let i = vertices.length - 1; i >= 0; i--) {
		const v = vertices[i];
		pack(v);
		centers.set(v, [v.x, v.y]);
	}
	vertices[0].x = vertices[0].y = 0;
	for (const v of vertices) {
		for (const child of v.children) {
			child.x += v.x;
			child.y += v.y;
		}
		const [x, y] = centers.get(v)!;
		v.x += x;
		v.y += y;
	}
}

/** Reorder each distance layer toward the mean position of its neighbors in
 * the preceding layer, then sweep back. Preserve the input order for ties. */
function packMesh(vertices: Vertex[]) {
	const layers: Vertex[][] = [];
	for (const v of vertices) {
		const layer = (layers[v.level] ??= []);
		v.x = v.level;
		v.y = layer.length;
		layer.push(v);
	}
	for (const direction of [1, -1, 1, -1]) {
		for (
			let i = direction > 0 ? 1 : layers.length - 2;
			i >= 0 && i < layers.length;
			i += direction
		) {
			const layer = layers[i];
			for (const v of layer) {
				let sum = 0,
					count = 0;
				for (const n of v.neighbors)
					if (n.level === i - direction) {
						sum += n.y;
						count++;
					}
				if (count) v.y = sum / count;
			}
			layer.sort((a, b) => a.y - b.y);
			layer.forEach((v, j) => (v.y = j));
		}
	}
	const height = layers.reduce((max, layer) => Math.max(max, layer.length), 0);
	for (const layer of layers) for (const v of layer) v.y += (height - layer.length) / 2;
}

function placeComponent(vertices: Vertex[]) {
	const edges = vertices.reduce((total, v) => total + v.neighbors.size, 0) / 2;
	if (edges >= vertices.length) packMesh(vertices);
	else if (vertices.every((v) => v.children.length <= 1)) {
		// A long unbranched line folds back at the end of each row.
		const columns = Math.ceil(Math.sqrt((vertices.length * stepY) / stepX));
		for (const [i, v] of vertices.entries()) {
			v.y = Math.floor(i / columns);
			v.x = v.y % 2 ? columns - 1 - (i % columns) : i % columns;
		}
	} else packTree(vertices);
}

/** Pack equipment by connected component. Keep annotations, ports, locks and
 * electrical endpoints intact. As with Route connections, return blocked wires. */
export function compactDrawing(document: DrawingDocument): number {
	const byId = new Map<string, Vertex>();
	for (const object of document.objects)
		if (object.sourceId)
			byId.set(object.id, {
				object,
				neighbors: new Set(),
				children: [],
				level: -1,
				x: 0,
				y: 0,
				width: 1,
				height: 1
			});
	for (const c of document.connections) {
		const a = byId.get(c.from),
			b = byId.get(c.to);
		if (!a || !b || a === b) continue;
		a.neighbors.add(b);
		b.neighbors.add(a);
	}
	const place = reserveDrawingPositions(document);
	let row = 0;
	for (const root of byId.values()) {
		if (root.level >= 0) continue;
		root.level = 0;
		const vertices = [root];
		for (const v of vertices)
			for (const n of v.neighbors)
				if (n.level < 0) {
					n.level = v.level + 1;
					v.children.push(n);
					vertices.push(n);
				}
		placeComponent(vertices);
		let last = row;
		for (const v of vertices) {
			last = Math.max(last, row + v.y);
			place(v.object, 100 + stepX * v.x, 100 + stepY * (row + v.y));
		}
		row = last + 2;
	}
	return routeDrawing(document);
}
