<script lang="ts">
	import type { McOpfReport } from '@tellegen/engine';
	import type { DistributionOpf } from '../controller/mc-opf.svelte.js';
	import { dispatchLabel } from '../diagram/dispatch.js';
	import { getActionHandler } from '../context.svelte.js';
	import { quantity } from '../format.js';
	let { study, report }: { study: DistributionOpf; report: McOpfReport } = $props();
	const onAction = getActionHandler();
	const views = ['baseline', 'point', 'checked'] as const;
	const point = $derived(report[study.view]);
	const linear = $derived(report.calculation === 'mc_linear_opf');
	const analysis = $derived(report.analysis);
	const stop = $derived(report.status === 'stopped');
	const violations = $derived(
		analysis.network_limits.filter((l) => l.checked_violation).length +
			analysis.device_bounds.filter((l) => l.checked_violation).length
	);
	const RULES = {
		source_zone: 'fixed, source zone',
		above_low_voltage: 'fixed, above low voltage',
		no_isolating_transformer: 'fixed, no transformer',
		branch_ampacity: 'line ratings',
		transformer_rating: 'transformer rating',
		fallback: 'default'
	} as const;
	const weakZones = $derived(
		report.scaling_zones.filter(
			(zone) =>
				zone.buses.length > 1 &&
				(zone.power_rule === 'transformer_rating' || zone.power_rule === 'fallback')
		).length
	);
</script>

<section aria-label="Experimental dispatch result">
	<h3>{dispatchLabel(report, 'point')}</h3>
	{#if stop}
		<p role="status">
			<strong>Stopped at {report.stop_reason?.replaceAll('_', ' ') ?? 'solver limit'}.</strong>
			The last iterate can violate constraints. No AC check or marginal values are available.
		</p>
	{:else}
		<p>
			{report.objective === 'source_import' ? 'Source import' : 'Dispatch cost'}
			<strong>
				{quantity(report.objective_value, report.objective === 'source_import' ? 'kW' : '', {
					figures: 6
				})}
			</strong>, {report.point.iterations} iterations, maximum residual {report.max_residual.toExponential(
				2
			)}
		</p>
	{/if}
	{#if report.reference}<p>Linear reference: {report.reference.replaceAll('_', ' ')}</p>{/if}
	{#if report.start}<p>Nonlinear start: {report.start.replaceAll('_', ' ')}</p>{/if}
	{#if report.scaling_zones.length}
		<details>
			<summary>
				Numerical coordinates: {report.scaling_zones.length}
				{report.scaling_zones.length === 1 ? 'zone' : 'zones'}
			</summary>
			{#if weakZones}
				<p role="status">
					<strong>{weakZones} {weakZones === 1 ? 'zone has' : 'zones have'} no rated line.</strong>
					The power base there comes from a transformer rating or the default, and may not fit the currents.
					The model and its limits are not affected.
				</p>
			{/if}
			<table>
				<thead>
					<tr><th>Zone</th><th>Buses</th><th>Voltage base</th><th>Power base</th><th>From</th></tr>
				</thead>
				<tbody>
					{#each report.scaling_zones as zone (zone.buses[0])}
						<tr>
							<td>{zone.buses[0]}</td>
							<td>{zone.buses.length}</td>
							<td>{quantity(zone.voltage_base_v, 'V', { figures: 5 })}</td>
							<td>{quantity(zone.power_base_va / 1000, 'kVA', { figures: 4 })}</td>
							<td>{zone.power_rule ? RULES[zone.power_rule] : 'chosen'}</td>
						</tr>
					{/each}
				</tbody>
			</table>
		</details>
	{/if}

	{#if report.baseline_error}
		<p><strong>Baseline unavailable.</strong> {report.baseline_error.message}</p>
	{:else if report.baseline?.method === 'fixed_ivr'}
		<p>Baseline uses a fixed-dispatch IVR solve.</p>
	{/if}
	{#if report.check_error}
		<p><strong>AC check unavailable.</strong> {report.check_error.message}</p>
	{:else if report.checked}
		<div class="check">
			<strong>
				AC check: {report.checked.method === 'fixed_ivr' ? 'fixed IVR' : 'power flow'}
			</strong>
			<p>
				{violations} limit violations, <strong>{analysis.hidden_violations} hidden</strong>, {analysis.unchecked_limits}
				unchecked limits
			</p>
			<p>
				Maximum difference: {quantity(analysis.max_voltage_error_v, 'V')}, {quantity(
					analysis.max_current_error_a,
					'A'
				)}
			</p>
			{#if analysis.unmatched_terminals || analysis.unmatched_conductors}
				<p>
					{analysis.unmatched_terminals} terminals and {analysis.unmatched_conductors} conductors could
					not be compared.
				</p>
			{/if}
		</div>
	{/if}
	{#if linear && report.checked}
		<button
			class="refine"
			onclick={() => {
				onAction?.('analysis');
				void study.run(true);
			}}
		>
			Refine with nonlinear OPF
		</button>
	{/if}

	<div role="group" aria-label="Displayed operating point">
		{#each views as view (view)}
			{#if report[view]}
				<button aria-pressed={study.view === view} onclick={() => (study.view = view)}>
					{view === 'baseline'
						? 'Baseline'
						: view === 'checked'
							? 'AC check'
							: stop
								? 'Stopped iterate'
								: linear
									? 'Linear estimate'
									: 'Nonlinear solution'}
				</button>
			{/if}
		{/each}
	</div>
	{#if point}
		<p aria-live="polite">
			{dispatchLabel(report, study.view)}: {quantity(point.source_kw, 'kW', { figures: 6 })} source import,
			{point.line_losses_w === null
				? 'line losses unavailable'
				: `${quantity(point.line_losses_w, '', { figures: 5 })} W line losses`}
		</p>
	{/if}
</section>

<style>
	section {
		font-size: 13px;
		line-height: 1.5;
		overflow-wrap: anywhere;
		margin-block: 14px;
		scroll-margin-top: 12px;
	}
	h3,
	p {
		margin: 6px 0;
	}
	summary {
		cursor: pointer;
	}
	table {
		border-collapse: collapse;
		margin-block: 6px;
		font-variant-numeric: tabular-nums;
	}
	th,
	td {
		text-align: start;
		padding: 2px 12px 2px 0;
		font-weight: inherit;
	}
	th {
		color: var(--text-secondary);
	}
	.check {
		border-block-start: 1px solid var(--line);
		padding-block-start: 10px;
		margin-block: 12px;
	}
	div[role='group'] {
		display: flex;
		gap: 6px;
		flex-wrap: wrap;
		margin-top: 16px;
	}
	button {
		border: 1px solid var(--line);
		border-radius: var(--radius-control);
		padding: 7px 10px;
		cursor: pointer;
		color: var(--ink);
		font: inherit;
		background: transparent;
	}
	button[aria-pressed='true'] {
		background: var(--accent-fill);
		border-color: var(--accent-fill);
		color: var(--on-accent);
	}
	.refine {
		border-color: var(--accent-fill);
	}
</style>
