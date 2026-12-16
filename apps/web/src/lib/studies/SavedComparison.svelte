<script lang="ts">
	import { trackUsage } from '#lib/analytics/client.js';
	import { downloadText, errorText, getController } from '@tellegen/svelte';
	import type { ComparisonArchive } from '@tellegen/engine';
	import Metrics from './ScenarioMetrics.svelte';
	import ScenarioFailure from './ScenarioFailure.svelte';
	import { exportComparisonNetwork, type ComparisonRow } from '@tellegen/svelte/webmcp';
	let { archive, title }: { archive: ComparisonArchive; title: string } = $props();
	const ctrl = getController();
	const historyLabels: Record<string, string> = {
		started: 'Comparison started',
		complete: 'Comparison complete',
		cancelled: 'Comparison cancelled',
		failed: 'Comparison failed',
		applied: 'Scenario applied',
		undone: 'Application undone',
		diagnosed: 'Failure diagnosed'
	};
	const rows = $derived(
		archive.analysis.selected.filter(
			(row): row is ComparisonRow =>
				typeof row === 'object' &&
				row !== null &&
				'id' in row &&
				typeof row.id === 'string' &&
				'status' in row
		)
	);
	let exporting = $state(false);
	let error = $state('');
	async function exportRow(id: string) {
		trackUsage('feature.export');
		exporting = true;
		error = '';
		try {
			downloadText(
				await exportComparisonNetwork(archive, id, ctrl.acOpfWasmUrl),
				'scenario.pio.json',
				'application/json'
			);
		} catch (cause) {
			error = errorText(cause);
		} finally {
			exporting = false;
		}
	}
</script>

<h3>{title}</h3>
<p>{archive.analysis.case_id} · {archive.analysis.formulation.toUpperCase()}</p>
{#if error}<p role="alert">{error}</p>{/if}
{#each rows as row (row.id)}
	<article>
		<h4>{row.id}</h4>
		{#if row.metrics}
			<Metrics metrics={row.metrics} units={archive.analysis.units} {row} />
			<button disabled={exporting} onclick={() => void exportRow(row.id)}>Export network</button>
		{:else}<p>{row.error ?? row.status}</p>
			{#if row.failure}<ScenarioFailure failure={row.failure} code={row.code} />{/if}
		{/if}
	</article>
{/each}
<details>
	<summary>Analysis record</summary>
	{#if archive.analysis.history?.length}
		<ol aria-label="Analysis history">
			{#each archive.analysis.history as event, index (index)}
				<li>
					<time datetime={event.at}>{new Date(event.at).toLocaleString()}</time> · {historyLabels[
						event.action
					] ?? event.action}{event.scenario_id ? ` · ${event.scenario_id}` : ''}
				</li>
			{/each}
		</ol>
	{/if}
	<button
		onclick={() =>
			downloadText(
				JSON.stringify(archive.analysis, null, 2),
				'tellegen-comparison.json',
				'application/json'
			)}
	>
		Download comparison results
	</button>
</details>

<style>
	p,
	h3,
	h4 {
		margin: 0 0 6px;
	}
	article {
		padding: 10px 0;
		border-bottom: 1px solid var(--line);
	}
	details {
		margin-top: 10px;
	}
	summary,
	button {
		cursor: pointer;
	}
	button {
		padding: 4px 8px;
		color: var(--ink);
		background: var(--surface-control);
		border: 1px solid var(--line);
		border-radius: var(--radius-control);
		font: inherit;
	}
	[role='alert'] {
		color: var(--text-danger);
	}
</style>
