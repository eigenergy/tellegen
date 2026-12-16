import type { generateSynthetic, IngestedCase } from '@tellegen/engine';
import shapes from './great-lakes.json';

type Point = [number, number];
export type Generated = Awaited<ReturnType<typeof generateSynthetic>>;
export type View = NonNullable<IngestedCase['view']>;

// Natural Earth 1:50m lakes and admin-1 state/province lines (public domain,
// natural-earth-vector ca96624). Regional selection, simplified to 0.015°
// or less and rounded to 0.001°. These points never go into the network.
export const lakes = shapes.lakes as Point[][];
export const borders = shapes.borders as Point[][];
export const region = [-86.9, 41.55, -82.2, 43.82] as const;

// City anchors from the generator's GeoNames cities5000 table (CC BY 4.0).
// Keep names and callouts independent of each seed's electrical bus positions.
export const cities = [
	{ name: 'Detroit', lon: -83.046, lat: 42.331, dx: 42, dy: 10, wide: [52, 11] },
	{ name: 'Grand Rapids', lon: -85.668, lat: 42.963, dx: -30, dy: -49, wide: [-62, -57] },
	{ name: 'Lansing', lon: -84.556, lat: 42.733, dx: 2, dy: 38, wide: [48, 20] },
	{ name: 'Flint', lon: -83.687, lat: 43.013, dx: -16, dy: -24, wide: [-16, -30] },
	{ name: 'Kalamazoo', lon: -85.587, lat: 42.292, dx: -20, dy: 49, wide: [-62, -4] },
	{ name: 'Ann Arbor', lon: -83.741, lat: 42.278, dx: -13, dy: 47, wide: [-36, 65] }
];

// The report lists planned DC ties between AC areas separately from AC branches.
export function transfers(view: View, report: Generated['report']): Point[][] {
	const buses = new Map(view.buses.map((b) => [b.id, [b.lon, b.lat] as Point]));
	return (report.planned_hvdc_links ?? []).flatMap((link) => {
		const from = buses.get(link.from_bus);
		const to = buses.get(link.to_bus);
		return from && to ? [[from, to]] : [];
	});
}
