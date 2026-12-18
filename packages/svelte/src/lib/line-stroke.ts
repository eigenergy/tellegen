import type { Layer, LayerExtension } from '@deck.gl/core';
import type { NetworkBranch } from '@tellegen/engine';
import { CHANNEL_TRACK, channelWidth, fillWidth } from './channels.js';
import { type RGBA, branchColor } from './colors.js';
import {
	type BranchMark,
	TINT_MIN,
	inked,
	markColor,
	markedLoading,
	markWidth,
	tintAlpha
} from './network-marks.js';

/**
 * One stroke per line.
 *
 * The map draws a line's channel, its fill and the ink of a change as bands
 * across a single stroke, in one layer. From the centre out: the fill, an
 * edge of change ink beside it, and the track. A layer for each would draw
 * every line of a network three times, and on a machine that renders in
 * software a large network then takes three times as long a frame.
 */

/** What one line draws. */
export interface LineStroke {
	/** Stroke width in pixels, before the layer's `widthScale`. */
	width: number;
	/** How far from the centre the fill reaches, then how far the fill and the
	 * change ink beside it reach, each as a share of the half-width. */
	bands: [number, number];
	/** The fill's colour. */
	color: RGBA;
	/** The colour between the two bands: the part a change adds or frees. */
	edgeColor: RGBA;
	/** The colour beyond them: the track, or the tint of a marked line. */
	trackColor: RGBA;
}

const NONE: RGBA = [0, 0, 0, 0];
/** A selected line is never thinner than this on screen, so the selection
 * blue reads. */
export const SELECTED_MIN = 3;

/** A stroke of one colour and one width on screen at every scale. */
export function plainStroke(pixels: number, color: RGBA, scale = 1): LineStroke {
	return {
		width: pixels / scale,
		bands: [1, 1],
		color,
		edgeColor: NONE,
		trackColor: NONE
	};
}

/**
 * The stroke of a solved line.
 *
 * `loading` is its solved loading and `rating` its rating in force. A line
 * in service with a rating has a channel; the fill covers `loading` of it and
 * spills past it over the rating. `scale` is the channel scale the map draws
 * at (channels.ts): a channel grows with it, and a line without a channel
 * keeps one width on screen. `mark` is the mark an analysis draws on the line
 * (network-marks.ts) and `markScale` the change that draws at full strength.
 * The fill then covers the lesser of the loading before and after, the edge
 * the difference, and the track takes the tint of the change. A mark with a
 * reading of its own (a contingency) supplies the loading and the rating
 * itself, and `loading` and `rating` are not used; it takes change ink only
 * when its change is large enough to show. A line the mark takes out of
 * service draws nothing, selected or not: its empty channel is a layer of its
 * own.
 */
export function lineStroke(
	b: Pick<NetworkBranch, 'status'>,
	{
		theme,
		scale,
		loading,
		rating,
		mark,
		markScale = 1,
		selected = null,
		minPixels = 0
	}: {
		theme: 'light' | 'dark';
		scale: number;
		loading: number;
		rating: number;
		mark?: BranchMark;
		markScale?: number;
		/** The selection colour, for the selected line. */
		selected?: RGBA | null;
		/** The thinnest fill on screen. */
		minPixels?: number;
	}
): LineStroke {
	const active = b.status === 1;
	const out = mark?.state === 'out';
	const moved = mark && !out ? mark : undefined;
	const at = moved
		? markedLoading(moved, loading, rating)
		: { before: loading, after: loading, rating };
	const channel = active ? channelWidth(at.rating) : 0;
	// Widths in pixels on screen from here to the return.
	const filled = (share: number) =>
		channel ? fillWidth(channel, share) * scale : fillWidth(0, share);
	const showChange = moved && inked(moved, markScale);
	const solved = moved?.reading ? at.after : at.before;
	let fill = Math.max(minPixels, filled(showChange ? Math.min(at.before, at.after) : solved));
	if (selected) fill = Math.max(fill, SELECTED_MIN);
	let edge = fill;
	let outer = Math.max(fill, channel * scale);
	let edgeColor = NONE;
	let trackColor = channel ? CHANNEL_TRACK[theme] : NONE;
	if (showChange) {
		const tone = markColor(
			theme,
			moved.state === 'over' ? 'over' : moved.change >= 0 ? 'more' : 'less'
		);
		const share = moved.change / Math.max(markScale, 1e-9);
		// A change too small to show at this scale draws no edge of its own.
		if (channel && Math.abs(at.after - at.before) * channel * scale >= 0.25) {
			edge = Math.max(fill, filled(Math.max(at.before, at.after)));
			edgeColor = tone;
		}
		// The tint shows either side of the thinnest fill, and on a line without
		// a channel it is as wide as the change is large.
		outer = Math.max(outer, edge, TINT_MIN, channel ? 0 : markWidth(share));
		trackColor = [tone[0], tone[1], tone[2], tintAlpha(share)];
	}
	return {
		width: outer / scale,
		bands: [fill / outer, edge / outer],
		color: out ? NONE : (selected ?? branchColor(solved, active)),
		edgeColor: out ? NONE : edgeColor,
		trackColor: out ? NONE : trackColor
	};
}

/** The layer props that draw `stroke`'s bands, beside `getColor` and
 * `getWidth`. Spread them into a `PathLayer` with the extension. */
export function bandProps<D>(extension: LayerExtension, stroke: (d: D) => LineStroke) {
	return {
		extensions: [extension],
		getBands: (d: D) => stroke(d).bands,
		getEdgeColor: (d: D) => stroke(d).edgeColor,
		getTrackColor: (d: D) => stroke(d).trackColor
	};
}

// `geometry.uv.x` runs from -1 to 1 across a path's stroke. The picking
// module's own filter runs after this one and replaces the colour while
// picking, so a line is picked across its whole stroke.
const INJECT = {
	'vs:#decl': `
		in vec2 instanceBands;
		in vec4 instanceEdgeColors;
		in vec4 instanceTrackColors;
		out vec2 tgBands;
		out vec4 tgEdge;
		out vec4 tgTrack;
		out float tgFill;
	`,
	'vs:#main-end': `
		tgBands = instanceBands;
		tgEdge = vec4(instanceEdgeColors.rgb, instanceEdgeColors.a * layer.opacity);
		tgTrack = vec4(instanceTrackColors.rgb, instanceTrackColors.a * layer.opacity);
		tgFill = vColor.a;
	`,
	'fs:#decl': `
		in vec2 tgBands;
		in vec4 tgEdge;
		in vec4 tgTrack;
		in float tgFill;
	`,
	'fs:DECKGL_FILTER_COLOR': `
		float tgAcross = abs(geometry.uv.x);
		// Each boundary is smoothed over about a pixel.
		float tgSoft = max(0.7 * fwidth(tgAcross), 1e-5);
		// What the layer's own antialiasing left of the fill's opacity.
		float tgCover = tgFill > 0.0 ? color.a / tgFill : 1.0;
		vec4 tgColor = vec4(color.rgb, tgFill);
		if (tgBands.x < 0.9999) {
			tgColor = mix(tgColor, tgEdge, smoothstep(tgBands.x - tgSoft, tgBands.x + tgSoft, tgAcross));
		}
		if (tgBands.y < 0.9999) {
			tgColor = mix(tgColor, tgTrack, smoothstep(tgBands.y - tgSoft, tgBands.y + tgSoft, tgAcross));
		}
		color = vec4(tgColor.rgb, tgColor.a * tgCover);
	`
};

/** The extension that draws a `PathLayer`'s bands. It takes deck's
 * `LayerExtension` class, which the map loads lazily. */
export function createBandsExtension(Base: typeof LayerExtension): LayerExtension {
	class LineBandsExtension extends Base {
		static extensionName = 'LineBandsExtension';
		static defaultProps = {
			getBands: { type: 'accessor', value: [1, 1] },
			getEdgeColor: { type: 'accessor', value: NONE },
			getTrackColor: { type: 'accessor', value: NONE }
		};
		getShaders() {
			return { inject: INJECT };
		}
		initializeState(this: Layer) {
			this.getAttributeManager()?.addInstanced({
				instanceBands: { size: 2, accessor: 'getBands', defaultValue: [1, 1] },
				instanceEdgeColors: {
					size: 4,
					type: 'unorm8',
					accessor: 'getEdgeColor',
					defaultValue: NONE
				},
				instanceTrackColors: {
					size: 4,
					type: 'unorm8',
					accessor: 'getTrackColor',
					defaultValue: NONE
				}
			});
		}
	}
	return new LineBandsExtension();
}
