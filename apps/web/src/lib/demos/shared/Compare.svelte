<script lang="ts">
	import type { Cooling, CoolingChoice } from './datacenter.js';
	import { money, mw, whole } from './numbers.js';
	import type { Outcome } from './scenario.svelte.js';

	/** The cooling choices side by side on electricity, water and cost, each measure on its
	 * own scale from zero, the chosen one marked. */
	let {
		choices,
		outcomes,
		chosen
	}: { choices: readonly CoolingChoice[]; outcomes: readonly Outcome[]; chosen: Cooling } =
		$props();

	const cost = (o: Outcome) => o.costPerDay ?? (o.unserved ? null : o.previous);
	const measures = [
		{
			key: 'power',
			label: 'Electricity',
			unit: 'MW',
			value: (o: Outcome) => o.siteMw + o.plantMw,
			text: mw
		},
		{
			key: 'water',
			label: 'Water',
			unit: 'm³/day',
			value: (o: Outcome) => o.waterM3Day,
			text: whole
		},
		{
			key: 'cost',
			label: 'Cost',
			unit: '$/day',
			value: cost,
			text: (n: number | null) => money(n, true)
		}
	] as const;
	const max = $derived(measures.map((m) => Math.max(0, ...outcomes.map((o) => m.value(o) ?? 0))));
</script>

<table class="compare">
	<caption>Cooling choices compared</caption>
	<thead>
		<tr>
			<td></td>
			{#each measures as m (m.key)}
				<th scope="col">{m.label} <span class="unit">{m.unit}</span></th>
			{/each}
		</tr>
	</thead>
	<tbody>
		{#each choices as option (option.id)}
			{@const o = outcomes.find((x) => x.cooling === option.id)}
			<tr aria-current={option.id === chosen ? 'true' : undefined}>
				<th scope="row">{option.label}</th>
				{#each measures as m, i (m.key)}
					{@const v = o ? m.value(o) : null}
					{@const pending = m.key === 'cost' && o?.costPerDay === null && !o.unserved}
					<td class={m.key} class:pending>
						<span class="value">
							{#if o?.unserved && m.key === 'cost'}Not served{:else}{m.text(v)}{/if}
						</span>
						<span class="bar" style:--w={v != null && max[i] > 0 ? v / max[i] : 0}></span>
					</td>
				{/each}
			</tr>
		{/each}
	</tbody>
</table>

<style>
	.compare {
		--power: #a87400;
		--water: #007a99;
		width: 100%;
		border-collapse: collapse;
		table-layout: fixed;
		font-size: var(--fs-label);
	}
	:global([data-theme='dark']) .compare {
		--power: #f2c14e;
		--water: #5ed6f0;
	}
	caption {
		position: absolute;
		width: 1px;
		height: 1px;
		overflow: hidden;
		clip-path: inset(50%);
	}
	thead td {
		width: 31%;
	}
	thead th {
		padding: 0 0 4px var(--space-sm);
		font-weight: 600;
		text-align: left;
		color: var(--text-secondary);
		vertical-align: bottom;
	}
	/* The unit on a line of its own, so three headings fit a narrow panel. */
	.unit {
		display: block;
		font-weight: 400;
		white-space: nowrap;
	}
	tbody tr {
		border-top: 1px solid var(--line);
	}
	tbody th {
		padding: 6px var(--space-xs) 6px 0;
		font-weight: 500;
		text-align: left;
		color: var(--text-primary);
		line-height: var(--lh-tight);
	}
	tbody tr[aria-current='true'] {
		background: var(--accent-soft);
	}
	tbody tr[aria-current='true'] th {
		box-shadow: inset 3px 0 0 var(--accent);
		padding-left: var(--space-sm);
		font-weight: 600;
	}
	td {
		padding: 6px 0 6px var(--space-sm);
		vertical-align: middle;
	}
	.value {
		display: block;
		color: var(--text-primary);
		font-variant-numeric: tabular-nums;
		white-space: nowrap;
	}
	.pending .value {
		color: var(--text-tertiary);
	}
	.bar {
		display: block;
		height: 6px;
		margin-top: 3px;
		width: calc(var(--w) * 100%);
		min-width: 0;
		border-radius: 0 3px 3px 0;
		background: var(--text-secondary);
		transition: width var(--dur-slow) var(--ease-out);
	}
	.power .bar {
		background: var(--power);
	}
	.water .bar {
		background: var(--water);
	}
	.pending .bar {
		opacity: 0.4;
	}
	@media (prefers-reduced-motion: reduce) {
		.bar {
			transition: none;
		}
	}
</style>
