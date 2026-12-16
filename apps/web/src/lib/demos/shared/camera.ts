/** West, south, east, north, in degrees. */
export type Bounds = readonly [number, number, number, number];

/** A rectangle in page pixels. */
export interface Box {
	left: number;
	top: number;
	right: number;
	bottom: number;
}

// MapLibre's world is 512 pixels across at zoom 0.
const TILE = 512;
const x = (lon: number) => (lon + 180) / 360;
const y = (lat: number) => {
	const phi = (lat * Math.PI) / 180;
	return (1 - Math.log(Math.tan(Math.PI / 4 + phi / 2)) / Math.PI) / 2;
};
const lon = (u: number) => u * 360 - 180;
const lat = (v: number) => (Math.atan(Math.sinh(Math.PI * (1 - 2 * v))) * 180) / Math.PI;

/** The Web Mercator camera that fits `bounds` inside `box`, a part of the map's own
 * rectangle `frame`, so a caption can cover the rest. */
export function fitCamera(
	bounds: Bounds,
	box: Box,
	frame: Box,
	maxZoom = 10
): { center: [number, number]; zoom: number } {
	const [w, s, e, n] = bounds;
	const width = Math.max(1, box.right - box.left);
	const height = Math.max(1, box.bottom - box.top);
	const scale = Math.min(TILE * 2 ** maxZoom, width / (x(e) - x(w)), height / (y(s) - y(n)));
	// The bounds' centre goes to the box's centre; the map's centre is the frame's.
	const u =
		(x(w) + x(e)) / 2 - ((box.left + box.right) / 2 - (frame.left + frame.right) / 2) / scale;
	const v =
		(y(n) + y(s)) / 2 - ((box.top + box.bottom) / 2 - (frame.top + frame.bottom) / 2) / scale;
	return { center: [lon(u), lat(v)], zoom: Math.log2(scale / TILE) };
}
