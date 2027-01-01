<script lang="ts">
	import { getController, getUiConfig } from '../context.svelte.js';
	import { MAP_PALETTE, scalarColor, sensFlatColor, type RGBA } from '../colors.js';
	import { demandKey } from '../map-legend.js';
	import { displayFmt, priceText, signedSmall } from '../format.js';
	import PriceChangeScale from './PriceChangeScale.svelte';

	/** Bus colours at the current operating point. Only a map that draws the
	 * selection's price response should opt in to its scale. */
	let { compact = false, showResponse = false }: { compact?: boolean; showResponse?: boolean } =
		$props();
	const ctrl = getController();
	const config = getUiConfig();
	const display = $derived(ctrl.activeDisplay);
	const stats = $derived(ctrl.displayStats);
	const theme = $derived(config.theme === 'dark' ? 'dark' : 'light');
	const total = $derived(ctrl.displayCase?.network?.buses.length ?? 0);
	const colors = $derived(
		display?.mode === 'demand'
			? demandKey(
					display.values.map((v) => v.value),
					theme
				)
			: null
	);
	const css = ([r, g, b, a]: RGBA) => 'rgb(' + r + ' ' + g + ' ' + b + ' / ' + a / 255 + ')';
	const round = new Intl.NumberFormat('en-US', {
		maximumSignificantDigits: 2,
		notation: 'compact'
	});

	// Preserve the observed price range separately from the trimmed and padded
	// colour scale, including when only part of the network has prices.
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
		if (!count) return;
		const low = priceText(lo),
			high = priceText(hi);
		return { count, range: low === high ? low : low + ' – ' + high };
	});

	const change = $derived(showResponse ? ctrl.priceField : null);
	const uniform = $derived.by(() => {
		if (!display || stats?.uniform == null || display.values.length !== total) return null;
		if (colors) return colors.colors.length === 2 ? colors.colors[stats.uniform > 0 ? 1 : 0] : null;
		if (prices) return MAP_PALETTE[theme].uniform ?? MAP_PALETTE[theme].grey;
		return scalarColor(
			display.mode,
			(stats.uniform - stats.lo.value) / (stats.hi.value - stats.lo.value),
			theme
		);
	});
</script>

{#if display && stats && !ctrl.inspectedPoint}
	<div class={['bus-color-legend', { compact }]}>
		{#if change}
			<div class="title">Price change ({change.unit})</div>
			{#if change.scale != null}
				<PriceChangeScale {change} {compact} />
			{:else}
				<div class="single">
					<i style:background={css(sensFlatColor(change))}></i>
					{signedSmall(change.mean)}
				</div>
			{/if}
		{:else if showResponse && display.mode === 'price' && ctrl.app.sensitivityLoading}
			<div class="title" aria-busy="true">Price change…</div>
		{:else}
			<div class="title">
				<span>{display.copy}{display.unit ? ' (' + display.unit + ')' : ''}</span>
				{#if prices && !uniform}<span class="observed" title="Observed prices">
						<span class="range-label">Range</span>{prices.range}
					</span>{/if}
			</div>
			{#if prices && prices.count !== total}
				<div class="coverage">{prices.count}{total ? ' of ' + total : ''} buses with prices</div>
			{/if}
			{#if uniform && stats.uniform !== null}
				<div class="single">
					<i style:background={css(uniform)}></i>
					{displayFmt(display.mode, stats.uniform)} at every bus
				</div>
			{:else if colors}
				<div class="steps" style:--count={colors.colors.length}>
					{#each colors.colors as color, i (i)}
						<span class={['step', { none: i === 0 }]} style:background={css(color)}></span>
					{/each}
					<span class="label">≤0</span>
					<span class="label">&gt;0</span>
					{#each colors.edges as edge (edge)}
						<span class="label" title={'≥' + edge + ' MW'}>≥{round.format(edge)}</span>
					{/each}
				</div>
			{:else}
				<div class="legend" style:background={display.gradient}></div>
				{@const low = displayFmt(display.mode, stats.lo.value)}
				{@const high = displayFmt(display.mode, stats.hi.value)}
				{@const middle = displayFmt(display.mode, (stats.lo.value + stats.hi.value) / 2)}
				<div class="legend-labels" role="group" aria-label="Color scale">
					<span>{stats.lo.clamped ? '≤' : ''}{low}</span>
					{#if middle !== low && middle !== high && Math.max(low.length, high.length, middle.length) <= 8}
						<span class="midpoint">{middle}</span>
					{/if}
					<span>{stats.hi.clamped ? '≥' : ''}{high}</span>
				</div>
			{/if}
		{/if}
	</div>
{/if}

<style>
	.bus-color-legend {
		container: bus / inline-size;
		color: var(--text-secondary);
		font-size: var(--fs-label);
		font-variant-numeric: tabular-nums;
		line-height: 1.25;
	}
	.title {
		margin-top: 10px;
		display: flex;
		flex-wrap: wrap;
		justify-content: space-between;
		column-gap: 6px;
		color: var(--ink);
		font-weight: 600;
	}
	.observed {
		display: inline-flex;
		gap: 0.4em;
		font-weight: 400;
	}
	.range-label {
		color: var(--text-secondary);
	}
	.compact .title {
		margin-top: 0;
	}
	.compact .legend,
	.steps {
		margin-top: 4px;
	}
	.compact .legend-labels {
		margin-top: 4px;
	}
	.single {
		display: flex;
		align-items: center;
		gap: 7px;
		margin-top: 5px;
	}
	.single i {
		flex: none;
		width: 12px;
		height: 12px;
		border-radius: 50%;
		box-shadow: inset 0 0 0 1px rgb(var(--ink-rgb) / 0.45);
	}
	.steps {
		display: grid;
		grid-template-columns: repeat(var(--count), minmax(0, 1fr));
		gap: 4px 1px;
	}
	.step {
		height: 8px;
	}
	/* No demand draws as an empty disc on the map; here, an empty box. */
	.step.none {
		box-shadow: inset 0 0 0 1px rgb(var(--ink-rgb) / 0.45);
	}
	.label {
		text-align: center;
		white-space: nowrap;
	}
	.legend-labels {
		display: grid;
		grid-template-columns: 1fr auto 1fr;
	}
	.legend-labels span:last-child {
		grid-column: 3;
		text-align: right;
	}
	@container bus (max-width: 225px) {
		.range-label {
			display: none;
		}
	}
	@container bus (max-width: 195px) {
		.midpoint {
			display: none;
		}
		.steps {
			row-gap: 0;
		}
		.label:nth-child(even) {
			margin-top: 12px;
		}
	}
</style>
