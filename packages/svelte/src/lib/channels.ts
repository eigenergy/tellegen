import type { NetworkBranch } from '@tellegen/engine';
import { type RGBA, branchWidth } from './colors.js';

/**
 * Channel and fill: how the map draws a line with a rating.
 *
 * The channel is a pale track whose width grows with the rating. The fill is
 * the solved flow, drawn inside the track at `loading × channel width`, so the
 * gap between fill and track is the line's remaining margin. A line at its
 * rating fills its channel; a line over it spills past the edge.
 *
 * A line without a rating has no channel and keeps its plain stroke.
 */

/** Narrowest and widest channel, in pixels at full scale. */
export const CHANNEL_MIN = 3;
export const CHANNEL_MAX = 12;
/** The thinnest fill, so a lightly loaded line never disappears. */
export const FILL_MIN = 1.4;
/** A fill stops growing at this multiple of its channel. */
const SPILL_MAX = 1.6;

/** Width of the channel for a rating in MW or MVA. Zero without a rating. The
 * square root keeps a 1,000 MW corridor and a 50 MW spur on one map. */
export function channelWidth(rating: number | null | undefined): number {
	if (rating == null || !Number.isFinite(rating) || rating <= 0) return 0;
	return Math.min(CHANNEL_MAX, Math.max(CHANNEL_MIN, 0.55 * Math.sqrt(rating)));
}

/** Width of the fill for a loading fraction. Without a channel the line keeps
 * the stroke it had before channels, which widens with loading alone. */
export function fillWidth(channel: number, loading: number): number {
	if (!channel) return branchWidth(loading);
	const share = Number.isFinite(loading) ? Math.max(0, loading) : 0;
	return Math.max(FILL_MIN, channel * Math.min(SPILL_MAX, share));
}

/** The middle length of a network's lines, end to end, in degrees of
 * longitude as the map's projection lays them out: a degree of latitude
 * covers more of the screen the further it is from the equator. */
export function medianSpan(branches: readonly Pick<NetworkBranch, 'path'>[]): number {
	const spans: number[] = [];
	for (const { path } of branches) {
		if (path.length < 2) continue;
		const [x0, y0] = path[0];
		const [x1, y1] = path[path.length - 1];
		const lat = Math.max(-85, Math.min(85, (y0 + y1) / 2));
		const span = Math.hypot(x1 - x0, (y1 - y0) / Math.cos((lat * Math.PI) / 180));
		if (Number.isFinite(span) && span > 0) spans.push(span);
	}
	if (!spans.length) return 0;
	spans.sort((a, b) => a - b);
	return spans[spans.length >> 1];
}

/** A typical line this long on screen draws its channel at full scale. */
const FULL_SCALE_PX = 60;

/** How much of full scale channels draw at for a zoom. Seen from far away a
 * large network is a mesh of hairlines; channels open as the view closes in
 * and a typical line grows long enough to read one. */
export function channelScale(zoom: number, span: number): number {
	if (!(span > 0)) return 1;
	const px = (span * 512 * 2 ** zoom) / 360;
	return Math.min(1.5, Math.max(0.3, px / FULL_SCALE_PX));
}

/** The track's colour on each basemap. */
export const CHANNEL_TRACK: Record<'light' | 'dark', RGBA> = {
	light: [52, 64, 84, 54],
	dark: [206, 216, 232, 52]
};
