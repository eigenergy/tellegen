import type { Page } from '@playwright/test';

// A one-source stub style: a GeoJSON land polygon in a known colour. GeoJSON
// features need the map worker, so a painted polygon proves the production
// worker bundle runs, which the background and the grid overlay do not.
export function stubStyle(fill: string, attribution?: string) {
	return {
		version: 8,
		sources: {
			land: {
				type: 'geojson',
				...(attribution ? { attribution } : {}),
				data: {
					type: 'Feature',
					properties: {},
					geometry: {
						type: 'Polygon',
						coordinates: [
							[
								[-120, 20],
								[-60, 20],
								[-60, 55],
								[-120, 55],
								[-120, 20]
							]
						]
					}
				}
			}
		},
		layers: [
			{ id: 'background', type: 'background', paint: { 'background-color': '#ffffff' } },
			{ id: 'land', type: 'fill', source: 'land', paint: { 'fill-color': fill } }
		]
	};
}

// Keep attribution checks independent of remote style and tile availability.
export function stubCredit(page: Page) {
	return page.route('https://basemaps.cartocdn.com/gl/**/style.json*', (route) =>
		route.fulfill({ json: stubStyle('#efefef', '© OpenStreetMap contributors') })
	);
}
