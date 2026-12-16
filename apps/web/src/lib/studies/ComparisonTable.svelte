<script lang="ts">
	import type { ComparisonPage, ComparisonRow, ScenarioMetrics } from '@tellegen/svelte/webmcp';
	import {
		changeText,
		readout,
		metricKeys,
		resultStatus,
		type Service,
		type RankBy
	} from './comparison-format.js';

	let {
		page,
		service,
		rank,
		first = $bindable(),
		second = $bindable()
	}: {
		page: ComparisonPage;
		service: Service;
		rank: RankBy;
		first: ComparisonRow | null;
		second: ComparisonRow | null;
	} = $props();
	const left = $derived(first ?? page.rows.find((r) => r.id !== second?.id));
	const right = $derived(second ?? page.rows.find((r) => r.id !== left?.id));
	const columns = $derived([left, right].filter((r): r is ComparisonRow => !!r));
	const options = $derived([
		...page.rows,
		...columns.filter((r) => !page.rows.some((candidate) => r.id === candidate.id))
	]);
	function choose(index: number, id: string) {
		const row = options.find((r) => r.id === id)!;
		if (index === 0) {
			second = row.id === right?.id ? (left ?? null) : (right ?? null);
			first = row;
		} else {
			first = row.id === left?.id ? (right ?? null) : (left ?? null);
			second = row;
		}
	}
	const labels = {
		generation_cost_per_hour: 'Generation cost',
		max_loading: 'Peak line loading',
		min_voltage: 'Lowest voltage',
		lmp_stddev: 'LMP standard deviation'
	};
	type Metric = keyof typeof labels;
	const featured = $derived(metricKeys[rank]);
	const metrics = $derived([
		featured,
		...(Object.keys(labels) as Metric[]).filter(
			(k) =>
				k !== featured &&
				(page.baseline?.[k] != null || columns.some((r) => r.metrics?.[k] != null))
		)
	]);
</script>

{#snippet conditions(m: ScenarioMetrics)}
	{#if !m.fully_served}<span class="warning">Demand unserved</span>{/if}
	{#if m.max_loading != null && m.max_loading > 1}<span class="warning">Over rating</span>{/if}
	{#if m.solver_termination === 'AlmostSolved'}<span class="warning">Reduced accuracy</span>{/if}
{/snippet}

<table aria-label="Alternatives against baseline">
	<thead>
		<tr>
			<th scope="col">Measure</th>
			<th scope="col">Baseline</th>
			{#each columns as row, index (index ? 'second' : 'first')}
				<th scope="col">
					{#if options.length > 1}
						<select
							aria-label={index ? 'Second alternative' : 'First alternative'}
							value={row.id}
							onchange={(event) => choose(index, event.currentTarget.value)}
						>
							{#each options as option (option.id)}<option value={option.id}>
									{option.id}
								</option>{/each}
						</select>
						{#if row.id.length > 12}<small>{row.id}</small>{/if}
					{:else}{row.id}{/if}
				</th>
			{/each}
		</tr>
	</thead>
	<tbody>
		<tr>
			<th scope="row">Change</th>
			<td>None</td>
			{#each columns as row (row.id)}<td>
					{changeText(service, page.id, row.id, page.formulation) || 'None'}
				</td>{/each}
		</tr>
		<tr>
			<th scope="row">Result</th>
			<td>
				{#if page.baseline}
					{#if page.baseline.fully_served}Served{/if}
					{@render conditions(page.baseline)}
				{:else}—{/if}
			</td>
			{#each columns as row (row.id)}
				<td>
					{#if !row.metrics || row.metrics.fully_served}
						<span class={{ warning: !row.eligible }}>{resultStatus(row)}</span>
					{/if}
					{#if row.metrics}{@render conditions(row.metrics)}{/if}
				</td>
			{/each}
		</tr>
		{#each metrics as key (key)}
			{@const scale = key === 'max_loading' ? 100 : 1}
			{@const baseline = page.baseline?.[key]}
			<tr class={{ primary: key === featured }}>
				<th scope="row">
					{labels[key]}<small>{key === 'max_loading' ? '%' : page.units[key]}</small>
				</th>
				<td>{baseline == null ? '—' : readout(baseline * scale, key === 'min_voltage')}</td>
				{#each columns as row (row.id)}
					{@const value = row.metrics?.[key]}
					<td>
						{value == null ? '—' : readout(value * scale, key === 'min_voltage')}
						{#if baseline != null && value != null}
							<small>
								{readout((value - baseline) * scale, key === 'min_voltage', true)}{key ===
								'max_loading'
									? ' pp'
									: ''}
							</small>
						{/if}
					</td>
				{/each}
			</tr>
		{/each}
	</tbody>
</table>
<p>
	Changes from baseline appear below each value.{metrics.includes('max_loading')
		? ' Loading changes are in percentage points (pp).'
		: ''}
</p>

<style>
	table {
		width: 100%;
		table-layout: fixed;
		border-collapse: collapse;
		font-variant-numeric: tabular-nums;
	}
	td,
	th {
		padding: 7px 8px;
		text-align: right;
		vertical-align: top;
		border-bottom: 1px solid var(--line);
	}
	th {
		font-weight: 600;
	}
	th:first-child {
		text-align: left;
	}
	thead th {
		vertical-align: middle;
	}
	select {
		width: 100%;
		min-width: 0;
		text-overflow: ellipsis;
	}
	small,
	.warning {
		display: block;
	}
	small,
	p {
		font-size: 12px;
		font-weight: 400;
		color: var(--text-secondary);
	}
	p {
		margin: 0;
	}
	.warning {
		color: var(--text-warning);
		font-weight: 600;
	}
	.primary {
		background: var(--accent-soft);
		font-weight: 600;
	}
	@container (max-width:490px) {
		td,
		th {
			padding: 6px 3px;
			font-size: 12px;
		}
		select {
			font-size: 12px;
			padding-left: 3px;
			padding-right: 17px;
			background-position:
				right 8px center,
				right 4px center;
		}
	}
</style>
