import type { Layer } from '@deck.gl/core';
import { PathLayer, SolidPolygonLayer, TextLayer } from '@deck.gl/layers';
import { UnclutteredTextLayer, type MapLabel } from '../demos/shared/labels.js';
import type { Box } from '../demos/shared/camera.js';
import { borders, cities, lakes, type View } from './geography.js';

type RGB = [number, number, number];

export function mapLayers(
	view: View,
	links: [number, number][][],
	covered: Box,
	dark: boolean,
	compactWidth: number | null
): Layer[] {
	const compact = compactWidth !== null;
	const fontSize = compact ? (compactWidth < 360 ? 11 : 12) : 14;
	const calloutScale = compact ? Math.min(1, compactWidth / 400) : 1;
	const ink: RGB = dark ? [235, 240, 248] : [36, 50, 63];
	const paper: RGB = dark ? [26, 33, 42] : [226, 232, 237];
	const water: RGB = dark ? [42, 96, 135] : [126, 192, 228];
	const labels: MapLabel[] = cities.map(({ name, lon, lat, dx, dy, wide }, i) => ({
		lon,
		lat,
		text: name,
		dx: compact ? dx * calloutScale : wide[0],
		dy: compact ? dy * calloutScale : wide[1],
		priority: 10 - i,
		color: ink
	}));
	labels.push(
		{ lon: -84.66, lat: 43.57, text: 'M I C H I G A N', dx: 0, dy: 0, priority: 12, color: ink },
		{ lon: -82.92, lat: 41.91, text: 'Lake Erie', dx: 0, dy: 0, priority: 11, color: ink },
		{ lon: -82.51, lat: 42.82, text: 'Ontario', dx: 0, dy: 0, priority: 1, color: ink }
	);
	return [
		new PathLayer({
			id: 'michigan-borders',
			data: borders,
			getPath: (path) => path,
			getWidth: 1.25,
			widthUnits: 'pixels',
			getColor: [...ink, 100]
		}),
		new SolidPolygonLayer({
			id: 'michigan-lakes',
			data: lakes,
			getPolygon: (path) => path,
			getFillColor: [...water, 210]
		}),
		new PathLayer({
			id: 'michigan-shores',
			data: lakes,
			getPath: (path) => path,
			getWidth: 1,
			widthUnits: 'pixels',
			getColor: [...ink, 145]
		}),
		new PathLayer({
			id: 'michigan-transfers',
			data: links,
			getPath: (path) => path,
			getWidth: 3,
			widthUnits: 'pixels',
			getColor: dark ? [247, 182, 98] : [181, 87, 12]
		}),
		new TextLayer({
			id: 'michigan-water',
			data: [[-86.69, 42.68]],
			getPosition: (point) => point,
			getText: () => 'Lake Michigan',
			getSize: fontSize,
			getColor: ink,
			getAngle: 86,
			fontFamily: 'IBM Plex Sans Variable, IBM Plex Sans, sans-serif',
			fontWeight: 500
		}),
		new UnclutteredTextLayer({
			id: 'michigan-labels',
			covered,
			data: labels,
			obstacles: view.buses.map(({ lon, lat }) => ({ lon, lat, half: compact ? 4 : 6 })),
			fontFamily: 'IBM Plex Sans Variable, IBM Plex Sans, sans-serif',
			getSize: fontSize,
			fontWeight: 600,
			fontSettings: { sdf: true },
			outlineWidth: 1.5,
			outlineColor: paper,
			updateTriggers: { outlineColor: dark }
		})
	];
}
