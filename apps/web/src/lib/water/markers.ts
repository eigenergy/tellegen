/** The demo's map markers drawn once into a canvas for deck.gl's IconLayer: a data
 * center badge, the same badge selected, and a water plant square, filled when the
 * plant is on the grid and dashed and empty when it is not. Drawn at twice the size
 * they show, so they stay sharp on a high-density screen. */

export type MarkerName = 'center' | 'center-selected' | 'plant' | 'plant-off';

const SCALE = 2;
/** Each marker's box in design pixels and its column in the atlas. */
const BOXES: Record<MarkerName, { x: number; size: number }> = {
	center: { x: 0, size: 64 },
	'center-selected': { x: 64, size: 64 },
	plant: { x: 128, size: 32 },
	'plant-off': { x: 160, size: 32 }
};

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
	canvas.width = 192 * SCALE;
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
	}
	const mapping = Object.fromEntries(
		Object.entries(BOXES).map(([name, { x, size }]) => [
			name,
			{
				x: x * SCALE,
				y: 0,
				width: size * SCALE,
				height: size * SCALE,
				anchorY: (size * SCALE) / 2,
				mask: false
			}
		])
	) as Record<
		MarkerName,
		{ x: number; y: number; width: number; height: number; anchorY: number; mask: boolean }
	>;
	return { canvas, mapping };
}
