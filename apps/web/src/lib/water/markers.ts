/** The demo's map markers drawn once into a canvas for deck.gl's IconLayer: a data
 * center badge, the same badge selected, and a water plant square, filled when the
 * plant is on the grid and dashed and empty when it is not, and the tie from a plant
 * to its bus, eight times as long as it is thick. Drawn at twice the size
 * they show, so they stay sharp on a high-density screen. */

export type MarkerName = 'center' | 'center-selected' | 'plant' | 'plant-off' | 'tie';

const SCALE = 2;

export interface MarkerColors {
	/** The badge fill and the racks drawn on it. */
	badge: string;
	glyph: string;
	/** The outline that lifts a marker off the basemap. */
	halo: string;
	/** The selection ring. */
	ring: string;
	water: string;
}

export function markerAtlas(colors: MarkerColors) {
	const canvas = document.createElement('canvas');
	canvas.width = 224 * SCALE;
	canvas.height = 64 * SCALE;
	const ctx = canvas.getContext('2d');
	if (ctx) {
		ctx.scale(SCALE, SCALE);
		const box = (x: number, y: number, w: number, r: number) => {
			ctx.beginPath();
			ctx.roundRect(x, y, w, w, r);
		};
		for (const selected of [false, true]) {
			const x0 = selected ? 64 : 0;
			if (selected) {
				box(x0 + 1, 1, 62, 15);
				ctx.fillStyle = colors.ring;
				ctx.fill();
			}
			box(x0 + 8, 8, 48, 10);
			ctx.fillStyle = colors.badge;
			ctx.fill();
			ctx.lineWidth = 3;
			ctx.strokeStyle = colors.halo;
			ctx.stroke();
			for (const y of [20, 29, 38]) {
				ctx.beginPath();
				ctx.roundRect(x0 + 19, y, 26, 7, 1.5);
				ctx.fillStyle = colors.glyph;
				ctx.fill();
				ctx.beginPath();
				ctx.arc(x0 + 39.5, y + 3.5, 1.6, 0, 2 * Math.PI);
				ctx.fillStyle = colors.badge;
				ctx.fill();
			}
		}
		box(128 + 3, 3, 26, 3);
		ctx.fillStyle = colors.water;
		ctx.fill();
		ctx.lineWidth = 3;
		ctx.strokeStyle = colors.halo;
		ctx.stroke();
		box(160 + 4.5, 4.5, 23, 3);
		ctx.globalAlpha = 0.75;
		ctx.fillStyle = colors.halo;
		ctx.fill();
		ctx.globalAlpha = 1;
		ctx.setLineDash([5, 3]);
		ctx.strokeStyle = colors.water;
		ctx.stroke();
		ctx.setLineDash([]);
		ctx.fillStyle = colors.water;
		ctx.fillRect(192, 0, 32, 4);
	}
	// Each marker's box in the atlas, in design pixels, anchored at its middle; the tie
	// is anchored at its end on the bus.
	const icon = (x: number, width: number, height: number, anchorX = width / 2) => ({
		x: x * SCALE,
		y: 0,
		width: width * SCALE,
		height: height * SCALE,
		anchorX: anchorX * SCALE,
		anchorY: (height * SCALE) / 2,
		mask: false
	});
	const mapping: Record<MarkerName, ReturnType<typeof icon>> = {
		center: icon(0, 64, 64),
		'center-selected': icon(64, 64, 64),
		plant: icon(128, 32, 32),
		'plant-off': icon(160, 32, 32),
		tie: icon(192, 32, 4, 0)
	};
	return { canvas, mapping };
}
