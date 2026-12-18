<script lang="ts">
	import type { Controller } from '../controller.svelte.js';
	import { sensGradient } from '../colors.js';
	import { small } from '../format.js';

	let {
		change,
		compact = false
	}: {
		change: NonNullable<Controller['priceResponse']>;
		compact?: boolean;
	} = $props();
</script>

{#if change.scale != null}
	<div class={['legend', { compact }]} style:background={sensGradient}></div>
	<div class="legend-labels">
		<span>{change.clippedLow ? '≤' : ''}−{small(change.scale)}</span>
		<span>0</span>
		<span>{change.clippedHigh ? '≥' : ''}+{small(change.scale)}</span>
	</div>
{/if}

<style>
	.legend.compact {
		margin-top: 4px;
	}
	.legend-labels {
		display: grid;
		grid-template-columns: 1fr auto 1fr;
		font-variant-numeric: tabular-nums;
	}
	.legend-labels span:last-child {
		text-align: right;
	}
</style>
