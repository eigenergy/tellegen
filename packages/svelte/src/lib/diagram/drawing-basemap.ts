import type { Network } from '@tellegen/engine';
import { lngLatToMercator } from './basemap.js';
import {
	drawingProjection,
	drawingExtent,
	type DrawingDocument,
	type DrawingPoint as Point
} from './drawing.js';

export const maxBasemapBytes = 5_000_000;
const maxPositions = 100_000;

export interface DrawingGeography {
	key: string;
	project: (point: Point) => Point;
	bounds: [number, number, number, number];
}

/** The two canvases use Web Mercator metres relative to their origin. Direct
 * users of EngineeringDrawing may instead supply a geographic Network. */
export function drawingGeography(network: Network, origin?: Point): DrawingGeography | undefined {
	const diagram = network.coordinate_space === 'diagram';
	if (diagram ? !origin?.every(Number.isFinite) : network.synthetic_coords) return;
	if (!diagram && network.buses.some((b) => Math.abs(b.lon) > 180 || Math.abs(b.lat) > 90)) return;
	const transform = drawingProjection(network);
	if (!transform) return;
	const [x0, y0, x1, y1] = drawingExtent(
		network.buses.map((b) => transform.project([b.lon, b.lat]))
	);
	return {
		key: JSON.stringify([transform.key, origin]),
		bounds: [x0 - 100, y0 - 100, x1 + 100, y1 + 100],
		project: ([lon, lat]) => {
			if (!diagram || !origin) return transform.project([lon, lat]);
			const [x, y] = lngLatToMercator(lon, lat);
			return transform.project([x - origin[0], y - origin[1]]);
		}
	};
}

export function geographicPositionsUnchanged(d: DrawingDocument, reference: DrawingDocument) {
	const original = new Map(reference.objects.map((o) => [o.id, o]));
	return d.objects.every((o) => {
		if (o.kind !== 'busbar' || !o.sourceId) return true;
		const initial = original.get(o.id);
		return initial?.x === o.x && initial.y === o.y;
	});
}

// Clip before generating SVG. No map coordinates outside the original
// drawing extent, GeoJSON properties or filenames are carried into an export.
function clip(a: Point, b: Point, box: DrawingGeography['bounds']): [Point, Point] | undefined {
	let first = 0,
		last = 1;
	for (const i of [0, 1]) {
		const delta = b[i] - a[i];
		if (delta === 0) {
			if (a[i] < box[i] || a[i] > box[i + 2]) return;
			continue;
		}
		const p = (box[i] - a[i]) / delta,
			q = (box[i + 2] - a[i]) / delta;
		first = Math.max(first, Math.min(p, q));
		last = Math.min(last, Math.max(p, q));
		if (first >= last) return;
	}
	const at = (t: number): Point => [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
	return [at(first), at(last)];
}

const record = (v: unknown): v is Record<string, unknown> =>
	typeof v === 'object' && v !== null && !Array.isArray(v);
const invalid = (): never => {
	throw new Error('Choose a geographic GeoJSON file with line or polygon features.');
};
function list(value: unknown): unknown[] {
	return Array.isArray(value) ? value : invalid();
}

/** Accept numeric GeoJSON coordinates only. Never interpret styles, URLs or
 * arbitrary markup from the file, even when a feature has a foreign member. */
export function localBasemapPath(text: string, geo: DrawingGeography): string {
	if (text.length > maxBasemapBytes) throw new Error('Choose a GeoJSON file up to 5 MB.');
	let source: unknown;
	try {
		source = JSON.parse(text);
	} catch {
		return invalid();
	}
	let positions = 0;
	const path: string[] = [];
	const format = ([x, y]: Point) => Math.round(x * 100) / 100 + ',' + Math.round(y * 100) / 100;
	function line(value: unknown) {
		let previous: Point | undefined,
			longitude = 0,
			end = '';
		for (const coords of list(value)) {
			if (++positions > maxPositions)
				throw new Error('Choose a basemap with at most 100,000 line and polygon positions.');
			const [lon, lat] = list(coords);
			if (
				typeof lon !== 'number' ||
				typeof lat !== 'number' ||
				!Number.isFinite(lon) ||
				!Number.isFinite(lat) ||
				Math.abs(lon) > 180 ||
				Math.abs(lat) > 90
			)
				return invalid();
			const point = geo.project([lon, lat]);
			if (!point.every(Number.isFinite)) return invalid();
			// Do not draw an antimeridian jump through an unrelated local map.
			if (previous && Math.abs(lon - longitude) <= 180) {
				const segment = clip(previous, point, geo.bounds);
				if (segment) {
					const start = format(segment[0]),
						finish = format(segment[1]);
					if (start !== finish) {
						if (start !== end) path.push('M' + start);
						path.push('L' + finish);
						end = finish;
					}
				}
			}
			longitude = lon;
			previous = point;
		}
	}
	function geometry(g: unknown) {
		if (g === null) return;
		if (!record(g)) return invalid();
		switch (g.type) {
			case 'LineString':
				line(g.coordinates);
				break;
			case 'MultiLineString':
			case 'Polygon':
				list(g.coordinates).forEach(line);
				break;
			case 'MultiPolygon':
				for (const polygon of list(g.coordinates)) list(polygon).forEach(line);
				break;
			case 'Point':
			case 'MultiPoint':
				break;
			default:
				return invalid();
		}
	}
	function feature(f: unknown) {
		if (!record(f) || f.type !== 'Feature') return invalid();
		geometry(f.geometry);
	}
	if (!record(source) || source.crs !== undefined) return invalid();
	if (source.type === 'FeatureCollection') list(source.features).forEach(feature);
	else if (source.type === 'Feature') feature(source);
	else geometry(source);
	if (!path.length) throw new Error('No basemap lines or polygon boundaries cross this drawing.');
	return path.join('');
}
