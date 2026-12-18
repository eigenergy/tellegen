<script lang="ts">
	import { CHANNEL_MAX, channelWidth } from '../channels.js';
	import { getUiConfig } from '../context.svelte.js';
	import { LOADING_TOLERANCE } from '../diagram/transmission-results.js';
	import { diagramStroke, type BranchMark } from '../network-marks.js';
	import { lineStroke } from '../line-stroke.js';

	// A short piece of a line, drawn by the same stroke the map draws it with
	// (line-stroke.ts): the track for its rating, the fill for its loading and,
	// with `after`, the ink of a change. It sits beside a number and never
	// stands in for one.
	let {
		rating,
		loading = 0,
		after = null,
		mark,
		markScale,
		diagram = false,
		out = false
	}: {
		/** The line's rating in MW or MVA. Without one the sample has no track. */
		rating?: number | null;
		/** Solved loading as a fraction of the rating. */
		loading?: number;
		/** Loading after a change, when the sample shows one. */
		after?: number | null;
		/** The same mark and scale as on the map, for a study reading. */
		mark?: BranchMark;
		markScale?: number;
		/** Out of service: an empty channel. */
		out?: boolean;
		/** Use the pen of the single-line diagram. */
		diagram?: boolean;
	} = $props();

	const theme = $derived(getUiConfig().theme === 'dark' ? 'dark' : 'light');
	const rated = $derived(rating != null && rating > 0 ? rating : 0);
	const sample = $derived(
		mark ??
			(after === null
				? undefined
				: {
						change: (after - loading) * rated,
						state: after > 1 + LOADING_TOLERANCE ? ('over' as const) : undefined
					})
	);
	const scale = $derived(markScale ?? Math.abs(((after ?? loading) - loading) * rated));
	const pen = $derived(diagramStroke(theme, out ? { change: 0, state: 'out' } : sample, scale));
	const stroke = $derived(
		lineStroke(
			{ status: 1 },
			{ theme, scale: 1, loading, rating: rated, mark: sample, markScale: scale }
		)
	);
	const rgba = (c: readonly number[]) => `rgb(${c[0]} ${c[1]} ${c[2]} / ${c[3] / 255})`;
</script>

<span class={['sample', { out }]} style:height="{CHANNEL_MAX + 4}px" aria-hidden="true">
	{#if diagram}
		<i
			style:height="{pen.width}px"
			style:color={rgba(pen.color)}
			style:background={pen.out
				? 'repeating-linear-gradient(90deg,currentColor 0 4px,transparent 4px 7px)'
				: 'currentColor'}
		></i>
	{:else if out}
		<i class="track" style:height="{channelWidth(rating) || 4}px"></i>
	{:else}
		<i style:height="{stroke.width}px" style:background={rgba(stroke.trackColor)}></i>
		<i style:height="{stroke.bands[1] * stroke.width}px" style:background={rgba(stroke.edgeColor)}
		></i>
		<i style:height="{stroke.bands[0] * stroke.width}px" style:background={rgba(stroke.color)}></i>
	{/if}
</span>

<style>
	.sample {
		position: relative;
		display: inline-block;
		flex: none;
		width: 22px;
		vertical-align: middle;
	}
	i {
		position: absolute;
		inset: 50% 0 auto;
		transform: translateY(-50%);
		border-radius: 999px;
	}
	.out .track {
		box-shadow: inset 0 0 0 1.5px var(--ink);
	}
</style>
