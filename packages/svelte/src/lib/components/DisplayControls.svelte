<script lang="ts">
	import { getAppState, getController } from '../context.svelte.js';
	import { lineLoadingKey } from '../map-legend.js';
	import BusColorLegend from './BusColorLegend.svelte';
	import LineSample from './LineSample.svelte';

	let {
		flowDirections = false,
		linesOnly = false
	}: {
		flowDirections?: boolean;
		/** Leave out the bus colour switch and ramp: a selection's readout has
		 * recoloured the buses and has its own key. */
		linesOnly?: boolean;
	} = $props();
	const app = getAppState();
	const ctrl = getController();
	/** The single-line diagram replaces the map: these colours then apply only to its Map display
	 * view, and the diagram carries its own key. */
	const diagramOpen = $derived(!!ctrl.singleLineShown);
	/** The loading each key sample draws at, on a line of one rating. */
	const SAMPLE_RATING = 250;
	const SAMPLE_LOADING = { normal: 0.4, 'near-limit': 0.93, 'at-limit': 1 } as const;
	/** The map's line colours, in the same three steps as the diagram's Limits key. */
	const LINE_KEY = $derived(lineLoadingKey(ctrl.activeFormulation));
	/** The last calculation failed: the status line above already says so. */
	const failed = $derived.by(() => {
		const c = ctrl.activeSolvable;
		return (
			!!c && !c.solving && (!!c.failedCalculation || (c.solveBackend != null && c.solveMs == null))
		);
	});
</script>

{#if linesOnly}
	<!-- The selection's readout keys the bus colours. -->
{:else if ctrl.displayOptions.length > 0 || app.sensitivityLoading}
	<div class="mode display-mode">
		{#if ctrl.displayOptions.length > 0}
			<div class="segment" aria-label="Bus color variable">
				{#each ctrl.displayOptions as option (option.mode)}
					<button
						type="button"
						class={{ active: app.displayMode === option.mode }}
						aria-pressed={app.displayMode === option.mode}
						onclick={() => (app.displayMode = option.mode)}
					>
						{option.label}
					</button>
				{/each}
			</div>
		{/if}
		{#if app.sensitivityLoading}
			<span class="dim blink">Loading&hellip;</span>
		{/if}
	</div>
{/if}
{#if diagramOpen}
	<!-- The diagram carries its own key. -->
{:else if ctrl.activeDisplay && ctrl.displayStats}
	{#if !linesOnly}<BusColorLegend />{/if}
	<p class={['legend-title', { first: linesOnly }]}>
		Lines{#if flowDirections}<span>Arrows show MW direction</span>{/if}
	</p>
	<ul class="line-key" aria-label="Line colors">
		{#each LINE_KEY as item (item.key)}
			<li><LineSample rating={SAMPLE_RATING} loading={SAMPLE_LOADING[item.key]} />{item.label}</li>
		{/each}
	</ul>
	<p class="line-note">The track is a line&rsquo;s rating. The fill is its flow.</p>
{:else if ctrl.activeSolvable?.solving}
	<p class="dim small blink">Solving&hellip;</p>
{:else if !failed}
	<p class="dim small">No result</p>
{/if}

<style>
	.legend-title span {
		margin-left: var(--space-sm);
		color: var(--text-secondary);
		font-weight: 400;
	}
	.legend-title.first {
		margin-top: 0;
	}
	.legend-title {
		margin: 10px 0 0;
		font-size: 12px;
		font-weight: 600;
		color: var(--ink);
	}
	.line-key {
		display: flex;
		flex-wrap: wrap;
		gap: 4px 14px;
		margin: 4px 0 0;
		padding: 0;
		list-style: none;
		font-size: 12px;
		color: var(--text-secondary);
	}
	.line-key li {
		display: flex;
		align-items: center;
		gap: 6px;
	}
	.line-note {
		margin: 2px 0 0;
		font-size: 12px;
		line-height: var(--lh-snug);
		color: var(--text-secondary);
	}
</style>
