<script lang="ts">
	import { getController } from '../context.svelte.js';
	import { displayFmt } from '../format.js';

	/** The key to the active bus colours: a title, the ramp and its two ends.
	 * `compact` names the variable alone and writes the unit on each end, for a
	 * key that sits on the map rather than in a panel. */
	let { compact = false }: { compact?: boolean } = $props();

	const ctrl = getController();
	const display = $derived(ctrl.activeDisplay);
	const stats = $derived(ctrl.displayStats);
	const unit = $derived(display?.unit ? ` ${display.unit}` : '');
	const title = $derived(
		!display
			? ''
			: compact
				? display.label
				: `${display.copy}${display.unit ? ` (${display.unit})` : ''}`
	);
	const end = (value: number) =>
		`${display ? displayFmt(display.mode, value) : ''}${compact ? unit : ''}`;
</script>

{#if display && stats}
	<div class={['bus-color-legend', { compact }]}>
		<p class="legend-title">{title}</p>
		<div class="legend" style:background={display.gradient}></div>
		<div class="legend-labels">
			{#if stats.uniform !== null}
				<span>{displayFmt(display.mode, stats.uniform)}{unit} at every bus</span>
			{:else}
				<span>{stats.lo.clamped ? '≤' : ''}{end(stats.lo.value)}</span>
				<span>{stats.hi.clamped ? '≥' : ''}{end(stats.hi.value)}</span>
			{/if}
		</div>
	</div>
{/if}

<style>
	.legend-title {
		margin: 10px 0 0;
		font-size: 12px;
		font-weight: 600;
		color: var(--ink);
	}
	.compact .legend-title {
		margin: 0;
	}
	.compact .legend {
		margin-top: 4px;
	}
	.compact .legend-labels {
		margin-top: 2px;
		font-variant-numeric: tabular-nums;
	}
</style>
