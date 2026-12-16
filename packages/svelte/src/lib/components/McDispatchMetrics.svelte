<script lang="ts">
	import type { McOpfReport } from '@tellegen/engine';
	import type { GraphInputs } from '../diagram/graph-inputs.js';
	import { compareViews } from '../diagram/dispatch-insights.js';
	import { quantity } from '../format.js';
	let { report, graph }: { report: McOpfReport; graph: GraphInputs } = $props();
	const comparison = $derived(compareViews(report, graph));
	const label = $derived(
		report.status === 'stopped' ? 'Stopped' : report.status === 'linear_estimate' ? 'Linear' : 'IVR'
	);
</script>

<details open>
	<summary>Compare operating points</summary>
	<div class="scroll">
		<table aria-label="Operating point comparison">
			<thead>
				<tr>
					<th scope="col">Quantity</th>
					{#each comparison.points as p (p.view)}
						<th scope="col">
							{p.view === 'baseline' ? 'Baseline' : p.view === 'checked' ? 'AC check' : label}
						</th>
					{/each}
				</tr>
			</thead>
			<tbody>
				<tr>
					<th scope="row">Source kW</th>
					{#each comparison.points as p (p.view)}<td>
							{quantity(p.source, '', { figures: 6 })}
						</td>{/each}
				</tr>
				<tr>
					<th scope="row">Line losses W</th>
					{#each comparison.points as p (p.view)}<td>{quantity(p.losses, '')}</td>{/each}
				</tr>
				<tr>
					<th scope="row">Drawing violations</th>
					{#each comparison.points as p (p.view)}<td>{p.violations ?? '—'}</td>{/each}
				</tr>
				{#each comparison.zones as zone (zone)}
					<tr>
						<th scope="row">{zone} V</th>
						{#each comparison.points as p (p.view)}
							{@const range = p.range.find((v) => v.zone === zone)}
							<td>
								{#if range}{quantity(range.min.volts, '', { figures: 5 })}–{quantity(
										range.max.volts,
										'',
										{ figures: 5 }
									)}{:else}—{/if}
							</td>
						{/each}
					</tr>
				{/each}
				<tr>
					<th scope="row">Peak loading</th>
					{#each comparison.points as p (p.view)}<td>{quantity(p.peak, '%')}</td>{/each}
				</tr>
				<tr>
					<th scope="row">Peak unbalance</th>
					{#each comparison.points as p (p.view)}
						<td>
							{#if p.unbalance}{quantity(p.unbalance.percent, '%')}
								<span>{p.unbalance.definition}</span>{:else}—{/if}
						</td>
					{/each}
				</tr>
			</tbody>
		</table>
	</div>
	<p>
		Drawing counts include one violation per bus or overloaded branch with usable limits. Dashes
		mark missing measures. Compare voltages with the same reference and unbalance definition.
	</p>
</details>

<style>
	summary {
		font-weight: 550;
		cursor: pointer;
		padding-block: 8px;
	}
	.scroll {
		overflow-x: auto;
	}
	table {
		border-collapse: collapse;
		width: 100%;
		font-size: 12px;
		font-variant-numeric: tabular-nums;
	}
	td,
	th {
		text-align: right;
		border-bottom: 1px solid var(--line);
		padding: 5px 4px;
	}
	th {
		font-weight: 500;
	}
	th:first-child {
		text-align: left;
	}
	td span {
		display: block;
	}
	p {
		margin-block: 8px;
		font-size: 12px;
		color: var(--text-secondary);
	}
</style>
