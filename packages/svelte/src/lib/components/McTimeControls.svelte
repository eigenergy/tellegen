<script lang="ts">
	/** A distribution time simulation (experimental) in the case panel: what the
	 * script asks for, the run, and its results in numbers. */
	import { getActionHandler, getAppState } from '../context.svelte.js';
	import type { MulticonductorCase } from '../state.svelte.js';
	import { durationLabel, elapsedLabel } from '../water.svelte.js';
	import { download, kiloUnits } from '../format.js';
	import McTimeChart from './McTimeChart.svelte';
	import McTimeCompare from './McTimeCompare.svelte';

	let {
		mc,
		busy = false,
		onsettings
	}: { mc: MulticonductorCase; busy?: boolean; onsettings: () => void } = $props();

	const app = getAppState();
	const onAction = getActionHandler();
	const sim = $derived(mc.time);
	const totals = $derived(sim.completed ? sim.progress?.totals : undefined);
	const extremes = $derived([
		{ label: 'Lowest load voltage', at: totals?.lowest_load_voltage },
		{ label: 'Highest load voltage', at: totals?.highest_load_voltage }
	]);
	const running = $derived(sim.phase === 'running');
	/** For screen readers: every tenth of the run, and its end. */
	const announced = $derived.by(() => {
		if (running)
			return `${10 * Math.floor((10 * sim.completed) / (sim.info?.step_count ?? 1))}% simulated`;
		if (!sim.completed || sim.phase !== 'idle') return '';
		return sim.finished ? 'Simulation finished' : `Stopped after ${sim.completed} steps`;
	});
	async function exportCsv() {
		onAction?.('export');
		// Another case can be shown by the time the file is ready.
		const name = mc.label.replace(/\.[^.]+$/, '').replace(/[^\w.-]+/g, '_') || 'case';
		const csv = await sim.csv();
		if (csv) download(csv, `${name}-steps.csv`);
	}
	const share = $derived(
		totals && totals.source_energy_wh.re > 0
			? ` (${((100 * totals.loss_energy_wh.re) / totals.source_energy_wh.re).toFixed(1)}% of supply)`
			: ''
	);
</script>

<section aria-label="Time simulation">
	{#if sim.phase === 'reading'}
		<p role="status">Reading the script…</p>
	{:else if sim.info}
		<p>
			{sim.info.step_count.toLocaleString('en-US')} steps of {durationLabel(sim.info.step_s)},
			{durationLabel(sim.duration)} in all
		</p>
		{#if sim.info.warnings.length}
			<details>
				<summary>Import notes ({sim.info.warnings.length})</summary>
				<ul>
					{#each sim.info.warnings as warning, i (i)}<li>{warning}</li>{/each}
				</ul>
			</details>
		{/if}
	{/if}
	{#if mc.mcLoadEdits.length}
		<p>Edited loads are not included. The simulation reads the script.</p>
	{/if}

	<details open={!sim.completed}>
		<summary>Simulation settings</summary>
		<fieldset disabled={sim.phase !== 'idle' || busy}>
			<label>
				Record voltages at
				<select bind:value={sim.everyBus}>
					<option value={true}>Every bus</option>
					<option value={false}>The selected bus</option>
				</select>
			</label>
			<label>
				Steps to run
				<input type="number" min="1" step="1" placeholder="All" bind:value={sim.steps} />
			</label>
			<label class="check">
				<input type="checkbox" bind:checked={sim.controlsOff} />
				Run without automatic controls
			</label>
			<button class="plain" type="button" onclick={onsettings}>Power flow settings</button>
		</fieldset>
	</details>
	{#if sim.problem}<p role="alert">{sim.problem}</p>{/if}
	{#if sim.stale && sim.completed}
		<p>The settings changed. These results are from the earlier settings.</p>
	{/if}
	{#if sim.error}<p role="alert">{sim.error}</p>{/if}
	{#if sim.failure}
		<p class="danger" role="alert">
			Step {sim.failure.step_index + 1} ({elapsedLabel(sim.failure.sample_time_s)}) did not solve:
			{sim.failure.message}. The steps before it are kept.
		</p>
	{/if}

	<div class="actions">
		{#if running}<span>{sim.completed} of {sim.info?.step_count} steps</span>{/if}
		<!-- One button, so that it keeps the keyboard focus. -->
		<button
			type="button"
			class={{ primary: !running }}
			disabled={!running && (busy || !!sim.problem)}
			aria-disabled={sim.phase === 'reading'}
			onclick={() => {
				onAction?.(running ? 'stop' : 'analysis');
				if (running) sim.stop();
				else void sim.run();
			}}
		>
			{running ? 'Stop' : sim.resumes ? 'Continue' : sim.completed ? 'Run again' : 'Run simulation'}
		</button>
		<span class="sr-only" role="status">{announced}</span>
	</div>

	{#if totals}
		<fieldset class="limits">
			<legend>Voltage limits, per unit of rated</legend>
			<label>
				Lower
				<input type="number" min="0" step="0.01" placeholder="None" bind:value={sim.lowLimit} />
			</label>
			<label>
				Upper
				<input type="number" min="0" step="0.01" placeholder="None" bind:value={sim.highLimit} />
			</label>
		</fieldset>
		{#if sim.limitsProblem}<p role="alert">{sim.limitsProblem}</p>{/if}
		<dl aria-label="Simulation results">
			{#each extremes as { label, at } (label)}
				{#if at}
					<div>
						<dt>{label}</dt>
						<dd>
							<button class="plain" type="button" onclick={() => sim.show(at)}>
								{at.voltage_pu.toFixed(4)} pu at {at.bus}, {elapsedLabel(at.sample_time_s)}
							</button>
						</dd>
					</div>
				{/if}
			{/each}
			{#if totals.peak_source_power}
				{@const peak = totals.peak_source_power}
				<div>
					<dt>Peak supply</dt>
					<dd>
						<button class="plain" type="button" onclick={() => sim.seek(peak.step_index)}>
							{kiloUnits(peak.p_w, 'W')}, {elapsedLabel(peak.sample_time_s)}
						</button>
					</dd>
				</div>
			{/if}
			<div>
				<dt>Energy supplied</dt>
				<dd>{kiloUnits(totals.source_energy_wh.re, 'Wh')}</dd>
			</div>
			<div>
				<dt>Feeder losses</dt>
				<dd>{kiloUnits(totals.loss_energy_wh.re, 'Wh')}{share}</dd>
			</div>
			{#if sim.outside}
				{@const outside = sim.outside}
				<div>
					<dt>Time outside limits</dt>
					<dd>
						{#if outside.longest}
							{durationLabel(outside.total)}, at {outside.buses.size}
							{outside.buses.size === 1 ? 'bus' : 'buses'}
						{:else}
							None
						{/if}
					</dd>
				</div>
				{#if outside.longest}
					<div>
						<dt>Longest at one bus</dt>
						<dd>
							<button class="plain" type="button" onclick={() => sim.showLongest()}>
								{durationLabel(outside.most)} at {outside.longest}
							</button>
						</dd>
					</div>
				{/if}
			{/if}
			{#if totals.retried_steps}
				<div>
					<dt>Steps solved on a second try</dt>
					<dd>{totals.retried_steps}</dd>
				</div>
			{/if}
		</dl>
		<div class="actions">
			<button
				type="button"
				disabled={sim.phase !== 'idle' || sim.exporting}
				onclick={() => void exportCsv()}
			>
				{sim.exporting ? 'Exporting…' : 'Export CSV'}
			</button>
		</div>
		<McTimeCompare {mc} />
		{#if app.compactLayout}<McTimeChart {mc} />{/if}
		{#if mc.selectedBusId === null}
			<p>Select a bus to see its voltages over time.</p>
		{/if}
	{/if}
</section>

<style>
	section {
		font-size: 13px;
	}
	p,
	details {
		margin: 0 0 8px;
		color: var(--text-secondary);
		font-size: 12px;
		line-height: 1.5;
	}
	p[role='alert'] {
		color: var(--ink);
		overflow-wrap: anywhere;
	}
	p.danger {
		color: var(--text-danger);
	}
	summary {
		cursor: pointer;
	}
	ul {
		max-height: 160px;
		margin: 6px 0;
		padding-left: 18px;
		overflow: auto;
		overflow-wrap: anywhere;
	}
	fieldset {
		display: grid;
		gap: 8px;
		margin: 8px 0 10px;
		color: var(--ink);
		font-size: 13px;
		padding: 0;
		border: 0;
	}
	label {
		display: flex;
		gap: 10px;
		align-items: center;
		justify-content: space-between;
	}
	.limits {
		grid-template-columns: 1fr 1fr;
		gap: 6px 16px;
	}
	.limits legend {
		padding: 0 0 6px;
		color: var(--text-secondary);
		font-size: 12px;
	}
	.limits input[type='number'] {
		width: 80px;
	}
	.check {
		justify-content: flex-start;
	}
	select,
	input[type='number'] {
		width: 130px;
		box-sizing: border-box;
		padding: 5px 6px;
		font: inherit;
		color: var(--ink);
		background: var(--panel-bg);
		border: 1px solid var(--border-strong);
		border-radius: var(--radius-control);
	}
	.actions {
		display: flex;
		gap: 10px;
		align-items: center;
		margin: 10px 0;
	}
	button {
		padding: 7px 11px;
		font: inherit;
		color: var(--ink);
		cursor: pointer;
		background: transparent;
		border: 1px solid var(--border-strong);
		border-radius: var(--radius-control);
	}
	button:disabled {
		opacity: 0.45;
		cursor: default;
	}
	button.primary {
		background: var(--accent-fill);
		border-color: var(--accent-fill);
		color: var(--on-accent);
	}
	button.plain {
		padding: 0;
		border: 0;
		text-align: left;
		text-decoration: underline;
		text-underline-offset: 2px;
	}
	button:focus-visible {
		outline: 2px solid var(--accent);
		outline-offset: 2px;
	}
	dl {
		margin: 0 0 8px;
	}
	dl div {
		padding: 4px 0;
	}
	dt {
		color: var(--text-secondary);
		font-size: 12px;
	}
	dd {
		margin: 0;
		font-variant-numeric: tabular-nums;
		overflow-wrap: anywhere;
	}
</style>
