<script lang="ts">
	import { sensFlatColor } from '../colors.js';
	import { getAppState, getController } from '../context.svelte.js';
	import { resultPendingOrFailed } from '../controller/case-revision.js';
	import PriceChangeScale from './PriceChangeScale.svelte';
	import { demandText, displayFmt, lineName, priceText, readable, signedSmall } from '../format.js';
	import { dispatchByBus } from '../diagram/transmission-inspection.js';
	import LineReading from './LineReading.svelte';

	let { onframe }: { onframe?: () => void } = $props();

	const app = getAppState();
	const ctrl = getController();

	// Branch mode: the selection is a line and the column is price/rating; the
	// legend and preview pipeline are identical (both columns are bus-keyed).
	const branchMode = $derived(app.selectedBranch !== null);
	const change = $derived(ctrl.priceResponse);

	// A contingency a panel is inspecting. Price, generation and sensitivities
	// belong to the live solution, so none of them is shown beside it.
	const point = $derived(ctrl.inspectedPoint);

	/** The selection's own numbers from the solved case, as labelled values. */
	const values = $derived.by(() => {
		const c = ctrl.activeSolvable;
		const solution = c && !resultPendingOrFailed(c) ? c.solution : null;
		if (branchMode) return [];
		const bus = ctrl.selectedBusData;
		if (point) {
			const reading = point.voltages?.get(app.selectedBus!);
			return [
				['Operating point', point.point!],
				...(reading
					? [
							['Voltage', readable(reading.vm, 'pu').text],
							['Angle', readable(reading.va_deg, '°').text]
						]
					: [])
			] as const;
		}
		const price = solution?.prices.find((p) => p.bus === app.selectedBus)?.value;
		const generation = solution
			? dispatchByBus(solution.dispatch).get(app.selectedBus!)
			: undefined;
		const display = solution ? ctrl.activeDisplay : null;
		const extra =
			display?.mode === 'angle' || display?.mode === 'voltage'
				? display.values.find((v) => v.bus === app.selectedBus)?.value
				: undefined;
		return [
			...(display && extra != null && Number.isFinite(extra)
				? [[display.copy, displayFmt(display.mode, extra) + ' ' + display.unit] as const]
				: []),
			['Price', price == null || !Number.isFinite(price) ? '—' : `${priceText(price)} $/MWh`],
			['Demand', bus ? demandText(bus.demand_mw, ctrl.committedDelta) : '—'],
			['Generation', readable(generation ?? (solution && bus ? 0 : null), 'MW').text]
		] as const;
	});

	// Name the selected line as BindingLines and the diagram do; fall back to the raw
	// branch id while the network loads.
	const title = $derived.by(() => {
		if (!branchMode) return `Bus ${app.selectedBus}`;
		const b = ctrl.selectedBranchData;
		return b ? lineName(b) : `Line ${app.selectedBranch}`;
	});
</script>

<div class="mode readout-head">
	<h3 tabindex="-1" data-selection-title class="readout-title" data-testid="sensitivity-title">
		{title}
	</h3>
	{#if !point && ctrl.previewing && (ctrl.activeSolvable?.solving || ctrl.selectedSensitivity)}
		<span class="dim small source">{ctrl.activeSolvable?.solving ? 'Solving…' : 'Estimate'}</span>
	{/if}
	{#if onframe}<button onclick={onframe}>Frame</button>{/if}
	<button onclick={ctrl.clearSelection} aria-keyshortcuts="Escape" title="Esc">Clear</button>
</div>

{#if branchMode}
	<LineReading />
{:else}
	{#if ctrl.selectedBusData?.name}<p class="bus-name">{ctrl.selectedBusData.name}</p>{/if}
	<dl class="values" aria-label="Selection values">
		{#each values as [label, value] (label)}
			<div>
				<dt>{label}</dt>
				<dd>{value}</dd>
			</div>
		{/each}
	</dl>
{/if}
<!-- The same change at every bus: one labelled value, not a colour bar. Its swatch is the one
     colour every bus on the map takes. -->
{#snippet uniform(value: number, units: string)}
	<dl class="values uniform" data-testid="uniform-shift">
		<div>
			<dt title="The same at every bus">
				{#if ctrl.activeDisplay?.mode === 'price'}<i
						class="swatch"
						aria-hidden="true"
						style:background="rgb({sensFlatColor({ mean: value }).slice(0, 3).join(' ')})"
					></i>{/if}Price change
			</dt>
			<dd>{signedSmall(value)} {units}</dd>
		</div>
	</dl>
{/snippet}
<div class="sensitivity-readout" data-testid="sensitivity-readout" aria-live="polite">
	{#if point}
		<!-- No price change to show at an inspected point. -->
	{:else if branchMode && ctrl.committedRating !== 0 && ctrl.activeSolvable?.failedCalculation && !ctrl.activeSolvable.solving}
		<p class="dim small">No solution for this change. Adjust or reset the rating.</p>
	{:else if !branchMode && ctrl.activeFormulation === 'dcopf' && !app.sensitivityLoading && !ctrl.activeSolvable?.solving && !ctrl.selectedSensitivity && !ctrl.sliderDisabled}
		<p class="dim small">
			{ctrl.activeSolvable?.failedCalculation
				? 'No solution for this change. Adjust or reset demand.'
				: 'No linear estimate. Set demand to solve.'}
		</p>
	{:else if change}
		{#if change.scale === null}
			{@render uniform(change.mean, change.unit)}
		{:else}
			<p class="legend-caption">Price change ({change.unit})</p>
			{#if ctrl.priceField}
				<PriceChangeScale {change} />
			{:else}
				<div class="legend-labels">
					<span>Min {signedSmall(change.min)}</span>
					<span>Max {signedSmall(change.max)}</span>
				</div>
			{/if}
		{/if}
	{:else if app.sensitivityLoading}
		<dl class="values uniform" aria-busy="true">
			<div>
				<dt>Price change</dt>
				<dd class="pending">&hellip;</dd>
			</div>
		</dl>
	{/if}
</div>

<style>
	.bus-name {
		margin: 0;
		font-size: var(--fs-label);
		overflow-wrap: anywhere;
	}
	.legend-caption {
		margin: var(--space-xs) 0 0;
		font-size: var(--fs-label);
		color: var(--text-secondary);
	}

	/* The title on the left and Clear on the right, on a phone too. */
	.readout-head {
		align-items: flex-start;
		justify-content: space-between;
		flex-wrap: nowrap;
	}

	.readout-title {
		flex: 1;
		min-width: 0;
		overflow-wrap: anywhere;
		margin: 0;
		font-size: var(--fs-body);
		font-weight: 600;
		line-height: var(--lh-snug);
		color: var(--ink);
	}

	/* .mode > button lives in the global .mode block in app.css, not here: scoping
	   it would raise its specificity above the global @media (max-width: 760px)
	   override and break the mobile layout. See the note by .mode in app.css. */

	.source {
		align-self: center;
		margin-left: auto;
	}
	.sensitivity-readout {
		margin-bottom: 4px;
	}
	.sensitivity-readout .small {
		margin: 0 0 8px;
	}
	.values {
		display: grid;
		gap: 2px;
		margin: 6px 0 8px;
		font-size: var(--fs-label);
	}
	.values.uniform {
		margin-top: 0;
	}
	.values div {
		display: flex;
		justify-content: space-between;
		gap: 12px;
	}
	.values dt {
		color: var(--text-secondary);
	}
	.swatch {
		display: inline-block;
		width: 9px;
		height: 9px;
		margin-right: 6px;
		border-radius: 50%;
		vertical-align: baseline;
	}
	.values dd {
		margin: 0;
		font-variant-numeric: tabular-nums;
	}
	.values dd.pending {
		color: var(--text-secondary);
	}
</style>
