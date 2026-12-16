import { it, expect } from 'vitest';
import type { Network } from '@tellegen/engine';
import { createDrawing, networkWithDrawingGeometry } from '../src/lib/diagram/drawing.js';
import {
	drawingGeography,
	geographicPositionsUnchanged,
	localBasemapPath
} from '../src/lib/diagram/drawing-basemap.js';
import { lngLatToMercator } from '../src/lib/diagram/basemap.js';
import { EMPTY_GEOMETRY } from '../src/lib/diagram/schematic-layout.js';

const network = {
	coordinate_space: 'geographic',
	synthetic_coords: false,
	buses: [
		{ id: 1, lon: -83, lat: 35 },
		{ id: 2, lon: -82, lat: 36 }
	],
	branches: []
} as Network;
const geo = drawingGeography(network)!;

it('matches original geographic positions and detects edits independently of annotations', () => {
	const d = createDrawing(network, 'Source');
	const saved = structuredClone(d);
	expect(geo.project([-83, 35])).toEqual([100, 900]);
	expect(geo.project([-82, 36])).toEqual([900, 100]);
	saved.objects.reverse();
	saved.objects[0].label = 'Moved label';
	expect(geographicPositionsUnchanged(saved, d)).toBe(true);
	saved.objects[0].x++;
	expect(geographicPositionsUnchanged(saved, d)).toBe(false);
});

it('aligns Web Mercator linework with source coordinates relative to the diagram origin', () => {
	const origin = lngLatToMercator(-83, 35);
	const end = lngLatToMercator(-82, 36);
	const geometry = {
		...EMPTY_GEOMETRY,
		mercatorOrigin: origin,
		positions: Float32Array.from([0, 0, 0, end[0] - origin[0], end[1] - origin[1], 0])
	};
	const diagram = networkWithDrawingGeometry(network, geometry);
	const d = createDrawing(diagram, 'Relative');
	const georef = drawingGeography(diagram, origin)!;
	for (const [i, b] of network.buses.entries()) {
		const [x, y] = georef.project([b.lon, b.lat]);
		expect(x).toBeCloseTo(d.objects[i].x, 3);
		expect(y).toBeCloseTo(d.objects[i].y, 3);
	}
	expect(drawingGeography(diagram)).toBeUndefined();
	expect(drawingGeography({ ...network, synthetic_coords: true })).toBeUndefined();
	expect(drawingGeography({ ...network, buses: [network.buses[0]] })).toBeUndefined();
});

it('clips map linework and polygon boundaries without transferring properties, styling or URLs', () => {
	const polygon = [
		[-83, 35],
		[-82, 35],
		[-82, 36],
		[-83, 35]
	];
	const input = {
		type: 'FeatureCollection',
		features: [
			{
				type: 'LineString',
				coordinates: [
					[-100, 35.5],
					[-70, 35.5]
				]
			},
			{ type: 'Polygon', coordinates: [polygon] },
			{ type: 'MultiLineString', coordinates: [polygon] },
			{ type: 'MultiPolygon', coordinates: [[polygon]] },
			{ type: 'Point', coordinates: [-82.5, 35.5] }
		].map((geometry) => ({
			type: 'Feature',
			geometry,
			properties: { fill: 'url(https://invalid.example)' }
		}))
	};
	const path = localBasemapPath(JSON.stringify(input), geo);
	expect(path).toBe('M0,500L1000,500' + 'M100,900L900,900L900,100L100,900'.repeat(3));
});

it('refuses malformed, oversized, off-map and non-geographic input', () => {
	for (const input of [
		'<svg/>',
		'{}',
		'null',
		JSON.stringify({
			type: 'LineString',
			coordinates: [
				[0, 0],
				[1, 1]
			]
		}),
		JSON.stringify({
			type: 'LineString',
			coordinates: [
				[181, 0],
				[-83, 35]
			]
		}),
		JSON.stringify({
			type: 'LineString',
			coordinates: [
				[-83, 35],
				['bad', 36]
			]
		}),
		JSON.stringify({
			type: 'LineString',
			coordinates: [
				[-83, 35],
				[-82, 36]
			],
			crs: 'local'
		}),
		JSON.stringify({
			type: 'LineString',
			coordinates: [
				[179, 35.5],
				[-179, 35.5]
			]
		})
	])
		expect(() => localBasemapPath(input, geo)).toThrow();
	expect(() => localBasemapPath(' '.repeat(5_000_001), geo)).toThrow('5 MB');
	expect(() =>
		localBasemapPath(
			JSON.stringify({ type: 'LineString', coordinates: Array(100001).fill([-83, 35]) }),
			geo
		)
	).toThrow('100,000');
});
