<script lang="ts">
	import { getActionHandler } from '../context.svelte.js';
	import { onDestroy } from 'svelte';
	import type { LoadServiceReport } from '@tellegen/engine';
	import { downloadText, errorText } from '../format.js';

	const onAction = getActionHandler();
	let { run }: { run: (signal: AbortSignal) => Promise<LoadServiceReport> } = $props();
	let report = $state.raw<LoadServiceReport | null>(null);
	let failure = $state.raw<{ message: string; code?: string } | null>(null);
	let busy = $state(false);
	let visibleBuses = $state(20);
	let abort: AbortController | null = null;
	onDestroy(() => abort?.abort());
	const number = new Intl.NumberFormat(undefined, { maximumFractionDigits: 5 });
	const qualifications = {
		minimum: 'Certified minimum',
		economic_optimum: 'Economic optimum',
		feasible_point: 'Verified feasible point',
		relaxation: 'Convex relaxation'
	};
	async function diagnose() {
		onAction?.('analysis');
		busy = true;
		failure = null;
		const task = new AbortController();
		abort = task;
		try {
			const result = await run(task.signal);
			if (!task.signal.aborted) report = result;
		} catch (error) {
			if (!task.signal.aborted)
				failure = {
					message: errorText(error),
					code:
						typeof error === 'object' && error !== null && 'code' in error
							? String(error.code)
							: undefined
				};
		} finally {
			busy = false;
		}
	}
</script>

<section aria-label="Load service diagnosis">
	{#if report}
		<p>
			{#if report.qualification === 'relaxation'}Relaxed solution ·
			{/if}
			<strong>{number.format(report.unserved_mw)} MW unserved</strong> · {number.format(
				report.served_mw
			)} of {number.format(report.requested_mw)} MW served
		</p>
		<p>{report.formulation.toUpperCase()} · {qualifications[report.qualification]}</p>
		{#if report.lower_bound_mw != null}<p>
				Lower bound of {number.format(report.lower_bound_mw)} MW of unserved demand
			</p>{/if}
		{#if report.buses.length}
			<details>
				<summary>Unserved demand by bus ({report.buses.length})</summary>
				{#each report.buses.slice(0, visibleBuses) as bus (bus.bus)}<p>
						Bus {bus.bus} · {number.format(bus.unserved_mw)} MW
					</p>{/each}
				{#if visibleBuses < report.buses.length}<button onclick={() => (visibleBuses += 20)}>
						Show more buses
					</button>{/if}
			</details>
		{/if}
		{#each report.diagnostics as finding (finding)}<p>{finding.code} · {finding.message}</p>{/each}
		<button
			onclick={() => {
				onAction?.('export');
				downloadText(
					JSON.stringify(report, null, 2),
					'tellegen-load-service.json',
					'application/json'
				);
			}}
		>
			Download diagnosis
		</button>
	{:else}
		<button disabled={busy} onclick={diagnose}>{busy ? 'Diagnosing…' : 'Diagnose failure'}</button>
		{#if busy}<button onclick={() => { onAction?.('stop'); abort?.abort(); }}>Cancel</button>{/if}
		{#if failure}<p role="alert">
				{failure.code ? `${failure.code} · ` : ''}{failure.message}
			</p>{/if}
	{/if}
</section>

<style>
	section {
		margin: 6px 0;
	}
	p {
		margin: 3px 0;
	}
	button {
		border: 1px solid var(--line);
		border-radius: var(--radius-control);
		background: var(--surface-control);
		color: var(--ink);
		font: inherit;
		padding: 4px 8px;
	}
	button,
	summary {
		cursor: pointer;
	}
	[role='alert'] {
		color: var(--text-danger);
	}
</style>
