import { encode } from 'uqr';

/** The live demo, which the closing slide's code opens. */
export const DEMO_URL = 'https://tellegen.dev/water-visible';

/** Modules of light margin on each side; the QR standard asks for four. */
export const QUIET_ZONE = 4;

/** A QR code's dark modules as one SVG path in module units, with its size in modules
 * including the quiet zone. Error correction level M recovers up to 15% of the code, for
 * a projector's glare or a camera at an angle. */
export function qrPath(text: string): { size: number; d: string } {
	const { data, size } = encode(text, { ecc: 'M', border: 0 });
	let d = '';
	for (let y = 0; y < size; y++) {
		// One run of dark modules is one rectangle.
		for (let x = 0; x < size; x++) {
			if (!data[y][x]) continue;
			let end = x;
			while (end + 1 < size && data[y][end + 1]) end++;
			d += `M${x + QUIET_ZONE} ${y + QUIET_ZONE}h${end - x + 1}v1h${x - end - 1}z`;
			x = end;
		}
	}
	return { size: size + 2 * QUIET_ZONE, d };
}
