<script lang="ts">
	import { getController, getUiConfig } from '../context.svelte.js';
	import { DEMAND_NONE, demandStepColor, demandSteps } from '../colors.js';
	import { displayFmt, priceText } from '../format.js';

	/** The key to the active bus colours: a title, then the ramp and its two ends, or
	 * for demand its steps with the round numbers between them. `compact` is the
	 * smaller key that sits on the map rather than in a panel. */
	let { compact = false }: { compact?: boolean } = $props();

	const ctrl = getController();
	const config = getUiConfig();
	const display = $derived(ctrl.activeDisplay);
	const stats = $derived(ctrl.displayStats);
	const unit = $derived(display?.unit ? ` (${display.unit})` : '');
	const title = $derived(display ? `${compact ? display.label : display.copy}${unit}` : '');
	// Report the measured extremes separately from the colour bar's
	// percentile limits and minimum span.
	const prices = $derived.by(() => {
		if (display?.mode !== 'price') return;
		let lo = Infinity,
			hi = -Infinity,
			count = 0;
		for (const { value } of display.values) {
			if (!Number.isFinite(value)) continue;
			count++;
			lo = Math.min(lo, value);
			hi = Math.max(hi, value);
		}
		const total = ctrl.activeSolvable?.network?.buses.length ?? 0;
		if (!count) return;
		const low = priceText(lo),
			high = priceText(hi);
		return { count, total, range: low === high ? low : low + ' – ' + high };
	});
	const theme = $derived(config.theme === 'dark' ? 'dark' : 'light');
	/** Demand steps: each edge and the colour of the step that starts there. */
	const steps = $derived.by(() => {
		if (display?.mode !== 'demand') return null;
		const edges = demandSteps(display.values.map((v) => v.value));
		const below = edges.length ? edges[0] / 2 : 1;
		return {
			edges,
			colors: [below, ...edges].map((v) => demandStepColor(v, edges, theme))
		};
	});
	const css = (c: readonly number[]) => `rgb(${c[0]} ${c[1]} ${c[2]})`;
	const round = new Intl.NumberFormat('en-US', { maximumFractionDigits: 1 });
</script>

{#if display && stats}
	<div class={['bus-color-legend', { compact }]}>
		<p class="legend-title">
			{title}{#if prices && (stats.uniform === null || prices.count !== prices.total)}
				<strong class="observed">{prices.range}</strong>{/if}
		</p>
		{#if prices && prices.count !== prices.total}
			<p class="coverage">
				{prices.count}{prices.total ? ' of ' + prices.total : ''} buses with prices
			</p>
		{/if}
		{#if steps && stats.uniform === null}
			<div class="steps" style:--count={steps.colors.length}>
				<span class="step none" style:background={css(DEMAND_NONE[theme])}></span>
				{#each steps.colors as color, i (i)}
					<span class="step" style:background={css(color)}></span>
				{/each}
				<span class="label none">0</span>
				{#each steps.edges as edge, i (edge)}
					<span class={['label', { alternate: i % 2 === 0 }]} style:grid-column={i + 3}>
						{round.format(edge)}
					</span>
				{/each}
			</div>
		{:else if prices && stats.uniform !== null && prices.count === prices.total}
			<div class="legend-labels"><span>{prices.range} at every bus</span></div>
		{:else}
			<div class="legend" style:background={display.gradient}></div>
			<div class="legend-labels">
				{#if stats.uniform !== null && !prices}
					<span>{displayFmt(display.mode, stats.uniform)}{unit} at every bus</span>
				{:else}
					<span>{stats.lo.clamped ? '≤' : ''}{displayFmt(display.mode, stats.lo.value)}</span>
					{#if prices}<span>Color scale</span>{/if}
					<span>{stats.hi.clamped ? '≥' : ''}{displayFmt(display.mode, stats.hi.value)}</span>
				{/if}
			</div>
		{/if}
	</div>
{/if}

<style>
	.observed {
		font-size: var(--fs-label);
		font-weight: 600;
		font-variant-numeric: tabular-nums;
	}
	.coverage {
		margin: 0;
		color: var(--text-secondary);
		font-size: var(--fs-label);
	}
	.legend-title {
		display: flex;
		align-items: baseline;
		flex-wrap: wrap;
		justify-content: space-between;
		gap: var(--space-xs);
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
	/* The no-demand swatch, then one per step; each number sits under the edge
	   where its step begins. */
	.steps {
		display: grid;
		grid-template-columns: 0.7fr repeat(var(--count), 1fr);
		column-gap: 2px;
		row-gap: 2px;
		margin-top: 6px;
		font-size: var(--fs-label);
		font-variant-numeric: tabular-nums;
		color: var(--text-secondary);
	}
	.compact .steps {
		margin-top: 4px;
	}
	.step {
		grid-row: 1;
		height: 10px;
		border-radius: 2px;
	}
	.label {
		grid-row: 2;
		justify-self: start;
		transform: translateX(-50%);
		white-space: nowrap;
	}
	/* A narrow key keeps every other number, so none run together. */
	.bus-color-legend {
		container-type: inline-size;
	}
	@container (max-width: 150px) {
		.label.alternate {
			visibility: hidden;
		}
	}
	.label.none {
		grid-column: 1;
		justify-self: center;
		transform: none;
	}
</style>
