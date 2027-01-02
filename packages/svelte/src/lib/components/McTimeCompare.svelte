<script lang="ts">
	/** Compare a time simulation with the run of another open case, step by
	 * step, or with one time of its own. */
	import { getAppState } from '../context.svelte.js';
	import type { McTimeSimulation } from '../controller/mc-time.svelte.js';
	import { kiloUnits } from '../format.js';
	import type { MulticonductorCase } from '../state.svelte.js';
	import { durationLabel, elapsedLabel } from '../water.svelte.js';

	let { mc }: { mc: MulticonductorCase } = $props();

	const app = getAppState();
	const sim = $derived(mc.time);
	const others = $derived(app.multiCases.filter((c) => c !== mc && c.time.completed > 0));
	const reference = $derived(sim.comparedWith);
	const comparison = $derived(sim.comparison);
	const fixed = $derived(reference?.step ?? null);
	const choice = $derived(
		fixed !== null ? 'time' : (others.find((c) => c.time === reference?.sim)?.id ?? '')
	);
	const shown = $derived(elapsedLabel(sim.times[sim.stepIndex] ?? 0));

	let select = $state.raw<HTMLSelectElement | null>(null);
	function pin() {
		sim.compare({ sim, label: shown, step: sim.stepIndex });
	}
	function choose(value: string) {
		const other = others.find((c) => c.id === value);
		if (value === 'time') pin();
		else sim.compare(other ? { sim: other.time, label: other.label, step: null } : null);
	}

	const figures = (s: McTimeSimulation) => {
		const totals = s.progress!.totals;
		const volts = (at: { voltage_pu: number } | null) => (at ? at.voltage_pu.toFixed(4) : '–');
		const outside = sim.limits && s.timeOutside(sim.limits);
		return [
			['Lowest load voltage, pu', volts(totals.lowest_load_voltage)],
			['Highest load voltage, pu', volts(totals.highest_load_voltage)],
			[
				'Peak supply',
				totals.peak_source_power ? kiloUnits(totals.peak_source_power.p_w, 'W') : '–'
			],
			['Energy supplied', kiloUnits(totals.source_energy_wh.re, 'Wh')],
			['Feeder losses', kiloUnits(totals.loss_energy_wh.re, 'Wh')],
			...(outside ? [['Time outside limits', durationLabel(outside.total)]] : [])
		];
	};
	const rows = $derived.by(() => {
		if (!comparison || comparison.step !== null) return [];
		const theirs = figures(comparison.sim);
		return figures(sim).map(([label, value], i) => ({ label, value, other: theirs[i][1] }));
	});
</script>

<section aria-label="Comparison">
	<label>
		Compare with
		<select bind:this={select} value={choice} onchange={(e) => choose(e.currentTarget.value)}>
			<option value="">Nothing</option>
			<option value="time">{fixed !== null ? reference!.label : `The shown time, ${shown}`}</option>
			{#each others as other (other.id)}
				{@const same = sim.sameSteps(other.time)}
				<option value={other.id} disabled={!same}>
					{other.label}{same ? '' : ' (other time steps)'}
				</option>
			{/each}
		</select>
	</label>
	{#if fixed !== null && reference!.label !== shown}
		<button
			class="plain"
			type="button"
			onclick={() => {
				pin();
				select?.focus();
			}}
		>
			Compare with {shown} instead
		</button>
	{/if}
	{#if comparison}
		{#if comparison.largest}
			{@const { bus, by, step } = comparison.largest}
			<p>
				Largest change
				<button class="plain" type="button" onclick={() => sim.showLargestChange()}>
					{by < 0 ? '−' : '+'}{Math.abs(by).toFixed(4)} pu at {bus}, {elapsedLabel(sim.times[step])}
				</button>
			</p>
		{:else}
			<p>The two runs have no recorded bus in common.</p>
		{/if}
		{#if rows.length}
			{#if comparison.sim.completed !== sim.completed}
				<p>
					{comparison.label} has {comparison.sim.completed} steps and this run {sim.completed}, so
					their totals cover different times.
				</p>
			{/if}
			<table>
				<thead>
					<tr><td></td><th scope="col">This run</th><th scope="col">{comparison.label}</th></tr>
				</thead>
				<tbody>
					{#each rows as row (row.label)}
						<tr><th scope="row">{row.label}</th><td>{row.value}</td><td>{row.other}</td></tr>
					{/each}
				</tbody>
			</table>
		{/if}
	{/if}
	{#if !others.length}
		<p>To compare two runs, open the other script as its own case and run it too.</p>
	{/if}
</section>

<style>
	section {
		margin: 0 0 12px;
	}
	label {
		display: grid;
		gap: 4px;
		margin-bottom: 6px;
	}
	select {
		width: 100%;
		box-sizing: border-box;
		padding: 5px 6px;
		font: inherit;
		color: var(--ink);
		background: var(--panel-bg);
		border: 1px solid var(--border-strong);
		border-radius: var(--radius-control);
	}
	p {
		margin: 6px 0;
		color: var(--text-secondary);
		font-size: 12px;
		line-height: 1.5;
		overflow-wrap: anywhere;
	}
	table {
		width: 100%;
		font-size: 12px;
		border-collapse: collapse;
		font-variant-numeric: tabular-nums;
	}
	th,
	td {
		padding: 4px 0 4px 8px;
		font-weight: 400;
		text-align: right;
		vertical-align: bottom;
		overflow-wrap: anywhere;
		border-bottom: 1px solid var(--line);
	}
	th {
		color: var(--text-secondary);
	}
	th[scope='row'] {
		padding-left: 0;
		text-align: left;
	}
	button {
		padding: 0;
		font: inherit;
		color: var(--ink);
		text-align: left;
		text-decoration: underline;
		text-underline-offset: 2px;
		cursor: pointer;
		background: none;
		border: 0;
	}
	button:focus-visible,
	select:focus-visible {
		outline: 2px solid var(--accent);
		outline-offset: 2px;
	}
</style>
