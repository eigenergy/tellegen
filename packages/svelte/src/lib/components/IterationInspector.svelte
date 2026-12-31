<script lang="ts">
	import { downloadText } from '../format.js';
	import { LIVE_REPORTS, type IterationTrace } from '../iteration-trace.js';
	import IterationChart from './IterationChart.svelte';

	let { trace, label = 'Optimization' }: { trace: IterationTrace; label?: string } = $props();
	const outcomes = {
		solved: 'solved',
		failed: 'failed',
		cancelled: 'cancelled',
		time_limit: 'time limit',
		iteration_limit: 'iteration limit'
	};

	function save() {
		const json = JSON.stringify(trace, (_, v) =>
			typeof v === 'number' && !Number.isFinite(v) ? null : v
		);
		downloadText(json, 'optimization-trace.json', 'application/json');
	}

	const count = $derived(trace.samples.length);
	let position = $state<number>();
	const index = $derived(Math.min(position ?? count - 1, count - 1));
	const selected = $derived(trace.samples[index]);
	// Scrub through the whole trace, but never build an unbounded SVG.
	const start = $derived(Math.max(0, Math.min(count - LIVE_REPORTS, index - LIVE_REPORTS / 2)));
	const page = $derived(trace.samples.slice(start, start + LIVE_REPORTS));
	const reading = (value: number | undefined) => (Number.isFinite(value) ? String(value) : '–');
</script>

<details>
	<summary>
		{label} trace · {outcomes[trace.outcome]} · {count}
		{count === 1 ? 'report' : 'reports'}
	</summary>
	{#if trace.totalIterations !== undefined && trace.totalIterations > count}
		<p>
			The solver ran {trace.totalIterations} iterations. {count}
			{count === 1 ? 'report' : 'reports'} received.
		</p>
	{/if}
	{#if selected}
		{#if count > 1}
			<IterationChart
				iterations={page}
				constraintTolerance={trace.constraintTolerance}
				live={false}
				selectedIndex={index - start}
			/>
			<label>
				Report {index + 1} of {count}
				<input
					type="range"
					min="1"
					max={count}
					value={index + 1}
					oninput={(e) => (position = e.currentTarget.valueAsNumber - 1)}
				/>
			</label>
		{/if}
		<dl>
			<div>
				<dt>Attempt</dt>
				<dd>{selected.attempt ?? '–'}</dd>
			</div>
			<div>
				<dt>Phase</dt>
				<dd>{selected.phase ?? '–'}</dd>
			</div>
			<div>
				<dt>Iteration</dt>
				<dd>{selected.iter}</dd>
			</div>
			<div>
				<dt>Elapsed (s)</dt>
				<dd>{reading(selected.elapsed_s)}</dd>
			</div>
			<div>
				<dt>Objective</dt>
				<dd>{reading(selected.objective)}</dd>
			</div>
			<div>
				<dt>Primal infeasibility</dt>
				<dd>{reading(selected.inf_pr)}</dd>
			</div>
			<div>
				<dt>Dual infeasibility</dt>
				<dd>{reading(selected.inf_du)}</dd>
			</div>
			<div>
				<dt>Barrier</dt>
				<dd>{reading(selected.barrier)}</dd>
			</div>
		</dl>
		<button type="button" onclick={save}>Download trace (JSON)</button>
	{:else}
		<p>The solver ended before any reports arrived.</p>
	{/if}
</details>

<style>
	details {
		font: var(--fs-body, 13px) / var(--lh-snug, 1.35) var(--font-sans, system-ui);
		font-variant-numeric: tabular-nums;
		color: var(--ink, currentColor);
	}

	summary {
		cursor: pointer;
		padding-block: var(--space-xs, 6px);
		color: var(--text-secondary, currentColor);
	}

	input {
		display: block;
		width: 100%;
		margin: 0;
		accent-color: var(--accent, auto);
	}

	dl {
		margin: var(--space-sm, 8px) 0;
		font-size: var(--fs-label, 12px);
	}

	dl div {
		display: flex;
		justify-content: space-between;
		gap: var(--space-sm, 8px);
		padding-block: var(--space-3xs, 2px);
	}

	dt {
		color: var(--text-secondary, currentColor);
	}

	dd {
		margin: 0;
		text-align: right;
		overflow-wrap: anywhere;
	}

	button {
		color: var(--accent, currentColor);
		background: none;
		border: 0;
		font: inherit;
		padding: var(--space-xs, 6px) 0;
		cursor: pointer;
	}
</style>
