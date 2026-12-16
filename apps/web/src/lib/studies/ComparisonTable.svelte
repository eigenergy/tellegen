<script lang="ts">
	import type { ComparisonPage, ComparisonRow, ScenarioMetrics } from '@tellegen/svelte/webmcp';
	import {
		changeText,
		loadingStatus,
		loadingChange,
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

	const money = new Intl.NumberFormat('en', { minimumFractionDigits: 2, maximumFractionDigits: 2 });
	function valueText(n: number, key: Metric) {
		if (key === 'generation_cost_per_hour' && Number.isFinite(n) && (!n || Math.abs(n) >= 0.005))
			return money.format(n);
		return readout(n, key === 'min_voltage');
	}
	// Compare displayed costs only. Ranking always uses the unrounded scores.
	const contrast = $derived.by(() => {
		const [a, b] = columns;
		if (
			!a?.eligible ||
			!b?.eligible ||
			!a.metrics?.fully_served ||
			!b.metrics?.fully_served ||
			a.metrics.solver_termination === 'AlmostSolved' ||
			b.metrics.solver_termination === 'AlmostSolved'
		)
			return;
		const key = 'generation_cost_per_hour';
		const x = a.metrics[key],
			y = b.metrics[key],
			u = a.metrics.max_loading,
			v = b.metrics.max_loading;
		if (
			x == null ||
			y == null ||
			u == null ||
			v == null ||
			![x, y, u, v].every(Number.isFinite) ||
			valueText(x, key) !== valueText(y, key) ||
			Math.abs(u - v) < 0.01
		)
			return;
		return readout(Math.abs(u - v) * 100);
	});
</script>

{#snippet meter(load: number)}
	{#if Number.isFinite(load) && load >= 0}
		{@const state = loadingStatus(load)}
		<span
			class={['meter', { near: state === 'near', over: state === 'over' || state === 'at' }]}
			aria-hidden="true"
		>
			<i style:width={Math.min(load * 100, 100) + '%'}></i>
		</span>
	{/if}
{/snippet}

{#snippet conditions(m: ScenarioMetrics)}
	{#if !m.fully_served}<span class="warning">Demand unserved</span>{/if}
	{@const state = loadingStatus(m.max_loading)}
	{#if state}
		<span class={['warning', { over: state !== 'near' }]}>
			{state === 'over' ? 'Over rating' : state === 'at' ? 'At rating' : 'Near rating'}
		</span>
	{/if}
	{#if m.solver_termination === 'AlmostSolved'}<span class="warning">Reduced accuracy</span>{/if}
{/snippet}

<table aria-label="Alternatives against baseline">
	<thead>
		<tr>
			<th scope="col">Measure</th>
			<th scope="col">Baseline</th>
			{#each columns as row, index (index ? 'second' : 'first')}
				{@const name = service.description(page.id, row.id).siteName}
				<th scope="col">
					{#if name && name !== row.id}<span class="site">{name}</span>{/if}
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
				<td title={baseline == null ? undefined : String(baseline * scale)}>
					{baseline == null ? '—' : valueText(baseline * scale, key)}
					{#if key === 'max_loading' && baseline != null}{@render meter(baseline)}{/if}
				</td>
				{#each columns as row (row.id)}
					{@const value = row.metrics?.[key]}
					<td title={value == null ? undefined : String(value * scale)}>
						{value == null ? '—' : valueText(value * scale, key)}
						{#if key === 'max_loading' && value != null}{@render meter(value)}{/if}
						{#if baseline != null && value != null}
							<small
								title={key === 'max_loading' ? String((value - baseline) * 100) + ' pp' : undefined}
							>
								{key === 'max_loading'
									? loadingChange(value - baseline)
									: readout(value - baseline, key === 'min_voltage', true)}
							</small>
						{/if}
					</td>
				{/each}
			</tr>
		{/each}
	</tbody>
</table>
<p>
	{#if contrast}<strong>
			The displayed generation costs match. Peak loading differs by {contrast} percentage points.
		</strong>
	{/if}
	Changes below each value are relative to baseline.{metrics.includes('max_loading')
		? ' pp = percentage points.'
		: ''}
</p>

<style>
	.site {
		display: block;
		margin-bottom: 3px;
	}
	.meter {
		display: block;
		margin: 4px 0;
		height: 4px;
		background: var(--line);
		color: var(--ink);
	}
	.meter i {
		display: block;
		height: 100%;
		background: currentColor;
	}
	.meter.near {
		color: var(--text-warning);
	}
	.meter.over,
	.warning.over {
		color: var(--text-danger);
	}
	p strong {
		display: block;
		color: var(--ink);
		font-size: var(--fs-label);
		font-weight: 600;
	}

	table {
		width: 100%;
		table-layout: fixed;
		border-collapse: collapse;
		font-variant-numeric: tabular-nums;
	}
	td,
	th {
		padding: 5px 7px;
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
			padding: 5px 3px;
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
