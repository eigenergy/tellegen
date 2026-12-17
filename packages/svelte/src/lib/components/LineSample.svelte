<script lang="ts">
	import { CHANNEL_MAX, channelWidth, fillWidth } from '../channels.js';
	import { branchColor } from '../colors.js';
	import { getUiConfig } from '../context.svelte.js';
	import { markInk } from '../network-marks.js';

	// A short piece of a line as the map draws it (channels.ts): the track for
	// its rating, the fill for its loading and, with `after`, the ink of a
	// change. It sits beside a number and never stands in for one.
	let {
		rating,
		loading = 0,
		after = null,
		out = false
	}: {
		/** The line's rating in MW or MVA. Without one the sample has no track. */
		rating?: number | null;
		/** Solved loading as a fraction of the rating. */
		loading?: number;
		/** Loading after a change, when the sample shows one. */
		after?: number | null;
		/** Out of service: an empty channel. */
		out?: boolean;
	} = $props();

	const theme = $derived(getUiConfig().theme === 'dark' ? 'dark' : 'light');
	const channel = $derived(channelWidth(rating) || 4);
	const changed = $derived(after !== null && Math.abs(after - loading) * channel >= 0.25);
	const fill = $derived(fillWidth(channel, changed ? Math.min(loading, after!) : loading));
	const edge = $derived(changed ? fillWidth(channel, Math.max(loading, after!)) : 0);
	const tone = $derived(
		!changed ? null : after! > 1 + 1e-6 ? 'over' : after! > loading ? 'more' : 'less'
	);
	const rgb = (c: readonly number[]) => `rgb(${c.slice(0, 3).join(' ')})`;
</script>

<span class={['sample', { out }]} style:height="{CHANNEL_MAX + 4}px" aria-hidden="true">
	{#if rating || out}<i class="track" style:height="{channel}px"></i>{/if}
	{#if !out}
		{#if tone}<i style:height="{edge}px" style:background={markInk(theme, tone)}></i>{/if}
		<i style:height="{fill}px" style:background={rgb(branchColor(loading, true))}></i>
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
	.track {
		background: color-mix(in srgb, var(--ink) 20%, transparent);
	}
	.out .track {
		background: none;
		box-shadow: inset 0 0 0 1.5px var(--ink);
	}
</style>
