<script lang="ts">
	import LineReading from './LineReading.svelte';
	import { getController } from '../context.svelte.js';
	import { caseDeltas } from '../display.js';
	import { displayFmt, fmt, priceText, quantity, signed } from '../format.js';

	let { onframe }: { onframe?: () => void } = $props();
	const ctrl = getController();
	const saved = $derived(ctrl.app.studyView);
	const active = $derived(saved ? null : ctrl.activeSolvable);
	const bus = $derived(
		saved ? saved.network.buses.find((b) => b.id === ctrl.app.selectedBus) : ctrl.selectedBusData
	);
	const branch = $derived(
		saved
			? saved.network.branches.find((b) => b.id === ctrl.app.selectedBranch)
			: ctrl.selectedBranchData
	);
	const solution = $derived(ctrl.displayCase?.solution);
	const voltage = $derived.by(() => {
		const magnitude = solution?.vm?.find((v) => v.bus === bus?.id)?.value;
		if (magnitude != null) return magnitude;
		const w = solution?.w?.find((v) => v.bus === bus?.id)?.value;
		return w != null && w >= 0 ? Math.sqrt(w) : undefined;
	});
	const angle = $derived(solution?.va?.find((v) => v.bus === bus?.id)?.value);
	const lmp = $derived(saved?.solution?.lmp?.find((v) => v.bus === bus?.id)?.value);
	const baseDemand = $derived(bus ? saved?.baseDemandMw?.[String(bus.id)] : undefined);
	const demand = $derived.by(() => {
		// The saved bus already includes the applied change.
		if (saved && bus) return bus.demand_mw;
		if (!bus || !active) return null;
		const deltas = caseDeltas(active);
		return bus.demand_mw + (deltas[bus.uid ?? bus.id] ?? deltas[bus.id] ?? 0);
	});
</script>

{#if bus || branch}
	<section
		class="equipment"
		aria-label={saved ? 'Saved equipment results' : 'Power-flow equipment results'}
	>
		<div class="mode header">
			{#if bus}<h3 tabindex="-1" data-selection-title>
					Bus {bus.id}{#if bus.name}<span>{bus.name}</span>{/if}
				</h3>
			{:else if branch}<h3 tabindex="-1" data-selection-title>
					Line {branch.id}<span>Bus {branch.from} to bus {branch.to}</span>
				</h3>{/if}
			{#if onframe}<button onclick={onframe}>Frame</button>{/if}
			<button onclick={ctrl.clearSelection} aria-keyshortcuts="Escape" title="Esc">Clear</button>
		</div>
		{#if bus}
			<dl>
				{#if baseDemand != null}
					<div>
						<dt>Base demand</dt>
						<dd>{fmt.format(baseDemand)} MW</dd>
					</div>
				{/if}
				{#if demand !== null}<div>
						<dt>{saved ? 'Current demand' : 'Demand'}</dt>
						<dd>{fmt.format(demand)} MW</dd>
					</div>{/if}
				{#if baseDemand != null && demand !== null}
					<div>
						<dt>Change</dt>
						<dd>{signed(demand - baseDemand)} MW</dd>
					</div>
				{/if}
				{#if lmp != null}
					<div>
						<dt>Price</dt>
						<dd>{priceText(lmp)} $/MWh</dd>
					</div>
				{/if}
				{#if voltage != null}<div>
						<dt>Voltage</dt>
						<dd>{quantity(voltage, '', { decimals: 4 })} pu</dd>
					</div>{/if}
				{#if angle != null}<div>
						<dt>Voltage angle</dt>
						<dd>
							{saved
								? displayFmt('angle', angle) + ' rad'
								: quantity((angle * 180) / Math.PI, '°', { decimals: 2 })}
						</dd>
					</div>{/if}
			</dl>
		{:else if branch}<LineReading />
		{/if}
	</section>
{/if}

<style>
	.header {
		justify-content: space-between;
		align-items: flex-start;
		flex-wrap: nowrap;
	}
	.header h3 {
		overflow-wrap: anywhere;
	}
	.equipment:not(:first-child) {
		border-top: 1px solid var(--line);
		margin-top: var(--space-xl);
		padding-top: var(--space-xl);
	}
	h3 {
		margin: 0 0 var(--space-lg);
		font-size: var(--fs-heading);
		font-weight: 600;
	}
	h3 span {
		display: block;
		margin-top: var(--space-3xs);
		font-size: var(--fs-label);
		font-weight: 400;
		color: var(--text-secondary);
	}
	dl {
		margin: 0;
		display: grid;
		gap: var(--space-xs);
		font-size: var(--fs-data);
		line-height: var(--lh-normal);
	}
	dl > div {
		display: flex;
		justify-content: space-between;
		align-items: baseline;
		gap: var(--space-lg);
	}
	dt {
		color: var(--text-secondary);
	}
	dd {
		margin: 0;
		text-align: right;
		font-family: var(--font-mono);
		font-variant-numeric: tabular-nums;
	}
</style>
