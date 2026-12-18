import { describe, expect, it } from 'vitest';
import * as core from '@deck.gl/core';
import * as layers from '@deck.gl/layers';
import { displayRoutes } from '../src/lib/diagram/display-routes.js';
import type { SchematicGeometry, TxGraph } from '../src/lib/diagram/index.js';
import { txBranchLayers } from '../src/lib/components/schematic/tx-layers.js';

function routes(...paths: [number, number][][]): SchematicGeometry {
	const sources: number[] = [];
	const targets: number[] = [];
	const segmentEdge: number[] = [];
	paths.forEach((path, k) => {
		for (let i = 1; i < path.length; i++) {
			sources.push(...path[i - 1], 0);
			targets.push(...path[i], 0);
			segmentEdge.push(k);
		}
	});
	return {
		sources: Float32Array.from(sources),
		targets: Float32Array.from(targets),
		segmentEdge: Int32Array.from(segmentEdge),
		role: new Uint8Array(paths.length),
		positions: new Float32Array(),
		bounds: [0, 0, 100, 100],
		mercatorOrigin: [0, 0]
	};
}

describe('geographic branch strokes on the single-line diagram', () => {
	it('keeps the turn, endpoints and separate owners of connecting routes', () => {
		const g = routes(
			[
				[0, 0],
				[1, 1],
				[20, -1],
				[40, 0],
				[40, 40]
			],
			[
				[40, 40],
				[59, 41],
				[80, 40]
			]
		);
		const original = structuredClone(g);
		const drawn = displayRoutes(g, -4);
		expect([...drawn.segmentEdge]).toEqual([0, 0, 1]);
		expect([...drawn.sources]).toEqual([0, 0, 0, 40, 0, 0, 40, 40, 0]);
		expect([...drawn.targets]).toEqual([40, 0, 0, 40, 40, 0, 80, 40, 0]);
		expect(g).toEqual(original);
		expect(displayRoutes(g, -2)).toBe(g);
		const drawing = { ...g, mercatorOrigin: undefined };
		expect(displayRoutes(drawing, -10)).toBe(drawing);
	});

	it('does not erase loops, folds beyond an end or gaps within a route', () => {
		const g = routes(
			[
				[0, 0],
				[1, 0],
				[0, 0]
			],
			[
				[0, 0],
				[20, 0],
				[10, 0]
			],
			[
				[40, 0],
				[50, 0],
				[60, 0],
				[70, 0]
			]
		);
		g.segmentEdge.fill(1, 4);
		const drawn = displayRoutes(g, -4);
		expect([...drawn.segmentEdge]).toEqual([0, 0, 1, 1, 1]);
		expect([...drawn.sources]).toEqual([0, 0, 0, 1, 0, 0, 0, 0, 0, 20, 0, 0, 40, 0, 0]);
		expect([...drawn.targets]).toEqual([1, 0, 0, 0, 0, 0, 20, 0, 0, 10, 0, 0, 70, 0, 0]);
	});

	it('bounds the screen error on long routes across each scale interval', () => {
		const path = Array.from({ length: 10001 }, (_, i): [number, number] => [
			i * 10,
			140 * Math.sin(i / 25) + (i % 5)
		]);
		const g = routes(path);
		for (const zoom of [-10, -8, -6, -4]) {
			const drawn = displayRoutes(g, zoom);
			expect(drawn.segmentEdge.length).toBeLessThan(g.segmentEdge.length / 2);
			let max = 0;
			let start = 0;
			for (let i = 0; i < drawn.segmentEdge.length; i++) {
				const x = drawn.sources[3 * i],
					y = drawn.sources[3 * i + 1];
				const end = drawn.targets[3 * i] / 10;
				const dy = drawn.targets[3 * i + 1] - y;
				expect(x).toBe(start * 10);
				for (let p = start + 1; p < end; p++) {
					const h = y + ((p - start) / (end - start)) * dy;
					const angle = Math.atan2(dy, (end - start) * 10);
					max = Math.max(max, Math.abs(path[p][1] - h) * Math.cos(angle));
				}
				start = end;
			}
			expect(start).toBe(path.length - 1);
			expect(max * 2 ** zoom).toBeLessThanOrEqual(0.2);
		}
	});

	it('picks the same branch even if the segment buffer changes between down and click', () => {
		const g = routes(
			[
				[0, 0],
				[10, 1],
				[20, 0],
				[30, -1],
				[40, 0]
			],
			[
				[40, 0],
				[50, 1],
				[60, 0]
			]
		);
		const lines = (geometry: SchematicGeometry) =>
			txBranchLayers(
				{ core, layers },
				{
					geometry,
					graph: { inService: new Uint8Array([1, 1]) } as TxGraph,
					edgeColours: new Uint8Array([1, 2, 3, 255, 10, 20, 30, 255]),
					edgeWidths: new Float32Array([1, 2])
				},
				new Uint8Array([0, 1])
			);
		const before = lines(displayRoutes(g, -4));
		const after = lines(g);
		expect(before.filter((layer) => layer.props.pickable).map((layer) => layer.id)).toEqual([
			'branches'
		]);
		const layer = before.find((layer) => layer.id === 'branches')!;
		const pick = (index: number) =>
			layer.getPickingInfo({
				info: { index, layer } as core.PickingInfo,
				mode: 'query',
				sourceLayer: null
			});
		expect(pick(0).object).toBe(0);
		const down = pick(1);
		expect(g.segmentEdge[1]).toBe(0);
		const click = { ...down, layer: after.find((item) => item.id === 'branches') };
		expect(click.object).toBe(1);
		expect(click.layer?.props.data).toHaveLength(6);
	});
});
