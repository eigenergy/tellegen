import type { Insets, Viewport } from './diagram/camera.js';

/** A touch selection has its own readout. A hover would cover the next target. */
export function coarsePointer(): boolean {
	return typeof window !== 'undefined' && window.matchMedia('(pointer: coarse)').matches;
}

/** Anchor the tooltip to the picked pixel, on the side with more room
 * between the drawing controls. Translate composes with Deck's transform. */
export function tooltipStyle(
	{ x, y }: { x: number; y: number },
	{ width, height }: Viewport,
	inset: Insets
) {
	const left = x - inset.left;
	const right = width - x - inset.right;
	const below = height - y - inset.bottom;
	const horizontal = left > right && right < 280 ? 'calc(-100% - 10px)' : '10px';
	const vertical = y - inset.top > below && below < 160 ? 'calc(-100% - 10px)' : '10px';
	const limit = Math.max(80, Math.min(260, Math.max(left, right) - 20));
	return { translate: horizontal + ' ' + vertical, maxWidth: limit + 'px' };
}
