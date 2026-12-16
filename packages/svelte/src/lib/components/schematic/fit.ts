import { fitBounds, type Insets, type Viewport } from '../../diagram/camera.js';
import type { EquipmentItem, EquipmentSymbols } from '../../diagram/schematic-equipment.js';
import type { SchematicGeometry } from '../../diagram/schematic-layout.js';

/** A column below a symbol has room for larger phase and power readings. */
export const readingSize = (item: EquipmentItem) => (item.below ? 12 : 10);

/** Label anchors in drawing units, shared by the camera and the text layer. */
export function readingPosition(item: EquipmentItem, unit: number): [number, number, number] {
	return item.below ? [item.x, item.y + unit * 1.1, 0] : [item.x + unit * 1.1, item.y, 0];
}

/** A bus can have a riser and several attachments beyond the ends of its lines.
 * Strokes scale with the drawing, while the readings stay a fixed size on screen. */
export function fitSchematic(
	g: SchematicGeometry,
	symbols: EquipmentSymbols | null,
	view: Viewport,
	free: Insets,
	reading: (item: EquipmentItem) => string
) {
	const maxZoom = g.attachmentGap ? 1 : 4;
	const base = fitBounds(g.bounds, view, free, maxZoom);
	if (!symbols || symbols.unit * 2 ** base.zoom < 3) return base;

	let [left, top, right, bottom] = g.bounds;
	for (const points of [
		symbols.sources,
		symbols.targets,
		symbols.ticks.sources,
		symbols.ticks.targets
	]) {
		for (let i = 0; i < points.length; i += 3) {
			left = Math.min(left, points[i]);
			top = Math.min(top, points[i + 1]);
			right = Math.max(right, points[i]);
			bottom = Math.max(bottom, points[i + 1]);
		}
	}
	const width = Math.max(80, view.width - free.left - free.right);
	let scale = width / Math.max(1, right - left);
	let below = 0;
	for (const item of symbols.items) {
		if (item.bus < 0) continue;
		const value = reading(item);
		if (!value) continue;
		const [x, y] = readingPosition(item, symbols.unit);
		const lines = value.split('\n');
		const pixels = 4 + readingSize(item) * 0.65 * Math.max(...lines.map((line) => line.length));
		const trailing = item.below ? pixels / 2 : pixels;
		// Each label must fit after its anchor even when it is wider than the last one.
		if (x > left) scale = Math.min(scale, Math.max(1, width - trailing) / (x - left));
		bottom = Math.max(bottom, y);
		if (item.below) below = Math.max(below, lines.length * readingSize(item) + 4);
	}
	const reserve = Math.max(0, width - scale * (right - left));
	return fitBounds(
		[left, top, right, bottom],
		view,
		{
			...free,
			right: free.right + reserve,
			bottom: free.bottom + below
		},
		maxZoom
	);
}
